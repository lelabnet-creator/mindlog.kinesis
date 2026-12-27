//! The edges and the corners (DRI-8), played in Kinesis itself: Hyprland has
//! none.

use std::time::Duration;

use crate::banc::{Banc, wait_for};

/// Three screens in a row, a window in each, seen from the second one.
fn three_screens(bords: &str) -> (Banc, Vec<kinesis_banc::Fenetre>) {
    let configuration = format!(
        "{}\nkinesis.config({{ bords = {bords} }})\n",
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
    let (banc, _fenetres) = three_screens("{ defiler = true, delai = 100 }");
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

#[test]
fn a_mouse_that_only_passes_moves_nothing() {
    let (banc, _fenetres) = three_screens("{ defiler = true, delai = 400 }");
    banc.move_mouse(1279.0, 400.0);
    banc.move_mouse(640.0, 400.0);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(banc.state().numero, 2);
}

#[test]
fn a_corner_leads_to_its_place_once() {
    let (banc, _fenetres) =
        three_screens(r#"{ delai = 100, coins = { haut_gauche = "3", bas_droite = "previous" } }"#);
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
    let (banc, _fenetres) = three_screens("{ delai = 100 }");
    for (x, y) in [(0.0, 400.0), (1279.0, 400.0), (0.0, 0.0), (1279.0, 799.0)] {
        banc.move_mouse(x, y);
        rest();
        assert_eq!(banc.state().numero, 2, "{x}, {y}");
    }
    let (banc, _fenetres) = three_screens("{ defiler = true, delai = 100 }");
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
