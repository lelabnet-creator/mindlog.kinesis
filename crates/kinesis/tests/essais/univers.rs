//! The universe of a monitor, in Kinesis itself: it counts its own screens,
//! its shortcuts say its numbers, and the atlas shows it alone.

use kinesis_ipc::{Demande, Reponse};
use serde_json::Value;

use crate::banc::{Banc, wait_for};
use crate::protocoles::reperes::ask;

/// The keys: ALT, SHIFT, the digits from 1, the arrows.
const ALT: u32 = 56;
const SHIFT: u32 = 42;
const UN: u32 = 2;
const DROITE: u32 = 106;
const GAUCHE: u32 = 105;

fn configuration(univers: &str, nombre: u32) -> String {
    let regle = |moniteur: &str, layout: &str| {
        format!(
            r#"hl.workspace_rule({{ workspace = "m[{moniteur}]", layout = "{layout}",
                workspaces = {nombre}, universe = "{univers}" }})"#
        )
    };
    format!(
        r#"
        hl.config({{ input = {{ follow_mouse = 0 }}, animations = {{ enabled = false }} }})
        {}
        {}
        for n = 1, 9 do
          hl.bind("ALT + code:" .. (n + 9), hl.dsp.focus({{ workspace = n }}))
          hl.bind("ALT + SHIFT + code:" .. (n + 9), hl.dsp.window.move({{ workspace = n }}))
        end
        for _, sens in ipairs({{ "left", "right", "up", "down" }}) do
          hl.bind("ALT + " .. sens, kinesis.dsp.workspace.beside({{ direction = sens }}))
          hl.bind("ALT + SHIFT + " .. sens,
            kinesis.dsp.workspace.beside({{ direction = sens, with_window = true }}))
        end
        "#,
        regle("KINESIS-1", "dwindle"),
        regle("KINESIS-2", "master"),
    )
}

fn json(banc: &Banc, quoi: &str) -> Vec<Value> {
    serde_json::from_str(&ask(banc, &format!("j/{quoi}"))).unwrap()
}

/// The screen each monitor shows.
fn shown(banc: &Banc) -> Vec<i64> {
    let moniteurs = json(banc, "monitors");
    let ecran = |m: &Value| m["activeWorkspace"]["id"].as_i64();
    let dits = moniteurs.iter().map(|m| {
        ecran(m).unwrap_or_else(|| {
            m["activeWorkspace"]["name"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap()
        })
    });
    dits.collect()
}

fn settled(banc: &Banc) {
    wait_for("la vue est posée", || !banc.state().en_mouvement);
}

fn focus_monitor(banc: &Banc, nom: &str) {
    let demande = format!("dispatch hl.dsp.focus({{ monitor = \"{nom}\" }})");
    assert_eq!(ask(banc, &demande), "ok");
    settled(banc);
}

#[test]
fn each_monitor_counts_its_own_screens() {
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration("grid", 4));
    assert_eq!(shown(&banc), [1, 101]);
    let ecrans = json(&banc, "workspaces");
    let mut dits: Vec<_> = ecrans
        .iter()
        .map(|e| {
            let texte = |quoi: &str| e[quoi].as_str().unwrap().to_owned();
            let nombre = |quoi: &str| e[quoi].as_i64().unwrap();
            (
                nombre("id"),
                nombre("localId"),
                texte("monitor"),
                texte("tiledLayout"),
            )
        })
        .collect();
    dits.sort();
    let attendus: Vec<_> = [(0, "KINESIS-1", "dwindle"), (100, "KINESIS-2", "master")]
        .into_iter()
        .flat_map(|(base, moniteur, layout)| {
            (1..=4).map(move |n| (base + n, n, moniteur.to_owned(), layout.to_owned()))
        })
        .collect();
    assert_eq!(dits, attendus);
    let univers = &json(&banc, "monitors")[1]["universe"];
    assert_eq!(
        (
            &univers["shape"],
            &univers["workspaces"],
            &univers["columns"]
        ),
        (&"grid".into(), &4.into(), &2.into())
    );

    // The same keys, on one monitor then on the other.
    let _fenetre = banc.tile("une");
    banc.press_keys(&[ALT, UN + 2]);
    settled(&banc);
    assert_eq!(shown(&banc), [3, 101]);
    focus_monitor(&banc, "KINESIS-2");
    banc.press_keys(&[ALT, UN + 1]);
    settled(&banc);
    assert_eq!(shown(&banc), [3, 102]);
    // It has four: the fifth key does nothing.
    banc.press_keys(&[ALT, UN + 4]);
    settled(&banc);
    assert_eq!(shown(&banc), [3, 102]);
    // A program says the numbers of the plan, or `r~`.
    assert_eq!(ask(&banc, "dispatch hl.dsp.focus({ workspace = 1 })"), "ok");
    settled(&banc);
    assert_eq!(shown(&banc), [1, 102]);
    assert_eq!(
        ask(&banc, "dispatch hl.dsp.focus({ workspace = \"r~4\" })"),
        "ok"
    );
    settled(&banc);
    assert_eq!(shown(&banc), [4, 102]);
}

#[test]
fn a_window_is_sent_with_the_numbers_of_its_monitor() {
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration("row", 3));
    focus_monitor(&banc, "KINESIS-2");
    let _fenetre = banc.tile("une");
    let ou = || {
        json(&banc, "clients")[0]["workspace"]["id"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(ou(), 101);
    banc.press_keys(&[ALT, SHIFT, UN + 2]);
    wait_for("la fenêtre est partie", || ou() == 103);
    banc.press_keys(&[ALT, SHIFT, GAUCHE]);
    wait_for("la fenêtre est revenue d'un écran", || ou() == 102);
    // The whole screen goes to the other monitor: its windows do.
    let vers = "dispatch hl.dsp.workspace.move({ monitor = \"KINESIS-1\" })";
    assert_eq!(ask(&banc, vers), "ok");
    settled(&banc);
    assert_eq!(ou(), 1);
    assert_eq!(shown(&banc)[0], 1);
}

#[test]
fn a_monitor_that_leaves_loses_no_window() {
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration("grid", 4));
    focus_monitor(&banc, "KINESIS-2");
    let _fenetre = banc.tile("une");
    let seule = || json(&banc, "clients")[0].clone();
    assert_eq!(
        banc.request(&Demande::EcranRetirer { ecran: 2 }),
        Reponse::Fait
    );
    settled(&banc);
    let ecrans = json(&banc, "workspaces");
    let sien = ecrans
        .iter()
        .find(|e| e["id"] == seule()["workspace"]["id"]);
    assert_eq!(sien.unwrap()["monitor"], "KINESIS-1");
    // The wheel still reaches it.
    assert_eq!(
        ask(&banc, "dispatch hl.dsp.focus({ workspace = \"e+1\" })"),
        "ok"
    );
    settled(&banc);
    assert_eq!(shown(&banc), [101]);
    assert_eq!(ask(&banc, "dispatch hl.dsp.focus({ workspace = 1 })"), "ok");
    assert_eq!(banc.request(&Demande::EcranAjouter), Reponse::Fait);
    settled(&banc);
    assert_eq!(shown(&banc), [1, 101]);
}

#[test]
fn around_the_globe_and_seen_from_afar() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("globe", 3));
    let fenetres: Vec<_> = ["premier", "second", "troisieme"]
        .into_iter()
        .enumerate()
        .map(|(rang, nom)| {
            banc.press_keys(&[ALT, UN + u32::try_from(rang).unwrap()]);
            settled(&banc);
            banc.tile(nom)
        })
        .collect();
    assert_eq!(fenetres.len(), 3);
    assert_eq!(shown(&banc), [3]);
    // Past the last one, the first; the view goes on the same way.
    let avant = banc.state().camera.0;
    banc.press_keys(&[ALT, DROITE]);
    settled(&banc);
    assert_eq!(shown(&banc), [1]);
    assert_eq!(banc.active().as_deref(), Some("premier"));
    assert!((banc.state().camera.0 - avant - 1400.0).abs() < 1.0);

    let nette = banc.capture();
    assert_eq!(ask(&banc, "dispatch kinesis.dsp.atlas()"), "ok");
    settled(&banc);
    let boule = banc.capture();
    if let Ok(dossier) = std::env::var("KINESIS_ESSAI_IMAGES") {
        std::fs::copy(
            banc.dossier.join("capture.png"),
            format!("{dossier}/globe.png"),
        )
        .unwrap();
    }
    // Round: the corners of its square show the background, its middle the
    // screen one is on.
    assert_ne!(boule.pixel(640, 400), boule.pixel(300, 60));
    // The neighbor is on its side: a click goes there.
    banc.move_mouse(640.0 + 280.0, 400.0);
    banc.button(272, true);
    banc.button(272, false);
    settled(&banc);
    assert_eq!(banc.active().as_deref(), Some("second"));
    banc.press_keys(&[ALT, GAUCHE]);
    settled(&banc);
    assert!(
        banc.capture().pixels == nette.pixels,
        "le retour n'est pas net"
    );
}

/// The hand turns the ball: by what is beside it, or with the right button
/// from anywhere. It rests with a screen in front, and stays a ball.
#[test]
fn the_hand_turns_the_globe() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("globe", 3));
    let _fenetres: Vec<_> = (0..3)
        .zip(["premier", "second", "troisieme"])
        .map(|(rang, nom)| {
            banc.press_keys(&[ALT, UN + rang]);
            settled(&banc);
            banc.tile(nom)
        })
        .collect();
    banc.press_keys(&[ALT, UN]);
    settled(&banc);
    assert_eq!(ask(&banc, "dispatch kinesis.dsp.atlas()"), "ok");
    settled(&banc);
    let recul = banc.state().recul;
    assert!(recul < 0.6);
    // Every window is with its screen, in front or on a side of it.
    let toutes_la = || {
        for nom in ["premier", "second", "troisieme"] {
            let ecart = f64::from(banc.place(nom)[0]) - banc.state().camera.0;
            assert!(ecart.abs() < 1500.0, "« {nom} » est à {ecart}");
        }
    };
    for (touche, ecran) in [(DROITE, 2), (DROITE, 3), (GAUCHE, 2), (GAUCHE, 1)] {
        banc.press_keys(&[ALT, touche]);
        settled(&banc);
        assert_eq!(shown(&banc), [ecran]);
        toutes_la();
    }
    let tirer = |bouton: u32, (x, y): (f64, f64), dx: f64, dy: f64| {
        banc.move_mouse(x, y);
        banc.button(bouton, true);
        banc.move_mouse(x + dx / 2.0, y + dy / 2.0);
        banc.move_mouse(x + dx, y + dy);
        // At rest before it leaves: no momentum.
        std::thread::sleep(std::time::Duration::from_millis(120));
        banc.button(bouton, false);
        settled(&banc);
        assert!(
            (banc.state().recul - recul).abs() < 1e-6,
            "l'atlas s'est fermé"
        );
        toutes_la();
    };
    let (gauche, droit) = (272, 273);
    let a_cote = (1100.0, 400.0);

    // By the left button, from beside the ball.
    let avant = banc.state().camera;
    tirer(gauche, a_cote, -180.0, 0.0);
    assert_eq!(shown(&banc), [2]);
    assert!((banc.state().camera.0 - avant.0 - 1400.0).abs() < 1.0);
    // By the right one, over a window, which stays where it is; all around.
    tirer(droit, (640.0, 400.0), -286.0, 0.0);
    assert_eq!(shown(&banc), [3]);
    tirer(droit, (640.0, 400.0), -286.0, 0.0);
    assert_eq!(shown(&banc), [1]);
    assert!((banc.state().camera.0 - avant.0 - 4200.0).abs() < 1.0);
    tirer(droit, (640.0, 400.0), 286.0, 0.0);
    assert_eq!(shown(&banc), [3]);
    let ou = |nom: &str| {
        let clients = json(&banc, "clients");
        let elle = clients.iter().find(|c| c["title"] == nom).cloned();
        elle.and_then(|c| c["workspace"]["id"].as_i64())
    };
    assert_eq!(
        ["premier", "second", "troisieme"].map(ou),
        [1, 2, 3].map(Some)
    );
    // A single row: nothing above, nothing below.
    let avant = banc.state().camera;
    tirer(gauche, a_cote, 0.0, 300.0);
    assert_eq!(shown(&banc), [3]);
    assert_eq!(banc.state().camera, avant);

    // A click beside the ball leads nowhere; on it, it goes there.
    tirer(gauche, a_cote, 0.0, 0.0);
    assert_eq!(shown(&banc), [3]);
    banc.move_mouse(640.0, 400.0);
    banc.button(droit, true);
    banc.button(droit, false);
    settled(&banc);
    assert!((banc.state().recul - 1.0).abs() < 1e-6);
    assert_eq!(banc.active().as_deref(), Some("troisieme"));
}

/// Flat, the atlas lets go under the hand, which then leads the view.
#[test]
fn the_hand_leads_the_view_over_a_row() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("row", 4));
    let _une = banc.tile("une");
    settled(&banc);
    assert_eq!(ask(&banc, "dispatch kinesis.dsp.atlas()"), "ok");
    settled(&banc);
    let recul = banc.state().recul;
    // One screen further, by the background.
    let pas = 1400.0 * recul;
    banc.move_mouse(900.0, 100.0);
    banc.button(272, true);
    banc.move_mouse(890.0, 100.0);
    banc.move_mouse(890.0 - pas, 100.0);
    std::thread::sleep(std::time::Duration::from_millis(120));
    banc.button(272, false);
    settled(&banc);
    assert!((banc.state().recul - recul).abs() < 1e-6);
    // The atlas looked at the middle of the four: between 2 and 3.
    assert!([3, 4].contains(&shown(&banc)[0]), "{:?}", shown(&banc));
}

/// One rule for every monitor, another for one of them; and a window rule that
/// names the monitor.
#[test]
fn a_rule_for_every_monitor_and_a_window_sent_to_one() {
    let banc = Banc::with_config_and_screens(
        "1280x800",
        2,
        r#"
        hl.config({ animations = { enabled = false } })
        hl.workspace_rule({ workspace = "m[*]", universe = "row", workspaces = 3 })
        hl.workspace_rule({ workspace = "m[KINESIS-2]", universe = "globe" })
        hl.workspace_rule({ workspace = "7", persistent = true })
        hl.window_rule({ match = { title = "loin" }, workspace = "KINESIS-2~2 silent" })
        hl.window_rule({ match = { title = "trop" }, workspace = "KINESIS-2~9 silent" })
        "#,
    );
    let univers: Vec<_> = json(&banc, "monitors")
        .iter()
        .map(|m| {
            (
                m["universe"]["shape"].clone(),
                m["universe"]["workspaces"].clone(),
            )
        })
        .collect();
    assert_eq!(
        univers,
        [("row".into(), 3.into()), ("globe".into(), 3.into())]
    );
    assert_eq!(json(&banc, "workspaces").len(), 6, "le 7 n'existe pas ici");
    let ou = |nom: &str| {
        let clients = json(&banc, "clients");
        let elle = clients.iter().find(|c| c["title"] == nom).cloned();
        elle.and_then(|c| c["workspace"]["id"].as_i64())
    };
    let _loin = banc.window("loin", (300, 200));
    wait_for("elle est sur l'autre moniteur", || ou("loin") == Some(102));
    let _trop = banc.window("trop", (300, 200));
    wait_for("elle est sur son dernier écran", || {
        ou("trop") == Some(103)
    });
    assert_eq!(shown(&banc), [1, 101]);
}

/// What the desktop does around its drawer: it makes room for it, the user
/// changes the layout from there, the drawer closes. The windows must take
/// back the whole width, and the monitor keep its layout and its universe.
#[test]
fn the_room_of_a_drawer_goes_away_with_it() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("grid", 4));
    let _fenetre = banc.tile("une");
    let dire = |lua: &str| {
        assert_eq!(ask(&banc, &format!("eval {lua}")), "ok");
        settled(&banc);
    };
    let largeur = || json(&banc, "clients")[0]["size"][0].as_i64().unwrap();
    let ecran = || {
        let moniteur = json(&banc, "monitors")[0]["universe"].clone();
        let rangement = json(&banc, "workspaces")[0]["tiledLayout"].clone();
        (
            moniteur["shape"].clone(),
            moniteur["workspaces"].clone(),
            rangement,
        )
    };
    let ouvrir = "tiroir = hl.workspace_rule({ workspace = 'm[KINESIS-1]', \
                  gaps_out = { top = 20, right = 520, bottom = 20, left = 20 } })";
    let fermer = "tiroir:set_enabled(false)";
    let entiere = largeur();

    // Nothing else moved: neither the layout nor the universe leave with it.
    dire(ouvrir);
    wait_for("la place est faite", || largeur() == entiere - 500);
    dire(fermer);
    wait_for("la place est rendue", || largeur() == entiere);
    assert_eq!(ecran(), ("grid".into(), 4.into(), "dwindle".into()));

    // The layout and the universe change while it is open.
    dire(ouvrir);
    wait_for("la place est faite", || largeur() == entiere - 500);
    dire("hl.workspace_rule({ workspace = 'm[KINESIS-1]', layout = 'master', universe = 'row' })");
    assert_eq!(largeur(), entiere - 500);
    dire(fermer);
    wait_for("la place est rendue", || largeur() == entiere);
    assert_eq!(ecran(), ("row".into(), 4.into(), "master".into()));
}

/// The free plan on a screen that has neighbors: the windows stay on it, and
/// so does the view, whichever way one comes back.
fn keeps_to_its_screen(univers: &str) {
    let libre = configuration(univers, 4).replace("\"dwindle\"", "\"free\"");
    let banc = Banc::with_config_and_screens("1280x800", 1, &libre);
    let dispatch = |quoi: &str| {
        assert_eq!(ask(&banc, &format!("dispatch {quoi}")), "ok", "{quoi}");
        settled(&banc);
    };
    let camera = || {
        let (x, y) = banc.state().camera;
        (x.round(), y.round())
    };
    let dedans = |nom: &str| {
        let ([x, y, l, h], (cx, cy)) = (banc.place(nom), camera());
        let (x, y) = (f64::from(x) - cx, f64::from(y) - cy);
        x >= 0.0 && y >= 0.0 && x + f64::from(l) <= 1280.0 && y + f64::from(h) <= 800.0
    };
    let noms = ["a", "b", "c", "d", "e"];
    let ici = camera();
    // More than the screen holds side by side.
    let mut ouvertes = Vec::new();
    for nom in noms {
        ouvertes.push(banc.window(nom, (700, 500)));
        settled(&banc);
        assert_eq!(camera(), ici, "{univers} : ouvrir {nom} a mené la vue");
    }
    let places: Vec<_> = noms.iter().map(|nom| banc.place(nom)).collect();
    for (rang, nom) in noms.iter().enumerate() {
        assert!(dedans(nom), "{univers} : {nom} déborde, {:?}", places[rang]);
        let meme = places.iter().filter(|p| p[..2] == places[rang][..2]);
        assert_eq!(meme.count(), 1, "{univers} : {nom} en cache une autre");
    }

    // Away and back, by number and by direction: the same view.
    let mut vues = Vec::new();
    for n in 1..=4 {
        dispatch(&format!("hl.dsp.focus({{ workspace = {n} }})"));
        assert_eq!(shown(&banc), [n], "{univers}");
        vues.push(camera());
    }
    assert_eq!(vues[0], ici, "{univers} : le 1 n'est plus à sa place");
    for (n, vue) in [1, 2, 3, 4].iter().zip(&vues).rev() {
        dispatch(&format!("hl.dsp.focus({{ workspace = {n} }})"));
        assert_eq!(camera(), *vue, "{univers} : retour au {n}");
    }
    let voisin = "kinesis.dsp.workspace.beside({ direction =";
    dispatch(&format!("{voisin} \"right\" }})"));
    assert_eq!((shown(&banc), camera()), (vec![2], vues[1]), "{univers}");
    dispatch(&format!("{voisin} \"left\" }})"));
    assert_eq!((shown(&banc), camera()), (vec![1], ici), "{univers}");

    // One left far away comes back whole, and the view did not go there.
    dispatch("hl.dsp.window.move({ x = 300, y = 2000, relative = true, window = \"class:e\" })");
    wait_for("e est revenue", || dedans("e"));
    assert_eq!(camera(), ici, "{univers} : la vue a suivi e");
}

#[test]
fn the_free_plan_keeps_to_its_screen_in_a_row() {
    keeps_to_its_screen("row");
}

#[test]
fn the_free_plan_keeps_to_its_screen_in_a_grid() {
    keeps_to_its_screen("grid");
}

#[test]
fn the_free_plan_keeps_to_its_screen_on_a_globe() {
    keeps_to_its_screen("globe");
}
