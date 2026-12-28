//! The favorites of place (DRI-4): going back to one gives back what one
//! was looking at, whatever happened in between.

use std::collections::BTreeSet;

use kinesis_core::tuiles::{Rangement, Regles};
use kinesis_core::{Case, Favori, Fenetre, Monde, Plan, Plein, Point, Pose, Sens};

const PLAN: Plan = Plan {
    largeur: 1280.0,
    hauteur: 800.0,
    ecart: 120.0,
};
const MILIEU: Point = Point { x: 640.0, y: 400.0 };

fn monde(rangement: Rangement) -> Monde {
    let regles = Regles {
        rangement,
        ..Regles::default()
    };
    Monde::new(PLAN, regles)
}

/// What the active screen shows, in the order it draws it.
fn vue(monde: &Monde) -> Vec<Pose> {
    let numero = monde.active_screen();
    let ecran = monde.screen(numero).unwrap();
    ecran.placements(monde.rules_for(numero))
}

/// Three tiles, one of them resized, and a floating window.
fn garni(rangement: Rangement) -> Monde {
    let mut monde = monde(rangement);
    for fenetre in 1..=3 {
        monde.open(Fenetre(fenetre), MILIEU, true);
    }
    monde.resize((70.0, 30.0), None);
    monde.open_floating(Fenetre(4), (300.0, 200.0));
    monde.push((-120.0, 60.0));
    monde.focus(Fenetre(2));
    monde
}

#[test]
fn everything_comes_back_to_its_place() {
    for rangement in [
        Rangement::Dwindle,
        Rangement::Maitre,
        Rangement::Defilant,
        Rangement::Monocle,
        Rangement::Libre,
    ] {
        let mut monde = garni(rangement);
        let avant = vue(&monde);
        let favori = monde.bookmark();
        // Scattered: another screen, a special workspace, swapped, moved.
        monde.send_to(Fenetre(1), 5);
        monde.send_to_special(Fenetre(3), "magic");
        monde.focus(Fenetre(4));
        monde.push((200.0, -40.0));
        monde.goto(5);
        monde.recall(&favori);
        assert_eq!(monde.active_screen(), 1, "{rangement:?}");
        assert_eq!(vue(&monde), avant, "{rangement:?}");
        assert_eq!(monde.active(), Some(Fenetre(2)), "{rangement:?}");
        assert!(monde.screen(5).unwrap().is_empty(), "{rangement:?}");
        assert_eq!(monde.specials().count(), 0, "un spécial vide a survécu");
    }
}

#[test]
fn the_fullscreen_one_comes_back_over_the_others() {
    let mut monde = garni(Rangement::Dwindle);
    monde.toggle_fullscreen(Plein::Entier);
    let favori = monde.bookmark();
    monde.toggle_fullscreen(Plein::Entier);
    // Even when someone came in since.
    monde.open(Fenetre(9), MILIEU, true);
    monde.recall(&favori);
    let ecran = monde.screen(1).unwrap();
    assert_eq!(ecran.fullscreen(), Some((Fenetre(2), Plein::Entier)));
    assert!(ecran.contains(Fenetre(9)));
}

#[test]
fn the_dead_are_forgotten_and_the_newcomers_stay() {
    let mut monde = garni(Rangement::Dwindle);
    let favori = monde.bookmark();
    monde.close(Fenetre(3));
    monde.open(Fenetre(5), MILIEU, true);
    monde.toggle_group(Fenetre(5), MILIEU);
    monde.open(Fenetre(6), MILIEU, true);
    monde.recall(&favori);
    let ici: BTreeSet<_> = monde.windows_of(1).into_iter().map(|f| f.0).collect();
    assert_eq!(ici, BTreeSet::from([1, 2, 4, 5, 6]));
    // The group made since then came in whole.
    let groupe = monde.group_of_anywhere(Fenetre(5));
    assert_eq!(groupe, [Fenetre(5), Fenetre(6)]);
}

#[test]
fn a_pinned_window_stays_pinned() {
    let mut monde = garni(Rangement::Dwindle);
    let favori = monde.bookmark();
    monde.focus(Fenetre(4));
    monde.toggle_pin();
    monde.recall(&favori);
    assert!(monde.is_pinned(Fenetre(4)));
    assert!(!monde.screen(1).unwrap().contains(Fenetre(4)));
}

#[test]
fn a_place_read_from_the_disk_takes_its_cell() {
    let mut monde = monde(Rangement::Dwindle);
    let case = Case {
        colonne: 3,
        ligne: -2,
    };
    monde.recall(&Favori::bare(7, case));
    assert_eq!(monde.active_screen(), 7);
    assert_eq!(monde.cell_of(7), Some(case));
    // A taken cell is left to who holds it.
    monde.recall(&Favori::bare(8, case));
    assert_eq!(monde.active_screen(), 8);
    assert_ne!(monde.cell_of(8), Some(case));
}

struct Hasard(u64);

impl Hasard {
    fn below(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }
}

/// Whatever the gestures between keeping and recalling, nobody is lost and
/// nobody stands in two places.
#[test]
fn nobody_is_lost_or_doubled() {
    const SENS: [Sens; 4] = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas];
    for graine in 1..=80u64 {
        for rangement in [
            Rangement::Dwindle,
            Rangement::Maitre,
            Rangement::Defilant,
            Rangement::Monocle,
            Rangement::Libre,
        ] {
            let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let mut monde = monde(rangement);
            let mut vivantes = BTreeSet::new();
            let mut favoris: Vec<Favori> = Vec::new();
            for tour in 0..250u64 {
                let rang = hasard.below(vivantes.len().max(1) as u64) as usize;
                let une: Option<Fenetre> = vivantes.iter().nth(rang).copied();
                match (hasard.below(16), une) {
                    (0..3, _) => {
                        monde.open(Fenetre(tour), MILIEU, true);
                        vivantes.insert(Fenetre(tour));
                    }
                    (3, _) => {
                        monde.open_floating(Fenetre(tour), (300.0, 200.0));
                        vivantes.insert(Fenetre(tour));
                    }
                    (4, Some(une)) => {
                        monde.close(une);
                        vivantes.remove(&une);
                    }
                    (5, Some(une)) => monde.send_to(une, 1 + hasard.below(4) as u32),
                    (6, Some(une)) => monde.send_to_special(une, "magic"),
                    (7, Some(une)) => {
                        monde.toggle_group(une, MILIEU);
                    }
                    (8, Some(une)) => monde.focus(une),
                    (9, _) => monde.toggle_pin(),
                    (10, _) => monde.toggle_fullscreen(Plein::Maximise),
                    (11, _) => monde.move_active(SENS[hasard.below(4) as usize]),
                    (12, _) => monde.goto(1 + hasard.below(4) as u32),
                    (13, _) => favoris.push(monde.bookmark()),
                    _ => {
                        let rang = hasard.below(favoris.len().max(1) as u64) as usize;
                        if let Some(favori) = favoris.get(rang) {
                            monde.recall(favori);
                            assert_eq!(monde.active_screen(), favori.numero);
                        }
                    }
                }
                let quoi = format!("graine {graine}, {rangement:?}, tour {tour}");
                let mut ici: Vec<Fenetre> = Vec::new();
                for (_, _, ecran) in monde.screens() {
                    ici.extend(ecran.windows());
                    // Each one it holds has a place to be drawn at.
                    let poses = ecran.placements(monde.rules());
                    assert_eq!(poses.len(), ecran.windows().len(), "{quoi}");
                }
                for (_, _, ecran) in monde.specials() {
                    ici.extend(ecran.windows());
                }
                ici.extend(vivantes.iter().filter(|f| monde.is_pinned(**f)));
                ici.sort_unstable();
                assert_eq!(ici, vivantes.iter().copied().collect::<Vec<_>>(), "{quoi}");
            }
        }
    }
}
