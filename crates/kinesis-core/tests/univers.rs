//! The universes: a monitor has its screens, and goes from one to the other
//! without ever reaching those of another monitor.

use kinesis_core::tuiles::Regles;
use kinesis_core::univers::{Forme, Univers};
use kinesis_core::{Case, Fenetre, Monde, Numero, Plan, Point, Sens};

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
fn only_a_free_universe_grows() {
    let case = Case {
        colonne: 7,
        ligne: 7,
    };
    assert_eq!(monde(Forme::Grille, 4, None).create(case), None);
    let mut monde = monde(Forme::Libre, 4, None);
    assert_eq!(monde.create(case), Some(5));
    assert_eq!(monde.cell_of(5), Some(case));
    // Told its count again, it takes the surplus back, and it alone.
    monde.set_universe(0, univers(Forme::Libre, 4, None));
    assert_eq!(monde.surplus(0), [5]);
    assert!(monde.surplus(1).is_empty());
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
