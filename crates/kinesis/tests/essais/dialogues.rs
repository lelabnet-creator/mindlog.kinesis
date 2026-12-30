//! The file choosers and the menus of real applications.

use std::fs;
use std::path::Path;

use kinesis_banc::SESSION;
use kinesis_ipc::{Demande, EtatFenetre, Fenetre};

use crate::banc::{Application, Banc, VUE, wait_for};

const ENTREE: u32 = 28;

fn click(banc: &Banc, (x, y): (i32, i32)) {
    for bouton in [None, Some(true), Some(false)] {
        banc.request(&Demande::Souris {
            x: x.into(),
            y: y.into(),
            bouton,
        });
    }
}

fn center(f: &Fenetre) -> (i32, i32) {
    (f.position.0 + f.taille.0 / 2, f.position.1 + f.taille.1 / 2)
}

fn save_capture(banc: &Banc, nom: &str) {
    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        std::thread::sleep(std::time::Duration::from_millis(300));
        banc.capture();
        let image = Path::new(&ou).join(format!("{nom}.png"));
        fs::copy(banc.dossier.join("capture.png"), image).unwrap();
    }
}

/// `champ`: the height of the input field in the window.
fn try_dialog(nom: &str, champ: i32) {
    let banc = Banc::new();
    // A neighbor on the left: the parent is at the right edge, not in the
    // middle.
    let _voisine = banc.tile("voisine");
    let script = format!("{SESSION}/{nom}.py");
    let Some(application) = Application::launch(&banc, nom, &["python3", &script]) else {
        return;
    };
    let parent = application.window("le parent s'ouvre", &|f| {
        f.titre == "parent" && f.active && f.etat == EtatFenetre::Rangee
    });
    let (droite, bas) = (
        parent.position.0 + parent.taille.0,
        parent.position.1 + parent.taille.1,
    );

    // The menu: opened at the bottom right corner, it stays whole within
    // the view.
    let avec_menu = |f: &Fenetre| f.titre == "parent" && !f.menus.is_empty();
    wait_for("la liste se déroule", || {
        click(&banc, (droite - 30, bas - 15));
        std::thread::sleep(std::time::Duration::from_millis(200));
        banc.state().fenetres.iter().any(avec_menu)
    });
    let ouvert = application.window("le menu a sa taille", &|f| {
        avec_menu(f) && f.menus[0].1.1 > 30
    });
    save_capture(&banc, &format!("{nom}-menu"));
    let ((x, y), (l, h)) = ouvert.menus[0];
    assert!(
        x >= 0 && y >= 0 && x + l <= VUE.0 && y + h <= VUE.1,
        "le menu dépasse : {:?}",
        ouvert.menus
    );
    assert!(ouvert.active, "le clavier est au menu de cette fenêtre");
    // A click elsewhere closes it.
    click(&banc, (parent.position.0 + 200, parent.position.1 + 200));
    application.window("le menu se ferme", &|f| {
        f.titre == "parent" && f.menus.is_empty()
    });

    // The same with a finger: it opens the menu, and closes it from the
    // window of another program.
    let toucher = |x: i32, y: i32| {
        let place = (
            f64::from(x) / f64::from(VUE.0),
            f64::from(y) / f64::from(VUE.1),
        );
        for place in [Some(place), None] {
            banc.request(&Demande::Toucher { doigt: 0, place });
        }
    };
    wait_for("la liste se déroule au doigt", || {
        toucher(droite - 30, bas - 15);
        std::thread::sleep(std::time::Duration::from_millis(200));
        banc.state().fenetres.iter().any(avec_menu)
    });
    toucher(parent.position.0 / 2, parent.position.1 + 100);
    application.window("le doigt ferme le menu", &|f| {
        f.titre == "parent" && f.menus.is_empty()
    });

    // The file chooser, centered on its parent.
    click(&banc, (parent.position.0 + 100, parent.position.1 + champ));
    banc.request(&Demande::Touches(vec![ENTREE]));
    let dialogue = application.window("le sélecteur s'ouvre", &|f| f.titre == "fichiers");
    assert_eq!(dialogue.etat, EtatFenetre::Flottante);
    std::thread::sleep(std::time::Duration::from_millis(300));
    save_capture(&banc, nom);
    let dialogue = application.window("le sélecteur est actif", &|f| {
        f.titre == "fichiers" && f.active
    });
    let (a, b) = (center(&dialogue), center(&parent));
    // Too wide for its parent, it is brought back within the screen,
    // two-pixel border included.
    let bute = dialogue.position.0 + dialogue.taille.0 == VUE.0 - 2;
    assert!(
        (a.0 - b.0).abs() <= 1 || bute,
        "{dialogue:?} sur {parent:?}"
    );
    assert!((a.1 - b.1).abs() <= 1, "{dialogue:?} sur {parent:?}");
    println!("{nom} : {dialogue:?}");
}

#[test]
fn gtk4() {
    // Below the title bar that GTK draws.
    try_dialog("dialogue_gtk4", 56);
}

#[test]
fn qt6() {
    try_dialog("dialogue_qt6", 15);
}
