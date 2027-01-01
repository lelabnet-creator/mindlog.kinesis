//! The plane without an edge, `universe = "pan"`, judged in Kinesis itself:
//! one plane per monitor, a view that goes anywhere over it, and the numbers
//! of the workspaces as places. The gestures are those of driftwm.

use kinesis_banc::Fenetre;
use kinesis_ipc::EtatFenetre;
use serde_json::Value;

use crate::banc::{Banc, wait_for};
use crate::gestes::{end, play, start};
use crate::protocoles::reperes::ask;

/// A view and the gap to the next place.
const PAS: (f64, f64) = (1400.0, 920.0);
const ALT: u32 = 56;
const GAUCHE: u32 = 0x110;

fn configuration(univers: &str) -> String {
    format!(
        r#"
        hl.config({{
          input = {{ follow_mouse = 0 }}, animations = {{ enabled = false }},
          general = {{ gaps_in = 5, gaps_out = 20, border_size = 1 }},
        }})
        hl.workspace_rule({{ workspace = "m[*]", universe = "{univers}", workspaces = 4 }})
        hl.bind("ALT + mouse:272", hl.dsp.window.drag(), {{ mouse = true }})
        "#
    )
}

fn json(banc: &Banc, quoi: &str) -> Value {
    serde_json::from_str(&ask(banc, &format!("j/{quoi}"))).unwrap()
}

fn settled(banc: &Banc) {
    wait_for("la vue est posée", || !banc.state().en_mouvement);
}

fn faire(banc: &Banc, quoi: &str) {
    assert_eq!(ask(banc, &format!("dispatch {quoi}")), "ok", "{quoi}");
    settled(banc);
}

fn aller(banc: &Banc, numero: u32) {
    faire(banc, &format!("hl.dsp.focus({{ workspace = {numero} }})"));
}

/// The place the view is at, as the bar reads it.
fn actif(banc: &Banc) -> i64 {
    json(banc, "activeworkspace")["id"].as_i64().unwrap()
}

/// The place a window is at.
fn chez(banc: &Banc, nom: &str) -> i64 {
    let clients = json(banc, "clients");
    let mut clients = clients.as_array().unwrap().iter();
    let elle = clients.find(|c| c["title"] == nom).unwrap();
    elle["workspace"]["id"].as_i64().unwrap()
}

/// How many windows each place tells.
fn comptes(banc: &Banc) -> Vec<(i64, i64)> {
    let espaces = json(banc, "workspaces");
    let mut dits: Vec<_> = (espaces.as_array().unwrap().iter())
        .map(|e| (e["id"].as_i64().unwrap(), e["windows"].as_i64().unwrap()))
        .collect();
    dits.sort_unstable();
    dits
}

fn vue_en(banc: &Banc, (x, y): (f64, f64)) {
    let camera = banc.state().camera;
    let la = (camera.0 - x).abs() < 1.5 && (camera.1 - y).abs() < 1.5;
    assert!(la, "la vue est en {camera:?}, pas en {:?}", (x, y));
}

/// The window shows whole in the view.
fn dans_la_vue(banc: &Banc, nom: &str) -> bool {
    let (camera, [x, y, l, h]) = (banc.state().camera, banc.place(nom).map(f64::from));
    x >= camera.0 && y >= camera.1 && x + l <= camera.0 + 1280.0 && y + h <= camera.1 + 800.0
}

fn se_couvrent(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

#[test]
fn les_numeros_sont_des_lieux_d_un_seul_plan() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _une = banc.window("une", (300, 200));
    let une = banc.place("une");
    assert_eq!(comptes(&banc), [(1, 1), (2, 0), (3, 0), (4, 0)]);

    // The third place: under the first, where the grid would have it.
    aller(&banc, 3);
    vue_en(&banc, (0.0, PAS.1));
    assert_eq!(actif(&banc), 3);
    assert_eq!(json(&banc, "monitors")[0]["activeWorkspace"]["id"], 3);
    assert_eq!(banc.place("une"), une, "une a suivi la vue");

    // It opens in front of the eyes, and says where it is.
    let _deux = banc.window("deux", (300, 200));
    settled(&banc);
    assert!(dans_la_vue(&banc, "deux"));
    assert_eq!((chez(&banc, "une"), chez(&banc, "deux")), (1, 3));
    assert_eq!(comptes(&banc), [(1, 1), (2, 0), (3, 1), (4, 0)]);

    // Going back gives the keyboard to the one there.
    aller(&banc, 1);
    vue_en(&banc, (0.0, 0.0));
    assert_eq!(banc.active().as_deref(), Some("une"));

    // Sent without following, then with the view.
    faire(
        &banc,
        "hl.dsp.window.move({ workspace = 4, follow = false })",
    );
    assert_eq!((chez(&banc, "une"), actif(&banc)), (4, 1));
    // Told as seen from its place, like the window of a hidden screen.
    let dite = json(&banc, "clients");
    let dite = dite
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["title"] == "une");
    let dite = dite.unwrap()["at"].clone();
    assert_eq!(dite, serde_json::json!([une[0], une[1]]));
    let partie = banc.place("une");
    assert_eq!(f64::from(partie[0] - une[0]), PAS.0);
    assert_eq!(f64::from(partie[1] - une[1]), PAS.1);
    faire(
        &banc,
        "hl.dsp.window.move({ workspace = 2, window = \"title:une\" })",
    );
    assert_eq!((chez(&banc, "une"), actif(&banc)), (2, 2));
    assert!(dans_la_vue(&banc, "une"));

    // One view further, and further still: there is no last one.
    for pas in 2..6 {
        faire(
            &banc,
            "kinesis.dsp.workspace.beside({ direction = \"right\" })",
        );
        vue_en(&banc, (PAS.0 * f64::from(pas), 0.0));
    }
    assert_eq!(comptes(&banc).len(), 4, "un espace est né en chemin");
    // With the window, it goes along.
    faire(&banc, "hl.dsp.focus({ window = \"title:une\" })");
    let avant = banc.place("une");
    faire(
        &banc,
        "kinesis.dsp.workspace.beside({ direction = \"up\", with_window = true })",
    );
    assert_eq!(f64::from(avant[1] - banc.place("une")[1]), PAS.1);
    assert!(dans_la_vue(&banc, "une"));
}

#[test]
fn de_la_grille_au_plan_et_retour_rien_ne_bouge() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("grid"));
    let noms = ["a", "b", "c", "d"];
    let _fenetres: Vec<Fenetre> = [1, 2, 2, 4]
        .into_iter()
        .zip(noms)
        .map(|(numero, nom)| {
            aller(&banc, numero);
            banc.tile(nom)
        })
        .collect();
    settled(&banc);
    let etat = |banc: &Banc| {
        let places = noms.map(|nom| (banc.place(nom), chez(banc, nom)));
        (places, actif(banc), banc.active(), comptes(banc))
    };
    let avant = etat(&banc);
    assert_eq!(avant.1, 4);
    let univers = |nom: &str| {
        let regle = format!(
            "eval hl.workspace_rule({{ workspace = 'm[*]', universe = '{nom}', workspaces = 4 }})"
        );
        assert_eq!(ask(&banc, &regle), "ok");
        wait_for("l'univers a changé", || {
            json(&banc, "monitors")[0]["universe"]["shape"] == nom
        });
        settled(&banc);
    };
    univers("pan");
    vue_en(&banc, PAS);
    assert_eq!(etat(&banc), avant);
    let flottent = |banc: &Banc| {
        let etats = banc.state().fenetres;
        etats.iter().all(|f| f.etat == EtatFenetre::Flottante)
    };
    assert!(flottent(&banc));
    univers("grid");
    assert_eq!(etat(&banc), avant);
    assert!(!flottent(&banc));
}

#[test]
fn le_clavier_mene_la_vue_de_fenetre_en_fenetre() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _pres = banc.window("pres", (600, 500));
    // Those that would cover another go beside.
    let _cote = banc.window("cote", (600, 500));
    let _encore = banc.window("encore", (600, 500));
    settled(&banc);
    let places = ["pres", "cote", "encore"].map(|nom| banc.place(nom));
    for (i, a) in places.iter().enumerate() {
        for b in &places[i + 1..] {
            assert!(!se_couvrent(*a, *b), "{a:?} couvre {b:?}");
        }
    }
    aller(&banc, 2);
    let _loin = banc.window("loin", (400, 300));
    faire(
        &banc,
        "hl.dsp.window.move({ workspace = 4, window = \"title:loin\" })",
    );
    aller(&banc, 1);
    faire(&banc, "hl.dsp.focus({ window = \"title:pres\" })");
    // By the arrows alone, the far one is reached, and it takes the middle.
    let sens = ["right", "down", "right", "down", "right", "down"];
    for sens in sens {
        if banc.active().as_deref() == Some("loin") {
            break;
        }
        faire(
            &banc,
            &format!("hl.dsp.focus({{ direction = \"{sens}\" }})"),
        );
    }
    let ou = ["pres", "cote", "encore", "loin"].map(|nom| (nom, banc.place(nom)));
    assert_eq!(banc.active().as_deref(), Some("loin"), "{ou:?}");
    let (camera, [x, y, l, h]) = (banc.state().camera, banc.place("loin").map(f64::from));
    assert!((x + l / 2.0 - camera.0 - 640.0).abs() < 2.0);
    assert!((y + h / 2.0 - camera.1 - 400.0).abs() < 2.0);
    // Past it, nothing: one does not come around.
    faire(&banc, "hl.dsp.focus({ direction = \"down\" })");
    assert_eq!(banc.active().as_deref(), Some("loin"), "{ou:?}");

    // Pushed against the edge of the view, then past it.
    faire(&banc, "hl.dsp.window.move({ direction = \"right\" })");
    let bord = banc.place("loin");
    assert_eq!(banc.state().camera, camera);
    assert!(f64::from(bord[0] + bord[2]) > camera.0 + 1200.0);
    faire(&banc, "hl.dsp.window.move({ direction = \"right\" })");
    vue_en(&banc, (camera.0 + PAS.0, camera.1));
    assert_eq!(f64::from(banc.place("loin")[0] - bord[0]), PAS.0);
}

#[test]
fn le_plein_ecran_couvre_ce_que_l_on_regarde() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    aller(&banc, 4);
    let _film = banc.window("film", (400, 300));
    settled(&banc);
    let avant = banc.place("film");
    faire(&banc, "hl.dsp.window.fullscreen()");
    vue_en(&banc, PAS);
    let (x, y) = (PAS.0 as i32, PAS.1 as i32);
    assert_eq!(banc.place("film"), [x, y, 1280, 800]);
    let fenetre = &banc.state().fenetres[0];
    assert_eq!(fenetre.etat, EtatFenetre::PleinEcran);
    // Going elsewhere ends it: the plane would be hidden everywhere.
    aller(&banc, 1);
    assert_eq!(banc.place("film"), avant);
    vue_en(&banc, (0.0, 0.0));
}

#[test]
fn tout_voir_montre_chaque_fenetre_ou_qu_elle_soit() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _ici = banc.window("ici", (400, 300));
    for _ in 0..3 {
        faire(
            &banc,
            "kinesis.dsp.workspace.beside({ direction = \"left\" })",
        );
    }
    let _loin = banc.window("loin", (400, 300));
    settled(&banc);
    faire(&banc, "kinesis.dsp.atlas()");
    let recul = banc.state().recul;
    assert!(recul < 0.35, "{recul}");
    // Both are on the glass, each on its side: a click goes to the window.
    banc.move_mouse(1280.0 - 80.0, 400.0);
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
    settled(&banc);
    assert_eq!(banc.active().as_deref(), Some("ici"));
    wait_for("la vue est revenue", || {
        (banc.state().recul - 1.0).abs() < 1e-6
    });
    assert!(dans_la_vue(&banc, "ici"));

    // Carried from afar, a window lands where the hand leaves it.
    faire(&banc, "kinesis.dsp.atlas()");
    let avant = banc.place("ici");
    banc.move_mouse(1280.0 - 80.0, 400.0);
    banc.button(GAUCHE, true);
    banc.move_mouse(1280.0 - 180.0, 400.0);
    banc.move_mouse(1280.0 - 280.0, 400.0);
    banc.button(GAUCHE, false);
    settled(&banc);
    let chemin = f64::from(avant[0] - banc.place("ici")[0]) * recul;
    assert!((chemin - 200.0).abs() < 3.0, "{chemin}");
    assert_eq!(banc.place("ici")[1], avant[1]);
}

#[test]
fn une_fenetre_en_main_emmene_la_vue_au_bord() {
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration("pan"));
    faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-1\" })");
    let _une = banc.window("une", (300, 200));
    settled(&banc);
    let depart = banc.place("une").map(f64::from);
    let prise = (depart[0] + 150.0, depart[1] + 100.0);
    let mener = |x: f64, y: f64| {
        banc.move_mouse(prise.0, prise.1);
        banc.key(ALT, true);
        banc.button(GAUCHE, true);
        banc.move_mouse(f64::midpoint(prise.0, x), f64::midpoint(prise.1, y));
        banc.move_mouse(x, y);
    };
    mener(2.0, 400.0);
    wait_for("la vue avance", || banc.state().camera.0 < -600.0);
    // Back from the edge, it stops; the window is still under the mouse.
    banc.move_mouse(400.0, 400.0);
    std::thread::sleep(std::time::Duration::from_millis(80));
    let camera = banc.state().camera;
    banc.button(GAUCHE, false);
    banc.key(ALT, false);
    settled(&banc);
    assert_eq!(banc.state().camera, camera);
    let la = banc.place("une").map(f64::from);
    let sous = (la[0] + 150.0 - camera.0, la[1] + 100.0 - camera.1);
    assert!(
        (sous.0 - 400.0).abs() < 2.0 && (sous.1 - 400.0).abs() < 2.0,
        "{sous:?}"
    );
}

/// Two monitors: two planes. A window sent to the other one lands in front
/// of who looks there, wherever that is.
#[test]
fn chaque_ecran_a_son_plan() {
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration("pan"));
    let montres = || {
        let moniteurs = json(&banc, "monitors");
        let moniteurs = moniteurs.as_array().unwrap().iter();
        moniteurs
            .map(|m| m["activeWorkspace"]["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-2\" })");
    aller(&banc, 104);
    assert_eq!(montres(), [1, 104]);
    faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-1\" })");
    aller(&banc, 3);
    assert_eq!(montres(), [3, 104]);
    let _une = banc.window("une", (300, 200));
    settled(&banc);
    let origine = json(&banc, "clients")[0]["at"].clone();
    faire(
        &banc,
        "hl.dsp.window.move({ monitor = \"KINESIS-2\", follow = false })",
    );
    assert_eq!(chez(&banc, "une"), 104);
    assert_eq!(montres(), [3, 104]);
    let elle = json(&banc, "clients")[0].clone();
    assert_eq!(elle["monitor"], 1);
    assert_eq!(
        elle["at"][0].as_i64().unwrap() - origine[0].as_i64().unwrap(),
        1280
    );
    assert_eq!(elle["at"][1], origine[1]);
}

/// A rule sends a window to a place, and a special workspace opens in front
/// of the view wherever it is.
#[test]
fn une_regle_mene_a_un_lieu_et_le_special_s_ouvre_devant_la_vue() {
    let regle = r#"
        hl.window_rule({ match = { title = "loin" }, workspace = "4 silent" })
        hl.window_rule({ match = { title = "suivie" }, workspace = "2" })
    "#;
    let configuration = configuration("pan") + regle;
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration);
    let _loin = banc.window("loin", (300, 200));
    wait_for("elle est à sa place", || chez(&banc, "loin") == 4);
    vue_en(&banc, (0.0, 0.0));
    let _suivie = banc.window("suivie", (300, 200));
    wait_for("la vue l'a suivie", || actif(&banc) == 2);
    settled(&banc);
    assert_eq!(chez(&banc, "suivie"), 2);
    assert!(dans_la_vue(&banc, "suivie"));

    let avant = banc.place("suivie");
    faire(
        &banc,
        "hl.dsp.window.move({ workspace = \"special:bloc\", follow = false })",
    );
    for numero in [3, 4] {
        aller(&banc, numero);
        faire(&banc, "hl.dsp.workspace.toggle_special(\"bloc\")");
        assert!(dans_la_vue(&banc, "suivie"), "au lieu {numero}");
        faire(&banc, "hl.dsp.workspace.toggle_special(\"bloc\")");
    }
    // Taken out of it at the fourth place, it is there.
    faire(&banc, "hl.dsp.workspace.toggle_special(\"bloc\")");
    faire(&banc, "hl.dsp.window.move({ workspace = 2 })");
    assert_eq!(banc.place("suivie"), avant);
    assert_eq!(actif(&banc), 2);
}

/// Three fingers go this far, and rest before they leave: no momentum.
fn mener(banc: &Banc, course: (f64, f64)) {
    start(banc, 3, course, None);
    std::thread::sleep(std::time::Duration::from_millis(120));
    end(banc);
}

/// Where the view is, and the scale it is drawn at.
fn regard(banc: &Banc) -> ((f64, f64), f64) {
    let etat = banc.state();
    (etat.camera, etat.recul)
}

/// The point of the plane that shows at this place of the glass, at one
/// hundred or from afar.
fn sous_le_verre(banc: &Banc, (x, y): (f64, f64)) -> (f64, f64) {
    let (camera, recul) = regard(banc);
    let loin = recul.min(1.0);
    (
        camera.0 + 640.0 + (x - 640.0) / loin,
        camera.1 + 400.0 + (y - 400.0) / loin,
    )
}

fn proches(a: (f64, f64), b: (f64, f64)) {
    let la = (a.0 - b.0).abs() < 3.0 && (a.1 - b.1).abs() < 3.0;
    assert!(la, "{a:?} n'est pas {b:?}");
}

/// Three fingers lead the view both ways at once, whichever they started
/// with, and nothing has to be written for it.
#[test]
fn trois_doigts_menent_la_vue_dans_tous_les_sens() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _une = banc.window("une", (300, 200));
    settled(&banc);
    mener(&banc, (-200.0, -60.0));
    settled(&banc);
    vue_en(&banc, (300.0, 90.0));
    // Upwards first, and far: no edge, no place it falls on.
    mener(&banc, (40.0, 400.0));
    settled(&banc);
    vue_en(&banc, (240.0, -510.0));
    // Two or four fingers are not for the plane.
    play(&banc, 4, (-200.0, 0.0), None);
    settled(&banc);
    vue_en(&banc, (240.0, -510.0));
    // A window placed meanwhile does not call the view back.
    start(&banc, 3, (-100.0, 0.0), None);
    let _deux = banc.window("deux", (300, 200));
    std::thread::sleep(std::time::Duration::from_millis(120));
    vue_en(&banc, (390.0, -510.0));
    end(&banc);
    settled(&banc);
    vue_en(&banc, (390.0, -510.0));
    assert!(dans_la_vue(&banc, "deux"));

    // The speed is a setting, and zero leaves the fingers to the programs.
    let avant = banc.state().camera;
    let regle = "eval kinesis.config({ gestures = { plane_speed = 0 } })";
    assert_eq!(ask(&banc, regle), "ok");
    mener(&banc, (-200.0, 0.0));
    settled(&banc);
    vue_en(&banc, avant);
}

/// Let go in full course, the view goes on; held still first, it stays.
#[test]
fn la_vue_garde_l_elan_des_doigts() {
    let vivante = configuration("pan").replace("enabled = false", "enabled = true");
    let banc = Banc::with_config_and_screens("1280x800", 1, &vivante);
    settled(&banc);
    mener(&banc, (-200.0, 100.0));
    settled(&banc);
    vue_en(&banc, (300.0, -150.0));
    play(&banc, 3, (-200.0, 100.0), None);
    settled(&banc);
    let (x, y) = banc.state().camera;
    assert!(x > 620.0 && y < -310.0, "sans élan : {x} {y}");
}

/// A pinch steps back around the mouse, stops at one hundred on the way in,
/// and goes on the next time.
#[test]
fn pincer_recule_autour_de_la_souris() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _une = banc.window("une", (600, 400));
    settled(&banc);
    let souris = (1000.0, 150.0);
    banc.move_mouse(souris.0, souris.1);
    let avant = sous_le_verre(&banc, souris);
    play(&banc, 3, (0.0, 0.0), Some(0.4));
    settled(&banc);
    let recul = regard(&banc).1;
    assert!(recul > 0.3 && recul < 0.6, "{recul}");
    proches(sous_le_verre(&banc, souris), avant);
    // The fingers lead the view there too, and the plane stays under them.
    let avant = sous_le_verre(&banc, (640.0, 400.0));
    mener(&banc, (-100.0, 50.0));
    settled(&banc);
    let la = sous_le_verre(&banc, (640.0, 400.0));
    proches(la, (avant.0 + 150.0 / recul, avant.1 - 75.0 / recul));
    assert_eq!(regard(&banc).1, recul);

    play(&banc, 3, (0.0, 0.0), Some(8.0));
    settled(&banc);
    assert_eq!(regard(&banc).1, 1.0);
    play(&banc, 3, (0.0, 0.0), Some(8.0));
    settled(&banc);
    assert_eq!(regard(&banc).1, 1.5);
}

/// Two fingers pinch what is under them: the page of a window, or the plane.
#[test]
fn deux_doigts_pincent_le_plan_hors_d_une_fenetre() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _une = banc.window("une", (600, 400));
    settled(&banc);
    let [x, y, l, h] = banc.place("une").map(f64::from);
    banc.move_mouse(x + l / 2.0, y + h / 2.0);
    play(&banc, 2, (0.0, 0.0), Some(0.5));
    settled(&banc);
    assert_eq!(regard(&banc).1, 1.0);
    banc.move_mouse(x - 30.0, y - 30.0);
    play(&banc, 2, (0.0, 0.0), Some(0.5));
    settled(&banc);
    assert!(regard(&banc).1 < 0.7);
}

/// From the atlas, the fingers go on from what it shows.
#[test]
fn les_doigts_reprennent_l_atlas_ou_il_est() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _ici = banc.window("ici", (400, 300));
    for _ in 0..3 {
        faire(
            &banc,
            "kinesis.dsp.workspace.beside({ direction = \"right\" })",
        );
    }
    let _loin = banc.window("loin", (400, 300));
    settled(&banc);
    faire(&banc, "kinesis.dsp.atlas()");
    let recul = regard(&banc).1;
    // It looks at the middle of the two windows.
    let milieu = |nom: &str| {
        let [x, y, l, h] = banc.place(nom).map(f64::from);
        (x + l / 2.0, y + h / 2.0)
    };
    let (ici, loin) = (milieu("ici"), milieu("loin"));
    let centre = (f64::midpoint(ici.0, loin.0), f64::midpoint(ici.1, loin.1));
    mener(&banc, (-200.0, 0.0));
    settled(&banc);
    assert_eq!(regard(&banc).1, recul);
    let la = sous_le_verre(&banc, (640.0, 400.0));
    proches(la, (centre.0 + 300.0 / recul, centre.1));
}

/// What the configuration gives to the fingers stays theirs, and a monitor
/// with screens answers as before.
#[test]
fn la_configuration_passe_avant_le_plan() {
    let geste = r#"hl.gesture({ direction = "up", fingers = 3, action = "fullscreen" })"#;
    let banc = Banc::with_config_and_screens("1280x800", 1, &(configuration("pan") + geste));
    let _une = banc.window("une", (300, 200));
    settled(&banc);
    mener(&banc, (0.0, -200.0));
    settled(&banc);
    assert_eq!(banc.state().fenetres[0].etat, EtatFenetre::PleinEcran);
    vue_en(&banc, (0.0, 0.0));
    // The other ways are free; looking elsewhere ends the full screen.
    mener(&banc, (-200.0, -50.0));
    settled(&banc);
    assert_eq!(banc.state().fenetres[0].etat, EtatFenetre::Flottante);
    vue_en(&banc, (300.0, 75.0));

    let grille = Banc::with_config_and_screens("1280x800", 1, &configuration("grid"));
    play(&grille, 3, (-200.0, 0.0), None);
    play(&grille, 3, (0.0, 0.0), Some(0.5));
    settled(&grille);
    assert_eq!(regard(&grille), ((0.0, 0.0), 1.0));
}

/// How far the middle of a window is from the middle of the view.
fn ecart(banc: &Banc, nom: &str) -> (f64, f64) {
    let (camera, [x, y, l, h]) = (banc.state().camera, banc.place(nom).map(f64::from));
    (
        x + l / 2.0 - camera.0 - 640.0,
        y + h / 2.0 - camera.1 - 400.0,
    )
}

fn au_milieu(banc: &Banc, nom: &str, quand: &str) {
    let (x, y) = ecart(banc, nom);
    assert!(x.abs() < 2.0 && y.abs() < 2.0, "{quand} : {x} {y}");
}

/// A window half out of the view is led to its middle whoever names it: the
/// mouse that happens to be over it, or a number, changes nothing.
#[test]
fn la_vue_se_centre_sur_la_fenetre_demandee() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _ici = banc.window("ici", (400, 300));
    let _bord = banc.window("bord", (400, 300));
    faire(&banc, "hl.dsp.focus({ window = \"title:ici\" })");
    faire(
        &banc,
        "hl.dsp.window.move({ x = 1100, y = 100, window = \"title:bord\" })",
    );
    assert_eq!(banc.place("bord"), [1100, 100, 400, 300]);
    let demander = |nom: &str| {
        faire(
            &banc,
            &format!("hl.dsp.focus({{ window = \"title:{nom}\" }})"),
        );
    };
    demander("ici");
    vue_en(&banc, (0.0, 0.0));
    banc.move_mouse(1150.0, 150.0);
    settled(&banc);
    demander("bord");
    au_milieu(&banc, "bord", "la souris était dessus");

    // By its number, the last window used there.
    aller(&banc, 4);
    assert_eq!(chez(&banc, "bord"), 1);
    aller(&banc, 1);
    assert_eq!(banc.active().as_deref(), Some("bord"));
    au_milieu(&banc, "bord", "par son numéro");

    // Seen whole, nothing moves, unless one asks: the view goes, and the
    // windows stay where they are.
    mener(&banc, (-60.0, 40.0));
    settled(&banc);
    let (camera, places) = (banc.state().camera, ["ici", "bord"].map(|n| banc.place(n)));
    demander("bord");
    vue_en(&banc, camera);
    faire(&banc, "hl.dsp.window.center()");
    au_milieu(&banc, "bord", "centrée");
    assert_eq!(["ici", "bord"].map(|n| banc.place(n)), places);

    // The end of a window gives the keyboard to another: it shows.
    let autre = banc.window("autre", (400, 300));
    settled(&banc);
    mener(&banc, (-500.0, -400.0));
    settled(&banc);
    drop(autre);
    wait_for("l'autre est fermée", || banc.state().fenetres.len() == 2);
    settled(&banc);
    let active = banc.active().unwrap();
    assert!(dans_la_vue(&banc, &active), "{active} hors de la vue");
}

/// A click on a window half out does not move it from under the mouse.
#[test]
fn un_clic_ne_fait_pas_bouger_la_vue() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _ici = banc.window("ici", (400, 300));
    let _bord = banc.window("bord", (400, 300));
    faire(&banc, "hl.dsp.focus({ window = \"title:ici\" })");
    faire(
        &banc,
        "hl.dsp.window.move({ x = 1100, y = 100, window = \"title:bord\" })",
    );
    assert_eq!(banc.place("bord"), [1100, 100, 400, 300]);
    faire(&banc, "hl.dsp.focus({ window = \"title:ici\" })");
    banc.move_mouse(1150.0, 150.0);
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
    wait_for("elle a le clavier", || {
        banc.active().as_deref() == Some("bord")
    });
    settled(&banc);
    vue_en(&banc, (0.0, 0.0));
}

/// Brought from another monitor, by a shortcut or by the hand, tiled there
/// or not, a window covers none of those of the plane.
#[test]
fn une_fenetre_d_un_autre_ecran_se_pose_a_cote() {
    let plan = configuration("pan").replace("m[*]", "m[KINESIS-1]");
    for a_la_main in [false, true] {
        for flottante in [false, true] {
            let ligne = r#"
                hl.workspace_rule({ workspace = "m[KINESIS-2]", universe = "row", workspaces = 4 })
            "#;
            let regles = format!("{plan}{ligne}");
            let banc = Banc::with_config_and_screens("1280x800", 2, &regles);
            faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-1\" })");
            let _a = banc.window("a", (500, 400));
            let _b = banc.window("b", (500, 300));
            settled(&banc);
            faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-2\" })");
            let _c = banc.window("c", (600, 400));
            settled(&banc);
            let flotte = || {
                let clients = json(&banc, "clients");
                let mut clients = clients.as_array().unwrap().iter();
                clients.find(|c| c["title"] == "c").unwrap()["floating"] == true
            };
            if flotte() != flottante {
                faire(&banc, "hl.dsp.window.float()");
            }
            assert_eq!(flotte(), flottante);
            if a_la_main {
                banc.move_mouse(1920.0, 400.0);
                banc.key(ALT, true);
                banc.button(GAUCHE, true);
                for pas in 1..=20 {
                    banc.move_mouse(1920.0 - 64.0 * f64::from(pas), 400.0);
                }
                banc.button(GAUCHE, false);
                banc.key(ALT, false);
            } else {
                faire(&banc, "hl.dsp.window.move({ monitor = \"KINESIS-1\" })");
            }
            settled(&banc);
            let quoi = format!("à la main {a_la_main}, flottante {flottante}");
            assert!(chez(&banc, "c") <= 4, "{quoi} : restée");
            let [a, b, c] = ["a", "b", "c"].map(|nom| banc.place(nom));
            let couvre = se_couvrent(a, c) || se_couvrent(b, c);
            assert!(!couvre, "{quoi} : {c:?} couvre {a:?} ou {b:?}");
        }
    }
}

fn flotte(banc: &Banc, nom: &str) -> bool {
    let clients = json(banc, "clients");
    let mut clients = clients.as_array().unwrap().iter();
    clients.find(|c| c["title"] == nom).unwrap()["floating"] == true
}

/// Where everything floats, a window does not float by itself: on a monitor
/// with tiles, it takes its tile, however it got there.
#[test]
fn une_fenetre_qui_change_d_ecran_y_suit_le_layout() {
    for depart in ["pan", "grid"] {
        for a_la_main in [false, true] {
            let regles = configuration(depart).replace("m[*]", "m[KINESIS-1]")
                + r#"hl.workspace_rule({ workspace = "m[KINESIS-2]", universe = "row", workspaces = 4, layout = "master" })"#;
            let banc = Banc::with_config_and_screens("1280x800", 2, &regles);
            faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-2\" })");
            let _la = banc.tile("la");
            faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-1\" })");
            let _une = banc.tile("une");
            settled(&banc);
            assert_eq!(flotte(&banc, "une"), depart == "pan");
            if a_la_main {
                let [x, y, l, h] = banc.place("une").map(f64::from);
                let (x, y) = (x + l / 2.0, y + h / 2.0);
                banc.move_mouse(x, y);
                banc.key(ALT, true);
                banc.button(GAUCHE, true);
                for pas in 1..=20 {
                    banc.move_mouse(x + 64.0 * f64::from(pas), y);
                }
                banc.button(GAUCHE, false);
                banc.key(ALT, false);
            } else {
                faire(&banc, "hl.dsp.window.move({ monitor = \"KINESIS-2\" })");
            }
            settled(&banc);
            let quoi = format!("depuis {depart}, à la main {a_la_main}");
            assert!(chez(&banc, "une") > 100, "{quoi} : restée");
            assert!(!flotte(&banc, "une"), "{quoi} : elle flotte");
            assert!(!se_couvrent(banc.place("une"), banc.place("la")), "{quoi}");
        }
    }
}

/// One that floats by itself, or that one made float where there are tiles,
/// still does after a plane.
#[test]
fn une_fenetre_qui_flotte_d_elle_meme_flotte_partout() {
    let regles = configuration("pan").replace("m[*]", "m[KINESIS-1]")
        + r#"hl.workspace_rule({ workspace = "m[KINESIS-2]", universe = "row", workspaces = 4 })
             hl.window_rule({ match = { title = "regle" }, float = true })"#;
    let banc = Banc::with_config_and_screens("1280x800", 2, &regles);
    let vers = |ecran: u32| {
        let ou = format!("hl.dsp.window.move({{ monitor = \"KINESIS-{ecran}\" }})");
        faire(&banc, &ou);
    };
    faire(&banc, "hl.dsp.focus({ monitor = \"KINESIS-1\" })");
    let _regle = banc.tile("regle");
    settled(&banc);
    vers(2);
    assert!(flotte(&banc, "regle"));

    let _choisie = banc.tile("choisie");
    settled(&banc);
    faire(&banc, "hl.dsp.window.float()");
    vers(1);
    vers(2);
    assert!(flotte(&banc, "choisie"));

    // A tile that only went through the plane is a tile again.
    let _tuile = banc.tile("tuile");
    settled(&banc);
    vers(1);
    assert!(flotte(&banc, "tuile"));
    vers(2);
    assert!(!flotte(&banc, "tuile"));
}

/// Presses there, goes through the middle, and lets go here.
fn glisser(banc: &Banc, (x, y): (f64, f64), (dx, dy): (f64, f64)) {
    banc.move_mouse(x, y);
    banc.button(GAUCHE, true);
    banc.move_mouse(x + dx / 2.0, y + dy / 2.0);
    banc.move_mouse(x + dx, y + dy);
    // At rest before it leaves: no momentum.
    std::thread::sleep(std::time::Duration::from_millis(120));
    banc.button(GAUCHE, false);
    settled(banc);
}

/// The shortcut that carries a window leads the view where there is none, and
/// from afar the hand alone is enough.
#[test]
fn le_vide_se_prend_et_mene_la_vue() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    let _une = banc.window("une", (300, 200));
    settled(&banc);
    let une = banc.place("une");

    banc.key(ALT, true);
    glisser(&banc, (100.0, 100.0), (200.0, 120.0));
    banc.key(ALT, false);
    vue_en(&banc, (-200.0, -120.0));
    assert_eq!(banc.place("une"), une, "la fenêtre a suivi la vue");

    // On the window, it is the window that goes.
    let sous = (f64::from(une[0]) + 350.0, f64::from(une[1]) + 220.0);
    banc.key(ALT, true);
    glisser(&banc, sous, (-90.0, -60.0));
    banc.key(ALT, false);
    vue_en(&banc, (-200.0, -120.0));
    let apres = banc.place("une");
    assert_eq!((apres[0], apres[1]), (une[0] - 90, une[1] - 60));

    // Without a key, at one hundred, the background is left to the desktop.
    glisser(&banc, (100.0, 700.0), (200.0, 0.0));
    vue_en(&banc, (-200.0, -120.0));

    // From afar, what is under the hand stays under it.
    faire(&banc, "kinesis.dsp.scale(50)");
    let tenu = sous_le_verre(&banc, (100.0, 700.0));
    glisser(&banc, (100.0, 700.0), (240.0, -160.0));
    proches(sous_le_verre(&banc, (340.0, 540.0)), tenu);
    assert!((banc.state().recul - 0.5).abs() < 1e-6, "le zoom a bougé");

    // A click still goes there.
    let la = sous_le_verre(&banc, (1100.0, 700.0));
    banc.move_mouse(1100.0, 700.0);
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
    settled(&banc);
    wait_for("la vue est revenue", || {
        (banc.state().recul - 1.0).abs() < 1e-6
    });
    proches(sous_le_verre(&banc, (640.0, 400.0)), la);
}

/// A landmark is where one put it, after a restart too, until it is taken
/// away; the others stay where a grid has them.
#[test]
fn un_repere_reste_ou_on_l_a_pose() {
    let mut banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    banc.key(ALT, true);
    glisser(&banc, (900.0, 600.0), (-500.0, -330.0));
    banc.key(ALT, false);
    vue_en(&banc, (500.0, 330.0));
    faire(&banc, "kinesis.dsp.workspace.set_here({ workspace = 4 })");
    assert_eq!(actif(&banc), 4);
    aller(&banc, 2);
    vue_en(&banc, (PAS.0, 0.0));
    aller(&banc, 4);
    vue_en(&banc, (500.0, 330.0));

    banc.restart(true);
    settled(&banc);
    aller(&banc, 1);
    vue_en(&banc, (0.0, 0.0));
    aller(&banc, 4);
    vue_en(&banc, (500.0, 330.0));

    faire(
        &banc,
        "kinesis.dsp.workspace.set_here({ workspace = 4, action = \"unset\" })",
    );
    aller(&banc, 1);
    aller(&banc, 4);
    vue_en(&banc, PAS);
}

/// A name makes a landmark too, and forgetting it takes it away.
#[test]
fn un_favori_du_plan_est_un_repere() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    banc.key(ALT, true);
    glisser(&banc, (900.0, 600.0), (-500.0, -330.0));
    banc.key(ALT, false);
    faire(&banc, "kinesis.dsp.bookmark.save(\"atelier\")");
    let ici = actif(&banc);
    aller(&banc, if ici == 1 { 2 } else { 1 });
    faire(&banc, "kinesis.dsp.bookmark.go(\"atelier\")");
    vue_en(&banc, (500.0, 330.0));
    faire(&banc, "kinesis.dsp.bookmark.forget(\"atelier\")");
    let refus = ask(&banc, "dispatch kinesis.dsp.bookmark.go(\"atelier\")");
    assert_ne!(refus, "ok");
}

/// No screen is drawn on a plane, near or far: only the landmarks somebody
/// put. The outlines are red here, to be told from the rest.
#[test]
fn le_plan_est_nu() {
    let rouges = |image: &crate::banc::Image| {
        (image.pixels.as_chunks::<4>().0.iter())
            .filter(|[r, v, b, _]| *r > 120 && *v < 60 && *b < 60)
            .count()
    };
    let banc_de = |univers: &str| {
        let fond =
            "kinesis.config({ background = { outline = \"#ff0000\", outline_strength = 1.0 } })";
        let regles = format!("{}\n{fond}", configuration(univers));
        let banc = Banc::with_config_and_screens("1280x800", 1, &regles);
        banc.move_mouse(1279.0, 799.0);
        settled(&banc);
        banc
    };
    // The grid outlines its screens: this is what is looked for.
    let grille = banc_de("grid");
    assert!(rouges(&grille.capture()) > 1000);

    let banc = banc_de("pan");
    assert_eq!(rouges(&banc.capture()), 0, "un écran est dessiné");
    faire(&banc, "kinesis.dsp.scale(25)");
    let nu = banc.capture();
    assert_eq!(rouges(&nu), 0, "un écran est dessiné de loin");
    // Neither card nor grid: nothing as light as their lines.
    let clairs = |image: &crate::banc::Image| {
        (image.pixels.as_chunks::<4>().0.iter())
            .filter(|[r, v, b, _]| r.max(v).max(b) > &60)
            .count()
    };
    let avant = clairs(&nu);
    assert!(avant < 300, "{avant} pixels clairs");
    faire(&banc, "kinesis.dsp.workspace.set_here({ workspace = 1 })");
    let marque = clairs(&banc.capture());
    assert!(marque > avant, "le repère ne se voit pas");
}

/// The wheel draws the plane around the mouse, and stops at one hundred on
/// the way back.
#[test]
fn le_zoom_continu_tourne_autour_de_la_souris() {
    let banc = Banc::with_config_and_screens("1280x800", 1, &configuration("pan"));
    banc.move_mouse(1000.0, 200.0);
    let tenu = sous_le_verre(&banc, (1000.0, 200.0));
    for _ in 0..4 {
        faire(&banc, "kinesis.dsp.scale({ by = 0.8 })");
    }
    let recul = banc.state().recul;
    assert!((recul - 0.8f64.powi(4)).abs() < 0.02, "{recul}");
    proches(sous_le_verre(&banc, (1000.0, 200.0)), tenu);
    // A step too long stops there.
    for _ in 0..3 {
        faire(&banc, "kinesis.dsp.scale({ by = 1.5 })");
    }
    assert!((banc.state().recul - 1.0).abs() < 1e-6);

    // Bound to the wheel, every step counts, however fast.
    let lie = r#"hl.bind("ALT + mouse_down", kinesis.dsp.scale({ by = 0.9 }))
                 hl.bind("ALT + mouse_up", kinesis.dsp.scale({ by = 0.9 }))"#;
    assert_eq!(ask(&banc, &format!("eval {lie}")), "ok");
    banc.key(ALT, true);
    for _ in 0..5 {
        let recu = banc.request(&kinesis_ipc::Demande::Molette(1));
        assert_eq!(recu, kinesis_ipc::Reponse::Fait);
    }
    banc.key(ALT, false);
    settled(&banc);
    let recul = banc.state().recul;
    assert!((recul - 0.9f64.powi(5)).abs() < 0.02, "{recul}");
}
