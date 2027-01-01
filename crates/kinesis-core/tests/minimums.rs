//! No tile is smaller than what its window announces, as long as they fit
//! together; and nothing else moves (DISP-3).

use std::sync::Arc;

use kinesis_core::tuiles::{Coin, Minimums, Orientation, Rangement, Regles, SensBande};
use kinesis_core::{Ecran, Etat, Fenetre, Marges, Point, Rect, Sens};

const ZONE: Rect = Rect::new(100.0, -50.0, 1920.0, 1080.0);
const TUILES: [Rangement; 3] = [Rangement::Dwindle, Rangement::Maitre, Rangement::Defilant];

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

fn rules(rangement: Rangement) -> Regles {
    Regles {
        rangement,
        autour: 0.0.into(),
        ..Regles::default()
    }
}

fn boxes(ecran: &Ecran, regles: &Regles) -> Vec<(Fenetre, Rect)> {
    let poses = ecran.placements(regles).into_iter();
    let rangees = poses.filter(|pose| pose.etat == Etat::Rangee);
    rangees.map(|pose| (pose.fenetre, pose.boite)).collect()
}

fn box_of(ecran: &Ecran, regles: &Regles, fenetre: u64) -> Rect {
    let boites = boxes(ecran, regles);
    boites.iter().find(|(f, _)| f.0 == fenetre).unwrap().1
}

fn announce(ecran: &mut Ecran, regles: &Regles, minimums: &[(u64, (f64, f64))]) {
    let minimums: Minimums = minimums.iter().map(|(f, m)| (Fenetre(*f), *m)).collect();
    ecran.set_minimums(&Arc::new(minimums), regles);
}

fn open_all(regles: &Regles, combien: u64) -> Ecran {
    let mut ecran = Ecran::new(ZONE, Marges::default(), regles);
    for fenetre in 1..=combien {
        ecran.open(Fenetre(fenetre), ZONE.center(), regles, true);
    }
    ecran
}

fn disjoint(tuiles: &[(Fenetre, Rect)], quoi: &str) {
    for (rang, (_, a)) in tuiles.iter().enumerate() {
        assert!(a.l > 0.0 && a.h > 0.0, "{quoi} : {a:?}");
        for (_, b) in &tuiles[rang + 1..] {
            let l = a.right().min(b.right()) - a.x.max(b.x);
            let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
            assert!(l < 1e-6 || h < 1e-6, "{quoi} : {a:?} et {b:?}");
        }
    }
}

/// Opens, closes, moves, drags and announces at random. With `tenables`,
/// four windows at most, of a quarter of the screen at most: they fit
/// together however they are split.
fn shake(rangement: Rangement, graine: u64, tenables: bool) {
    let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut regles = rules(rangement);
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
    regles.defilant.sens = [
        SensBande::Droite,
        SensBande::Gauche,
        SensBande::Bas,
        SensBande::Haut,
    ][graine as usize % 4];
    // In the center, both sides take as much as the one that needs more.
    let (au_plus, part) = match (tenables, rangement) {
        (true, Rangement::Maitre) => (4, 1.0 / 5.0),
        (true, _) => (4, 1.0 / 4.0),
        (false, _) => (9, 1.5),
    };
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    let mut ouvertes: Vec<Fenetre> = Vec::new();
    let mut minimums = Minimums::new();
    for tour in 0..300 {
        let sens = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas][hasard.below(4) as usize];
        let geste = hasard.below(10);
        match geste {
            0..3 if ouvertes.len() < au_plus => {
                let fenetre = Fenetre(tour);
                ouvertes.push(fenetre);
                if hasard.below(3) > 0 {
                    let l = (hasard.real(ZONE.l * part) - 12.0).floor().max(1.0);
                    let h = (hasard.real(ZONE.h * part) - 12.0).floor().max(1.0);
                    minimums.insert(fenetre, (l, h));
                }
                let souris = Point {
                    x: ZONE.x + hasard.real(ZONE.l),
                    y: ZONE.y + hasard.real(ZONE.h),
                };
                ecran.open(fenetre, souris, &regles, true);
            }
            3 if !ouvertes.is_empty() => {
                let rang = hasard.below(ouvertes.len() as u64) as usize;
                let partie = ouvertes.swap_remove(rang);
                minimums.remove(&partie);
                ecran.close(partie, &regles);
            }
            4 => {
                ecran.move_active(sens, &regles);
            }
            5 => {
                ecran.swap(sens, &regles);
            }
            6..9 => {
                let coin = (geste == 7).then(|| Coin {
                    gauche: hasard.below(2) == 0,
                    haut: hasard.below(2) == 0,
                });
                let d = (hasard.real(900.0) - 450.0, hasard.real(900.0) - 450.0);
                ecran.resize(d, coin, &regles);
            }
            _ => {
                if let Some(voisine) = ecran.neighbor(sens) {
                    ecran.focus(voisine);
                }
            }
        }
        ecran.set_minimums(&Arc::new(minimums.clone()), &regles);
        let quoi = format!("{rangement:?}, graine {graine}, tour {tour}");
        let tuiles = boxes(&ecran, &regles);
        assert_eq!(tuiles.len(), ouvertes.len(), "{quoi}");
        disjoint(&ecran.brut_tuiles(), &quoi);
        if !tenables {
            continue;
        }
        for (fenetre, boite) in tuiles {
            let (l, h) = minimums.get(&fenetre).copied().unwrap_or((1.0, 1.0));
            assert!(
                boite.l >= l - 1.0 && boite.h >= h - 1.0,
                "{quoi} : {fenetre:?} a {boite:?}, il lui faut {l} × {h}"
            );
        }
    }
}

#[test]
fn a_tile_is_never_smaller_than_its_window_needs() {
    for graine in 1..=60 {
        for rangement in TUILES {
            shake(rangement, graine, true);
        }
    }
}

#[test]
fn minimums_that_do_not_fit_lose_no_window() {
    for graine in 1..=60 {
        for rangement in TUILES {
            shake(rangement, graine, false);
        }
    }
}

/// The shares one chose are not touched: they come back with the room.
#[test]
fn the_shares_come_back_when_the_minimum_goes() {
    for rangement in TUILES {
        let regles = rules(rangement);
        let mut ecran = open_all(&regles, 3);
        ecran.resize((-120.0, 60.0), None, &regles);
        let avant = boxes(&ecran, &regles);
        announce(&mut ecran, &regles, &[(3, (1300.0, 700.0))]);
        let tenue = box_of(&ecran, &regles, 3);
        assert!(
            tenue.l >= 1300.0 && tenue.h >= 700.0,
            "{rangement:?} {tenue:?}"
        );
        announce(&mut ecran, &regles, &[]);
        assert_eq!(boxes(&ecran, &regles), avant, "{rangement:?}");
        // One that is already held changes nothing at all.
        announce(&mut ecran, &regles, &[(3, (100.0, 100.0))]);
        assert_eq!(boxes(&ecran, &regles), avant, "{rangement:?}");
    }
}

#[test]
fn what_does_not_fit_is_shared_by_need() {
    let regles = rules(Rangement::Dwindle);
    let mut ecran = open_all(&regles, 2);
    announce(
        &mut ecran,
        &regles,
        &[(1, (2400.0, 10.0)), (2, (1200.0, 10.0))],
    );
    let (une, autre) = (box_of(&ecran, &regles, 1), box_of(&ecran, &regles, 2));
    assert!((une.l / autre.l - 2.0).abs() < 0.03, "{une:?} {autre:?}");
}

/// An edge stopped by a minimum leaves again at once the other way.
#[test]
fn an_edge_stopped_by_a_minimum_does_not_stick() {
    for rangement in [Rangement::Dwindle, Rangement::Maitre] {
        let regles = rules(rangement);
        let mut ecran = open_all(&regles, 2);
        ecran.focus(Fenetre(1));
        announce(&mut ecran, &regles, &[(2, (800.0, 100.0))]);
        ecran.resize((700.0, 0.0), None, &regles);
        let butee = box_of(&ecran, &regles, 1);
        // At the edge of the screen there is no gap: it has that much more.
        let tenue = box_of(&ecran, &regles, 2).l;
        assert!((800.0..=805.0).contains(&tenue), "{rangement:?} {tenue}");
        ecran.resize((-50.0, 0.0), None, &regles);
        let revenue = box_of(&ecran, &regles, 1);
        assert!(
            (butee.l - revenue.l - 50.0).abs() <= 1.0,
            "{rangement:?} : {butee:?} puis {revenue:?}"
        );
    }
}

/// On the tape a column grows, and the others keep their width.
#[test]
fn the_tape_grows_and_shrinks_nobody() {
    let regles = rules(Rangement::Defilant);
    let mut ecran = open_all(&regles, 3);
    let avant: Vec<_> = boxes(&ecran, &regles).iter().map(|(_, b)| b.l).collect();
    announce(&mut ecran, &regles, &[(2, (1500.0, 100.0))]);
    let apres: Vec<_> = boxes(&ecran, &regles).iter().map(|(_, b)| b.l).collect();
    assert_eq!((apres[0], apres[2]), (avant[0], avant[2]));
    assert!(apres[1] >= 1500.0, "{apres:?}");
    // Wider than the view, one would never see it whole.
    announce(&mut ecran, &regles, &[(2, (4000.0, 100.0))]);
    assert!(box_of(&ecran, &regles, 2).l <= ZONE.l);
}

/// A layout put away learns the minimums of the day when it comes back.
#[test]
fn a_layout_comes_back_with_the_minimums_of_the_day() {
    let regles = rules(Rangement::Dwindle);
    let mut ecran = open_all(&regles, 2);
    let ailleurs = rules(Rangement::Monocle);
    ecran.relayout(ZONE, Marges::default(), &ailleurs);
    announce(&mut ecran, &ailleurs, &[(1, (1400.0, 10.0))]);
    ecran.relayout(ZONE, Marges::default(), &regles);
    assert!(box_of(&ecran, &regles, 1).l >= 1400.0);
}

/// Nobody is crushed while another one has room to spare.
#[test]
fn a_minimum_leaves_something_usable_to_the_others() {
    for rangement in [Rangement::Dwindle, Rangement::Maitre] {
        let regles = rules(rangement);
        let mut ecran = open_all(&regles, 3);
        announce(&mut ecran, &regles, &[(3, (1400.0, 300.0))]);
        for (fenetre, boite) in boxes(&ecran, &regles) {
            assert!(
                boite.l >= 200.0 && boite.h >= 200.0,
                "{rangement:?} {fenetre:?} {boite:?}"
            );
        }
    }
}
