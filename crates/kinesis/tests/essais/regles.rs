//! Les règles de fenêtres et d'écrans : celles tirées au sort, contre
//! Hyprland, avec les mêmes clients ; puis ce que lui seul ne montre pas.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Oracle, Taille};
use kinesis_ipc::EtatFenetre;

use crate::banc::{Banc, VUE, attendre};
use crate::rangement::{Hasard, tirages};

const COMMUN: &str = "hl.config({ input = { follow_mouse = 0 }, \
                      animations = { enabled = false }, dwindle = { force_split = 2 } })\n";
/// L'écart entre deux écrans du plan, propre à Kinesis.
const ECART: i32 = 200;
const NOMS: [&str; 5] = ["fa", "fb", "ga", "gb", "h"];

/// Une fenêtre, dite de la même façon par les deux.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Vue {
    place: [i32; 4],
    ecran: u32,
    flotte: bool,
    plein: u8,
    epinglee: bool,
}

/// Une tuile cachée ne compte pas : Hyprland la laisse où elle était.
fn oublier_les_cachees(fenetres: &mut BTreeMap<String, Vue>) {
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

fn chez_hyprland(oracle: &Oracle) -> Tableau {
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
            // Sous un plein écran, Kinesis ne dit pas si elle flotte.
            flotte: c["floating"] == true && c["fullscreen"] == 0,
            plein: nombre(&c["fullscreen"]) as u8,
            epinglee: c["pinned"] == true,
        };
        (c["class"].as_str().unwrap().to_owned(), vue)
    });
    let mut fenetres = fenetres.collect();
    oublier_les_cachees(&mut fenetres);
    let active = oracle.json("activewindow").unwrap();
    Tableau {
        actif: nombre(&oracle.json("activeworkspace").unwrap()["id"]) as u32,
        active: active["class"].as_str().map(str::to_owned),
        fenetres,
    }
}

fn chez_kinesis(banc: &Banc) -> Tableau {
    let etat = banc.etat();
    let fenetres = etat.fenetres.iter().map(|f| {
        let pas = 1280 + ECART;
        let (mut x, y) = f.position;
        match f.ecran {
            // Les écrans se suivent sur une ligne : on retire le sien.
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
    oublier_les_cachees(&mut fenetres);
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

/// Une règle de fenêtres au hasard. Les effets que Kinesis ne rend pas comme
/// Hyprland, à dessein, n'y sont pas : `pseudo` sans taille.
fn regle(hasard: &mut Hasard, rang: usize) -> String {
    let critere = match hasard.sous(9) {
        0..4 => format!("class = \"{}\"", hasard.parmi(&NOMS)),
        4 => "class = \"f.*\"".into(),
        5 => "class = \"negative:f.*\"".into(),
        6 => "initial_title = \"g.\", float = false".into(),
        7 => "workspace = \"w[t1]\"".into(),
        _ => "class = \".*a|h\"".into(),
    };
    // Une taille ne se donne qu'avec ce qui la fait servir.
    let statique = !critere.contains("float") && !critere.contains("workspace");
    let mut effets = Vec::new();
    for _ in 0..=hasard.sous(2) {
        let choix = if statique {
            hasard.sous(15)
        } else {
            13 + hasard.sous(2)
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
    // Entre `float` et `tile` d'une même règle, Hyprland ne choisit pas
    // toujours le même.
    if effets.contains(&"tile = true") {
        effets = vec!["tile = true"];
    }
    let nom = match hasard.sous(4) {
        0 if effets != ["tile = true"] => format!("name = \"r{}\", ", rang % 2),
        _ => String::new(),
    };
    format!(
        "hl.window_rule({{ {nom}match = {{ {critere} }}, {} }})",
        effets.join(", ")
    )
}

fn regle_d_ecran(hasard: &mut Hasard) -> String {
    let ecran = hasard.parmi(&["1", "2", "w[tv1]", "f[1]", "r[2-3]", "w[t2-3]"]);
    let effet = hasard.parmi(&[
        "gaps_out = 0",
        "gaps_in = 9, border_size = 6",
        "gaps_out = { top = 60, left = 10 }",
        "no_border = true",
        "layout = \"master\"",
        "layout = \"master\", layout_opts = { orientation = \"right\" }",
    ]);
    // Un rangement qui va et vient avec le nombre de fenêtres dépend du moment.
    let ecran = if effet.contains("layout") && ecran.contains(['w', 'f']) {
        "1"
    } else {
        ecran
    };
    format!("hl.workspace_rule({{ workspace = \"{ecran}\", {effet} }})")
}

/// Les gestes joués par les deux, chacun sur une touche de F1 à F8.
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
    let (bord, dedans, dehors) = (hasard.parmi(&[0, 2, 3]), hasard.parmi(&[0, 5]), 20);
    let _ = writeln!(
        lua,
        "hl.config({{ general = {{ border_size = {bord}, gaps_in = {dedans}, gaps_out = {dehors} }} }})"
    );
    for rang in 0..2 + hasard.sous(4) {
        let _ = writeln!(lua, "{}", regle(hasard, rang as usize));
    }
    for _ in 0..hasard.sous(3) {
        let _ = writeln!(lua, "{}", regle_d_ecran(hasard));
    }
    // La dernière : une étiquette mise après coup refait passer ses règles
    // devant les autres chez Hyprland, quelle que soit leur place.
    let _ = writeln!(
        lua,
        "hl.window_rule({{ match = {{ tag = \"z\" }}, border_size = 8 }})"
    );
    let mut kinesis = format!("kinesis.config({{ espace = {{ ecart = {ECART} }} }})\n{lua}");
    for (rang, geste) in GESTES.iter().enumerate() {
        let _ = writeln!(kinesis, "hl.bind(\"F{}\", {geste})", rang + 1);
    }
    let banc = Banc::avec("1280x800", &kinesis);
    assert_eq!(banc.etat().erreur, None, "graine {graine}\n{lua}");
    // L'hôte d'Hyprland est un autre Kinesis : le duel ne s'y mêle pas.
    let hote = Banc::new();
    let oracle = Oracle::lancer(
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
        if !absentes.is_empty() && (ouvertes.len() < 2 || hasard.sous(2) == 0) {
            let nom = hasard.parmi(&absentes);
            let (l, h) = hasard.parmi(&[(400, 300), (640, 480), (300, 700)]);
            // Hyprland élargit une fenêtre à taille fixe autour de sa place : son
            // coin n'est alors plus là où `move` le voulait.
            let taille = match hasard.sous(6) {
                0 if !lua.contains("move") => Taille::Bornee(l, h),
                1 if !lua.contains("move") => Taille::Plafonnee(l, h),
                _ => Taille::Suivie(l, h),
            };
            journal.push(format!("ouvrir {nom} {taille:?}"));
            let ouvrir = |socket: &std::path::Path| Fenetre::ouvrir(socket, nom, taille).unwrap();
            let chez_nous = ouvrir(&banc.dossier.join("wayland-1"));
            ouvertes.insert(nom, [chez_nous, ouvrir(&oracle.socket())]);
        } else {
            let mut geste = hasard.sous(GESTES.len() as u64) as usize;
            // Hyprland échange aussi une tuile et une flottante, qui changent
            // alors d'état ; Kinesis reste entre pareilles.
            if GESTES[geste].contains("swap")
                && chez_kinesis(&banc)
                    .fenetres
                    .values()
                    .any(|f| f.flotte || f.plein != 0)
            {
                geste = 0;
            }
            // Hyprland ne refait la place d'une maximisée qu'au geste suivant.
            if GESTES[geste].contains("tag") || GESTES[geste].contains("set_prop") {
                let vus = chez_kinesis(&banc).fenetres;
                if vus.values().any(|f| f.plein != 0) {
                    geste = 0;
                }
            }
            // Une épinglée est de tous les écrans de Kinesis ; chez Hyprland,
            // elle reste de celui de sa règle, et `cycle_next` l'y laisse.
            if GESTES[geste].contains("cycle")
                && lua.contains("pin = true")
                && lua.contains("workspace = \"2")
            {
                geste = 0;
            }
            journal.push(GESTES[geste].into());
            // F1 porte le numéro 59, et les suivantes le suivent jusqu'à F10.
            banc.touches(&[59 + geste as u32]);
            oracle
                .demander(&format!("eval hl.dispatch({})", GESTES[geste]))
                .unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(3);
        loop {
            let (nous, eux) = (chez_kinesis(&banc), chez_hyprland(&oracle));
            if nous == eux && nous.fenetres.len() == ouvertes.len() && !banc.etat().en_mouvement {
                break;
            }
            // Un écran où tout s'est ouvert en silence : Hyprland y active la
            // fenêtre d'en haut à gauche, Kinesis la première ouverte. Et parmi
            // plusieurs épinglées, son choix n'a pas de règle claire.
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
fn les_regles_font_comme_chez_hyprland() {
    if !Oracle::disponible() {
        return;
    }
    tirages(4, duel);
}

/// Ce que répond la configuration vivante à F12, dans un fichier.
fn demander(banc: &Banc) -> String {
    let fichier = banc.dossier.join("reponse");
    let _ = std::fs::remove_file(&fichier);
    banc.touches(&[88]);
    attendre("la réponse", || fichier.exists());
    std::fs::read_to_string(&fichier).unwrap()
}

/// Un client dans son propre programme, que lancent les essais ci-dessous.
#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_lance() {
    let dossier = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let socket = std::path::Path::new(&dossier).join(std::env::var("WAYLAND_DISPLAY").unwrap());
    let _fenetre = Fenetre::ouvrir(&socket, "lancee", Taille::Suivie(400, 300)).unwrap();
    std::thread::sleep(Duration::from_secs(20));
}

#[test]
fn les_regles_d_un_lancement_ne_vont_qu_a_ses_fenetres() {
    let programme = std::env::current_exe().unwrap();
    let commande = format!("{} --ignored regles::client_lance", programme.display());
    let banc = Banc::avec(
        "1280x800",
        &format!(
            r#"
            hl.bind("F1", hl.dsp.exec_cmd("{commande} & wait", {{ float = true, size = "500 260", move = "10 20" }}))
            hl.bind("F2", hl.dsp.window.kill())
            "#
        ),
    );
    let _tuile = banc.tuile("a");
    banc.touches(&[59]);
    let ouverte = |nom: &str| banc.etat().fenetres.iter().any(|f| f.application == nom);
    attendre("le programme s'affiche", || ouverte("lancee"));
    attendre("à sa place", || banc.place("lancee") == [10, 20, 500, 260]);
    assert!(banc.place("a")[2] > 1000);
    banc.touches(&[60]);
    attendre("le programme est arrêté", || !ouverte("lancee"));
    assert!(ouverte("a"));
}

#[test]
fn une_regle_change_l_aspect_et_s_eteint() {
    let banc = Banc::avec(
        "1280x800",
        r##"
        hl.config({ general = { border_size = 4, gaps_out = 20 } })
        kinesis.config({ fond = { haut = "#000000", bas = "#000000", points_lointains = "#000000",
                                  points_proches = "#000000", force_contour = 0 } })
        local r = hl.window_rule({ match = { class = "a" },
                                   border_color = "rgb(ff0000) rgb(00ff00)", opacity = "1.0 0.5" })
        hl.bind("F1", function() r:set_enabled(not r:is_enabled()) end)
        "##,
    );
    let _a = banc.tuile("a");
    // Dans la bordure, puis dans la fenêtre.
    let points = || {
        let image = banc.capture();
        (image.pixel(21, 400), image.pixel(200, 400))
    };
    let (bord, dedans) = points();
    assert_eq!(bord, [255, 0, 0]);
    let _b = banc.tuile("b");
    let (bord, pale) = points();
    assert_eq!(bord[0], 0);
    let moitie = |c: u8| (120..=135).contains(&c);
    assert!(moitie(bord[1]), "bordure à moitié : {bord:?}");
    for (pale, dedans) in pale.iter().zip(dedans) {
        assert!(pale.abs_diff(dedans / 2) <= 2, "{pale} pour {dedans}");
    }
    banc.touches(&[59]);
    let (bord, plein) = points();
    assert_eq!(plein, dedans);
    assert_ne!(bord, [0, 128, 0]);
}

#[test]
fn les_ecrans_permanents_et_ce_qu_ils_lancent() {
    let banc = Banc::avec(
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
    assert_eq!(demander(&banc), "1 5");
    let cree = banc.dossier.join("cree");
    assert!(!cree.exists());
    banc.touches(&[59]);
    attendre("la commande de l'écran 3", || cree.exists());
    banc.touches(&[60]);
    banc.touches(&[59]);
    // Quitté vide, l'écran 1 n'est plus compté, comme chez Hyprland.
    assert_eq!(demander(&banc), "3 5");
    assert_eq!(std::fs::read_to_string(&cree).unwrap(), "x\n");
}

#[test]
fn un_client_qui_veut_tout_l_ecran_peut_etre_ignore() {
    let banc = Banc::avec(
        "1280x800",
        r#"hl.window_rule({ match = { class = "sage" }, suppress_event = "fullscreen maximize" })"#,
    );
    let socket = banc.dossier.join("wayland-1");
    let etat = |nom: &str| {
        let fenetres = banc.etat().fenetres;
        fenetres
            .iter()
            .find(|f| f.application == nom)
            .map(|f| f.etat)
    };
    let _sage = Fenetre::ouvrir(&socket, "sage", Taille::Couvrante(400, 300)).unwrap();
    attendre("elle est rangée", || {
        etat("sage") == Some(EtatFenetre::Rangee)
    });
    let _libre = Fenetre::ouvrir(&socket, "libre", Taille::Couvrante(400, 300)).unwrap();
    attendre("elle couvre", || {
        etat("libre") == Some(EtatFenetre::PleinEcran)
    });
    assert_eq!(banc.place("libre"), [0, 0, VUE.0, VUE.1]);
}

#[test]
fn une_fenetre_dit_ses_etiquettes_et_se_garde_de_fermer() {
    let banc = Banc::avec(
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
    let _a = banc.tuile("a");
    let ouverte = Instant::now();
    banc.touches(&[60]);
    assert_eq!(demander(&banc), "regle a 0 0");
    banc.touches(&[59]);
    banc.touches(&[61]);
    assert_eq!(demander(&banc), "geste regle a 0 2");
    std::thread::sleep(Duration::from_millis(1600).saturating_sub(ouverte.elapsed()));
    banc.touches(&[60]);
    attendre("elle se ferme enfin", || banc.etat().fenetres.is_empty());
}
