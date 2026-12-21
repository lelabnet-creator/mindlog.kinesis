//! Ce qu'on demande à la base avant de lui confier des réglages : ne rien
//! perdre de validé, ne rien laisser à moitié.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kinesis_base::{Base, Erreur};

static RANG: AtomicU32 = AtomicU32::new(0);

/// Un dossier effacé à la fin de l'essai.
struct Dossier(PathBuf);

impl Dossier {
    fn new() -> Self {
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let nom = format!("kinesis-base-{}-{rang}", std::process::id());
        // Sur le disque du projet : /tmp est souvent en mémoire, et y valider une
        // écriture ne prouve rien.
        let dossier = Path::new(env!("CARGO_TARGET_TMPDIR")).join(nom);
        std::fs::create_dir(&dossier).unwrap();
        Self(dossier)
    }

    fn base(&self) -> PathBuf {
        self.0.join("reglages.db")
    }
}

impl Drop for Dossier {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Un hasard rejouable (xorshift).
struct Hasard(u64);

impl Hasard {
    fn sous(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % borne
    }
}

/// Ce que `sqlite3` pense du fichier, s'il est installé.
fn second_avis(fichier: &Path) {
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

fn compteur(base: &Base, cle: &str) -> u64 {
    let valeur = base.lire(cle).unwrap();
    valeur.map_or(0, |valeur| valeur.parse().unwrap())
}

/// Une valeur assez grosse pour occuper plusieurs pages.
fn charge(n: u64) -> String {
    format!("{n:08}").repeat(1500)
}

fn coherente(base: &Base) -> u64 {
    assert_eq!(base.controler().unwrap(), Vec::<String>::new());
    let n = compteur(base, "avant");
    assert_eq!(compteur(base, "apres"), n, "écriture à moitié faite");
    if n > 0 {
        assert_eq!(base.lire("charge").unwrap(), Some(charge(n)));
    }
    n
}

/// Pas un essai : le processus que `coupures` lance puis tue.
#[test]
fn ecrivain() {
    let Some(fichier) = std::env::var_os("KINESIS_ESSAI_BASE") else {
        return;
    };
    let base = Base::ouvrir(Path::new(&fichier)).unwrap();
    let debut = compteur(&base, "avant") + 1;
    for n in debut..debut + 100_000 {
        let texte = n.to_string();
        base.ecrire(&[("avant", &texte), ("charge", &charge(n)), ("apres", &texte)])
            .unwrap();
        println!("\nvalide {n}");
    }
}

#[test]
fn coupures() {
    let dossier = Dossier::new();
    let temporaire = dossier.0.join("tmp");
    std::fs::create_dir(&temporaire).unwrap();
    let mut hasard = Hasard(42);
    let mut valide = 0;
    for tour in 0..40 {
        let mut enfant = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ecrivain", "--nocapture"])
            .env("KINESIS_ESSAI_BASE", dossier.base())
            .env("TMPDIR", &temporaire)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let sortie = BufReader::new(enfant.stdout.take().unwrap());
        // Le lecteur suit jusqu'au bout : rien de ce qui a été annoncé n'est perdu.
        let lecteur = std::thread::spawn(move || {
            let lignes = sortie.lines().map_while(Result::ok);
            let valides = lignes.filter_map(|l| l.strip_prefix("valide ")?.parse().ok());
            valides.max()
        });
        std::thread::sleep(Duration::from_millis(15 + hasard.sous(90)));
        enfant.kill().unwrap();
        enfant.wait().unwrap();
        valide = lecteur.join().unwrap().unwrap_or(valide);

        let base = Base::ouvrir(&dossier.base()).unwrap();
        let n = coherente(&base);
        assert!(n >= valide, "tour {tour} : validé {valide}, retrouvé {n}");
        assert!(
            n <= valide + 1,
            "tour {tour} : validé {valide}, retrouvé {n}"
        );
        valide = n;
    }
    assert!(valide > 40, "trop peu d'écritures pour conclure : {valide}");
    println!("{valide} écritures, 40 coupures");
    // Aucune coupure n'a laissé de fichier temporaire.
    assert_eq!(std::fs::read_dir(&temporaire).unwrap().count(), 0);
    second_avis(&dossier.base());
}

/// Une panne de courant peut laisser un journal coupé n'importe où, ou dont
/// la fin est fausse : on doit retrouver un état passé, entier.
#[test]
fn journal_tronque_ou_abime() {
    let dossier = Dossier::new();
    let journal = |base: &Path| PathBuf::from(format!("{}-wal", base.display()));
    let base = Base::ouvrir(&dossier.base()).unwrap();
    for n in 1..=12_u64 {
        let texte = n.to_string();
        base.ecrire(&[("avant", &texte), ("charge", &charge(n)), ("apres", &texte)])
            .unwrap();
    }
    let donnees = std::fs::read(dossier.base()).unwrap();
    let entier = std::fs::read(journal(&dossier.base())).unwrap();
    assert!(entier.len() > 50_000, "le journal devrait être plein");

    let mut hasard = Hasard(7);
    let mut vus = std::collections::BTreeSet::new();
    for tour in 0..60 {
        let essai = dossier.0.join(format!("essai-{tour}.db"));
        let coupe = usize::try_from(hasard.sous(entier.len() as u64)).unwrap();
        let mut reste = entier.clone();
        if tour % 2 == 0 {
            reste.truncate(coupe);
        } else {
            // Des secteurs jamais écrits.
            let fin = (coupe + 512).min(reste.len());
            reste[coupe..fin].fill(0);
        }
        std::fs::write(&essai, &donnees).unwrap();
        std::fs::write(journal(&essai), &reste).unwrap();
        let n = coherente(&Base::ouvrir(&essai).unwrap());
        assert!(n <= 12);
        vus.insert(n);
        second_avis(&essai);
    }
    assert!(vus.len() > 5, "coupures trop peu variées : {vus:?}");
}

#[test]
fn ecritures_simultanees() {
    let dossier = Dossier::new();
    let base = Base::ouvrir(&dossier.base()).unwrap();
    // L'interface, l'IPC et deux autres : chacun son accès, tous la même clé
    // partagée en plus de la leur.
    std::thread::scope(|fils| {
        for fil in 0..4 {
            let acces = base.acces().unwrap();
            fils.spawn(move || {
                for n in 1..=50 {
                    let (cle, valeur) = (format!("fil-{fil}-{n}"), format!("{fil}:{n}"));
                    acces
                        .ecrire(&[
                            (&cle, &valeur),
                            ("partage.a", &valeur),
                            ("partage.b", &valeur),
                        ])
                        .unwrap();
                }
            });
        }
        let lecteur = base.acces().unwrap();
        fils.spawn(move || {
            for _ in 0..200 {
                lecteur.lire("partage.a").unwrap();
            }
        });
    });
    for fil in 0..4 {
        for n in 1..=50 {
            let valeur = base.lire(&format!("fil-{fil}-{n}")).unwrap();
            assert_eq!(valeur, Some(format!("{fil}:{n}")));
        }
    }
    assert_eq!(
        base.lire("partage.a").unwrap(),
        base.lire("partage.b").unwrap()
    );
    assert_eq!(base.controler().unwrap(), Vec::<String>::new());
    drop(base);
    second_avis(&dossier.base());
}

#[test]
fn migrations() {
    const UN: &str = "CREATE TABLE reglage (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)";
    const DEUX: &str = "ALTER TABLE reglage ADD COLUMN auteur TEXT NOT NULL DEFAULT 'inconnu'";
    const FAUSSE: &str = "ALTER TABLE absente ADD COLUMN rien TEXT";
    let dossier = Dossier::new();
    let ouvrir = |schema: &[&str]| Base::ouvrir_avec(&dossier.base(), schema);
    {
        let base = ouvrir(&[UN]).unwrap();
        base.ecrire(&[("bordure", "2")]).unwrap();
        assert_eq!(base.version().unwrap(), 1);
    }
    // Une étape qui échoue garde celles d'avant, et les réglages.
    assert!(matches!(ouvrir(&[UN, DEUX, FAUSSE]), Err(Erreur::Turso(_))));
    {
        let base = ouvrir(&[UN, DEUX]).unwrap();
        assert_eq!(base.version().unwrap(), 2);
        assert_eq!(base.lire("bordure").unwrap().as_deref(), Some("2"));
    }
    // Un Kinesis plus ancien ne touche pas à une base qu'il ne connaît pas.
    assert!(matches!(
        ouvrir(&[UN]),
        Err(Erreur::TropRecente { base: 2, connu: 1 })
    ));
    second_avis(&dossier.base());
}

#[test]
fn un_autre_processus_est_refuse() {
    let dossier = Dossier::new();
    let _base = Base::ouvrir(&dossier.base()).unwrap();
    let sortie = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "ecrivain", "--nocapture"])
        .env("KINESIS_ESSAI_BASE", dossier.base())
        .output()
        .unwrap();
    assert!(!sortie.status.success());
}
