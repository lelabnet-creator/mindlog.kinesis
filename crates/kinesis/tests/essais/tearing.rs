//! The immediate presentation and the variable refresh rate (AFF-5): the
//! wish of a client (`tearing-control`), the rules (`immediate`, `no_vrr`,
//! the `vrr` of a screen), and the decision that reads them. The screen
//! goes without waiting for its scan only when the whole-screening window
//! asks for it and the settings allow it; the vrr follows the fullscreen
//! window of the screen.
//!
//! The bench draws in memory: there is no display engine to tear a flip
//! with, nor a card to arm a vrr on. What the state proves here is the
//! decision — the same one the session runs —, and the honest refusal:
//! without a screen, a vrr stays wanted and never armed, and the
//! asynchronous flip is the decision alone.

use std::thread::sleep;
use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};
use kinesis_ipc::{EtatFenetre, Rendus};

use crate::banc::{Banc, wait_for};

/// The setting that lets the frames tear, Hyprland's
/// `general:allow_tearing`.
const DECHIRURE: &str = "hl.config({ general = { allow_tearing = true } })";

/// The frames of the main output.
pub(crate) fn rendus(banc: &Banc) -> Rendus {
    let etat = banc.state();
    let rendus = etat
        .rendus
        .iter()
        .find(|r| r.rang == 1)
        .unwrap_or_else(|| panic!("pas de sortie principale : {:?}", etat.rendus));
    *rendus
}

/// True when the fullscreen window of this name is in place.
pub(crate) fn plein_ecran(banc: &Banc, nom: &str) -> bool {
    banc.state()
        .fenetres
        .iter()
        .any(|f| f.application == nom && f.etat == EtatFenetre::PleinEcran)
}

/// A fullscreen window of this name, redrawn at every frame like a game
/// that never stops presenting.
pub(crate) fn jeu(banc: &Banc, nom: &str) -> Fenetre {
    let fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        nom,
        Taille::Couvrante(400, 300),
    )
    .unwrap();
    wait_for("plein écran", || plein_ecran(banc, nom));
    fenetre.animer();
    wait_for("le plein écran vu comme tel", || rendus(banc).eligible);
    fenetre
}

/// The wish laid, the whole-screening window torn: the state says the
/// display went without waiting for its scan. A second window takes the
/// screen back to tiles: the decision falls, the wish with it.
#[test]
fn a_torn_fullscreen_goes_without_the_scan() {
    let banc = Banc::with_config("1280x800", DECHIRURE);
    let fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);
    // The rhythm is locked, for now: the client said nothing.
    assert!(!rendus(&banc).dechirure);

    // The wish of the client by `tearing-control`: the next commit
    // carries it, and the decision arms the asynchronous flip.
    fenetre.demander_dechirure();
    wait_for("l'affichage immédiat armé", || rendus(&banc).dechirure);

    // A second window: the whole image is not the window anymore, and the
    // immediate presentation with it.
    let _b = banc.tile("b");
    wait_for("la décision retombée", || {
        !rendus(&banc).dechirure && !rendus(&banc).eligible
    });
}

/// The master switch off: the wish of the client changes nothing, every
/// frame waits for its scan, whatever the game says.
#[test]
fn without_the_switch_nothing_tears() {
    let banc = Banc::new();
    let fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);

    fenetre.demander_dechirure();
    wait_for("le vœu porté", || {
        let r = rendus(&banc);
        r.directs > 0
    });
    sleep(Duration::from_millis(300));
    assert!(
        !rendus(&banc).dechirure,
        "le vœu du client suffit sans allow_tearing"
    );
}

/// The `immediate` rule arms the asynchronous flips of the window alone,
/// without any wish of its client.
#[test]
fn the_immediate_rule_says_it_without_the_client() {
    let banc = Banc::with_config(
        "1280x800",
        &format!(
            "{DECHIRURE}
hl.window_rule({{ match = {{ class = \"a\" }}, immediate = true }})"
        ),
    );
    let _fenetre = jeu(&banc, "a");
    wait_for("l'affichage immédiat armé par la règle", || {
        rendus(&banc).dechirure
    });
}

/// The `immediate` rule wins over the wish the client laid by
/// `tearing-control`, the way Hyprland's `canBeTorn` reads it: a rule
/// that says no keeps the rhythm locked.
#[test]
fn the_immediate_rule_wins_over_the_wish_of_the_client() {
    let banc = Banc::with_config(
        "1280x800",
        &format!(
            "{DECHIRURE}
hl.window_rule({{ match = {{ class = \"a\" }}, immediate = false }})"
        ),
    );
    let fenetre = jeu(&banc, "a");
    fenetre.demander_dechirure();
    wait_for("le vœu porté", || rendus(&banc).directs > 0);
    sleep(Duration::from_millis(300));
    assert!(
        !rendus(&banc).dechirure,
        "la règle immediate = false n'a pas tenu devant le vœu"
    );
}

/// The vrr the settings ask: `0` never, `1` always — and the honest
/// refusal of the bench, where no screen can take it. The `no_vrr` rule
/// of the fullscreen window says no in its turn.
#[test]
fn the_vrr_of_the_settings_follows_the_fullscreen_window() {
    // The default (0): never, even fullscreen.
    let banc = Banc::new();
    let fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);
    sleep(Duration::from_millis(200));
    let r = rendus(&banc);
    assert!(
        !r.vrr_voulu,
        "le vrr par défaut est armé sur un plein écran"
    );
    assert!(!r.vrr_arme);
    drop(fenetre);
    drop(banc);

    // vrr = 1: always, tiled or fullscreen.
    let banc = Banc::with_config("1280x800", "hl.config({ misc = { vrr = 1 } })");
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    assert!(rendus(&banc).vrr_voulu, "le vrr = 1 n'arme pas une tuile");
    // No screen at the bench: the vrr stays wanted, never armed — the
    // honest refusal, the state says both.
    assert!(!rendus(&banc).vrr_arme);
    drop(banc);

    // vrr = 1, and the fullscreen window under a `no_vrr` rule: no.
    let banc = Banc::with_config(
        "1280x800",
        "hl.config({ misc = { vrr = 1 } })
hl.window_rule({ match = { class = \"a\" }, no_vrr = true })",
    );
    let _fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);
    sleep(Duration::from_millis(200));
    assert!(
        !rendus(&banc).vrr_voulu,
        "la règle no_vrr n'a pas tenu devant vrr = 1"
    );
}

/// The vrr = 2 waits for a fullscreen window.
#[test]
fn the_vrr_of_mode_two_waits_for_a_fullscreen_window() {
    let banc = Banc::with_config("1280x800", "hl.config({ misc = { vrr = 2 } })");
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    assert!(
        !rendus(&banc).vrr_voulu,
        "le vrr = 2 s'arme sans plein écran"
    );

    let _fenetre = jeu(&banc, "plein");
    wait_for("le vrr armé sur le plein écran", || {
        rendus(&banc).vrr_voulu
    });
}

/// The `vrr` rule of the screen wins over the setting, the way Hyprland's
/// monitor rule does.
#[test]
fn the_rule_of_the_screen_wins_over_the_settings() {
    // The screen says 0: even the fullscreen of vrr = 2 stays without.
    let banc = Banc::with_config(
        "1280x800",
        "hl.config({ misc = { vrr = 2 } })
hl.workspace_rule({ workspace = \"1\", vrr = 0 })",
    );
    let _fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);
    sleep(Duration::from_millis(200));
    assert!(
        !rendus(&banc).vrr_voulu,
        "la règle vrr = 0 de l'écran n'a pas tenu"
    );
    drop(banc);

    // The screen says 1: a plain tile arms it, against the setting of 0.
    let banc = Banc::with_config(
        "1280x800",
        "hl.config({ misc = { vrr = 0 } })
hl.workspace_rule({ workspace = \"1\", vrr = 1 })",
    );
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    assert!(
        rendus(&banc).vrr_voulu,
        "la règle vrr = 1 de l'écran n'a pas porté"
    );
}

/// The vrr = 3 asks the fullscreen window for the content of a game or a
/// video: the client owns up to it by `wp_content_type_v1`.
#[test]
fn the_game_content_arms_the_vrr_of_mode_three() {
    let banc = Banc::with_config("1280x800", "hl.config({ misc = { vrr = 3 } })");
    let fenetre = jeu(&banc, "a");
    wait_for("l'affichage passe au direct", || rendus(&banc).directs > 0);
    sleep(Duration::from_millis(200));
    assert!(
        !rendus(&banc).vrr_voulu,
        "le vrr = 3 s'arme sur du contenu qui ne dit pas jeu"
    );

    fenetre.declarer_jeu();
    wait_for("le jeu dit, le vrr armé", || rendus(&banc).vrr_voulu);
}
