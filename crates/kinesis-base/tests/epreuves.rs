//! What we ask of the database before trusting it with settings: lose
//! nothing committed, leave nothing half-done.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kinesis_base::{Base, Declaration, Erreur};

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
    Declaration {
        espece: espece.to_owned(),
        nom: nom.to_owned(),
        valeur: valeur.map(str::to_owned),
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
    let un = base.amend(7, "le premier", &premier).unwrap();
    assert_eq!(base.declarations().unwrap(), premier);

    let deux = base
        .amend(
            7,
            "le second",
            &[
                declaration("setting", "windows.border", None),
                declaration("bind", "SUPER + T", None),
                declaration("env", "EDITOR", Some("\"ed\"")),
                declaration("env", "PAGER", Some("\"less\"")),
            ],
        )
        .unwrap();
    assert_eq!(deux, un + 1);
    assert_eq!(
        base.declarations().unwrap(),
        [
            declaration("env", "EDITOR", Some("\"ed\"")),
            declaration("env", "PAGER", Some("\"less\"")),
        ]
    );

    let (lot, lignes) = base.latest_batch().unwrap().unwrap();
    assert_eq!(lot, deux);
    assert_eq!(lignes[1].ancienne.as_deref(), Some("\"un\""));
    assert_eq!(lignes[1].nouvelle, None);
    base.undo_batch(lot, &lignes).unwrap();
    assert_eq!(base.declarations().unwrap(), premier);

    let (lot, lignes) = base.latest_batch().unwrap().unwrap();
    base.undo_batch(lot, &lignes).unwrap();
    assert_eq!(base.declarations().unwrap(), []);
    assert_eq!(base.latest_batch().unwrap(), None);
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
    let (lot, lignes) = base.latest_batch().unwrap().unwrap();
    assert_eq!((lot, lignes.len()), (4, 1));
    assert_eq!(lignes[0].nom, "windows.border");
    base.undo_batch(lot, &lignes).unwrap();
    assert_eq!(base.read("windows.border").unwrap().as_deref(), Some("1"));
}
