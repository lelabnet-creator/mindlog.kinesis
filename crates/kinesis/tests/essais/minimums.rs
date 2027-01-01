//! What a client announces as its minimum size holds its tile (DISP-3),
//! played by true clients. No duel: Hyprland shares without looking at it.

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, wait_for};
use crate::reprise::ouvre;

fn banc_regle(regle: &str) -> Banc {
    let configuration = include_str!("../../../../kinesis.lua");
    Banc::with_config("1280x800", &format!("{configuration}\n{regle}\n"))
}

fn demanding(banc: &Banc, nom: &str, (l, h): (i32, i32)) -> Fenetre {
    let socket = banc.dossier.join("wayland-1");
    let fenetre = Fenetre::open(&socket, nom, Taille::Exigeante(l, h)).unwrap();
    wait_for("la tuile est affichée", || {
        banc.state().fenetres.iter().any(|f| f.application == nom)
    });
    fenetre
}

fn width(banc: &Banc, nom: &str) -> i32 {
    banc.place(nom)[2]
}

#[test]
fn a_tile_holds_to_what_its_client_announces() {
    let banc = banc_regle("");
    let _une = banc.tile("une");
    let large = demanding(&banc, "large", (900, 200));
    for layout in ["dwindle", "master", "scrolling"] {
        ouvre(
            &banc,
            &format!(r#"kinesis.dsp.workspace.layout({{ name = "{layout}" }})"#),
        );
        wait_for("la tuile tient son minimum", || {
            width(&banc, "large") >= 900
        });
        assert!(width(&banc, "une") > 0, "{layout}");
    }
    ouvre(
        &banc,
        r#"kinesis.dsp.workspace.layout({ name = "dwindle" })"#,
    );
    let serree = width(&banc, "une");
    assert!(serree < 400, "{serree}");
    // Once it is gone, the other one has the screen again.
    drop(large);
    wait_for("l'autre reprend l'écran", || width(&banc, "une") > 1200);
}

/// Off, the split is the one of Hyprland; a rule speaks before the client.
#[test]
fn a_setting_and_a_rule_have_the_last_word() {
    let banc = banc_regle("kinesis.config({ windows = { respect_min_size = false } })");
    let _une = banc.tile("une");
    let _large = demanding(&banc, "large", (900, 200));
    assert_eq!(width(&banc, "une"), width(&banc, "large"));

    let banc = banc_regle(
        "hl.window_rule({ match = { class = 'large' }, min_size = { 1, 1 } })\n\
         hl.window_rule({ match = { class = 'une' }, min_size = { 800, 1 } })",
    );
    let _une = banc.tile("une");
    let _large = demanding(&banc, "large", (900, 200));
    wait_for("la règle tient sa fenêtre", || width(&banc, "une") >= 800);
    assert!(width(&banc, "large") < 500);
}

/// The title band is not taken out of what the client needs.
#[test]
fn the_title_band_comes_on_top_of_the_minimum() {
    let banc = banc_regle(
        "kinesis.config({ decoration = { title_bar = { enabled = true, height = 40 } }, \
         dwindle = { preserve_split = true }, master = { orientation = 'top' } })",
    );
    let _une = banc.tile("une");
    let _haute = demanding(&banc, "haute", (100, 500));
    ouvre(
        &banc,
        r#"kinesis.dsp.workspace.layout({ name = "master" })"#,
    );
    wait_for("la hauteur tient sous le titre", || {
        banc.place("haute")[3] >= 500 && banc.place("une")[3] > 0
    });
}
