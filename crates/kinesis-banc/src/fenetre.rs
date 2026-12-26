//! A test window: a bordered solid fill, drawn by a real Wayland client.

use std::fs::File;
use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::content_type::v1::client::{
    wp_content_type_manager_v1, wp_content_type_v1,
};
use wayland_protocols::wp::tearing_control::v1::client::{
    wp_tearing_control_manager_v1, wp_tearing_control_v1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const FOND: u32 = 0xff_20_60_a0;
const BORD: u32 = 0xff_ff_a0_40;
const EPAISSEUR: i32 = 4;

/// The checkerboard the patterned window draws: a dark red and an amber,
/// in squares of this side — enough structure for a blur to be seen moving
/// it (REN-1).
const MOTIF: u32 = 0xff_90_30_20;
const MOTIF_AUTRE: u32 = 0xff_f0_d0_60;
const CASE_MOTIF: i32 = 32;

/// What the client and its drawing share with the thread that waits for
/// its events: whether to commit the same image again at every frame the
/// compositor lets go, and the last image, to commit it without redrawing.
#[derive(Default)]
struct Partage {
    vivante: bool,
    tampon: Option<(wl_buffer::WlBuffer, i32, i32)>,
}

/// Who decides the size of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taille {
    /// The window keeps its own, without warning.
    Fixe(i32, i32),
    /// It announces it only accepts one: it floats, like a dialog.
    Bornee(i32, i32),
    /// It takes the one it is given; this one as a fallback.
    Suivie(i32, i32),
    /// The same, but it announces it as its maximum.
    Plafonnee(i32, i32),
    /// Like the followed one, but it asks for fullscreen before showing itself.
    Couvrante(i32, i32),
}

/// An open window, which closes when dropped.
pub struct Fenetre {
    flux: UnixStream,
    fil: Option<JoinHandle<()>>,
    surface: wl_surface::WlSurface,
    activation: xdg_activation_v1::XdgActivationV1,
    connexion: Connection,
    partage: Arc<Mutex<Partage>>,
    /// The factories of the presentation wishes, when the compositor
    /// advertises them (AFF-5): the asynchronous flip, the declared
    /// content of a game or a video. Their objects live on the queue
    /// kept beside, which has nothing to read: neither protocol has an
    /// event.
    dechirure: Option<wp_tearing_control_manager_v1::WpTearingControlManagerV1>,
    contenu: Option<wp_content_type_manager_v1::WpContentTypeManagerV1>,
    souhaits: EventQueue<Souhaits>,
}

impl Fenetre {
    /// Opens a window on this Wayland socket. When it returns, it is drawn.
    pub fn open(socket: &Path, nom: &str, taille: Taille) -> Result<Self> {
        Self::drawn_with(socket, nom, taille, false)
    }

    /// Opens a window that draws a checkerboard instead of the plain field:
    /// a backdrop with structure, for the blur to be judged on (REN-1).
    pub fn open_patterned(socket: &Path, nom: &str, taille: Taille) -> Result<Self> {
        Self::drawn_with(socket, nom, taille, true)
    }

    fn drawn_with(socket: &Path, nom: &str, taille: Taille, motif: bool) -> Result<Self> {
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

        // The factories of the presentation wishes (AFF-5), kept for the
        // essais that lay one on this window. They come to life on a queue
        // of their own, the one their objects will live on: neither
        // protocol has an event, and the window thread keeps its own queue
        // to itself.
        let souhaits = connexion.new_event_queue::<Souhaits>();
        let dechirure: Option<wp_tearing_control_manager_v1::WpTearingControlManagerV1> =
            objets.bind(&souhaits.handle(), 1..=1, ()).ok();
        let contenu: Option<wp_content_type_manager_v1::WpContentTypeManagerV1> =
            objets.bind(&souhaits.handle(), 1..=1, ()).ok();

        let partage: Arc<Mutex<Partage>> = Default::default();
        let mut client = Client {
            compositeur: compositeur.clone(),
            shm,
            surface: surface.clone(),
            taille,
            motif,
            proposee: (0, 0),
            dessinee: None,
            fermee: false,
            defaut: None,
            partage: partage.clone(),
        };
        while client.dessinee.is_none() {
            client.pump_events(&mut file)?;
        }
        file.roundtrip(&mut client)?;
        // The frame callback keeps the cycle alive: a commit answers it, and
        // asks for the next one. Idle while no one asks the window to live
        // again: the callback comes back only when the compositor renders.
        let poignee = file.handle();
        surface.frame(&poignee, ());
        let _ = connexion.flush();
        let fin = flux.try_clone()?;
        let fil = {
            let connexion = connexion.clone();
            std::thread::spawn(move || {
                // Shutting the connection down puts an end to the thread.
                while !client.fermee && client.pump_events(&mut file).is_ok() {}
                let _ = connexion.flush();
                // Closed by the compositor, it really disappears.
                let _ = fin.shutdown(Shutdown::Both);
            })
        };
        Ok(Self {
            flux,
            fil: Some(fil),
            surface,
            activation,
            connexion,
            partage,
            dechirure,
            contenu,
            souhaits,
        })
    }

    /// Requests the keyboard for this window, with this activation token.
    pub fn activate(&self, jeton: &str) {
        self.activation.activate(jeton.into(), &self.surface);
        // The request goes out as early as possible: the window thread only
        // waits for events to empty its buffer.
        let _ = self.connexion.flush();
    }

    /// Makes the window commit its same image again every time the
    /// compositor lets a frame go: the way a terminal redrawing its blinking
    /// cursor behaves, without its pixels changing (AFF-4).
    pub fn animer(&self) {
        self.partage.lock().unwrap().vivante = true;
        self.redessine();
        // The request goes out as early as possible: the window thread only
        // waits for events to empty its buffer.
        let _ = self.connexion.flush();
    }

    /// Commits the last image again, without drawing it again.
    fn redessine(&self) {
        let partage = self.partage.lock().unwrap();
        let Some((tampon, largeur, hauteur)) = &partage.tampon else {
            return;
        };
        self.surface.attach(Some(tampon), 0, 0);
        self.surface.damage_buffer(0, 0, *largeur, *hauteur);
        self.surface.commit();
    }

    /// Lays the asynchronous presentation wish on the surface (AFF-5): the
    /// next commit, and the ones after, say the content suits tearing. The
    /// wish applies at the commit, the way the protocol doubles it.
    pub fn demander_dechirure(&self) {
        let manager = self
            .dechirure
            .as_ref()
            .expect("le compositeur ne dit pas tearing-control");
        let controle = manager.get_tearing_control(&self.surface, &self.souhaits.handle(), ());
        controle.set_presentation_hint(wp_tearing_control_v1::PresentationHint::Async);
        // The request goes out as early as possible: the window thread only
        // waits for events to empty its buffer.
        let _ = self.connexion.flush();
    }

    /// Declares the content of a game or a video (AFF-5): the next commit
    /// says so, and the vrr of mode 3 may arm on it.
    pub fn declarer_jeu(&self) {
        let manager = self
            .contenu
            .as_ref()
            .expect("le compositeur ne dit pas content-type");
        let content = manager.get_surface_content_type(&self.surface, &self.souhaits.handle(), ());
        content.set_content_type(wp_content_type_v1::Type::Game);
        // The request goes out as early as possible: the window thread only
        // waits for events to empty its buffer.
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
    compositeur: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    taille: Taille,
    /// True: the checkerboard instead of the plain field and its rim.
    motif: bool,
    /// The last proposed size; zero means “up to you”.
    proposee: (i32, i32),
    dessinee: Option<(i32, i32)>,
    fermee: bool,
    defaut: Option<anyhow::Error>,
    /// Shared with the window: whether to live again at every frame, and
    /// the image to commit then.
    partage: Arc<Mutex<Partage>>,
}

impl Client {
    fn pump_events(&mut self, file: &mut EventQueue<Self>) -> Result<()> {
        file.blocking_dispatch(self)?;
        match self.defaut.take() {
            Some(defaut) => Err(defaut),
            None => Ok(()),
        }
    }

    fn desired_size(&self) -> (i32, i32) {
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

    fn draw(&mut self, poignee: &QueueHandle<Self>) -> Result<()> {
        let (largeur, hauteur) = self.desired_size();
        if self.dessinee == Some((largeur, hauteur)) {
            self.surface.commit();
            return Ok(());
        }
        let mut pixels = Vec::new();
        for y in 0..hauteur {
            for x in 0..largeur {
                if self.motif {
                    let case = (x / CASE_MOTIF + y / CASE_MOTIF) % 2 == 0;
                    pixels.extend_from_slice(&if case { MOTIF } else { MOTIF_AUTRE }.to_le_bytes());
                } else {
                    let bord = x < EPAISSEUR
                        || y < EPAISSEUR
                        || x >= largeur - EPAISSEUR
                        || y >= hauteur - EPAISSEUR;
                    pixels.extend_from_slice(&if bord { BORD } else { FOND }.to_le_bytes());
                }
            }
        }
        let mut fichier = anonymous_file()?;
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
        // The fill is opaque from edge to edge: the region says it, which is
        // what lets a compositor show this buffer without composing it
        // (AFF-4).
        let region = self.compositeur.create_region(poignee, ());
        region.add(0, 0, largeur, hauteur);
        self.surface.set_opaque_region(Some(&region));
        region.destroy();
        self.surface.attach(Some(&tampon), 0, 0);
        self.surface.damage_buffer(0, 0, largeur, hauteur);
        self.surface.commit();
        self.partage.lock().unwrap().tampon = Some((tampon, largeur, hauteur));
        self.dessinee = Some((largeur, hauteur));
        Ok(())
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(
        client: &mut Self,
        _: &wl_callback::WlCallback,
        evenement: wl_callback::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if !matches!(evenement, wl_callback::Event::Done { .. }) {
            return;
        }
        // The callback comes back at every frame the compositor renders.
        client.surface.frame(poignee, ());
        if client.partage.lock().unwrap().vivante {
            // The same image again: the pixels do not change, the commit
            // does. What a terminal redrawing its blinking cursor does.
            client.redessine_dernier();
        }
    }
}

impl Client {
    /// Commits the last image again, without drawing it again.
    fn redessine_dernier(&mut self) {
        let Some((tampon, largeur, hauteur)) = self.partage.lock().unwrap().tampon.clone() else {
            return;
        };
        self.surface.attach(Some(&tampon), 0, 0);
        self.surface.damage_buffer(0, 0, largeur, hauteur);
        self.surface.commit();
    }
}

/// An unnamed file, to share with the compositor.
fn anonymous_file() -> Result<File> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static RANG: AtomicU32 = AtomicU32::new(0);
    let rang = RANG.fetch_add(1, Ordering::Relaxed);
    let chemin = std::env::temp_dir().join(format!("kinesis-pixels-{}-{rang}", std::process::id()));
    // Wayland also wants the file opened for reading.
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
            if let Err(erreur) = client.draw(poignee) {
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
delegate_noop!(Client: ignore wl_region::WlRegion);
delegate_noop!(Client: ignore xdg_activation_v1::XdgActivationV1);

/// The state of the queue the wishes go through: neither protocol has an
/// event to read.
struct Souhaits;

delegate_noop!(Souhaits: ignore wp_tearing_control_manager_v1::WpTearingControlManagerV1);
delegate_noop!(Souhaits: ignore wp_tearing_control_v1::WpTearingControlV1);
delegate_noop!(Souhaits: ignore wp_content_type_manager_v1::WpContentTypeManagerV1);
delegate_noop!(Souhaits: ignore wp_content_type_v1::WpContentTypeV1);
