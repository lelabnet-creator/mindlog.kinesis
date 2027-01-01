//! What the free plan attracts a dragged window to, the lines that show it,
//! and where a new window goes (DISP-9). Hyprland has no such layout: no
//! duel here either.

use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, wait_for};
use crate::reprise::{ECRITURE, ouvre};

const CONFIGURATION: &str = include_str!("../../../../kinesis.lua");
const CTRL: u32 = 29;

fn free_plan(regle: &str) -> Banc {
    Banc::with_config(
        "1280x800",
        &format!(
            "{CONFIGURATION}\n\
             kinesis.config({{ windows = {{ layout = 'free', border = 0 }}, \
             decoration = {{ highlights = {{ brackets = false, ripple = false, \
             color = '#ff00ff' }} }} }})\n{regle}\n"
        ),
    )
}

fn put(banc: &Banc, nom: &str, [x, y]: [i32; 2]) {
    ouvre(
        banc,
        &format!(r#"hl.dsp.focus({{ window = "class:{nom}" }})"#),
    );
    ouvre(banc, &format!("hl.dsp.window.move({{ x = {x}, y = {y} }})"));
    is_at(banc, nom, [x, y]);
}

fn is_at(banc: &Banc, nom: &str, [x, y]: [i32; 2]) {
    let mut vue = [0; 4];
    for _ in 0..200 {
        vue = banc.place(nom);
        if vue[..2] == [x, y] {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{nom} attendue en {x},{y}, vue en {vue:?}");
}

/// Takes a window by this point, and carries it along these steps.
fn carry(banc: &Banc, (x, y): (f64, f64), pas: &[(f64, f64)]) {
    for touche in [56, 42] {
        banc.key(touche, true);
    }
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    for (dx, dy) in pas {
        banc.move_mouse(x + dx, y + dy);
    }
}

fn let_go(banc: &Banc) {
    banc.button(0x110, false);
    for touche in [42, 56] {
        banc.key(touche, false);
    }
}

fn is_line([r, v, b]: [u8; 3]) -> bool {
    r > 180 && v < 90 && b > 180
}

/// Lined up with another, a line says so while the hand holds it. Control
/// silences the magnet, and the line with it.
#[test]
fn a_line_shows_what_a_window_lines_up_with() {
    let banc = free_plan("");
    let _fenetres = [banc.window("a", (300, 200)), banc.window("b", (300, 200))];
    put(&banc, "b", [700, 80]);
    put(&banc, "a", [100, 520]);
    carry(&banc, (200.0, 600.0), &[(592.0, 0.0)]);
    is_at(&banc, "a", [700, 520]);
    wait_for("le guide se voit entre les deux", || {
        is_line(banc.capture().pixel(700, 400))
    });
    assert!(!is_line(banc.capture().pixel(720, 400)));
    banc.key(CTRL, true);
    banc.move_mouse(791.0, 600.0);
    is_at(&banc, "a", [691, 520]);
    wait_for("plus de guide sans aimant", || {
        !is_line(banc.capture().pixel(700, 400))
    });
    banc.key(CTRL, false);
    banc.move_mouse(792.0, 600.0);
    is_at(&banc, "a", [700, 520]);
    let_go(&banc);
    wait_for("le guide part avec la main", || {
        !is_line(banc.capture().pixel(700, 400))
    });
    is_at(&banc, "a", [700, 520]);
}

/// The settings reach the hand: how far it lets go, what attracts, and
/// whether a line shows.
#[test]
fn the_settings_of_the_magnet_reach_the_hand() {
    let banc = free_plan(
        "kinesis.config({ windows = { snap = 10 }, free = { detach_distance = 40, \
         snap_to_view = false, snap_to_centers = false, grid = 100, guides = false } })",
    );
    let _fenetres = [banc.window("a", (300, 200)), banc.window("b", (200, 100))];
    put(&banc, "b", [740, 80]);
    put(&banc, "a", [130, 520]);
    let prise = (200.0, 600.0);
    // Caught by the edge of the other, then pulled back, then too far.
    carry(&banc, prise, &[(602.0, 0.0), (640.0, 0.0)]);
    is_at(&banc, "a", [740, 520]);
    assert!(!is_line(banc.capture().pixel(740, 400)));
    banc.move_mouse(prise.0 + 651.0, prise.1);
    is_at(&banc, "a", [781, 520]);
    // The view says nothing, the grid does.
    banc.move_mouse(prise.0 - 112.0, prise.1);
    is_at(&banc, "a", [18, 520]);
    banc.move_mouse(prise.0 + 65.0, prise.1);
    is_at(&banc, "a", [200, 520]);
    let_go(&banc);
}

#[test]
fn a_window_opens_in_the_first_free_place() {
    let banc = free_plan("kinesis.config({ free = { placement = 'free' } })");
    let _a = banc.window("a", (600, 300));
    is_at(&banc, "a", [20, 20]);
    let _b = banc.window("b", (600, 300));
    is_at(&banc, "b", [630, 20]);
    let _c = banc.window("c", (600, 300));
    is_at(&banc, "c", [20, 330]);
}

#[test]
fn a_window_opens_near_the_active_one() {
    let banc = free_plan("kinesis.config({ free = { placement = 'near' } })");
    let _a = banc.window("a", (300, 200));
    put(&banc, "a", [60, 60]);
    let _b = banc.window("b", (250, 150));
    is_at(&banc, "b", [60, 270]);
}

#[test]
fn a_window_opens_under_the_mouse() {
    let banc = free_plan("kinesis.config({ free = { placement = 'pointer' } })");
    banc.move_mouse(900.0, 300.0);
    let _a = banc.window("a", (300, 200));
    is_at(&banc, "a", [750, 200]);
    // In a corner, it stays in sight.
    banc.move_mouse(1270.0, 790.0);
    let _b = banc.window("b", (300, 200));
    is_at(&banc, "b", [980, 600]);
}

/// A program finds its place again, the session over or not.
#[test]
fn a_window_opens_where_its_program_last_had_one() {
    let mut banc = free_plan("kinesis.config({ free = { placement = 'last' } })");
    let a = banc.window("a", (300, 200));
    put(&banc, "a", [70, 90]);
    drop(a);
    wait_for("a est fermée", || banc.state().fenetres.is_empty());
    let b = banc.window("b", (300, 200));
    is_at(&banc, "b", [490, 300]);
    let a = banc.window("a", (300, 200));
    is_at(&banc, "a", [70, 90]);
    drop((a, b));
    wait_for("tout est fermé", || banc.state().fenetres.is_empty());
    std::thread::sleep(ECRITURE);
    banc.restart(false);
    let _a = banc.window("a", (300, 200));
    is_at(&banc, "a", [70, 90]);
}

/// A window that opens as a tab takes the place of its group, which stays.
#[test]
fn a_tab_does_not_move_its_group() {
    let banc = free_plan("kinesis.config({ free = { placement = 'free' } })");
    let _a = banc.window("a", (300, 200));
    put(&banc, "a", [400, 300]);
    ouvre(&banc, "hl.dsp.group.toggle()");
    let avant = banc.place("a");
    let socket = banc.dossier.join("wayland-1");
    let _b = Fenetre::open(&socket, "b", Taille::Suivie(300, 200)).unwrap();
    wait_for("b est le second onglet", || {
        banc.active().as_deref() == Some("b")
    });
    assert_eq!(banc.place("b")[..2], avant[..2]);
}
