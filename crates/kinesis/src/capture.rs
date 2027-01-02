//! The capture protocols: screens and windows copied into the buffers the
//! clients hand over.
//!
//! Two families for one job. `zwlr_screencopy_manager_v1` — the wlr one,
//! spoken by grim, hyprshot, wayvnc and the wlr portal — is not served by
//! Smithay: it is served here by hand, with the same bindings as its
//! clients, like the other protocols of `etrangers.rs`. The
//! `ext-image-copy-capture` family — the one the gtk portal and the
//! video-call clients move to, with its capture sources — is served by
//! Smithay: it is delegated, like `WlrLayerShellState` and the others. The
//! portals of the ticket will point to the backends without Hyprland, which
//! speak exactly these two.
//!
//! A share (QUO-16) is a long ext session: its first image leaves at once,
//! the next ones when what it aims at changed, or once a second: a still
//! screen costs next to nothing. A shared window is drawn alone, from its own surfaces: what
//! covers it, or another screen, never leaks to those who watch. Its size
//! is told again when it changes, and the session stops when it closes.
//! While the session is locked, a shared window stays at its last image.
//!
//! Honest gaps, said where they live: the cursors of the bench belong to the
//! host session, not to Kinesis, so the cursor capture sessions answer
//! `stopped`; a region goes through shared memory; a client that hands over
//! a wrong buffer gets `failed` and the compositor carries on.
//!
//! The doors (SEC-2): the `permissions` settings say who may capture. The
//! ext family hides its managers from the refused clients — the client
//! filter of their globals, the same door the security contexts use — while
//! the wlr manager, served by hand here, stands in the open and words its
//! refusal at the bind: the client dies cleanly (QUA-3), told why, and the
//! journal names who asked. The details, and why the two doors differ, are
//! told at `permissions.rs`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use kinesis_core::Fenetre as Numero;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::renderer::buffer_type;
use smithay::backend::renderer::{Bind, BufferType, ImportDma};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource as _};
use smithay::utils::{Buffer as Tampon, IsAlive, Physical, Point, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::image_capture_source::{
    ImageCaptureSource, ImageCaptureSourceHandler, OutputCaptureSourceHandler,
    OutputCaptureSourceState, ToplevelCaptureSourceHandler, ToplevelCaptureSourceState,
};
use smithay::wayland::image_copy_capture::{
    BufferConstraints, CaptureFailureReason, DmabufConstraints, Frame, ImageCopyCaptureHandler,
    ImageCopyCaptureState, Session, SessionRef,
};
use smithay::wayland::shm::{BufferData, with_buffer_contents_mut};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use tracing::warn;

use crate::etat::Kinesis;

/// What the capture protocols keep: the Smithay states of the ext family,
/// and what the wlr screencopy needs by hand.
pub struct Captures {
    /// The sources made from outputs.
    pub sources_sorties: OutputCaptureSourceState,
    /// The sources made from windows.
    pub sources_fenetres: ToplevelCaptureSourceState,
    /// The ext-image-copy-capture state: its global and its sessions.
    pub copie: ImageCopyCaptureState,
    /// The ext sessions kept alive: a dropped session would stop itself.
    partages: Vec<Partage>,
    /// The screencopy copies in flight: those that asked for damage wait in
    /// there until an image brings some.
    copies: Vec<Copie>,
    /// What changed on an output since the last damage copy of this client:
    /// nothing noted at all, it never had one, and gets its first image at
    /// once.
    dommages: HashMap<(ClientId, String), Vec<Rectangle<i32, Tampon>>>,
    /// The card and the formats the sessions may share, once asked for:
    /// None when there is no card.
    carte: Option<Option<DmabufConstraints>>,
    /// True while a timer will wake the loop for the next still image.
    rappel: bool,
}

/// An ext session: what it still has to show, and the frame that waits.
struct Partage {
    session: Session,
    /// What it aims at changed since its last image.
    change: bool,
    attente: Option<Frame>,
    /// When its last image left.
    servi: Option<Instant>,
}

/// A still image is given again after this long. The portal may well pass
/// the first one on before the application listens: without another, it
/// would show nothing until something moves.
const RAPPEL: Duration = Duration::from_secs(1);

impl Captures {
    /// Lays the ext family down: the source managers and the capture
    /// manager. Their globals hide from the clients the settings refuse
    /// (SEC-2): the client filter is the door the library gives them.
    pub fn new(affichage: &DisplayHandle) -> Self {
        Self {
            sources_sorties: OutputCaptureSourceState::new_with_filter::<Kinesis, _>(
                affichage,
                crate::permissions::capture_filter(),
            ),
            sources_fenetres: ToplevelCaptureSourceState::new_with_filter::<Kinesis, _>(
                affichage,
                crate::permissions::capture_filter(),
            ),
            copie: ImageCopyCaptureState::new_with_filter::<Kinesis, _>(
                affichage,
                crate::permissions::capture_filter(),
            ),
            partages: Vec::new(),
            copies: Vec::new(),
            dommages: HashMap::new(),
            carte: None,
            rappel: false,
        }
    }

    /// True while a client is given the images of this window.
    pub fn shares_window(&self, numero: Numero) -> bool {
        self.partages.iter().any(|partage| {
            let source = partage.session.source();
            let vise = source.user_data().get::<SourceFenetre>();
            vise.is_some_and(|vise| vise.numero == numero.0)
        })
    }

    /// What died with a client leaves: the sessions, and the copies of the
    /// frames that are no more.
    pub fn cleanup(&mut self) {
        self.partages
            .retain(|partage| partage.session.as_ref().alive());
        self.copies.retain(|copie| copie.frame.is_alive());
        self.copie.cleanup();
    }
}

/// A screencopy copy being served: the frame, what it copies, and the buffer
/// handed over by its client.
pub struct Copie {
    frame: zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    /// The name of the output it aims at.
    sortie: String,
    /// The region copied, in the pixels of the output's buffer. None: the
    /// whole buffer.
    region: Option<Rectangle<i32, Tampon>>,
    /// The cursor composited onto the image, as the client asked.
    curseur: bool,
    /// The copy waits for real damage before leaving.
    avec_dommages: bool,
    /// The buffer handed over by the client.
    tampon: WlBuffer,
}

/// What a screencopy frame keeps, fixed at its birth: what it copies, and
/// how.
pub struct Cadre {
    /// The name of the output it aims at.
    sortie: String,
    /// The region copied, in the pixels of the output's buffer. None: the
    /// whole buffer.
    region: Option<Rectangle<i32, Tampon>>,
    /// The cursor composited onto the image, as the client asked.
    curseur: bool,
}

/// The output a capture source aims at. Laid in the source's user data when
/// it is born from an output.
pub struct SourceEcran {
    pub sortie: String,
}

/// The window a capture source aims at, by its number. Laid in the source's
/// user data when it is born from a foreign toplevel.
pub struct SourceFenetre {
    pub numero: u64,
}

/// The number of a window, laid in the user data of its foreign handle: the
/// capture sources of the windows read it back.
pub struct NumeroFenetre(pub u64);

/// What a capture source aims at.
#[derive(Clone, Copy)]
enum Visee {
    /// The output of this rank.
    Ecran(usize),
    /// The window of this number, drawn alone.
    Fenetre(Numero),
}

/// The data of the screencopy manager global: nothing — the frames carry
/// their own.
pub struct GestionScreencopy;

impl GlobalDispatch2<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1, Kinesis>
    for GestionScreencopy
{
    /// The bind of a refused client (SEC-2) is answered here and now: the
    /// manager is born only to be errored on — the client dies cleanly
    /// (QUA-3), told why, and the journal names who asked. The other
    /// clients get their manager as always.
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        client: &Client,
        resource: New<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        if let Some(donnees) = client.get_data::<crate::etat::Client>()
            && !donnees.permissions.capture.granted()
        {
            warn!(
                pid = donnees.pid,
                protocole = "zwlr_screencopy_manager_v1",
                "la capture d'écran est refusée à ce client (SEC-2)"
            );
            data_init.post_error(
                resource,
                0u32,
                "capture d'écran refusée par la configuration (SEC-2)",
            );
            return;
        }
        data_init.init(resource, GestionScreencopy);
    }

    // The manager stands in the open: everyone is told it exists, the
    // refusal is worded at the bind, where the asking client is known.
    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1, Kinesis> for GestionScreencopy {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => {
                let nom = Output::from_resource(&output)
                    .map(|sortie| sortie.name())
                    .unwrap_or_default();
                ouvrir(etat, frame, nom, None, overlay_cursor != 0, data_init);
            }
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => {
                let nom = Output::from_resource(&output)
                    .map(|sortie| sortie.name())
                    .unwrap_or_default();
                match etat.region_de_sortie(&nom, x, y, width, height) {
                    Some(region) => ouvrir(
                        etat,
                        frame,
                        nom,
                        Some(region),
                        overlay_cursor != 0,
                        data_init,
                    ),
                    // Nothing of this region stands on the screen: the frame
                    // is born failed, and the compositor carries on.
                    None => ouvrir_echouee(frame, nom, data_init),
                }
            }
            zwlr_screencopy_manager_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

/// Opens a screencopy frame: tells its client what buffers are welcome. The
/// shared memory always, at the size of what is copied; the DMA-BUF for the
/// whole-screen frames when the card can take them — a region copy would
/// have to render just the region, and the regions go through memory.
fn ouvrir(
    etat: &mut Kinesis,
    frame: New<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1>,
    sortie: String,
    region: Option<Rectangle<i32, Tampon>>,
    curseur: bool,
    data_init: &mut DataInit<'_, Kinesis>,
) {
    let taille = region.map(|coupee| coupee.size).or_else(|| {
        etat.rang_de_nom(&sortie).map(|rang| {
            let taille = etat.sorties[rang].taille();
            Size::from((taille.w, taille.h))
        })
    });
    let cadre = data_init.init(
        frame,
        Cadre {
            sortie,
            region,
            curseur,
        },
    );
    let Some(taille) = taille.filter(|taille| taille.w > 0 && taille.h > 0) else {
        // The output is unknown: the copy cannot happen.
        cadre.failed();
        return;
    };
    // The pixels leave row by row: the stride is a row of RGBA.
    cadre.buffer(
        wl_shm::Format::Abgr8888,
        taille.w as u32,
        taille.h as u32,
        (taille.w * 4) as u32,
    );
    if cadre.version() >= 3 {
        if region.is_none() && etat.dmabuf_possible(&cadre_sortie(&cadre)) {
            cadre.linux_dmabuf(Fourcc::Abgr8888 as u32, taille.w as u32, taille.h as u32);
        }
        cadre.buffer_done();
    }
}

/// The name of the output a frame resource copies, told back by its user
/// data.
fn cadre_sortie(cadre: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1) -> String {
    cadre
        .data::<Cadre>()
        .map(|cadre| cadre.sortie.clone())
        .unwrap_or_default()
}

/// A frame that is born failed: the client is told at once, without any
/// buffer information, and the compositor carries on.
fn ouvrir_echouee(
    frame: New<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1>,
    sortie: String,
    data_init: &mut DataInit<'_, Kinesis>,
) {
    let cadre = data_init.init(
        frame,
        Cadre {
            sortie,
            region: None,
            curseur: false,
        },
    );
    cadre.failed();
}

impl Dispatch2<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, Kinesis> for Cadre {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => {
                etat.copier_cadre(frame, buffer, false);
            }
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => {
                etat.copier_cadre(frame, buffer, true);
            }
            zwlr_screencopy_frame_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }

    fn destroyed(
        &self,
        etat: &mut Kinesis,
        _: smithay::reexports::wayland_server::backend::ClientId,
        frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    ) {
        etat.captures.copies.retain(|copie| copie.frame != *frame);
    }
}

impl Kinesis {
    /// The rank of the output of this name.
    fn rang_de_nom(&self, nom: &str) -> Option<usize> {
        self.sorties.iter().position(|une| une.nom() == nom)
    }

    /// True when a whole-screen copy of this output can go through the card:
    /// the transform is plain and the renderer knows how to share images.
    fn dmabuf_possible(&mut self, sortie: &str) -> bool {
        self.rang_de_nom(sortie)
            .is_some_and(|rang| self.sorties[rang].transform() == Transform::Normal)
            && self
                .surface
                .renderer()
                .dmabuf_formats()
                .iter()
                .next()
                .is_some()
    }

    /// The region asked for by a screencopy `capture_output_region`, in the
    /// pixels of the output's buffer: logical output-local coordinates,
    /// scaled, turned by the output's transform, clipped to the buffer.
    /// None when nothing of it stands on the screen.
    fn region_de_sortie(
        &self,
        nom: &str,
        x: i32,
        y: i32,
        largeur: i32,
        hauteur: i32,
    ) -> Option<Rectangle<i32, Tampon>> {
        let sortie = self.sorties.iter().find(|une| une.nom() == nom)?;
        let echelle = sortie.echelle();
        let demandee = Rectangle::new((x, y).into(), (largeur, hauteur).into());
        let coupee = demandee.intersection(Rectangle::from_size(sortie.vue()))?;
        if coupee.size.w <= 0 || coupee.size.h <= 0 {
            return None;
        }
        let physique = coupee.to_physical_precise_round(echelle);
        let tournee = sortie.on_panel(physique);
        (tournee.size.w > 0 && tournee.size.h > 0).then(|| en_tampon(tournee))
    }

    /// What a capture source aims at, and the size of its images. None when
    /// the source says nothing we still know — its output or window is gone.
    fn source_capture(&self, source: &ImageCaptureSource) -> Option<(Visee, Size<i32, Tampon>)> {
        if let Some(ecran) = source.user_data().get::<SourceEcran>() {
            let rang = self.rang_de_nom(&ecran.sortie)?;
            let taille = self.sorties[rang].taille();
            return Some((Visee::Ecran(rang), Size::from((taille.w, taille.h))));
        }
        let numero = Numero(source.user_data().get::<SourceFenetre>()?.numero);
        let taille = self.window_capture_size(numero)?;
        Some((Visee::Fenetre(numero), Size::from((taille.w, taille.h))))
    }

    /// The card and the formats a session may be given its images through.
    fn capture_card(&mut self) -> Option<DmabufConstraints> {
        if let Some(carte) = &self.captures.carte {
            return carte.clone();
        }
        let noeud = self.surface.render_node();
        let siens = self.surface.renderer().render_formats();
        let carte = noeud.and_then(|node| {
            let mut formats: Vec<(Fourcc, Vec<Modifier>)> = Vec::new();
            for format in siens.iter() {
                if !matches!(
                    format.code,
                    Fourcc::Xrgb8888 | Fourcc::Argb8888 | Fourcc::Xbgr8888 | Fourcc::Abgr8888
                ) {
                    continue;
                }
                match formats.iter_mut().find(|(code, _)| *code == format.code) {
                    Some((_, modifieurs)) => modifieurs.push(format.modifier),
                    None => formats.push((format.code, vec![format.modifier])),
                }
            }
            (!formats.is_empty()).then_some(DmabufConstraints { node, formats })
        });
        self.captures.carte = Some(carte.clone());
        carte
    }

    /// What this source asks of the buffers of its client.
    fn constraints_of(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let (visee, size) = self.source_capture(source)?;
        // A turned screen goes through shared memory.
        let droite = match visee {
            Visee::Ecran(rang) => self.sorties[rang].transform() == Transform::Normal,
            Visee::Fenetre(_) => true,
        };
        Some(BufferConstraints {
            size,
            shm: vec![wl_shm::Format::Abgr8888, wl_shm::Format::Xbgr8888],
            dma: droite.then(|| self.capture_card()).flatten(),
        })
    }

    /// The sessions that share this window have a new image to show.
    pub fn window_changed(&mut self, numero: Numero) {
        for partage in &mut self.captures.partages {
            let source = partage.session.source();
            let vise = source.user_data().get::<SourceFenetre>();
            partage.change |= vise.is_some_and(|vise| vise.numero == numero.0);
        }
    }

    /// Those that share this output, too. With the mouse alone (`souris`),
    /// only those that carry it: a card may move it without drawing.
    fn output_changed(&mut self, nom: &str, souris: bool) {
        for partage in &mut self.captures.partages {
            if souris && !partage.session.draw_cursor() {
                continue;
            }
            let source = partage.session.source();
            let vise = source.user_data().get::<SourceEcran>();
            partage.change |= vise.is_some_and(|vise| vise.sortie == nom);
        }
    }

    /// The mouse moved: the shares that carry it have something to show.
    pub fn cursor_changed(&mut self) {
        if self.captures.partages.is_empty() || self.curseur.is_none() {
            return;
        }
        let nom = self.sorties[self.mouse_output()].nom();
        self.output_changed(&nom, true);
        if let Some(active) = self.monde.active() {
            self.window_changed(active);
        }
    }

    /// Gives their image to the sessions that wait for one and have
    /// something new to show, tells the new sizes, and stops the sessions
    /// whose window or output is gone. Called at each turn of the loop.
    pub fn serve_shares(&mut self) {
        let poignee = self.affichage.backend_handle();
        self.captures
            .dommages
            .retain(|(client, _), _| poignee.get_client_data(client.clone()).is_ok());
        if self.captures.partages.is_empty() {
            return;
        }
        let mut partages = std::mem::take(&mut self.captures.partages);
        partages.retain_mut(|partage| self.serve_share(partage));
        self.captures.partages.append(&mut partages);
        let attendent = self.captures.partages.iter().any(|un| un.attente.is_some());
        if !attendent || self.captures.rappel {
            return;
        }
        let rappel = Timer::from_duration(RAPPEL);
        let pose = self.boucle.insert_source(rappel, |_, (), kinesis| {
            // The turn of the loop that ends serves.
            kinesis.captures.rappel = false;
            TimeoutAction::Drop
        });
        self.captures.rappel = pose.is_ok();
    }

    /// Serves one session. False when it has to stop.
    fn serve_share(&mut self, partage: &mut Partage) -> bool {
        let source = partage.session.source();
        let Some((visee, taille)) = self.source_capture(&source) else {
            if let Some(frame) = partage.attente.take() {
                frame.fail(CaptureFailureReason::Stopped);
            }
            return false;
        };
        let connue = partage.session.current_constraints().map(|dite| dite.size);
        if connue != Some(taille) {
            if let Some(contraintes) = self.constraints_of(&source) {
                partage.session.update_constraints(contraintes);
            }
            partage.change = true;
            if let Some(frame) = partage.attente.take() {
                frame.fail(CaptureFailureReason::BufferConstraints);
            }
            return true;
        }
        // The lock hides the windows: a shared one keeps its last image.
        let cachee = self.verrouille && matches!(visee, Visee::Fenetre(_));
        let recente = partage.servi.is_some_and(|servi| servi.elapsed() < RAPPEL);
        if (!partage.change && recente) || cachee {
            return true;
        }
        let Some(frame) = partage.attente.take() else {
            return true;
        };
        match self.paint_share(visee, taille, &frame, partage.session.draw_cursor()) {
            Ok(transform) => {
                partage.change = false;
                partage.servi = Some(Instant::now());
                // The whole buffer was rewritten: the whole image is damaged.
                let pleine = Rectangle::from_size(taille);
                frame.success(transform, vec![pleine], self.demarrage.elapsed());
            }
            Err(erreur) => {
                warn!("partage : image non servie : {erreur:#}");
                frame.fail(CaptureFailureReason::BufferConstraints);
            }
        }
        true
    }

    /// Paints what a session shares into the buffer of its frame.
    fn paint_share(
        &mut self,
        visee: Visee,
        taille: Size<i32, Tampon>,
        frame: &Frame,
        curseur: bool,
    ) -> Result<Transform> {
        let tampon = frame.buffer();
        let carte = matches!(buffer_type(&tampon), Some(BufferType::Dma));
        let (vue, pixels) = match visee {
            Visee::Ecran(rang) if carte => {
                self.rendre_dans_dmabuf(rang, &tampon, curseur)?;
                return Ok(Transform::Normal);
            }
            Visee::Fenetre(numero) if carte => {
                let mut dmabuf = get_dmabuf(&tampon)
                    .map_err(|erreur| anyhow!("dmabuf illisible : {erreur}"))?
                    .clone();
                self.window_into(numero, curseur, &mut dmabuf)?;
                return Ok(Transform::Normal);
            }
            Visee::Ecran(rang) => self.capture_pixels(rang, curseur)?,
            Visee::Fenetre(numero) => self.window_pixels(numero, curseur)?,
        };
        if vue != taille || !ecrire_shm(&tampon, taille, &pixels) {
            bail!("le tampon n'a pas la taille de l'image");
        }
        Ok(match visee {
            Visee::Ecran(rang) => self.sorties[rang].transform(),
            Visee::Fenetre(_) => Transform::Normal,
        })
    }

    /// A screencopy copy arrives. Served at once, unless it asked to wait
    /// for damage and the output kept quiet since the last copy: the frame
    /// then waits for the image that will change something.
    fn copier_cadre(
        &mut self,
        frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        tampon: WlBuffer,
        avec_dommages: bool,
    ) {
        use zwlr_screencopy_frame_v1::Error as ErreurCadre;
        let Some(cadre) = frame.data::<Cadre>() else {
            return;
        };
        if self
            .captures
            .copies
            .iter()
            .any(|copie| copie.frame == *frame)
        {
            frame.post_error(ErreurCadre::AlreadyUsed, "ce cadre a déjà reçu sa copie");
            return;
        }
        // A buffer we cannot even name is a client fault: the protocol error
        // says so, and the compositor carries on serving the others (QUA-3).
        match buffer_type(&tampon) {
            Some(BufferType::Shm | BufferType::Dma) => {}
            _ => {
                frame.post_error(ErreurCadre::InvalidBuffer, "tampon illisible");
                return;
            }
        }
        let copie = Copie {
            frame: frame.clone(),
            sortie: cadre.sortie.clone(),
            region: cadre.region,
            curseur: cadre.curseur,
            avec_dommages,
            tampon,
        };
        let connus = frame.client().and_then(|client| {
            let connus = self
                .captures
                .dommages
                .get(&(client.id(), copie.sortie.clone()));
            connus.cloned()
        });
        self.captures.copies.push(copie);
        if avec_dommages && connus.as_ref().is_some_and(Vec::is_empty) {
            // Nothing changed since the last copy: the frame waits for the
            // image that will bring damage.
            return;
        }
        self.servir_copie(frame, connus.as_deref());
    }

    /// Serves a screencopy frame: renders what its output shows now, lays it
    /// into the client's buffer, and tells it so. `dommages`, when given, is
    /// the real damage the waiting frame was served for; without it, a
    /// damage copy says the whole region (the buffer was rewritten whole).
    fn servir_copie(
        &mut self,
        frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        dommages: Option<&[Rectangle<i32, Tampon>]>,
    ) {
        let Some(position) = self
            .captures
            .copies
            .iter()
            .position(|copie| copie.frame == *frame)
        else {
            return;
        };
        let copie = self.captures.copies.swap_remove(position);
        let Some(rang) = self.rang_de_nom(&copie.sortie) else {
            // The output left: nothing to copy anymore.
            frame.failed();
            return;
        };
        let pleine = {
            let taille = self.sorties[rang].taille();
            Rectangle::from_size(Size::<i32, Tampon>::from((taille.w, taille.h)))
        };
        let region = copie.region.unwrap_or(pleine);
        let rendu = self.capture_pixels(rang, copie.curseur);
        let arrive = match (rendu, buffer_type(&copie.tampon)) {
            (Ok((taille, pixels)), Some(BufferType::Shm)) => {
                let (coupee, morceau) = recadrer(&pixels, taille, Some(region));
                coupee.size == region.size && ecrire_shm(&copie.tampon, region.size, &morceau)
            }
            (Ok(_), Some(BufferType::Dma)) if region == pleine => self
                .rendre_dans_dmabuf(rang, &copie.tampon, copie.curseur)
                .is_ok(),
            // A DMA-BUF for a region, or anything else: shared memory was
            // the honest path.
            _ => false,
        };
        if !arrive {
            frame.failed();
            return;
        }
        // No flag: the pixels are laid in the order of the buffer.
        frame.flags(zwlr_screencopy_frame_v1::Flags::empty());
        if copie.avec_dommages {
            let coupees: Vec<_> = dommages
                .map(|dommages| {
                    dommages
                        .iter()
                        .filter_map(|dommage| dommage.intersection(region))
                        .map(|dommage| Rectangle::new(dommage.loc - region.loc, dommage.size))
                        .collect()
                })
                .unwrap_or_else(|| vec![Rectangle::from_size(region.size)]);
            for dommage in coupees {
                frame.damage(
                    dommage.loc.x as u32,
                    dommage.loc.y as u32,
                    dommage.size.w as u32,
                    dommage.size.h as u32,
                );
            }
        }
        let (haut, bas, nanos) = horodatage(self.demarrage.elapsed());
        frame.ready(haut, bas, nanos);
        // The damage counts again from here: the next copy waits for the
        // change that comes after this one.
        if copie.avec_dommages
            && let Some(client) = frame.client()
        {
            self.captures
                .dommages
                .insert((client.id(), copie.sortie), Vec::new());
        }
    }

    /// Serves the screencopy frames waiting for damage on this output: the
    /// image that brought the damage is the one they get. The damage of the
    /// buffer is clipped to what each frame copies.
    pub fn serve_waiting_captures(&mut self, rang: usize, dommages: &[Rectangle<i32, Physical>]) {
        let Some(sortie) = self.sorties.get(rang) else {
            return;
        };
        let nom = sortie.nom();
        let dommages: Vec<_> = dommages
            .iter()
            .map(|dommage| en_tampon(sortie.on_panel(*dommage)))
            .collect();
        if dommages.is_empty() {
            return;
        }
        self.output_changed(&nom, false);
        for ((_, sortie), connus) in &mut self.captures.dommages {
            if *sortie == nom {
                connus.extend(&dommages);
                // A client that does not come back does not pile them up.
                if connus.len() > 32 {
                    *connus = connus
                        .iter()
                        .copied()
                        .reduce(Rectangle::merge)
                        .into_iter()
                        .collect();
                }
            }
        }
        let a_servir: Vec<_> = self
            .captures
            .copies
            .iter()
            .filter(|copie| copie.avec_dommages && copie.sortie == nom)
            .map(|copie| copie.frame.clone())
            .collect();
        for frame in a_servir {
            self.servir_copie(&frame, Some(&dommages));
        }
    }

    /// Renders what this output shows into a DMA-BUF handed over by a
    /// client: the same scene, with the client's image bound as the target.
    /// The image must be the size of the output's buffer, and plain: a
    /// turned copy or a region goes through shared memory instead.
    fn rendre_dans_dmabuf(&mut self, rang: usize, tampon: &WlBuffer, curseur: bool) -> Result<()> {
        let sortie = self.sorties.get(rang).context("écran de capture parti")?;
        if sortie.transform() != Transform::Normal {
            bail!("copie dmabuf d'un écran tourné : non servi");
        }
        let mut dmabuf = get_dmabuf(tampon)
            .map_err(|erreur| anyhow!("dmabuf illisible : {erreur}"))?
            .clone();
        let taille_dmabuf = dmabuf.size();
        let taille_sortie = sortie.taille();
        if (taille_dmabuf.w, taille_dmabuf.h) != (taille_sortie.w, taille_sortie.h) {
            bail!("le dmabuf n'a pas la taille de l'écran");
        }
        let vue = self.camera_of(rang);
        let couches = self.layers_of(rang);
        let recul = self.stepped_back(rang);
        let sous_souris = rang == self.mouse_output();
        let annonce = if rang == 0 {
            self.annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(crate::annonce::Annonce::drawing)
        } else {
            None
        };
        let (taille, echelle, transform) = {
            let une = &self.sorties[rang];
            (une.vue_pixels(), une.echelle(), une.transform())
        };
        let traces = self.traces(rang, recul.as_ref());
        let scene = crate::rendu::Scene::de_capture(
            &self.espace,
            &self.fenetres,
            &self.veilleuses,
            &self.departs,
            &self.fond[rang],
            self.sorties[rang].rang,
            self.habillage.as_ref(),
            recul
                .as_ref()
                .map_or(&self.configuration.reglages.decor, |recul| &recul.decor),
            recul.as_ref(),
            &self.configuration.reglages.animations,
            annonce,
            &traces,
            couches,
            self.candidates(),
            self.verrouille,
            self.lock_surface_of(rang),
            taille,
            vue,
            echelle,
        );
        // The screen shows the magnified view when the lens stands (A11Y-1):
        // a capture of the output under the mouse reads the same image.
        let recadrage = (sous_souris && self.zoom.actif()).then(|| self.recadrage_zoom(taille));
        let moteur = self.surface.renderer();
        let mut cible = moteur.bind(&mut dmabuf)?;
        let dessine = (curseur && sous_souris)
            .then_some(self.curseur.as_mut())
            .flatten();
        crate::rendu::rendre_capture(
            &scene, dessine, taille, echelle, transform, moteur, &mut cible, recadrage,
        )
    }
}

/// The ext-image-capture-source and ext-image-copy-capture families, served
/// by Smithay: the sources say what they aim at, the sessions keep the
/// buffer constraints, the frames get their pixels at the capture request.
impl ImageCaptureSourceHandler for Kinesis {
    fn source_destroyed(&mut self, _: ImageCaptureSource) {}
}

impl OutputCaptureSourceHandler for Kinesis {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.captures.sources_sorties
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        source.user_data().insert_if_missing(|| SourceEcran {
            sortie: output.name(),
        });
    }
}

impl ToplevelCaptureSourceHandler for Kinesis {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.captures.sources_fenetres
    }

    fn toplevel_source_created(
        &mut self,
        source: ImageCaptureSource,
        toplevel: ForeignToplevelHandle,
    ) {
        if let Some(numero) = toplevel.user_data().get::<NumeroFenetre>() {
            source
                .user_data()
                .insert_if_missing(|| SourceFenetre { numero: numero.0 });
        }
    }
}

impl ImageCopyCaptureHandler for Kinesis {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.captures.copie
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        self.constraints_of(source)
    }

    fn new_session(&mut self, session: Session) {
        self.captures.partages.push(Partage {
            session,
            change: true,
            attente: None,
            servi: None,
        });
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let mut partages = self.captures.partages.iter_mut();
        // The turn of the loop that ends serves it.
        match partages.find(|partage| partage.session == *session) {
            Some(partage) => partage.attente = Some(frame),
            None => frame.fail(CaptureFailureReason::Stopped),
        }
    }

    fn cursor_capture_constraints(
        &mut self,
        _: &ImageCaptureSource,
        _: &WlPointer,
    ) -> Option<BufferConstraints> {
        // The cursors of the bench belong to the host session, or to no one:
        // no buffer of ours to hand over. The session answers `stopped`,
        // which is the honest absence; a real session would give the
        // compositor cursor of `curseur.rs`.
        None
    }
}

/// The screencopy global is laid down with the others.
pub fn create_screencopy_global(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<
        Kinesis,
        zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
        GestionScreencopy,
    >(3, GestionScreencopy)
}

/// A rectangle told in the coordinates of a capture buffer: the same
/// numbers, under the kind the protocols expect.
fn en_tampon(rect: Rectangle<i32, Physical>) -> Rectangle<i32, Tampon> {
    Rectangle::new(
        Point::from((rect.loc.x, rect.loc.y)),
        Size::from((rect.size.w, rect.size.h)),
    )
}

/// Cuts this rectangle out of a buffer of RGBA pixels. The rectangle that
/// goes past comes back clipped: what is copied is told apart from what was
/// wanted.
fn recadrer(
    pixels: &[u8],
    taille: Size<i32, Tampon>,
    region: Option<Rectangle<i32, Tampon>>,
) -> (Rectangle<i32, Tampon>, Vec<u8>) {
    let pleine = Rectangle::from_size(taille);
    let coupee = region
        .and_then(|region| region.intersection(pleine))
        .filter(|coupee| coupee.size.w > 0 && coupee.size.h > 0)
        .unwrap_or(pleine);
    let largeur = coupee.size.w as usize * 4;
    let mut morceau = vec![0u8; coupee.size.w as usize * coupee.size.h as usize * 4];
    for (rang, ligne) in (0..coupee.size.h).enumerate() {
        let depuis = ((coupee.loc.y + ligne) * taille.w + coupee.loc.x) as usize * 4;
        let vers = rang * largeur;
        morceau[vers..vers + largeur].copy_from_slice(&pixels[depuis..depuis + largeur]);
    }
    (coupee, morceau)
}

/// Lays RGBA pixels into a client's shared-memory buffer, row by row at the
/// buffer's stride. False when the buffer cannot hold them: the caller fails
/// the frame, and the compositor carries on.
fn ecrire_shm(tampon: &WlBuffer, taille: Size<i32, Tampon>, pixels: &[u8]) -> bool {
    if pixels.len() < taille.w as usize * taille.h as usize * 4 {
        return false;
    }
    let ligne = taille.w as usize * 4;
    with_buffer_contents_mut(tampon, |pointeur, longueur, donnees: BufferData| {
        if !matches!(
            donnees.format,
            wl_shm::Format::Abgr8888 | wl_shm::Format::Xbgr8888
        ) || donnees.width < taille.w
            || donnees.height < taille.h
        {
            return false;
        }
        for (rang, morceau) in pixels
            .chunks_exact(ligne)
            .take(taille.h as usize)
            .enumerate()
        {
            let depart = donnees.offset as usize + rang * donnees.stride as usize;
            if depart + ligne > longueur {
                return false;
            }
            // SAFETY: the bounds are checked just above; the pool stays
            // mapped for the duration of the closure, the way
            // `with_buffer_contents_mut` wants it; the client may touch the
            // same bytes too, which shared memory allows.
            #[allow(unsafe_code)]
            unsafe {
                std::ptr::copy_nonoverlapping(morceau.as_ptr(), pointeur.add(depart), ligne);
            }
        }
        true
    })
    .unwrap_or(false)
}

/// The timestamp of a copy: the protocol allows any offset, so we count from
/// the compositor's start. Given as the (high seconds, low seconds,
/// nanoseconds) triple the protocols carry.
fn horodatage(duree: Duration) -> (u32, u32, u32) {
    let secondes = duree.as_secs();
    (
        (secondes >> 32) as u32,
        (secondes & 0xFFFF_FFFF) as u32,
        duree.subsec_nanos(),
    )
}
