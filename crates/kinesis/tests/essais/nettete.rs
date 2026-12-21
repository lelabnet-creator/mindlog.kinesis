//! La taille des cases, et la netteté : un pixel dessiné par un client tombe
//! sur un pixel de l'écran.

use kinesis_ipc::Demande;

use crate::banc::{Banc, Image, attendre};

/// Cherche l'image d'un client dans la vue, au pixel près et sans tolérance.
fn retrouver(vue: &Image, client: &Image, autour: (i32, i32)) -> Option<(i32, i32)> {
    let ligne = |image: &Image, x: i32, y: i32, largeur: u32| {
        let debut = (y as usize * image.largeur as usize + x as usize) * 4;
        image.pixels[debut..debut + largeur as usize * 4].to_vec()
    };
    (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (autour.0 + dx, autour.1 + dy)))
        .find(|&(x, y)| {
            (0..client.hauteur as i32).all(|j| {
                ligne(vue, x, y + j, client.largeur) == ligne(client, 0, j, client.largeur)
            })
        })
}

/// Trois Kinesis imbriqués servent de clients : chacun sait dire, au pixel,
/// l'image qu'il a rendue.
fn nette(taille: &str, echelle: f64) {
    let banc = Banc::regle(taille, "");
    for rang in 2..=4 {
        banc.demander(&Demande::Lancer(vec![env!("CARGO_BIN_EXE_kinesis").into()]));
        attendre("la fenêtre imbriquée est là", || {
            banc.etat().fenetres.len() == rang - 1
        });
    }
    let imbrique = |rang: usize| {
        let socket = banc.dossier.join(format!("kinesis-wayland-{rang}.sock"));
        let fichier = banc.dossier.join("client.png");
        let demande = Demande::Capture(fichier.clone());
        kinesis_ipc::demander(&socket, &demande).unwrap();
        Image::lire(&fichier)
    };
    let places: Vec<_> = banc.etat().fenetres.iter().map(|f| f.position).collect();
    for (rang, (x, y)) in places.into_iter().enumerate() {
        let au_pixel = |v: i32| (f64::from(v) * echelle).round() as i32;
        attendre(&format!("la fenêtre {rang} nette à {taille}"), || {
            let client = imbrique(rang + 2);
            retrouver(&banc.capture(), &client, (au_pixel(x), au_pixel(y))).is_some()
        });
    }
}

#[test]
fn net_a_l_echelle_1() {
    nette("1280x800", 1.0);
}

#[test]
fn net_en_echelle_fractionnaire() {
    nette("1920x1080@1.25", 1.25);
    nette("2560x1440@1.5", 1.5);
}

#[test]
fn un_moniteur_plus_grand_centre_la_case_sans_l_etirer() {
    // Le moniteur principal fait 1280 × 800 ; celui-ci, 1600 × 1000.
    let banc = Banc::regle("1600x1000", "case = { 1280, 800 },");
    let _a = banc.tuile("a");
    assert_eq!(banc.place("a"), [22, 22, 1236, 756]);
    attendre("la vue est centrée", || {
        !banc.etat().en_mouvement && banc.etat().camera == (-160.0, -100.0)
    });
    let (bleu, orange) = ([0x20, 0x60, 0xa0], [0xff, 0xa0, 0x40]);
    let image = banc.capture();
    let coin = |x: u32, y: u32| image.pixel(160 + x, 100 + y);
    assert_eq!((coin(22, 22), coin(30, 30)), (orange, bleu));
    assert_eq!((coin(1257, 777), coin(1250, 770)), (orange, bleu));
    assert_eq!(coin(20, 20), [0x73, 0xed, 0xc2], "la bordure");
    // La souris vise juste : ce coin de la fenêtre n'est plus sous elle si le
    // décalage est oublié.
    banc.alt(&[47]);
    let [x, y, _, _] = banc.place("a");
    let _b = banc.tuile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    for bouton in [None, Some(true), Some(false)] {
        banc.demander(&Demande::Souris {
            x: f64::from(160 + x + 3),
            y: f64::from(100 + y + 3),
            bouton,
        });
    }
    assert_eq!(banc.active().as_deref(), Some("a"));
    // L'écran d'à côté se centre de même.
    banc.alt(&[3]);
    attendre("la vue est arrivée", || !banc.etat().en_mouvement);
    assert_eq!(banc.etat().camera, (1400.0 - 160.0, -100.0));
}
