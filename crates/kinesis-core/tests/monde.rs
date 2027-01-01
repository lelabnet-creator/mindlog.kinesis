//! What the plan promises: nothing moves there without being asked.

use std::collections::{BTreeMap, BTreeSet};

use kinesis_core::tuiles::{Coin, Rangement, Regles};
use kinesis_core::{Ancre, Case, Fenetre, Marges, Monde, Numero, Plan, Plein, Point, Rect, Sens};

const PLAN: Plan = Plan {
    largeur: 1280.0,
    hauteur: 800.0,
    ecart: 120.0,
};
const SENS: [Sens; 4] = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas];
/// Hyprland's default border.
const BORD: f64 = 1.0;
const MILIEU: Point = Point { x: 640.0, y: 400.0 };

struct Hasard(u64);

impl Hasard {
    fn below(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }
}

fn cell(colonne: i32, ligne: i32) -> Case {
    Case { colonne, ligne }
}

fn cells(monde: &Monde) -> BTreeMap<Numero, Case> {
    monde.screens().map(|e| (e.0, e.1)).collect()
}

/// ECR-1: no automatic action moves a screen.
#[test]
fn nothing_automatic_moves_a_screen() {
    for graine in 1..=100u64 {
        let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut monde = Monde::new(PLAN, Regles::default());
        let mut ouvertes: Vec<Fenetre> = Vec::new();
        let mut connues = cells(&monde);
        for tour in 0..300 {
            let sens = SENS[hasard.below(4) as usize];
            let numero = 1 + hasard.below(8) as Numero;
            let une = ouvertes
                .get(hasard.below(ouvertes.len().max(1) as u64) as usize)
                .copied();
            match hasard.below(16) {
                0..4 => {
                    ouvertes.push(Fenetre(tour));
                    monde.open(Fenetre(tour), MILIEU, true);
                }
                4 => {
                    ouvertes.push(Fenetre(tour));
                    monde.open_floating(Fenetre(tour), (300.0, 200.0));
                }
                5 | 6 => {
                    if let Some(une) = une {
                        monde.close(une);
                        ouvertes.retain(|f| *f != une);
                    }
                }
                7 => monde.goto(numero),
                8 => monde.navigate(sens),
                9 => monde.move_active(sens),
                10 => {
                    if let Some(une) = une {
                        monde.send_to(une, numero);
                    }
                }
                11 => monde.toggle_float((400.0, 300.0), MILIEU),
                12 => monde.toggle_fullscreen(Plein::Entier),
                13 => monde.toggle_pin(),
                14 => {
                    if let Some(une) = une {
                        monde.focus(une);
                        assert_eq!(monde.active(), Some(une));
                    }
                }
                _ => {
                    let hauteur = 600.0 + hasard.below(900) as f64;
                    let barre = Marges {
                        haut: hasard.below(60) as f64,
                        ..Marges::default()
                    };
                    monde.configure(Plan { hauteur, ..PLAN }, barre, Regles::default());
                }
            }
            // A known screen keeps its cell; none holds two of them.
            let maintenant = cells(&monde);
            for (numero, case) in &connues {
                assert_eq!(maintenant.get(numero), Some(case), "graine {graine}");
            }
            let occupees: BTreeSet<_> = maintenant
                .values()
                .map(|case| (case.colonne, case.ligne))
                .collect();
            assert_eq!(occupees.len(), maintenant.len());
            connues = maintenant;
            // Each window is at one place, and only one.
            let mut posees: Vec<_> = monde
                .placements(Point::default())
                .iter()
                .map(|posee| posee.pose.fenetre)
                .collect();
            posees.sort();
            assert_eq!(posees, ouvertes, "graine {graine}, tour {tour}");
        }
    }
}

/// A plan with holes: `1 . 2` on one row, `3` below it and off course.
fn three_screens() -> Monde {
    let mut monde = Monde::new(PLAN, Regles::default());
    assert_eq!(monde.create(cell(2, 0)), Some(2));
    assert_eq!(monde.create(cell(1, 1)), Some(3));
    assert_eq!(monde.create(cell(2, 0)), None);
    // An empty screen is not a neighbor: each has its window.
    for numero in 1..=3 {
        monde.goto(numero);
        monde.open(Fenetre(100 + u64::from(numero)), MILIEU, true);
    }
    monde.goto(1);
    monde
}

fn box_of(monde: &Monde, fenetre: u64, vue: Point) -> Rect {
    let poses = monde.placements(vue);
    let posee = poses.iter().find(|p| p.pose.fenetre == Fenetre(fenetre));
    posee.unwrap().pose.boite
}

#[test]
fn an_empty_screen_keeps_its_cell_without_being_a_neighbor() {
    let mut monde = three_screens();
    monde.close(Fenetre(102));
    assert_eq!(monde.neighbor_screen(Sens::Droite), Some(3));
    monde.goto(2);
    assert_eq!(monde.cell_of(2), Some(cell(2, 0)));
}

#[test]
fn arrow_keys_skip_gaps_and_reach_everywhere() {
    let mut monde = three_screens();
    let mut suite = |sens| {
        monde.navigate(sens);
        monde.active_screen()
    };
    assert_eq!(suite(Sens::Droite), 2);
    assert_eq!(suite(Sens::Droite), 2);
    assert_eq!(suite(Sens::Gauche), 1);
    assert_eq!(suite(Sens::Bas), 3);
    assert_eq!(suite(Sens::Droite), 2);
}

#[test]
fn arrow_keys_move_from_window_to_window_then_to_the_neighbor_screen() {
    let mut monde = three_screens();
    // Two windows side by side in the first screen, two in the second.
    for (numero, fenetres) in [(1, [1, 2]), (2, [3, 4])] {
        monde.goto(numero);
        monde.close(Fenetre(100 + u64::from(numero)));
        for fenetre in fenetres {
            monde.open(Fenetre(fenetre), MILIEU, true);
        }
    }
    monde.focus(Fenetre(1));
    let mut vues = vec![1];
    for _ in 0..3 {
        monde.navigate(Sens::Droite);
        vues.push(monde.active().unwrap().0);
    }
    assert_eq!(vues, [1, 2, 3, 4]);
    for _ in 0..3 {
        monde.navigate(Sens::Gauche);
        vues.push(monde.active().unwrap().0);
    }
    assert_eq!(vues[4..], [3, 2, 1]);
}

#[test]
fn a_window_at_the_edge_moves_into_the_neighbor_screen() {
    for flotte in [false, true] {
        let mut monde = three_screens();
        monde.open(Fenetre(1), MILIEU, true);
        if flotte {
            monde.toggle_float((400.0, 300.0), MILIEU);
            // First against the edge, then beyond.
            monde.move_active(Sens::Droite);
            assert_eq!(monde.screen_of(Fenetre(1)), Some(1));
        }
        monde.move_active(Sens::Droite);
        assert_eq!(monde.screen_of(Fenetre(1)), Some(2), "flotte : {flotte}");
        assert_eq!(
            (monde.active_screen(), monde.active()),
            (2, Some(Fenetre(1)))
        );
        let entree = box_of(&monde, 1, Point::default()).x;
        assert!(entree - PLAN.origin(cell(2, 0)).x < 25.0);
    }
}

#[test]
fn a_pinned_window_follows_the_view_and_returns_where_it_was_seen() {
    let mut monde = three_screens();
    monde.open_floating(Fenetre(9), (300.0, 200.0));
    let avant = box_of(&monde, 9, Point::default());
    monde.toggle_pin();
    assert_eq!(monde.active(), Some(Fenetre(9)));
    assert_eq!(
        (monde.screen_of(Fenetre(9)), monde.is_pinned(Fenetre(9))),
        (None, true)
    );
    monde.goto(2);
    let vue = PLAN.origin(cell(2, 0));
    assert_eq!(box_of(&monde, 9, vue), avant.translate(vue.x, vue.y));
    monde.focus(Fenetre(9));
    monde.toggle_pin();
    assert_eq!(monde.screen_of(Fenetre(9)), Some(2));
    assert_eq!(box_of(&monde, 9, vue), avant.translate(vue.x, vue.y));
}

/// The keyboard is on a tile: aimed at, the pinned one alone changes.
#[test]
fn resizing_a_pinned_window_leaves_the_tiles_alone() {
    let mut monde = three_screens();
    monde.goto(1);
    let tuile = monde.active().unwrap();
    monde.open_floating(Fenetre(9), (300.0, 200.0));
    monde.toggle_pin();
    monde.focus(tuile);
    let avant = box_of(&monde, tuile.0, Point::default());
    let epinglee = box_of(&monde, 9, Point::default());
    for coin in [
        None,
        Some(Coin {
            gauche: false,
            haut: false,
        }),
    ] {
        let visee = monde.aim_at(Fenetre(9)).unwrap();
        monde.resize((50.0, -20.0), coin);
        monde.restore(visee);
    }
    let apres = box_of(&monde, 9, Point::default());
    assert_eq!((apres.l, apres.h), (epinglee.l + 100.0, epinglee.h - 40.0));
    assert_eq!(box_of(&monde, tuile.0, Point::default()), avant);
    assert_eq!(monde.active(), Some(tuile));
}

#[test]
fn a_window_of_the_plan_stays_at_its_point() {
    let mut monde = three_screens();
    monde.open_floating(Fenetre(9), (300.0, 200.0));
    let avant = box_of(&monde, 9, Point::default());
    monde.anchor(Some(Ancre::Plan), Point::default());
    assert_eq!(monde.anchor_of(Fenetre(9)), Some(Ancre::Plan));
    assert_eq!(box_of(&monde, 9, Point::default()), avant);
    // The view leaves without it, and it does not keep the keyboard.
    monde.goto(2);
    let vue = PLAN.origin(cell(2, 0));
    assert_eq!(box_of(&monde, 9, vue), avant);
    assert_ne!(monde.active(), Some(Fenetre(9)));
    // Asked for, the view goes back to it.
    monde.focus(Fenetre(9));
    assert_eq!(monde.active_screen(), 1);
    // From one anchor to the other it does not move.
    monde.anchor(Some(Ancre::Vue), Point::default());
    assert_eq!(box_of(&monde, 9, Point::default()), avant);
    monde.goto(2);
    assert_eq!(box_of(&monde, 9, vue), avant.translate(vue.x, vue.y));
    monde.focus(Fenetre(9));
    monde.anchor(Some(Ancre::Plan), vue);
    assert_eq!(box_of(&monde, 9, vue), avant.translate(vue.x, vue.y));
    monde.anchor(None, vue);
    assert_eq!(monde.screen_of(Fenetre(9)), Some(2));
    assert_eq!(box_of(&monde, 9, vue), avant.translate(vue.x, vue.y));
}

#[test]
fn moving_a_screen_swaps_the_taken_cells() {
    let mut monde = three_screens();
    monde.move_screen(1, cell(2, 0));
    assert_eq!(
        (monde.cell_of(1), monde.cell_of(2)),
        (Some(cell(2, 0)), Some(cell(0, 0)))
    );
    assert!(!monde.remove_screen(1), "l'écran actif ne se retire pas");
    assert!(!monde.remove_screen(3), "un écran occupé non plus");
    monde.close(Fenetre(103));
    assert!(monde.remove_screen(3));
    assert_eq!(monde.screen_at(cell(1, 1)), None);
}

#[test]
fn a_dialog_opens_over_its_parent() {
    let mut monde = three_screens();
    monde.goto(2);
    // The parent is not in the screen one looks at: the view stays there.
    monde.open_dialog(Fenetre(9), Fenetre(101), (300.0, 200.0));
    assert_eq!(
        (monde.active_screen(), monde.screen_of(Fenetre(9))),
        (2, Some(1))
    );
    let milieu = |n| box_of(&monde, n, Point::default()).center();
    assert_eq!(milieu(9), milieu(101));

    // A narrow parent, at the edge: the dialog stays whole within the screen.
    monde.goto(1);
    monde.open(
        Fenetre(10),
        Point {
            x: 1000.0,
            y: 400.0,
        },
        true,
    );
    monde.open_dialog(Fenetre(11), Fenetre(10), (900.0, 700.0));
    assert_eq!(box_of(&monde, 11, Point::default()).right(), 1280.0 - BORD);
    // Too large for the screen: its start stays visible.
    monde.set_size(Fenetre(11), (2000.0, 900.0));
    let place = box_of(&monde, 11, Point::default());
    assert_eq!((place.x, place.y), (BORD, BORD));
}

#[test]
fn a_dialog_stays_visible_over_a_fullscreen_window() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.open(Fenetre(1), MILIEU, true);
    monde.open_floating(Fenetre(2), (300.0, 200.0));
    monde.focus(Fenetre(1));
    monde.toggle_fullscreen(Plein::Entier);
    monde.open_dialog(Fenetre(3), Fenetre(1), (300.0, 200.0));
    let visibles = |monde: &Monde| -> Vec<u64> {
        let poses = monde.placements(Point::default()).into_iter();
        poses
            .filter(|p| !p.pose.cachee)
            .map(|p| p.pose.fenetre.0)
            .collect()
    };
    // The earlier floating one stays below, the dialog is above.
    assert_eq!(visibles(&monde), [1, 3]);
    assert_eq!(monde.active(), Some(Fenetre(3)));
    monde.close(Fenetre(3));
    assert_eq!(monde.active(), Some(Fenetre(1)));
}

#[test]
fn aiming_at_a_window_does_not_move_the_keyboard() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.open(Fenetre(1), MILIEU, true);
    monde.open(Fenetre(2), MILIEU, true);
    monde.goto(2);
    monde.open(Fenetre(3), MILIEU, true);
    let avant = (monde.active_screen(), monde.active());
    let visee = monde.aim_at(Fenetre(1)).unwrap();
    assert_eq!(monde.active(), Some(Fenetre(1)));
    monde.restore(visee);
    assert_eq!((monde.active_screen(), monde.active()), avant);
    monde.goto(1);
    assert_eq!(monde.active(), Some(Fenetre(2)));
    assert!(monde.aim_at(Fenetre(9)).is_none());
}

#[test]
fn a_screen_changes_number_with_its_windows() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.open(Fenetre(1), MILIEU, true);
    monde.goto(2);
    monde.open(Fenetre(2), MILIEU, true);
    assert!(!monde.renumber(2, 1));
    assert!(!monde.renumber(7, 8));
    assert!(monde.renumber(2, 5));
    assert_eq!(
        (monde.active_screen(), monde.screen_of(Fenetre(2))),
        (5, Some(5))
    );
    assert_eq!(monde.screen_of(Fenetre(1)), Some(1));
}

#[test]
fn un_groupe_se_ouvre_et_se_referme() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.open(Fenetre(1), MILIEU, true);
    monde.open(Fenetre(2), MILIEU, true);
    assert_eq!(monde.groups_of(1).len(), 0);
    assert!(monde.toggle_group(Fenetre(1), MILIEU));
    let groupes = monde.groups_of(1);
    assert_eq!(groupes.len(), 1, "un groupe autour de 1");
    let (_, membres, actif, _) = groupes[0].clone();
    assert_eq!(membres, vec![Fenetre(1)]);
    assert_eq!(actif, Fenetre(1));
    // 2 joins the group of 1: one tile, two tabs.
    assert!(monde.move_into_group(Fenetre(2), Sens::Gauche));
    let (_, membres, actif, _) = monde.groups_of(1)[0].clone();
    assert_eq!(membres, vec![Fenetre(1), Fenetre(2)]);
    assert_eq!(actif, Fenetre(2), "la nouvelle se voit");
    assert_eq!(monde.screen(1).unwrap().occupants(), 1, "une tuile");
    // The cycle shows the other one.
    assert_eq!(monde.cycle_group(Fenetre(2), true), Some(Fenetre(1)));
    assert_eq!(monde.active(), Some(Fenetre(1)));
    // 2 leaves: it tiles again next to the group.
    assert!(monde.move_out_of_group(Fenetre(2), Some(Sens::Droite), MILIEU));
    assert_eq!(monde.groups_of(1).len(), 1);
    assert_eq!(monde.screen(1).unwrap().occupants(), 2);
    assert_eq!(monde.screen_of(Fenetre(2)), Some(1));
    // Closing does not lose anyone.
    monde.close(Fenetre(1));
    assert!(monde.screen(1).unwrap().contains(Fenetre(2)));
    monde.close(Fenetre(2));
    assert!(monde.screen(1).unwrap().is_empty());
}

/// DRI-1: the mode changes under the windows of the plan — to the free one,
/// from it, and from one tiling to another. Nobody is lost, the free plan
/// keeps the box of each window to the pixel, and the pinned one stays held
/// to the view.
#[test]
fn a_mode_change_keeps_every_window_and_the_pinned_one() {
    let mut monde = Monde::new(PLAN, Regles::default());
    for fenetre in 1..=3 {
        monde.open(Fenetre(fenetre), MILIEU, true);
    }
    monde.open_floating(Fenetre(9), (300.0, 200.0));
    monde.toggle_pin();
    assert!(monde.is_pinned(Fenetre(9)));

    let poses = |monde: &Monde| -> BTreeMap<Fenetre, Rect> {
        monde
            .placements(Point::default())
            .into_iter()
            .map(|posee| (posee.pose.fenetre, posee.pose.boite))
            .collect()
    };
    let modes = [
        Rangement::Libre,
        Rangement::Maitre,
        Rangement::Defilant,
        Rangement::Monocle,
        Rangement::Libre,
        Rangement::Dwindle,
    ];
    let mut libres: Option<BTreeMap<Fenetre, Rect>> = None;
    for mode in modes {
        let avant = poses(&monde);
        let tout_le_monde = avant.keys().copied().collect::<BTreeSet<_>>();
        monde.configure(
            PLAN,
            Marges::default(),
            Regles {
                rangement: mode,
                ..Regles::default()
            },
        );
        let apres = poses(&monde);
        let reste = apres.keys().copied().collect::<BTreeSet<_>>();
        assert_eq!(reste, tout_le_monde, "{mode:?} : une fenêtre a disparu");
        if mode == Rangement::Libre {
            // The first time at the box of the tiles, then as it was left.
            let attendues = libres.get_or_insert(avant);
            assert_eq!(&apres, attendues, "{mode:?}");
        }
        assert!(
            monde.is_pinned(Fenetre(9)),
            "{mode:?} : l'épinglée s'est perdue"
        );
        assert_eq!(
            monde.active(),
            Some(Fenetre(9)),
            "{mode:?} : le clavier s'est perdu"
        );
    }
    // The windows of the free plan close without retiling the others.
    monde.configure(
        PLAN,
        Marges::default(),
        Regles {
            rangement: Rangement::Libre,
            ..Regles::default()
        },
    );
    let avant = poses(&monde);
    monde.close(Fenetre(2));
    for (fenetre, boite) in &avant {
        if *fenetre == Fenetre(2) {
            continue;
        }
        let apres = poses(&monde);
        assert_eq!(&apres[fenetre], boite, "fermeture : f{}", fenetre.0);
    }
}

/// A window that leaves a special workspace stands in one place only, even
/// when it goes to the very screen that carried the special.
#[test]
fn a_window_leaves_its_special_workspace_for_good() {
    for vers in [1, 2] {
        let mut monde = Monde::new(PLAN, Regles::default());
        monde.open(Fenetre(1), MILIEU, true);
        monde.send_to_special(Fenetre(1), "magic");
        monde.send_to(Fenetre(1), vers);
        assert_eq!(monde.workspace_of(Fenetre(1)), Some(Ok(vers)));
        assert_eq!(monde.specials().count(), 0, "le spécial vide a survécu");
    }
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.open(Fenetre(1), MILIEU, true);
    for nom in ["magic", "magic", "autre"] {
        monde.send_to_special(Fenetre(1), nom);
        let ou: Vec<_> = monde
            .specials()
            .map(|(nom, _, e)| (nom, e.windows().len()))
            .collect();
        assert_eq!(ou, [(nom, 1)]);
    }
}
