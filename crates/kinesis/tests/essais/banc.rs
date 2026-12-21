//! Le banc d'essai : un vrai Kinesis, sans fenêtre, et un vrai client Wayland.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Taille, enfermer};
use kinesis_ipc::{Demande, Etat, Fenetre as EtatDeFenetre, Reponse};

/// La taille de la vue pendant les essais.
pub const VUE: (i32, i32) = (1280, 800);

static RANG: AtomicU32 = AtomicU32::new(0);

/// Un Kinesis lancé pour un essai, arrêté et effacé à la fin.
pub struct Banc {
    pub dossier: PathBuf,
    kinesis: Child,
    socket: PathBuf,
}

impl Banc {
    pub fn new() -> Self {
        Self::regle(&format!("{}x{}", VUE.0, VUE.1), "")
    }

    /// Un banc de cette taille (`1920x1080@1.5`), avec ces réglages en plus
    /// dans `espace`.
    pub fn regle(taille: &str, espace: &str) -> Self {
        Self::avec(
            taille,
            &include_str!("../../../../kinesis.lua")
                .replace("espace = {", &format!("espace = {{\n{espace}")),
        )
    }

    /// Un banc de cette taille, avec cette configuration et rien d'autre.
    pub fn avec(taille: &str, configuration: &str) -> Self {
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let dossier =
            std::env::temp_dir().join(format!("kinesis-banc-{}-{rang}", std::process::id()));
        fs::create_dir(&dossier).unwrap();
        fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
        let kinesis = Command::new(env!("CARGO_BIN_EXE_kinesis"))
            .args(["--sans-fenetre", taille])
            .env("XDG_RUNTIME_DIR", &dossier)
            .env("KINESIS_CONFIG", dossier.join("kinesis.lua"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .spawn()
            .unwrap();
        let mut banc = Self {
            socket: dossier.join("kinesis-wayland-1.sock"),
            dossier,
            kinesis,
        };
        attendre("Kinesis répond", || {
            if let Some(statut) = banc.kinesis.try_wait().unwrap() {
                panic!("Kinesis s'est arrêté au démarrage : {statut}");
            }
            kinesis_ipc::demander(&banc.socket, &Demande::Etat).is_ok()
        });
        banc
    }

    pub fn demander(&self, demande: &Demande) -> Reponse {
        kinesis_ipc::demander(&self.socket, demande).unwrap()
    }

    pub fn etat(&self) -> Etat {
        match self.demander(&Demande::Etat) {
            Reponse::Etat(etat) => etat,
            autre => panic!("état attendu, reçu {autre:?}"),
        }
    }

    /// Ouvre une fenêtre rangée en tuile, qui prend la taille qu'on lui donne.
    pub fn tuile(&self, nom: &str) -> Fenetre {
        let socket = self.dossier.join("wayland-1");
        let fenetre = Fenetre::ouvrir(&socket, nom, Taille::Suivie(400, 300)).unwrap();
        attendre("la tuile est affichée", || {
            self.etat().fenetres.iter().any(|f| f.application == nom)
        });
        fenetre
    }

    /// Joue un raccourci : `Alt`, puis ces touches.
    pub fn alt(&self, touches: &[u32]) {
        let raccourci = [&[56], touches].concat();
        assert_eq!(self.demander(&Demande::Touches(raccourci)), Reponse::Fait);
    }

    /// Enfonce ces touches dans l'ordre, puis les relâche.
    pub fn touches(&self, touches: &[u32]) {
        let demande = Demande::Touches(touches.to_vec());
        assert_eq!(self.demander(&demande), Reponse::Fait);
    }

    pub fn touche(&self, code: u32, enfoncee: bool) {
        let demande = Demande::Touche { code, enfoncee };
        assert_eq!(self.demander(&demande), Reponse::Fait);
    }

    /// Mène la souris à ce point de la vue.
    pub fn souris(&self, x: f64, y: f64) {
        let demande = Demande::Souris { x, y, bouton: None };
        assert_eq!(self.demander(&demande), Reponse::Fait);
    }

    pub fn bouton(&self, code: u32, enfonce: bool) {
        let demande = Demande::Bouton { code, enfonce };
        assert_eq!(self.demander(&demande), Reponse::Fait);
    }

    /// La place d'une fenêtre : position, puis taille.
    pub fn place(&self, nom: &str) -> [i32; 4] {
        let etat = self.etat();
        let fenetre = etat.fenetres.iter().find(|f| f.application == nom);
        let f = fenetre.unwrap_or_else(|| panic!("pas de fenêtre « {nom} »"));
        [f.position.0, f.position.1, f.taille.0, f.taille.1]
    }

    pub fn active(&self) -> Option<String> {
        let fenetres = self.etat().fenetres;
        fenetres
            .into_iter()
            .find(|f| f.active)
            .map(|f| f.application)
    }

    /// Ouvre une fenêtre flottante de cette taille et attend qu'elle soit là.
    pub fn fenetre(&self, nom: &str, taille: (i32, i32)) -> Fenetre {
        let fenetre = Fenetre::ouvrir(
            &self.dossier.join("wayland-1"),
            nom,
            Taille::Bornee(taille.0, taille.1),
        )
        .unwrap();
        attendre("la fenêtre est affichée", || {
            self.etat()
                .fenetres
                .iter()
                .any(|f| f.application == nom && f.taille == taille)
        });
        fenetre
    }

    /// Capture la vue : largeur, hauteur, pixels RGBA.
    pub fn capture(&self) -> Image {
        let fichier = self.dossier.join("capture.png");
        assert_eq!(
            self.demander(&Demande::Capture(fichier.clone())),
            Reponse::Fait
        );
        Image::lire(&fichier)
    }
}

impl Drop for Banc {
    fn drop(&mut self) {
        let _ = self.kinesis.kill();
        let _ = self.kinesis.wait();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Une vraie application, enfermée, cliente de ce banc.
pub struct Application<'a> {
    banc: &'a Banc,
    programme: Child,
    journal: PathBuf,
}

impl<'a> Application<'a> {
    /// Rien si le programme ou `bwrap` manque sur cette machine.
    pub fn lancer(banc: &'a Banc, nom: &str, programme: &[&str]) -> Option<Self> {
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
        let programme = enfermer(&banc.dossier.join("wayland-1"), &dossier)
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

    /// Attend une fenêtre qui remplit cette condition.
    pub fn fenetre(&self, quoi: &str, condition: &dyn Fn(&EtatDeFenetre) -> bool) -> EtatDeFenetre {
        let limite = Instant::now() + Duration::from_secs(20);
        loop {
            let fenetres = self.banc.etat().fenetres;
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

/// Attend qu'une condition devienne vraie, cinq secondes au plus.
pub fn attendre(quoi: &str, mut condition: impl FnMut() -> bool) {
    let limite = Instant::now() + Duration::from_secs(5);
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
    pub fn lire(fichier: &Path) -> Self {
        let source = std::io::BufReader::new(File::open(fichier).unwrap());
        let mut lecteur = png::Decoder::new(source).read_info().unwrap();
        let mut pixels = vec![0; lecteur.output_buffer_size().unwrap()];
        let info = lecteur.next_frame(&mut pixels).unwrap();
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

    /// Compare à l'image de référence `tests/references/<nom>.png`.
    ///
    /// Une carte graphique n'arrondit pas comme une autre : on tolère trois
    /// niveaux par couleur, et un pixel sur mille au-delà. Pour accepter une
    /// nouvelle image : `KINESIS_ACCEPTER=1 cargo test`.
    pub fn comparer(&self, nom: &str, capture: &Path) {
        let reference =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/references/{nom}.png"));
        if std::env::var_os("KINESIS_ACCEPTER").is_some() {
            fs::copy(capture, &reference).unwrap();
            return;
        }
        let attendue = Self::lire(&reference);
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
