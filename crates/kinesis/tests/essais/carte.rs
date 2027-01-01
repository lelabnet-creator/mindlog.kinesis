//! The map of the free plan (DISP-11): what it shows, and where it leads.

use kinesis_ipc::Demande;

use crate::banc::{Banc, wait_for};
use crate::reprise::ouvre;

const CONFIGURATION: &str = include_str!("../../../../kinesis.lua");
/// The view, and the map in its corner.
const VUE: (f64, f64) = (1280.0, 800.0);
const CARTE: [f64; 4] = [1044.0, 646.0, 220.0, 138.0];
const GAUCHE: u32 = 0x110;

fn plane(carte: &str, ecrans: u32) -> Banc {
    Banc::with_config_and_screens(
        "1280x800",
        ecrans,
        &format!(
            "{CONFIGURATION}\n\
             kinesis.config({{ windows = {{ layout = 'free', border = 0, snap = 0 }}, \
             free = {{ minimap = {{ {carte} }} }}, \
             decoration = {{ highlights = {{ brackets = false, ripple = false, \
             color = '#ff00ff' }} }} }})\n"
        ),
    )
}

fn put(banc: &Banc, nom: &str, [x, y]: [i32; 2]) {
    ouvre(
        banc,
        &format!(r#"hl.dsp.focus({{ window = "class:{nom}" }})"#),
    );
    ouvre(banc, &format!("hl.dsp.window.move({{ x = {x}, y = {y} }})"));
    wait_for(&format!("{nom} en {x}, {y}"), || {
        banc.place(nom)[..2] == [x, y]
    });
}

fn settled(banc: &Banc) -> (f64, f64) {
    wait_for("la vue au repos", || !banc.state().en_mouvement);
    banc.state().camera
}

/// Where the map shows this point of the plane, all of these being on it.
fn on_map(banc: &Banc, noms: &[&str], (x, y): (f64, f64)) -> (f64, f64) {
    let camera = banc.state().camera;
    let fenetres = noms.iter().map(|nom| banc.place(nom).map(f64::from));
    let vue = [camera.0, camera.1, VUE.0, VUE.1];
    let tout = fenetres.fold([vue[0], vue[1], vue[0] + VUE.0, vue[1] + VUE.1], |t, f| {
        [
            t[0].min(f[0]),
            t[1].min(f[1]),
            t[2].max(f[0] + f[2]),
            t[3].max(f[1] + f[3]),
        ]
    });
    let large = (tout[2] - tout[0]).max(2.5 * VUE.0);
    let haut = (tout[3] - tout[1]).max(2.5 * VUE.1);
    let echelle = ((CARTE[2] - 12.0) / large).min((CARTE[3] - 12.0) / haut);
    let milieu = [(tout[0] + tout[2]) / 2.0, (tout[1] + tout[3]) / 2.0];
    (
        CARTE[0] + CARTE[2] / 2.0 + (x - milieu[0]) * echelle,
        CARTE[1] + CARTE[3] / 2.0 + (y - milieu[1]) * echelle,
    )
}

fn middle(banc: &Banc, nom: &str) -> (f64, f64) {
    let [x, y, l, h] = banc.place(nom).map(f64::from);
    (x + l / 2.0, y + h / 2.0)
}

fn close(ici: (f64, f64), la: (f64, f64), marge: f64) -> bool {
    (ici.0 - la.0).abs() <= marge && (ici.1 - la.1).abs() <= marge
}

/// How many pixels of the map are of the color of the active window, a pink
/// nothing else has.
fn active_dots(banc: &Banc) -> usize {
    let image = banc.capture();
    let [x, y, l, h] = CARTE.map(|v| v as u32);
    let pixels = (x..x + l).flat_map(|x| (y..y + h).map(move |y| (x, y)));
    pixels
        .filter(|(x, y)| {
            let [r, v, b] = image.pixel(*x, *y);
            r >= 150 && v <= 90 && b >= 150
        })
        .count()
}

/// A click on a far window of the map goes to it, and gives it the keyboard.
#[test]
fn a_click_on_the_map_goes_to_the_window() {
    let banc = plane("show = 'always'", 1);
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    put(&banc, "b", [4000, 1700]);
    put(&banc, "a", [100, 100]);
    settled(&banc);
    assert_eq!(banc.active().as_deref(), Some("a"));
    let (x, y) = on_map(&banc, &["a", "b"], middle(&banc, "b"));
    banc.move_mouse(x, y);
    assert_eq!(
        banc.active().as_deref(),
        Some("a"),
        "le survol ne mène nulle part"
    );
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
    wait_for("b active", || banc.active().as_deref() == Some("b"));
    let camera = settled(&banc);
    let b = banc.place("b").map(f64::from);
    assert!(
        b[0] >= camera.0
            && b[1] >= camera.1
            && b[0] + b[2] <= camera.0 + VUE.0
            && b[1] + b[3] <= camera.1 + VUE.1,
        "{b:?} dans la vue {camera:?}"
    );
}

/// Held, the map leads the view under the hand, and leaves it there.
#[test]
fn a_hand_on_the_map_leads_the_view() {
    let banc = plane("show = 'always'", 1);
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    put(&banc, "b", [2600, 1500]);
    put(&banc, "a", [100, 100]);
    settled(&banc);
    let noms = ["a", "b"];
    // Where the view has this point in its middle.
    let but = (1700.0, 900.0);
    let (depart, la) = (
        on_map(&banc, &noms, (700.0, 500.0)),
        on_map(&banc, &noms, but),
    );
    banc.move_mouse(depart.0, depart.1);
    banc.button(GAUCHE, true);
    for part in [0.25, 0.5, 0.75, 1.0] {
        banc.move_mouse(
            depart.0 + (la.0 - depart.0) * part,
            depart.1 + (la.1 - depart.1) * part,
        );
    }
    let voulue = (but.0 - VUE.0 / 2.0, but.1 - VUE.1 / 2.0);
    let tenue = banc.state().camera;
    assert!(close(tenue, voulue, 2.0), "{tenue:?} pour {voulue:?}");
    banc.button(GAUCHE, false);
    let posee = settled(&banc);
    assert!(close(posee, voulue, 2.0), "{posee:?} pour {voulue:?}");
}

/// What the map covers hears of nothing: neither a hover, nor a click, nor
/// the bind that takes a window.
#[test]
fn the_map_covers_what_is_under_it() {
    let banc = plane("show = 'always'", 1);
    let _fenetres = ["dessous", "a"].map(|nom| banc.window(nom, (300, 200)));
    put(&banc, "dessous", [960, 580]);
    put(&banc, "a", [100, 100]);
    settled(&banc);
    let (avant, [x, y, l, h]) = (banc.place("dessous"), CARTE);
    // In the very corner of the map: no window of the plane is drawn there.
    banc.move_mouse(x + l - 3.0, y + h / 2.0);
    banc.press_keys(&[56, 42]);
    banc.key(56, true);
    banc.key(42, true);
    banc.button(GAUCHE, true);
    banc.move_mouse(x + l - 40.0, y + h / 2.0 - 30.0);
    banc.button(GAUCHE, false);
    banc.key(42, false);
    banc.key(56, false);
    assert_eq!(banc.place("dessous"), avant);
    assert_eq!(banc.active().as_deref(), Some("a"));
}

/// The plane is bare unless somebody asks for the map: a setting, or an
/// action.
#[test]
fn the_map_shows_when_asked() {
    let banc = plane("", 1);
    let _a = banc.window("a", (300, 200));
    settled(&banc);
    assert_eq!(active_dots(&banc), 0, "éteinte d'elle-même");
    ouvre(&banc, "kinesis.dsp.minimap({ action = 'toggle' })");
    assert!(active_dots(&banc) > 0, "ouverte");
    // Tiles fill their screen: there is no plane to go about.
    ouvre(&banc, "kinesis.dsp.workspace.layout({ name = 'dwindle' })");
    settled(&banc);
    assert_eq!(active_dots(&banc), 0, "pas sur des tuiles");
    ouvre(&banc, "kinesis.dsp.workspace.layout({ name = 'free' })");
    assert!(active_dots(&banc) > 0, "de retour");
    // A full screen covers it.
    ouvre(&banc, "hl.dsp.window.fullscreen()");
    assert_eq!(active_dots(&banc), 0, "sous le plein écran");
    ouvre(&banc, "hl.dsp.window.fullscreen()");
    ouvre(&banc, "kinesis.dsp.minimap({ action = 'off' })");
    assert_eq!(active_dots(&banc), 0, "refermée");
}

/// `moving`: it comes with the move of the view, and goes after it.
#[test]
fn the_map_comes_with_the_move() {
    let banc = plane("show = 'moving'", 1);
    let _fenetres = ["a", "b"].map(|nom| banc.window(nom, (300, 200)));
    put(&banc, "b", [2000, 100]);
    put(&banc, "a", [100, 100]);
    wait_for("la carte partie", || active_dots(&banc) == 0);
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:b" })"#);
    wait_for("la carte venue", || active_dots(&banc) > 0);
    wait_for("la carte repartie", || active_dots(&banc) == 0);
}

/// Another monitor over the same plane shows there too, and a finger does as
/// the mouse.
#[test]
fn a_finger_goes_where_the_other_monitor_looks() {
    let banc = plane("show = 'always'", 2);
    settled(&banc);
    let image = banc.capture();
    // Both views side by side, the second one dimmer.
    let clairs = |bornes: std::ops::Range<u32>| {
        let pixels = bornes.flat_map(|x| (650..780).map(move |y| (x, y)));
        let clair = |(x, y): &(u32, u32)| image.pixel(*x, *y)[0];
        pixels.map(|p| clair(&p)).max().unwrap_or_default()
    };
    let (ici, autre) = (clairs(1050..1140), clairs(1170..1260));
    assert!(ici > 200 && (70..200).contains(&autre), "{ici}, {autre}");
    let _a = banc.window("a", (300, 200));
    settled(&banc);
    let avant = banc.state().camera;
    for place in [Some((1100.0 / VUE.0, 660.0 / VUE.1)), None] {
        banc.request(&Demande::Toucher { doigt: 0, place });
    }
    wait_for("la vue menée", || banc.state().camera != avant);
}

/// What a plane full of windows costs the processor, and the map with it: the
/// figures of `docs/mesures-dispositions.md`. Played by hand, in release:
/// `cargo test --release -p kinesis --test essais carte::costs -- --ignored
/// --nocapture`.
#[test]
#[ignore = "une mesure, pas une épreuve"]
fn costs_of_a_crowded_plane() {
    const GESTES: u32 = 300;
    println!("| Fenêtres | Carte | Survoler | Mener la vue | Traîner |");
    println!("|---:|---|---:|---:|---:|");
    for nombre in [1, 100, 500, 1000] {
        let banc = plane("show = 'never'", 1);
        let socket = banc.dossier.join("wayland-1");
        let fenetres: Vec<_> = (0..nombre)
            .map(|rang| {
                let taille = kinesis_banc::Taille::Bornee(160, 100);
                kinesis_banc::Fenetre::open(&socket, &format!("f{rang}"), taille).unwrap()
            })
            .collect();
        wait_for("toutes ouvertes", || {
            banc.state().fenetres.len() == fenetres.len()
        });
        for carte in ["off", "on"] {
            ouvre(
                &banc,
                &format!("kinesis.dsp.minimap({{ action = '{carte}' }})"),
            );
            settled(&banc);
            let cout = |geste: &dyn Fn(f64)| {
                let avant = processor(banc.pid());
                for rang in 0..GESTES {
                    geste(f64::from(rang));
                }
                (processor(banc.pid()) - avant) * 1e6 / f64::from(GESTES)
            };
            let bouger = |rang: f64| banc.move_mouse(200.0 + rang % 600.0, 200.0 + rang % 300.0);
            let survoler = cout(&bouger);
            banc.key(56, true);
            banc.button(GAUCHE, true);
            let mener = cout(&bouger);
            banc.button(GAUCHE, false);
            banc.key(42, true);
            banc.move_mouse(640.0, 400.0);
            banc.button(GAUCHE, true);
            let trainer = cout(&bouger);
            banc.button(GAUCHE, false);
            banc.key(42, false);
            banc.key(56, false);
            println!("| {nombre} | {carte} | {survoler:.0} | {mener:.0} | {trainer:.0} |");
        }
    }
}

/// The seconds of processor this program took until now.
fn processor(pid: u32) -> f64 {
    let lu = std::fs::read_to_string(format!("/proc/{pid}/schedstat")).unwrap();
    lu.split(' ').next().unwrap().parse::<f64>().unwrap() / 1e9
}
