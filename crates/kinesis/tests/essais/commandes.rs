//! What the hands and the tools ask of the layouts (DISP-12): the shortcuts
//! of the delivered configuration, a gesture, and what the native IPC tells.

use crate::abonnement::Abonne;
use crate::banc::{Banc, wait_for};
use crate::reprise::ouvre;

const LIVREE: &str = include_str!("../../../../kinesis.lua");
const CTRL: u32 = 29;
const SHIFT: u32 = 42;
const I: u32 = 23;
const L: u32 = 38;
const N: u32 = 49;

fn delivered(plus: &str) -> Banc {
    Banc::with_config("1280x800", &format!("{LIVREE}\n{plus}\n"))
}

fn layout_is(banc: &Banc, nom: &str) {
    wait_for(&format!("la disposition {nom}"), || {
        banc.state().rangement == nom
    });
}

#[test]
fn a_shortcut_goes_through_the_layouts() {
    let banc = delivered("");
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    layout_is(&banc, "dwindle");
    for nom in ["master", "scrolling", "monocle", "free", "dwindle"] {
        banc.alt(&[CTRL, L]);
        layout_is(&banc, nom);
    }
}

/// An island from a key: named by itself, laid out, then gone; and the map.
#[test]
fn shortcuts_make_an_island_and_open_the_map() {
    let banc = delivered("kinesis.config({ windows = { layout = 'free' } })");
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    ouvre(&banc, "hl.dsp.window.move({ x = 900, y = 560 })");
    wait_for("b posée", || banc.place("b")[..2] == [900, 560]);
    banc.alt(&[I]);
    wait_for("un îlot", || banc.state().ilots.len() == 1);
    let ilot = banc.state().ilots[0].clone();
    assert_eq!((ilot.nom.as_str(), ilot.fenetres), ("îlot 1", 1));
    assert!(ilot.active);
    assert_eq!(ilot.rangement, "free");
    // Its border is in it.
    let (b, bord) = (banc.place("b"), b_border(&banc));
    assert_eq!(ilot.position, (b[0] - bord, b[1] - bord));
    assert_eq!(ilot.taille, (b[2] + 2 * bord, b[3] + 2 * bord));
    // Another one takes the next name.
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:a" })"#);
    banc.alt(&[I]);
    wait_for("un second îlot", || banc.state().ilots.len() == 2);
    assert!(banc.state().ilots.iter().any(|i| i.nom == "îlot 2"));
    banc.alt(&[CTRL, I]);
    let second = || banc.state().ilots.into_iter().find(|i| i.nom == "îlot 2");
    wait_for("l'îlot rangé", || {
        second().is_some_and(|ilot| ilot.rangement == "dwindle")
    });
    banc.alt(&[SHIFT, I]);
    wait_for("l'îlot défait", || second().is_none());

    assert!(!banc.state().carte);
    banc.alt(&[N]);
    wait_for("la carte", || banc.state().carte);
    banc.alt(&[N]);
    wait_for("la carte refermée", || !banc.state().carte);
}

fn b_border(banc: &Banc) -> i32 {
    let ilot = &banc.state().ilots[0];
    (ilot.taille.0 - banc.place("b")[2]) / 2
}

/// Any of these actions may be given to the fingers.
#[test]
fn a_gesture_changes_the_layout() {
    let banc = delivered(
        "hl.gesture({ fingers = 4, direction = 'up', action = function()
           hl.dispatch(kinesis.dsp.workspace.layout({ name = 'next' }))
         end })",
    );
    let _a = banc.window("a", (300, 200));
    crate::gestes::start(&banc, 4, (0.0, -400.0), None);
    crate::gestes::end(&banc);
    layout_is(&banc, "master");
}

/// A menu that shows the layout learns of a change without asking.
#[test]
fn a_subscriber_hears_of_a_new_layout() {
    let banc = delivered("");
    let _a = banc.window("a", (300, 200));
    wait_for("la vue au repos", || !banc.state().en_mouvement);
    let mut abonne = Abonne::subscribe(&banc.dossier.join("kinesis-wayland-1.sock"));
    let premier = abonne.next_state().expect("l'état initial");
    assert_eq!(premier.rangement, "dwindle");
    banc.alt(&[CTRL, L]);
    let appris = std::iter::from_fn(|| abonne.next_state()).any(|etat| etat.rangement == "master");
    assert!(appris);
}

/// The renderer is chosen once a session: another one in the settings says
/// when it will draw.
#[test]
fn another_renderer_waits_for_the_next_session() {
    // The suite may impose one, and then the setting chooses nothing.
    if std::env::var_os("KINESIS_RENDU").is_some() {
        return;
    }
    let banc = delivered("");
    let dit = || banc.journal().contains("à la prochaine session");
    let eval = |lua: &str| crate::configuration::request(&banc, &format!("eval {lua}"));
    eval("kinesis.config({ windows = { snap = 11 } })");
    assert!(!dit());
    eval("kinesis.config({ render = { backend = 'wgpu' } })");
    wait_for("l'avis", dit);
    assert!(banc.journal().contains("rendu par gles"));
}
