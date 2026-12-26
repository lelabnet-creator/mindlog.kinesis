//! What every layout upholds, whatever the gestures.

use kinesis_core::tuiles::{Coin, Orientation, Rangement, Regles, SensBande};
use kinesis_core::{Ecran, Etat, Fenetre, Marges, Plein, Point, Rect, Sens};

const ZONE: Rect = Rect::new(100.0, -50.0, 1920.0, 1080.0);

struct Hasard(u64);

impl Hasard {
    fn below(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }

    fn real(&mut self, borne: f64) -> f64 {
        self.below(1 << 20) as f64 / f64::from(1 << 20) * borne
    }
}

/// The tiles cover the whole zone without overlapping.
fn assert_full_coverage(ecran: &Ecran, regles: &Regles, quoi: &str) {
    let nues = Regles {
        bordure: 0.0,
        entre: 0.0.into(),
        ..regles.clone()
    };
    let tuiles: Vec<Rect> = ecran
        .placements(&nues)
        .iter()
        .filter(|pose| pose.etat == Etat::Rangee)
        .map(|pose| pose.boite)
        .collect();
    if tuiles.is_empty() {
        return;
    }
    let aire: f64 = tuiles.iter().map(|t| t.l * t.h).sum();
    assert_eq!(aire, ZONE.l * ZONE.h, "{quoi} : {tuiles:?}");
    for (rang, a) in tuiles.iter().enumerate() {
        assert!(a.x >= ZONE.x && a.y >= ZONE.y, "{quoi} : {a:?} sort");
        assert!(a.right() <= ZONE.right() && a.bottom() <= ZONE.bottom());
        for b in &tuiles[rang + 1..] {
            let l = a.right().min(b.right()) - a.x.max(b.x);
            let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
            assert!(l <= 0.0 || h <= 0.0, "{quoi} : {a:?} et {b:?}");
        }
    }
}

fn shake(rangement: Rangement, graine: u64) {
    let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut regles = Regles {
        rangement,
        autour: 0.0.into(),
        ..Regles::default()
    };
    regles.dwindle.garder_sens = graine.is_multiple_of(2);
    regles.dwindle.redimension_fine = !graine.is_multiple_of(3);
    regles.maitre.redimension_fine = !graine.is_multiple_of(3);
    regles.maitre.orientation = [
        Orientation::Gauche,
        Orientation::Haut,
        Orientation::Droite,
        Orientation::Bas,
        Orientation::Centre,
    ][graine as usize % 5];
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    let mut ouvertes = Vec::new();
    for tour in 0..400 {
        let sens = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas][hasard.below(4) as usize];
        let souris = Point {
            x: ZONE.x + hasard.real(ZONE.l),
            y: ZONE.y + hasard.real(ZONE.h),
        };
        let geste = hasard.below(10);
        match geste {
            0..3 if ouvertes.len() < 9 => {
                ouvertes.push(Fenetre(tour));
                ecran.open(Fenetre(tour), souris, &regles, true);
            }
            3 if !ouvertes.is_empty() => {
                let rang = hasard.below(ouvertes.len() as u64) as usize;
                ecran.close(ouvertes.swap_remove(rang), &regles);
            }
            4 => {
                ecran.move_active(sens, &regles);
            }
            5 => {
                ecran.swap(sens, &regles);
            }
            6 | 7 => {
                let coin = (geste == 7).then(|| Coin {
                    gauche: hasard.below(2) == 0,
                    haut: hasard.below(2) == 0,
                });
                let d = (hasard.real(400.0) - 200.0, hasard.real(400.0) - 200.0);
                ecran.resize(d, coin, &regles);
            }
            8 => ecran.toggle_float((500.0, 400.0), souris, &regles),
            _ => {
                if let Some(voisine) = ecran.neighbor(sens) {
                    ecran.focus(voisine);
                }
            }
        }
        assert_eq!(ecran.placements(&regles).len(), ouvertes.len());
        assert_eq!(ecran.active().is_none(), ouvertes.is_empty());
        assert_full_coverage(&ecran, &regles, &format!("graine {graine}, tour {tour}"));
    }
}

#[test]
fn tiles_always_cover_the_screen() {
    for graine in 1..=60 {
        shake(Rangement::Dwindle, graine);
        shake(Rangement::Maitre, graine);
    }
}

/// The tiles of the tape, without gaps nor border.
fn bande(ecran: &Ecran) -> Vec<Rect> {
    ecran
        .brut_tuiles()
        .into_iter()
        .map(|(_, tuile)| tuile)
        .collect()
}

/// What the scrolling tape upholds: the columns stand side by side on one
/// rectangle (the tape), the rows of a column too, no tile is lost, and the
/// focused window is on screen.
fn assert_bande_continue(ecran: &Ecran, quoi: &str) {
    let tuiles = bande(ecran);
    if tuiles.is_empty() {
        return;
    }
    // No two tiles overlap.
    for (rang, a) in tuiles.iter().enumerate() {
        for b in &tuiles[rang + 1..] {
            let l = a.right().min(b.right()) - a.x.max(b.x);
            let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
            assert!(l <= 0.0 || h <= 0.0, "{quoi} : {a:?} et {b:?}");
        }
    }
    // The tiles fill their bounding box: the tape is one rectangle.
    let boite = tuiles.iter().fold(tuiles[0], |acc, t| Rect {
        x: acc.x.min(t.x),
        y: acc.y.min(t.y),
        l: acc.right().max(t.right()) - acc.x.min(t.x),
        h: acc.bottom().max(t.bottom()) - acc.y.min(t.y),
    });
    let aire: f64 = tuiles.iter().map(|t| t.l * t.h).sum();
    // The single-precision shares of the rows do not sum to one to the
    // last bit: a sliver of a thousandth of a pixel is no hole.
    if (aire - boite.l * boite.h).abs() > 1.0 {
        panic!("{quoi} : la bande a un trou : aire {aire} boite {boite:?} tuiles {tuiles:?}");
    }
}

/// The same gestures as `shake`, on the scrolling tape, with its own
/// invariants: the tape may run past the edges of the screen, where the
/// other layouts have nothing.
fn secoue_la_bande(graine: u64) {
    let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut regles = Regles {
        rangement: Rangement::Defilant,
        autour: 0.0.into(),
        ..Regles::default()
    };
    regles.defilant.sens = [
        SensBande::Droite,
        SensBande::Gauche,
        SensBande::Bas,
        SensBande::Haut,
    ][graine as usize % 4];
    regles.defilant.largeur = [0.5, 0.3, 0.7][graine as usize % 3];
    regles.defilant.ajustement = (graine % 2) as u8;
    regles.defilant.suivre_focus = [0, 1, 2][graine as usize % 3];
    regles.defilant.plein_sur_une_colonne = graine.is_multiple_of(3);
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    let mut ouvertes = Vec::new();
    for tour in 0..400 {
        let sens = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas][hasard.below(4) as usize];
        let souris = Point {
            x: ZONE.x + hasard.real(ZONE.l),
            y: ZONE.y + hasard.real(ZONE.h),
        };
        let geste = hasard.below(10);
        match geste {
            0..3 if ouvertes.len() < 9 => {
                ouvertes.push(Fenetre(tour));
                ecran.open(Fenetre(tour), souris, &regles, true);
            }
            3 if !ouvertes.is_empty() => {
                let rang = hasard.below(ouvertes.len() as u64) as usize;
                ecran.close(ouvertes.swap_remove(rang), &regles);
            }
            4 => {
                ecran.move_active(sens, &regles);
            }
            5 => {
                ecran.swap(sens, &regles);
            }
            6 | 7 => {
                let coin = (hasard.below(2) == 0).then(|| Coin {
                    gauche: hasard.below(2) == 0,
                    haut: hasard.below(2) == 0,
                });
                let d = (hasard.real(400.0) - 200.0, hasard.real(400.0) - 200.0);
                ecran.resize(d, coin, &regles);
            }
            8 => ecran.toggle_float((500.0, 400.0), souris, &regles),
            _ => {
                if let Some(voisine) = ecran.neighbor(sens) {
                    ecran.focus_dispatch(voisine);
                }
            }
        }
        let quoi = format!(
            "graine {graine}, tour {tour} (geste {geste}, sens {sens:?}, souris {souris:?})"
        );
        assert_eq!(ecran.placements(&regles).len(), ouvertes.len(), "{quoi}");
        assert_eq!(ecran.active().is_none(), ouvertes.is_empty(), "{quoi}");
        assert_bande_continue(&ecran, &quoi);
    }
}

#[test]
fn the_tape_always_tiles() {
    for graine in 1..=60 {
        secoue_la_bande(graine);
    }
}

/// The view of the tape follows the focus: after a navigation, the column of
/// the focused window is entirely on screen.
#[test]
fn the_view_follows_the_focus() {
    #[allow(unused_mut)]
    let mut regles = Regles {
        rangement: Rangement::Defilant,
        ..Regles::default()
    };
    regles.defilant.largeur = 0.5;
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    for fenetre in 1..=4 {
        ecran.open(Fenetre(fenetre), ZONE.center(), &regles, true);
    }
    ecran.focus_dispatch(Fenetre(4));
    for fenetre in 1..=4 {
        ecran.focus_dispatch(Fenetre(fenetre));
        let tuile = ecran
            .brut_tuiles()
            .into_iter()
            .find(|(f, _)| *f == Fenetre(fenetre))
            .map(|(_, t)| t)
            .unwrap();
        assert!(
            tuile.x >= ZONE.x
                && tuile.right() <= ZONE.right()
                && tuile.y >= ZONE.y
                && tuile.bottom() <= ZONE.bottom(),
            "f{fenetre} : {tuile:?} est hors de la vue"
        );
    }
    // Closing the focused one recals the band, and nobody is lost.
    let avant = ecran.brut_tuiles().len();
    ecran.close(Fenetre(2), &regles);
    assert_eq!(ecran.brut_tuiles().len(), avant - 1);
    let tuile = ecran
        .brut_tuiles()
        .into_iter()
        .find(|(f, _)| *f == Fenetre(3))
        .map(|(_, t)| t)
        .unwrap();
    assert!(
        tuile.x >= ZONE.x && tuile.right() <= ZONE.right(),
        "f3 : {tuile:?} est hors de la vue"
    );
}

fn box_of(ecran: &Ecran, regles: &Regles, fenetre: u64) -> Rect {
    let poses = ecran.placements(regles);
    let pose = poses.iter().find(|pose| pose.fenetre == Fenetre(fenetre));
    pose.unwrap().boite
}

fn three_windows(regles: &Regles) -> Ecran {
    let mut ecran = Ecran::new(ZONE, Marges::default(), regles);
    for fenetre in 1..=3 {
        ecran.open(Fenetre(fenetre), ZONE.center(), regles, true);
    }
    ecran
}

#[test]
fn fullscreen_gives_back_the_previous_places() {
    let regles = Regles::default();
    let mut ecran = three_windows(&regles);
    let avant = ecran.placements(&regles);
    for plein in [Plein::Entier, Plein::Maximise] {
        ecran.toggle_fullscreen(plein);
        assert_ne!(ecran.placements(&regles), avant);
        ecran.toggle_fullscreen(plein);
        assert_eq!(ecran.placements(&regles), avant);
    }
    ecran.toggle_fullscreen(Plein::Entier);
    assert_eq!(box_of(&ecran, &regles, 3), ZONE);
}

#[test]
fn a_floating_window_regains_its_size() {
    let regles = Regles::default();
    let mut ecran = three_windows(&regles);
    ecran.toggle_float((500.0, 400.0), ZONE.center(), &regles);
    ecran.resize((60.0, 30.0), None, &regles);
    ecran.toggle_float((500.0, 400.0), ZONE.center(), &regles);
    assert_ne!(box_of(&ecran, &regles, 3).l, 560.0);
    ecran.toggle_float((500.0, 400.0), ZONE.center(), &regles);
    let rendue = box_of(&ecran, &regles, 3);
    assert_eq!((rendue.l, rendue.h), (560.0, 430.0));
}

#[test]
fn switching_layouts_loses_no_window() {
    let mut regles = Regles::default();
    let mut ecran = three_windows(&regles);
    let avant = ecran.placements(&regles).len();
    regles.rangement = Rangement::Maitre;
    ecran.relayout(ZONE, Marges::default(), &regles);
    assert_eq!(ecran.placements(&regles).len(), avant);
}

#[test]
fn a_close_keeps_the_other_widths() {
    let ecran_petit = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let regles = Regles {
        rangement: Rangement::Defilant,
        autour: 0.0.into(),
        ..Regles::default()
    };
    let mut ecran = Ecran::new(ecran_petit, Marges::default(), &regles);
    for fenetre in 1..=3 {
        ecran.open(Fenetre(fenetre), ecran_petit.center(), &regles, true);
    }
    ecran.focus_dispatch(Fenetre(1));
    ecran.resize((100.0, 0.0), None, &regles);
    let largeur = |ecran: &Ecran, f| {
        ecran
            .brut_tuiles()
            .into_iter()
            .find(|(g, _)| *g == Fenetre(f))
            .unwrap()
            .1
            .l
    };
    assert_eq!(largeur(&ecran, 1), 740.0);
    // The other column keeps its own width, and takes its place.
    ecran.close(Fenetre(1), &regles);
    assert_eq!(largeur(&ecran, 2), 640.0);
}
