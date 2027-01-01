//! The magnetism of the free plan (DRI-3), played at the mouse: a window
//! dragged near another snaps onto it, the glued pair moves as one, and
//! a pull too far tears it off. No duel here either: Hyprland 0.57.2 has
//! no free layout, the essai is ours, as the one `libre.rs` runs.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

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

    /// Changes the layout of the screen.
    fn ranger(&self, nom: &str) {
        self.ouvre(&format!(r#"hl.dsp.layout({{ name = "{nom}" }})"#));
    }
}

/// One drag of the mouse: grab the window at this point of the view,
/// carry it by this much in one motion, release.
fn tire(banc: &Banc, x: f64, y: f64, dx: f64, dy: f64) {
    banc.key(56, true); // ALT
    banc.key(42, true); // SHIFT
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    banc.move_mouse(x + dx, y + dy);
    banc.button(0x110, false);
    banc.key(42, false);
    banc.key(56, false);
}

/// The same drag to the right, as a hand makes it: a pixel at a time.
fn traine(banc: &Banc, x: f64, y: f64, dx: u32) {
    banc.key(56, true); // ALT
    banc.key(42, true); // SHIFT
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    for pas in 1..=dx {
        banc.move_mouse(x + f64::from(pas), y);
    }
    banc.button(0x110, false);
    banc.key(42, false);
    banc.key(56, false);
}

fn place_of(banc: &Banc, nom: &str) -> [i32; 4] {
    banc.place(nom)
}

/// The places of these windows, or none when one is missing from the
/// state of the moment: the waits poll through the absences, the way the
/// suite runs under load.
fn places_de(banc: &Banc, noms: &[&str]) -> Option<Vec<[i32; 4]>> {
    let etat = banc.state();
    let mut places = Vec::with_capacity(noms.len());
    for nom in noms {
        let fenetre = etat.fenetres.iter().find(|f| f.application == *nom)?;
        places.push([
            fenetre.position.0,
            fenetre.position.1,
            fenetre.taille.0,
            fenetre.taille.1,
        ]);
    }
    Some(places)
}

fn centre(place: [i32; 4]) -> (f64, f64) {
    (
        f64::from(place[0] + place[2] / 2),
        f64::from(place[1] + place[3] / 2),
    )
}

#[test]
fn a_window_dragged_near_another_snaps_and_drags_it() {
    let banc = Banc::new();
    let instance = Instance::from_kinesis(&banc.dossier);
    // Held to the end: a client dropped closes its window.
    let _a = banc.tile("a");
    let _b = banc.tile("b");

    // To the free plan: the tiles keep their boxes, and stand at the gap
    // the layout left between them — glued from the start.
    instance.ranger("free");
    let a = [22, 22, 611, 756];
    let b = [647, 22, 611, 756];
    wait_for("a et b flottantes à leur boîte", || {
        places_de(&banc, &["a", "b"]).as_deref() == Some(&[a, b])
    });

    // Dragging a toward b, sideways too: the glued pair keeps step, to
    // the pixel, and stays glued once the mouse lets go.
    let (x, y) = centre(a);
    tire(&banc, x, y, 30.0, 20.0);
    let a_menee = [52, 42, 611, 756];
    let b_menee = [677, 42, 611, 756];
    wait_for("b a suivi a", || {
        places_de(&banc, &["a", "b"]).as_deref() == Some(&[a_menee, b_menee])
    });

    // Pulled away in one motion: a goes, b stands — the glue has torn.
    let (x, y) = centre(a_menee);
    tire(&banc, x, y, -300.0, 0.0);
    let a_tiree = [-248, 42, 611, 756];
    wait_for("a s'est arrachée", || {
        places_de(&banc, &["a"]).as_deref() == Some(&[a_tiree])
    });
    assert_eq!(place_of(&banc, "b"), b_menee, "b a suivi la déchirure");

    // Bringing a back, so its right edge lands within the capture of the
    // gap: it is caught and set exactly at the gap from b's left edge —
    // the one of two tiles: their borders stand ten pixels apart.
    let (x, y) = centre(a_tiree);
    tire(&banc, x, y, 306.0, 0.0);
    let a_collee = [52, 42, 611, 756];
    wait_for("a s'est aimantée au bord de b", || {
        places_de(&banc, &["a"]).as_deref() == Some(&[a_collee])
    });
    assert_eq!(
        place_of(&banc, "a")[0] + place_of(&banc, "a")[2] + 14,
        place_of(&banc, "b")[0],
        "le bord droit de a n'est pas à l'écart du bord gauche de b"
    );

    // And the fresh glue holds: a carried again, b follows to the pixel.
    let (x, y) = centre(a_collee);
    tire(&banc, x, y, 20.0, 20.0);
    wait_for("b a suivi la fenêtre aimantée", || {
        places_de(&banc, &["a", "b"]).as_deref() == Some(&[[72, 62, 611, 756], [697, 62, 611, 756]])
    });

    // Torn off again, then brought back slowly: caught four pixels ahead
    // of the mouse, it stays there without pushing b.
    let (x, y) = centre([72, 62, 611, 756]);
    tire(&banc, x, y, -300.0, 0.0);
    let (x, y) = centre([-228, 62, 611, 756]);
    traine(&banc, x, y, 296);
    wait_for("a, traînée lentement, s'est aimantée", || {
        places_de(&banc, &["a", "b"]).as_deref() == Some(&[[72, 62, 611, 756], [697, 62, 611, 756]])
    });

    // A command is exact: the glued neighbor stays where it is.
    instance.ouvre(r#"hl.dsp.window.move({ relative = true, x = 3, y = 5 })"#);
    wait_for("a est allée au pixel demandé", || {
        places_de(&banc, &["a", "b"]).as_deref() == Some(&[[75, 67, 611, 756], [697, 62, 611, 756]])
    });

    // Nobody lost along the way.
    assert_eq!(banc.state().fenetres.len(), 2, "une fenêtre s'est perdue");
}
