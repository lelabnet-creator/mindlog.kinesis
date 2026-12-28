//! What we ask of the database before trusting it with settings: lose
//! nothing committed, leave nothing half-done.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kinesis_base::{Auteur, Base, COMPOSITEUR, Declaration, Erreur, Ligne, VALEUR, VERSION};

static RANG: AtomicU32 = AtomicU32::new(0);

/// A directory removed at the end of the test.
struct Dossier(PathBuf);

impl Dossier {
    fn new() -> Self {
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let nom = format!("kinesis-base-{}-{rang}", std::process::id());
        // On the project's disk: /tmp is often in memory, and validating a
        // write there proves nothing.
        let dossier = Path::new(env!("CARGO_TARGET_TMPDIR")).join(nom);
        std::fs::create_dir(&dossier).unwrap();
        Self(dossier)
    }

    fn db_path(&self) -> PathBuf {
        self.0.join("kinesis.db")
    }
}

impl Drop for Dossier {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Replayable randomness (xorshift).
struct Hasard(u64);

impl Hasard {
    fn below(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % borne
    }
}

/// What `sqlite3` thinks of the file, when it is installed.
fn second_opinion(fichier: &Path) {
    let Ok(sortie) = Command::new("sqlite3")
        .arg(fichier)
        .arg("PRAGMA integrity_check")
        .output()
    else {
        eprintln!("sqlite3 absent : pas de second avis");
        return;
    };
    let avis = String::from_utf8_lossy(&sortie.stdout);
    let erreurs = String::from_utf8_lossy(&sortie.stderr);
    assert_eq!(avis.trim(), "ok", "avis de sqlite3 : {avis}{erreurs}");
}

fn counter(base: &Base, cle: &str) -> u64 {
    let valeur = base.read(cle).unwrap();
    valeur.map_or(0, |valeur| valeur.parse().unwrap())
}

/// A value big enough to span several pages.
fn payload(n: u64) -> String {
    format!("{n:08}").repeat(1500)
}

fn coherent_counter(base: &Base) -> u64 {
    assert_eq!(base.check().unwrap(), Vec::<String>::new());
    let n = counter(base, "avant");
    assert_eq!(counter(base, "apres"), n, "écriture à moitié faite");
    if n > 0 {
        assert_eq!(base.read("charge").unwrap(), Some(payload(n)));
    }
    n
}

/// Not a test: the process that `power_cuts` spawns then kills.
#[test]
fn writer() {
    let Some(fichier) = std::env::var_os("KINESIS_TEST_DB") else {
        return;
    };
    let base = Base::open(Path::new(&fichier)).unwrap();
    let debut = counter(&base, "avant") + 1;
    for n in debut..debut + 100_000 {
        let texte = n.to_string();
        base.write(&[
            ("avant", &texte),
            ("charge", &payload(n)),
            ("apres", &texte),
        ])
        .unwrap();
        println!("\nvalide {n}");
    }
}

#[test]
fn power_cuts() {
    let dossier = Dossier::new();
    let temporaire = dossier.0.join("tmp");
    std::fs::create_dir(&temporaire).unwrap();
    let mut hasard = Hasard(42);
    let mut valide = 0;
    for tour in 0..40 {
        let mut enfant = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "writer", "--nocapture"])
            .env("KINESIS_TEST_DB", dossier.db_path())
            .env("TMPDIR", &temporaire)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let sortie = BufReader::new(enfant.stdout.take().unwrap());
        // The reader follows to the very end: nothing already announced is lost.
        let lecteur = std::thread::spawn(move || {
            let lignes = sortie.lines().map_while(Result::ok);
            let valides = lignes.filter_map(|l| l.strip_prefix("valide ")?.parse().ok());
            valides.max()
        });
        std::thread::sleep(Duration::from_millis(15 + hasard.below(90)));
        enfant.kill().unwrap();
        enfant.wait().unwrap();
        valide = lecteur.join().unwrap().unwrap_or(valide);

        let base = Base::open(&dossier.db_path()).unwrap();
        let n = coherent_counter(&base);
        assert!(n >= valide, "tour {tour} : validé {valide}, retrouvé {n}");
        assert!(
            n <= valide + 1,
            "tour {tour} : validé {valide}, retrouvé {n}"
        );
        valide = n;
    }
    assert!(valide > 40, "trop peu d'écritures pour conclure : {valide}");
    println!("{valide} écritures, 40 coupures");
    // No cut left a temporary file behind.
    assert_eq!(std::fs::read_dir(&temporaire).unwrap().count(), 0);
    second_opinion(&dossier.db_path());
}

/// A power cut can leave the write-ahead log cut anywhere, or with a false
/// tail: we must recover a past, whole state.
#[test]
fn truncated_or_corrupted_wal() {
    let dossier = Dossier::new();
    let journal = |base: &Path| PathBuf::from(format!("{}-wal", base.display()));
    let base = Base::open(&dossier.db_path()).unwrap();
    for n in 1..=12_u64 {
        let texte = n.to_string();
        base.write(&[
            ("avant", &texte),
            ("charge", &payload(n)),
            ("apres", &texte),
        ])
        .unwrap();
    }
    let donnees = std::fs::read(dossier.db_path()).unwrap();
    let entier = std::fs::read(journal(&dossier.db_path())).unwrap();
    assert!(entier.len() > 50_000, "le journal devrait être plein");

    let mut hasard = Hasard(7);
    let mut vus = std::collections::BTreeSet::new();
    for tour in 0..60 {
        let essai = dossier.0.join(format!("essai-{tour}.db"));
        let coupe = usize::try_from(hasard.below(entier.len() as u64)).unwrap();
        let mut reste = entier.clone();
        if tour % 2 == 0 {
            reste.truncate(coupe);
        } else {
            // Sectors never written.
            let fin = (coupe + 512).min(reste.len());
            reste[coupe..fin].fill(0);
        }
        std::fs::write(&essai, &donnees).unwrap();
        std::fs::write(journal(&essai), &reste).unwrap();
        let n = coherent_counter(&Base::open(&essai).unwrap());
        assert!(n <= 12);
        vus.insert(n);
        second_opinion(&essai);
    }
    assert!(vus.len() > 5, "coupures trop peu variées : {vus:?}");
}

#[test]
fn concurrent_writes() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    // The interface, the IPC and two others: each with its own access, all
    // sharing the same key on top of their own.
    std::thread::scope(|fils| {
        for fil in 0..4 {
            let acces = base.access().unwrap();
            fils.spawn(move || {
                for n in 1..=50 {
                    let (cle, valeur) = (format!("fil-{fil}-{n}"), format!("{fil}:{n}"));
                    acces
                        .write(&[
                            (&cle, &valeur),
                            ("partage.a", &valeur),
                            ("partage.b", &valeur),
                        ])
                        .unwrap();
                }
            });
        }
        let lecteur = base.access().unwrap();
        fils.spawn(move || {
            for _ in 0..200 {
                lecteur.read("partage.a").unwrap();
            }
        });
    });
    for fil in 0..4 {
        for n in 1..=50 {
            let valeur = base.read(&format!("fil-{fil}-{n}")).unwrap();
            assert_eq!(valeur, Some(format!("{fil}:{n}")));
        }
    }
    assert_eq!(
        base.read("partage.a").unwrap(),
        base.read("partage.b").unwrap()
    );
    assert_eq!(base.check().unwrap(), Vec::<String>::new());
    drop(base);
    second_opinion(&dossier.db_path());
}

#[test]
fn migrations() {
    const UN: &str = "CREATE TABLE reglage (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)";
    const DEUX: &str = "ALTER TABLE reglage ADD COLUMN auteur TEXT NOT NULL DEFAULT 'inconnu'";
    const FAUSSE: &str = "ALTER TABLE absente ADD COLUMN rien TEXT";
    let dossier = Dossier::new();
    let ouvrir = |schema: &[&str]| Base::open_with(&dossier.db_path(), schema);
    {
        let base = ouvrir(&[UN]).unwrap();
        base.write(&[("bordure", "2")]).unwrap();
        assert_eq!(base.schema_version().unwrap(), 1);
    }
    // A step that fails keeps the previous ones, and the settings.
    assert!(matches!(ouvrir(&[UN, DEUX, FAUSSE]), Err(Erreur::Turso(_))));
    {
        let base = ouvrir(&[UN, DEUX]).unwrap();
        assert_eq!(base.schema_version().unwrap(), 2);
        assert_eq!(base.read("bordure").unwrap().as_deref(), Some("2"));
    }
    // An older Kinesis does not touch a database it does not know.
    assert!(matches!(
        ouvrir(&[UN]),
        Err(Erreur::TropRecente { base: 2, connu: 1 })
    ));
    second_opinion(&dossier.db_path());
}

#[test]
fn a_second_process_is_refused() {
    let dossier = Dossier::new();
    let _base = Base::open(&dossier.db_path()).unwrap();
    let sortie = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "writer", "--nocapture"])
        .env("KINESIS_TEST_DB", dossier.db_path())
        .output()
        .unwrap();
    assert!(!sortie.status.success());
}

/// The Lua goes in whole with the settings it makes obsolete, the one before
/// comes back, and each domain has its own.
#[test]
fn lua_goes_in_and_comes_back() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    let sources = |texte: &str| [("a.lua".to_owned(), texte.to_owned())].into();
    let injecter = |domaine: &str, texte: &str, perimes: &[&str]| {
        let perimes: Vec<_> = perimes.iter().map(|cle| (*cle).to_owned()).collect();
        base.inject(
            domaine,
            "essai",
            ("/chez", "a.lua", &sources(texte)),
            &perimes,
        )
        .unwrap();
    };
    let texte = |domaine: &str, avant| {
        base.injection(domaine, avant)
            .unwrap()
            .map(|injection| injection.sources["a.lua"].clone())
    };
    assert_eq!(texte("kinesis", 0), None);
    base.write(&[("un", "1"), ("deux", "2")]).unwrap();
    injecter("kinesis", "premier", &[]);
    injecter("bureau", "le sien", &[]);
    injecter("kinesis", "second", &["un"]);
    assert_eq!(texte("kinesis", 0).as_deref(), Some("second"));
    assert_eq!(texte("kinesis", 1).as_deref(), Some("premier"));
    assert_eq!(texte("bureau", 0).as_deref(), Some("le sien"));
    assert_eq!(base.read("un").unwrap(), None);
    assert_eq!(base.read("deux").unwrap().as_deref(), Some("2"));
    base.undo_injection("kinesis").unwrap();
    assert_eq!(texte("kinesis", 0).as_deref(), Some("premier"));
    // Beyond fifty, the oldest leave; those of the others stay.
    for rang in 0..60 {
        injecter("kinesis", &rang.to_string(), &[]);
    }
    assert_eq!(texte("kinesis", 49).as_deref(), Some("10"));
    assert_eq!(texte("kinesis", 50), None);
    assert_eq!(texte("bureau", 0).as_deref(), Some("le sien"));
}

fn declaration(espece: &str, nom: &str, valeur: Option<&str>) -> Declaration {
    declaration_of(COMPOSITEUR, espece, nom, valeur)
}

fn declaration_of(domaine: &str, espece: &str, nom: &str, valeur: Option<&str>) -> Declaration {
    Declaration {
        domaine: domaine.to_owned(),
        espece: espece.to_owned(),
        nom: nom.to_owned(),
        valeur: valeur.map(str::to_owned),
    }
}

fn moi() -> Auteur {
    Auteur {
        pid: 7,
        programme: "essai".to_owned(),
    }
}

/// Several things declared together leave together, and an undo gives each
/// one back its value and its place.
#[test]
fn a_batch_goes_in_whole_and_comes_undone() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    let premier = [
        declaration("setting", "windows.border", Some("3")),
        declaration("bind", "SUPER + T", Some("\"un\"")),
        declaration("env", "EDITOR", Some("\"vi\"")),
    ];
    let un = base.amend(&moi(), "le premier", &premier).unwrap();
    assert_eq!(base.declarations().unwrap(), premier);

    let deux = base
        .amend(
            &moi(),
            "le second",
            &[
                declaration("setting", "windows.border", None),
                declaration("bind", "SUPER + T", None),
                declaration("env", "EDITOR", Some("\"ed\"")),
                declaration("env", "PAGER", Some("\"less\"")),
            ],
        )
        .unwrap();
    assert_eq!(deux.numero, un.numero + 1);
    assert_eq!(
        base.declarations().unwrap(),
        [
            declaration("env", "EDITOR", Some("\"ed\"")),
            declaration("env", "PAGER", Some("\"less\"")),
        ]
    );

    // What the history tells is what the writing told.
    assert_eq!(
        base.history(COMPOSITEUR, None, 9).unwrap(),
        [deux.clone(), un]
    );
    assert_eq!(deux.lignes[1].ancienne.as_deref(), Some("\"un\""));
    assert_eq!(deux.lignes[1].nouvelle, None);
    let defait = base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(defait.defait, Some(deux.numero));
    // A number never comes back: who follows the changes compares them.
    assert_eq!(defait.numero, deux.numero + 1);
    assert_eq!(base.last_batch().unwrap(), defait.numero);
    // The other way round, the last one first.
    assert_eq!(defait.lignes[2].ancienne, None);
    assert_eq!(defait.lignes[2].nouvelle.as_deref(), Some("\"un\""));
    assert_eq!(base.declarations().unwrap(), premier);

    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(base.declarations().unwrap(), []);
    assert_eq!(base.undo(COMPOSITEUR, &moi()).unwrap(), None);
    assert_eq!(base.history(COMPOSITEUR, None, 9).unwrap(), []);
}

/// A client has its own version and its own values; both change together,
/// alone or along with what is the compositor's, and come undone together.
#[test]
fn a_domain_evolves_and_comes_undone() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    let chez = |espece, nom, valeur| declaration_of("bureau", espece, nom, valeur);
    let etat = || {
        let (version, valeurs) = base.domain("bureau").unwrap();
        let valeurs: Vec<_> = valeurs
            .into_iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        (version, valeurs.join(" "))
    };
    let amend = |voulues: &[Declaration]| base.amend(&moi(), "", voulues).unwrap();
    assert_eq!(etat(), (0, String::new()));
    let premier = amend(&[
        chez(VERSION, "", Some("1")),
        chez(VALEUR, "barre", Some("28")),
        chez(VALEUR, "dock", Some("48")),
    ]);
    assert_eq!(etat(), (1, "barre=28 dock=48".to_owned()));
    // The same name elsewhere is another thing.
    amend(&[declaration_of("autre", VALEUR, "barre", Some("0"))]);
    assert_eq!(base.domains().unwrap(), [("bureau".to_owned(), 1)].into());
    // The second version calls it otherwise, and thickens the borders.
    let evolution = amend(&[
        chez(VERSION, "", Some("2")),
        chez(VALEUR, "barre", None),
        chez(VALEUR, "barre.hauteur", Some("28")),
        declaration("setting", "windows.border", Some("3")),
    ]);
    let apres = (2, "barre.hauteur=28 dock=48".to_owned());
    assert_eq!(etat(), apres);
    assert_eq!(evolution.lignes[0].ancienne.as_deref(), Some("1"));
    assert_eq!(
        base.history("bureau", None, 9).unwrap(),
        [evolution.clone(), premier.clone()]
    );
    assert_eq!(
        base.history("bureau", Some(evolution.numero), 9).unwrap(),
        [premier]
    );

    // Someone changed the borders since: undoing the evolution would erase
    // it, so nothing moves.
    amend(&[declaration("setting", "windows.border", Some("9"))]);
    let refus = base.undo("bureau", &moi()).unwrap_err();
    assert!(matches!(refus, Erreur::Depasse(_)), "{refus}");
    assert!(
        refus.to_string().contains("kinesis « windows.border »"),
        "{refus}"
    );
    assert_eq!(etat(), apres);
    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    base.undo("bureau", &moi()).unwrap().unwrap();
    assert_eq!(etat(), (1, "barre=28 dock=48".to_owned()));
    assert_eq!(base.read("windows.border").unwrap(), None);
    base.undo("bureau", &moi()).unwrap().unwrap();
    assert_eq!(etat(), (0, String::new()));
    assert_eq!(base.domain("autre").unwrap().1.len(), 1);
}

/// A batch shared by two domains does not come undone across a change of
/// version: neither when the version changed since, nor when it is the one
/// that changed it.
#[test]
fn a_version_holds_back_the_undo_of_the_others() {
    let bord = |valeur| declaration("setting", "windows.border", Some(valeur));
    let version = |valeur| declaration_of("bureau", VERSION, "", Some(valeur));
    let barre = |valeur| declaration_of("bureau", VALEUR, "barre", Some(valeur));
    let dock = |valeur| declaration_of("bureau", VALEUR, "dock", Some(valeur));
    for (partage, ensuite) in [
        ([bord("3"), barre("30")], [version("2"), dock("1")]),
        ([bord("3"), version("2")], [barre("30"), dock("1")]),
    ] {
        let dossier = Dossier::new();
        let base = Base::open(&dossier.db_path()).unwrap();
        base.amend(&moi(), "", &[version("1"), barre("28")])
            .unwrap();
        base.amend(&moi(), "", &partage).unwrap();
        base.amend(&moi(), "", &ensuite).unwrap();
        let avant = base.domain("bureau").unwrap();
        let refus = base.undo(COMPOSITEUR, &moi()).unwrap_err();
        assert!(refus.to_string().contains("bureau"), "{refus}");
        assert_eq!(base.domain("bureau").unwrap(), avant);
        assert_eq!(base.read("windows.border").unwrap().as_deref(), Some("3"));
        base.undo("bureau", &moi()).unwrap().unwrap();
        base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
        assert_eq!(base.domain("bureau").unwrap().0, 1);
        assert_eq!(base.domain("bureau").unwrap().1["barre"], "28");
    }
}

/// A batch no one confirms comes undone by itself, after a cut too, and
/// what was changed again since stays.
#[test]
fn a_batch_no_one_confirms_comes_undone() {
    let dossier = Dossier::new();
    let mut base = Base::open(&dossier.db_path()).unwrap();
    let bord = |valeur| declaration("setting", "windows.border", Some(valeur));
    let ecran = |valeur| declaration("monitor", "DP-1", Some(valeur));
    base.amend(&moi(), "", &[bord("1"), ecran("{}")]).unwrap();
    let avant = base.declarations().unwrap();
    let noir = [
        bord("9"),
        ecran(r#"{"mode":"9x9"}"#),
        declaration("env", "A", Some("1")),
    ];
    let attend = |base: &Base| base.amend_to_confirm(&moi(), "", &noir).unwrap().numero;

    // While it waits, one knows what it holds.
    let lot = attend(&base);
    assert_eq!(base.awaiting().unwrap(), [lot]);
    assert_eq!(base.held_by(&ecran("{}")).unwrap(), Some(lot));
    assert_eq!(base.held_by(&declaration("env", "B", None)).unwrap(), None);
    // The machine stops before the answer.
    drop(base);
    base = Base::open(&dossier.db_path()).unwrap();
    assert_eq!(base.awaiting().unwrap(), [lot]);
    let repris = base.revert(lot, &moi()).unwrap().unwrap();
    assert_eq!((repris.defait, repris.lignes.len()), (Some(lot), 3));
    assert!(repris.numero > lot);
    assert_eq!(base.declarations().unwrap(), avant);
    assert_eq!(base.awaiting().unwrap(), []);
    assert_eq!(base.revert(lot, &moi()).unwrap(), None);

    // Confirmed, it stays, and comes undone like any other.
    let lot = attend(&base);
    assert!(!base.confirm(Some(lot + 1)).unwrap());
    assert!(base.confirm(Some(lot)).unwrap());
    assert!(!base.confirm(None).unwrap());
    assert_eq!(base.revert(lot, &moi()).unwrap(), None);
    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(base.declarations().unwrap(), avant);

    // Undone by hand, it no longer waits.
    let lot = attend(&base);
    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(base.revert(lot, &moi()).unwrap(), None);

    // Someone changed the border again: it keeps that, and undoing that
    // gives back the border of before the black screen.
    let lot = attend(&base);
    base.amend(&moi(), "", &[bord("5")]).unwrap();
    let repris = base.revert(lot, &moi()).unwrap().unwrap();
    let noms: Vec<_> = repris
        .lignes
        .iter()
        .map(|ligne| ligne.nom.as_str())
        .collect();
    assert_eq!(noms, ["A", "DP-1"]);
    assert_eq!(base.read("windows.border").unwrap().as_deref(), Some("5"));
    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(base.declarations().unwrap(), avant);
}

/// The version of a domain holds everything of it while it waits.
#[test]
fn a_version_that_waits_holds_its_domain() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    let chez = |espece, nom, valeur| declaration_of("bureau", espece, nom, Some(valeur));
    base.amend(
        &moi(),
        "",
        &[chez(VERSION, "", "1"), chez(VALEUR, "barre", "28")],
    )
    .unwrap();
    let evolution = [chez(VERSION, "", "2"), chez(VALEUR, "dock", "1")];
    let lot = base
        .amend_to_confirm(&moi(), "", &evolution)
        .unwrap()
        .numero;
    assert_eq!(
        base.held_by(&chez(VALEUR, "barre", "30")).unwrap(),
        Some(lot)
    );
    base.revert(lot, &moi()).unwrap().unwrap();
    let (version, valeurs) = base.domain("bureau").unwrap();
    assert_eq!((version, valeurs.len()), (1, 1));
    let lot = base
        .amend_to_confirm(&moi(), "", &[chez(VALEUR, "barre", "30")])
        .unwrap()
        .numero;
    assert_eq!(base.held_by(&chez(VERSION, "", "2")).unwrap(), Some(lot));
    assert_eq!(base.held_by(&chez(VALEUR, "dock", "2")).unwrap(), None);
}

/// Saying again what already is leaves no trace: an undo then takes back a
/// real change.
#[test]
fn what_changes_nothing_is_no_batch() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    let barre = declaration_of("bureau", VALEUR, "barre", Some("28"));
    let absente = declaration_of("bureau", VALEUR, "dock", None);
    let un = base
        .amend(&moi(), "", std::slice::from_ref(&barre))
        .unwrap();
    let rien = base.amend(&moi(), "", &[barre, absente]).unwrap();
    assert_eq!((rien.numero, rien.lignes.len()), (un.numero, 0));
    assert_eq!(base.history("bureau", None, 9).unwrap(), [un]);
}

/// A client that writes all the time does not push the others out of the
/// history, and does not make it grow forever.
#[test]
fn each_domain_has_its_share_of_the_history() {
    let dossier = Dossier::new();
    let base = Base::open(&dossier.db_path()).unwrap();
    // The rare batch also touches the talkative one: it stays whole.
    let rare = [
        declaration("setting", "windows.border", Some("3")),
        declaration_of("bavard", VALEUR, "y", Some("0")),
    ];
    let rare = base.amend(&moi(), "rare", &rare).unwrap();
    // This one waits all along: it must still be able to come undone.
    let essai = declaration_of("bavard", VALEUR, "z", Some("1"));
    let essai = base.amend_to_confirm(&moi(), "", &[essai]).unwrap().numero;
    for rang in 0..1150 {
        let valeur = declaration_of("bavard", VALEUR, "x", Some(&rang.to_string()));
        base.amend(&moi(), "", &[valeur]).unwrap();
    }
    assert_eq!(base.history(COMPOSITEUR, None, 9).unwrap(), [rare]);
    let gardes = base.history("bavard", None, 5000).unwrap();
    assert!((1000..1053).contains(&gardes.len()), "{}", gardes.len());
    assert_eq!(base.revert(essai, &moi()).unwrap().unwrap().lignes.len(), 1);
    let ligne = |valeur: &str, avant: &str| Ligne {
        domaine: "bavard".to_owned(),
        espece: VALEUR.to_owned(),
        nom: "x".to_owned(),
        ancienne: Some(avant.to_owned()),
        nouvelle: Some(valeur.to_owned()),
    };
    assert_eq!(gardes[0].lignes, [ligne("1149", "1148")]);
}

/// Reading the database of someone else leaves no trace, whether it is held
/// or not; one of before is left as it is.
#[test]
fn a_look_changes_nothing() {
    let dossier = Dossier::new();
    let fichier = dossier.db_path();
    let base = Base::open(&fichier).unwrap();
    let barre = declaration_of("bureau", VALEUR, "barre", Some("28"));
    base.amend(&moi(), "", &[barre]).unwrap();
    let image = || {
        let mut fichiers: Vec<_> = std::fs::read_dir(&dossier.0)
            .unwrap()
            .map(|entree| entree.unwrap().path())
            .map(|chemin| (chemin.clone(), std::fs::read(chemin).unwrap()))
            .collect();
        fichiers.sort();
        fichiers
    };
    let regarder = || {
        let avant = image();
        let sortie = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--ignored", "--nocapture", "someone_looks"])
            .env("KINESIS_BASE_ESSAI", &fichier)
            .output()
            .unwrap();
        assert_eq!(image(), avant);
        String::from_utf8(sortie.stdout).unwrap()
    };
    assert!(
        regarder().contains("lu : Some(Some(\"28\"))"),
        "{}",
        regarder()
    );
    drop(base);
    assert!(
        regarder().contains("lu : Some(Some(\"28\"))"),
        "{}",
        regarder()
    );

    let ancienne = Dossier::new();
    let etape = ["CREATE TABLE reglage (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)"];
    drop(Base::open_with(&ancienne.db_path(), &etape).unwrap());
    let regarde = |fichier: &Path| Base::look(fichier, Base::last_batch);
    assert_eq!(regarde(&ancienne.db_path()).unwrap(), None);
    let absente = ancienne.0.join("absente.db");
    assert!(regarde(&absente).is_err());
    assert!(!absente.exists());
}

/// Who writes without a stop makes no reading fail, nor lie: the two values
/// always change together.
#[test]
fn a_look_gets_through_the_writings() {
    let dossier = Dossier::new();
    let fichier = dossier.db_path();
    let base = Base::open(&fichier).unwrap();
    let ecrire = |rang: usize| {
        let texte = format!("\"{rang}{}\"", "x".repeat(rang % 40 * 200));
        let voulues =
            ["barre", "dock"].map(|nom| declaration_of("bureau", VALEUR, nom, Some(&texte)));
        base.amend(&moi(), "", &voulues).unwrap();
    };
    ecrire(0);
    let mut lecteur = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--ignored", "--nocapture", "someone_looks"])
        .env("KINESIS_BASE_ESSAI", &fichier)
        .env("KINESIS_BASE_DUREE", "3")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut rang = 0;
    while lecteur.try_wait().unwrap().is_none() {
        rang += 1;
        ecrire(rang);
    }
    let sortie = lecteur.wait_with_output().unwrap();
    let dit = String::from_utf8_lossy(&sortie.stdout);
    assert!(sortie.status.success(), "{dit}");
    assert!(dit.contains("lectures : "), "{dit}");
}

/// Not a test: the other process of the two above.
#[test]
#[ignore]
fn someone_looks() {
    let Some(fichier) = std::env::var_os("KINESIS_BASE_ESSAI") else {
        return;
    };
    let fichier = Path::new(&fichier);
    let regarde = || Base::look(fichier, |base| base.domain("bureau")).unwrap();
    let Ok(duree) = std::env::var("KINESIS_BASE_DUREE") else {
        let lu = regarde().map(|(_, mut valeurs)| valeurs.remove("barre"));
        println!("lu : {lu:?}");
        return;
    };
    let (debut, duree) = (Instant::now(), Duration::from_secs(duree.parse().unwrap()));
    let mut lectures = 0;
    while debut.elapsed() < duree {
        let (_, valeurs) = regarde().unwrap();
        assert_eq!(valeurs["barre"], valeurs["dock"]);
        lectures += 1;
    }
    println!("lectures : {lectures}");
}

/// The history a Kinesis of before had written is still there, and undoes
/// itself.
#[test]
fn the_history_of_before_is_taken_back() {
    let dossier = Dossier::new();
    // Its six steps; the third, of no use here, writes in the history.
    let avant = [
        "CREATE TABLE reglage (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)",
        "CREATE TABLE historique (rang INTEGER PRIMARY KEY AUTOINCREMENT, lot INTEGER NOT NULL, \
         instant INTEGER NOT NULL, qui INTEGER NOT NULL, cle TEXT NOT NULL, ancienne TEXT, \
         nouvelle TEXT NOT NULL)",
        "INSERT INTO historique (lot, instant, qui, cle, ancienne, nouvelle) \
         VALUES (4, 1000, 7, 'windows.border', '1', '9')",
        "CREATE TABLE session (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)",
        "CREATE TABLE injection (lot INTEGER)",
        "CREATE TABLE source (lot INTEGER)",
    ];
    {
        let base = Base::open_with(&dossier.db_path(), &avant).unwrap();
        base.write(&[("windows.border", "9")]).unwrap();
    }
    let base = Base::open(&dossier.db_path()).unwrap();
    let lot = base.history(COMPOSITEUR, None, 9).unwrap().remove(0);
    assert_eq!((lot.numero, lot.auteur.pid, lot.lignes.len()), (4, 7, 1));
    assert_eq!(lot.lignes[0].nom, "windows.border");
    assert_eq!(base.last_batch().unwrap(), 4);
    base.undo(COMPOSITEUR, &moi()).unwrap().unwrap();
    assert_eq!(base.last_batch().unwrap(), 5);
    assert_eq!(base.read("windows.border").unwrap().as_deref(), Some("1"));
}
