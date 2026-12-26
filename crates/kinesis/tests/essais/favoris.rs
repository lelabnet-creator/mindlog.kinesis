//! The favorites of place (DRI-4), played in Kinesis itself: a name keeps
//! what one looks at, and gives it back. The rest of the desktop sees a
//! named workspace. No duel: Hyprland has no such thing.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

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
}

/// The active workspace, as `hyprctl` says it: its number, its name.
fn ici(instance: &Instance) -> (i64, String) {
    let dit: Value = serde_json::from_str(&instance.request("j/activeworkspace")).unwrap();
    (
        dit["id"].as_i64().unwrap(),
        dit["name"].as_str().unwrap().to_owned(),
    )
}

fn places(banc: &Banc, noms: &[&str]) -> Vec<[i32; 4]> {
    noms.iter().map(|nom| banc.place(nom)).collect()
}

const NOMS: [&str; 3] = ["a", "b", "c"];

#[test]
fn a_favorite_gives_its_whole_view_back() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    let _fenetres: Vec<_> = NOMS.iter().map(|nom| banc.tile(nom)).collect();
    // A view of one's own: a tile resized, a window afloat, the lens open.
    instance.ouvre("hl.dsp.window.float()");
    instance.ouvre("hl.dsp.window.move({ relative = true, x = -70, y = 40 })");
    instance.ouvre(r#"hl.dsp.focus({ window = "class:a" })"#);
    instance.ouvre("hl.dsp.window.resize({ relative = true, x = 80, y = 0 })");
    instance.ouvre("kinesis.dsp.zoom_in()");
    let avant = places(&banc, &NOMS);
    let zoom = banc.state().zoom;
    assert!(zoom > 1.0);

    instance.ouvre(r#"kinesis.dsp.bookmark.save("atelier")"#);
    // Exported as a workspace: its name is the one of the screen.
    assert_eq!(ici(&instance), (1, "atelier".to_owned()));
    assert!(instance.request("workspaces").contains("(atelier)"));

    // All of it undone: windows gone elsewhere, moved, the lens closed.
    instance.ouvre("kinesis.dsp.zoom_out()");
    instance.ouvre(r#"hl.dsp.window.move({ workspace = 4, follow = false })"#);
    instance.ouvre(r#"hl.dsp.focus({ window = "class:c" })"#);
    instance.ouvre("hl.dsp.window.move({ relative = true, x = 200, y = 100 })");
    instance.ouvre("hl.dsp.focus({ workspace = 4 })");
    assert_eq!(ici(&instance).0, 4);
    assert_eq!(banc.state().zoom, 1.0);

    instance.ouvre(r#"kinesis.dsp.bookmark.go("atelier")"#);
    assert_eq!(ici(&instance), (1, "atelier".to_owned()));
    wait_for("la vue est rendue", || places(&banc, &NOMS) == avant);
    assert_eq!(banc.active().as_deref(), Some("a"));
    assert_eq!(banc.state().zoom, zoom);

    // And as any named workspace, it is gone to by its name.
    instance.ouvre("hl.dsp.focus({ workspace = 4 })");
    instance.ouvre(r#"hl.dsp.focus({ workspace = "name:atelier" })"#);
    assert_eq!(ici(&instance).0, 1);
}

#[test]
fn a_favorite_follows_its_name_or_says_why_not() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    let _a = banc.tile("a");
    let refuse = |quoi: &str| {
        let dit = instance.request(&format!("dispatch {quoi}"));
        assert_ne!(dit, "ok", "{quoi}");
    };
    refuse(r#"kinesis.dsp.bookmark.go("nulle part")"#);
    // A name that reads as something else could never be gone to.
    refuse(r#"kinesis.dsp.bookmark.save("3")"#);
    refuse(r#"kinesis.dsp.bookmark.save("previous")"#);

    instance.ouvre(r#"kinesis.dsp.bookmark.save("un")"#);
    instance.ouvre("hl.dsp.focus({ workspace = 2 })");
    instance.ouvre(r#"hl.dsp.workspace.rename({ workspace = 2, name = "pris" })"#);
    instance.ouvre("hl.dsp.focus({ workspace = 1 })");
    refuse(r#"kinesis.dsp.bookmark.save("pris")"#);

    // The workspace takes another name, then another number.
    instance.ouvre(r#"hl.dsp.workspace.rename({ workspace = 1, name = "deux" })"#);
    refuse(r#"kinesis.dsp.bookmark.go("un")"#);
    instance.ouvre("hl.dsp.workspace.change_id({ workspace = 1, id = 7 })");
    instance.ouvre("hl.dsp.focus({ workspace = 2 })");
    instance.ouvre(r#"kinesis.dsp.bookmark.go("deux")"#);
    assert_eq!(ici(&instance), (7, "deux".to_owned()));

    instance.ouvre(r#"kinesis.dsp.bookmark.forget("deux")"#);
    assert_eq!(ici(&instance), (7, "7".to_owned()));
    refuse(r#"kinesis.dsp.bookmark.go("deux")"#);
}
