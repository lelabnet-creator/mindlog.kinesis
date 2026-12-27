//! The rules of windows and screens: those drawn at random, against
//! Hyprland, with the same clients; then what only it does not show.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Oracle, Taille};
use kinesis_ipc::EtatFenetre;

use crate::banc::{Banc, VUE, wait_for};
use crate::rangement::{Hasard, draws};

const COMMUN: &str = "hl.config({ input = { follow_mouse = 0 }, \
                      animations = { enabled = false }, dwindle = { force_split = 2 } })\n";
/// The gap between two screens of the plane, specific to Kinesis.
const ECART: i32 = 200;
const NOMS: [&str; 5] = ["fa", "fb", "ga", "gb", "h"];

/// A window, told the same way by both.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Vue {
    place: [i32; 4],
    ecran: u32,
    flotte: bool,
    plein: u8,
    epinglee: bool,
}

/// A hidden tile does not count: Hyprland leaves it where it was.
fn forget_the_hidden(fenetres: &mut BTreeMap<String, Vue>) {
    let couverts: Vec<_> = fenetres
        .values()
        .filter(|vue| vue.plein != 0)
        .map(|vue| vue.ecran)
        .collect();
    for vue in fenetres.values_mut() {
        if vue.plein == 0 && !vue.flotte && couverts.contains(&vue.ecran) {
            vue.place = [0; 4];
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Tableau {
    actif: u32,
    active: Option<String>,
    fenetres: BTreeMap<String, Vue>,
}

fn at_hyprland(oracle: &Oracle) -> Tableau {
    let nombre = |valeur: &serde_json::Value| valeur.as_i64().unwrap_or(0) as i32;
    let clients = oracle.json("clients").unwrap();
    let fenetres = clients.as_array().unwrap().iter().map(|c| {
        let vue = Vue {
            place: [&c["at"][0], &c["at"][1], &c["size"][0], &c["size"][1]].map(nombre),
            ecran: if c["pinned"] == true {
                0
            } else {
                nombre(&c["workspace"]["id"]) as u32
            },
            // Under a fullscreen, Kinesis does not tell whether it floats.
            flotte: c["floating"] == true && c["fullscreen"] == 0,
            plein: nombre(&c["fullscreen"]) as u8,
            epinglee: c["pinned"] == true,
        };
        (c["class"].as_str().unwrap().to_owned(), vue)
    });
    let mut fenetres = fenetres.collect();
    forget_the_hidden(&mut fenetres);
    let active = oracle.json("activewindow").unwrap();
    Tableau {
        actif: nombre(&oracle.json("activeworkspace").unwrap()["id"]) as u32,
        active: active["class"].as_str().map(str::to_owned),
        fenetres,
    }
}

fn at_kinesis(banc: &Banc) -> Tableau {
    let etat = banc.state();
    let fenetres = etat.fenetres.iter().map(|f| {
        let pas = 1280 + ECART;
        let (mut x, y) = f.position;
        match f.ecran {
            // The screens follow one another on a line: we take its own away.
            Some(_) => {
                let milieu = f64::from(x + f.taille.0 / 2 - 640);
                x -= (milieu / f64::from(pas)).round() as i32 * pas;
            }
            None => x -= etat.camera.0.round() as i32,
        }
        let plein = match f.etat {
            EtatFenetre::PleinEcran => 2,
            EtatFenetre::Maximisee => 1,
            _ => 0,
        };
        let vue = Vue {
            place: [x, y, f.taille.0, f.taille.1],
            ecran: f.ecran.unwrap_or(0),
            flotte: f.etat == EtatFenetre::Flottante,
            plein,
            epinglee: f.ecran.is_none(),
        };
        (f.application.clone(), vue)
    });
    let mut fenetres = fenetres.collect();
    forget_the_hidden(&mut fenetres);
    Tableau {
        actif: etat.numero,
        active: etat
            .fenetres
            .iter()
            .find(|f| f.active)
            .map(|f| f.application.clone()),
        fenetres,
    }
}

/// A window rule at random. The effects that Kinesis does not render like
/// Hyprland, on purpose, are not there: `pseudo` without a size.
fn random_rule(hasard: &mut Hasard, rang: usize) -> String {
    let critere = match hasard.under(9) {
        0..4 => format!("class = \"{}\"", hasard.among(&NOMS)),
        4 => "class = \"f.*\"".into(),
        5 => "class = \"negative:f.*\"".into(),
        6 => "initial_title = \"g.\", float = false".into(),
        7 => "workspace = \"w[t1]\"".into(),
        _ => "class = \".*a|h\"".into(),
    };
    // A size is only given along with what makes it served.
    let statique = !critere.contains("float") && !critere.contains("workspace");
    let mut effets = Vec::new();
    for _ in 0..=hasard.under(2) {
        let choix = if statique {
            hasard.under(15)
        } else {
            13 + hasard.under(2)
        };
        effets.push(match choix {
            0 => "float = true",
            1 => "float = true, size = \"600 500\"",
            2 => "float = true, size = \"monitor_w*0.5 (monitor_h-100)/2\"",
            3 => "float = true, move = \"100 50\"",
            4 => "float = true, move = \"monitor_w-window_w-20 30\"",
            5 => "tile = true",
            6 => "float = true, pin = true",
            7 => "workspace = \"2 silent\"",
            8 => "workspace = 3",
            9 => "no_initial_focus = true",
            10 => "pseudo = true, size = \"300 200\"",
            11 => "maximize = true",
            12 => "fullscreen = true",
            13 => "border_size = 12",
            _ => "decorate = false",
        });
    }
    // Between `float` and `tile` of the same rule, Hyprland does not always
    // choose the same.
    if effets.contains(&"tile = true") {
        effets = vec!["tile = true"];
    }
    let nom = match hasard.under(4) {
        0 if effets != ["tile = true"] => format!("name = \"r{}\", ", rang % 2),
        _ => String::new(),
    };
    format!(
        "hl.window_rule({{ {nom}match = {{ {critere} }}, {} }})",
        effets.join(", ")
    )
}

fn random_screen_rule(hasard: &mut Hasard) -> String {
    let ecran = hasard.among(&["1", "2", "w[tv1]", "f[1]", "r[2-3]", "w[t2-3]"]);
    let effet = hasard.among(&[
        "gaps_out = 0",
        "gaps_in = 9, border_size = 6",
        "gaps_out = { top = 60, left = 10 }",
        "no_border = true",
        "layout = \"master\"",
        "layout = \"master\", layout_opts = { orientation = \"right\" }",
    ]);
    // A layout that comes and goes with the number of windows depends on
    // the moment.
    let ecran = if effet.contains("layout") && ecran.contains(['w', 'f']) {
        "1"
    } else {
        ecran
    };
    format!("hl.workspace_rule({{ workspace = \"{ecran}\", {effet} }})")
}

/// The gestures played by both, each on a key from F1 to F8.
const GESTES: [&str; 8] = [
    "hl.dsp.focus({ workspace = 1 })",
    "hl.dsp.focus({ workspace = 2 })",
    "hl.dsp.focus({ workspace = 3 })",
    "hl.dsp.window.cycle_next()",
    "hl.dsp.window.tag({ tag = \"z\" })",
    "hl.dsp.window.fullscreen({ mode = \"maximized\" })",
    "hl.dsp.window.swap({ next = true })",
    "hl.dsp.window.set_prop({ prop = \"border_size\", value = \"15\" })",
];

fn duel(graine: u64) {
    let hasard = &mut Hasard::new(graine);
    let mut lua = COMMUN.to_owned();
    let (bord, dedans, dehors) = (hasard.among(&[0, 2, 3]), hasard.among(&[0, 5]), 20);
    let _ = writeln!(
        lua,
        "hl.config({{ general = {{ border_size = {bord}, gaps_in = {dedans}, gaps_out = {dehors} }} }})"
    );
    for rang in 0..2 + hasard.under(4) {
        let _ = writeln!(lua, "{}", random_rule(hasard, rang as usize));
    }
    for _ in 0..hasard.under(3) {
        let _ = writeln!(lua, "{}", random_screen_rule(hasard));
    }
    // The last one: a tag put afterwards pushes its rules ahead of the
    // others at Hyprland's, whatever their place.
    let _ = writeln!(
        lua,
        "hl.window_rule({{ match = {{ tag = \"z\" }}, border_size = 8 }})"
    );
    let mut kinesis = format!("kinesis.config({{ space = {{ gap = {ECART} }} }})\n{lua}");
    for (rang, geste) in GESTES.iter().enumerate() {
        let _ = writeln!(kinesis, "hl.bind(\"F{}\", {geste})", rang + 1);
    }
    let banc = Banc::with_config("1280x800", &kinesis);
    assert_eq!(banc.state().erreur, None, "graine {graine}\n{lua}");
    // Hyprland's host is another Kinesis: the duel does not mingle in it.
    let hote = Banc::new();
    let oracle = Oracle::launch(
        &hote.dossier.join("wayland-1"),
        &hote.dossier.join("oracle"),
        &lua,
    )
    .unwrap();

    let mut journal = Vec::new();
    let mut ouvertes: BTreeMap<&str, [Fenetre; 2]> = BTreeMap::new();
    for _ in 0..12 {
        let absentes: Vec<_> = NOMS
            .iter()
            .filter(|n| !ouvertes.contains_key(**n))
            .collect();
        if !absentes.is_empty() && (ouvertes.len() < 2 || hasard.under(2) == 0) {
            let nom = hasard.among(&absentes);
            let (l, h) = hasard.among(&[(400, 300), (640, 480), (300, 700)]);
            // Hyprland widens a fixed-size window around its place: its
            // corner is then no longer where `move` wanted it.
            let taille = match hasard.under(6) {
                0 if !lua.contains("move") => Taille::Bornee(l, h),
                1 if !lua.contains("move") => Taille::Plafonnee(l, h),
                _ => Taille::Suivie(l, h),
            };
            journal.push(format!("ouvrir {nom} {taille:?}"));
            let ouvrir = |socket: &std::path::Path| Fenetre::open(socket, nom, taille).unwrap();
            let chez_nous = ouvrir(&banc.dossier.join("wayland-1"));
            ouvertes.insert(nom, [chez_nous, ouvrir(&oracle.socket())]);
        } else {
            let mut geste = hasard.under(GESTES.len() as u64) as usize;
            // Hyprland also swaps a tile and a floating one, which then
            // change state; Kinesis stays among the alike.
            if GESTES[geste].contains("swap")
                && at_kinesis(&banc)
                    .fenetres
                    .values()
                    .any(|f| f.flotte || f.plein != 0)
            {
                geste = 0;
            }
            // Hyprland only redoes the place of a maximized one at the next
            // gesture.
            if GESTES[geste].contains("tag") || GESTES[geste].contains("set_prop") {
                let vus = at_kinesis(&banc).fenetres;
                if vus.values().any(|f| f.plein != 0) {
                    geste = 0;
                }
            }
            // A pinned one belongs to every screen of Kinesis; at Hyprland's,
            // it stays on the one of its rule, and `cycle_next` leaves it
            // there.
            if GESTES[geste].contains("cycle")
                && lua.contains("pin = true")
                && lua.contains("workspace = \"2")
            {
                geste = 0;
            }
            journal.push(GESTES[geste].into());
            // F1 carries number 59, and the following ones follow it up to
            // F10.
            banc.press_keys(&[59 + geste as u32]);
            oracle
                .request(&format!("eval hl.dispatch({})", GESTES[geste]))
                .unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(3);
        loop {
            let (nous, eux) = (at_kinesis(&banc), at_hyprland(&oracle));
            if nous == eux && nous.fenetres.len() == ouvertes.len() && !banc.state().en_mouvement {
                break;
            }
            // A screen where everything opened silently: Hyprland activates
            // the window at the top left, Kinesis the first opened. And
            // among several pinned ones, its choice has no clear rule.
            let ambigu = lua.contains("silent") || lua.contains("pin = true");
            let vise = journal.last().is_some_and(|geste| geste.contains("focus"));
            if Instant::now() > limite && vise && ambigu && nous.fenetres == eux.fenetres {
                return;
            }
            assert!(
                Instant::now() < limite,
                "graine {graine}\n{lua}\n{}\nKinesis : {nous:#?}\nHyprland : {eux:#?}",
                journal.join("\n")
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn the_rules_match_hyprland() {
    if !Oracle::available() {
        return;
    }
    draws(4, duel);
}

/// What the live configuration answers at F12, into a file.
fn ask_live_config(banc: &Banc) -> String {
    let fichier = banc.dossier.join("reponse");
    let _ = std::fs::remove_file(&fichier);
    banc.press_keys(&[88]);
    wait_for("la réponse", || fichier.exists());
    std::fs::read_to_string(&fichier).unwrap()
}

/// A client in its own program, that the tests below launch.
#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn launched_client() {
    let dossier = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let socket = std::path::Path::new(&dossier).join(std::env::var("WAYLAND_DISPLAY").unwrap());
    let _fenetre = Fenetre::open(&socket, "lancee", Taille::Suivie(400, 300)).unwrap();
    std::thread::sleep(Duration::from_secs(20));
}

#[test]
fn the_rules_of_a_launch_only_go_to_its_windows() {
    let programme = std::env::current_exe().unwrap();
    let commande = format!("{} --ignored regles::launched_client", programme.display());
    let banc = Banc::with_config(
        "1280x800",
        &format!(
            r#"
            hl.bind("F1", hl.dsp.exec_cmd("{commande} & wait", {{ float = true, size = "500 260", move = "10 20" }}))
            hl.bind("F2", hl.dsp.window.kill())
            "#
        ),
    );
    let _tuile = banc.tile("a");
    banc.press_keys(&[59]);
    let ouverte = |nom: &str| banc.state().fenetres.iter().any(|f| f.application == nom);
    wait_for("le programme s'affiche", || ouverte("lancee"));
    wait_for("à sa place", || banc.place("lancee") == [10, 20, 500, 260]);
    assert!(banc.place("a")[2] > 1000);
    banc.press_keys(&[60]);
    wait_for("le programme est arrêté", || !ouverte("lancee"));
    assert!(ouverte("a"));
}

#[test]
fn a_rule_changes_the_look_and_switches_off() {
    let banc = Banc::with_config(
        "1280x800",
        r##"
        hl.config({ general = { border_size = 4, gaps_out = 20 } })
        kinesis.config({ background = { top = "#000000", bottom = "#000000", far_dots = "#000000",
                                  near_dots = "#000000", outline_strength = 0 },
                         -- The test is about the rule, not about the decor:
                         -- the shadow of the default settings would stand
                         -- under the translucent border.
                         decoration = { shadow = { enabled = false } } })
        local r = hl.window_rule({ match = { class = "a" },
                                   border_color = "rgb(ff0000) rgb(00ff00)", opacity = "1.0 0.5" })
        hl.bind("F1", function() r:set_enabled(not r:is_enabled()) end)
        "##,
    );
    let _a = banc.tile("a");
    // In the border, then in the window.
    let points = || {
        let image = banc.capture();
        (image.pixel(21, 400), image.pixel(200, 400))
    };
    let (bord, dedans) = points();
    assert_eq!(bord, [255, 0, 0]);
    let _b = banc.tile("b");
    let (bord, pale) = points();
    assert_eq!(bord[0], 0);
    let moitie = |c: u8| (120..=135).contains(&c);
    assert!(moitie(bord[1]), "bordure à moitié : {bord:?}");
    for (pale, dedans) in pale.iter().zip(dedans) {
        assert!(pale.abs_diff(dedans / 2) <= 2, "{pale} pour {dedans}");
    }
    banc.press_keys(&[59]);
    let (bord, plein) = points();
    assert_eq!(plein, dedans);
    assert_ne!(bord, [0, 128, 0]);
}

#[test]
fn the_persistent_screens_and_what_they_launch() {
    let banc = Banc::with_config(
        "1280x800",
        r#"
        hl.workspace_rule({ workspace = 5, persistent = true })
        hl.workspace_rule({ workspace = 3, on_created_empty = "echo x >> $XDG_RUNTIME_DIR/cree" })
        hl.bind("F1", hl.dsp.focus({ workspace = 3 }))
        hl.bind("F2", hl.dsp.focus({ workspace = 1 }))
        hl.bind("F12", function()
            local noms = {}
            for _, w in ipairs(hl.get_workspaces()) do noms[#noms + 1] = w.name end
            local f = io.open(os.getenv("XDG_RUNTIME_DIR") .. "/reponse", "w")
            f:write(table.concat(noms, " ")) f:close()
        end)
        "#,
    );
    assert_eq!(ask_live_config(&banc), "1 5");
    let cree = banc.dossier.join("cree");
    assert!(!cree.exists());
    banc.press_keys(&[59]);
    wait_for("la commande de l'écran 3", || cree.exists());
    banc.press_keys(&[60]);
    banc.press_keys(&[59]);
    // Left empty, screen 1 is no longer counted, as at Hyprland's; and the
    // list follows the order of birth, not the numbers: Hyprland keeps its
    // workspaces in the vector they were born in, 5 before 3.
    assert_eq!(ask_live_config(&banc), "5 3");
    assert_eq!(std::fs::read_to_string(&cree).unwrap(), "x\n");
}

#[test]
fn a_client_that_wants_the_whole_screen_can_be_ignored() {
    let banc = Banc::with_config(
        "1280x800",
        r#"hl.window_rule({ match = { class = "sage" }, suppress_event = "fullscreen maximize" })"#,
    );
    let socket = banc.dossier.join("wayland-1");
    let etat = |nom: &str| {
        let fenetres = banc.state().fenetres;
        fenetres
            .iter()
            .find(|f| f.application == nom)
            .map(|f| f.etat)
    };
    let _sage = Fenetre::open(&socket, "sage", Taille::Couvrante(400, 300)).unwrap();
    wait_for("elle est rangée", || {
        etat("sage") == Some(EtatFenetre::Rangee)
    });
    let _libre = Fenetre::open(&socket, "libre", Taille::Couvrante(400, 300)).unwrap();
    wait_for("elle couvre", || {
        etat("libre") == Some(EtatFenetre::PleinEcran)
    });
    assert_eq!(banc.place("libre"), [0, 0, VUE.0, VUE.1]);
}

#[test]
fn a_window_tells_its_tags_and_keeps_itself_from_closing() {
    let banc = Banc::with_config(
        "1280x800",
        r#"
        hl.window_rule({ match = { class = "a" }, tag = "+regle", no_close_for = 1500 })
        hl.bind("F1", hl.dsp.window.tag({ tag = "geste" }))
        hl.bind("F2", hl.dsp.window.close())
        hl.bind("F3", hl.dsp.window.fullscreen_state({ internal = 0, client = 2 }))
        hl.bind("F12", function()
            local w = hl.get_active_window()
            local f = io.open(os.getenv("XDG_RUNTIME_DIR") .. "/reponse", "w")
            f:write(table.concat(w.tags, " "), " ", w.initial_class, " ", w.fullscreen, " ",
                    w.fullscreen_client)
            f:close()
        end)
        "#,
    );
    let _a = banc.tile("a");
    let ouverte = Instant::now();
    banc.press_keys(&[60]);
    assert_eq!(ask_live_config(&banc), "regle a 0 0");
    banc.press_keys(&[59]);
    banc.press_keys(&[61]);
    assert_eq!(ask_live_config(&banc), "geste regle a 0 2");
    std::thread::sleep(Duration::from_millis(1600).saturating_sub(ouverte.elapsed()));
    banc.press_keys(&[60]);
    wait_for("elle se ferme enfin", || banc.state().fenetres.is_empty());
}
