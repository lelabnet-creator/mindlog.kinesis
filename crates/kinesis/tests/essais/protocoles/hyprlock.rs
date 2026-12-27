//! The real hyprlock on Kinesis (QUO-7): its buttons answer the mouse. No
//! password is typed: a button lifts the lock, by the signal hyprlock takes.

use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use crate::banc::{Banc, wait_for};

/// Two squares on a blue ground. The left one writes that it was clicked, the
/// right one unlocks.
const VERROU: &str = "
general {
    immediate_render = true
}
animations {
    enabled = false
}
background {
    monitor =
    color = rgba(0, 0, 255, 1.0)
}
shape {
    monitor =
    size = 200, 100
    color = rgba(255, 0, 0, 1.0)
    position = -200, 0
    halign = center
    valign = center
    onclick = echo clic >> CLICS
}
shape {
    monitor =
    size = 200, 100
    color = rgba(0, 255, 0, 1.0)
    position = 200, 0
    halign = center
    valign = center
    onclick = pkill -USR1 -x hyprlock
}
";

const BLEU: [u8; 3] = [0, 0, 255];
const ROUGE: [u8; 3] = [255, 0, 0];
const VERT: [u8; 3] = [0, 255, 0];

struct Verrou(Child);

impl Drop for Verrou {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// hyprlock in a world of its own: it sees no other process, so its button
/// can only unlock itself, and nothing of the accounts is written.
fn launch(banc: &Banc) -> Verrou {
    let dossier = &banc.dossier;
    let reglages = dossier.join("hyprlock.conf");
    let clics = dossier.join("clics");
    std::fs::write(&reglages, VERROU.replace("CLICS", clics.to_str().unwrap())).unwrap();
    let mut commande = Command::new("/usr/bin/bwrap");
    commande
        .args(["--die-with-parent", "--unshare-pid", "--dev-bind", "/", "/"])
        .args(["--proc", "/proc", "--tmpfs", "/run/faillock", "--bind"])
        .args([dossier, dossier])
        .args(["--", "/usr/bin/hyprlock", "-c"])
        .arg(reglages)
        .env("XDG_RUNTIME_DIR", dossier)
        .env("WAYLAND_DISPLAY", "wayland-1")
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .stdout(std::fs::File::create(dossier.join("journal-hyprlock")).unwrap());
    Verrou(commande.spawn().unwrap())
}

#[test]
fn the_buttons_of_hyprlock_answer_the_mouse() {
    if !Path::new("/usr/bin/hyprlock").exists() {
        eprintln!("hyprlock non essayé : le programme est absent");
        return;
    }
    let banc = Banc::sized("1280x800", "");
    let _a = banc.tile("a");
    let _verrou = launch(&banc);
    let couleur = |x: u32, y: u32| {
        let pixel = banc.capture().pixel(x, y);
        [pixel[0], pixel[1], pixel[2]]
    };
    wait_for("hyprlock et ses boutons", || {
        couleur(640, 100) == BLEU && couleur(440, 400) == ROUGE && couleur(840, 400) == VERT
    });
    let clique = |x, y| {
        banc.move_mouse(x, y);
        std::thread::sleep(Duration::from_millis(100));
        banc.button(272, true);
        std::thread::sleep(Duration::from_millis(50));
        banc.button(272, false);
    };
    let clics = banc.dossier.join("clics");
    clique(640.0, 100.0);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!clics.exists(), "un clic à côté a touché le bouton");
    clique(440.0, 400.0);
    wait_for("le bouton répond", || {
        std::fs::read_to_string(&clics).is_ok_and(|dit| dit == "clic\n")
    });
    clique(840.0, 400.0);
    wait_for("le verrou se lève", || couleur(640, 100) != BLEU);
    assert_eq!(banc.active().as_deref(), Some("a"));
}
