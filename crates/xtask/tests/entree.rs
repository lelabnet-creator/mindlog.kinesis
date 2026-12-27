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
