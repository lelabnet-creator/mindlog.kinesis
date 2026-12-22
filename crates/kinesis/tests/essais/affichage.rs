//! The direct path of the fullscreen (AFF-4): one window covering the
//! screen whole is shown from its own buffer, and the counter of
//! compositions freezes.
//!
//! The bench draws in memory: there is no display engine to hand a dmabuf
//! to, and the analogue of the direct path is presenting the window's
//! buffer as the whole image, without composing the scene. What the
//! counters prove here is the decision and the skip — the same code the
//! session runs, up to the flip it makes on a real screen.

use std::thread::sleep;
use std::time::Duration;

use kinesis_ipc::{EtatFenetre, Rendus};

use crate::banc::{Banc, wait_for};

// The evdev codes of the keys.
const A: u32 = 30;
const F: u32 = 33;

/// The frames of the main output.
fn rendus(banc: &Banc) -> Rendus {
    let etat = banc.state();
    let rendus = etat
        .rendus
        .iter()
        .find(|r| r.rang == 1)
        .unwrap_or_else(|| panic!("pas de sortie principale : {:?}", etat.rendus));
    *rendus
}

/// True when the fullscreen window of this name is in place.
fn plein_ecran(banc: &Banc, nom: &str) -> bool {
    banc.state()
        .fenetres
        .iter()
        .any(|f| f.application == nom && f.etat == EtatFenetre::PleinEcran)
}

#[test]
fn the_fullscreen_window_stops_the_compositions() {
    let banc = Banc::new();
    let fenetre = banc.tile("a");
    // The tile redraws itself at every frame gone, like a terminal with a
    // blinking cursor: its pixels never change, the card composes them all
    // the same.
    fenetre.animer();
    wait_for("la tuile se compose", || rendus(&banc).composees >= 3);

    // Fullscreen: the window takes the whole view, and its own buffer
    // becomes the image of the output. The state sees the window as the
    // whole image; « en direct » is the session's to say, the counters say
    // the rest here.
    banc.alt(&[F]);
    wait_for("plein écran", || plein_ecran(&banc, "a"));
    wait_for("le plein écran vu comme tel", || rendus(&banc).eligible);
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);

    // The window keeps committing its same image: nothing is composed.
    let avant = rendus(&banc);
    sleep(Duration::from_millis(400));
    let apres = rendus(&banc);
    assert_eq!(
        apres.composees, avant.composees,
        "le plein écran se compose encore"
    );
    assert!(
        apres.directs > avant.directs,
        "les tampons du client ne passent plus par l'écran"
    );

    // A keypress reaches the window and composes nothing: what the window
    // shows does not change.
    banc.press_keys(&[A]);
    sleep(Duration::from_millis(200));
    assert_eq!(rendus(&banc).composees, avant.composees);

    // A second window takes the screen back to tiles: the decision falls,
    // the composition returns, the direct frames stop.
    let _b = banc.tile("b");
    wait_for("retour à la composition", || {
        rendus(&banc).composees > avant.composees && !rendus(&banc).eligible
    });
    let directs = rendus(&banc).directs;
    sleep(Duration::from_millis(200));
    assert_eq!(rendus(&banc).directs, directs);
}

/// What the compositor lays above the windows forbids the direct path: the
/// notice of a faulty configuration, like a bar of layer-shell would.
#[test]
fn a_composition_above_the_windows_keeps_composing() {
    let banc = Banc::with_config("1280x800", "kinesis.config({ mouvais = 1 })");
    wait_for("la faute est dite", || banc.state().erreur.is_some());
    let fenetre = banc.tile("a");
    fenetre.animer();
    wait_for("la tuile se compose", || rendus(&banc).composees >= 3);

    banc.alt(&[F]);
    wait_for("plein écran", || plein_ecran(&banc, "a"));
    // The decision refuses what would lose a pixel of the notice.
    sleep(Duration::from_millis(200));
    assert!(!rendus(&banc).eligible);
    let avant = rendus(&banc);
    sleep(Duration::from_millis(400));
    let apres = rendus(&banc);
    assert!(
        apres.composees > avant.composees,
        "la fenêtre plein écran passe au direct sous une composition visible"
    );
    assert_eq!(apres.directs, avant.directs);
}
