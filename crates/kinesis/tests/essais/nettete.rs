//! The size of the cells, and the sharpness: a pixel drawn by a client falls
//! on one pixel of the screen.

use kinesis_ipc::Demande;

use crate::banc::{Banc, Image, wait_for};

/// Looks for a client's image in the view, to the pixel and with no
/// tolerance.
fn find_image(vue: &Image, client: &Image, autour: (i32, i32)) -> Option<(i32, i32)> {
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

/// Three nested Kinesis serve as clients: each one knows how to tell, to the
/// pixel, the image it rendered.
fn sharp(taille: &str, echelle: f64) {
    let banc = Banc::sized(taille, "");
    for rang in 2..=4 {
        banc.request(&Demande::Lancer(vec![env!("CARGO_BIN_EXE_kinesis").into()]));
        wait_for("la fenêtre imbriquée est là", || {
            banc.state().fenetres.len() == rang - 1
        });
    }
    let imbrique = |rang: usize| {
        let socket = banc.dossier.join(format!("kinesis-wayland-{rang}.sock"));
        let fichier = banc.dossier.join("client.png");
        let demande = Demande::Capture(fichier.clone());
        kinesis_ipc::request(&socket, &demande).unwrap();
        Image::load(&fichier)
    };
    let places: Vec<_> = banc.state().fenetres.iter().map(|f| f.position).collect();
    for (rang, (x, y)) in places.into_iter().enumerate() {
        let au_pixel = |v: i32| (f64::from(v) * echelle).round() as i32;
        wait_for(&format!("la fenêtre {rang} nette à {taille}"), || {
            let client = imbrique(rang + 2);
            find_image(&banc.capture(), &client, (au_pixel(x), au_pixel(y))).is_some()
        });
    }
}

#[test]
fn sharp_at_scale_1() {
    sharp("1280x800", 1.0);
}

#[test]
fn sharp_at_fractional_scale() {
    sharp("1920x1080@1.25", 1.25);
    sharp("2560x1440@1.5", 1.5);
}

#[test]
fn a_larger_monitor_centers_the_cell_without_stretching_it() {
    // The main monitor is 1280 × 800; this one, 1600 × 1000.
    let banc = Banc::sized("1600x1000", "case = { 1280, 800 },");
    let _a = banc.tile("a");
    assert_eq!(banc.place("a"), [22, 22, 1236, 756]);
    wait_for("la vue est centrée", || {
        !banc.state().en_mouvement && banc.state().camera == (-160.0, -100.0)
    });
    let (bleu, orange) = ([0x20, 0x60, 0xa0], [0xff, 0xa0, 0x40]);
    let image = banc.capture();
    let coin = |x: u32, y: u32| image.pixel(160 + x, 100 + y);
    assert_eq!((coin(22, 22), coin(30, 30)), (orange, bleu));
    assert_eq!((coin(1257, 777), coin(1250, 770)), (orange, bleu));
    assert_eq!(coin(20, 20), [0x73, 0xed, 0xc2], "la bordure");
    // The mouse aims right: this corner of the window is no longer under it
    // if the offset is forgotten.
    banc.alt(&[47]);
    let [x, y, _, _] = banc.place("a");
    let _b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    for bouton in [None, Some(true), Some(false)] {
        banc.request(&Demande::Souris {
            x: f64::from(160 + x + 3),
            y: f64::from(100 + y + 3),
            bouton,
        });
    }
    assert_eq!(banc.active().as_deref(), Some("a"));
    // The screen next door centers the same way.
    banc.alt(&[3]);
    wait_for("la vue est arrivée", || !banc.state().en_mouvement);
    assert_eq!(banc.state().camera, (1400.0 - 160.0, -100.0));
}
