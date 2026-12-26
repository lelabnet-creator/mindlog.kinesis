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
    instance.ranger("libre");
    wait_for("toutes flottantes", || {
        all_windows(&banc, EtatFenetre::Flottante)
    });
    let apres = places_of(&banc, &NOMS);
    assert_eq!(apres, avant, "une boîte a bougé à la bascule");
    assert_eq!(instance.activeworkspace()["tiledLayout"], "libre");
    assert_eq!(instance.layout_dit(), "libre");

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
    banc.move_mouse(x + 40.0, y + 30.0);
    banc.button(0x110, false);
    banc.key(42, false);
    banc.key(56, false);
    let menee = [avant_c[0] + 40, avant_c[1] + 30, avant_c[2], avant_c[3]];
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

    // And again, from the new tiles: the boxes follow once more.
    let avant = places_of(&banc, &NOMS[..3]);
    instance.ranger("libre");
    wait_for("toutes flottantes encore", || {
        all_windows(&banc, EtatFenetre::Flottante)
    });
    assert_eq!(
        places_of(&banc, &NOMS[..3]),
        avant,
        "le retour a changé les boîtes"
    );
}
