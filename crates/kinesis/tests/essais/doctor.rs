//! `kinesis doctor`: a bug report in one command, without any compositor
//! running. The report covers the sections a bug report needs, and the
//! journal can be asked in JSON.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

static RANG: AtomicU32 = AtomicU32::new(0);

/// One directory per test, wiped at the end: its own runtime directory, its
/// own configuration, no window system. The same isolation the bench gives,
/// without launching the compositor: doctor must work without one.
struct Isoloir {
    dossier: PathBuf,
}

impl Isoloir {
    fn new() -> Self {
        Self::with_configuration(include_str!("../../../../kinesis.lua"))
    }

    /// This configuration, and nothing else.
    fn with_configuration(configuration: &str) -> Self {
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let dossier =
            std::env::temp_dir().join(format!("kinesis-doctor-{}-{rang}", std::process::id()));
        fs::create_dir(&dossier).unwrap();
        fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
        Self { dossier }
    }

    fn run(&self, journal_json: bool) -> Output {
        let mut commande = Command::new(env!("CARGO_BIN_EXE_kinesis"));
        commande
            .arg("doctor")
            .env("XDG_RUNTIME_DIR", &self.dossier)
            .env("KINESIS_CONFIG", self.dossier.join("kinesis.lua"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY");
        if journal_json {
            // A filter of our own: the JSON lines must not depend on the
            // machine's `RUST_LOG`.
            commande
                .env("KINESIS_LOG_FORMAT", "json")
                .env("RUST_LOG", "info");
        }
        commande.output().unwrap()
    }
}

impl Drop for Isoloir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Every section of the report, even where this machine has nothing, and a
/// success: a missing thing is information, not a failure.
#[test]
fn doctor_covers_the_environment() {
    let isoloir = Isoloir::new();
    let sortie = isoloir.run(false);
    assert_eq!(sortie.status.code(), Some(0), "doctor doit réussir");
    let rapport = String::from_utf8(sortie.stdout).unwrap();
    for section in [
        "version",
        "modes",
        "configuration",
        "instance",
        "réglages",
        "journaux",
    ] {
        assert!(
            rapport.contains(section),
            "section {section} absente :\n{rapport}"
        );
    }
    for attendu in [
        "paquet compilé",
        "WAYLAND_DISPLAY",
        "/dev/dri",
        "KINESIS_CONFIG",
        "base de réglages",
        "kinesis check",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "rangement",
        "RUST_LOG",
        "Tracy",
    ] {
        assert!(
            rapport.contains(attendu),
            "« {attendu} » absent :\n{rapport}"
        );
    }
}

/// A faulty configuration is the information: the faults are reported, and
/// doctor still succeeds.
#[test]
fn doctor_reports_the_faults_without_failing() {
    let isoloir = Isoloir::with_configuration("hl.config({ reglage_inconnu = 1 })\n");
    let sortie = isoloir.run(false);
    assert_eq!(sortie.status.code(), Some(0));
    let rapport = String::from_utf8(sortie.stdout).unwrap();
    assert!(rapport.contains("faute"), "faute attendue :\n{rapport}");
}

/// `KINESIS_LOG_FORMAT=json`: one JSON line per event on the error output,
/// while the report stays readable on the standard one.
#[test]
fn doctor_says_it_in_json_when_asked() {
    let isoloir = Isoloir::new();
    let sortie = isoloir.run(true);
    assert_eq!(sortie.status.code(), Some(0));
    let journal = String::from_utf8(sortie.stderr).unwrap();
    assert!(
        !journal.trim().is_empty(),
        "aucun événement dans le journal"
    );
    for ligne in journal.lines() {
        let valeur: serde_json::Value = serde_json::from_str(ligne)
            .unwrap_or_else(|erreur| panic!("pas du JSON : {erreur}\n{ligne}"));
        assert!(valeur.is_object(), "pas un objet JSON : {ligne}");
    }
    let rapport = String::from_utf8(sortie.stdout).unwrap();
    assert!(
        rapport.contains("configuration"),
        "le rapport reste lisible :\n{rapport}"
    );
}
