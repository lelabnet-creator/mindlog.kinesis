//! The shortcuts and the `hl.*` API, for real; and against Hyprland.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kinesis_banc::{Oracle, SESSION};
use kinesis_ipc::{Demande, EtatFenetre, Reponse};

use crate::banc::{Banc, wait_for};
use crate::rangement::{Hasard, draws};

const ALT: u32 = 56;
const SUPER: u32 = 125;
const MAJ: u32 = 42;
const GAUCHE: u32 = 0x110;
const DROITE: u32 = 0x111;

/// The keys of the duels, by their evdev code.
const TOUCHES: [u32; 11] = [
    SUPER, SUPER, MAJ, 29, ALT, // les modificateurs
    2, 3, 16, 30, 28, 105, // &, é, a, q, Entrée, gauche en azerty
];

/// Shortcuts drawn at random: each one writes its number into `trace`.
fn configuration(hasard: &mut Hasard) -> String {
    let mut lua = String::from(
        "hl.config({ input = { kb_layout = 'fr' } })
        local function noter(n, mode) return function()
            local f = io.open(TRACE, 'a') f:write(n, ' ') f:close()
            if mode then hl.dispatch(hl.dsp.submap(mode)) end
        end end\n",
    );
    let mut lier = |lua: &mut String, numero: u32| {
        let mut touches = Vec::new();
        for modificateur in ["SUPER", "SHIFT", "CTRL", "ALT"] {
            if hasard.under(if modificateur == "SUPER" { 2 } else { 4 }) == 0 {
                touches.push(modificateur);
            }
        }
        touches.push(hasard.among(&[
            "ampersand",
            "eacute",
            "1",
            "code:10",
            "code:11",
            "a",
            "A",
            "q",
            "Return",
            "return",
            "left",
            "LEFT",
            "SUPER_L",
            "Shift_L",
        ]));
        let mode = hasard.among(&["nil", "nil", "nil", "'m'", "'reset'"]);
        let mut options = String::new();
        for option in [
            "release",
            "non_consuming",
            "ignore_mods",
            "submap_universal",
        ] {
            if hasard.under(5) == 0 {
                write!(options, "{option} = true, ").unwrap();
            }
        }
        let touches = touches.join(" + ");
        // One out of six switches sub-mode without going through a function.
        let direct = mode != "nil" && numero.is_multiple_of(3);
        let action = if direct {
            format!("hl.dsp.submap({mode})")
        } else {
            format!("noter({numero}, {mode})")
        };
        writeln!(lua, "hl.bind('{touches}', {action}, {{ {options} }})").unwrap();
    };
    for numero in 0..14 {
        lier(&mut lua, numero);
    }
    let retour = random_reset(&lua);
    writeln!(lua, "hl.define_submap('m', {retour}function()").unwrap();
    for numero in 14..20 {
        lier(&mut lua, numero);
    }
    lua + "end)\n"
}

/// Every other time, the sub-mode serves only once.
fn random_reset(lua: &str) -> &'static str {
    if lua.len().is_multiple_of(2) {
        "'reset', "
    } else {
        ""
    }
}

/// Keys that sink and release out of order.
fn keystrokes(hasard: &mut Hasard, nombre: usize) -> Vec<(u32, bool)> {
    let mut tenues: Vec<u32> = Vec::new();
    let mut frappes = Vec::new();
    for _ in 0..nombre {
        let touche = hasard.among(&TOUCHES);
        if let Some(rang) = tenues.iter().position(|t| *t == touche) {
            tenues.remove(rang);
            frappes.push((touche, false));
        } else if tenues.len() < 4 {
            tenues.push(touche);
            frappes.push((touche, true));
        }
    }
    frappes.extend(tenues.into_iter().map(|touche| (touche, false)));
    frappes
}

fn duel(graine: u64) {
    let mut hasard = Hasard::new(graine);
    let lua = configuration(&mut hasard);
    let frappes = keystrokes(&mut hasard, 120);

    let hote = Banc::with_config("1280x800", "");
    let dossier = hote.dossier.join("oracle");
    let chez_lui = format!("TRACE = '{SESSION}/trace'\n{lua}");
    let _oracle = Oracle::launch(&hote.dossier.join("wayland-1"), &dossier, &chez_lui).unwrap();
    wait_for("Hyprland a le clavier", || hote.active().is_some());

    let chez_nous = format!("TRACE = os.getenv('KINESIS_CONFIG') .. '.trace'\n{lua}");
    let banc = Banc::with_config("1280x800", &chez_nous);
    assert_eq!(banc.state().erreur, None);
    let fichier = banc.dossier.join("kinesis.lua.trace");
    let lire = |fichier: &Path| fs::read_to_string(fichier).unwrap_or_default();
    let mut lui = String::new();
    let mut journal = String::new();
    let mut dit = 0;
    for (touche, enfoncee) in &frappes {
        for cible in [&hote, &banc] {
            cible.key(*touche, *enfoncee);
        }
        // Hyprland answers when it can.
        let nous = lire(&fichier);
        for _ in 0..40 {
            lui = lire(&dossier.join("trace"));
            if lui == nous {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let signe = if *enfoncee { '+' } else { '-' };
        write!(journal, "{signe}{touche} ").unwrap();
        assert_eq!(nous, lui, "graine {graine}\n{lua}\n{journal}");
        journal.push_str(nous[dit..].trim_end());
        journal.push(' ');
        dit = nous.len();
    }
    println!(
        "graine {graine} : {} raccourcis joués",
        lui.split(' ').count() - 1
    );
}

#[test]
fn shortcuts_against_hyprland() {
    draws(8, duel);
}

#[test]
fn the_shortcuts_in_azerty() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.config({ input = { kb_layout = 'fr', kb_variant = 'azerty' } })
        hl.bind('SUPER + eacute', hl.dsp.focus({ workspace = 2 }))
        hl.bind('SUPER + Right', hl.dsp.focus({ workspace = '+1' }))
        hl.bind('SUPER + Left', hl.dsp.focus({ workspace = '-1' }))
        hl.bind('SUPER + ALT + Right', hl.dsp.window.move({ workspace = '+1' }))
        hl.bind('SUPER + ALT + SHIFT + code:10', hl.dsp.window.move({ follow = false, workspace = 1 }))
        hl.bind('SUPER + F', hl.dsp.window.fullscreen())
        hl.bind('SUPER + p', hl.dsp.focus({ workspace = 'previous' }))",
    );
    let _a = banc.tile("a");
    let ecran = || {
        let etat = banc.state();
        (etat.numero, etat.fenetres[0].ecran.unwrap())
    };
    let (droite, gauche) = (106, 105);
    banc.press_keys(&[SUPER, 3]);
    assert_eq!(ecran(), (2, 1));
    banc.press_keys(&[SUPER, gauche]);
    banc.press_keys(&[SUPER, gauche]);
    assert_eq!(ecran(), (1, 1));
    banc.press_keys(&[SUPER, ALT, droite]);
    assert_eq!(ecran(), (2, 2));
    banc.press_keys(&[SUPER, 33]);
    assert_eq!(banc.state().fenetres[0].etat, EtatFenetre::PleinEcran);
    banc.press_keys(&[SUPER, 33]);
    banc.press_keys(&[SUPER, ALT, MAJ, 2]);
    assert_eq!(ecran(), (2, 1));
    banc.press_keys(&[SUPER, 25]);
    assert_eq!(ecran(), (1, 1));
}

#[test]
fn a_function_sees_and_changes_the_state() {
    let banc = Banc::with_config(
        "1280x800",
        "local fichier = os.getenv('KINESIS_CONFIG') .. '.trace'
        local function noter(...)
            local f = io.open(fichier, 'a') f:write(table.concat({ ... }, ' '), '\\n') f:close()
        end
        hl.on('hyprland.start', function() noter('début') end)
        hl.on('config.reloaded', function() noter('relue') end)
        hl.on('keybinds.submap', function(nom) noter('mode', '<' .. nom .. '>') end)
        hl.bind('SUPER + a', function()
            local f = hl.get_active_window()
            hl.dispatch(hl.dsp.window.move({ workspace = 3, window = f }))
            local apres = hl.get_active_window()
            noter(f.class, f.workspace.id, apres.workspace.id, apres.size.x, #hl.get_windows())
            hl.config({ general = { border_size = 7 } })
            noter(kinesis.get_config('fenetres.bordure'), hl.get_active_workspace().windows)
        end)
        hl.define_submap('m', function() hl.bind('b', hl.dsp.submap('reset')) end)
        hl.bind('SUPER + m', hl.dsp.submap('m'))
        hl.env('SALUT', 'à toi')
        hl.bind('SUPER + e', hl.dsp.exec_cmd('echo \"$SALUT\" $WAYLAND_DISPLAY >> ' .. fichier))
        local fois = 0
        hl.bind('SUPER + t', function()
            local t
            t = hl.timer(function()
                fois = fois + 1
                noter('tic', fois)
                if fois == 3 then t:set_enabled(false) end
            end, { timeout = 10, type = 'repeat' })
        end)
        local lien
        lien = hl.bind('SUPER + r', function() noter('une fois') lien:remove() end)",
    );
    let _a = banc.tile("a");
    let trace = banc.dossier.join("kinesis.lua.trace");
    let lire = || fs::read_to_string(&trace).unwrap_or_default();
    let suite = |attendue: &str| {
        wait_for(&format!("« {attendue} »"), || lire().ends_with(attendue));
    };
    suite("début\n");
    // The codes: A is key 30, B 48, E 18, M 50, R 19, T 20.
    banc.press_keys(&[SUPER, 30]);
    // Border of 1 at Hyprland's origin, of 2 here.
    suite("a 1 3 1236 1\n7 1\n");
    assert_eq!(banc.place("a")[2], 1280 - 2 * (20 + 7));

    banc.press_keys(&[SUPER, 50]);
    assert_eq!(banc.state().sous_mode, "m");
    banc.press_keys(&[48]);
    assert_eq!(banc.state().sous_mode, "");
    suite("mode <m>\nmode <>\n");

    banc.press_keys(&[SUPER, 18]);
    suite("à toi wayland-1\n");
    banc.press_keys(&[SUPER, 20]);
    suite("tic 1\ntic 2\ntic 3\n");
    std::thread::sleep(Duration::from_millis(60));
    suite("tic 3\n");
    banc.press_keys(&[SUPER, 19]);
    banc.press_keys(&[SUPER, 19]);
    suite("tic 3\nune fois\n");
    // A fault in a function gets told, without breaking anything.
    let texte = fs::read_to_string(banc.dossier.join("kinesis.lua")).unwrap();
    let fautive = "\nhl.bind('SUPER + x', function() rien() end)";
    let ligne = format!("kinesis.lua:{}:", texte.lines().count() + 1);
    fs::write(banc.dossier.join("kinesis.lua"), texte + fautive).unwrap();
    suite("relue\n");
    banc.press_keys(&[SUPER, 45]);
    let erreur = banc.state().erreur.unwrap();
    assert!(erreur.contains(&ligne), "{erreur}");
}

#[test]
fn a_held_key_repeats() {
    let banc = Banc::with_config(
        "1280x800",
        "kinesis.config({ clavier = { delai = 60, cadence = 50 } })
        hl.bind('SUPER + left', hl.dsp.window.resize({ x = 10, y = 0, relative = true }), { repeating = true })",
    );
    let _a = banc.window("a", (300, 200));
    let largeur = || banc.place("a")[2];
    banc.key(SUPER, true);
    banc.key(105, true);
    assert_eq!(largeur(), 310);
    wait_for("elle grandit", || largeur() >= 350);
    banc.key(105, false);
    let finale = largeur();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(largeur(), finale);
    banc.key(SUPER, false);
}

#[test]
fn windows_get_grabbed_by_the_mouse() {
    let banc = Banc::new();
    let _a = banc.window("a", (300, 200));
    let [x, y, l, h] = banc.place("a");
    banc.move_mouse(f64::from(x) + 280.0, f64::from(y) + 180.0);
    banc.key(ALT, true);
    // Alt + right button: the closest corner follows the mouse.
    banc.button(DROITE, true);
    banc.move_mouse(f64::from(x) + 320.0, f64::from(y) + 200.0);
    banc.button(DROITE, false);
    assert_eq!(banc.place("a"), [x, y, l + 40, h + 20]);
    // Alt + shift + left button: the whole window.
    banc.key(MAJ, true);
    banc.button(GAUCHE, true);
    banc.move_mouse(f64::from(x) + 220.0, f64::from(y) + 130.0);
    banc.button(GAUCHE, false);
    assert_eq!(banc.place("a"), [x - 100, y - 70, l + 40, h + 20]);
    // Released, it no longer follows.
    banc.move_mouse(10.0, 10.0);
    assert_eq!(banc.place("a")[0], x - 100);
}

#[test]
fn a_carried_tile_settles_where_you_drop_it() {
    let banc = Banc::new();
    let _tuiles = [banc.tile("a"), banc.tile("b")];
    let (a, b) = (banc.place("a"), banc.place("b"));
    banc.move_mouse(100.0, 400.0);
    banc.key(ALT, true);
    banc.key(MAJ, true);
    banc.button(GAUCHE, true);
    banc.move_mouse(700.0, 400.0);
    banc.move_mouse(1200.0, 400.0);
    let etat = banc.state();
    let prise = etat.fenetres.iter().find(|f| f.application == "a").unwrap();
    assert_eq!(prise.etat, EtatFenetre::Flottante);
    let [x, y, l, h] = banc.place("a");
    assert!((x..x + l).contains(&1200) && (y..y + h).contains(&400));
    banc.button(GAUCHE, false);
    assert_eq!((banc.place("a"), banc.place("b")), (b, a));
}

#[test]
fn the_mouse_activates_and_the_wheel_acts() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.config({ input = { follow_mouse = 1 } })
        hl.bind('SUPER + mouse_down', hl.dsp.focus({ workspace = '+1' }))
        hl.bind('SUPER + mouse_up', hl.dsp.focus({ workspace = '-1' }))",
    );
    let _tuiles = [banc.tile("a"), banc.tile("b")];
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.move_mouse(100.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("a"));
    banc.move_mouse(1000.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.key(SUPER, true);
    // Upwards: `mouse_down`, as in Hyprland. Two notches in a row count as
    // one.
    for _ in 0..2 {
        assert_eq!(banc.request(&Demande::Molette(-1)), Reponse::Fait);
    }
    assert_eq!(banc.state().numero, 2);
}
