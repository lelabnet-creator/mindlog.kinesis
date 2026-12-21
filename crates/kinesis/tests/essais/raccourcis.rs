//! Les raccourcis et l'API `hl.*`, en vrai ; et contre Hyprland.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::Duration;

use kinesis_banc::{Oracle, SESSION};
use kinesis_ipc::{Demande, EtatFenetre, Reponse};

use crate::banc::{Banc, attendre};
use crate::rangement::{Hasard, tirages};

const ALT: u32 = 56;
const SUPER: u32 = 125;
const MAJ: u32 = 42;
const GAUCHE: u32 = 0x110;
const DROITE: u32 = 0x111;

/// Les touches des duels, par leur code evdev.
const TOUCHES: [u32; 11] = [
    SUPER, SUPER, MAJ, 29, ALT, // les modificateurs
    2, 3, 16, 30, 28, 105, // &, é, a, q, Entrée, gauche en azerty
];

/// Des raccourcis tirés au sort : chacun écrit son numéro dans `trace`.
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
            if hasard.sous(if modificateur == "SUPER" { 2 } else { 4 }) == 0 {
                touches.push(modificateur);
            }
        }
        touches.push(hasard.parmi(&[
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
        let mode = hasard.parmi(&["nil", "nil", "nil", "'m'", "'reset'"]);
        let mut options = String::new();
        for option in [
            "release",
            "non_consuming",
            "ignore_mods",
            "submap_universal",
        ] {
            if hasard.sous(5) == 0 {
                write!(options, "{option} = true, ").unwrap();
            }
        }
        let touches = touches.join(" + ");
        // Un sur six change de sous-mode sans passer par une fonction.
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
    let retour = hasard_retour(&lua);
    writeln!(lua, "hl.define_submap('m', {retour}function()").unwrap();
    for numero in 14..20 {
        lier(&mut lua, numero);
    }
    lua + "end)\n"
}

/// Une fois sur deux, le sous-mode ne sert qu'une fois.
fn hasard_retour(lua: &str) -> &'static str {
    if lua.len().is_multiple_of(2) {
        "'reset', "
    } else {
        ""
    }
}

/// Des touches qui s'enfoncent et se relâchent dans le désordre.
fn frappes(hasard: &mut Hasard, nombre: usize) -> Vec<(u32, bool)> {
    let mut tenues: Vec<u32> = Vec::new();
    let mut frappes = Vec::new();
    for _ in 0..nombre {
        let touche = hasard.parmi(&TOUCHES);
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
    let frappes = frappes(&mut hasard, 120);

    let hote = Banc::avec("1280x800", "");
    let dossier = hote.dossier.join("oracle");
    let chez_lui = format!("TRACE = '{SESSION}/trace'\n{lua}");
    let _oracle = Oracle::lancer(&hote.dossier.join("wayland-1"), &dossier, &chez_lui).unwrap();
    attendre("Hyprland a le clavier", || hote.active().is_some());

    let chez_nous = format!("TRACE = os.getenv('KINESIS_CONFIG') .. '.trace'\n{lua}");
    let banc = Banc::avec("1280x800", &chez_nous);
    assert_eq!(banc.etat().erreur, None);
    let fichier = banc.dossier.join("kinesis.lua.trace");
    let lire = |fichier: &Path| fs::read_to_string(fichier).unwrap_or_default();
    let mut lui = String::new();
    let mut journal = String::new();
    let mut dit = 0;
    for (touche, enfoncee) in &frappes {
        for cible in [&hote, &banc] {
            cible.touche(*touche, *enfoncee);
        }
        // Hyprland répond quand il peut.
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
fn raccourcis_contre_hyprland() {
    tirages(8, duel);
}

#[test]
fn les_raccourcis_en_azerty() {
    let banc = Banc::avec(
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
    let _a = banc.tuile("a");
    let ecran = || {
        let etat = banc.etat();
        (etat.numero, etat.fenetres[0].ecran.unwrap())
    };
    let (droite, gauche) = (106, 105);
    banc.touches(&[SUPER, 3]);
    assert_eq!(ecran(), (2, 1));
    banc.touches(&[SUPER, gauche]);
    banc.touches(&[SUPER, gauche]);
    assert_eq!(ecran(), (1, 1));
    banc.touches(&[SUPER, ALT, droite]);
    assert_eq!(ecran(), (2, 2));
    banc.touches(&[SUPER, 33]);
    assert_eq!(banc.etat().fenetres[0].etat, EtatFenetre::PleinEcran);
    banc.touches(&[SUPER, 33]);
    banc.touches(&[SUPER, ALT, MAJ, 2]);
    assert_eq!(ecran(), (2, 1));
    banc.touches(&[SUPER, 25]);
    assert_eq!(ecran(), (1, 1));
}

#[test]
fn une_fonction_voit_et_change_l_etat() {
    let banc = Banc::avec(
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
    let _a = banc.tuile("a");
    let trace = banc.dossier.join("kinesis.lua.trace");
    let lire = || fs::read_to_string(&trace).unwrap_or_default();
    let suite = |attendue: &str| {
        attendre(&format!("« {attendue} »"), || lire().ends_with(attendue));
    };
    suite("début\n");
    // Les codes : A est la touche 30, B 48, E 18, M 50, R 19, T 20.
    banc.touches(&[SUPER, 30]);
    // Bordure de 1 à l'origine d'Hyprland, de 2 ici.
    suite("a 1 3 1236 1\n7 1\n");
    assert_eq!(banc.place("a")[2], 1280 - 2 * (20 + 7));

    banc.touches(&[SUPER, 50]);
    assert_eq!(banc.etat().sous_mode, "m");
    banc.touches(&[48]);
    assert_eq!(banc.etat().sous_mode, "");
    suite("mode <m>\nmode <>\n");

    banc.touches(&[SUPER, 18]);
    suite("à toi wayland-1\n");
    banc.touches(&[SUPER, 20]);
    suite("tic 1\ntic 2\ntic 3\n");
    std::thread::sleep(Duration::from_millis(60));
    suite("tic 3\n");
    banc.touches(&[SUPER, 19]);
    banc.touches(&[SUPER, 19]);
    suite("tic 3\nune fois\n");
    // Une faute dans une fonction se dit, sans rien casser.
    let texte = fs::read_to_string(banc.dossier.join("kinesis.lua")).unwrap();
    let fautive = "\nhl.bind('SUPER + x', function() rien() end)";
    let ligne = format!("kinesis.lua:{}:", texte.lines().count() + 1);
    fs::write(banc.dossier.join("kinesis.lua"), texte + fautive).unwrap();
    suite("relue\n");
    banc.touches(&[SUPER, 45]);
    let erreur = banc.etat().erreur.unwrap();
    assert!(erreur.contains(&ligne), "{erreur}");
}

#[test]
fn une_touche_tenue_recommence() {
    let banc = Banc::avec(
        "1280x800",
        "kinesis.config({ clavier = { delai = 60, cadence = 50 } })
        hl.bind('SUPER + left', hl.dsp.window.resize({ x = 10, y = 0, relative = true }), { repeating = true })",
    );
    let _a = banc.fenetre("a", (300, 200));
    let largeur = || banc.place("a")[2];
    banc.touche(SUPER, true);
    banc.touche(105, true);
    assert_eq!(largeur(), 310);
    attendre("elle grandit", || largeur() >= 350);
    banc.touche(105, false);
    let finale = largeur();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(largeur(), finale);
    banc.touche(SUPER, false);
}

#[test]
fn les_fenetres_se_prennent_a_la_souris() {
    let banc = Banc::new();
    let _a = banc.fenetre("a", (300, 200));
    let [x, y, l, h] = banc.place("a");
    banc.souris(f64::from(x) + 280.0, f64::from(y) + 180.0);
    banc.touche(ALT, true);
    // Alt + bouton droit : le coin le plus proche suit la souris.
    banc.bouton(DROITE, true);
    banc.souris(f64::from(x) + 320.0, f64::from(y) + 200.0);
    banc.bouton(DROITE, false);
    assert_eq!(banc.place("a"), [x, y, l + 40, h + 20]);
    // Alt + Maj + bouton gauche : toute la fenêtre.
    banc.touche(MAJ, true);
    banc.bouton(GAUCHE, true);
    banc.souris(f64::from(x) + 220.0, f64::from(y) + 130.0);
    banc.bouton(GAUCHE, false);
    assert_eq!(banc.place("a"), [x - 100, y - 70, l + 40, h + 20]);
    // Lâchée, elle ne suit plus.
    banc.souris(10.0, 10.0);
    assert_eq!(banc.place("a")[0], x - 100);
}

#[test]
fn une_tuile_emportee_se_range_ou_on_la_lache() {
    let banc = Banc::new();
    let _tuiles = [banc.tuile("a"), banc.tuile("b")];
    let (a, b) = (banc.place("a"), banc.place("b"));
    banc.souris(100.0, 400.0);
    banc.touche(ALT, true);
    banc.touche(MAJ, true);
    banc.bouton(GAUCHE, true);
    banc.souris(700.0, 400.0);
    banc.souris(1200.0, 400.0);
    let etat = banc.etat();
    let prise = etat.fenetres.iter().find(|f| f.application == "a").unwrap();
    assert_eq!(prise.etat, EtatFenetre::Flottante);
    let [x, y, l, h] = banc.place("a");
    assert!((x..x + l).contains(&1200) && (y..y + h).contains(&400));
    banc.bouton(GAUCHE, false);
    assert_eq!((banc.place("a"), banc.place("b")), (b, a));
}

#[test]
fn la_souris_active_et_la_molette_agit() {
    let banc = Banc::avec(
        "1280x800",
        "hl.config({ input = { follow_mouse = 1 } })
        hl.bind('SUPER + mouse_down', hl.dsp.focus({ workspace = '+1' }))
        hl.bind('SUPER + mouse_up', hl.dsp.focus({ workspace = '-1' }))",
    );
    let _tuiles = [banc.tuile("a"), banc.tuile("b")];
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.souris(100.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("a"));
    banc.souris(1000.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.touche(SUPER, true);
    // Vers le haut : `mouse_down`, comme dans Hyprland. Deux crans d'affilée
    // n'en font qu'un.
    for _ in 0..2 {
        assert_eq!(banc.demander(&Demande::Molette(-1)), Reponse::Fait);
    }
    assert_eq!(banc.etat().numero, 2);
}
