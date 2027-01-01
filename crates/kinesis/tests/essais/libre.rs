//! The free plan (DRI-1), judged in Kinesis itself: windows keep an
//! absolute box of their own, the passage to and from the other layouts
//! loses no position, and the gestures of the floating ones drive it.
//! No duel here: Hyprland 0.57.2 has no free layout — the same stands as
//! the one RAN-2 wrote for the scrolling tape, and the essais are ours.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use kinesis_banc::Fenetre;
use kinesis_ipc::EtatFenetre;

use crate::banc::{Banc, wait_for};

/// Kinesis's request socket, as `hyprctl` uses it.
struct Instance(PathBuf);

impl Instance {
    fn from_kinesis(dossier: &Path) -> Self {
        let mut instances = fs::read_dir(dossier.join("hypr")).unwrap().flatten();
        let instance = instances
            .find(|instance| {
                instance
                    .file_name()
                    .to_string_lossy()
                    .starts_with("kinesis")
            })
            .unwrap();
        Self(instance.path())
    }

    fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// Plays a command of the `hl.dsp` API.
    fn ouvre(&self, quoi: &str) {
        assert_eq!(
            self.request(&format!("dispatch {quoi}")),
            "ok",
            "{quoi} refuse"
        );
    }

    /// The active workspace, as `hyprctl` says it.
    fn activeworkspace(&self) -> Value {
        let reponse = self.request("j/activeworkspace");
        serde_json::from_str(&reponse).unwrap()
    }

    /// Changes the layout of the screen.
    fn ranger(&self, nom: &str) {
        self.ouvre(&format!(r#"hl.dsp.layout({{ name = "{nom}" }})"#));
    }

    /// A number `hyprctl monitors` says of the only screen.
    fn moniteur(&self, champ: &str) -> i32 {
        let dits: Value = serde_json::from_str(&self.request("j/monitors")).unwrap();
        i32::try_from(dits[0][champ].as_i64().unwrap()).unwrap()
    }

    /// What `hyprctl getoption` says of the layout of the day.
    fn layout_dit(&self) -> String {
        let dit = self.request("getoption general:layout");
        let dit = dit.lines().next().unwrap_or_default().to_owned();
        assert!(dit.starts_with("str: "), "getoption general:layout : {dit}");
        dit.trim_start_matches("str: ").to_owned()
    }
}

/// The four windows of the essai.
const NOMS: [&str; 4] = ["a", "b", "c", "d"];

/// Opens them tiled: each takes the size it is offered.
fn tile_all(banc: &Banc) -> Vec<Fenetre> {
    NOMS.iter().map(|nom| banc.tile(nom)).collect()
}

fn place_of(banc: &Banc, nom: &str) -> [i32; 4] {
    banc.place(nom)
}

fn places_of(banc: &Banc, noms: &[&str]) -> Vec<[i32; 4]> {
    noms.iter().map(|nom| banc.place(nom)).collect()
}

fn all_windows(banc: &Banc, etat: EtatFenetre) -> bool {
    banc.state()
        .fenetres
        .iter()
        .filter(|f| NOMS.contains(&f.application.as_str()))
        .all(|f| f.etat == etat)
}

/// Two tiled windows keep apart: the layout shares the screen between them.
fn disjointes(places: &[[i32; 4]]) {
    for (rang, a) in places.iter().enumerate() {
        for b in &places[rang + 1..] {
            let il = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
            let ih = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
            assert!(
                il <= 0 || ih <= 0,
                "deux tuiles se recouvrent : {a:?} et {b:?}"
            );
        }
    }
}

#[test]
fn a_bascule_vers_le_plan_libre_ne_perd_pas_une_position() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    let mut fenetres = tile_all(&banc);
    let avant = places_of(&banc, &NOMS);
    assert_eq!(instance.activeworkspace()["tiledLayout"], "dwindle");
    assert_eq!(instance.layout_dit(), "dwindle");

    // To the free plan: the same boxes, to the pixel, floating.
    instance.ranger("free");
    wait_for("toutes flottantes", || {
        all_windows(&banc, EtatFenetre::Flottante)
    });
    let apres = places_of(&banc, &NOMS);
    assert_eq!(apres, avant, "une boîte a bougé à la bascule");
    assert_eq!(instance.activeworkspace()["tiledLayout"], "free");
    assert_eq!(instance.layout_dit(), "free");

    // The gestures of the free plan: the active one grows around its
    // opposite corner, and goes against the edge.
    let avant_geste = places_of(&banc, &NOMS);
    instance.ouvre(r#"hl.dsp.window.resize({ relative = true, x = 60, y = 0 })"#);
    let grandie = place_of(&banc, NOMS[3]);
    assert_eq!(grandie[2], avant_geste[3][2] + 60, "d n'a pas grandi");
    instance.ouvre(r#"hl.dsp.window.move({ direction = "left" })"#);
    let poussee = place_of(&banc, NOMS[3]);
    assert!(
        poussee[0] < grandie[0],
        "d n'est pas allée contre le bord gauche : {poussee:?}"
    );

    // Dragged by the mouse: ALT + SHIFT takes it, it follows by the whole
    // of the move, and stays there.
    let avant_c = place_of(&banc, NOMS[2]);
    let (x, y) = (
        f64::from(avant_c[0] + avant_c[2] / 2),
        f64::from(avant_c[1] + avant_c[3] / 2),
    );
    banc.key(56, true); // ALT
    banc.key(42, true); // SHIFT
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    banc.move_mouse(x + 40.0, y - 40.0);
    banc.button(0x110, false);
    banc.key(42, false);
    banc.key(56, false);
    let menee = [avant_c[0] + 40, avant_c[1] - 40, avant_c[2], avant_c[3]];
    wait_for("c a suivi la souris", || place_of(&banc, NOMS[2]) == menee);

    // A close retiles nothing: the others stay where they were.
    let avant_close = places_of(&banc, &NOMS);
    drop(fenetres.pop().unwrap());
    wait_for("d s'est fermée", || banc.state().fenetres.len() == 3);
    for (rang, nom) in NOMS.iter().enumerate() {
        if *nom == NOMS[3] {
            continue;
        }
        assert_eq!(
            place_of(&banc, nom),
            avant_close[rang],
            "{nom} a bougé à la fermeture"
        );
    }

    // Back to dwindle: everyone tiles again, and nothing overlaps.
    instance.ranger("dwindle");
    wait_for("toutes rangées", || {
        all_windows(&banc, EtatFenetre::Rangee)
    });
    assert_eq!(instance.activeworkspace()["tiledLayout"], "dwindle");
    assert_eq!(instance.layout_dit(), "dwindle");
    let rangee = places_of(&banc, &NOMS[..3]);
    assert_eq!(rangee.len(), 3);
    disjointes(&rangee);

    // And again: the plan is found as it was left (DISP-2), the boxes of the
    // tiles have no say any more.
    instance.ranger("free");
    wait_for("toutes flottantes encore", || {
        all_windows(&banc, EtatFenetre::Flottante)
    });
    assert_eq!(
        places_of(&banc, &NOMS[..3]),
        avant_close[..3],
        "le retour a changé les boîtes"
    );
}

/// DISP-2: a layout chosen for one screen changes that screen alone, and
/// each one is found as it was left, by way of all the others.
#[test]
fn a_screen_changes_layout_alone_and_finds_it_again() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    let _fenetres = tile_all(&banc);
    let choisir = |nom: &str| {
        instance.ouvre(&format!(
            r#"kinesis.dsp.workspace.layout({{ name = "{nom}" }})"#
        ));
        let dit = instance.activeworkspace()["tiledLayout"].clone();
        dit.as_str().unwrap().to_owned()
    };
    instance.ouvre(r#"hl.dsp.window.resize({ relative = true, x = -90, y = 40 })"#);
    let dwindle = places_of(&banc, &NOMS);

    assert_eq!(choisir("master"), "master");
    instance.ouvre(r#"hl.dsp.layout("mfact 0.7")"#);
    let master = places_of(&banc, &NOMS);
    assert_ne!(master, dwindle);
    // The layout of all the others has not moved, nor has another screen.
    assert_eq!(instance.layout_dit(), "dwindle");
    instance.ouvre("hl.dsp.focus({ workspace = 2 })");
    assert_eq!(instance.activeworkspace()["tiledLayout"], "dwindle");
    instance.ouvre("hl.dsp.focus({ workspace = 1 })");
    assert_eq!(instance.activeworkspace()["tiledLayout"], "master");

    // All the way around, one after the other.
    for attendu in ["scrolling", "monocle", "free", "dwindle"] {
        assert_eq!(choisir("next"), attendu);
    }
    wait_for("dwindle revient", || places_of(&banc, &NOMS) == dwindle);
    assert_eq!(choisir("master"), "master");
    wait_for("master revient", || places_of(&banc, &NOMS) == master);
    // What the configuration says again.
    assert_eq!(choisir("default"), "dwindle");
    wait_for("dwindle revient encore", || {
        places_of(&banc, &NOMS) == dwindle
    });
    let refus = instance.request(r#"dispatch kinesis.dsp.workspace.layout({ name = "spirale" })"#);
    assert!(refus.contains("spirale"), "{refus}");
}

/// Throws nothing: takes the plane with ALT, leads it, stops, lets go.
fn mener_la_vue(banc: &Banc, (dx, dy): (f64, f64)) {
    let (x, y) = (700.0, 500.0);
    banc.move_mouse(x, y);
    banc.key(56, true); // ALT
    banc.button(0x110, true);
    for pas in 1..=10 {
        let part = f64::from(pas) / 10.0;
        banc.move_mouse(x + dx * part, y + dy * part);
    }
    // A stopped hand gives no momentum.
    std::thread::sleep(Duration::from_millis(120));
    banc.button(0x110, false);
    banc.key(56, false);
}

/// The view has settled there.
fn vue_en(banc: &Banc, (x, y): (f64, f64)) -> bool {
    let camera = banc.state().camera;
    (camera.0 - x).abs() < 1.0 && (camera.1 - y).abs() < 1.0
}

#[test]
fn sur_le_plan_libre_la_vue_reste_ou_on_la_laisse() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    let _a = banc.tile("a");
    let espaces = || {
        let dits: Value = serde_json::from_str(&instance.request("j/workspaces")).unwrap();
        dits.as_array().unwrap().len()
    };

    // With tiles, the view comes back to its screen.
    mener_la_vue(&banc, (-200.0, -90.0));
    wait_for("la vue revenue", || vue_en(&banc, (0.0, 0.0)));

    // On the free plan it stays, to the pixel, and what is open does not
    // move on the plane.
    instance.ranger("free");
    let a = banc.place("a");
    mener_la_vue(&banc, (-200.0, -90.0));
    wait_for("la vue restée", || vue_en(&banc, (200.0, 90.0)));
    assert_eq!(banc.place("a"), a, "a a bougé avec la vue");

    // Far away there is no screen, and none is born from looking.
    for _ in 0..6 {
        mener_la_vue(&banc, (-600.0, -400.0));
    }
    wait_for("la vue au loin", || vue_en(&banc, (3800.0, 2490.0)));
    assert_eq!(espaces(), 1, "regarder ailleurs a créé un espace");

    // A window opens where one looks.
    let _b = banc.tile("b");
    let vue = banc.state().camera;
    assert!(
        vue_en(&banc, (3800.0, 2490.0)),
        "la vue est partie : {vue:?}"
    );
    let b = banc.place("b");
    let largeur = f64::from(instance.moniteur("width"));
    let hauteur = f64::from(instance.moniteur("height"));
    assert!(
        f64::from(b[0]) >= 3800.0 && f64::from(b[0] + b[2]) <= 3800.0 + largeur,
        "b est hors de la vue : {b:?}"
    );
    assert!(
        f64::from(b[1]) >= 2490.0 && f64::from(b[1] + b[3]) <= 2490.0 + hauteur,
        "b est hors de la vue : {b:?}"
    );

    // The keyboard goes back to the first: the view brings it in.
    instance.ouvre(r#"hl.dsp.focus({ window = "class:a" })"#);
    wait_for("a de retour dans la vue", || {
        let (camera, a) = (banc.state().camera, banc.place("a"));
        f64::from(a[0]) >= camera.0 - 1.0
            && f64::from(a[1]) >= camera.1 - 1.0
            && f64::from(a[0] + a[2]) <= camera.0 + largeur + 1.0
            && f64::from(a[1] + a[3]) <= camera.1 + hauteur + 1.0
    });

    // Lost far away, going to the screen one is on leads back to it.
    mener_la_vue(&banc, (-600.0, -400.0));
    mener_la_vue(&banc, (-600.0, -400.0));
    instance.ouvre("hl.dsp.focus({ workspace = 1 })");
    wait_for("la vue revenue à l'espace", || vue_en(&banc, (0.0, 0.0)));

    // The tiles come back, and the view on them.
    instance.ranger("dwindle");
    wait_for("la vue sur les tuiles", || vue_en(&banc, (0.0, 0.0)));
}
