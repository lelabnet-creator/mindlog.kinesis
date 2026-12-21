//! Une fenêtre d'essai : un aplat bordé, dessiné par un vrai client Wayland.

use std::fs::File;
use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const FOND: u32 = 0xff_20_60_a0;
const BORD: u32 = 0xff_ff_a0_40;
const EPAISSEUR: i32 = 4;

/// Qui décide de la taille de la fenêtre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taille {
    /// La fenêtre garde la sienne, sans prévenir.
    Fixe(i32, i32),
    /// Elle annonce n'en avoir qu'une : elle flotte, comme un dialogue.
    Bornee(i32, i32),
    /// Elle prend celle qu'on lui donne ; celle-ci à défaut.
    Suivie(i32, i32),
    /// Pareil, mais elle annonce que c'est son maximum.
    Plafonnee(i32, i32),
    /// Comme la suivie, mais elle demande le plein écran avant de se montrer.
    Couvrante(i32, i32),
}

/// Une fenêtre ouverte, qui se ferme quand on la lâche.
pub struct Fenetre {
    flux: UnixStream,
    fil: Option<JoinHandle<()>>,
    surface: wl_surface::WlSurface,
    activation: xdg_activation_v1::XdgActivationV1,
    connexion: Connection,
}

impl Fenetre {
    /// Ouvre une fenêtre sur ce socket Wayland. Au retour, elle est dessinée.
    pub fn ouvrir(socket: &Path, nom: &str, taille: Taille) -> Result<Self> {
        let flux = UnixStream::connect(socket)
            .with_context(|| format!("connexion à {}", socket.display()))?;
        let connexion = Connection::from_socket(flux.try_clone()?)?;
        let (objets, mut file) = registry_queue_init::<Client>(&connexion)?;
        let poignee = file.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ())?;
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ())?;
        let base: xdg_wm_base::XdgWmBase = objets.bind(&poignee, 1..=6, ())?;

        let surface = compositeur.create_surface(&poignee, ());
        let xdg = base.get_xdg_surface(&surface, &poignee, ());
        let toplevel = xdg.get_toplevel(&poignee, ());
        toplevel.set_app_id(nom.into());
        toplevel.set_title(nom.into());
        if let Taille::Bornee(largeur, hauteur) = taille {
            toplevel.set_min_size(largeur, hauteur);
            toplevel.set_max_size(largeur, hauteur);
        }
        if let Taille::Plafonnee(largeur, hauteur) = taille {
            toplevel.set_max_size(largeur, hauteur);
        }
        if let Taille::Couvrante(..) = taille {
            toplevel.set_fullscreen(None);
        }
        surface.commit();

        let activation: xdg_activation_v1::XdgActivationV1 = objets.bind(&poignee, 1..=1, ())?;

        let mut client = Client {
            shm,
            surface: surface.clone(),
            taille,
            proposee: (0, 0),
            dessinee: None,
            fermee: false,
            defaut: None,
        };
        while client.dessinee.is_none() {
            client.suivre(&mut file)?;
        }
        file.roundtrip(&mut client)?;
        let fin = flux.try_clone()?;
        let fil = {
            let connexion = connexion.clone();
            std::thread::spawn(move || {
                // La fin de la connexion met fin au fil.
                while !client.fermee && client.suivre(&mut file).is_ok() {}
                let _ = connexion.flush();
                // Fermée par le compositeur, elle disparaît vraiment.
                let _ = fin.shutdown(Shutdown::Both);
            })
        };
        Ok(Self {
            flux,
            fil: Some(fil),
            surface,
            activation,
            connexion,
        })
    }

    /// Demande le clavier pour cette fenêtre, avec ce jeton d'activation.
    pub fn activer(&self, jeton: &str) {
        self.activation.activate(jeton.into(), &self.surface);
        // La demande part au plus tôt : le fil de la fenêtre n'attend que des
        // événements pour vider son tampon.
        let _ = self.connexion.flush();
    }
}

impl Drop for Fenetre {
    fn drop(&mut self) {
        let _ = self.flux.shutdown(Shutdown::Both);
        if let Some(fil) = self.fil.take() {
            let _ = fil.join();
        }
    }
}

struct Client {
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    taille: Taille,
    /// La dernière taille proposée ; zéro veut dire « à toi de choisir ».
    proposee: (i32, i32),
    dessinee: Option<(i32, i32)>,
    fermee: bool,
    defaut: Option<anyhow::Error>,
}

impl Client {
    fn suivre(&mut self, file: &mut EventQueue<Self>) -> Result<()> {
        file.blocking_dispatch(self)?;
        match self.defaut.take() {
            Some(defaut) => Err(defaut),
            None => Ok(()),
        }
    }

    fn voulue(&self) -> (i32, i32) {
        match self.taille {
            Taille::Fixe(largeur, hauteur) | Taille::Bornee(largeur, hauteur) => (largeur, hauteur),
            Taille::Suivie(largeur, hauteur)
            | Taille::Plafonnee(largeur, hauteur)
            | Taille::Couvrante(largeur, hauteur) => {
                let ou = |proposee, defaut| if proposee > 0 { proposee } else { defaut };
                (ou(self.proposee.0, largeur), ou(self.proposee.1, hauteur))
            }
        }
    }

    fn dessiner(&mut self, poignee: &QueueHandle<Self>) -> Result<()> {
        let (largeur, hauteur) = self.voulue();
        if self.dessinee == Some((largeur, hauteur)) {
            self.surface.commit();
            return Ok(());
        }
        let mut pixels = Vec::new();
        for y in 0..hauteur {
            for x in 0..largeur {
                let bord = x < EPAISSEUR
                    || y < EPAISSEUR
                    || x >= largeur - EPAISSEUR
                    || y >= hauteur - EPAISSEUR;
                pixels.extend_from_slice(&if bord { BORD } else { FOND }.to_le_bytes());
            }
        }
        let mut fichier = anonyme()?;
        fichier.write_all(&pixels)?;
        let reserve = self
            .shm
            .create_pool(fichier.as_fd(), largeur * hauteur * 4, poignee, ());
        let tampon = reserve.create_buffer(
            0,
            largeur,
            hauteur,
            largeur * 4,
            wl_shm::Format::Argb8888,
            poignee,
            (),
        );
        reserve.destroy();
        self.surface.attach(Some(&tampon), 0, 0);
        self.surface.damage_buffer(0, 0, largeur, hauteur);
        self.surface.commit();
        self.dessinee = Some((largeur, hauteur));
        Ok(())
    }
}

/// Un fichier sans nom, à partager avec le compositeur.
fn anonyme() -> Result<File> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static RANG: AtomicU32 = AtomicU32::new(0);
    let rang = RANG.fetch_add(1, Ordering::Relaxed);
    let chemin = std::env::temp_dir().join(format!("kinesis-pixels-{}-{rang}", std::process::id()));
    // Wayland veut le fichier ouvert en lecture aussi.
    let fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)?;
    std::fs::remove_file(&chemin)?;
    Ok(fichier)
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
        poignee: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            surface.ack_configure(serial);
            if let Err(erreur) = client.dessiner(poignee) {
                client.defaut = Some(erreur);
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Client {
    fn event(
        client: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        evenement: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                client.proposee = (width, height);
            }
            xdg_toplevel::Event::Close => client.fermee = true,
            _ => {}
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
delegate_noop!(Client: ignore xdg_activation_v1::XdgActivationV1);
