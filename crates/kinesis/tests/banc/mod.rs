//! Le banc d'essai : un vrai Kinesis, sans fenêtre, et un vrai client Wayland.

use std::fs::{self, File};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kinesis_ipc::{Demande, Etat, Reponse};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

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
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let dossier =
            std::env::temp_dir().join(format!("kinesis-banc-{}-{rang}", std::process::id()));
        fs::create_dir(&dossier).unwrap();
        fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            dossier.join("reglages.toml"),
            include_str!("../../../../reglages.toml"),
        )
        .unwrap();
        let kinesis = Command::new(env!("CARGO_BIN_EXE_kinesis"))
            .args(["--sans-fenetre", &format!("{}x{}", VUE.0, VUE.1)])
            .env("XDG_RUNTIME_DIR", &dossier)
            .env("KINESIS_REGLAGES", dossier.join("reglages.toml"))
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

    /// Ouvre une fenêtre d'essai et attend qu'elle soit placée.
    pub fn fenetre(&self, nom: &str, taille: (i32, i32)) -> Fenetre {
        let fenetre = Fenetre::new(&self.dossier, nom, taille);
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
    fn lire(fichier: &Path) -> Self {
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

/// Une fenêtre d'essai : un aplat bordé, de la taille voulue.
pub struct Fenetre {
    _connexion: Connection,
    _file: EventQueue<Client>,
}

#[derive(Default)]
struct Client {
    configuree: bool,
}

impl Fenetre {
    fn new(dossier: &Path, nom: &str, (largeur, hauteur): (i32, i32)) -> Self {
        let flux = UnixStream::connect(dossier.join("wayland-1")).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, mut file) = registry_queue_init::<Client>(&connexion).unwrap();
        let poignee = file.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ()).unwrap();
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ()).unwrap();
        let base: xdg_wm_base::XdgWmBase = objets.bind(&poignee, 1..=6, ()).unwrap();

        let surface = compositeur.create_surface(&poignee, ());
        let xdg = base.get_xdg_surface(&surface, &poignee, ());
        let toplevel = xdg.get_toplevel(&poignee, ());
        toplevel.set_app_id(nom.into());
        toplevel.set_title(nom.into());
        surface.commit();
        let mut client = Client::default();
        while !client.configuree {
            file.blocking_dispatch(&mut client).unwrap();
        }

        let chemin = dossier.join(format!("pixels-{nom}"));
        let mut fichier = File::create_new(&chemin).unwrap();
        for y in 0..hauteur {
            for x in 0..largeur {
                let bord = x < 4 || y < 4 || x >= largeur - 4 || y >= hauteur - 4;
                let pixel: u32 = if bord { 0xff_ff_a0_40 } else { 0xff_20_60_a0 };
                fichier.write_all(&pixel.to_le_bytes()).unwrap();
            }
        }
        // Wayland veut le fichier ouvert en lecture aussi.
        let fichier = File::options()
            .read(true)
            .write(true)
            .open(&chemin)
            .unwrap();
        let poids = largeur * hauteur * 4;
        let reserve = shm.create_pool(fichier.as_fd(), poids, &poignee, ());
        let tampon = reserve.create_buffer(
            0,
            largeur,
            hauteur,
            largeur * 4,
            wl_shm::Format::Argb8888,
            &poignee,
            (),
        );
        surface.attach(Some(&tampon), 0, 0);
        surface.damage_buffer(0, 0, largeur, hauteur);
        surface.commit();
        file.roundtrip(&mut client).unwrap();
        Self {
            _connexion: connexion,
            _file: file,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Client {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(
        client: &mut Self,
        surface: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            surface.ack_configure(serial);
            client.configuree = true;
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
        }
    }
}

delegate_noop!(Client: ignore wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore wl_buffer::WlBuffer);
delegate_noop!(Client: ignore wl_surface::WlSurface);
delegate_noop!(Client: ignore xdg_toplevel::XdgToplevel);
