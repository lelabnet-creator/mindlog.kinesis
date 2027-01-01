//! A test window: a bordered solid fill, drawn by a real Wayland client.

use std::fs::File;
use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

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

/// The colors of the plain window and its rim, as (red, green, blue)
/// bytes: the channels each format encodes in its own width (AFF-6).
const FOND: (u8, u8, u8) = (0x20, 0x60, 0xa0);
const BORD: (u8, u8, u8) = (0xff, 0xa0, 0x40);
const EPAISSEUR: i32 = 4;

/// The checkerboard the patterned window draws: a dark red and an amber,
/// in squares of this side — enough structure for a blur to be seen moving
/// it (REN-1).
const MOTIF: (u8, u8, u8) = (0x90, 0x30, 0x20);
const MOTIF_AUTRE: (u8, u8, u8) = (0xf0, 0xd0, 0x60);
const CASE_MOTIF: i32 = 32;

impl Format {
    /// The bytes of one pixel: a third more for the half-float order, which
    /// carries four channels of two bytes.
    fn octets(self) -> usize {
        match self {
            Self::Flottant => 8,
            _ => 4,
        }
    }

    /// The shm format this encoding asks the compositor for.
    fn shm(self) -> wl_shm::Format {
        match self {
            Self::Normal => wl_shm::Format::Argb8888,
            Self::DixBits => wl_shm::Format::Abgr2101010,
            Self::Flottant => wl_shm::Format::Abgr16161616f,
            Self::Argb2101010 => wl_shm::Format::Argb2101010,
        }
    }

    /// The bytes of one pixel of this color: the same fractions of the
    /// channels at every depth, so a capture reads them back to the same
    /// 8-bit values.
    fn pixel(self, (r, g, b): (u8, u8, u8)) -> [u8; 8] {
        match self {
            // ARGB8888: the bytes of the little-endian word, blue first.
            Self::Normal => [b, g, r, 0xff, 0, 0, 0, 0],
            // ABGR2101010: red in the low ten bits, blue high, the alpha on
            // the two above.
            Self::DixBits => {
                let dix = |canal: u8| u32::from(canal) * 1023 / 255;
                let mot = (3 << 30) | (dix(b) << 20) | (dix(g) << 10) | dix(r);
                let mut octets = [0; 8];
                octets[..4].copy_from_slice(&mot.to_le_bytes());
                octets
            }
            // ARGB2101010: the other order of the ten bits — red high,
            // blue in the low ones.
            Self::Argb2101010 => {
                let dix = |canal: u8| u32::from(canal) * 1023 / 255;
                let mot = (3 << 30) | (dix(r) << 20) | (dix(g) << 10) | dix(b);
                let mut octets = [0; 8];
                octets[..4].copy_from_slice(&mot.to_le_bytes());
                octets
            }
            // ABGR16161616f: four channels of half-float, red first.
            Self::Flottant => {
                let demi = |canal: u8| demi(f32::from(canal) / 255.0);
                let canaux = [demi(r), demi(g), demi(b), 0x3c00];
                let mut octets = [0; 8];
                for (rang, canal) in canaux.iter().enumerate() {
                    octets[rang * 2..rang * 2 + 2].copy_from_slice(&canal.to_le_bytes());
                }
                octets
            }
        }
    }
}

/// IEEE 754 binary16 of a fraction of a channel, round to nearest even:
/// what the shm pixels of an HDR client carry (AFF-6). The bench draws in
/// [0, 1] only: zero, and the normalized values above 2^-14.
fn demi(valeur: f32) -> u16 {
    let bits = valeur.to_bits();
    let signe = ((bits >> 16) & 0x8000) as u16;
    let expo = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x7f_ffff;
    // Zero, and the subnormals of f32, are of no pixel here.
    if expo == 0 {
        return signe;
    }
    let e = expo - 127 + 15;
    if e <= 0 {
        return signe;
    }
    if e >= 31 {
        return signe | 0x7c00;
    }
    // The 23-bit mantissa narrowed to 10 bits, round to nearest even.
    let mut m = (frac >> 13) as u16;
    let reste = frac & 0x1fff;
    if reste > 0x1000 || (reste == 0x1000 && m & 1 == 1) {
        m += 1;
    }
    if m == 0x800 {
        // The rounding carried: it goes into the exponent.
        return signe | (((e + 1) as u16) << 10);
    }
    signe | ((e as u16) << 10) | m
}

/// What the client and its drawing share with the thread that waits for
/// its events: whether to commit the same image again at every frame the
/// compositor lets go, the last image, to commit it without redrawing, and
/// the instants of the frames seen so far — the pacing a client sees, the
/// material of the frame-time measures (P5).
#[derive(Default)]
struct Partage {
    vivante: bool,
    /// How it answers a new size; none, at once.
    humeur: Option<Humeur>,
    tampon: Option<(wl_buffer::WlBuffer, i32, i32)>,
    /// The instant of each frame the compositor let go since the window
    /// opened, in the order of the callbacks.
    images: Vec<Instant>,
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
    /// The same, but it announces it as its minimum.
    Exigeante(i32, i32),
    /// Like the followed one, but it asks for fullscreen before showing itself.
    Couvrante(i32, i32),
}

/// How a client that is not prompt answers a new size (DISP-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Humeur {
    /// After this long.
    Lente(Duration),
    /// It does not.
    Muette,
}

/// The format the pixels are written in (AFF-6): the orders and depths of
/// the shm formats, the way a client picks one. The colors of the window
/// are the same at every depth — the same fractions of a channel, encoded
/// wider — so a capture reads them back to the same 8-bit values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// Eight bits of ARGB (`wl_shm::Format::Argb8888`), the one every
    /// compositor takes.
    #[default]
    Normal,
    /// Ten bits of ABGR (`wl_shm::Format::Abgr2101010`), what a
    /// wide-gamut client sends.
    DixBits,
    /// Half-float ABGR (`wl_shm::Format::Abgr16161616f`), what an HDR
    /// client sends.
    Flottant,
    /// The ARGB order of the ten bits (`wl_shm::Format::Argb2101010`): a
    /// format the protocol knows and the GLES renderer of Kinesis refuses
    /// — the one the honest refusal is judged on.
    Argb2101010,
}

/// The drawing a window of the bench fills itself with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motif {
    /// The plain field and its rim, four pixels thick.
    #[default]
    Plein,
    /// A checkerboard in squares of 32 pixels: enough structure for a blur
    /// to be seen moving it (REN-1).
    Damier,
    /// A checkerboard in squares of two pixels: the finest the criterion of
    /// the sharp zoom asks for (DRI-2). At half the scale, a blend would
    /// flatten every two-by-two of it into one grey — the nearest pixel
    /// keeps a checkerboard, of one pixel.
    Fin,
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
        Self::open_with(socket, nom, taille, Format::Normal)
    }

    /// Opens a window that draws a checkerboard instead of the plain field:
    /// a backdrop with structure, for the blur to be judged on (REN-1).
    pub fn open_patterned(socket: &Path, nom: &str, taille: Taille) -> Result<Self> {
        Self::drawn_with(socket, nom, taille, Format::Normal, Motif::Damier)
    }

    /// Opens a window that draws a checkerboard in squares of two pixels:
    /// at half the scale a blend flattens every two-by-two of it into one
    /// grey, where the nearest pixel keeps a checkerboard readable (DRI-2).
    pub fn open_checkered(socket: &Path, nom: &str, taille: Taille) -> Result<Self> {
        Self::drawn_with(socket, nom, taille, Format::Normal, Motif::Fin)
    }

    /// Opens a window whose pixels are written in this format (AFF-6): ten
    /// bits or half-float, the shm formats of the wide clients.
    pub fn open_with(socket: &Path, nom: &str, taille: Taille, format: Format) -> Result<Self> {
        Self::drawn_with(socket, nom, taille, format, Motif::Plein)
    }

    fn drawn_with(
        socket: &Path,
        nom: &str,
        taille: Taille,
        format: Format,
        motif: Motif,
    ) -> Result<Self> {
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
        if let Taille::Exigeante(largeur, hauteur) = taille {
            toplevel.set_min_size(largeur, hauteur);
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
            format,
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

    /// True once the compositor closed it.
    /// Answers the sizes to come this way; none, at once.
    pub fn humeur(&self, humeur: Option<Humeur>) {
        self.partage.lock().unwrap().humeur = humeur;
    }

    pub fn is_closed(&self) -> bool {
        self.fil.as_ref().is_none_or(JoinHandle::is_finished)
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

    /// Waits this long with the window alive, and returns the instants of
    /// the frames the compositor let go during that time: the frame pacing
    /// a client sees, the material of the frame-time measures (P5).
    pub fn images_vues(&self, duree: Duration) -> Vec<Instant> {
        let depart = Instant::now();
        let fin = depart + duree;
        while Instant::now() < fin {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.partage
            .lock()
            .unwrap()
            .images
            .iter()
            .filter(|instant| **instant >= depart && **instant <= fin)
            .copied()
            .collect()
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
    /// The order and depth of the pixels (AFF-6).
    format: Format,
    /// The drawing the window fills itself with.
    motif: Motif,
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
            | Taille::Exigeante(largeur, hauteur)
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
        let format = self.format;
        let mut pixels = Vec::new();
        for y in 0..hauteur {
            for x in 0..largeur {
                let couleur = match self.motif {
                    Motif::Damier => {
                        let case = (x / CASE_MOTIF + y / CASE_MOTIF) % 2 == 0;
                        if case { MOTIF } else { MOTIF_AUTRE }
                    }
                    Motif::Fin => {
                        let case = (x / 2 + y / 2) % 2 == 0;
                        if case { MOTIF } else { MOTIF_AUTRE }
                    }
                    Motif::Plein => {
                        let bord = x < EPAISSEUR
                            || y < EPAISSEUR
                            || x >= largeur - EPAISSEUR
                            || y >= hauteur - EPAISSEUR;
                        if bord { BORD } else { FOND }
                    }
                };
                let pixel = format.pixel(couleur);
                pixels.extend_from_slice(&pixel[..format.octets()]);
            }
        }
        let mut fichier = anonymous_file()?;
        fichier.write_all(&pixels)?;
        let pas = largeur * format.octets() as i32;
        let reserve = self.shm.create_pool(
            fichier.as_fd(),
            largeur * hauteur * format.octets() as i32,
            poignee,
            (),
        );
        let tampon = reserve.create_buffer(0, largeur, hauteur, pas, format.shm(), poignee, ());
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
        client.partage.lock().unwrap().images.push(Instant::now());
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
            let humeur = client.partage.lock().unwrap().humeur;
            match humeur {
                Some(Humeur::Muette) => return,
                Some(Humeur::Lente(duree)) => std::thread::sleep(duree),
                None => {}
            }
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
