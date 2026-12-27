//! The entry of the login screen (QUO-2): its installer puts down what it
//! says, touches nothing else, and takes everything back.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn files(dossier: &Path) -> Vec<PathBuf> {
    let mut trouves = Vec::new();
    for entree in fs::read_dir(dossier).unwrap() {
        let chemin = entree.unwrap().path();
        if chemin.is_dir() {
            trouves.extend(files(&chemin));
        } else {
            trouves.push(chemin);
        }
    }
    trouves.sort();
    trouves
}

/// A copy of hyprdesk left in the system, older, must not come before the one
/// the user installed: seen on a real machine (QUO-18).
#[test]
fn the_launcher_prefers_the_hyprdesk_of_the_user() {
    let lanceur = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../session/kinesis-hyprdesk");
    let dossier = std::env::temp_dir().join(format!("kinesis-lanceur-{}", std::process::id()));
    let programme = |chemin: &str, texte: &str| {
        let chemin = dossier.join(chemin);
        fs::create_dir_all(chemin.parent().unwrap()).unwrap();
        fs::write(&chemin, format!("#!/bin/sh\n{texte}\n")).unwrap();
        fs::set_permissions(&chemin, fs::Permissions::from_mode(0o755)).unwrap();
    };
    programme("kinesis/kinesis", "command -v hyprctl hyprdesk");
    programme("kinesis/hyprctl", "");
    programme("systeme/hyprctl", "");
    programme("systeme/hyprdesk", "");
    programme("maison/.local/bin/hyprdesk", "");
    let systeme = dossier.join("systeme");
    let statut = Command::new(lanceur)
        .env("KINESIS_DOSSIER", dossier.join("kinesis"))
        .env("HOME", dossier.join("maison"))
        .env("XDG_STATE_HOME", dossier.join("etat"))
        .env("PATH", format!("{}:/usr/bin", systeme.display()))
        .status()
        .unwrap();
    assert!(statut.success());
    let journal = fs::read_to_string(dossier.join("etat/kinesis/session.log")).unwrap();
    let attendu = ["kinesis/hyprctl", "maison/.local/bin/hyprdesk"]
        .map(|programme| dossier.join(programme).display().to_string());
    assert_eq!(journal.lines().collect::<Vec<_>>(), attendu);
    fs::remove_dir_all(dossier).unwrap();
}

#[test]
fn the_entry_comes_and_goes_beside_the_others() {
    let session = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../session");
    let dossier = std::env::temp_dir().join(format!("kinesis-entree-{}", std::process::id()));
    let (racine, programmes) = (dossier.join("racine"), dossier.join("programmes"));
    let entrees = racine.join("usr/share/wayland-sessions");
    fs::create_dir_all(&entrees).unwrap();
    fs::create_dir_all(&programmes).unwrap();
    fs::write(entrees.join("hyprdesk.desktop"), "celle d'Hyprland").unwrap();
    let installer = |arguments: &[&str]| {
        Command::new(session.join("installer.sh"))
            .args(arguments)
            .env("RACINE", &racine)
            .env("PROGRAMMES", &programmes)
            .output()
            .unwrap()
    };

    // Without the programs, no entry that would lead nowhere.
    let avant = files(&racine);
    assert!(!installer(&[]).status.success());
    assert_eq!(files(&racine), avant);

    for nom in ["kinesis", "hyprctl"] {
        fs::write(programmes.join(nom), "").unwrap();
        fs::set_permissions(programmes.join(nom), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Twice: the second one is an update.
    for _ in 0..2 {
        let sortie = installer(&[]);
        assert!(sortie.status.success(), "{sortie:?}");
    }
    let entree = fs::read_to_string(entrees.join("kinesis-hyprdesk.desktop")).unwrap();
    for cle in ["Exec=", "TryExec="] {
        let programme = entree.lines().find_map(|ligne| ligne.strip_prefix(cle));
        let programme = racine.join(programme.unwrap().trim_start_matches('/'));
        let droits = fs::metadata(&programme).unwrap().permissions().mode();
        assert_eq!(droits & 0o111, 0o111, "{}", programme.display());
    }
    assert_eq!(files(&racine).len(), avant.len() + 5);

    assert!(installer(&["--retirer"]).status.success());
    assert_eq!(files(&racine), avant);
    let ancienne = fs::read_to_string(entrees.join("hyprdesk.desktop")).unwrap();
    assert_eq!(ancienne, "celle d'Hyprland");
    fs::remove_dir_all(dossier).unwrap();
}
