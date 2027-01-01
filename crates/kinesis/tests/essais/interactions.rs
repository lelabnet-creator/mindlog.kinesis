//! What one asks of a tiled layout, played by true clients (DISP-7): the
//! preview of the next split, a width in pixels, the neighbors at the edge.

use crate::banc::{Banc, wait_for};
use crate::reprise::ouvre;

const CONFIGURATION: &str = include_str!("../../../../kinesis.lua");

fn banc_regle(regle: &str) -> Banc {
    Banc::with_config("1280x800", &format!("{CONFIGURATION}\n{regle}\n"))
}

fn message(banc: &Banc, quoi: &str) {
    ouvre(banc, &format!(r#"hl.dsp.layout("{quoi}")"#));
}

/// How many pixels differ between two images inside this box.
fn changes(banc: &Banc, avant: &crate::banc::Image, [x, y, l, h]: [i32; 4]) -> usize {
    let apres = banc.capture();
    let colonnes = (x..x + l).step_by(7);
    colonnes
        .flat_map(|x| (y..y + h).step_by(7).map(move |y| (x as u32, y as u32)))
        .filter(|(x, y)| avant.pixel(*x, *y) != apres.pixel(*x, *y))
        .count()
}

/// The preview covers what the next window takes, and nothing else.
#[test]
fn the_preview_is_where_the_window_opens() {
    for (sens, moitie) in [("up", [0, 0, 1280, 400]), ("down", [0, 400, 1280, 400])] {
        let banc = banc_regle("hl.config({ general = { border_size = 2 } })");
        let _une = banc.tile("une");
        let sans = banc.capture();
        message(&banc, &format!("preselect {sens}"));
        wait_for("l'aperçu se voit", || changes(&banc, &sans, moitie) > 1000);
        let avec = banc.capture();
        let _neuve = banc.tile("neuve");
        let [x, y, l, h] = banc.place("neuve");
        // Just inside the four edges, the fill; well outside, nothing.
        let dedans = [
            (x + 20, y + 20),
            (x + l - 20, y + 20),
            (x + 20, y + h - 20),
            (x + l - 20, y + h - 20),
        ];
        for (px, py) in dedans {
            let (px, py) = (px as u32, py as u32);
            assert_ne!(sans.pixel(px, py), avec.pixel(px, py), "{sens} {px},{py}");
        }
        let dehors = if sens == "up" { y + h + 20 } else { y - 20 } as u32;
        for px in (30..1250).step_by(50) {
            assert_eq!(
                sans.pixel(px, dehors),
                avec.pixel(px, dehors),
                "{sens} {px}"
            );
        }
    }
}

/// Given up, or off, nothing shows.
#[test]
fn the_preview_goes_away() {
    let tout = [0, 0, 1280, 800];
    let banc = banc_regle("");
    let _une = banc.tile("une");
    let sans = banc.capture();
    message(&banc, "preselect right");
    wait_for("l'aperçu se voit", || changes(&banc, &sans, tout) > 1000);
    message(&banc, "preselect none");
    wait_for("l'aperçu s'en va", || changes(&banc, &sans, tout) == 0);

    let banc = banc_regle("kinesis.config({ dwindle = { split_preview = false } })");
    let _une = banc.tile("une");
    let sans = banc.capture();
    message(&banc, "preselect right");
    assert_eq!(changes(&banc, &sans, tout), 0);
}

#[test]
fn a_column_takes_pixels_and_lets_its_neighbors_show() {
    let banc = banc_regle(
        "kinesis.config({ windows = { layout = 'scrolling', gaps_in = 0, gaps_out = 0 }, \
         scrolling = { column_width = '700px', fit_method = 'smart', adjacent_preview = 40 } })",
    );
    let _fenetres = ["a", "b", "c"].map(|nom| banc.tile(nom));
    wait_for("les colonnes ont leur largeur", || {
        ["a", "b", "c"].iter().all(|nom| {
            let largeur = banc.place(nom)[2];
            (694..=700).contains(&largeur)
        })
    });
    // 700 leaves no room for another one: the middle one is centered.
    ouvre(&banc, r#"hl.dsp.focus({ direction = "left" })"#);
    wait_for("la colonne du milieu se centre", || {
        let [x, _, l, _] = banc.place("b");
        (x + l / 2 - 640).abs() <= 1
    });
    message(&banc, "colresize 1.0");
    wait_for("les voisines dépassent", || {
        let [x, _, l, _] = banc.place("b");
        (40..=43).contains(&x) && (1194..=1200).contains(&l)
    });
}
