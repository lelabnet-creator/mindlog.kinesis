//! A clipboard manager people really use, on Kinesis: `cliphist`, fed by
//! `wl-paste` (QUO-6).

use std::io::Write;
use std::process::{Child, Command, Stdio};

use super::{client_x11, display_of, disponible};
use crate::banc::{Banc, wait_for};

fn command(banc: &Banc, programme: &str) -> Command {
    let mut commande = Command::new(programme);
    commande
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env("WAYLAND_DISPLAY", "wayland-1")
        .env("XDG_CACHE_HOME", banc.dossier.join("cache"))
        .env("XDG_CONFIG_HOME", banc.dossier.join("config"))
        .env_remove("DISPLAY");
    commande
}

/// Runs the program until its end, with this on its input.
fn run(banc: &Banc, programme: &str, arguments: &[&str], entree: &str) -> String {
    let mut enfant = command(banc, programme)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut tuyau = enfant.stdin.take().unwrap();
    tuyau.write_all(entree.as_bytes()).unwrap();
    drop(tuyau);
    let sortie = enfant.wait_with_output().unwrap();
    String::from_utf8(sortie.stdout).unwrap()
}

/// A program that lives as long as the test.
struct Vivant(Child);

impl Drop for Vivant {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn copy(banc: &Banc, texte: &str) -> Vivant {
    let copie = command(banc, "wl-copy")
        .args(["--foreground", "--", texte])
        .spawn();
    Vivant(copie.unwrap())
}

#[test]
fn cliphist_keeps_what_was_copied() {
    let la = |nom| std::path::Path::new("/usr/bin").join(nom).exists();
    if !disponible() || !["wl-copy", "wl-paste", "cliphist"].into_iter().all(la) {
        eprintln!("wl-clipboard ou cliphist absent : gestionnaire non essayé");
        return;
    }
    let banc = Banc::sized_with_x11("1280x800", "");
    let veille = command(&banc, "wl-paste")
        .args(["--watch", "cliphist", "store"])
        .spawn();
    let _veille = Vivant(veille.unwrap());
    let liste = || run(&banc, "cliphist", &["list"], "");
    let lu = || run(&banc, "wl-paste", &["--no-newline"], "");

    // From a Wayland client, then from an X11 window.
    let _premier = copy(&banc, "depuis Wayland");
    wait_for("la première copie gardée", || {
        liste().contains("depuis Wayland")
    });
    let x11 = client_x11::ClientX11::open(display_of(&banc), "X11Essai").unwrap();
    wait_for("la fenêtre X11 a le clavier", || {
        banc.active().as_deref() == Some("X11Essai")
    });
    x11.offre("depuis X11");
    wait_for("la seconde copie gardée", || {
        liste().contains("depuis X11")
    });
    assert_eq!(lu(), "depuis X11");

    // The older one is taken back from the manager, and pasted on both
    // sides.
    let ancienne = liste();
    let ancienne = ancienne.lines().find(|l| l.contains("depuis Wayland"));
    let texte = run(&banc, "cliphist", &["decode"], ancienne.unwrap());
    let _reprise = copy(&banc, &texte);
    wait_for("la copie reprise", || lu() == "depuis Wayland");
    x11.demande_presse();
    wait_for("la copie reprise dans X11", || {
        x11.partage.lock().unwrap().presse == "depuis Wayland"
    });
}
