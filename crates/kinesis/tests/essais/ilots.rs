//! The islands of the free plan (DISP-10): windows that go together under a
//! name. Hyprland has none: no duel here.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, wait_for};
use crate::moniteurs::Instance;
use crate::reprise::{ECRITURE, ouvre};

const CONFIGURATION: &str = include_str!("../../../../kinesis.lua");

fn free_plan(regle: &str) -> Banc {
    Banc::with_config(
        "1280x800",
        &format!(
            "{CONFIGURATION}\n\
             kinesis.config({{ windows = {{ layout = 'free', border = 0 }}, \
             decoration = {{ highlights = {{ brackets = false, ripple = false, \
             color = '#ff00ff' }} }} }})\n\
             hl.bind('ALT + CTRL + SHIFT + mouse:272', kinesis.dsp.island.drag(), \
             {{ mouse = true }})\n{regle}\n"
        ),
    )
}

fn put(banc: &Banc, nom: &str, [x, y]: [i32; 2]) {
    ouvre(
        banc,
        &format!(r#"hl.dsp.focus({{ window = "class:{nom}" }})"#),
    );
    ouvre(banc, &format!("hl.dsp.window.move({{ x = {x}, y = {y} }})"));
    is_at(banc, nom, [x, y]);
}

fn is_at(banc: &Banc, nom: &str, place: [i32; 2]) {
    wait_for(&format!("{nom} en {place:?}"), || {
        banc.place(nom)[..2] == place
    });
}

fn is_box(banc: &Banc, nom: &str, boite: [i32; 4]) {
    wait_for(&format!("{nom} en {boite:?}"), || banc.place(nom) == boite);
}

/// Asks of an island, with these fields.
fn island(banc: &Banc, geste: &str, champs: &str) {
    ouvre(banc, &format!("kinesis.dsp.island.{geste}({{ {champs} }})"));
}

fn eval(banc: &Banc, lua: &str) {
    let dit = crate::configuration::request(banc, &format!("eval {lua}"));
    assert_eq!(dit.trim(), "ok", "{lua}");
}

/// True when this holds of `i`, the islands of the screen.
fn holds(banc: &Banc, quoi: &str) {
    eval(
        banc,
        &format!("local i = kinesis.get_islands(); assert({quoi}, #i)"),
    );
}

/// `a` and `b` far apart, of the island `travail`, and `c` that is not.
fn trois(banc: &Banc) -> [Fenetre; 3] {
    let fenetres = ["a", "b", "c"].map(|nom| banc.window(nom, (300, 200)));
    put(banc, "c", [900, 560]);
    put(banc, "b", [500, 300]);
    put(banc, "a", [100, 80]);
    island(banc, "create", "name = 'travail'");
    island(banc, "join", "name = 'travail', window = 'class:b'");
    fenetres
}

#[test]
fn an_island_moves_renames_and_dissolves() {
    let banc = free_plan("");
    let _fenetres = trois(&banc);
    holds(
        &banc,
        "#i == 1 and i[1].name == 'travail' and #i[1].windows == 2 and i[1].active",
    );
    island(&banc, "move", "x = 40, y = -20, relative = true");
    is_at(&banc, "a", [140, 60]);
    is_at(&banc, "b", [540, 280]);
    // By its corner, and by its name from elsewhere.
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:c" })"#);
    island(&banc, "move", "name = 'travail', x = 10, y = 30");
    is_at(&banc, "a", [10, 30]);
    is_at(&banc, "b", [410, 250]);
    island(&banc, "center", "name = 'travail'");
    is_at(&banc, "a", [290, 190]);
    is_at(&banc, "c", [900, 560]);
    island(&banc, "rename", "name = 'travail', to = 'lecture'");
    holds(&banc, "i[1].name == 'lecture' and not i[1].active");
    island(&banc, "focus", "name = 'lecture'");
    wait_for("le clavier y va", || banc.active().as_deref() == Some("a"));
    island(&banc, "dissolve", "");
    holds(&banc, "#i == 0");
    is_at(&banc, "a", [290, 190]);
}

#[test]
fn an_island_tiles_its_windows() {
    let banc = free_plan("");
    let _fenetres = trois(&banc);
    island(&banc, "layout", "layout = 'dwindle'");
    is_box(&banc, "a", [100, 80, 345, 420]);
    is_box(&banc, "b", [455, 80, 345, 420]);
    is_box(&banc, "c", [900, 560, 300, 200]);
    holds(&banc, "i[1].layout == 'dwindle' and i[1].width == 700");
    island(&banc, "resize", "x = 900, y = 420");
    is_box(&banc, "b", [555, 80, 445, 420]);
    island(&banc, "layout", "layout = 'free'");
    is_box(&banc, "a", [100, 80, 300, 200]);
    is_box(&banc, "b", [500, 300, 300, 200]);
}

/// A program that chose its size has the one its island gives it.
#[test]
fn a_program_takes_the_size_of_its_tile() {
    let banc = free_plan("");
    let socket = banc.dossier.join("wayland-1");
    let _fenetres = ["a", "b"].map(|nom| {
        let fenetre = Fenetre::open(&socket, nom, Taille::Suivie(300, 200)).unwrap();
        wait_for("elle s'ouvre", || banc.active().as_deref() == Some(nom));
        put(&banc, nom, if nom == "a" { [100, 80] } else { [500, 300] });
        fenetre
    });
    // Its color reaches the far corner only if it drew that far.
    let drawn = |nom: &str, [x, y, l, h]: [i32; 4]| {
        is_box(&banc, nom, [x, y, l, h]);
        wait_for(&format!("{nom} dessine {l} x {h}"), || {
            let image = banc.capture();
            let pixel = |x: i32, y: i32| image.pixel(x as u32, y as u32);
            pixel(x + 30, y + 60) == pixel(x + l - 12, y + h - 12)
        });
    };
    island(&banc, "create", "name = 'travail', from = 'visible'");
    island(&banc, "layout", "layout = 'dwindle'");
    drawn("a", [100, 80, 345, 420]);
    drawn("b", [455, 80, 345, 420]);
    island(&banc, "layout", "layout = 'free'");
    drawn("a", [100, 80, 300, 200]);
    // Loose, they stretch in proportion.
    island(&banc, "resize", "x = 1050, y = 420");
    drawn("a", [100, 80, 450, 200]);
    drawn("b", [700, 300, 450, 200]);
}

/// The mouse takes the whole island, or a window of it alone.
#[test]
fn the_mouse_carries_the_whole_island() {
    let banc = free_plan("kinesis.config({ free = { bypass = '' } })");
    let _fenetres = trois(&banc);
    let drag = |touches: &[u32], [x, y]: [f64; 2], [dx, dy]: [f64; 2]| {
        touches.iter().for_each(|touche| banc.key(*touche, true));
        banc.move_mouse(x, y);
        banc.button(0x110, true);
        banc.move_mouse(x + dx, y + dy);
        banc.button(0x110, false);
        touches.iter().for_each(|touche| banc.key(*touche, false));
    };
    // Its frame snaps too: over `c`, at the gap of the tiles.
    drag(&[56, 29, 42], [200.0, 150.0], [37.0, 51.0]);
    is_at(&banc, "a", [137, 130]);
    is_at(&banc, "b", [537, 350]);
    eval(&banc, "kinesis.config({ windows = { snap = 0 } })");
    drag(&[56, 42], [200.0, 200.0], [-45.0, 33.0]);
    is_at(&banc, "a", [92, 163]);
    is_at(&banc, "b", [537, 350]);
    // Tiled, they only go together.
    island(&banc, "layout", "layout = 'dwindle'");
    wait_for("b se range", || banc.place("b")[3] > 200);
    let [x, y, ..] = banc.place("b");
    let [xa, ya, ..] = banc.place("a");
    drag(&[56, 42], [200.0, 200.0], [31.0, 47.0]);
    is_at(&banc, "a", [xa + 31, ya + 47]);
    is_at(&banc, "b", [x + 31, y + 47]);
}

/// A frame shows what one touches, then goes.
#[test]
fn a_frame_shows_the_island_one_touches() {
    let banc = free_plan("");
    let _fenetres = trois(&banc);
    let is_frame = || {
        let [r, v, b] = banc.capture().pixel(450, 73);
        r > 180 && v < 90 && b > 180
    };
    island(&banc, "color", "color = '#ff00ff'");
    eval(
        &banc,
        "kinesis.config({ free = { island_frame = 'touched' } })",
    );
    island(&banc, "move", "x = 0, y = 0, relative = true");
    wait_for("le cadre se voit", is_frame);
    wait_for("le cadre s'en va", || !is_frame());
    eval(
        &banc,
        "kinesis.config({ free = { island_frame = 'active' } })",
    );
    wait_for("le cadre reste avec l'active", is_frame);
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:c" })"#);
    wait_for("l'active est ailleurs", || !is_frame());
}

#[test]
fn a_window_opens_in_the_active_island() {
    let banc = free_plan("kinesis.config({ free = { placement = 'island' } })");
    let _fenetres = trois(&banc);
    let socket = banc.dossier.join("wayland-1");
    let _d = Fenetre::open(&socket, "d", Taille::Suivie(300, 200)).unwrap();
    wait_for("d est là", || banc.active().as_deref() == Some("d"));
    holds(&banc, "#i == 1 and #i[1].windows == 3");
    // From a window of none, a new one is of none.
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:c" })"#);
    let _e = Fenetre::open(&socket, "e", Taille::Suivie(300, 200)).unwrap();
    wait_for("e est là", || banc.active().as_deref() == Some("e"));
    holds(&banc, "#i == 1 and #i[1].windows == 3");
}

/// Put aside, an island comes back with other windows of its programs, one
/// session later too.
#[test]
fn a_saved_island_comes_back() {
    let mut banc = free_plan("");
    let fenetres = trois(&banc);
    island(&banc, "layout", "layout = 'master'");
    wait_for("b se range", || banc.place("b")[3] > 200);
    let places = ["a", "b"].map(|nom| banc.place(nom));
    island(&banc, "save", "");
    drop(fenetres);
    wait_for("tout est fermé", || banc.state().fenetres.is_empty());
    holds(&banc, "#i == 0");
    std::thread::sleep(ECRITURE);
    banc.restart(false);
    let _fenetres = ["b", "a"].map(|nom| banc.window(nom, (200, 150)));
    island(&banc, "restore", "name = 'travail'");
    is_box(&banc, "a", places[0]);
    is_box(&banc, "b", places[1]);
    holds(&banc, "i[1].layout == 'master' and #i[1].windows == 2");
}

/// An island is put aside with the free plan, and comes back with it.
#[test]
fn an_island_waits_for_the_free_plan() {
    let banc = free_plan("");
    // Windows that stretch: one of a fixed size floats anywhere.
    let socket = banc.dossier.join("wayland-1");
    let _fenetres = ["a", "b"].map(|nom| {
        let fenetre = Fenetre::open(&socket, nom, Taille::Suivie(300, 200)).unwrap();
        wait_for("elle s'ouvre", || banc.active().as_deref() == Some(nom));
        fenetre
    });
    put(&banc, "b", [500, 300]);
    put(&banc, "a", [100, 80]);
    let places = ["a", "b"].map(|nom| banc.place(nom));
    island(&banc, "create", "name = 'travail', from = 'visible'");
    let lua = "dispatch kinesis.dsp.island.move({ name = 'ailleurs', x = 1, y = 1 })";
    let refus = crate::configuration::request(&banc, lua);
    assert!(refus.contains("ailleurs"), "{refus}");
    // To another layout of the screen, and back.
    ouvre(&banc, "kinesis.dsp.workspace.layout({ name = 'dwindle' })");
    wait_for("a se range", || banc.place("a") != places[0]);
    holds(&banc, "#i == 0");
    ouvre(&banc, "kinesis.dsp.workspace.layout({ name = 'free' })");
    is_box(&banc, "a", places[0]);
    is_box(&banc, "b", places[1]);
    holds(&banc, "#i == 1 and #i[1].windows == 2");
}

/// On the plane without an edge, `a` and `b` in `travail`, `c` in `lecture`.
fn on_the_plane() -> (Banc, [Fenetre; 3]) {
    let banc = free_plan(
        "hl.workspace_rule({ workspace = 'm[KINESIS-1]', workspaces = 4, universe = 'pan' })\n\
         hl.config({ animations = { enabled = false }, input = { follow_mouse = 0 } })",
    );
    let fenetres = trois(&banc);
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:c" })"#);
    island(&banc, "create", "name = 'lecture', color = '#d65db1'");
    (banc, fenetres)
}

/// A color is given, asked for, or the next one, and the session keeps it.
#[test]
fn an_island_has_a_color_of_its_own() {
    let (mut banc, _fenetres) = on_the_plane();
    holds(&banc, "i[1].color == '#4f8ff7' and i[2].color == '#d65db1'");
    island(&banc, "color", "name = 'travail', color = 'next'");
    holds(&banc, "i[1].color == '#2fb67c'");
    island(&banc, "color", "name = 'travail', color = '#102030'");
    holds(&banc, "i[1].color == '#102030'");
    let demande = "dispatch kinesis.dsp.island.color({ color = 'rouge' })";
    let refus = crate::configuration::request(&banc, demande);
    assert!(refus.contains("#rrggbb"), "{refus}");
    let etat = banc.state().ilots;
    assert_eq!(etat[0].couleur, "#102030");
    let dits = crate::configuration::request(&banc, "j/islands");
    let dits: serde_json::Value = serde_json::from_str(&dits).unwrap();
    assert_eq!(dits[0]["color"], "#102030");
    assert_eq!(dits[0]["windows"].as_array().unwrap().len(), 2);
    // Put aside, it comes back with it.
    island(&banc, "save", "name = 'travail'");
    std::thread::sleep(ECRITURE);
    banc.restart(false);
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    island(&banc, "restore", "name = 'travail'");
    holds(&banc, "i[1].name == 'travail' and i[1].color == '#102030'");
}

/// By its name, the mouse carries an island, near or far, and goes to it.
#[test]
fn the_name_of_an_island_is_a_handle() {
    let (banc, _fenetres) = on_the_plane();
    let press = |ici: [f64; 2], pas: [f64; 2]| {
        banc.move_mouse(ici[0], ici[1]);
        banc.button(0x110, true);
        for part in 1..=5 {
            let part = f64::from(part) / 5.0;
            banc.move_mouse(ici[0] + pas[0] * part, ici[1] + pas[1] * part);
        }
        banc.button(0x110, false);
    };
    let vue = || {
        let (x, y) = banc.state().camera;
        (x.round(), y.round())
    };
    let depart = vue();
    // Over its corner, at one hundred.
    let nom = |banc: &Banc| {
        let [x, y, ..] = banc.place("a");
        let (cx, cy) = vue();
        [f64::from(x) - cx + 20.0, f64::from(y) - cy - 24.0]
    };
    let c = banc.place("c");
    press(nom(&banc), [60.0, 45.0]);
    is_at(&banc, "a", [160, 125]);
    is_at(&banc, "b", [560, 345]);
    assert_eq!((banc.place("c"), vue()), (c, depart), "le reste a bougé");

    // From afar the hand goes twice as far on the plane.
    eval(&banc, "hl.dispatch(kinesis.dsp.scale(50))");
    wait_for("à mi-distance", || {
        (banc.state().recul - 0.5).abs() < 0.001
    });
    let [x, y] = nom(&banc);
    let loin = [
        640.0 + (x - 20.0 - 640.0) / 2.0 + 20.0,
        400.0 + (y + 18.0 - 400.0) / 2.0 - 20.0,
    ];
    press(loin, [50.0, 30.0]);
    is_at(&banc, "a", [260, 185]);
    is_at(&banc, "b", [660, 405]);

    // A click goes to it, and shows it whole.
    press([loin[0] + 50.0, loin[1] + 30.0], [0.0, 0.0]);
    wait_for("de près", || banc.state().recul == 1.0);
    wait_for("le clavier y va", || {
        banc.active().is_some_and(|nom| nom == "a" || nom == "b")
    });
    let (cx, cy) = vue();
    let milieu = [260.0 + 350.0 - cx, 185.0 + 210.0 - cy];
    assert!(
        (milieu[0] - 640.0).abs() < 2.0 && (milieu[1] - 400.0).abs() < 2.0,
        "{milieu:?}"
    );
}

#[test]
fn a_right_click_on_its_name_asks_the_desktop() {
    let (banc, _fenetres) = on_the_plane();
    let bureau = Instance::from_bench(&banc).listen();
    bureau
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let click = |ici: [f64; 2]| {
        banc.move_mouse(ici[0], ici[1]);
        banc.button(0x111, true);
        banc.button(0x111, false);
    };
    let [x, y, ..] = banc.place("a");
    let (cx, cy) = banc.state().camera;
    let coin = [f64::from(x) - cx, f64::from(y) - cy];
    // Beside the name: nobody is asked anything.
    click([coin[0] - 60.0, coin[1] - 60.0]);
    click([coin[0] + 20.0, coin[1] - 24.0]);
    let nom = banc.state().ilots[0].nom.clone();
    let mut dits = BufReader::new(bureau).lines().map(Result::unwrap);
    let dit = dits
        .find(|ligne| ligne.starts_with("island>>edit"))
        .unwrap();
    assert_eq!(dit, format!("island>>edit,{nom}"));
    assert!(banc.active().is_some_and(|nom| nom == "a" || nom == "b"));
}
