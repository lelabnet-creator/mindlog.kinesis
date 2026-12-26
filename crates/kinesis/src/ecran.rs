//! A real screen: Kinesis is the session, without a host compositor (DRM/KMS).
//!
//! Images are GL textures the screen reads directly. A card that cannot share
//! them gets a copy in memory. `libgbm`, the usual path, is written in C: we
//! do without it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::dumb::{DumbAllocator, DumbBuffer};
use smithay::backend::allocator::format::get_opaque;
use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier};
use smithay::backend::drm::dumb::{DumbFramebuffer, framebuffer_from_dumb_buffer};
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmSurface, PlaneConfig, PlaneState,
};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::Buffer as TamponClient;
use smithay::backend::renderer::{Bind, ExportMem};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::buffer::{Handle, PlanarBuffer};
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::connector::State;
use smithay::reexports::drm::control::property::Value as ValeurPropriete;
use smithay::reexports::drm::control::{
    AtomicCommitFlags, Device as _, FbCmd2Flags, Mode, ModeTypeFlags, connector, crtc, framebuffer,
};
use smithay::reexports::drm::{Device as _, DriverCapability};
use smithay::utils::{DeviceFd, Physical, Rectangle, Size, Transform};
use tracing::{debug, error, info, warn};

use crate::etat::Kinesis;
use crate::partage::export;
use crate::session::Acces;
use crate::surface::{FORMAT, texture};

/// The image shown, the one replacing it, the one being drawn.
const TAMPONS: usize = 3;

pub struct Ecran {
    surface: DrmSurface,
    peripherique: DrmDevice,
    mode: Mode,
    tampons: Vec<Tampon>,
    /// The image on screen, and the one waiting for the next scan.
    montree: Option<EnVol>,
    en_vol: Option<EnVol>,
    /// The signature of the cursor the image on screen carries: a flip
    /// that would draw the same one may go direct (AFF-4), since the
    /// screen then keeps showing this very cursor.
    montre: Option<u64>,
    /// The client framebuffers the screen accepted for direct scanout, by
    /// the handle of their first plane: one import per buffer, not per
    /// frame. Bounded: a client keeps a handful of buffers.
    lues: HashMap<Handle, Partagee>,
    /// The buffers the screen refused to read as is: trying them again at
    /// every commit would spend the card for nothing.
    refusees: HashSet<Handle>,
    /// Another console has the screen.
    endormi: bool,
    /// The `output-power` protocol put the screen at rest: no image is
    /// scanned out until the first input event.
    veille: bool,
    /// The kernel takes the asynchronous page flips (AFF-5): the atomic
    /// commit may be told not to wait for the scan. A screen on the legacy
    /// API, whose flips we leave to smithay, never says yes.
    dechirure_possible: bool,
    /// The variable refresh rate last asked of the screen (AFF-5), to ask
    /// only when the decision changes its mind.
    vrr_demande: Option<bool>,
}

struct Tampon {
    texture: GlesTexture,
    image: Image,
}

enum Image {
    /// The screen reads the texture.
    Partagee(Partagee),
    /// The screen reads a copy.
    Copiee {
        memoire: DumbBuffer,
        tampon: DumbFramebuffer,
    },
}

impl Image {
    fn framebuffer(&self) -> framebuffer::Handle {
        match self {
            Self::Partagee(partagee) => partagee.tampon,
            Self::Copiee { tampon, .. } => *tampon.as_ref(),
        }
    }
}

/// What the scan carries: a frame we drew, in one of our own buffers, or a
/// client's buffer read as is (AFF-4).
enum EnVol {
    Composee(usize),
    #[allow(dead_code)]
    Directe(Directe),
}

impl EnVol {
    /// The own buffer this flight occupies, if it is one of ours.
    fn composee(&self) -> Option<usize> {
        match self {
            Self::Composee(rang) => Some(*rang),
            Self::Directe(_) => None,
        }
    }
}

/// A client's buffer under the scan: the Wayland buffer is held until the
/// screen no longer reads it, so its client reuses it only then — Smithay
/// signals its release point (AFF-3) when the last holder lets go, which
/// happens here at the scan that replaced it.
struct Directe {
    /// Held, never read: keeping the buffer alive is the point.
    #[allow(dead_code)]
    garder: TamponClient,
}

impl Ecran {
    /// Takes the first plugged screen.
    pub fn open(
        boucle: &EventLoop<'static, Kinesis>,
        session: &mut Acces,
    ) -> Result<(Self, PathBuf)> {
        let mut cartes: Vec<_> = fs::read_dir("/dev/dri")
            .context("aucune carte d'affichage")?
            .filter_map(Result::ok)
            .map(|entree| entree.path())
            .filter(|chemin| {
                let nom = chemin.file_name().unwrap_or_default();
                nom.as_encoded_bytes().starts_with(b"card")
            })
            .collect();
        cartes.sort();
        for carte in cartes {
            match Self::open_device(session, &carte) {
                Ok((ecran, evenements)) => {
                    ecran.watch(boucle, evenements)?;
                    return Ok((ecran, carte));
                }
                Err(erreur) => warn!("{} : {erreur:#}", carte.display()),
            }
        }
        bail!("aucun écran utilisable")
    }

    fn open_device(session: &mut Acces, carte: &Path) -> Result<(Self, DrmDeviceNotifier)> {
        let acces = DrmDeviceFd::new(DeviceFd::from(session.open(carte)?));
        let (mut peripherique, evenements) = DrmDevice::new(acces, true)?;
        let (connecteur, mode, crtc) = pick_connector(&peripherique)?;
        let surface = peripherique.create_surface(crtc, mode, &[connecteur])?;
        let (largeur, hauteur) = mode.size();
        // The asynchronous page flips (AFF-5): the atomic commit the screen
        // runs may carry the ASYNC flag only if the kernel says it takes
        // one. A vrr the connector does not even name stays refused where
        // the decision asks for it.
        let dechirure_possible = peripherique
            .device_fd()
            .get_driver_capability(DriverCapability::AtomicASyncPageFlip)
            .is_ok_and(|prise| prise > 0);
        let vrr = surface.vrr_supported(connecteur);
        info!(
            carte = %carte.display(),
            largeur, hauteur,
            frequence = mode.vrefresh(),
            atomique = peripherique.is_atomic(),
            dechirure = dechirure_possible,
            vrr = ?vrr.as_ref().map(|soutien| format!("{soutien:?}")),
            "écran pris"
        );
        if let Err(erreur) = vrr {
            debug!("vrr inconnu : {erreur:#}");
        }
        let ecran = Self {
            surface,
            peripherique,
            mode,
            tampons: Vec::new(),
            montree: None,
            en_vol: None,
            montre: None,
            lues: HashMap::new(),
            refusees: HashSet::new(),
            endormi: false,
            veille: false,
            dechirure_possible,
            vrr_demande: None,
        };
        Ok((ecran, evenements))
    }

    fn watch(
        &self,
        boucle: &EventLoop<'static, Kinesis>,
        evenements: DrmDeviceNotifier,
    ) -> Result<()> {
        boucle
            .handle()
            .insert_source(evenements, |evenement, _, kinesis| match evenement {
                DrmEvent::VBlank(_) => {
                    if let Some(ecran) = kinesis.surface.screen() {
                        ecran.montree = ecran.en_vol.take();
                    }
                    kinesis.render_if_ready();
                }
                DrmEvent::Error(erreur) => error!("écran : {erreur}"),
            })
            .map_err(|erreur| erreur.error)
            .context("événements de l'écran")?;
        Ok(())
    }

    pub fn size(&self) -> Size<i32, Physical> {
        let (largeur, hauteur) = self.mode.size();
        (i32::from(largeur), i32::from(hauteur)).into()
    }

    /// The DRM device of the screen: the ioctls beside the display go
    /// through it, the timeline imports of the explicit sync among them.
    pub fn device_fd(&self) -> &DrmDeviceFd {
        self.peripherique.device_fd()
    }

    /// The refresh rate, in millihertz.
    pub fn refresh_rate(&self) -> i32 {
        i32::try_from(self.mode.vrefresh()).map_or(60_000, |hertz| hertz.saturating_mul(1000))
    }

    /// True if an image can leave now: the screen takes only one per scan.
    pub fn ready(&self) -> bool {
        !self.endormi && !self.veille && self.en_vol.is_none()
    }

    /// True while the screen is at rest (`output-power` Mode::Off): the
    /// CRTCs are off, nothing is scanned out.
    pub fn in_standby(&self) -> bool {
        self.veille
    }

    /// True if the screen is asleep, for a console switch or a suspension.
    pub fn is_asleep(&self) -> bool {
        self.endormi
    }

    /// Hands the screen over to another console.
    pub fn sleep(&mut self) {
        self.endormi = true;
        self.peripherique.pause();
    }

    /// The `output-power` protocol asked for rest: the CRTCs go off, and no
    /// image is drawn until the first input event brings the session back.
    /// Unlike a console switch, the device stays ours: the next image drawn
    /// turns the CRTCs on again.
    pub fn standby(&mut self) -> Result<()> {
        if self.veille {
            return Ok(());
        }
        // A flip promised now may never come: a CRTC that is off announces
        // no scan anymore.
        self.montree = None;
        self.en_vol = None;
        self.montre = None;
        self.veille = true;
        self.surface.clear().map_err(Into::into)
    }

    /// Takes the screen out of the `output-power` rest: the next image
    /// drawn turns the CRTCs on again.
    pub fn end_standby(&mut self) {
        self.veille = false;
    }

    /// Takes the screen back, whatever the other console did to it.
    pub fn wake(&mut self) -> Result<()> {
        self.peripherique.activate(false)?;
        self.surface.reset_state()?;
        // A page flip promised before the pause may never come.
        self.montree = None;
        self.en_vol = None;
        self.montre = None;
        self.endormi = false;
        // The card may have been reset behind our back while we slept: the
        // next draw rebuilds the images it scans out, and the framebuffers
        // it read directly are not to be trusted either.
        self.tampons.clear();
        self.lues.clear();
        self.refusees.clear();
        // What the reset state made of the vrr is unknown: ask again.
        self.vrr_demande = None;
        Ok(())
    }

    pub fn draw(
        &mut self,
        moteur: &mut GlesRenderer,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        if self.tampons.is_empty() {
            for _ in 0..TAMPONS {
                let tampon = self.create_buffer(moteur)?;
                self.tampons.push(tampon);
            }
            let copie = matches!(self.tampons[0].image, Image::Copiee { .. });
            info!(copie, "images de l'écran prêtes");
        }
        let pris = [
            self.montree.as_ref().and_then(EnVol::composee),
            self.en_vol.as_ref().and_then(EnVol::composee),
        ];
        let rang = (0..self.tampons.len())
            .find(|&rang| !pris.contains(&Some(rang)))
            .context("aucune image libre")?;
        let taille = self.size();
        let tampon = &mut self.tampons[rang];
        {
            let mut cible = moteur.bind(&mut tampon.texture)?;
            let Some(fini) = dessin(moteur, &mut cible)? else {
                return Ok(false);
            };
            fini.wait()?;
            if let Image::Copiee { memoire, .. } = &tampon.image {
                copy_to_memory(moteur, &cible, memoire, &self.surface, taille)?;
            }
        }
        let plan = plane_state(&self.surface, tampon.image.framebuffer(), taille);
        self.flip([plan])?;
        self.en_vol = Some(EnVol::Composee(rang));
        Ok(true)
    }

    /// Puts a client's dmabuf under the scan without drawing anything: the
    /// display engine reads the client's buffer itself, and Kinesis composes
    /// nothing (AFF-4). `garder` holds the Wayland buffer until the screen
    /// stops reading it: its client reuses it then, not before. The caller
    /// made sure the buffer covers the screen whole, is opaque, and that
    /// nothing has to be drawn above it. `dechirure` asks the asynchronous
    /// flip (AFF-5): the frame does not wait for its scan, the way a game
    /// that prefers tearing to latency asked. Returns whether it went that
    /// way: a screen that cannot, or a commit with more than the
    /// framebuffer to change, goes on waiting for its scan, and the frame
    /// stays direct, at its rhythm.
    pub fn flip_direct(
        &mut self,
        partage: &Dmabuf,
        garder: TamponClient,
        dechirure: bool,
    ) -> Result<bool> {
        let acces = self.peripherique.device_fd();
        let Some(premier) = partage.handles().next() else {
            bail!("dmabuf sans plan");
        };
        let poignee = acces.prime_fd_to_buffer(premier.as_fd())?;
        if self.refusees.contains(&poignee) {
            bail!("tampon déjà refusé par l'écran");
        }
        let image = match self.lues.get(&poignee) {
            Some(image) => image.tampon,
            None => {
                let image = Partagee::new(acces, partage)?;
                let essai = plane_state(&self.surface, image.tampon, self.size());
                if let Err(erreur) = self.surface.test_state([essai], true) {
                    self.refuser(poignee);
                    return Err(anyhow::anyhow!(erreur).context("écran : tampon non lisible"));
                }
                let tampon = image.tampon;
                if self.lues.len() >= 32 {
                    self.lues.clear();
                }
                self.lues.insert(poignee, image);
                tampon
            }
        };
        // The async flip only changes the framebuffer of the plane under
        // the scan; a commit that would carry more — a vrr in the wings —
        // goes through the ordinary path, and never tears.
        let parti = if dechirure && self.dechirure_possible && !self.surface.commit_pending() {
            match self.flip_async(image) {
                Ok(()) => Ok(true),
                Err(erreur) => {
                    info!("flip asynchrone refusé : {erreur:#} ; attente du balayage");
                    let plan = plane_state(&self.surface, image, self.size());
                    self.flip([plan]).map(|()| false)
                }
            }
        } else {
            let plan = plane_state(&self.surface, image, self.size());
            self.flip([plan]).map(|()| false)
        };
        if parti.is_err() {
            // Taken in test and refused in flight: it will refuse it again,
            // no reason to try at every commit.
            self.refuser(poignee);
            self.lues.remove(&poignee);
        } else {
            self.en_vol = Some(EnVol::Directe(Directe { garder }));
        }
        parti
    }

    /// The asynchronous page flip (AFF-5): the same atomic commit smithay
    /// would run, with the flag that says not to wait for the scan. Only
    /// the framebuffer changes — the plane keeps the rest of what stands on
    /// the screen — and the flag of the same event asks for the notice of
    /// the flip, so the flight is tracked like any other. Smithay has no
    /// ASYNC flag on its `page_flip` at our revision: this commit is
    /// written here by hand, on the very descriptor of the device.
    fn flip_async(&mut self, image: framebuffer::Handle) -> Result<()> {
        let acces = self.peripherique.device_fd();
        let plan = self.surface.plane();
        let proprietes = acces.get_properties(plan)?;
        let mut demande = AtomicModeReq::new();
        let mut trouve = false;
        for (poignee, _) in proprietes.iter() {
            let info = acces.get_property(*poignee)?;
            if info.name() == c"FB_ID" {
                demande.add_property(plan, *poignee, ValeurPropriete::Framebuffer(Some(image)));
                trouve = true;
                break;
            }
        }
        ensure!(trouve, "FB_ID introuvable sur le plan");
        acces
            .atomic_commit(
                AtomicCommitFlags::PAGE_FLIP_EVENT
                    | AtomicCommitFlags::PAGE_FLIP_ASYNC
                    | AtomicCommitFlags::NONBLOCK,
                demande,
            )
            .map_err(Into::into)
    }

    /// Asks the screen for the variable refresh rate (AFF-5). Returns
    /// whether the screen took it: smithay tests the change before keeping
    /// it, and a card that says no stays refused — the honest refusal, the
    /// bench or a plain screen reports. The change rides the next frame:
    /// smithay includes it in the following flip.
    pub fn regler_vrr(&mut self, voulu: bool) -> bool {
        if self.vrr_demande == Some(voulu) {
            return self.surface.vrr_enabled();
        }
        self.vrr_demande = Some(voulu);
        match self.surface.use_vrr(voulu) {
            Ok(()) => {
                info!(vrr = voulu, "écran : rythme variable demandé");
                true
            }
            Err(erreur) => {
                info!("vrr refusé par l'écran : {erreur:#}");
                false
            }
        }
    }

    /// What the screen says of the variable refresh rate it runs at (AFF-5).
    pub fn vrr_arme(&self) -> bool {
        self.surface.vrr_enabled()
    }

    /// True while the screen reads a client's buffer as is: Kinesis composes
    /// nothing.
    pub fn en_direct(&self) -> bool {
        matches!(self.montree, Some(EnVol::Directe(_)))
    }

    /// The signature of the cursor the image on screen carries.
    pub fn curseur_montre(&self) -> Option<u64> {
        self.montre
    }

    /// Notes the cursor signature of the frame that just left: the screen
    /// carries this cursor now.
    pub fn note_curseur(&mut self, signature: Option<u64>) {
        self.montre = signature;
    }

    /// The atomic commit that carries these plane states, with the notice
    /// of its scan.
    fn flip(&mut self, plans: [PlaneState<'static>; 1]) -> Result<()> {
        if self.surface.commit_pending() {
            self.surface.commit(plans, true)
        } else {
            self.surface.page_flip(plans, true)
        }
        .map_err(Into::into)
    }

    /// Remembers this buffer as one the screen refuses to read as is.
    fn refuser(&mut self, poignee: Handle) {
        if self.refusees.len() >= 128 {
            self.refusees.clear();
        }
        self.refusees.insert(poignee);
    }

    /// A texture the screen can show, directly if the card allows it.
    fn create_buffer(&self, moteur: &mut GlesRenderer) -> Result<Tampon> {
        let taille = self.size();
        // Not every screen reads both color orders.
        for format in [FORMAT, Fourcc::Argb8888] {
            match self.shared_buffer(moteur, format) {
                Ok(tampon) => return Ok(tampon),
                Err(erreur) => debug!(%format, "texture non montrable : {erreur:#}"),
            }
        }
        Ok(Tampon {
            texture: texture(moteur, FORMAT, taille)?,
            image: self.copied_buffer(taille)?,
        })
    }

    fn shared_buffer(&self, moteur: &mut GlesRenderer, format: Fourcc) -> Result<Tampon> {
        let taille = self.size();
        let texture = texture(moteur, format, taille)?;
        let partage = export(moteur, &texture, taille)?;
        let partagee = Partagee::new(self.peripherique.device_fd(), &partage)?;
        let plan = plane_state(&self.surface, partagee.tampon, taille);
        self.surface.test_state([plan], true)?;
        Ok(Tampon {
            texture,
            image: Image::Partagee(partagee),
        })
    }

    fn copied_buffer(&self, taille: Size<i32, Physical>) -> Result<Image> {
        let acces = self.peripherique.device_fd();
        let memoire = DumbAllocator::new(acces.clone()).create_buffer(
            u32::try_from(taille.w)?,
            u32::try_from(taille.h)?,
            Fourcc::Xrgb8888,
            &[Modifier::Linear],
        )?;
        let tampon = framebuffer_from_dumb_buffer(acces, &memoire, true)?;
        Ok(Image::Copiee { memoire, tampon })
    }
}

/// What the screen shows: this image, whole.
fn plane_state(
    surface: &DrmSurface,
    tampon: framebuffer::Handle,
    taille: Size<i32, Physical>,
) -> PlaneState<'static> {
    PlaneState {
        handle: surface.plane(),
        config: Some(PlaneConfig {
            src: Rectangle::from_size((f64::from(taille.w), f64::from(taille.h)).into()),
            dst: Rectangle::from_size(taille),
            transform: Transform::Normal,
            alpha: 1.0,
            damage_clips: None,
            fb: tampon,
            fence: None,
        }),
    }
}

/// Copies the drawn image into the memory the screen reads.
fn copy_to_memory(
    moteur: &mut GlesRenderer,
    cible: &GlesTarget<'_>,
    memoire: &DumbBuffer,
    surface: &DrmSurface,
    taille: Size<i32, Physical>,
) -> Result<()> {
    let entier = Rectangle::from_size((taille.w, taille.h).into());
    let copie = moteur.copy_framebuffer(cible, entier, Fourcc::Argb8888)?;
    let pixels = moteur.map_texture(&copie)?;
    let mut memoire = *memoire.handle();
    let pas = usize::try_from(smithay::reexports::drm::buffer::Buffer::pitch(&memoire))?;
    let mut vue = surface.map_dumb_buffer(&mut memoire)?;
    let ligne = usize::try_from(taille.w)? * 4;
    for (vers, depuis) in vue.chunks_exact_mut(pas).zip(pixels.chunks_exact(ligne)) {
        vers[..ligne].copy_from_slice(depuis);
    }
    Ok(())
}

/// The first plugged screen, its best mode, and what feeds it.
fn pick_connector(peripherique: &DrmDevice) -> Result<(connector::Handle, Mode, crtc::Handle)> {
    let ressources = peripherique.resource_handles()?;
    for &poignee in ressources.connectors() {
        let connecteur = peripherique.get_connector(poignee, true)?;
        if connecteur.state() != State::Connected {
            continue;
        }
        let modes = connecteur.modes();
        let prefere = modes
            .iter()
            .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED));
        let Some(mode) = prefere.or(modes.first()) else {
            continue;
        };
        for &encodeur in connecteur.encoders() {
            let possibles = peripherique.get_encoder(encodeur)?.possible_crtcs();
            if let Some(&crtc) = ressources.filter_crtcs(possibles).first() {
                return Ok((poignee, *mode, crtc));
            }
        }
    }
    bail!("aucun écran branché")
}

/// A texture known of the screen.
struct Partagee {
    acces: DrmDeviceFd,
    tampon: framebuffer::Handle,
}

impl Partagee {
    fn new(acces: &DrmDeviceFd, partage: &Dmabuf) -> Result<Self> {
        let mut plans = Plans {
            taille: (partage.width(), partage.height()),
            format: get_opaque(partage.format().code).unwrap_or(partage.format().code),
            modificateur: partage.format().modifier,
            pas: [0; 4],
            debuts: [0; 4],
            poignees: [None; 4],
        };
        ensure!(partage.num_planes() <= 4, "trop de plans");
        let description = partage
            .handles()
            .zip(partage.strides())
            .zip(partage.offsets());
        let mut resultat = Ok(());
        for (rang, ((plan, pas), debut)) in description.enumerate() {
            match acces.prime_fd_to_buffer(plan.as_fd()) {
                Ok(poignee) => plans.poignees[rang] = Some(poignee),
                Err(erreur) => {
                    resultat = Err(erreur);
                    break;
                }
            }
            plans.pas[rang] = pas;
            plans.debuts[rang] = debut;
        }
        let tampon = resultat.and_then(|()| {
            if plans.modificateur == Modifier::Invalid {
                return acces.add_planar_framebuffer(&plans, FbCmd2Flags::empty());
            }
            let essai = acces.add_planar_framebuffer(&plans, FbCmd2Flags::MODIFIERS);
            if essai.is_err() && plans.modificateur == Modifier::Linear {
                // A card without modifiers still reads linear images.
                plans.modificateur = Modifier::Invalid;
                return acces.add_planar_framebuffer(&plans, FbCmd2Flags::empty());
            }
            essai
        });
        // The buffer keeps the memory: the handles are of no use anymore. Two
        // planes can share the same one, to close only once.
        for rang in 0..4 {
            if let Some(poignee) = plans.poignees[rang]
                && !plans.poignees[..rang].contains(&Some(poignee))
            {
                let _ = acces.close_buffer(poignee);
            }
        }
        Ok(Self {
            acces: acces.clone(),
            tampon: tampon.context("image refusée par l'écran")?,
        })
    }
}

impl Drop for Partagee {
    fn drop(&mut self) {
        let _ = self.acces.destroy_framebuffer(self.tampon);
    }
}

struct Plans {
    taille: (u32, u32),
    /// The format of the textures, without its transparency: the screen has
    /// nothing underneath.
    format: Fourcc,
    modificateur: Modifier,
    pas: [u32; 4],
    debuts: [u32; 4],
    poignees: [Option<Handle>; 4],
}

impl PlanarBuffer for Plans {
    fn size(&self) -> (u32, u32) {
        self.taille
    }

    fn format(&self) -> Fourcc {
        self.format
    }

    fn modifier(&self) -> Option<Modifier> {
        (self.modificateur != Modifier::Invalid).then_some(self.modificateur)
    }

    fn pitches(&self) -> [u32; 4] {
        self.pas
    }

    fn handles(&self) -> [Option<Handle>; 4] {
        self.poignees
    }

    fn offsets(&self) -> [u32; 4] {
        self.debuts
    }
}
