//! What one asks of a layout by a message: balance the tree, weigh a window,
//! set a width in pixels, show the neighbors (DISP-7).

use kinesis_core::tuiles::{Ajustement, Largeur, Orientation, Rangement, Regles};
use kinesis_core::{Ecran, Fenetre, Marges, Point, Rect};

const ZONE: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

fn rules(rangement: Rangement) -> Regles {
    Regles {
        rangement,
        bordure: 0.0,
        entre: 0.0.into(),
        autour: 0.0.into(),
        ..Regles::default()
    }
}

/// Windows 1 to `combien`, opened at the far corner: each after the last.
fn open_all(regles: &Regles, combien: u64) -> Ecran {
    let mut ecran = Ecran::new(ZONE, Marges::default(), regles);
    for fenetre in 1..=combien {
        let coin = Point {
            x: ZONE.right() - 1.0,
            y: ZONE.bottom() - 1.0,
        };
        ecran.open(Fenetre(fenetre), coin, regles, true);
    }
    ecran
}

fn tile(ecran: &Ecran, fenetre: u64) -> Rect {
    let tuiles = ecran.brut_tuiles();
    let trouvee = tuiles.iter().find(|(f, _)| *f == Fenetre(fenetre));
    trouvee.unwrap().1
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.6, "{a} au lieu de {b}");
}

fn heights<const N: usize>(ecran: &Ecran, fenetres: [u64; N]) -> [f64; N] {
    fenetres.map(|f| tile(ecran, f).h.round())
}

#[test]
fn a_balanced_tree_gives_everyone_the_same_area() {
    let mut regles = rules(Rangement::Dwindle);
    regles.dwindle.garder_sens = true;
    for combien in 2..=12 {
        let mut ecran = open_all(&regles, combien);
        ecran.handle_message("balance", &regles).unwrap();
        let aire = ZONE.l * ZONE.h / combien as f64;
        for fenetre in 1..=combien {
            let tuile = tile(&ecran, fenetre);
            let ecart = (tuile.l * tuile.h / aire - 1.0).abs();
            assert!(ecart < 0.001, "{combien} fenêtres, {fenetre} : {tuile:?}");
        }
    }
}

#[test]
fn the_ratios_go_back_to_the_setting() {
    let mut regles = rules(Rangement::Dwindle);
    regles.dwindle.garder_sens = true;
    let mut ecran = open_all(&regles, 5);
    let avant = ecran.brut_tuiles();
    ecran.handle_message("balance", &regles).unwrap();
    ecran.resize((90.0, -70.0), None, &regles);
    assert_ne!(ecran.brut_tuiles(), avant);
    ecran.handle_message("resetratios", &regles).unwrap();
    assert_eq!(ecran.brut_tuiles(), avant);
    // Nothing to balance on an empty screen, and nothing to complain about.
    let mut vide = open_all(&regles, 0);
    assert!(vide.handle_message("balance", &regles).is_ok());
}

#[test]
fn a_weight_is_a_share_of_the_column() {
    for fine in [true, false] {
        let mut regles = rules(Rangement::Maitre);
        regles.maitre.redimension_fine = fine;
        let mut ecran = open_all(&regles, 4);
        ecran.focus(Fenetre(3));
        assert_eq!(heights(&ecran, [1, 2, 3, 4]), [1080.0, 360.0, 360.0, 360.0]);
        ecran.handle_message("weight exact 1.5", &regles).unwrap();
        assert_eq!(heights(&ecran, [1, 2, 3, 4]), [1080.0, 270.0, 540.0, 270.0]);
        // Asked again, nothing moves.
        ecran.handle_message("weight exact 1.5", &regles).unwrap();
        assert_eq!(heights(&ecran, [2, 3, 4]), [270.0, 540.0, 270.0]);
        ecran.handle_message("weight -0.5", &regles).unwrap();
        assert_eq!(heights(&ecran, [2, 3, 4]), [360.0, 360.0, 360.0]);
        // Nobody goes under a fifth of the average.
        ecran.handle_message("weight exact 50", &regles).unwrap();
        // Without fine resizing, the last keeps a tenth of what is left.
        let [deux, trois] = if fine { [936.0, 72.0] } else { [907.0, 101.0] };
        assert_eq!(heights(&ecran, [2, 3, 4]), [72.0, deux, trois]);
        ecran.handle_message("weight reset", &regles).unwrap();
        assert_eq!(heights(&ecran, [2, 3, 4]), [360.0, 360.0, 360.0]);
        // The lone master has nobody to share with.
        ecran.focus(Fenetre(1));
        assert!(ecran.handle_message("weight +0.1", &regles).is_err());
        assert!(ecran.handle_message("weight gros", &regles).is_err());
    }
}

#[test]
fn a_weight_follows_the_orientation() {
    let mut regles = rules(Rangement::Maitre);
    regles.maitre.orientation = Orientation::Haut;
    let mut ecran = open_all(&regles, 3);
    ecran.focus(Fenetre(2));
    ecran.handle_message("weight exact 1.5", &regles).unwrap();
    near(tile(&ecran, 2).l, 1440.0);
    near(tile(&ecran, 3).l, 480.0);
    // Around the center, only the same side counts.
    regles.maitre.orientation = Orientation::Centre;
    let mut ecran = open_all(&regles, 5);
    ecran.focus(Fenetre(2));
    let avant = heights(&ecran, [3, 5]);
    ecran.handle_message("weight exact 1.5", &regles).unwrap();
    assert_eq!(heights(&ecran, [2, 4]), [810.0, 270.0]);
    assert_eq!(heights(&ecran, [3, 5]), avant);
}

#[test]
fn a_width_in_pixels_holds_on_another_screen() {
    let mut regles = rules(Rangement::Defilant);
    regles.defilant.largeur = Largeur::Pixels(800.0);
    let mut ecran = open_all(&regles, 3);
    near(tile(&ecran, 1).l, 800.0);
    let grand = Rect::new(0.0, 0.0, 2560.0, 1440.0);
    ecran.relayout(grand, Marges::default(), &regles);
    near(tile(&ecran, 1).l, 800.0);
    ecran.focus(Fenetre(2));
    ecran.handle_message("colresize +50px", &regles).unwrap();
    near(tile(&ecran, 2).l, 850.0);
    // A share is a share again.
    ecran.handle_message("colresize 0.25", &regles).unwrap();
    ecran.relayout(ZONE, Marges::default(), &regles);
    near(tile(&ecran, 2).l, 480.0);
    near(tile(&ecran, 1).l, 800.0);
    // Wider than the screen: as wide as the screen.
    ecran.handle_message("colresize 5000px", &regles).unwrap();
    near(tile(&ecran, 2).l, 1920.0);
}

#[test]
fn the_list_of_widths_takes_pixels() {
    let mut regles = rules(Rangement::Defilant);
    regles.defilant.largeurs = "0.25, 700px, 0.5".to_owned();
    let mut ecran = open_all(&regles, 3);
    for attendue in [480.0, 700.0, 960.0, 480.0] {
        ecran.handle_message("colresize +conf", &regles).unwrap();
        near(tile(&ecran, 3).l, attendue);
    }
    ecran.handle_message("colresize -conf", &regles).unwrap();
    near(tile(&ecran, 3).l, 960.0);
}

#[test]
fn smart_centers_only_what_cannot_stand_beside_another() {
    let mut regles = rules(Rangement::Defilant);
    regles.defilant.ajustement = Ajustement::SELON_LA_PLACE;
    let mut ecran = open_all(&regles, 4);
    for fenetre in 1..=4 {
        ecran.focus_dispatch(Fenetre(fenetre));
        let tuile = tile(&ecran, fenetre);
        assert!(tuile.x == 0.0 || tuile.right() == ZONE.right(), "{tuile:?}");
    }
    regles.defilant.largeur = 0.7.into();
    let mut ecran = open_all(&regles, 4);
    for fenetre in [2, 3] {
        ecran.focus_dispatch(Fenetre(fenetre));
        near(tile(&ecran, fenetre).center().x, 960.0);
    }
    // At both ends, no emptiness.
    ecran.focus_dispatch(Fenetre(1));
    near(tile(&ecran, 1).x, 0.0);
    ecran.focus_dispatch(Fenetre(4));
    near(tile(&ecran, 4).right(), 1920.0);
}

#[test]
fn the_neighbors_of_the_active_column_show() {
    for (largeur, methode) in [(0.5, 1), (0.7, 1), (1.0, 1), (1.0, 2)] {
        let mut regles = rules(Rangement::Defilant);
        regles.defilant.largeur = largeur.into();
        regles.defilant.ajustement = methode;
        regles.defilant.apercu = 24.0;
        let mut ecran = open_all(&regles, 4);
        for fenetre in [1, 2, 3, 4, 3, 2, 1] {
            ecran.focus_dispatch(Fenetre(fenetre));
            let quoi = format!("largeur {largeur}, méthode {methode}, fenêtre {fenetre}");
            let active = tile(&ecran, fenetre);
            assert!(
                active.x > -0.6 && active.right() < 1920.6,
                "{quoi} {active:?}"
            );
            if fenetre > 1 {
                assert!(tile(&ecran, fenetre - 1).right() > 23.4, "{quoi}");
            } else {
                near(active.x, 0.0);
            }
            if fenetre < 4 {
                assert!(tile(&ecran, fenetre + 1).x < 1920.0 - 23.4, "{quoi}");
            } else {
                near(active.right(), 1920.0);
            }
        }
    }
    // Two columns that fit leave nothing to announce: nothing changes.
    let mut regles = rules(Rangement::Defilant);
    regles.defilant.apercu = 24.0;
    let ecran = open_all(&regles, 2);
    near(tile(&ecran, 1).x, 0.0);
    near(tile(&ecran, 2).x, 960.0);
}

#[test]
fn monocle_goes_by_number_by_memory_and_stops_at_the_end() {
    let mut regles = rules(Rangement::Monocle);
    let mut ecran = open_all(&regles, 4);
    let va = |ecran: &mut Ecran, message: &str, regles: &Regles| {
        let fait = ecran.handle_message(message, regles).is_ok();
        let (fenetre, rang, total, _) = ecran.monocle_position().unwrap();
        assert_eq!((fenetre.0, total), (rang as u64, 4));
        assert_eq!(ecran.active(), Some(fenetre));
        fait.then_some(fenetre.0)
    };
    assert_eq!(va(&mut ecran, "focus 2", &regles), Some(2));
    assert_eq!(va(&mut ecran, "focus last", &regles), Some(4));
    assert_eq!(va(&mut ecran, "focus last", &regles), Some(2));
    assert_eq!(va(&mut ecran, "focus -1", &regles), Some(4));
    for refusee in ["focus 0", "focus 5", "focus -5", "focus", "focus deux"] {
        assert_eq!(va(&mut ecran, refusee, &regles), None, "{refusee}");
    }
    assert_eq!(va(&mut ecran, "cyclenext noloop", &regles), Some(4));
    assert_eq!(va(&mut ecran, "cyclenext", &regles), Some(1));
    regles.monocle.boucle = false;
    assert_eq!(va(&mut ecran, "cycleprev", &regles), Some(1));
    assert_eq!(va(&mut ecran, "cyclenext", &regles), Some(2));
    // The one that closes gives way to the one seen before.
    ecran.close(Fenetre(2), &regles);
    assert_eq!(ecran.active(), Some(Fenetre(1)));
    // Alone, there is none before.
    let mut seule = open_all(&regles, 1);
    seule.handle_message("focus last", &regles).unwrap();
    assert_eq!(seule.active(), Some(Fenetre(1)));
}
