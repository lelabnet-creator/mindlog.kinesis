//! hyprdesk, unmodified, inside Kinesis: its bar draws itself in the bench,
//! and its list of tests passes whole.
//!
//! The binary comes from the build of the neighboring hyprdesk project
//! (`HYPRDESK_BINAIRE` names another one; failing that, the test gives up).
//!
//! hyprdesk expects a session environment: the bench lends it its Wayland
//! socket, its request socket, isolated folders (QUA-4) and a session bus of
//! its own (QUO-3), which starts no service. The home of the user is hidden
//! from it, and the only application it can launch is ours: a program that
//! looks for its home in `/etc/passwd` would write in the real one.

use std::io::Write as _;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::banc::{Banc, Image, hyprctl_binaire, wait_for};

/// The hyprdesk binary built by the neighboring project.
fn binary() -> Option<PathBuf> {
    if let Some(autre) = std::env::var_os("HYPRDESK_BINAIRE") {
        return Some(autre.into());
    }
    let voisin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mindlog.hyprland_desktop");
    let cible = voisin.join("target/debug/hyprdesk");
    cible.exists().then_some(cible)
}

/// What hyprdesk may call, besides our `hyprctl`: nothing that acts on the
/// machine.
const OUTILS: &[&str] = &["sh", "cat", "ls", "sleep", "fc-list", "notify-send"];

/// The bus of the bench: everyone speaks to everyone, no service starts.
const BUS: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=DOSSIER/bus</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// A bench with, next to it, an isolated hyprdesk session: its minimal hypr
/// configuration, its data, its bus.
struct Seance {
    banc: Banc,
    /// The programs of the session, the bus first: stopped in reverse.
    enfants: Vec<Child>,
    /// The folder hyprdesk's PATH is made of: our `hyprctl` and harmless
    /// tools, without anything of Hyprland.
    bin: PathBuf,
}

impl Seance {
    /// The bench and its isolated session folder, without hyprdesk yet:
    /// the test first captures the bare view, then launches.
    fn open() -> Self {
        let banc = Banc::new();
        for dossier in [
            "config/hypr",
            "config/hyprdesk",
            "maison",
            "donnees",
            "etat",
            "cache",
            "partage/applications",
            "bin",
        ] {
            std::fs::create_dir_all(banc.dossier.join(dossier)).unwrap();
        }
        std::fs::write(
            banc.dossier.join("config/hypr/hyprland.lua"),
            "hl.config({ general = { gaps_in = 4 } })\n",
        )
        .unwrap();
        // The only application of the session says it was launched.
        std::fs::write(
            banc.dossier.join("partage/applications/essai-banc.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=Essai du banc\nExec=/usr/bin/touch {}\n",
                banc.dossier.join("lancee").display()
            ),
        )
        .unwrap();
        // The drivers, the icons and the types: read-only data.
        for partage in ["vulkan", "glvnd", "icons", "fonts", "mime"] {
            let vrai = Path::new("/usr/share").join(partage);
            symlink(vrai, banc.dossier.join("partage").join(partage)).unwrap();
        }
        let bin = banc.dossier.join("bin");
        symlink(hyprctl_binaire(), bin.join("hyprctl")).unwrap();
        for outil in OUTILS {
            symlink(Path::new("/usr/bin").join(outil), bin.join(outil)).unwrap();
        }
        let conf = banc.dossier.join("bus.conf");
        let dossier = banc.dossier.to_string_lossy();
        std::fs::write(&conf, BUS.replace("DOSSIER", &dossier)).unwrap();
        let bus = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", conf.display()))
            .arg("--nofork")
            .spawn()
            .unwrap();
        wait_for("le bus du banc", || banc.dossier.join("bus").exists());
        Self {
            banc,
            enfants: vec![bus],
            bin,
        }
    }

    /// A program of the session: the home of the user hidden, the system bus
    /// absent, the bench alone writable by name.
    fn program(&self, programme: &Path) -> Command {
        self.program_over(programme, &[])
    }

    /// The same, with folders of the machine replaced by ours.
    fn program_over(&self, programme: &Path, remplaces: &[(&str, &Path)]) -> Command {
        let dossier = &self.banc.dossier;
        let depots = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let mut commande = Command::new("/usr/bin/bwrap");
        commande.args(["--die-with-parent", "--dev-bind", "/", "/"]);
        if let Some(maison) = std::env::var_os("HOME") {
            commande.arg("--tmpfs").arg(maison);
        }
        commande.arg("--ro-bind").arg(&depots).arg(&depots);
        commande.arg("--bind").arg(dossier).arg(dossier);
        for (vrai, notre) in remplaces {
            commande.arg("--ro-bind").arg(notre).arg(vrai);
        }
        commande
            .arg("--")
            .arg(programme)
            .env_clear()
            .env("LANG", "fr_FR.UTF-8")
            .env("HOME", dossier.join("maison"))
            .env("PATH", &self.bin)
            .env("XDG_RUNTIME_DIR", dossier)
            .env("WAYLAND_DISPLAY", "wayland-1")
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env(
                "HYPRLAND_INSTANCE_SIGNATURE",
                self.instance().file_name().unwrap(),
            )
            .env("XDG_CONFIG_HOME", dossier.join("config"))
            .env("XDG_DATA_HOME", dossier.join("donnees"))
            .env("XDG_STATE_HOME", dossier.join("etat"))
            .env("XDG_CACHE_HOME", dossier.join("cache"))
            .env("XDG_DATA_DIRS", dossier.join("partage"))
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}", dossier.join("bus").display()),
            )
            .env(
                "DBUS_SYSTEM_BUS_ADDRESS",
                format!("unix:path={}", dossier.join("absent").display()),
            )
            .stdin(Stdio::null());
        commande
    }

    fn start_hyprdesk(&mut self) {
        let Some(binaire) = binary() else {
            return;
        };
        let enfant = self.program(&binaire).arg("daemon").spawn().unwrap();
        self.enfants.push(enfant);
    }

    /// hyprdesk in place, its first-start assistant closed.
    fn with_hyprdesk() -> Self {
        let mut seance = Self::open();
        seance.start_hyprdesk();
        seance.wait_long("l'assistant de hyprdesk", |s| s.layer("hyprdesk-wizard"));
        // Mapped a moment before it listens: Escape again until it leaves.
        seance.wait_long("l'assistant fermé", |s| {
            s.strike(ECHAP);
            std::thread::sleep(Duration::from_millis(300));
            !s.layer("hyprdesk-wizard")
        });
        seance
    }

    /// `hyprdesk <arguments>`, to its end.
    fn hyprdesk(&self, arguments: &[&str]) {
        let sortie = self
            .program(&binary().unwrap())
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            sortie.status.success(),
            "hyprdesk {arguments:?} : {sortie:?}"
        );
    }

    /// hyprdesk's debug build starts and draws slowly on a busy machine.
    fn wait_long(&self, quoi: &str, condition: impl Fn(&Self) -> bool) {
        let limite = Instant::now() + Duration::from_secs(30);
        while !condition(self) {
            assert!(Instant::now() < limite, "trop long : {quoi}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn layer(&self, nom: &str) -> bool {
        self.hyprctl_request("layers").contains(&format!("({nom})"))
    }

    /// A key held as long as a finger does.
    fn strike(&self, code: u32) {
        self.banc.key(code, true);
        std::thread::sleep(Duration::from_millis(50));
        self.banc.key(code, false);
        std::thread::sleep(Duration::from_millis(50));
    }

    fn click(&self, x: f64, y: f64) {
        self.banc.move_mouse(x, y);
        std::thread::sleep(Duration::from_millis(100));
        self.banc.button(272, true);
        std::thread::sleep(Duration::from_millis(50));
        self.banc.button(272, false);
    }

    /// The buttons drawn in the accent of hyprdesk in this frame: the
    /// first and the last, by the middle of their edge pixels.
    fn accent_rows(
        &self,
        x: std::ops::Range<u32>,
        y: std::ops::Range<u32>,
    ) -> Vec<(u32, u32, u32)> {
        let image = self.banc.capture();
        y.filter_map(|y| {
            let mut teints = x.clone().filter(|x| {
                let [r, v, b] = image.pixel(*x, y);
                b > 220 && (130..200).contains(&r) && (120..190).contains(&v)
            });
            let premier = teints.next()?;
            Some((y, premier, teints.next_back().unwrap_or(premier)))
        })
        .collect()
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
        for enfant in self.enfants.iter_mut().rev() {
            let _ = enfant.kill();
            let _ = enfant.wait();
        }
    }
}

/// QUO-17: the diagnosis of hyprdesk on a machine without Hyprland asks for
/// nothing of it. The folders where Hyprland would show are replaced by those
/// of a machine that has Kinesis alone.
#[test]
fn its_diagnosis_asks_nothing_of_hyprland() {
    if !playable() {
        return;
    }
    let seance = Seance::open();
    let dossier = &seance.banc.dossier;
    let portails = dossier.join("portails-systeme");
    let sessions = dossier.join("sessions");
    std::fs::create_dir_all(portails.join("portals")).unwrap();
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        portails.join("kinesis-portals.conf"),
        include_str!("../../../../session/kinesis-portals.conf"),
    )
    .unwrap();
    std::fs::write(
        portails.join("portals/wlr.portal"),
        "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.wlr\nInterfaces=org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.ScreenCast;\n",
    )
    .unwrap();
    std::fs::write(
        sessions.join("kinesis-hyprdesk.desktop"),
        include_str!("../../../../session/kinesis-hyprdesk.desktop"),
    )
    .unwrap();
    let remplaces: &[(&str, &Path)] = &[
        ("/usr/share/xdg-desktop-portal", &portails),
        ("/usr/share/wayland-sessions", &sessions),
    ];
    let jouer = |arguments: &[&str]| {
        let sortie = seance
            .program_over(&binary().unwrap(), remplaces)
            .env("XDG_CURRENT_DESKTOP", "kinesis:hyprdesk")
            .args(arguments)
            .output()
            .unwrap();
        String::from_utf8_lossy(&sortie.stdout).into_owned()
            + &String::from_utf8_lossy(&sortie.stderr)
    };
    let diagnostic = jouer(&["doctor"]);
    println!("{diagnostic}");
    if !diagnostic.contains("Kinesis : fenêtres") {
        eprintln!("hyprdesk d'avant QUO-17 : non joué");
        return;
    }
    let ligne = |quoi: &str| {
        diagnostic
            .lines()
            .find(|ligne| ligne.contains(quoi))
            .unwrap_or_else(|| panic!("« {quoi} » absent :\n{diagnostic}"))
    };
    assert!(ligne("Kinesis : fenêtres").contains('✓'));
    assert!(ligne("sur Kinesis").contains('✓'));
    let restes: Vec<&str> = diagnostic
        .lines()
        // The index of the session the bench runs in, and the name of the
        // option of its installer, ask for nothing.
        .filter(|ligne| !ligne.contains("index d'une autre session"))
        .map(|ligne| (ligne, ligne.replace("full|hyprland", "")))
        .filter(|(_, reste)| reste.to_lowercase().contains("hyprland") || reste.contains("hyprpm"))
        .map(|(ligne, _)| ligne)
        .collect();
    assert!(restes.is_empty(), "Hyprland encore demandé : {restes:#?}");
}

/// The desktop learns from Kinesis which card draws (QUO-17).
#[test]
fn the_card_that_draws_is_said() {
    let banc = Banc::new();
    if !Path::new("/dev/dri/renderD128").exists() {
        eprintln!("aucune carte : non joué");
        return;
    }
    let instances = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
    let carte = instances
        .filter_map(Result::ok)
        .map(|instance| instance.path().join("carte"))
        .find(|carte| carte.exists())
        .expect("la carte n'est pas dite");
    let noeud = std::fs::read_to_string(carte).unwrap();
    assert!(noeud.starts_with("/dev/dri/renderD"), "{noeud}");
    assert!(Path::new(noeud.trim()).exists(), "{noeud}");
}

const ECHAP: u32 = 1;
const ENTREE: u32 = 28;

/// True if hyprdesk is built and its session can be isolated.
fn playable() -> bool {
    let outils = ["bwrap", "dbus-daemon", "notify-send"];
    let pret = binary().is_some()
        && outils
            .iter()
            .all(|outil| Path::new("/usr/bin").join(outil).exists());
    if !pret {
        eprintln!("hyprdesk non construit, ou bwrap, dbus-daemon, notify-send absents : non joué");
    }
    pret
}

/// hyprdesk's bar draws itself at the top of the bench's view, and stays
/// there: its buffers arrive, over the windows as at Hyprland's. The
/// criterion of IPC-4 holds at the same time: in hyprdesk's PATH, the only
/// `hyprctl` is Kinesis's one, and hyprdesk runs whole with it.
#[test]
fn the_hyprdesk_bar_draws() {
    if !playable() {
        return;
    }
    let mut seance = Seance::open();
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
    let hyprdesk = seance.enfants.last_mut().unwrap();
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

/// The launcher, typed into: the search takes the keyboard, and Enter starts
/// the application found.
#[test]
fn its_search_launches_an_application() {
    if !playable() {
        return;
    }
    let seance = Seance::with_hyprdesk();
    // Its first tip takes the keyboard away from the field when it leaves,
    // under Hyprland too (MLG-791): a first search, closed, uses it up.
    seance.hyprdesk(&["search"]);
    seance.wait_long("la recherche", |s| s.layer("hyprdesk-search"));
    std::thread::sleep(Duration::from_millis(800));
    seance.strike(18);
    std::thread::sleep(Duration::from_millis(300));
    // The field, by its magnifier: a click gives it the keyboard back.
    seance.click(560.0, 198.0);
    for code in [31, 31] {
        seance.strike(code);
    }
    std::thread::sleep(Duration::from_millis(500));
    seance.strike(ENTREE);
    let lancee = seance.banc.dossier.join("lancee");
    seance.wait_long("l'application lancée", |_| lancee.exists());
    seance.wait_long("la recherche se ferme", |s| !s.layer("hyprdesk-search"));
}

/// The menus of the bar open on a click, and close on a click elsewhere or
/// on Escape.
#[test]
fn its_bar_menus_open_and_close() {
    if !playable() {
        return;
    }
    let seance = Seance::with_hyprdesk();
    let ouvert = |s: &Seance| s.layer("hyprdesk-catcher");
    seance.click(1258.0, 17.0);
    seance.wait_long("le calendrier", ouvert);
    // Mapped a moment before it listens, like the assistant: again until it
    // leaves.
    seance.wait_long("fermé d'un clic dehors", |s| {
        s.click(400.0, 600.0);
        std::thread::sleep(Duration::from_millis(300));
        !ouvert(s)
    });
    seance.click(82.0, 17.0);
    seance.wait_long("le menu Fenêtres", ouvert);
    seance.wait_long("fermé par Échap", |s| {
        s.strike(ECHAP);
        std::thread::sleep(Duration::from_millis(300));
        !ouvert(s)
    });
}

/// A notification sent over the bus shows, and its button answers the sender.
#[test]
fn its_notifications_answer_a_click() {
    if !playable() {
        return;
    }
    let seance = Seance::with_hyprdesk();
    let mut envoi = seance
        .program(Path::new("/usr/bin/notify-send"))
        .args(["--action=oui=Accepter", "Bonjour", "Depuis le banc"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // First « Refuser | Autoriser », since hyprdesk does not know this
    // sender, and below it the action. Once allowed, the action alone.
    let boutons = |s: &Seance| s.accent_rows(890..1270, 60..380);
    seance.wait_long("la notification", |s| boutons(s).len() > 30);
    std::thread::sleep(Duration::from_millis(500));
    let rangs = boutons(&seance);
    let avant = rangs.len();
    let (y, _, droite) = rangs[8];
    seance.click(f64::from(droite - 8), f64::from(y));
    seance.wait_long("l'expéditeur autorisé", |s| {
        let reste = boutons(s).len();
        reste > 10 && reste + 10 < avant
    });
    std::thread::sleep(Duration::from_millis(500));
    let (y, gauche, _) = boutons(&seance)[8];
    seance.click(f64::from(gauche + 8), f64::from(y));
    let mut reponse = String::new();
    std::io::Read::read_to_string(envoi.stdout.as_mut().unwrap(), &mut reponse).unwrap();
    envoi.wait().unwrap();
    assert_eq!(reponse.trim(), "oui");
}

/// Its settings open over the desktop and close; its bar and another one
/// stack, and a window stands below both.
#[test]
fn its_settings_toggle_and_its_bar_stacks() {
    if !playable() {
        return;
    }
    let seance = Seance::with_hyprdesk();
    let vue = |s: &Seance| {
        let image = s.banc.capture();
        let points = (60..780).step_by(20).flat_map(|y| {
            let image = &image;
            (400..1240).step_by(20).map(move |x| image.pixel(x, y))
        });
        points.collect::<Vec<_>>()
    };
    std::thread::sleep(Duration::from_millis(500));
    let nu = vue(&seance);
    let changes = |s: &Seance| vue(s).iter().zip(&nu).filter(|(a, b)| a != b).count();
    seance.hyprdesk(&["toggle-settings"]);
    seance.wait_long("les réglages", |s| changes(s) * 2 > nu.len());
    seance.hyprdesk(&["toggle-settings"]);
    seance.wait_long("les réglages refermés", |s| changes(s) * 20 < nu.len());

    let socket = seance.banc.dossier.join("wayland-1");
    let autre = super::protocoles::other_bar(&socket, 40);
    let _fenetre = seance.banc.tile("a");
    seance.wait_long("la fenêtre sous les deux barres", |s| {
        s.banc.place("a")[1] >= 76
    });
    let couches = seance.hyprctl_request("layers");
    assert!(couches.contains("1280x36 at 0,0"), "{couches}");
    assert!(couches.contains("1280x40 at 0,36"), "{couches}");
    drop(autre);
    seance.wait_long("la place rendue", |s| s.banc.place("a")[1] < 76);
}

/// Its lock screen reads the password: without the keyboard, the session
/// could not be opened again. The password is never sent: the failures would
/// count on the account of the user.
#[test]
fn its_lock_reads_the_password() {
    if !playable() {
        return;
    }
    let mut seance = Seance::with_hyprdesk();
    let verrou = seance.program(&binary().unwrap()).arg("lock").spawn();
    seance.enfants.push(verrou.unwrap());
    let blancs = |s: &Seance, y: std::ops::Range<u32>| {
        let image = s.banc.capture();
        y.flat_map(|y| (400..880).map(move |x| (x, y)))
            .filter(|(x, y)| image.pixel(*x, *y).iter().all(|c| *c > 215))
            .count()
    };
    // Its clock, then the dots of the password: more than a caret.
    seance.wait_long("l'horloge du verrou", |s| blancs(s, 270..380) > 1000);
    assert!(seance.hyprctl_request("activewindow").contains("Invalid"));
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..8 {
        seance.strike(31);
    }
    seance.wait_long("le mot de passe s'inscrit", |s| blancs(s, 505..555) > 80);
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
