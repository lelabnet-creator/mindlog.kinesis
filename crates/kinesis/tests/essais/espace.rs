//! Kinesis seen from the outside: its clients, its captures, its steering.

use std::fs;
use std::time::Duration;

use crate::banc::{Banc, Image, VUE, wait_for};
use kinesis_ipc::{Demande, Reponse};

#[test]
fn the_view_looks_like_the_reference() {
    let banc = Banc::new();
    let _fenetre = banc.window("essai", (400, 300));
    let image = banc.capture();
    image.compare("ecran", &banc.dossier.join("capture.png"));
}

#[test]
fn a_window_opens_centered_and_active() {
    let banc = Banc::new();
    let _fenetre = banc.window("essai", (400, 300));
    let etat = banc.state();
    let fenetre = &etat.fenetres[0];
    assert_eq!(fenetre.position, ((VUE.0 - 400) / 2, (VUE.1 - 300) / 2));
    assert!(fenetre.active);
}

#[test]
fn a_digit_leads_to_its_screen() {
    let banc = Banc::new();
    let _fenetre = banc.window("essai", (400, 300));
    // Alt + 2: the screen does not exist yet, it gets created on the right.
    banc.alt(&[3]);
    assert!(banc.state().en_mouvement);
    wait_for("la vue est arrivée", || !banc.state().en_mouvement);
    let etat = banc.state();
    assert_eq!(etat.ecran, (1, 0));
    assert_eq!(etat.camera, (f64::from(VUE.0) + 120.0, 0.0));
    // The window stayed at its place: we no longer see it from here.
    let milieu = |image: Image| image.pixel(VUE.0 as u32 / 2, VUE.1 as u32 / 2);
    assert_ne!(milieu(banc.capture()), [0x20, 0x60, 0xa0]);
    banc.request(&Demande::Ecran {
        colonne: 0,
        ligne: 0,
    });
    wait_for("la vue est revenue", || !banc.state().en_mouvement);
    assert_eq!(milieu(banc.capture()), [0x20, 0x60, 0xa0]);
}

#[test]
fn nothing_is_drawn_at_rest() {
    let banc = Banc::new();
    let _fenetre = banc.window("essai", (400, 300));
    std::thread::sleep(Duration::from_millis(300));
    let avant = banc.state().images;
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(banc.state().images, avant);
}

/// Where the dots of a layer stand, on their period: the brightest column of
/// this color channel along a row that crosses them.
fn dots(image: &Image, canal: usize, maille: u32) -> u32 {
    let clarte = |reste: u32| {
        let colonnes = (0..VUE.0 as u32 / maille).map(|rang| rang * maille + reste);
        colonnes
            .map(|x| u32::from(image.pixel(x, maille)[canal]))
            .sum::<u32>()
    };
    // A dot covers two columns: the pair says where it stands.
    let paire = |reste: u32| clarte(reste) + clarte((reste + 1) % maille);
    (0..maille).max_by_key(|reste| paire(*reste)).unwrap()
}

/// The two layers of the background (VIV-1): the near one slides with the
/// plan, the far one at its own speed, and once arrived nothing is drawn.
#[test]
fn the_background_slides_at_two_depths_then_rests() {
    // Each layer in its color, and a gap that is no multiple of their periods.
    let configuration = "kinesis.config({ espace = { ecart = 110 }, fond = { haut = '#000000', \
                         bas = '#000000', points_lointains = '#ff0000', \
                         points_proches = '#0000ff', force_contour = 0, parallaxe = 0.5 } })";
    let banc = Banc::with_config("1280x800", configuration);
    let (loin, pres) = (0, 2);
    let avant = banc.capture();
    let depart = (dots(&avant, loin, 64), dots(&avant, pres, 40));
    let images = banc.state().images;
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est arrivée", || {
        let etat = banc.state();
        etat.ecran == (1, 0) && !etat.en_mouvement
    });
    let etat = banc.state();
    assert_eq!(etat.camera, (1390.0, 0.0));
    assert!(
        etat.images > images + 5,
        "la vue a sauté au lieu de glisser"
    );
    let apres = banc.capture();
    // The view went 1390 pixels to the right: the dots go left by as much, or
    // by half of it, modulo their period.
    let recul =
        |depart: u32, distance: u32, maille: u32| (depart + maille - distance % maille) % maille;
    assert_eq!(dots(&apres, pres, 40), recul(depart.1, 1390, 40));
    assert_eq!(dots(&apres, loin, 64), recul(depart.0, 695, 64));
    // At rest again: not one image more.
    std::thread::sleep(Duration::from_millis(300));
    let images = banc.state().images;
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(banc.state().images, images);
}

#[test]
fn a_closing_client_frees_its_place() {
    let banc = Banc::new();
    let premiere = banc.window("premiere", (300, 200));
    let _seconde = banc.window("seconde", (300, 200));
    drop(premiere);
    wait_for("la fenêtre a disparu", || banc.state().fenetres.len() == 1);
    assert_eq!(banc.state().fenetres[0].application, "seconde");
}

#[test]
fn an_unreadable_request_is_refused() {
    use std::io::{Read, Write};
    let banc = Banc::new();
    let mut flux =
        std::os::unix::net::UnixStream::connect(banc.dossier.join("kinesis-wayland-1.sock"))
            .unwrap();
    flux.write_all(b"n'importe quoi\n").unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    assert!(
        matches!(serde_json::from_str(&reponse), Ok(Reponse::Erreur(_))),
        "{reponse}"
    );
    banc.state();
}

/// Drags the view with the mouse, Alt held, and returns the arrival screen.
fn drag(banc: &Banc, distance: f64, pause: Duration) -> (i32, i32) {
    const ALT: u32 = 56;
    let souris = |x: f64, bouton| {
        assert_eq!(
            banc.request(&Demande::Souris { x, y: 40.0, bouton }),
            Reponse::Fait
        );
    };
    let alt = |enfoncee| {
        banc.request(&Demande::Touche {
            code: ALT,
            enfoncee,
        })
    };
    alt(true);
    souris(1200.0, None);
    souris(1200.0, Some(true));
    for pas in 1..=10 {
        std::thread::sleep(Duration::from_millis(8));
        souris(1200.0 - distance * f64::from(pas) / 10.0, None);
    }
    // The view follows the mouse to the pixel.
    assert!((banc.state().camera.0 - distance).abs() < 0.5);
    std::thread::sleep(pause);
    souris(1200.0 - distance, Some(false));
    alt(false);
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    banc.state().ecran
}

#[test]
fn the_dragged_view_snaps_to_the_closest_screen() {
    // The screens are 1400 pixels apart.
    let arretee = Duration::from_millis(150);
    assert_eq!(drag(&Banc::new(), 600.0, arretee), (0, 0));
    assert_eq!(drag(&Banc::new(), 800.0, arretee), (1, 0));
}

#[test]
fn the_momentum_carries_the_view_farther() {
    // Same distance, too short at rest, but released in motion.
    assert_eq!(drag(&Banc::new(), 600.0, Duration::ZERO), (1, 0));
}

#[test]
fn a_gesture_stops_the_view_without_a_jump() {
    const ALT: u32 = 56;
    let banc = Banc::new();
    let alt = |enfoncee| {
        banc.request(&Demande::Touche {
            code: ALT,
            enfoncee,
        })
    };
    let souris = |x, bouton| banc.request(&Demande::Souris { x, y: 40.0, bouton });
    souris(600.0, None);
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est en chemin", || banc.state().camera.0 > 300.0);
    alt(true);
    let avant = banc.state().camera.0;
    souris(600.0, Some(true));
    let saisie = banc.state().camera.0;
    // At most the path of two frames between the two readings.
    assert!(
        saisie >= avant && saisie - avant < 200.0,
        "{avant} puis {saisie}"
    );
    assert!(saisie < 1400.0, "trop tard pour l'arrêter");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(banc.state().camera.0, saisie, "tenue, elle ne bouge plus");
    souris(550.0, None);
    assert!((banc.state().camera.0 - saisie - 50.0).abs() < 1e-6);
    std::thread::sleep(Duration::from_millis(100));
    souris(550.0, Some(false));
    alt(false);
    // The start happens from there, without going back.
    let mut releves = vec![saisie + 50.0];
    while banc.state().en_mouvement {
        releves.push(banc.state().camera.0);
    }
    let sens = (banc.state().camera.0 - releves[0]).signum();
    assert!(
        releves.windows(2).all(|r| (r[1] - r[0]) * sens > -1e-6),
        "{releves:?}"
    );
}

#[test]
fn a_click_activates_the_window() {
    let banc = Banc::new();
    let _dessous = banc.window("dessous", (600, 400));
    let _dessus = banc.window("dessus", (200, 100));
    assert_eq!(banc.active().as_deref(), Some("dessus"));
    // A point that only the large window covers.
    for bouton in [None, Some(true), Some(false)] {
        banc.request(&Demande::Souris {
            x: 360.0,
            y: 220.0,
            bouton,
        });
    }
    assert_eq!(banc.active().as_deref(), Some("dessous"));
}

#[test]
fn kinesis_opens_inside_kinesis() {
    let banc = Banc::new();
    banc.request(&Demande::Lancer(vec![env!("CARGO_BIN_EXE_kinesis").into()]));
    wait_for("la fenêtre imbriquée est affichée", || {
        let fenetres = banc.state().fenetres;
        fenetres
            .iter()
            .any(|f| f.application == "kinesis" && f.taille.0 > 1)
    });
    let imbrique = banc.dossier.join("kinesis-wayland-2.sock");
    let demander = |demande| kinesis_ipc::request(&imbrique, &demande).unwrap();
    // What the window shows is what the nested one draws.
    fs::write(
        banc.dossier.join("kinesis.lua"),
        fs::read_to_string(banc.dossier.join("kinesis.lua"))
            .unwrap()
            .replace("haut = \"#101214\"", "haut = \"#00ff00\""),
    )
    .unwrap();
    wait_for("l'image imbriquée arrive à l'écran", || {
        banc.capture().pixel(640, 200)[1] > 150
    });
    assert_eq!(demander(Demande::Quitter), Reponse::Fait);
    wait_for("la fenêtre imbriquée est partie", || {
        banc.state().fenetres.is_empty()
    });
}
