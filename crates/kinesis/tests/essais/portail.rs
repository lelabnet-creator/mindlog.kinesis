//! Screen sharing as an application lives it (QUO-16): the real
//! `xdg-desktop-portal`, its wlr backend, PipeWire, and a reader of the
//! stream, on a bus of their own. Nothing of Hyprland is there.
//!
//! The backend is the one of the machine, or the one named by
//! `KINESIS_PORTAL_WLR`; without it, the tests say so and stand aside.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zbus::connection::Builder;
use zbus::zvariant::{OwnedVariant, Variant};
use zbus::{MessageStream, OwnedFd, OwnedObjectPath, block_on};

use kinesis_banc::SESSION;

use crate::banc::{Banc, Image, wait_for};
use crate::bus::{Connection, Flux, Proxy};

const PORTAIL: &str = "org.freedesktop.portal.Desktop";
const OBJET: &str = "/org/freedesktop/portal/desktop";
const PARTAGE: &str = "org.freedesktop.portal.ScreenCast";

type Options = HashMap<&'static str, Variant<'static>>;
type Appel<'a> = dyn Fn(&Proxy, Options) -> zbus::Result<zbus::Message> + 'a;

/// The blue of the clients of the bench.
const BLEU: [u8; 3] = [32, 96, 160];

const BUS: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=DOSSIER/bus</listen>
  <servicedir>DOSSIER/services</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#;

/// Where the bus and the portals it starts write.
const JOURNAL: &str = "journal-portails";

/// A fault of xdg-desktop-portal-wlr 0.8.4: when its reader pauses and
/// resumes while an image is awaited, it asks for another one without giving
/// the first back, and dies of the protocol error it earned.
const FAUTE: &str = "create_frame sent before the previous frame was destroyed";

/// No device of the machine: the streams of the programs alone.
const WIREPLUMBER: &str = "\
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
  }
}
";

fn backend() -> Option<PathBuf> {
    let nomme = std::env::var_os("KINESIS_PORTAL_WLR").map(PathBuf::from);
    let backend = nomme.unwrap_or_else(|| "/usr/lib/xdg-desktop-portal-wlr".into());
    let outils = [
        "/usr/lib/xdg-desktop-portal",
        "/usr/bin/pipewire",
        "/usr/bin/wireplumber",
        "/usr/bin/dbus-daemon",
        "/usr/bin/gst-launch-1.0",
        "/usr/lib/gstreamer-1.0/libgstpipewire.so",
    ];
    let la = backend.exists() && outils.iter().all(|outil| Path::new(outil).exists());
    if !la {
        eprintln!("portail wlr, PipeWire ou GStreamer absent : partage non joué");
    }
    la.then_some(backend)
}

/// A session with its bus, its portals and PipeWire.
struct Seance {
    banc: Banc,
    enfants: Vec<Child>,
}

impl Seance {
    /// `choix` is what the chooser of the user answers, as the wlr portal
    /// reads it: `Monitor: …`, or `Window: …`.
    fn open(backend: &Path) -> Self {
        let mut bus = None;
        let banc = Banc::with_environment(&["--export-env"], |dossier| {
            for sous in [
                "services",
                "portails",
                "config/wireplumber/wireplumber.conf.d",
            ] {
                std::fs::create_dir_all(dossier.join(sous)).unwrap();
            }
            let ecrire = |nom: &str, texte: &str| std::fs::write(dossier.join(nom), texte).unwrap();
            ecrire(
                "config/wireplumber/wireplumber.conf.d/essai.conf",
                WIREPLUMBER,
            );
            for (nom, programme) in [
                (PORTAIL, Path::new("/usr/lib/xdg-desktop-portal")),
                ("org.freedesktop.impl.portal.desktop.wlr", backend),
                (
                    "org.freedesktop.impl.portal.PermissionStore",
                    Path::new("/usr/lib/xdg-permission-store"),
                ),
            ] {
                ecrire(
                    &format!("services/{nom}.service"),
                    &format!(
                        "[D-BUS Service]\nName={nom}\nExec={}\n",
                        programme.display()
                    ),
                );
            }
            // The file of the session as it is shipped, and the backend
            // described as its package does.
            ecrire(
                "portails/kinesis-portals.conf",
                include_str!("../../../../session/kinesis-portals.conf"),
            );
            ecrire(
                "portails/wlr.portal",
                "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.wlr\nInterfaces=org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.ScreenCast;\n",
            );
            // The user chooses from a list: here, the line this file says.
            std::fs::create_dir_all(dossier.join("config/xdg-desktop-portal-wlr")).unwrap();
            ecrire(
                "config/xdg-desktop-portal-wlr/config",
                &format!(
                    "[screencast]\nchooser_type=dmenu\nchooser_cmd=grep -F -f {} | head -1\n",
                    dossier.join("choix").display()
                ),
            );
            ecrire("choix", "Monitor: ");
            ecrire(
                "bus.conf",
                &BUS.replace("DOSSIER", &dossier.to_string_lossy()),
            );
            let mut commande = Command::new("dbus-daemon");
            commande
                .arg(format!(
                    "--config-file={}",
                    dossier.join("bus.conf").display()
                ))
                .arg("--nofork");
            isolate(&mut commande, dossier);
            // Only what Kinesis tells the bus leads the portals to it.
            commande.env_remove("XDG_CURRENT_DESKTOP");
            // The portals write where the bus does.
            commande.stderr(std::fs::File::create(dossier.join(JOURNAL)).unwrap());
            bus = Some(commande.spawn().unwrap());
            wait_for("le bus du banc", || dossier.join("bus").exists());
            vec![("DBUS_SESSION_BUS_ADDRESS".to_owned(), address(dossier))]
        });
        let mut seance = Self {
            enfants: bus.into_iter().collect(),
            banc,
        };
        for programme in ["pipewire", "wireplumber"] {
            let mut commande = Command::new(programme);
            isolate(&mut commande, &seance.banc.dossier);
            let journal = std::fs::File::create(seance.banc.dossier.join(programme)).unwrap();
            commande
                .stderr(journal.try_clone().unwrap())
                .stdout(journal);
            seance.enfants.push(commande.spawn().unwrap());
            wait_for("PipeWire", || {
                seance.banc.dossier.join("pipewire-0").exists()
            });
        }
        seance
    }

    /// Shares, and waits for an image such as this. The portal that dies of
    /// its own fault is asked again, as the user would; nothing else is
    /// forgiven.
    fn watch(
        &self,
        sorte: u32,
        nom: &str,
        comme: impl Fn(&Image) -> bool,
    ) -> (Application, Lecture, Image) {
        for essai in 0..6 {
            let fautes = self.faults();
            let application = Application::share(self, sorte);
            let lecture = application.read(self, &format!("{nom}-{essai}"));
            let limite = Instant::now() + Duration::from_secs(10);
            while Instant::now() < limite && self.faults() == fautes {
                if let Some(image) = lecture.next(Duration::from_millis(100))
                    && comme(&image)
                {
                    return (application, lecture, image);
                }
            }
            assert!(self.faults() > fautes, "pas d'image du partage « {nom} »");
            eprintln!("le portail wlr est mort de sa faute connue : partage redemandé");
        }
        panic!("le portail wlr meurt à chaque partage");
    }

    fn faults(&self) -> usize {
        let journal = std::fs::read(self.banc.dossier.join(JOURNAL)).unwrap();
        String::from_utf8_lossy(&journal).matches(FAUTE).count()
    }

    /// The next chooser answers with the first line that holds this.
    fn choose(&self, choix: &str) {
        std::fs::write(self.banc.dossier.join("choix"), choix).unwrap();
    }
}

impl Drop for Seance {
    fn drop(&mut self) {
        // The bus last: the portals leave with it.
        for enfant in self.enfants.iter_mut().rev() {
            let _ = enfant.kill();
            let _ = enfant.wait();
        }
    }
}

fn address(dossier: &Path) -> String {
    format!("unix:path={}", dossier.join("bus").display())
}

/// Nothing of the session of the user reaches this program.
fn isolate(commande: &mut Command, dossier: &Path) {
    commande
        .env("XDG_RUNTIME_DIR", dossier)
        .env("DBUS_SESSION_BUS_ADDRESS", address(dossier))
        .env("HOME", dossier)
        .env("XDG_CONFIG_HOME", dossier.join("config"))
        .env("XDG_STATE_HOME", dossier.join("etat"))
        .env("XDG_DATA_HOME", dossier.join("donnees"))
        .env("XDG_DESKTOP_PORTAL_DIR", dossier.join("portails"))
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .env_remove("PIPEWIRE_REMOTE")
        .stdin(Stdio::null());
}

/// An application that shares, as a browser does.
struct Application {
    bus: Connection,
    session: OwnedObjectPath,
    noeud: u32,
    taille: (i32, i32),
}

impl Application {
    /// Asks to share a screen (1) or a window (2), and starts.
    fn share(seance: &Seance, sorte: u32) -> Self {
        let bus =
            block_on(Builder::address(address(&seance.banc.dossier).as_str()).build()).unwrap();
        let application = Self {
            bus: Connection(bus),
            session: OwnedObjectPath::try_from("/").unwrap(),
            noeud: 0,
            taille: (0, 0),
        };
        let mut rendu = application.ask("CreateSession", &|portail, options| {
            let options: HashMap<_, _> = options
                .into_iter()
                .chain([("session_handle_token", Variant::from("essai"))])
                .collect();
            portail.call_method("CreateSession", &(options,))
        });
        let session = String::try_from(rendu.remove("session_handle").unwrap()).unwrap();
        let session = OwnedObjectPath::try_from(session).unwrap();
        application.ask("SelectSources", &|portail, options| {
            let options: HashMap<_, _> = options
                .into_iter()
                .chain([("types", Variant::from(sorte))])
                .collect();
            portail.call_method("SelectSources", &(&session, options))
        });
        let mut rendu = application.ask("Start", &|portail, options| {
            portail.call_method("Start", &(&session, "", options))
        });
        type Flux = Vec<(u32, HashMap<String, OwnedVariant>)>;
        let flux = Flux::try_from(rendu.remove("streams").unwrap()).unwrap();
        let (noeud, details) = &flux[0];
        let taille = details
            .get("size")
            .and_then(|taille| <(i32, i32)>::try_from(taille.clone()).ok());
        Self {
            session,
            noeud: *noeud,
            taille: taille.unwrap_or_default(),
            ..application
        }
    }

    fn portal(&self) -> Proxy {
        Proxy::new(&self.bus, PORTAIL, OBJET, PARTAGE).unwrap()
    }

    /// A request of the portal, to its answer.
    fn ask(&self, quoi: &str, appel: &Appel) -> HashMap<String, OwnedVariant> {
        let regle = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .member("Response")
            .build()
            .unwrap();
        let mut reponses =
            Flux(block_on(MessageStream::for_match_rule(regle, &self.bus.0, None)).unwrap());
        let options = HashMap::from([("handle_token", Variant::from(quoi.to_owned()))]);
        appel(&self.portal(), options).unwrap();
        let reponse = reponses.next().unwrap().unwrap();
        let (code, rendu): (u32, HashMap<String, OwnedVariant>) =
            reponse.body().deserialize().unwrap();
        assert_eq!(code, 0, "{quoi} refusé");
        rendu
    }

    /// Reads the stream, the way every program does: GStreamer writes each
    /// image it gets over the last one.
    fn read(&self, seance: &Seance, nom: &str) -> Lecture {
        let vide: HashMap<&str, Variant<'_>> = HashMap::new();
        let reponse = self
            .portal()
            .call_method("OpenPipeWireRemote", &(&self.session, vide))
            .unwrap();
        let prise: OwnedFd = reponse.body().deserialize().unwrap();
        let prise = std::os::fd::OwnedFd::from(prise);
        rustix::io::fcntl_setfd(&prise, rustix::io::FdFlags::empty()).unwrap();
        let fichier = seance.banc.dossier.join(format!("{nom}-%05d.png"));
        let mut commande = Command::new("gst-launch-1.0");
        isolate(&mut commande, &seance.banc.dossier);
        // In a new home it takes stock of every plugin of the machine: up to
        // twelve seconds beside the other essais. Five are enough.
        let greffons = seance.banc.dossier.join("greffons");
        if std::fs::create_dir(&greffons).is_ok() {
            for nom in [
                "pipewire",
                "coreelements",
                "videoconvertscale",
                "png",
                "multifile",
            ] {
                let greffon = format!("libgst{nom}.so");
                let vrai = Path::new("/usr/lib/gstreamer-1.0").join(&greffon);
                std::os::unix::fs::symlink(vrai, greffons.join(greffon)).unwrap();
            }
        }
        commande.env("GST_PLUGIN_SYSTEM_PATH_1_0", &greffons);
        let mut lecteur = commande
            .args(["-m", "pipewiresrc"])
            .arg(format!("fd={}", prise.as_raw_fd()))
            .arg(format!("path={}", self.noeud))
            .args(["!", "videoconvert", "!", "pngenc", "!", "multifilesink"])
            .arg(format!("location={}", fichier.display()))
            .arg("post-messages=true")
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(seance.banc.dossier.join(nom)).unwrap())
            .spawn()
            .unwrap();
        let dites = BufReader::new(lecteur.stdout.take().unwrap());
        let (envoi, images) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for ligne in dites.lines().map_while(Result::ok) {
                let debut = ligne.split("filename=(string)").nth(1);
                if let Some(image) = debut.and_then(|suite| suite.split(',').next()) {
                    let _ = envoi.send(PathBuf::from(image.trim_matches('"')));
                }
            }
        });
        Lecture { lecteur, images }
    }

    /// Stops sharing.
    fn close(&self) {
        let session = Proxy::new(
            &self.bus,
            PORTAIL,
            self.session.clone(),
            "org.freedesktop.portal.Session",
        )
        .unwrap();
        session.call_method("Close", &()).unwrap();
    }
}

struct Lecture {
    lecteur: Child,
    images: std::sync::mpsc::Receiver<PathBuf>,
}

impl Lecture {
    /// The next image, if one comes in time.
    fn next(&self, duree: Duration) -> Option<Image> {
        let fichier = self.images.recv_timeout(duree).ok()?;
        Some(Image::load(&fichier))
    }

    /// Waits for an image such as this.
    fn wait(&self, quoi: &str, comme: impl Fn(&Image) -> bool) -> Image {
        let limite = Instant::now() + Duration::from_secs(10);
        while Instant::now() < limite {
            if let Some(image) = self.next(Duration::from_millis(100))
                && comme(&image)
            {
                return image;
            }
        }
        panic!("pas d'image : {quoi}");
    }

    /// How many images come during this time.
    fn count(&self, duree: Duration) -> usize {
        let limite = Instant::now() + duree;
        std::iter::from_fn(|| {
            let reste = limite.checked_duration_since(Instant::now())?;
            self.images.recv_timeout(reste).ok()
        })
        .count()
    }
}

impl Drop for Lecture {
    fn drop(&mut self) {
        let _ = self.lecteur.kill();
        let _ = self.lecteur.wait();
    }
}

fn size_of(image: &Image) -> (u32, u32) {
    (image.largeur, image.hauteur)
}

/// A screen is shared: its image comes, follows what happens on it, costs
/// next to nothing when nothing happens, and stops when asked.
#[test]
fn an_application_shares_a_screen() {
    let Some(backend) = backend() else { return };
    let seance = Seance::open(&backend);
    let a = seance.banc.window("a", (400, 300));
    let [x, y, ..] = seance.banc.place("a");
    let coin = (x as u32 + 20, y as u32 + 20);
    let (application, lecture, image) =
        seance.watch(1, "ecran", |image| image.pixel(coin.0, coin.1) == BLEU);
    assert_eq!(application.taille, (1280, 800));
    assert_eq!(size_of(&image), (1280, 800));
    std::thread::sleep(Duration::from_millis(500));
    lecture.count(Duration::from_millis(200));
    let images = lecture.count(Duration::from_secs(1));
    assert!(images <= 2, "{images} images d'un écran immobile");
    // The window leaves the screen: those who watch see it leave.
    drop(a);
    lecture.wait("la fenêtre partie", |image| {
        image.pixel(coin.0, coin.1) != BLEU
    });
    application.close();
    drop(lecture);
    // Sharing again works: nothing was left behind.
    let (encore, ..) = seance.watch(1, "encore", |image| size_of(image) == (1280, 800));
    encore.close();
    assert!(seance.banc.state().images > 0);
}

/// A window is shared: itself alone, at its size, and the share ends with it.
#[test]
fn an_application_shares_a_window() {
    let Some(backend) = backend() else { return };
    let seance = Seance::open(&backend);
    let a = seance.banc.window("a", (400, 300));
    seance.choose("Window: a ");
    let (_application, mut lecture, seule) =
        seance.watch(2, "fenetre", |image| image.pixel(20, 20) == BLEU);
    assert_eq!(size_of(&seule), (400, 300));
    // Covered, it still shows itself alone: the images sent from now on are
    // those of before.
    let b = seance.banc.window("b", (200, 150));
    std::thread::sleep(Duration::from_millis(300));
    lecture.count(Duration::from_millis(100));
    let couverte = lecture.wait("la fenêtre couverte", |_| true);
    assert!(couverte.pixels == seule.pixels, "ce qui la couvre se voit");
    // It closes: the stream ends, and its reader with it.
    drop(a);
    wait_for("la fin du flux", || {
        lecture.lecteur.try_wait().unwrap().is_some()
    });
    wait_for("le compositeur vivant", || {
        seance.banc.state().fenetres.len() == 1
    });
    drop(b);
}

/// A real program of the desk, confined, that finds the bus, the screen and
/// PipeWire of this session and nothing of the user's.
struct Programme(Child);

impl Programme {
    fn launch(seance: &Seance, bwrap: &[&str], programme: &[&str]) -> Self {
        let dossier = &seance.banc.dossier;
        let journal = std::fs::File::create(dossier.join("journal-programme")).unwrap();
        let programme = kinesis_banc::confine(&dossier.join("wayland-1"), dossier)
            .args(["--setenv", "DBUS_SESSION_BUS_ADDRESS"])
            .arg(format!("unix:path={SESSION}/bus"))
            .args(["--setenv", "XDG_CURRENT_DESKTOP", "kinesis"])
            .args(["--setenv", "XDG_SESSION_TYPE", "wayland"])
            .args(bwrap)
            .args(programme)
            .stdout(journal.try_clone().unwrap())
            .stderr(journal)
            .spawn()
            .unwrap();
        Self(programme)
    }
}

impl Drop for Programme {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits for this window title, as long as a big program needs.
fn wait_title(seance: &Seance, quoi: &str, comme: impl Fn(&str) -> bool) -> String {
    let limite = Instant::now() + Duration::from_secs(25);
    loop {
        let titres: Vec<_> = seance
            .banc
            .state()
            .fenetres
            .into_iter()
            .map(|f| f.titre)
            .collect();
        if let Some(titre) = titres.iter().find(|titre| comme(titre)) {
            return titre.clone();
        }
        if Instant::now() > limite {
            let lire = |nom| {
                let octets = std::fs::read(seance.banc.dossier.join(nom)).unwrap_or_default();
                String::from_utf8_lossy(&octets).into_owned()
            };
            panic!(
                "{quoi} : {titres:?}\n{}\n{}",
                lire("journal-programme"),
                lire(JOURNAL)
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Firefox shares a screen, then a window, and stops cleanly each time.
#[test]
fn firefox_shares_a_screen_then_a_window() {
    let Some(backend) = backend() else { return };
    if !Path::new("/usr/bin/firefox").exists() {
        eprintln!("firefox absent : partage non joué");
        return;
    }
    let seance = Seance::open(&backend);
    let page = include_str!("clients/partage.html");
    std::fs::write(seance.banc.dossier.join("partage.html"), page).unwrap();
    let profil = seance.banc.dossier.join("profil");
    std::fs::create_dir(&profil).unwrap();
    std::fs::write(
        profil.join("user.js"),
        r#"user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.preonboarding.enabled", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("termsofuse.bypassNotification", true);
user_pref("security.notification_enable_delay", 0);
"#,
    )
    .unwrap();
    let _firefox = Programme::launch(
        &seance,
        &[],
        &[
            "firefox",
            "--no-remote",
            "--profile",
            &format!("{SESSION}/profil"),
            &format!("file://{SESSION}/partage.html"),
        ],
    );
    wait_title(&seance, "la page", |titre| titre.contains("partage prêt"));
    // Small, in the middle: the question of Firefox stays in sight.
    let a = seance.banc.window("a", (200, 150));
    let cliquer = |x: f64, y: f64| {
        seance.banc.move_mouse(x, y);
        std::thread::sleep(Duration::from_millis(100));
        seance.banc.button(272, true);
        seance.banc.button(272, false);
    };
    let partager = |choix: &str, taille: &str| {
        seance.choose(choix);
        let debut = format!("partage {taille} ");
        for _ in 0..6 {
            let fautes = seance.faults();
            // The page, then « Allow », as soon as it takes the click.
            cliquer(100.0, 700.0);
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(500));
                let titres = seance.banc.state().fenetres;
                if let Some(page) = titres.iter().find(|f| f.titre.contains(&debut)) {
                    return page.titre.clone();
                }
                if seance.faults() > fautes {
                    break;
                }
                if titres.iter().any(|f| f.titre.contains("partage prêt")) {
                    cliquer(703.0, 237.0);
                }
            }
            if seance.faults() == fautes {
                break;
            }
            eprintln!("le portail wlr est mort de sa faute connue : partage redemandé");
            cliquer(149.0, 86.0);
            wait_title(&seance, "la page", |titre| titre.contains("partage prêt"));
        }
        // Says all there is to say.
        wait_title(&seance, choix, |titre| titre.contains(&debut))
    };
    let ecran = partager("Monitor: ", "1280x800");
    eprintln!("{ecran}");
    cliquer(100.0, 700.0);
    wait_title(&seance, "l'arrêt", |titre| {
        titre.contains("partage arrêté")
    });
    // A page shows one share: this one starts again.
    cliquer(149.0, 86.0);
    wait_title(&seance, "la page", |titre| titre.contains("partage prêt"));
    let fenetre = partager("Window: a ", "200x150");
    eprintln!("{fenetre}");
    // The title says the color of a point: that of the window.
    let couleur = fenetre.split(' ').nth(2).unwrap();
    let couleur: Vec<i32> = couleur.split(',').map(|un| un.parse().unwrap()).collect();
    for (recue, vraie) in couleur.iter().zip(BLEU) {
        assert!(
            (recue - i32::from(vraie)).abs() <= 8,
            "couleur : {couleur:?}"
        );
    }
    // The window closes: the page is told.
    drop(a);
    wait_title(&seance, "la fin", |titre| titre.contains("partage fini"));
}

/// The scenes of OBS: a source that shares, over the whole image.
fn scene_obs(source: &str) -> String {
    format!(
        r#"{{"current_scene":"S","current_program_scene":"S","name":"partage",
"scene_order":[{{"name":"S"}}],"sources":[
{{"id":"{source}","versioned_id":"{source}","name":"P","uuid":"11111111-1111-4111-8111-111111111111","settings":{{"ShowCursor":false}},"enabled":true}},
{{"id":"scene","versioned_id":"scene","name":"S","uuid":"22222222-2222-4222-8222-222222222222","enabled":true,"settings":{{"id_counter":1,"custom_size":false,"items":[
{{"name":"P","source_uuid":"11111111-1111-4111-8111-111111111111","id":1,"visible":true,"pos":{{"x":0.0,"y":0.0}},"scale":{{"x":1.0,"y":1.0}},"align":5}}]}}}}]}}"#
    )
}

/// OBS records a screen, then a window.
#[test]
fn obs_records_a_screen_then_a_window() {
    let Some(backend) = backend() else { return };
    // An OBS that is not installed may lie in a folder of its own.
    let racine = std::env::var("KINESIS_OBS").ok();
    let sur_usr = racine.map(|racine| format!("{racine}/usr"));
    let bwrap: Vec<&str> = match &sur_usr {
        Some(usr) => vec![
            "--overlay-src",
            "/usr",
            "--overlay-src",
            usr,
            "--ro-overlay",
            "/usr",
        ],
        None if Path::new("/usr/bin/obs").exists() => vec![],
        None => {
            eprintln!("OBS absent : partage non joué");
            return;
        }
    };
    for (choix, taille) in [("Monitor: ", (1280, 800)), ("Window: a ", (400, 300))] {
        let seance = Seance::open(&backend);
        let a = seance.banc.window("a", (400, 300));
        let [x, y, ..] = seance.banc.place("a");
        // Where the window stands in the image that is recorded.
        let coin = if taille.0 == 400 {
            (20, 20)
        } else {
            (x as u32 + 20, y as u32 + 20)
        };
        seance.choose(choix);
        let dossier = &seance.banc.dossier;
        let config = dossier.join("obs/obs-studio");
        for sous in ["basic/profiles/partage", "basic/scenes"] {
            std::fs::create_dir_all(config.join(sous)).unwrap();
        }
        let premier = "[General]\nFirstRun=true\nInfoIncrement=999\nLastVersion=553648131\nEnableAutoUpdates=false\n";
        for nom in ["global.ini", "user.ini"] {
            std::fs::write(config.join(nom), premier).unwrap();
        }
        std::fs::write(
            config.join("basic/profiles/partage/basic.ini"),
            format!(
                "[General]\nName=partage\n[Output]\nMode=Simple\n[SimpleOutput]\nFilePath={SESSION}\nRecFormat2=mkv\nRecQuality=Small\nRecEncoder=x264\n[Video]\nBaseCX=1280\nBaseCY=800\nOutputCX=1280\nOutputCY=800\nFPSCommon=30\n"
            ),
        )
        .unwrap();
        let scenes = config.join("basic/scenes/partage.json");
        std::fs::write(scenes, scene_obs("pipewire-screen-capture-source")).unwrap();
        let mut arguments = bwrap.clone();
        let config = format!("{SESSION}/obs");
        arguments.extend(["--setenv", "XDG_CONFIG_HOME", &config]);
        arguments.extend(["--setenv", "QT_QPA_PLATFORM", "wayland"]);
        let programme = [
            "obs",
            "--multi",
            "--disable-shutdown-check",
            "--profile",
            "partage",
            "--collection",
            "partage",
            "--startrecording",
        ];
        let mut essais = 0;
        let image = loop {
            let fautes = seance.faults();
            let obs = Programme::launch(&seance, &arguments, &programme);
            let journal = || {
                let octets = std::fs::read(dossier.join("journal-programme")).unwrap();
                String::from_utf8_lossy(&octets).into_owned()
            };
            let limite = Instant::now() + Duration::from_secs(25);
            while !journal().contains(r#"state: "streaming""#) && seance.faults() == fautes {
                assert!(Instant::now() < limite, "OBS ne partage pas\n{}", journal());
                std::thread::sleep(Duration::from_millis(100));
            }
            // The video reaches the disk by blocks of a few seconds.
            let limite = Instant::now() + Duration::from_secs(20);
            let vue = loop {
                std::thread::sleep(Duration::from_millis(500));
                let vue = last_image(dossier);
                let bonne = vue.as_ref().is_some_and(|vue| {
                    size_of(vue) == (1280, 800) && vue.pixel(coin.0, coin.1) != [0, 0, 0]
                });
                if bonne || seance.faults() > fautes || Instant::now() > limite {
                    break vue;
                }
            };
            drop(obs);
            if seance.faults() == fautes {
                break vue.expect("aucune image dans la vidéo d'OBS");
            }
            essais += 1;
            assert!(essais < 6, "le portail wlr meurt à chaque partage");
            eprintln!("le portail wlr est mort de sa faute connue : partage redemandé");
        };
        assert_eq!(size_of(&image), (1280, 800));
        let proche = |point: (u32, u32), voulue: [u8; 3]| {
            let vue = image.pixel(point.0, point.1);
            let ecarts = vue.iter().zip(voulue).map(|(a, b)| a.abs_diff(b));
            assert!(ecarts.max() <= Some(10), "{choix} : {vue:?} en {point:?}");
        };
        proche(coin, BLEU);
        if taille.0 == 400 {
            // The window alone: nothing of the screen around it.
            proche((420, 320), [0, 0, 0]);
        }
        drop(a);
    }
}

/// The last image of the last video of this folder, once it holds one.
fn last_image(dossier: &Path) -> Option<Image> {
    let video = std::fs::read_dir(dossier)
        .unwrap()
        .map(|fichier| fichier.unwrap().path())
        .filter(|fichier| fichier.extension().is_some_and(|genre| genre == "mkv"))
        .max_by_key(|fichier| fichier.metadata().unwrap().modified().unwrap())?;
    let image = dossier.join("derniere.png");
    let _ = std::fs::remove_file(&image);
    Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&video)
        .args(["-update", "1"])
        .arg(&image)
        .output()
        .unwrap();
    image.exists().then(|| Image::load(&image))
}

/// The tools that need no portal: a region with `grim`, and the recording of
/// a screen, then of a region, where nothing moves.
#[test]
fn grim_and_wf_recorder_take_a_region() {
    let la = |outil: &str| Path::new("/usr/bin").join(outil).exists();
    if !(la("grim") && la("wf-recorder") && la("ffmpeg") && la("bwrap")) {
        eprintln!("grim, wf-recorder, ffmpeg ou bwrap absent : capture non jouée");
        return;
    }
    let banc = Banc::new();
    let a = banc.window("a", (400, 300));
    let [x, y, ..] = banc.place("a");
    let zone = format!("{},{} 200x100", x + 10, y + 10);
    let lancer = |programme: &[&str]| {
        kinesis_banc::confine(&banc.dossier.join("wayland-1"), &banc.dossier)
            .args(programme)
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(banc.dossier.join("journal-programme")).unwrap())
            .spawn()
            .unwrap()
    };
    let photo = format!("{SESSION}/zone.png");
    assert!(
        lancer(&["grim", "-g", &zone, &photo])
            .wait()
            .unwrap()
            .success()
    );
    let image = Image::load(&banc.dossier.join("zone.png"));
    assert_eq!(size_of(&image), (200, 100));
    assert_eq!(image.pixel(100, 50), BLEU);
    for (nom, arguments, taille) in [
        ("ecran.mkv", vec![], (1280, 800)),
        ("zone.mkv", vec!["-g", zone.as_str()], (200, 100)),
    ] {
        let video = format!("{SESSION}/{nom}");
        // `timeout` ends it as Ctrl+C does, and the video is closed.
        let mut commande = vec![
            "timeout",
            "-s",
            "INT",
            "1.5",
            "wf-recorder",
            "-c",
            "libx264",
        ];
        commande.extend(["-f", &video]);
        commande.extend(arguments);
        let mut filme = lancer(&commande);
        std::thread::sleep(Duration::from_secs(2));
        // On a still screen it waits for one more image before it leaves:
        // something has to move, as the mouse of the user does.
        let b = banc.window(nom, (60, 40));
        wait_for("la fin de wf-recorder", || {
            filme.try_wait().unwrap().is_some()
        });
        drop(b);
        let image = last_image(&banc.dossier).expect("aucune image filmée");
        assert_eq!(size_of(&image), taille, "{nom}");
        let point = if taille.0 == 200 {
            (20, 20)
        } else {
            (x as u32 + 20, y as u32 + 20)
        };
        let vue = image.pixel(point.0, point.1);
        assert!(
            vue.iter().zip(BLEU).all(|(a, b)| a.abs_diff(b) <= 10),
            "{nom} : {vue:?}"
        );
    }
    drop(a);
}
