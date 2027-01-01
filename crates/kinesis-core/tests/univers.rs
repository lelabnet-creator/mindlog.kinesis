//! The universes: a monitor has its screens, and goes from one to the other
//! without ever reaching those of another monitor.

use kinesis_core::tuiles::{Rangement, Regles};
use kinesis_core::univers::{Forme, Univers};
use kinesis_core::{Case, Fenetre, Monde, Numero, Plan, Point, Rect, Sens};

const PLAN: Plan = Plan {
    largeur: 1280.0,
    hauteur: 800.0,
    ecart: 120.0,
};
const MILIEU: Point = Point { x: 640.0, y: 400.0 };
const SENS: [Sens; 4] = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas];

fn univers(forme: Forme, nombre: u32, colonnes: Option<u32>) -> Option<Univers> {
    Some(Univers {
        forme,
        nombre,
        colonnes,
    })
}

/// Two monitors: DP-1 counts from 1, DP-2 from 101.
fn monde(forme: Forme, nombre: u32, colonnes: Option<u32>) -> Monde {
    let mut monde = Monde::new(PLAN, Regles::default());
    for (nom, bloc) in [("DP-1", 0), ("DP-2", 1)] {
        assert_eq!(monde.block_of(nom), bloc);
        assert!(monde.set_universe(bloc, univers(forme, nombre, colonnes)));
    }
    monde
}

fn no_cell_twice(monde: &Monde) {
    let mut cases: Vec<_> = monde
        .screens()
        .map(|(_, c, _)| (c.colonne, c.ligne))
        .collect();
    let nombre = cases.len();
    cases.sort_unstable();
    cases.dedup();
    assert_eq!(cases.len(), nombre);
}

#[test]
fn a_monitor_keeps_its_block_and_its_screens() {
    let mut monde = monde(Forme::Grille, 4, None);
    let numeros: Vec<Numero> = monde.screens().map(|e| e.0).collect();
    assert_eq!(numeros, [1, 2, 3, 4, 101, 102, 103, 104]);
    assert_eq!(monde.block_of("DP-3"), 2);
    assert_eq!(monde.block_of("DP-2"), 1);
    assert_eq!(monde.monitor_of(103), Some("DP-2"));
    assert_eq!(monde.monitor_of(5), None);
    // Told again, nothing moves.
    assert!(!monde.set_universe(1, univers(Forme::Grille, 4, None)));
    no_cell_twice(&monde);
}

#[test]
fn no_step_leads_to_another_monitor() {
    for forme in Forme::TOUTES {
        let mut monde = monde(forme, 6, None);
        monde.goto(103);
        monde.open(Fenetre(1), MILIEU, true);
        for tour in 0..200 {
            monde.go_beside(SENS[tour * 7 % 4], tour % 3 == 0);
            assert_eq!(monde.active_screen() / 100, 1, "{forme:?}");
            monde.unroll(&[monde.active_screen()]);
            no_cell_twice(&monde);
        }
    }
}

#[test]
fn around_the_globe_the_view_always_goes_the_same_way() {
    for nombre in 2..=7 {
        for sens in [Sens::Droite, Sens::Gauche] {
            let mut monde = monde(Forme::Globe, nombre, None);
            let pas = if sens == Sens::Droite { 1 } else { -1 };
            for _ in 0..20 {
                let avant = monde.cell_of(monde.active_screen()).unwrap();
                assert!(monde.go_beside(sens, false));
                let apres = monde.cell_of(monde.active_screen()).unwrap();
                let ecart = (apres.colonne - avant.colonne) * pas;
                // One over a place nothing fills counts more than one.
                assert!((1..=nombre as i32).contains(&ecart), "{nombre} {sens:?}");
                monde.unroll(&[monde.active_screen()]);
                no_cell_twice(&monde);
            }
        }
    }
}

#[test]
fn a_window_goes_along() {
    let mut monde = monde(Forme::Ligne, 3, None);
    monde.open(Fenetre(1), MILIEU, true);
    assert!(monde.go_beside(Sens::Droite, true));
    assert_eq!(monde.screen_of(Fenetre(1)), Some(2));
    assert_eq!(
        (monde.active_screen(), monde.active()),
        (2, Some(Fenetre(1)))
    );
    assert!(monde.go_beside(Sens::Gauche, false));
    // Nothing to take, and nothing on that side.
    assert!(!monde.go_beside(Sens::Droite, true));
    assert!(!monde.go_beside(Sens::Gauche, false));
    assert_eq!(monde.active_screen(), 1);
}

#[test]
fn no_universe_grows() {
    let case = Case {
        colonne: 7,
        ligne: 7,
    };
    for forme in Forme::TOUTES {
        assert_eq!(monde(forme, 4, None).create(case), None);
    }
}

/// Where a window stands on the plan.
fn on_the_plan(monde: &Monde, fenetre: Fenetre) -> Rect {
    let poses = monde.placements(Point::default());
    poses
        .iter()
        .find(|p| p.pose.fenetre == fenetre)
        .unwrap()
        .pose
        .boite
}

#[test]
fn the_plane_without_an_edge_is_one_screen_and_its_numbers_are_places() {
    let mut monde = monde(Forme::Libre, 4, None);
    let numeros: Vec<Numero> = monde.screens().map(|e| e.0).collect();
    assert_eq!(numeros, [1, 101]);
    assert_eq!(monde.rules_for(1).rangement, Rangement::Libre);
    // No number, known or not, creates a screen or leaves the monitor.
    for numero in [2, 3, 4, 50, 103] {
        monde.goto(numero);
        assert_eq!(monde.active_screen(), numero / 100 * 100 + 1);
    }
    assert_eq!(monde.screens().count(), 2);
    assert_eq!(monde.places_of(101).unwrap().count(), 4);
    let pas = PLAN.largeur + PLAN.ecart;
    assert_eq!(monde.place(2), Some(Point { x: pas, y: 0.0 }));
    assert_eq!(monde.place(5), None);
    assert_eq!(
        monde.place_near(
            1,
            Point {
                x: pas * 0.6,
                y: 0.0
            }
        ),
        2
    );
    assert_eq!(monde.place_near(1, Point { x: -9e6, y: 9e6 }), 3);
}

#[test]
fn from_the_grid_to_the_plane_and_back_no_window_moves() {
    let mut monde = monde(Forme::Grille, 4, None);
    for (numero, fenetres) in [(1, 1..3), (2, 3..4), (4, 4..7)] {
        monde.goto(numero);
        for fenetre in fenetres {
            monde.open(Fenetre(fenetre), MILIEU, true);
        }
    }
    let toutes = || (1..7).map(Fenetre);
    let avant: Vec<_> = toutes().map(|f| on_the_plan(&monde, f)).collect();
    let numeros: Vec<_> = toutes().map(|f| monde.screen_of(f)).collect();

    monde.set_universe(0, univers(Forme::Libre, 4, None));
    for numero in monde.surplus(0) {
        monde.evacuate_screen(numero, 1);
        monde.goto(1);
        assert!(monde.remove_screen(numero));
    }
    let apres: Vec<_> = toutes().map(|f| on_the_plan(&monde, f)).collect();
    assert_eq!(apres, avant);
    assert!(toutes().all(|f| monde.screen_of(f) == Some(1)));
    assert_eq!(
        toutes().map(|f| monde.number_of(f)).collect::<Vec<_>>(),
        numeros
    );

    monde.set_universe(0, univers(Forme::Grille, 4, None));
    assert_eq!(
        toutes().map(|f| monde.screen_of(f)).collect::<Vec<_>>(),
        numeros
    );
    assert_eq!(monde.rules_for(1).rangement, Rangement::Dwindle);
}

#[test]
fn a_window_that_leaves_the_plane_keeps_its_place_around_it() {
    let mut monde = monde(Forme::Libre, 4, None);
    monde.set_universe(1, univers(Forme::Ligne, 2, None));
    monde.open_floating(Fenetre(1), (300.0, 200.0));
    let boite = monde.floating_box(Fenetre(1)).unwrap();
    let la = monde.place(4).unwrap();
    monde.shift(Fenetre(1), (la.x, la.y));
    assert_eq!(monde.number_of(Fenetre(1)), Some(4));
    monde.send_to(Fenetre(1), 102);
    assert_eq!(monde.screen_of(Fenetre(1)), Some(102));
    assert_eq!(monde.floating_box(Fenetre(1)), Some(boite));
}

#[test]
fn one_more_place_moves_none_of_the_others() {
    let mut monde = monde(Forme::Libre, 4, None);
    let avant: Vec<_> = (1..=4).map(|n| monde.place(n)).collect();
    for nombre in 5..=10 {
        assert!(monde.set_universe(0, univers(Forme::Libre, nombre, None)));
        assert!(!monde.set_universe(0, univers(Forme::Libre, nombre, None)));
        assert_eq!((1..=4).map(|n| monde.place(n)).collect::<Vec<_>>(), avant);
    }
}

#[test]
fn past_the_last_window_of_the_plane_one_stays() {
    let mut monde = monde(Forme::Libre, 4, None);
    for (n, x) in [(1, 0.0), (2, 9000.0)] {
        monde.open_floating(Fenetre(n), (300.0, 200.0));
        monde.shift(Fenetre(n), (x, 0.0));
    }
    monde.navigate(Sens::Gauche);
    assert_eq!(monde.active(), Some(Fenetre(1)));
    monde.navigate(Sens::Gauche);
    assert_eq!(monde.active(), Some(Fenetre(1)));
    monde.navigate(Sens::Droite);
    assert_eq!(monde.active(), Some(Fenetre(2)));
}

#[test]
fn two_screens_exchange_what_they_hold() {
    let mut monde = monde(Forme::Ligne, 2, None);
    monde.open(Fenetre(1), MILIEU, true);
    let case = monde.cell_of(1);
    monde.exchange(1, 101);
    assert_eq!(monde.screen_of(Fenetre(1)), Some(101));
    assert_eq!(monde.cell_of(1), case);
}

#[test]
fn a_plane_that_becomes_screens_gives_each_window_its_tile() {
    let mut monde = monde(Forme::Libre, 4, None);
    for (rang, numero) in [(1, 1), (2, 4)] {
        monde.open_floating(Fenetre(rang), (300.0, 200.0));
        monde.set_matter_of_course(Fenetre(rang), true);
        let la = monde.place(numero).unwrap();
        monde.shift(Fenetre(rang), (la.x, la.y));
    }
    monde.set_universe(0, univers(Forme::Grille, 4, None));
    for (rang, numero) in [(1, 1), (2, 4)] {
        assert_eq!(monde.screen_of(Fenetre(rang)), Some(numero));
        assert_eq!(monde.floating_box(Fenetre(rang)), None, "{numero}");
    }
}
