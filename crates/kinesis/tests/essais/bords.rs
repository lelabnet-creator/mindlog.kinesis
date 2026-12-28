//! The edges and the corners (DRI-8), played in Kinesis itself: Hyprland has
//! none.

use std::time::Duration;

use crate::banc::{Banc, wait_for};

/// Three screens in a row, a window in each, seen from the second one.
fn three_screens(bords: &str) -> (Banc, Vec<kinesis_banc::Fenetre>) {
    let configuration = format!(
        "{}\nkinesis.config({{ edges = {bords} }})\n",
        include_str!("../../../../kinesis.lua")
    );
    let banc = Banc::with_config("1280x800", &configuration);
    banc.move_mouse(640.0, 400.0);
    let mut fenetres = Vec::new();
    for (rang, nom) in ["a", "b", "c"].into_iter().enumerate() {
        go(&banc, rang as u32 + 1);
        fenetres.push(banc.window(nom, (300, 200)));
    }
    go(&banc, 2);
    (banc, fenetres)
}

fn go(banc: &Banc, numero: u32) {
    // ALT and the digit of the screen.
    banc.press_keys(&[56, numero + 1]);
    arrives(banc, numero);
}

fn arrives(banc: &Banc, numero: u32) {
    wait_for("la vue arrive", || {
        let etat = banc.state();
        etat.numero == numero && !etat.en_mouvement
    });
}

/// Long enough for a rest of 100 ms to act several times.
fn rest() {
    std::thread::sleep(Duration::from_millis(450));
}

#[test]
fn an_edge_moves_the_view_as_long_as_the_mouse_stays() {
    let (banc, _fenetres) = three_screens("{ scroll = true, delay = 100 }");
    banc.move_mouse(1279.0, 400.0);
    arrives(&banc, 3);
    // Nothing beyond the last one.
    rest();
    assert_eq!(banc.state().numero, 3);
    // From the last one to the first one without letting go.
    banc.move_mouse(0.0, 400.0);
    arrives(&banc, 1);
    // A corner without a place does nothing.
    banc.move_mouse(1279.0, 799.0);
    rest();
    assert_eq!(banc.state().numero, 1);
}

/// A window in hand goes through the edge with the view, and never leaves
/// the mouse on the way (QUO-12); a tile finds a tile's place there.
#[test]
fn a_window_in_hand_crosses_the_edge() {
    let (banc, _fenetres) = three_screens("{ scroll = true, delay = 100 }");
    let place = |nom: &str| {
        let etat = banc.state();
        let f = etat.fenetres.iter().find(|f| f.application == nom).unwrap();
        let x = f64::from(f.position.0) - etat.camera.0;
        let y = f64::from(f.position.1) - etat.camera.1;
        (x, y, etat)
    };
    let crosses = |nom: &str, vers: u32| {
        banc.move_mouse(640.0, 400.0);
        // ALT + SHIFT and the left button.
        banc.key(56, true);
        banc.key(42, true);
        banc.button(272, true);
        banc.move_mouse(700.0, 420.0);
        banc.move_mouse(1279.0, 420.0);
        let (x, y, ..) = place(nom);
        let mut en_route = 0;
        wait_for("la vue arrive", || {
            // The screen and the move from the same answer: between two, the
            // view may leave, and would pass for arrived.
            let (a, b, etat) = place(nom);
            en_route += u32::from(etat.en_mouvement);
            assert!(
                (a - x).abs() <= 1.0 && (b - y).abs() <= 1.0,
                "{a}, {b} et non {x}, {y}"
            );
            etat.numero == vers && !etat.en_mouvement
        });
        assert!(en_route > 3, "la vue a sauté");
        banc.move_mouse(900.0, 420.0);
        banc.button(272, false);
        banc.key(42, false);
        banc.key(56, false);
        rest();
        assert_eq!(banc.active().as_deref(), Some(nom));
        let etat = banc.state();
        let f = etat.fenetres.iter().find(|f| f.application == nom).unwrap();
        assert_eq!(f.ecran, Some(vers));
        f.etat
    };
    assert_eq!(crosses("b", 3), kinesis_ipc::EtatFenetre::Flottante);
    go(&banc, 2);
    let _tuile = banc.tile("tuile");
    assert_eq!(crosses("tuile", 3), kinesis_ipc::EtatFenetre::Rangee);
    // A shortcut takes it along as well; the others lie over its middle.
    banc.move_mouse(100.0, 700.0);
    assert_eq!(banc.active().as_deref(), Some("tuile"));
    banc.key(56, true);
    banc.key(42, true);
    banc.button(272, true);
    banc.move_mouse(160.0, 680.0);
    banc.key(42, false);
    banc.key(2, true);
    banc.key(2, false);
    arrives(&banc, 1);
    banc.button(272, false);
    banc.key(56, false);
    let etat = banc.state();
    let tuile = etat.fenetres.iter().find(|f| f.application == "tuile");
    assert_eq!(tuile.unwrap().ecran, Some(1));
}

#[test]
fn a_mouse_that_only_passes_moves_nothing() {
    let (banc, _fenetres) = three_screens("{ scroll = true, delay = 400 }");
    banc.move_mouse(1279.0, 400.0);
    banc.move_mouse(640.0, 400.0);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(banc.state().numero, 2);
}

#[test]
fn a_corner_leads_to_its_place_once() {
    let (banc, _fenetres) = three_screens(
        r#"{ delay = 100, corners = { top_left = "3", bottom_right = "previous" } }"#,
    );
    banc.move_mouse(0.0, 0.0);
    arrives(&banc, 3);
    // Back and forth, one time per visit.
    banc.move_mouse(1279.0, 799.0);
    arrives(&banc, 2);
    rest();
    assert_eq!(banc.state().numero, 2);
    // The edges stay off.
    banc.move_mouse(1279.0, 400.0);
    rest();
    assert_eq!(banc.state().numero, 2);
}

#[test]
fn off_or_under_a_full_screen_nothing_moves() {
    let (banc, _fenetres) = three_screens("{ delay = 100 }");
    for (x, y) in [(0.0, 400.0), (1279.0, 400.0), (0.0, 0.0), (1279.0, 799.0)] {
        banc.move_mouse(x, y);
        rest();
        assert_eq!(banc.state().numero, 2, "{x}, {y}");
    }
    let (banc, _fenetres) = three_screens("{ scroll = true, delay = 100 }");
    // ALT + F.
    banc.press_keys(&[56, 33]);
    banc.move_mouse(1279.0, 400.0);
    rest();
    assert_eq!(banc.state().numero, 2);
    banc.press_keys(&[56, 33]);
    arrives(&banc, 3);
}

/// A round corner shows what is behind it: the mouse goes there as well
/// (QUO-11). Square, or full screen, the window keeps its corners.
#[test]
fn the_mouse_goes_through_a_round_corner() {
    let banc = Banc::with_config(
        "1280x800",
        r#"
hl.config({
  general = { gaps_in = 0, gaps_out = 0, border_size = 4 },
  decoration = { rounding = 40 },
  input = { follow_mouse = 1 },
})
hl.window_rule({ match = { class = "dessus" }, float = true, size = { 400, 300 }, move = { 300, 200 } })
"#,
    );
    let _dessous = banc.tile("dessous");
    let _dessus = banc.window("dessus", (400, 300));
    let touches = |x: f64, y: f64, attendue: &str| {
        // From elsewhere: over the bottom window first, then there.
        banc.move_mouse(100.0, 700.0);
        wait_for("celle du dessous", || {
            banc.active().as_deref() == Some("dessous")
        });
        banc.move_mouse(x, y);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(banc.active().as_deref(), Some(attendue), "en {x}, {y}");
    };
    // The arc has its center 40 pixels in: at its corner nothing is left, at
    // 12 pixels of the diagonal the window begins, its border just before.
    let coins = [(300.0, 200.0, 1.0, 1.0), (700.0, 200.0, -1.0, 1.0)];
    let bas = [(300.0, 500.0, 1.0, -1.0), (700.0, 500.0, -1.0, -1.0)];
    for (x, y, sx, sy) in coins.into_iter().chain(bas) {
        for (d, attendue) in [
            (2.0, "dessous"),
            (7.0, "dessous"),
            (10.5, "dessus"),
            (14.0, "dessus"),
        ] {
            touches(x + sx * d, y + sy * d, attendue);
        }
        // Along the edge, past the arc.
        touches(x + sx * 45.0, y + sy * 1.0, "dessus");
    }
}
