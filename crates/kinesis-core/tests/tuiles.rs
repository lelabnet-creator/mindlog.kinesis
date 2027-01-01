//! What every layout upholds, whatever the gestures.

use kinesis_core::tuiles::{Coin, Largeur, Orientation, Rangement, Regles, SensBande};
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
        let geste = hasard.below(11);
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
            9 => {
                let message = [
                    "balance",
                    "resetratios",
                    "weight +0.4",
                    "weight exact 5",
                    "weight reset",
                ][hasard.below(5) as usize];
                let _ = ecran.handle_message(message, &regles);
            }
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
    regles.defilant.largeur = [
        0.5.into(),
        0.3.into(),
        0.7.into(),
        Largeur::Pixels(700.0),
        1.0.into(),
    ][graine as usize % 5];
    regles.defilant.ajustement = (graine % 3) as u8;
    regles.defilant.apercu = [0.0, 24.0][graine as usize / 3 % 2];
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
        let geste = hasard.below(11);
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
            9 => {
                let message = [
                    "colresize 640px",
                    "colresize +90px",
                    "colresize +conf",
                    "fit active",
                    "fit visible",
                ][hasard.below(5) as usize];
                let _ = ecran.handle_message(message, &regles);
            }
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
    regles.defilant.largeur = 0.5.into();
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

/// Every window at its box, by number.
fn boxes(ecran: &Ecran, regles: &Regles) -> Vec<(Fenetre, Rect)> {
    ecran
        .placements(regles)
        .into_iter()
        .map(|pose| (pose.fenetre, pose.boite))
        .collect()
}

/// In `monocle` every tile has the same place, and one alone shows.
fn assert_one_at_a_time(ecran: &Ecran, regles: &Regles, quoi: &str) {
    let mut tuiles = ecran.placements(regles);
    tuiles.retain(|pose| pose.etat == Etat::Rangee);
    let Some(premiere) = tuiles.first().map(|pose| pose.boite) else {
        return;
    };
    assert!(tuiles.iter().all(|pose| pose.boite == premiere), "{quoi}");
    let vues = tuiles.iter().filter(|pose| !pose.cachee).count();
    // None when a window covers the screen.
    let couvert = usize::from(ecran.fullscreen().is_none());
    assert!(
        vues == couvert || (vues == 1 && couvert == 0),
        "{quoi} : {vues}"
    );
}

/// What the current mode upholds: the tiles of dwindle and master cover the
/// screen, the tape may run past its edges but stays one rectangle, and the
/// free plan floats everything.
fn assert_mode_upheld(ecran: &Ecran, regles: &Regles, quoi: &str) {
    match regles.rangement {
        Rangement::Defilant => assert_bande_continue(ecran, quoi),
        Rangement::Monocle => assert_one_at_a_time(ecran, regles, quoi),
        Rangement::Libre => {
            for pose in ecran.placements(regles) {
                assert_eq!(pose.etat, Etat::Flottante, "{quoi}");
            }
        }
        _ => assert_full_coverage(ecran, regles, quoi),
    }
}

/// DRI-1: passing to the free plan keeps the box of every window to the
/// pixel — the one it showed as a tile is the one it floats at. Coming
/// back, the layout tiles again and loses nobody.
#[test]
fn the_free_plan_keeps_every_box() {
    for depart in [
        Rangement::Dwindle,
        Rangement::Maitre,
        Rangement::Defilant,
        Rangement::Monocle,
    ] {
        let regles = Regles {
            rangement: depart,
            autour: 0.0.into(),
            ..Regles::default()
        };
        let mut ecran = three_windows(&regles);
        let avant = boxes(&ecran, &regles);
        let libre = Regles {
            rangement: Rangement::Libre,
            ..regles.clone()
        };
        ecran.relayout(ZONE, Marges::default(), &libre);
        let apres = boxes(&ecran, &libre);
        assert_eq!(apres.len(), 3, "{depart:?}");
        for pose in ecran.placements(&libre) {
            assert_eq!(pose.etat, Etat::Flottante, "{depart:?}");
        }
        for (fenetre, boite) in &avant {
            let pose = apres.iter().find(|(f, _)| f == fenetre).unwrap();
            assert_eq!(pose.1, *boite, "{depart:?} : f{}", fenetre.0);
        }
        // The free gestures: the active one resizes around its opposite
        // corner, and goes against the edge.
        ecran.resize((40.0, 0.0), None, &libre);
        let grandie = box_of(&ecran, &libre, 3);
        assert_eq!(grandie.l, avant[2].1.l + 40.0);
        ecran.move_active(Sens::Gauche, &libre);
        let poussee = box_of(&ecran, &libre, 3);
        // As large as the screen in `monocle`: against the edge already.
        assert!(poussee.x < grandie.x || depart == Rangement::Monocle);
        // A close retiles nothing: the others keep their boxes.
        let avant_close = boxes(&ecran, &libre);
        ecran.close(Fenetre(2), &libre);
        for (fenetre, boite) in &avant_close {
            if *fenetre == Fenetre(2) {
                continue;
            }
            let pose = boxes(&ecran, &libre)
                .into_iter()
                .find(|(f, _)| f == fenetre)
                .unwrap();
            assert_eq!(pose.1, *boite, "fermeture : f{}", fenetre.0);
        }
        // Coming back to tiling: everyone is there again, and the tiles
        // obey the layout of the day.
        ecran.relayout(ZONE, Marges::default(), &regles);
        assert_eq!(ecran.placements(&regles).len(), 2, "{depart:?}");
        assert_mode_upheld(&ecran, &regles, "retour du plan libre");
        // And again: the plan is found as it was left, not as the tiles are.
        ecran.relayout(ZONE, Marges::default(), &libre);
        for (fenetre, boite) in boxes(&ecran, &libre) {
            let avant = avant_close.iter().find(|(f, _)| *f == fenetre).unwrap();
            assert_eq!(boite, avant.1, "retour : f{}", fenetre.0);
        }
    }
}

/// A tabbed group crosses the free plan whole: one box, the visible member
/// on top, and the tile is one again on the way back.
#[test]
fn a_group_crosses_the_free_plan_whole() {
    let regles = Regles::default();
    let mut ecran = three_windows(&regles);
    assert!(ecran.toggle_group(Fenetre(1), ZONE.center(), &regles));
    assert!(ecran.move_into_group(Fenetre(2), Sens::Gauche, &regles));
    let libre = Regles {
        rangement: Rangement::Libre,
        ..regles.clone()
    };
    ecran.relayout(ZONE, Marges::default(), &libre);
    let poses = ecran.placements(&libre);
    assert_eq!(poses.len(), 3);
    let (une, deux) = (
        poses.iter().find(|p| p.fenetre == Fenetre(1)).unwrap(),
        poses.iter().find(|p| p.fenetre == Fenetre(2)).unwrap(),
    );
    assert_eq!(une.boite, deux.boite, "les deux membres à la même boîte");
    assert!(une.cachee && !deux.cachee, "2 visible, 1 derrière");
    assert_eq!(une.etat, Etat::Flottante);
    ecran.relayout(ZONE, Marges::default(), &regles);
    assert_eq!(ecran.brut_tuiles().len(), 2, "une tuile pour le groupe");
    assert_eq!(ecran.placements(&regles).len(), 3);
    assert_eq!(
        ecran.group_of_members(Fenetre(1)),
        [Fenetre(1), Fenetre(2)],
        "l'ordre des onglets a suivi"
    );
}

/// The windows a screen shows, each at its box, by number.
type Montrees = Vec<(Fenetre, Rect, Etat)>;

/// The same gestures as `shake`, with the mode changing under the windows:
/// whatever the order of the changes, nobody is lost. The first passage to
/// the free plan keeps every box to the pixel, the next ones give back the
/// boxes of before; a layout nothing disturbed meanwhile comes back whole.
fn secoue_les_modes(graine: u64) {
    let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut regles = Regles {
        rangement: Rangement::Dwindle,
        autour: 0.0.into(),
        ..Regles::default()
    };
    regles.dwindle.garder_sens = graine.is_multiple_of(2);
    regles.maitre.orientation = [
        Orientation::Gauche,
        Orientation::Haut,
        Orientation::Droite,
        Orientation::Bas,
        Orientation::Centre,
    ][graine as usize % 5];
    regles.defilant.sens = [
        SensBande::Droite,
        SensBande::Gauche,
        SensBande::Bas,
        SensBande::Haut,
    ][graine as usize % 4];
    let modes = [
        Rangement::Dwindle,
        Rangement::Maitre,
        Rangement::Defilant,
        Rangement::Monocle,
        Rangement::Libre,
    ];
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    let mut ouvertes = Vec::new();
    // What each mode showed when it was left.
    let mut laisses: Vec<(Rangement, Montrees)> = Vec::new();
    for tour in 0..300 {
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
                    ecran.focus_dispatch(voisine);
                }
            }
        }
        // From time to time, the mode changes under the windows.
        if tour.is_multiple_of(9) {
            let voulu = modes[hasard.below(5) as usize];
            if voulu != regles.rangement && !ouvertes.is_empty() {
                let montre = |ecran: &Ecran, regles: &Regles| {
                    let mut poses: Vec<_> = ecran
                        .placements(regles)
                        .into_iter()
                        .map(|pose| (pose.fenetre, pose.boite, pose.etat))
                        .collect();
                    poses.sort_by_key(|(fenetre, ..)| *fenetre);
                    poses
                };
                let avant = montre(&ecran, &regles);
                let quoi = format!(
                    "graine {graine}, tour {tour} : {:?} vers {voulu:?}",
                    regles.rangement
                );
                laisses.retain(|(mode, _)| *mode != regles.rangement);
                laisses.push((regles.rangement, avant.clone()));
                let active = ecran.active();
                regles.rangement = voulu;
                ecran.relayout(ZONE, Marges::default(), &regles);
                let apres = montre(&ecran, &regles);
                assert_eq!(apres.len(), ouvertes.len(), "{quoi}");
                assert_eq!(ecran.active(), active, "{quoi}");
                let laisse = laisses.iter().find(|(mode, _)| *mode == voulu);
                if voulu == Rangement::Libre && laisse.is_none() {
                    for ((fenetre, avant, _), (_, apres, _)) in avant.iter().zip(&apres) {
                        assert_eq!(apres, avant, "{quoi} : f{}", fenetre.0);
                    }
                }
                let flottent = |poses: &Montrees| -> Montrees {
                    let mut poses = poses.clone();
                    poses.retain(|(.., etat)| *etat == Etat::Flottante);
                    poses
                };
                if let Some((_, laisse)) = laisse
                    && voulu != Rangement::Defilant
                    && laisse
                        .iter()
                        .map(|(f, ..)| f)
                        .eq(apres.iter().map(|(f, ..)| f))
                    && flottent(laisse) == flottent(&apres)
                {
                    // The tape alone may slide, to show who has the keyboard.
                    assert_eq!(*laisse, apres, "{quoi}");
                }
            }
        }
        let quoi = format!("graine {graine}, tour {tour} (geste {geste})");
        assert_eq!(ecran.placements(&regles).len(), ouvertes.len(), "{quoi}");
        assert_eq!(ecran.active().is_none(), ouvertes.is_empty(), "{quoi}");
        assert_mode_upheld(&ecran, &regles, &quoi);
    }
}

#[test]
fn the_free_plan_survives_the_gestures_and_the_mode_changes() {
    for graine in 1..=60 {
        secoue_les_modes(graine);
    }
}

/// `monocle`: the last focused shows alone, `cyclenext` and `cycleprev` go
/// around, and closing it gives back the one seen before.
#[test]
fn monocle_shows_one_window_at_a_time() {
    let regles = Regles {
        rangement: Rangement::Monocle,
        ..Regles::default()
    };
    let mut ecran = three_windows(&regles);
    let vue = |ecran: &Ecran| {
        let mut poses = ecran.placements(&regles);
        poses.retain(|pose| !pose.cachee);
        assert_eq!(poses.len(), 1);
        poses[0].fenetre.0
    };
    assert_eq!(vue(&ecran), 3);
    ecran.handle_message("cyclenext", &regles).unwrap();
    assert_eq!((vue(&ecran), ecran.active()), (1, Some(Fenetre(1))));
    ecran.handle_message("cycleprev", &regles).unwrap();
    assert_eq!(vue(&ecran), 3);
    ecran.focus(Fenetre(2));
    assert_eq!(vue(&ecran), 2);
    assert!(ecran.handle_message("togglesplit", &regles).is_err());
    ecran.close(Fenetre(2), &regles);
    assert_eq!((vue(&ecran), ecran.active()), (3, Some(Fenetre(3))));
}

/// Every box with its state, in the order of the windows.
fn relaid(ecran: &mut Ecran, rangement: Rangement) -> Vec<(Fenetre, Rect)> {
    let regles = Regles {
        rangement,
        ..Regles::default()
    };
    ecran.relayout(ZONE, Marges::default(), &regles);
    let mut boites = boxes(ecran, &regles);
    boites.sort_by_key(|(fenetre, _)| *fenetre);
    boites
}

const TOUS: [Rangement; 5] = [
    Rangement::Dwindle,
    Rangement::Maitre,
    Rangement::Defilant,
    Rangement::Monocle,
    Rangement::Libre,
];

/// DISP-2: a layout one leaves comes back as it was, whichever ones were
/// seen in between.
#[test]
fn every_layout_comes_back_as_it_was_left() {
    for depart in TOUS {
        let regles = Regles {
            rangement: depart,
            ..Regles::default()
        };
        let mut ecran = three_windows(&regles);
        ecran.resize((130.0, 70.0), None, &regles);
        ecran.swap(Sens::Gauche, &regles);
        let laisse = relaid(&mut ecran, depart);
        for autre in TOUS.into_iter().filter(|autre| *autre != depart) {
            relaid(&mut ecran, autre);
        }
        assert_eq!(relaid(&mut ecran, depart), laisse, "{depart:?}");
        assert_eq!(ecran.active(), Some(Fenetre(3)), "{depart:?}");
    }
}

/// What closed meanwhile has left the layout that comes back, what opened is
/// in it, and the others have not changed hands.
#[test]
fn a_layout_comes_back_with_the_windows_of_the_day() {
    for depart in TOUS {
        let regles = Regles {
            rangement: depart,
            ..Regles::default()
        };
        let ailleurs = Regles {
            rangement: if depart == Rangement::Maitre {
                Rangement::Libre
            } else {
                Rangement::Maitre
            },
            ..Regles::default()
        };
        let mut ecran = three_windows(&regles);
        let laisse = relaid(&mut ecran, depart);
        relaid(&mut ecran, ailleurs.rangement);
        ecran.close(Fenetre(2), &ailleurs);
        ecran.open(Fenetre(4), ZONE.center(), &ailleurs, true);
        ecran.open_floating(Fenetre(5), (300.0, 200.0), &ailleurs);
        let retour = relaid(&mut ecran, depart);
        let presentes: Vec<_> = retour.iter().map(|(f, _)| f.0).collect();
        assert_eq!(presentes, [1, 3, 4, 5], "{depart:?}");
        assert_eq!(ecran.active(), Some(Fenetre(5)), "{depart:?}");
        assert_eq!((retour[3].1.l, retour[3].1.h), (300.0, 200.0));
        if depart == Rangement::Libre {
            assert_eq!(retour[0], laisse[0]);
            assert_eq!(retour[1], laisse[2]);
        }
    }
}

/// A window somebody made float is no affair of the layouts: it floats at
/// the same box whatever they become.
#[test]
fn a_window_that_floats_by_choice_floats_everywhere() {
    let regles = Regles::default();
    let mut ecran = three_windows(&regles);
    ecran.toggle_float((500.0, 400.0), ZONE.center(), &regles);
    let boite = ecran.floating_box(Fenetre(3)).unwrap();
    for mode in TOUS.into_iter().chain(TOUS) {
        relaid(&mut ecran, mode);
        assert_eq!(ecran.floating_box(Fenetre(3)), Some(boite), "{mode:?}");
        let rangees = if mode == Rangement::Libre { 0 } else { 2 };
        assert_eq!(ecran.brut_tuiles().len(), rangees, "{mode:?}");
    }
}

/// From the free plan, a layout that was never seen takes the windows in the
/// order the eye reads them, whatever their age or their pile.
#[test]
fn the_free_plan_is_read_from_the_top_left() {
    let libre = Regles {
        rangement: Rangement::Libre,
        ..Regles::default()
    };
    let places = [(900.0, 620.0), (880.0, 20.0), (150.0, 650.0), (120.0, 60.0)];
    for mode in [Rangement::Maitre, Rangement::Defilant, Rangement::Monocle] {
        let mut ecran = Ecran::new(ZONE, Marges::default(), &libre);
        for (rang, (x, y)) in places.into_iter().enumerate() {
            let fenetre = Fenetre(rang as u64 + 1);
            ecran.open(fenetre, ZONE.center(), &libre, true);
            ecran.set_floating_box(fenetre, Rect::new(x, y, 400.0, 300.0));
        }
        let voulu = Regles {
            rangement: mode,
            ..Regles::default()
        };
        ecran.relayout(ZONE, Marges::default(), &voulu);
        let ordre: Vec<_> = ecran.brut_tuiles().iter().map(|(f, _)| f.0).collect();
        assert_eq!(ordre, [4, 2, 3, 1], "{mode:?}");
    }
}

/// A monitor that changes size while the free plan is put away: it comes
/// back around the middle of the new one, and nothing is out of reach.
#[test]
fn the_free_plan_put_away_follows_its_screen() {
    let mut ecran = three_windows(&Regles::default());
    let avant = relaid(&mut ecran, Rangement::Libre);
    relaid(&mut ecran, Rangement::Maitre);
    let grand = Rect::new(4000.0, 300.0, 2560.0, 1440.0);
    let maitre = Regles {
        rangement: Rangement::Maitre,
        ..Regles::default()
    };
    ecran.relayout(grand, Marges::default(), &maitre);
    let libre = Regles {
        rangement: Rangement::Libre,
        ..Regles::default()
    };
    ecran.relayout(grand, Marges::default(), &libre);
    let (dx, dy) = (
        grand.center().x - ZONE.center().x,
        grand.center().y - ZONE.center().y,
    );
    for (fenetre, boite) in avant {
        let ici = box_of(&ecran, &libre, fenetre.0);
        assert_eq!(ici, boite.translate(dx, dy), "f{}", fenetre.0);
    }
}

/// A group formed in between has one place in the layout that comes back,
/// and one whose carrier left keeps it under its new one.
#[test]
fn a_group_has_one_place_in_the_layout_that_comes_back() {
    let regles = Regles::default();
    let maitre = Regles {
        rangement: Rangement::Maitre,
        ..Regles::default()
    };
    let mut ecran = three_windows(&regles);
    let laisse = relaid(&mut ecran, Rangement::Dwindle);
    relaid(&mut ecran, Rangement::Maitre);
    assert!(ecran.toggle_group(Fenetre(1), ZONE.center(), &maitre));
    assert!(ecran.merge_into(Fenetre(3), Fenetre(1), None, &maitre));
    ecran.close(Fenetre(1), &maitre);
    let retour = relaid(&mut ecran, Rangement::Dwindle);
    assert_eq!(ecran.brut_tuiles().len(), 2);
    assert_eq!(retour.iter().map(|(f, _)| f.0).collect::<Vec<_>>(), [2, 3]);
    assert!(retour[1].1.x <= laisse[0].1.x, "la place de 1 : {retour:?}");
}
