//! The gestures of the touchpad (QUO-4), from the fingers to what
//! `hl.gesture` does of them.

use std::fs;

use kinesis_ipc::{Configurer, Declaration, Demande, Espece, EtatFenetre, Geste, Reponse};
use serde_json::json;

use crate::banc::{Banc, wait_for};

/// Fingers that play, in ten steps.
pub(crate) fn play(banc: &Banc, doigts: u32, (x, y): (f64, f64), echelle: Option<f64>) {
    start(banc, doigts, (x, y), echelle);
    end(banc);
}

pub(crate) fn start(banc: &Banc, doigts: u32, (x, y): (f64, f64), echelle: Option<f64>) {
    let dire = |geste| assert_eq!(banc.request(&Demande::Geste(geste)), Reponse::Fait);
    let pincement = echelle.is_some();
    dire(Geste::Debut { doigts, pincement });
    for pas in 1..=10 {
        dire(Geste::Suite {
            x: x / 10.0,
            y: y / 10.0,
            echelle: 1.0 + (echelle.unwrap_or(1.0) - 1.0) * f64::from(pas) / 10.0,
        });
    }
}

pub(crate) fn end(banc: &Banc) {
    let fin = Geste::Fin { annule: false };
    assert_eq!(banc.request(&Demande::Geste(fin)), Reponse::Fait);
}

/// What the configuration wrote since the last time.
fn said(banc: &Banc) -> String {
    let fichier = banc.dossier.join("kinesis.lua.trace");
    let texte = fs::read_to_string(&fichier).unwrap_or_default();
    // Empty, a shell has just created it and is about to write: taken away,
    // its word would be lost.
    if !texte.is_empty() {
        let _ = fs::remove_file(&fichier);
    }
    texte
}

const NOTER: &str = "local TRACE = os.getenv('KINESIS_CONFIG') .. '.trace'
local function noter(n)
    local f = io.open(TRACE, 'a') f:write(n, ' ') f:close()
end
";

/// The five gestures of the configuration of the user, as they are written
/// there: a function that launches a command. Each one answers its own
/// fingers, and nothing else.
#[test]
fn the_gestures_of_the_user_play() {
    let gestes = [
        ("up", 3, "vue"),
        ("pinchin", 4, "applis"),
        ("pinchout", 4, "bureau"),
        ("left", 4, "avis"),
        ("up", 4, "expose"),
    ];
    let mut lua = NOTER.to_owned();
    for (direction, doigts, nom) in gestes {
        lua += &format!(
            "hl.gesture({{ direction = '{direction}', fingers = {doigts}, action = function()
                hl.dispatch(hl.dsp.exec_cmd('printf \"{nom} \" >> ' .. TRACE))
            end }})\n"
        );
    }
    let banc = Banc::with_config("1280x800", &lua);
    assert_eq!(banc.state().erreur, None);
    let jeux = [
        (3, (0.0, -200.0), None, "vue "),
        (4, (0.0, 0.0), Some(1.8), "applis "),
        (4, (0.0, 0.0), Some(0.5), "bureau "),
        (4, (-200.0, 0.0), None, "avis "),
        (4, (10.0, -200.0), None, "expose "),
    ];
    for (doigts, course, echelle, attendu) in jeux {
        play(&banc, doigts, course, echelle);
        let mut dit = String::new();
        wait_for(attendu, || {
            dit += &said(&banc);
            !dit.is_empty()
        });
        assert_eq!(dit, attendu);
    }
    // The other way, or too short: nothing.
    play(&banc, 3, (0.0, 200.0), None);
    play(&banc, 4, (0.0, 200.0), None);
    play(&banc, 3, (0.0, -3.0), None);
    play(&banc, 4, (0.0, 0.0), Some(1.05));
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert_eq!(said(&banc), "");
}

#[test]
fn a_gesture_tells_its_phases() {
    let lua = format!(
        "{NOTER}
        hl.gesture({{ direction = 'pinch', fingers = 3, action = {{
            start = function(e) noter(e.phase .. ':' .. e.direction .. ':' .. e.fingers) end,
            update = function(e) if e.scale > 1.99 then noter('double') end end,
            finish = function(e) noter(e.phase .. ':' .. e.type .. ':' .. tostring(e.cancelled)) end,
        }} }})
        hl.gesture({{ direction = 'swipe', fingers = 3, mods = 'SUPER', action = {{
            update = function(e) noter(e.delta.x) end,
        }} }})"
    );
    let banc = Banc::with_config("1280x800", &lua);
    assert_eq!(banc.state().erreur, None);
    play(&banc, 3, (0.0, 0.0), Some(2.0));
    assert_eq!(said(&banc), "start:PINCH_IN:3 double end:pinch:false ");
    // This one asks for Super.
    play(&banc, 3, (100.0, 0.0), None);
    assert_eq!(said(&banc), "");
    banc.key(125, true);
    play(&banc, 3, (100.0, 0.0), None);
    banc.key(125, false);
    assert_eq!(said(&banc), "10.0 ".repeat(10));
}

/// The view follows the fingers to the neighbor screen, and comes back if
/// they did not go far enough.
#[test]
fn the_fingers_lead_the_view() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.gesture({ direction = 'horizontal', fingers = 3, action = 'workspace' })
        hl.config({ gestures = { workspace_swipe_min_speed_to_force = 0 } })
        hl.bind('SUPER + b', hl.dsp.focus({ workspace = 2 }))
        hl.bind('SUPER + a', hl.dsp.focus({ workspace = 1 }))",
    );
    assert_eq!(banc.state().erreur, None);
    let _a = banc.tile("a");
    banc.press_keys(&[125, 48]);
    let _b = banc.tile("b");
    banc.press_keys(&[125, 30]);
    let calme = || wait_for("la vue se pose", || !banc.state().en_mouvement);
    calme();
    let depart = banc.state().camera.0;
    // Against the fingers: to the left, they pull the right screen in.
    start(&banc, 3, (-100.0, 0.0), None);
    let etat = banc.state();
    assert!(etat.camera.0 > depart + 200.0, "{:?}", etat.camera);
    assert_eq!(etat.numero, 1);
    end(&banc);
    calme();
    assert_eq!((banc.state().camera.0, banc.state().numero), (depart, 1));
    play(&banc, 3, (-200.0, 0.0), None);
    calme();
    assert_eq!(banc.state().numero, 2);
    assert!(banc.state().camera.0 >= depart + 1280.0);
    // Beyond the last one, a new screen; but not beyond an empty one.
    for _ in 0..2 {
        play(&banc, 3, (-200.0, 0.0), None);
        calme();
        assert_eq!(banc.state().numero, 3);
    }
    play(&banc, 3, (200.0, 0.0), None);
    calme();
    assert_eq!(banc.state().numero, 2);
}

/// A gesture declared in the database plays like one of the Lua, after a
/// restart too, until it is forgotten (QUO-25).
#[test]
fn a_gesture_needs_no_lua() {
    let mut banc = Banc::with_config("1280x800", "");
    let declarer = |banc: &Banc, valeur| {
        let demande = Demande::Configurer(Configurer {
            motif: String::new(),
            changements: vec![Declaration {
                espece: Espece::Gesture,
                nom: "agrandir".into(),
                valeur,
            }],
            ..Configurer::default()
        });
        let reponse = banc.request(&demande);
        assert!(matches!(reponse, Reponse::Configure { .. }), "{reponse:?}");
    };
    let agrandie = |banc: &Banc| {
        let _tuile = banc.tile("a");
        play(banc, 3, (0.0, -200.0), None);
        let fenetres = banc.state().fenetres;
        fenetres[0].etat == EtatFenetre::PleinEcran
    };
    assert!(!agrandie(&banc));
    let geste = json!({ "direction": "up", "fingers": 3, "action": "fullscreen" });
    declarer(&banc, Some(geste));
    assert!(agrandie(&banc));
    banc.restart(true);
    assert!(agrandie(&banc));
    declarer(&banc, None);
    assert!(!agrandie(&banc));
}

/// The gestures that act on the active window, and those that change their
/// mind when the fingers stop short.
#[test]
fn the_fingers_handle_the_window() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.gesture({ direction = 'up', fingers = 3, action = 'fullscreen' })
        hl.gesture({ direction = 'down', fingers = 3, action = 'float' })
        hl.gesture({ direction = 'swipe', fingers = 4, action = 'move' })
        hl.gesture({ direction = 'swipe', fingers = 5, action = 'resize' })
        hl.gesture({ direction = 'pinch', fingers = 2, action = 'cursorZoom', mode = 'live' })
        hl.gesture({ direction = 'left', fingers = 3, action = 'special', workspace_name = 'm' })
        hl.gesture({ direction = 'pinchout', fingers = 3, action = 'close' })",
    );
    assert_eq!(banc.state().erreur, None);
    let _tuiles = [banc.tile("a"), banc.tile("b")];
    let etat = |nom: &str| {
        let fenetres = banc.state().fenetres;
        fenetres
            .into_iter()
            .find(|f| f.application == nom)
            .map(|f| f.etat)
    };
    let (a, b) = (banc.place("a"), banc.place("b"));
    // The active tile changes places with its neighbor.
    play(&banc, 4, (-50.0, 0.0), None);
    assert_eq!((banc.place("a"), banc.place("b")), (b, a));
    // Fullscreen, then given up.
    start(&banc, 3, (0.0, -30.0), None);
    assert_eq!(etat("b"), Some(EtatFenetre::PleinEcran));
    end(&banc);
    assert_eq!(etat("b"), Some(EtatFenetre::Rangee));
    play(&banc, 3, (0.0, -200.0), None);
    assert_eq!(etat("b"), Some(EtatFenetre::PleinEcran));
    play(&banc, 3, (0.0, -200.0), None);
    assert_eq!(etat("b"), Some(EtatFenetre::Rangee));
    // Floating, it follows the fingers.
    play(&banc, 3, (0.0, 200.0), None);
    assert_eq!(etat("b"), Some(EtatFenetre::Flottante));
    let [x, y, l, h] = banc.place("b");
    play(&banc, 4, (80.0, 20.0), None);
    assert_eq!(banc.place("b"), [x + 80, y + 20, l, h]);
    let [x, y, l, h] = banc.place("b");
    banc.move_mouse(f64::from(x + l) - 5.0, f64::from(y + h) - 5.0);
    play(&banc, 5, (60.0, 10.0), None);
    assert_eq!(banc.place("b"), [x, y, l + 60, h + 10]);
    // The lens follows the spread of the fingers.
    play(&banc, 2, (0.0, 0.0), Some(2.0));
    assert_eq!(banc.state().zoom, 2.0);
    play(&banc, 2, (0.0, 0.0), Some(0.5));
    assert_eq!(banc.state().zoom, 1.0);
    // The special space comes over the screen, and goes the same way.
    let hyprctl = crate::groupes::Instance::from_kinesis(&banc.dossier);
    let ouvert = || {
        let ecrans = hyprctl.request("j/monitors");
        let ecrans: serde_json::Value = serde_json::from_str(&ecrans).unwrap();
        ecrans[0]["specialWorkspace"]["name"] == "special:m"
    };
    play(&banc, 3, (-200.0, 0.0), None);
    assert!(ouvert());
    play(&banc, 3, (-200.0, 0.0), None);
    assert!(!ouvert());
    // Closed for good only when the pinch is frank.
    play(&banc, 3, (0.0, 0.0), Some(0.95));
    assert!(etat("b").is_some());
    play(&banc, 3, (0.0, 0.0), Some(0.5));
    wait_for("b se ferme", || etat("b").is_none());
}

/// The fingers push the scrolling tape, which stops on a column.
#[test]
fn the_fingers_push_the_tape() {
    let banc = Banc::with_config(
        "1280x800",
        "kinesis.config({ windows = { layout = 'scrolling', border = 0, gaps_in = 0, gaps_out = 0 } })
        hl.gesture({ direction = 'horizontal', fingers = 3, action = 'scroll_move' })",
    );
    assert_eq!(banc.state().erreur, None);
    let _tuiles = ["a", "b", "c", "d"].map(|nom| banc.tile(nom));
    let calme = || wait_for("la bande se pose", || !banc.state().en_mouvement);
    calme();
    let avant = banc.place("c")[0];
    start(&banc, 3, (300.0, 0.0), None);
    calme();
    assert_eq!(banc.place("c")[0], avant + 300);
    end(&banc);
    calme();
    // Once let go, a whole column shows at the edge it is nearest to.
    let places = ["a", "b", "c", "d"].map(|nom| banc.place(nom));
    let entiere = |[x, _, l, _]: &[i32; 4]| *x == 0 || x + l == 1280;
    assert!(places.iter().any(entiere), "{places:?}");
}
