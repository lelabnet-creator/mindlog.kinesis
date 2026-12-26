//! hyprdesk, unmodified, inside Kinesis: its bar draws itself in the bench,
//! and its list of tests passes whole.
//!
//! The binary comes from the build of the neighboring hyprdesk project
//! (`HYPDESK_BINAIRE` names it; failing that, the test gives up).
//!
//! hyprdesk expects a session environment: the bench lends it its Wayland
//! socket, its request socket and isolated folders (QUA-4). What it is
//! missing — session bus, portals — degrades, said in its journal.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::banc::{Banc, Image, hyprctl_binaire, wait_for};

/// The hyprdesk binary built by the neighboring project.
fn binary() -> Option<PathBuf> {
    let voisin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mindlog.hyprland_desktop");
    let cible = voisin.join("target/debug/hyprdesk");
    cible.exists().then_some(cible)
}

/// A bench with, next to it, an isolated hyprdesk session folder: its
/// minimal hypr configuration, its data.
struct Seance {
    banc: Banc,
    hypr: PathBuf,
    hyprdesk: Option<Child>,
    /// The folder hyprdesk's PATH is made of: our `hyprctl` alone, without
    /// the one of Hyprland.
    bin: PathBuf,
}

impl Seance {
    /// The bench and its isolated session folder, without hyprdesk yet:
    /// the test first captures the bare view, then launches.
    fn open() -> Self {
        let banc = Banc::new();
        // The session folder: hyprdesk will read its hypr configuration
        // there and write its data there, out of the real session.
        let hypr = banc.dossier.join("hypr-config");
        std::fs::create_dir_all(hypr.join("hypr")).unwrap();
        std::fs::write(
            hypr.join("hypr/hyprland.lua"),
            "hl.config({ general = { gaps_in = 4 } })\n",
        )
        .unwrap();
        for dossier in ["hyprdesk", "state/hyprdesk"] {
            std::fs::create_dir_all(banc.dossier.join(dossier)).unwrap();
        }
        let bin = banc.dossier.join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::os::unix::fs::symlink(hyprctl_binaire(), bin.join("hyprctl")).unwrap();
        Self {
            banc,
            hypr,
            hyprdesk: None,
            bin,
        }
    }

    fn start_hyprdesk(&mut self) {
        let Some(binaire) = binary() else {
            return;
        };
        let hypr = self.hypr.clone();
        let bin = self.bin.clone();
        let enfant = Command::new(&binaire)
            .arg("daemon")
            .env("XDG_RUNTIME_DIR", &self.banc.dossier)
            .env("WAYLAND_DISPLAY", "wayland-1")
            .env(
                "HYPRLAND_INSTANCE_SIGNATURE",
                self.instance().file_name().unwrap(),
            )
            .env("XDG_CONFIG_HOME", hypr)
            .env("XDG_DATA_HOME", self.banc.dossier.join("donnees"))
            .env("XDG_STATE_HOME", self.banc.dossier.join("etat"))
            .env("PATH", bin)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("DISPLAY")
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        self.hyprdesk = Some(enfant);
    }

    /// The criterion of IPC-4: in this PATH, the only `hyprctl` is ours, the
    /// one of Hyprland is nowhere.
    fn assert_our_hyprctl_alone_in_the_path(&self) {
        let trouve = Command::new("/usr/bin/which")
            .arg("hyprctl")
            .env("PATH", &self.bin)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&trouve.stdout).trim(),
            self.bin.join("hyprctl").to_string_lossy(),
            "hyprctl dans le PATH de hyprdesk"
        );
    }

    /// The number of layers hyprdesk has mapped, read by `hyprctl layers`.
    fn hyprdesk_layers(&self) -> usize {
        let sortie = self.hyprctl_request("layers");
        sortie.matches("hyprdesk").count()
    }

    /// A request to the request socket of the bench's instance.
    fn hyprctl_request(&self, demande: &str) -> String {
        let mut flux =
            std::os::unix::net::UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        std::io::Read::read_to_string(&mut flux, &mut reponse).unwrap();
        reponse
    }

    /// The folder of the request instance that the bench makes listen.
    fn instance(&self) -> PathBuf {
        let instances = std::fs::read_dir(self.banc.dossier.join("hypr")).unwrap();
        instances
            .filter_map(Result::ok)
            .map(|instance| instance.path())
            .find(|instance| instance.join(".socket.sock").exists())
            .expect("aucune instance de requêtes")
    }
}

impl Drop for Seance {
    fn drop(&mut self) {
        if let Some(hyprdesk) = self.hyprdesk.as_mut() {
            let _ = hyprdesk.kill();
            let _ = hyprdesk.wait();
        }
    }
}

/// hyprdesk's bar draws itself at the top of the bench's view, and stays
/// there: its buffers arrive, over the windows as at Hyprland's. The
/// criterion of IPC-4 holds at the same time: in hyprdesk's PATH, the only
/// `hyprctl` is Kinesis's one, and hyprdesk runs whole with it.
#[test]
fn the_hyprdesk_bar_draws() {
    let Some(_) = binary() else {
        eprintln!("hyprdesk non construit : démonstration non jouée");
        return;
    };
    let mut seance = Seance::open();
    if binary().is_none() {
        return;
    }
    // The top of the view before hyprdesk: the background alone, no bar.
    let bande = |image: &Image| {
        (0..36)
            .step_by(4)
            .flat_map(move |y| {
                (0..1280)
                    .step_by(16)
                    .map(move |x| (x, y, image.pixel(x, y)))
            })
            .collect::<Vec<_>>()
    };
    let avant = bande(&seance.banc.capture());
    seance.start_hyprdesk();
    // In the PATH hyprdesk received, the only hyprctl is ours.
    seance.assert_our_hyprctl_alone_in_the_path();
    let Some(hyprdesk) = seance.hyprdesk.as_mut() else {
        return;
    };
    // hyprdesk alive after its startup.
    let limite = Instant::now() + Duration::from_secs(20);
    while Instant::now() < limite {
        if hyprdesk.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(
        hyprdesk.try_wait().ok().flatten().is_none(),
        "hyprdesk s'est arrêté au démarrage"
    );
    // Its four layers map on Kinesis's screen, at the right place: full
    // screen background, corner, bar of 36 on top, assistant above them.
    wait_for("les couches de hyprdesk mappées", || {
        seance.hyprdesk_layers() == 4
    });
    // Time for its widgets to take their data and draw themselves.
    std::thread::sleep(Duration::from_secs(3));
    let apres = bande(&seance.banc.capture());
    let arrivees = avant.iter().zip(&apres).filter(|(a, b)| a.2 != b.2).count();
    assert!(
        arrivees * 10 >= avant.len(),
        "la barre ne se dessine pas : {arrivees} échantillons changés sur {}",
        avant.len()
    );
    // The bar is rich (theme, menus, clock), not a plain band.
    let teintes = apres
        .iter()
        .map(|(_, _, p)| *p)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        teintes.len() >= 8,
        "la bande du haut est presque unie : {} teintes",
        teintes.len()
    );
    // And it stays there: three seconds closer, the same band holds.
    std::thread::sleep(Duration::from_secs(3));
    let confirme = bande(&seance.banc.capture());
    let tenues = apres
        .iter()
        .zip(&confirme)
        .filter(|(a, b)| a.2 == b.2)
        .count();
    assert!(
        tenues * 10 >= apres.len() * 9,
        "la barre retombe : {tenues} échantillons tenus sur {}",
        apres.len()
    );
}

/// Its list of tests passes whole: hyprdesk's init control, played from its
/// own project.
#[test]
fn its_test_suite_passes() {
    let voisin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mindlog.hyprland_desktop");
    if !voisin.join("tests/init_confine.rs").exists() {
        eprintln!("hyprdesk absent : sa liste d'essais non jouée");
        return;
    }
    let sortie = Command::new("cargo")
        .args(["test", "--test", "init_confine"])
        .current_dir(&voisin)
        // The temp space is the one of the runner: a drive may be mounted or
        // not, the inherited TMPDIR is always right.
        .env("TMPDIR", std::env::temp_dir())
        .output()
        .unwrap();
    assert!(
        sortie.status.success(),
        "{}",
        String::from_utf8_lossy(&sortie.stdout)
    );
}
