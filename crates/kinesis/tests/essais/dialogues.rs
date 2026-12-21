//! Les sélecteurs de fichiers et les menus de vraies applications.

use std::fs;
use std::path::Path;

use kinesis_banc::SESSION;
use kinesis_ipc::{Demande, EtatFenetre, Fenetre};

use crate::banc::{Application, Banc, VUE, attendre};

const ENTREE: u32 = 28;

fn cliquer(banc: &Banc, (x, y): (i32, i32)) {
    for bouton in [None, Some(true), Some(false)] {
        banc.demander(&Demande::Souris {
            x: x.into(),
            y: y.into(),
            bouton,
        });
    }
}

fn milieu(f: &Fenetre) -> (i32, i32) {
    (f.position.0 + f.taille.0 / 2, f.position.1 + f.taille.1 / 2)
}

fn garder(banc: &Banc, nom: &str) {
    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        std::thread::sleep(std::time::Duration::from_millis(300));
        banc.capture();
        let image = Path::new(&ou).join(format!("{nom}.png"));
        fs::copy(banc.dossier.join("capture.png"), image).unwrap();
    }
}

/// `champ` : la hauteur du champ de saisie dans la fenêtre.
fn essayer(nom: &str, champ: i32) {
    let banc = Banc::new();
    // Une voisine à gauche : le parent est au bord droit, pas au milieu.
    let _voisine = banc.tuile("voisine");
    let script = format!("{SESSION}/{nom}.py");
    let Some(application) = Application::lancer(&banc, nom, &["python3", &script]) else {
        return;
    };
    let parent = application.fenetre("le parent s'ouvre", &|f| {
        f.titre == "parent" && f.active && f.etat == EtatFenetre::Rangee
    });
    let (droite, bas) = (
        parent.position.0 + parent.taille.0,
        parent.position.1 + parent.taille.1,
    );

    // Le menu : ouvert au coin bas droit, il reste entier dans la vue.
    let avec_menu = |f: &Fenetre| f.titre == "parent" && !f.menus.is_empty();
    attendre("la liste se déroule", || {
        cliquer(&banc, (droite - 30, bas - 15));
        std::thread::sleep(std::time::Duration::from_millis(200));
        banc.etat().fenetres.iter().any(avec_menu)
    });
    let ouvert = application.fenetre("le menu a sa taille", &|f| {
        avec_menu(f) && f.menus[0].1.1 > 30
    });
    garder(&banc, &format!("{nom}-menu"));
    let ((x, y), (l, h)) = ouvert.menus[0];
    assert!(
        x >= 0 && y >= 0 && x + l <= VUE.0 && y + h <= VUE.1,
        "le menu dépasse : {:?}",
        ouvert.menus
    );
    assert!(ouvert.active, "le clavier est au menu de cette fenêtre");
    // Un clic ailleurs le ferme.
    cliquer(&banc, (parent.position.0 + 200, parent.position.1 + 200));
    application.fenetre("le menu se ferme", &|f| {
        f.titre == "parent" && f.menus.is_empty()
    });

    // Le sélecteur de fichiers, centré sur son parent.
    cliquer(&banc, (parent.position.0 + 100, parent.position.1 + champ));
    banc.demander(&Demande::Touches(vec![ENTREE]));
    let dialogue = application.fenetre("le sélecteur s'ouvre", &|f| f.titre == "fichiers");
    assert_eq!(dialogue.etat, EtatFenetre::Flottante);
    std::thread::sleep(std::time::Duration::from_millis(300));
    garder(&banc, nom);
    let dialogue = application.fenetre("le sélecteur est actif", &|f| {
        f.titre == "fichiers" && f.active
    });
    let (a, b) = (milieu(&dialogue), milieu(&parent));
    // Trop large pour son parent, il est ramené dans l'écran, bordure de deux
    // pixels comprise.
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
    // Sous la barre de titre que GTK dessine.
    essayer("dialogue_gtk4", 56);
}

#[test]
fn qt6() {
    essayer("dialogue_qt6", 15);
}
