//! The test bench: a real Kinesis, windowless, and a real Wayland client.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Taille, confine};
use kinesis_ipc::{Demande, Etat, Fenetre as EtatDeFenetre, Reponse};

/// The size of the view during the tests.
pub const VUE: (i32, i32) = (1280, 800);

/// The `hyprctl` binary of the workspace, built if `cargo test` alone has
/// not built it: it never comes from Hyprland.
pub fn hyprctl_binaire() -> PathBuf {
    let binaire = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/hyprctl");
    if !binaire.exists() {
        let statut = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
            .args(["build", "-p", "hyprctl"])
            .status()
            .unwrap();
        assert!(statut.success(), "hyprctl n'a pas pu être construit");
    }
    binaire
}

static RANG: AtomicU32 = AtomicU32::new(0);

/// A Kinesis launched for one test, stopped and wiped out at the end.
pub struct Banc {
    pub dossier: PathBuf,
    kinesis: Child,
    socket: PathBuf,
    /// The journal of Kinesis: what it said, kept beside it, read by the
    /// essais that judge a line of it (SEC-2).
    journal: PathBuf,
    /// How it was started, to start it again.
    commande: Command,
}

impl Banc {
    pub fn new() -> Self {
        Self::sized(&format!("{}x{}", VUE.0, VUE.1), "")
    }

    /// A bench of this size (`1920x1080@1.5`), with these extra settings
    /// in `space`.
    pub fn sized(taille: &str, espace: &str) -> Self {
        Self::screens(taille, 1, espace)
    }

    /// A bench of this size, with this many screens, and these extra
    /// settings in `space`.
    pub fn screens(taille: &str, ecrans: u32, espace: &str) -> Self {
        Self::with_config_and_screens(
            taille,
            ecrans,
            &include_str!("../../../../kinesis.lua")
                .replace("space = {", &format!("space = {{\n{espace}")),
        )
    }

    /// A bench of this size that serves X11: for the tests of X11 itself.
    pub fn sized_with_x11(taille: &str, espace: &str) -> Self {
        Self::with_x11(
            taille,
            1,
            &include_str!("../../../../kinesis.lua")
                .replace("space = {", &format!("space = {{\n{espace}")),
            true,
        )
    }

    /// A bench of this size, with this configuration and nothing else.
    pub fn with_config(taille: &str, configuration: &str) -> Self {
        Self::with_config_and_screens(taille, 1, configuration)
    }

    /// A bench of this size, with this many screens, this configuration and
    /// nothing else. X11 stays silent: the tests that play it say so.
    pub fn with_config_and_screens(taille: &str, ecrans: u32, configuration: &str) -> Self {
        Self::with_x11(taille, ecrans, configuration, false)
    }

    /// A bench of this size with this configuration, where the opening of
    /// the windows is left on: the one essai that judges the opening itself
    /// (REN-1).
    pub fn with_animations(taille: &str, configuration: &str) -> Self {
        Self::bench(taille, 1, configuration, false, true)
    }

    /// The same, with X11 served or silent.
    pub fn with_x11(taille: &str, ecrans: u32, configuration: &str, x11: bool) -> Self {
        Self::bench(taille, ecrans, configuration, x11, false)
    }

    /// The usual bench, with these arguments, and what `preparer` puts in
    /// its folder and in its environment before it starts.
    pub fn with_environment(
        arguments: &[&str],
        preparer: impl FnOnce(&Path) -> Vec<(String, String)>,
    ) -> Self {
        let configuration = include_str!("../../../../kinesis.lua");
        Self::prepared("1280x800", 1, configuration, false, false, |dossier| {
            (
                arguments.iter().map(|un| (*un).to_owned()).collect(),
                preparer(dossier),
            )
        })
    }

    /// A bench of this size with this configuration and this environment.
    pub fn with_variables(taille: &str, configuration: &str, variables: &[(&str, &str)]) -> Self {
        let variables = variables
            .iter()
            .map(|(nom, valeur)| ((*nom).to_owned(), (*valeur).to_owned()))
            .collect();
        Self::prepared(taille, 1, configuration, false, false, |_| {
            (Vec::new(), variables)
        })
    }

    fn bench(taille: &str, ecrans: u32, configuration: &str, x11: bool, animations: bool) -> Self {
        Self::prepared(taille, ecrans, configuration, x11, animations, |_| {
            Default::default()
        })
    }

    fn prepared(
        taille: &str,
        ecrans: u32,
        configuration: &str,
        x11: bool,
        animations: bool,
        preparer: impl FnOnce(&Path) -> (Vec<String>, Vec<(String, String)>),
    ) -> Self {
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        // Un nom court: les chemins des sockets Unix plafonnent à 107
        // caractères, et le TMPDIR du poste est déjà long.
        let dossier = std::env::temp_dir().join(format!("kb-{}-{rang}", std::process::id()));
        fs::create_dir(&dossier).unwrap();
        fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700)).unwrap();
        // The opening of the windows is told off, once and for all: the
        // essais judge the images of windows that have landed, and the
        // oracle nested in them runs with its animations off as well
        // (REN-1). The one essai that judges the opening itself asks for it
        // to stay on.
        // Sans saut de ligne final: des essais ajoutent une ligne à la fin
        // et comptent sur un fichier qui ne finit pas par une ligne vide.
        // The marks around the windows (VIV-2) have their own essais, which
        // light them again.
        let fin = if animations {
            "\nkinesis.config({ decoration = { highlights = { brackets = false, ripple = false } } })"
        } else {
            "\nhl.config({ animations = { enabled = false } })"
        };
        let configuration = format!("{configuration}{fin}");
        fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
        // The journal of Kinesis is kept in the bench: the essais that judge
        // a line of it read it here, and a failed essai prints it.
        let journal = dossier.join("journal-kinesis");
        let mut commande = Command::new(env!("CARGO_BIN_EXE_kinesis"));
        commande
            .args(["--headless", taille, "--screens", &ecrans.to_string()])
            .env("XDG_RUNTIME_DIR", &dossier)
            .env("KINESIS_CONFIG", dossier.join("kinesis.lua"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stderr(File::create(&journal).unwrap());
        if !x11 {
            commande.env("KINESIS_SANS_X11", "1");
        }
        let (arguments, variables) = preparer(&dossier);
        commande.args(arguments).envs(variables);
        let kinesis = commande.spawn().unwrap();
        let mut banc = Self {
            socket: dossier.join("kinesis-wayland-1.sock"),
            dossier,
            kinesis,
            journal,
            commande,
        };
        banc.wait_for_answer();
        banc
    }

    fn wait_for_answer(&mut self) {
        // On a loaded machine, a program may take seconds to run at all.
        wait_at_most(Duration::from_secs(20), "Kinesis répond", || {
            if let Some(statut) = self.kinesis.try_wait().unwrap() {
                panic!("Kinesis s'est arrêté au démarrage : {statut}");
            }
            kinesis_ipc::request(&self.socket, &Demande::Etat).is_ok()
        });
    }

    /// Kinesis starts again in the same folder: asked to leave, or killed
    /// like by a power cut.
    pub fn restart(&mut self, tue: bool) {
        if tue {
            self.kinesis.kill().unwrap();
        } else {
            self.request(&Demande::Quitter);
        }
        self.kinesis.wait().unwrap();
        self.free_display();
        self.kinesis = self.commande.spawn().unwrap();
        self.wait_for_answer();
    }

    /// Killed, Kinesis leaves the lock of its X display behind. Two benches
    /// that start together would both clear it, and the slower one would
    /// clear the fresh lock of the other: both would hold the same display.
    fn free_display(&self) {
        for numero in 0..33 {
            let verrou = format!("/tmp/.X{numero}-lock");
            let sien = fs::read_to_string(&verrou)
                .is_ok_and(|texte| texte.trim().parse() == Ok(self.kinesis.id()));
            if sien {
                let _ = fs::remove_file(format!("/tmp/.X11-unix/X{numero}"));
                let _ = fs::remove_file(verrou);
            }
        }
    }

    pub fn request(&self, demande: &Demande) -> Reponse {
        kinesis_ipc::request(&self.socket, demande).unwrap()
    }

    /// The pid of the Kinesis of this bench, for the probes that read its
    /// memory.
    pub fn pid(&self) -> u32 {
        self.kinesis.id()
    }

    /// The resident memory of the Kinesis of this bench, in bytes.
    pub fn resident_memory(&self) -> u64 {
        let statut = std::fs::read_to_string(format!("/proc/{}/status", self.pid()))
            .expect("Kinesis vivant");
        statut
            .lines()
            .find(|ligne| ligne.starts_with("VmRSS:"))
            .and_then(|ligne| ligne.split_whitespace().nth(1))
            .and_then(|ko| ko.parse::<u64>().ok())
            .map(|ko| ko * 1024)
            .expect("VmRSS lisible")
    }

    pub fn state(&self) -> Etat {
        match self.request(&Demande::Etat) {
            Reponse::Etat(etat) => etat,
            autre => panic!("état attendu, reçu {autre:?}"),
        }
    }

    /// Opens a window tiled away, which takes the size it is given.
    pub fn tile(&self, nom: &str) -> Fenetre {
        let socket = self.dossier.join("wayland-1");
        let fenetre = Fenetre::open(&socket, nom, Taille::Suivie(400, 300)).unwrap();
        wait_for("la tuile est affichée", || {
            self.state().fenetres.iter().any(|f| f.application == nom)
        });
        fenetre
    }

    /// Plays a shortcut: `Alt`, then these keys.
    pub fn alt(&self, touches: &[u32]) {
        let raccourci = [&[56], touches].concat();
        assert_eq!(self.request(&Demande::Touches(raccourci)), Reponse::Fait);
    }

    /// Presses these keys down in order, then releases them.
    pub fn press_keys(&self, touches: &[u32]) {
        let demande = Demande::Touches(touches.to_vec());
        assert_eq!(self.request(&demande), Reponse::Fait);
    }

    pub fn key(&self, code: u32, enfoncee: bool) {
        let demande = Demande::Touche { code, enfoncee };
        assert_eq!(self.request(&demande), Reponse::Fait);
    }

    /// Moves the mouse to this point of the view.
    pub fn move_mouse(&self, x: f64, y: f64) {
        let demande = Demande::Souris { x, y, bouton: None };
        assert_eq!(self.request(&demande), Reponse::Fait);
    }

    pub fn button(&self, code: u32, enfonce: bool) {
        let demande = Demande::Bouton { code, enfonce };
        assert_eq!(self.request(&demande), Reponse::Fait);
    }

    /// A window's place: position, then size.
    pub fn place(&self, nom: &str) -> [i32; 4] {
        let etat = self.state();
        let fenetre = etat.fenetres.iter().find(|f| f.application == nom);
        let f = fenetre.unwrap_or_else(|| panic!("pas de fenêtre « {nom} »"));
        [f.position.0, f.position.1, f.taille.0, f.taille.1]
    }

    pub fn active(&self) -> Option<String> {
        let fenetres = self.state().fenetres;
        fenetres
            .into_iter()
            .find(|f| f.active)
            .map(|f| f.application)
    }

    /// Opens a floating window of this size and waits for it to show up.
    pub fn window(&self, nom: &str, taille: (i32, i32)) -> Fenetre {
        let fenetre = Fenetre::open(
            &self.dossier.join("wayland-1"),
            nom,
            Taille::Bornee(taille.0, taille.1),
        )
        .unwrap();
        wait_for("la fenêtre est affichée", || {
            self.state()
                .fenetres
                .iter()
                .any(|f| f.application == nom && f.taille == taille)
        });
        fenetre
    }

    /// Captures the view: width, height, RGBA pixels.
    pub fn capture(&self) -> Image {
        let fichier = self.dossier.join("capture.png");
        assert_eq!(
            self.request(&Demande::Capture(fichier.clone())),
            Reponse::Fait
        );
        Image::load(&fichier)
    }

    /// What Kinesis said so far, its journal written in the bench, without
    /// the colors it writes for a terminal: the essais judge the text.
    pub fn journal(&self) -> String {
        let texte = fs::read_to_string(&self.journal).unwrap_or_default();
        let mut net = String::with_capacity(texte.len());
        let mut caracteres = texte.chars().peekable();
        while let Some(c) = caracteres.next() {
            if c == '\x1b' && caracteres.peek() == Some(&'[') {
                // An escape sequence: up to the letter that ends it.
                for suite in caracteres.by_ref() {
                    if suite.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                net.push(c);
            }
        }
        net
    }
}

impl Drop for Banc {
    fn drop(&mut self) {
        let _ = self.kinesis.kill();
        let _ = self.kinesis.wait();
        self.free_display();
        // The essai failed: its judge needs the journal, which is about to
        // be wiped out with the bench.
        if std::thread::panicking() {
            eprintln!(
                "--- journal de Kinesis ({}) ---\n{}",
                self.journal.display(),
                self.journal()
            );
        }
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// A real, confined application, a client of this bench.
pub struct Application<'a> {
    banc: &'a Banc,
    programme: Child,
    journal: PathBuf,
}

impl<'a> Application<'a> {
    /// Nothing if the program or `bwrap` is missing on this machine.
    pub fn launch(banc: &'a Banc, nom: &str, programme: &[&str]) -> Option<Self> {
        let premier = Path::new("/usr/bin").join(programme[0]);
        if !Path::new("/usr/bin/bwrap").exists() || !premier.exists() {
            eprintln!("{nom} non essayé : {} ou bwrap absent", premier.display());
            return None;
        }
        let dossier = banc.dossier.join(nom);
        fs::create_dir(&dossier).unwrap();
        let clients = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/essais/clients");
        for client in fs::read_dir(clients).unwrap() {
            let client = client.unwrap();
            fs::copy(client.path(), dossier.join(client.file_name())).unwrap();
        }
        let journal = dossier.join("journal");
        let sortie = File::create(&journal).unwrap();
        let programme = confine(&banc.dossier.join("wayland-1"), &dossier)
            .args(programme)
            .stdout(sortie.try_clone().unwrap())
            .stderr(sortie)
            .spawn()
            .unwrap();
        Some(Self {
            banc,
            programme,
            journal,
        })
    }

    /// Waits for a window that fills this condition.
    pub fn window(&self, quoi: &str, condition: &dyn Fn(&EtatDeFenetre) -> bool) -> EtatDeFenetre {
        let limite = Instant::now() + Duration::from_secs(20);
        loop {
            let fenetres = self.banc.state().fenetres;
            if let Some(fenetre) = fenetres.iter().find(|f| condition(f)) {
                return fenetre.clone();
            }
            let journal = fs::read_to_string(&self.journal).unwrap_or_default();
            assert!(Instant::now() < limite, "{quoi}\n{fenetres:#?}\n{journal}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Application<'_> {
    fn drop(&mut self) {
        let _ = self.programme.kill();
        let _ = self.programme.wait();
    }
}

/// Waits for a condition to become true, five seconds at most.
pub fn wait_for(quoi: &str, condition: impl FnMut() -> bool) {
    wait_at_most(Duration::from_secs(5), quoi, condition);
}

fn wait_at_most(duree: Duration, quoi: &str, mut condition: impl FnMut() -> bool) {
    let limite = Instant::now() + duree;
    while !condition() {
        assert!(Instant::now() < limite, "trop long : {quoi}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub struct Image {
    pub largeur: u32,
    pub hauteur: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn load(fichier: &Path) -> Self {
        let source = std::io::BufReader::new(File::open(fichier).unwrap());
        let mut lecteur = png::Decoder::new(source).read_info().unwrap();
        let mut pixels = vec![0; lecteur.output_buffer_size().unwrap()];
        let info = lecteur.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        // Other programs leave the alpha out of an opaque image.
        if info.color_type == png::ColorType::Rgb {
            let points = pixels.as_chunks::<3>().0.iter();
            pixels = points.flat_map(|&[r, v, b]| [r, v, b, 255]).collect();
        }
        Self {
            largeur: info.width,
            hauteur: info.height,
            pixels,
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let debut = ((y * self.largeur + x) * 4) as usize;
        self.pixels[debut..debut + 3].try_into().unwrap()
    }

    /// Compares against the reference image `tests/references/<nom>.png`.
    ///
    /// One graphics card does not round like another: we tolerate three
    /// levels per color, and one pixel in a thousand beyond that. To accept a
    /// new image: `KINESIS_ACCEPT=1 cargo test`.
    pub fn compare(&self, nom: &str, capture: &Path) {
        let reference =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/references/{nom}.png"));
        if std::env::var_os("KINESIS_ACCEPT").is_some() {
            fs::copy(capture, &reference).unwrap();
            return;
        }
        let attendue = Self::load(&reference);
        assert_eq!(
            (self.largeur, self.hauteur),
            (attendue.largeur, attendue.hauteur)
        );
        let (obtenus, attendus) = (
            self.pixels.as_chunks::<4>().0,
            attendue.pixels.as_chunks::<4>().0,
        );
        let faux = obtenus
            .iter()
            .zip(attendus)
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 3))
            .count();
        if faux > obtenus.len() / 1000 {
            let ecart = std::env::temp_dir().join(format!("kinesis-{nom}-obtenu.png"));
            fs::copy(capture, &ecart).unwrap();
            panic!(
                "{faux} pixels diffèrent de {nom}.png ; image obtenue : {}",
                ecart.display()
            );
        }
    }
}
