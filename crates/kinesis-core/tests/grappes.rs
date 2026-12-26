//! The magnetism of the free plan (DRI-3): dragged windows snap onto
//! their neighbors, snapped windows form clusters, and a cluster moves
//! with whoever drags one of its members — until the pull tears it off.

use kinesis_core::tuiles::{Rangement, Regles};
use kinesis_core::{Ecran, Fenetre, Marges, Rect};

const ECRAN: Rect = Rect::new(0.0, 0.0, 1280.0, 800.0);

fn libre() -> Regles {
    Regles {
        rangement: Rangement::Libre,
        ..Regles::default()
    }
}

/// A screen on the free plan, with these two windows floating at these
/// boxes, the first one with the keyboard.
fn paire(a: Rect, b: Rect) -> Ecran {
    let regles = libre();
    let mut ecran = Ecran::new(ECRAN, Marges::default(), &regles);
    ecran.open_floating(Fenetre(1), (a.l, a.h), &regles);
    ecran.open_floating(Fenetre(2), (b.l, b.h), &regles);
    ecran.set_floating_box(Fenetre(1), a);
    ecran.set_floating_box(Fenetre(2), b);
    ecran.focus(Fenetre(1));
    ecran
}

/// A drag of the mouse in one motion.
fn tire(ecran: &mut Ecran, delta: (f64, f64), regles: &Regles) {
    ecran.drag(delta, (0.0, 0.0), regles);
}

/// The same, as a real mouse makes it: a pixel at a time.
fn traine(ecran: &mut Ecran, (dx, dy): (i32, i32), regles: &Regles) {
    let mut retenue = (0.0, 0.0);
    for _ in 0..dx.abs().max(dy.abs()) {
        let pas = (f64::from(dx.signum()), f64::from(dy.signum()));
        retenue = ecran.drag(pas, retenue, regles);
    }
}

fn boite(ecran: &Ecran, fenetre: u64) -> Rect {
    ecran.floating_box(Fenetre(fenetre)).unwrap()
}

/// Two windows side by side, glued: a gap of ten pixels between them,
/// the one the tiles keep.
fn collees() -> Ecran {
    paire(
        Rect::new(100.0, 100.0, 100.0, 80.0),
        Rect::new(210.0, 100.0, 100.0, 80.0),
    )
}

#[test]
fn dragged_near_another_it_snaps_at_the_gap() {
    let regles = libre();
    let mut ecran = paire(
        Rect::new(150.0, 100.0, 100.0, 80.0),
        Rect::new(300.0, 100.0, 100.0, 80.0),
    );
    // One push whose raw landing comes within the threshold of the gap
    // the tiles keep: the right edge is caught and set exactly.
    tire(&mut ecran, (44.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(190.0, 100.0, 100.0, 80.0));
    // And the edges stand glued: carried sideways, the neighbor follows.
    tire(&mut ecran, (0.0, 30.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(190.0, 130.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(300.0, 130.0, 100.0, 80.0));
}

#[test]
fn a_snapped_window_drags_its_neighbor() {
    let regles = libre();
    let mut ecran = collees();
    // Pushed toward the neighbor — and sideways: the two keep step.
    tire(&mut ecran, (30.0, 20.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(130.0, 120.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(240.0, 120.0, 100.0, 80.0));
    // Pushed away: the glue stretches, the neighbor stands.
    tire(&mut ecran, (-12.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(118.0, 120.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(240.0, 120.0, 100.0, 80.0));
    // Pushed again, past the stretch of the glue: torn, it goes alone.
    tire(&mut ecran, (-40.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(78.0, 120.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(240.0, 120.0, 100.0, 80.0));
}

#[test]
fn pulled_far_enough_it_detaches_for_good() {
    let regles = libre();
    let mut ecran = collees();
    tire(&mut ecran, (-100.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(0.0, 100.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(210.0, 100.0, 100.0, 80.0));
    // The glue has torn: the neighbor no longer stirs.
    tire(&mut ecran, (5.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(5.0, 100.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(210.0, 100.0, 100.0, 80.0));
}

#[test]
fn a_cluster_of_three_moves_as_a_block() {
    let regles = libre();
    let mut ecran = Ecran::new(ECRAN, Marges::default(), &regles);
    for (fenetre, x) in [(1, 100.0), (2, 210.0), (3, 320.0)] {
        ecran.open_floating(Fenetre(fenetre), (100.0, 80.0), &regles);
        ecran.set_floating_box(Fenetre(fenetre), Rect::new(x, 100.0, 100.0, 80.0));
    }
    // The head shoved toward the row: the push crosses the whole chain —
    // the middle one and the far end come with it.
    ecran.focus(Fenetre(1));
    tire(&mut ecran, (25.0, 0.0), &regles);
    for (fenetre, x) in [(1, 125.0), (2, 235.0), (3, 345.0)] {
        assert_eq!(boite(&ecran, fenetre), Rect::new(x, 100.0, 100.0, 80.0));
    }
    // The head carried sideways: the whole cluster slides as a block.
    tire(&mut ecran, (0.0, 45.0), &regles);
    for (fenetre, x) in [(1, 125.0), (2, 235.0), (3, 345.0)] {
        assert_eq!(boite(&ecran, fenetre), Rect::new(x, 145.0, 100.0, 80.0));
    }
    // The middle one shoved toward the far end: the near glue, pulled,
    // tears — the cluster lets a member go when it is dragged against it.
    ecran.focus(Fenetre(2));
    tire(&mut ecran, (25.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(125.0, 145.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(260.0, 145.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 3), Rect::new(370.0, 145.0, 100.0, 80.0));
}

#[test]
fn the_top_aligns_with_the_top() {
    let regles = libre();
    // Coming in diagonally, toward the left of the neighbor: the facing
    // gap catches the right edge, and the tops line up.
    let mut ecran = paire(
        Rect::new(400.0, 150.0, 100.0, 80.0),
        Rect::new(700.0, 200.0, 100.0, 80.0),
    );
    tire(&mut ecran, (194.0, 54.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(590.0, 200.0, 100.0, 80.0));
    // Edges level, side by side: glued, and the neighbor follows upward.
    tire(&mut ecran, (0.0, -20.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(590.0, 180.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(700.0, 180.0, 100.0, 80.0));
}

#[test]
fn the_top_aligns_with_the_bottom() {
    let regles = libre();
    // Coming in from above, over the neighbor's own width: the top comes
    // to rest on the bottom edge, and the left edges line up.
    let mut ecran = paire(
        Rect::new(200.0, 100.0, 100.0, 80.0),
        Rect::new(400.0, 200.0, 100.0, 80.0),
    );
    tire(&mut ecran, (196.0, 176.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(400.0, 280.0, 100.0, 80.0));
    // And the glued pair moves together, pushed upward.
    tire(&mut ecran, (0.0, -20.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(400.0, 260.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(400.0, 180.0, 100.0, 80.0));
}

#[test]
fn the_magnet_aligns_without_superimposing() {
    let regles = libre();
    let mut ecran = paire(
        Rect::new(396.0, 220.0, 100.0, 80.0),
        Rect::new(400.0, 200.0, 100.0, 80.0),
    );
    // Lining the starts up would lay the dragged one on the other: the
    // magnet gives the alignment up, and moves nothing.
    tire(&mut ecran, (0.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(396.0, 220.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(400.0, 200.0, 100.0, 80.0));
}

#[test]
fn a_threshold_of_zero_turns_the_magnet_off() {
    let regles = Regles {
        aimant: 0.0,
        ..libre()
    };
    let mut ecran = collees();
    tire(&mut ecran, (30.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(130.0, 100.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(210.0, 100.0, 100.0, 80.0));
}

#[test]
fn the_tiled_layouts_never_magnetize() {
    let regles = Regles::default();
    let mut ecran = Ecran::new(ECRAN, Marges::default(), &regles);
    ecran.open(Fenetre(1), ECRAN.center(), &regles, true);
    ecran.open_floating(Fenetre(2), (100.0, 80.0), &regles);
    ecran.open_floating(Fenetre(3), (100.0, 80.0), &regles);
    ecran.set_floating_box(Fenetre(2), Rect::new(150.0, 100.0, 100.0, 80.0));
    ecran.set_floating_box(Fenetre(3), Rect::new(264.0, 100.0, 100.0, 80.0));
    ecran.focus(Fenetre(2));
    // Within the threshold of the facing gap, but no free plan: the push
    // is a plain carry, the neighbor does not stir.
    tire(&mut ecran, (6.0, 0.0), &regles);
    assert_eq!(boite(&ecran, 2), Rect::new(156.0, 100.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 3), Rect::new(264.0, 100.0, 100.0, 80.0));
}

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

/// Whatever the drags, nobody is lost, nothing turns into nonsense, and
/// windows that cover each other never glue: the magnet only joins edges
/// that face each other.
#[test]
fn the_clusters_survive_the_gestures() {
    let regles = libre();
    let mut hasard = Hasard(0x9e37_79b9_7f4a_7c15);
    let mut ecran = Ecran::new(ECRAN, Marges::default(), &regles);
    for fenetre in 1..=9u64 {
        let (l, h) = (60.0 + hasard.real(240.0), 50.0 + hasard.real(180.0));
        ecran.open_floating(Fenetre(fenetre), (l, h), &regles);
        let boite = Rect::new(hasard.real(ECRAN.l - l), hasard.real(ECRAN.h - h), l, h);
        ecran.set_floating_box(Fenetre(fenetre), boite);
    }
    for tour in 0..300 {
        let menee = 1 + hasard.below(9);
        ecran.focus(Fenetre(menee));
        let delta = (hasard.real(60.0) - 30.0, hasard.real(60.0) - 30.0);
        tire(&mut ecran, delta, &regles);
        let quoi = format!("tour {tour}, fenêtre {menee}, delta {delta:?}");
        assert_eq!(ecran.windows().len(), 9, "{quoi}");
        let boxes: Vec<_> = (1..=9u64).map(|f| boite(&ecran, f)).collect();
        for boite in &boxes {
            assert!(boite.l.is_finite() && boite.h.is_finite(), "{quoi}");
        }
        // On one axis: where the box starts and where it ends.
        let bornes = |boite: &Rect, vertical: bool| {
            if vertical {
                (boite.y, boite.bottom())
            } else {
                (boite.x, boite.right())
            }
        };
        let seuil = regles.aimant;
        let ecart = regles.entre.gauche + regles.entre.droite;
        for (rang, a) in boxes.iter().enumerate() {
            for b in &boxes[rang + 1..] {
                for vertical in [false, true] {
                    let (a1, a2) = bornes(a, vertical);
                    let (b1, b2) = bornes(b, vertical);
                    let jeu = (b1 - a2).max(a1 - b2);
                    let partage = (a2.min(b2) - a1.max(b1)).max(0.0);
                    if jeu >= 0.0 && jeu <= ecart + seuil && partage > 1.0 {
                        // Glued: then they do not cover each other.
                        let l = a.right().min(b.right()) - a.x.max(b.x);
                        let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
                        assert!(l <= 0.0 || h <= 0.0, "{quoi} : {a:?} sur {b:?}");
                    }
                }
            }
        }
    }
}

/// A real mouse moves a pixel at a time: an aligned window lets go once
/// the mouse has gone past the threshold, and is back under it.
#[test]
fn a_slow_drag_gets_away_from_an_alignment() {
    let regles = libre();
    // Tops level, too far apart to be glued.
    let mut ecran = paire(
        Rect::new(100.0, 200.0, 100.0, 80.0),
        Rect::new(700.0, 200.0, 100.0, 80.0),
    );
    // Held first, then let go, exactly where the mouse is.
    traine(&mut ecran, (0, 8), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(100.0, 200.0, 100.0, 80.0));
    traine(&mut ecran, (0, 20), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(100.0, 220.0, 100.0, 80.0));
}

/// Approached slowly, the neighbor is caught at the gap, waits for the
/// mouse to catch up, then is pushed: no shiver, and no pixel lost.
#[test]
fn a_slow_drag_glues_waits_then_pushes() {
    let regles = libre();
    let mut ecran = paire(
        Rect::new(100.0, 100.0, 100.0, 80.0),
        Rect::new(250.0, 100.0, 100.0, 80.0),
    );
    let mut retenue = (0.0, 0.0);
    for pas in 1..=60 {
        retenue = ecran.drag((1.0, 0.0), retenue, &regles);
        let souris = 100.0 + f64::from(pas);
        let (a, b) = if souris < 132.0 {
            (souris, 250.0) // on its way
        } else if souris < 140.0 {
            (140.0, 250.0) // caught at the gap, ahead of the mouse
        } else {
            (souris, souris + 110.0) // pushing the neighbor
        };
        assert_eq!(boite(&ecran, 1).x, a, "pas {pas}");
        assert_eq!(boite(&ecran, 2).x, b, "pas {pas}");
    }
}

/// Caught at the gap, then taken back: it lets go under the mouse, and
/// the neighbor has not stirred.
#[test]
fn a_slow_drag_taken_back_lets_go() {
    let regles = libre();
    let mut ecran = paire(
        Rect::new(100.0, 100.0, 100.0, 80.0),
        Rect::new(250.0, 100.0, 100.0, 80.0),
    );
    let mut retenue = (0.0, 0.0);
    for _ in 0..35 {
        retenue = ecran.drag((1.0, 0.0), retenue, &regles);
    }
    assert_eq!(boite(&ecran, 1).x, 140.0);
    for _ in 0..15 {
        retenue = ecran.drag((-1.0, 0.0), retenue, &regles);
    }
    assert_eq!(boite(&ecran, 1).x, 120.0);
    assert_eq!(boite(&ecran, 2).x, 250.0);
    assert_eq!(retenue, (0.0, 0.0));
}

/// A command that places a window is no drag: it lands where it was told,
/// and its neighbors stay.
#[test]
fn a_push_is_exact_on_the_free_plan() {
    let mut ecran = collees();
    ecran.push((3.0, 5.0));
    assert_eq!(boite(&ecran, 1), Rect::new(103.0, 105.0, 100.0, 80.0));
    assert_eq!(boite(&ecran, 2), Rect::new(210.0, 100.0, 100.0, 80.0));
}
