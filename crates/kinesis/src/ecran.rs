//! A real screen: Kinesis is the session, without a host compositor (DRM/KMS).
//!
//! Images are GL textures the screen reads directly. A card that cannot share
//! them gets a copy in memory. `libgbm`, the usual path, is written in C: we
//! do without it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

use crate::moteur::{Cible, Moteur, Texture};
use anyhow::{Context, Result, bail, ensure};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::dumb::{DumbAllocator, DumbBuffer};
use smithay::backend::allocator::format::get_opaque;
use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier};
use smithay::backend::drm::dumb::{DumbFramebuffer, framebuffer_from_dumb_buffer};
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmSurface, PlaneConfig, PlaneState,
};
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
    property,
};
use smithay::reexports::drm::{Device as _, DriverCapability};
use smithay::utils::{DeviceFd, Physical, Rectangle, Size, Transform};
use tracing::{debug, error, info, warn};

use crate::etat::Kinesis;
use crate::hl::ModeEcran;
use crate::session::Acces;
use crate::surface::{DIX_BITS, FLOTTANT, FORMAT, texture};
use crate::tables::Table;

/// The image shown, the one replacing it, the one being drawn.
const TAMPONS: usize = 3;

pub struct Ecran {
    surface: DrmSurface,
    acces: DrmDeviceFd,
    fiche: Panneau,
    mode: Mode,
    /// The connector the screen shows through (AFF-6): the HDR properties
    /// the kernel names live on it, beside the ones of the plane the
    /// asynchronous flip of AFF-5 reads.
    connecteur: connector::Handle,
    tampons: Vec<Tampon>,
    /// How many images were composed for this screen: what says how old the
    /// one of a buffer is.
    composees: u64,
    /// The screen waits itself for the card to be done drawing.
    barriere: bool,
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
    /// Its cable was pulled, and no other screen is there.
    absent: bool,
    /// The kernel takes the asynchronous page flips (AFF-5): the atomic
    /// commit may be told not to wait for the scan. A screen on the legacy
    /// API, whose flips we leave to smithay, never says yes.
    dechirure_possible: bool,
    /// The variable refresh rate last asked of the screen (AFF-5), to ask
    /// only when the decision changes its mind.
    vrr_demande: Option<bool>,
    /// The bit depth the decision asks of the image (AFF-6), Hyprland's
    /// `bitdepth` monitor rule. 8 unless a rule said 10.
    profondeur_demandee: u8,
    /// The bit depth the image actually runs at: 10 only where the display
    /// engine took the wide format.
    profondeur: u8,
    /// The wide formats (AFF-6) the display engine accepted at the probe,
    /// the chosen one first when it is one of them. A format tested and
    /// refused is not here: the refusal is honest, the card said it.
    formats_larges: Vec<Fourcc>,
    /// True once the wide formats were probed: an empty list then means
    /// none was accepted, not that the probe did not run.
    sondee: bool,
    /// What the kernel says this screen can carry of the HDR (AFF-6).
    hdr: CapaciteHdr,
    /// The HDR metadata last asked of the screen (AFF-6), to ask only when
    /// the decision changes its mind.
    hdr_demande: Option<bool>,
    /// Whether the screen took the HDR metadata: true while it carries the
    /// one the decision asked for.
    hdr_armed: bool,
    /// The color table of its circuit (QUO-27); none, the card has none.
    couleurs: Option<TableCarte>,
}

/// Where a card takes the color table of a circuit, and its size.
struct TableCarte {
    propriete: property::Handle,
    niveaux: u32,
}

impl TableCarte {
    fn probe(acces: &DrmDeviceFd, crtc: crtc::Handle) -> Option<Self> {
        let (mut propriete, mut niveaux) = (None, 0);
        for (poignee, valeur) in acces.get_properties(crtc).ok()?.iter() {
            let info = acces.get_property(*poignee).ok()?;
            if info.name() == c"GAMMA_LUT" {
                propriete = Some(*poignee);
            } else if info.name() == c"GAMMA_LUT_SIZE" {
                niveaux = u32::try_from(*valeur).ok()?;
            }
        }
        let propriete = propriete.filter(|_| niveaux > 1)?;
        Some(Self { propriete, niveaux })
    }
}

struct Tampon {
    texture: Texture,
    image: Image,
    /// Which of the composed images it holds, if it holds one whole.
    tenue: Option<u64>,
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

/// The card of the session, and the screens it lights, in the order of the
/// outputs.
pub struct Carte {
    peripherique: DrmDevice,
    ecrans: Vec<Ecran>,
    /// Another console has the card.
    endormie: bool,
}

/// What a real screen says of itself.
#[derive(Debug, Clone, Default)]
pub struct Panneau {
    /// The name of its connector, `DP-4`: the one the monitor rules use.
    pub nom: String,
    pub fabricant: String,
    pub modele: String,
    pub serie: String,
    pub millimetres: (i32, i32),
    pub modes: Vec<smithay::output::Mode>,
}

impl Carte {
    /// Takes the first card with a plugged screen, and lights them all.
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
        for chemin in cartes {
            match Self::open_device(session, &chemin) {
                Ok((carte, evenements)) => {
                    watch(boucle, evenements)?;
                    return Ok((carte, chemin));
                }
                Err(erreur) => warn!("{} : {erreur:#}", chemin.display()),
            }
        }
        bail!("aucun écran utilisable")
    }

    fn open_device(session: &mut Acces, chemin: &Path) -> Result<(Self, DrmDeviceNotifier)> {
        let acces = DrmDeviceFd::new(DeviceFd::from(session.open(chemin)?));
        let (peripherique, evenements) = DrmDevice::new(acces, true)?;
        let mut carte = Self {
            peripherique,
            ecrans: Vec::new(),
            endormie: false,
        };
        for branche in carte.plugged(true)? {
            if let Err(erreur) = carte.light(&branche, None) {
                warn!("{branche} : {erreur:#}");
            }
        }
        ensure!(!carte.ecrans.is_empty(), "aucun écran branché");
        info!(carte = %chemin.display(), ecrans = carte.ecrans.len(), "carte prise");
        Ok((carte, evenements))
    }

    /// The connectors a screen is plugged in. `sonder` asks the cables, which
    /// takes a while; otherwise the kernel says what it knows.
    pub fn plugged(&self, sonder: bool) -> Result<Vec<connector::Info>> {
        let ressources = self.peripherique.resource_handles()?;
        let mut branches = Vec::new();
        for &poignee in ressources.connectors() {
            let connecteur = self.peripherique.get_connector(poignee, sonder)?;
            if connecteur.state() == State::Connected && !connecteur.modes().is_empty() {
                branches.push(connecteur);
            }
        }
        Ok(branches)
    }

    /// Lights the screen of this connector, after the others.
    pub fn light(&mut self, branche: &connector::Info, voulu: Option<&ModeEcran>) -> Result<()> {
        let mode = pick_mode(branche, voulu).context("aucun mode")?;
        let ressources = self.peripherique.resource_handles()?;
        let mut erreur = anyhow::anyhow!("plus de circuit libre");
        for &encodeur in branche.encoders() {
            let possibles = self.peripherique.get_encoder(encodeur)?.possible_crtcs();
            for crtc in ressources.filter_crtcs(possibles) {
                if self.ecrans.iter().any(|ecran| ecran.surface.crtc() == crtc) {
                    continue;
                }
                match Ecran::open(&mut self.peripherique, branche, mode, crtc) {
                    Ok(ecran) => {
                        self.ecrans.push(ecran);
                        return Ok(());
                    }
                    Err(refus) => erreur = refus,
                }
            }
        }
        Err(erreur)
    }

    pub fn screens(&self) -> &[Ecran] {
        &self.ecrans
    }

    pub fn screens_mut(&mut self) -> &mut [Ecran] {
        &mut self.ecrans
    }

    /// The rank of the screen lit on this connector.
    pub fn rank_of(&self, connecteur: connector::Handle) -> Option<usize> {
        self.ecrans
            .iter()
            .position(|ecran| ecran.connecteur == connecteur)
    }

    /// Turns this screen off for good: its output leaves.
    pub fn remove(&mut self, rang: usize) {
        self.ecrans.remove(rang);
    }

    /// The DRM device: the ioctls beside the display go through it, the
    /// timeline imports of the explicit sync among them.
    pub fn device_fd(&self) -> &DrmDeviceFd {
        self.peripherique.device_fd()
    }

    /// True if the card is asleep, for a console switch or a suspension.
    pub fn is_asleep(&self) -> bool {
        self.endormie
    }

    /// Hands the screens over to another console.
    pub fn sleep(&mut self) {
        self.endormie = true;
        for ecran in &mut self.ecrans {
            ecran.endormi = true;
        }
        self.peripherique.pause();
    }

    /// Takes the screens back, whatever the other console did to them.
    pub fn wake(&mut self) -> Result<()> {
        self.peripherique.activate(false)?;
        self.endormie = false;
        for ecran in &mut self.ecrans {
            ecran.wake()?;
        }
        Ok(())
    }
}

/// Each screen tells its own scans.
fn watch(boucle: &EventLoop<'static, Kinesis>, evenements: DrmDeviceNotifier) -> Result<()> {
    boucle
        .handle()
        .insert_source(evenements, |evenement, _, kinesis| match evenement {
            DrmEvent::VBlank(crtc) => {
                let ecrans = kinesis.surface.card().map(Carte::screens_mut);
                let ecrans = ecrans.unwrap_or_default().iter_mut();
                for ecran in ecrans.filter(|ecran| ecran.surface.crtc() == crtc) {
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

impl Ecran {
    fn open(
        peripherique: &mut DrmDevice,
        branche: &connector::Info,
        mode: Mode,
        crtc: crtc::Handle,
    ) -> Result<Self> {
        let connecteur = branche.handle();
        let surface = peripherique.create_surface(crtc, mode, &[connecteur])?;
        let atomique = !surface.is_legacy();
        let acces = peripherique.device_fd().clone();
        let (largeur, hauteur) = mode.size();
        // The asynchronous page flips (AFF-5): the atomic commit the screen
        // runs may carry the ASYNC flag only if the kernel says it takes
        // one. A vrr the connector does not even name stays refused where
        // the decision asks for it.
        let dechirure_possible = acces
            .get_driver_capability(DriverCapability::AtomicASyncPageFlip)
            .is_ok_and(|prise| prise > 0);
        let vrr = surface.vrr_supported(connecteur);
        let hdr = CapaciteHdr::probe(&acces, connecteur, crtc);
        let couleurs = TableCarte::probe(&acces, crtc);
        let fiche = describe(&acces, branche);
        info!(
            nom = fiche.nom,
            modele = fiche.modele,
            largeur, hauteur,
            frequence = mode.vrefresh(),
            atomique = peripherique.is_atomic(),
            dechirure = dechirure_possible,
            vrr = ?vrr.as_ref().map(|soutien| format!("{soutien:?}")),
            hdr_metadonnees = hdr.metadonnees_propriete.is_some(),
            hdr_colorspace = hdr.couleurs,
            hdr_max_bpc = hdr.max_bpc,
            table_de_couleurs = couleurs.as_ref().map_or(0, |table| table.niveaux),
            "écran pris"
        );
        if let Err(erreur) = vrr {
            debug!("vrr inconnu : {erreur:#}");
        }
        let mut ecran = Self {
            surface,
            acces,
            fiche,
            mode,
            connecteur,
            tampons: Vec::new(),
            composees: 0,
            barriere: atomique,
            montree: None,
            en_vol: None,
            montre: None,
            lues: HashMap::new(),
            refusees: HashSet::new(),
            endormi: false,
            veille: false,
            absent: false,
            dechirure_possible,
            vrr_demande: None,
            profondeur_demandee: 8,
            profondeur: 8,
            formats_larges: Vec::new(),
            sondee: false,
            hdr,
            hdr_demande: None,
            hdr_armed: false,
            couleurs,
        };
        // The circuit may keep the table of the screen, or of the compositor,
        // that had it before.
        ecran.set_table(None);
        Ok(ecran)
    }

    /// How many levels the color table of the card tells.
    pub fn table_size(&self) -> Option<u32> {
        self.couleurs.as_ref().map(|table| table.niveaux)
    }

    /// Has the card apply this color table, or none (QUO-27). False if it has
    /// no such thing, or refuses this one.
    pub fn set_table(&mut self, table: Option<&Table>) -> bool {
        let Some(TableCarte { propriete, .. }) = self.couleurs else {
            return false;
        };
        // The card is not ours for now: this comes with the wake-up.
        if self.endormi {
            return true;
        }
        let poser = || {
            let blob = match table {
                Some(table) => {
                    // `drm_color_lut`: red, green, blue, and nothing.
                    let niveaux = (0..table.len()).map(|rang| table.level(rang));
                    let mots = niveaux.flat_map(|[rouge, vert, bleu]| [rouge, vert, bleu, 0]);
                    let mut octets: Vec<u8> = mots.flat_map(u16::to_ne_bytes).collect();
                    drm_ffi::mode::create_property_blob(self.acces.as_fd(), &mut octets)?.blob_id
                }
                None => 0,
            };
            let pose = (self.acces).set_property(self.surface.crtc(), propriete, u64::from(blob));
            if blob != 0 {
                // The circuit holds it from now on.
                let _ = self.acces.destroy_property_blob(u64::from(blob));
            }
            pose
        };
        let pose: std::io::Result<()> = poser();
        if let Err(erreur) = &pose {
            warn!(nom = self.fiche.nom, "table de couleurs refusée : {erreur}");
        }
        pose.is_ok()
    }

    /// Follows its connector, plugged: back after an absence, or asked for
    /// another mode by its rule. A screen that no longer has its mode takes
    /// its preferred one.
    pub fn follow(&mut self, branche: &connector::Info, voulu: Option<&ModeEcran>) -> Result<()> {
        if self.absent {
            self.absent = false;
            self.fiche = describe(&self.acces, branche);
        }
        let mode = pick_mode(branche, voulu).context("aucun mode")?;
        if mode == self.mode {
            return Ok(());
        }
        self.surface.use_mode(mode)?;
        self.mode = mode;
        // The images are the size of the mode of before.
        self.tampons.clear();
        self.lues.clear();
        self.refusees.clear();
        info!(nom = self.fiche.nom, mode = ?mode.size(), "mode de l'écran changé");
        Ok(())
    }

    /// The last screen was unplugged: its output stays, dark, and lights up
    /// again with the first screen that comes.
    pub fn lose(&mut self) {
        if std::mem::replace(&mut self.absent, true) {
            return;
        }
        info!(nom = self.fiche.nom, "dernier écran débranché");
        self.forget_flights();
        if let Err(erreur) = self.surface.clear() {
            warn!("écran débranché : {erreur}");
        }
    }

    /// A flip promised to a circuit that went off may never come.
    fn forget_flights(&mut self) {
        self.montree = None;
        self.en_vol = None;
        self.montre = None;
    }

    /// True if this connector is its own.
    pub fn is_on(&self, connecteur: connector::Handle) -> bool {
        self.connecteur == connecteur
    }

    /// What the screen says of itself.
    pub fn panel(&self) -> &Panneau {
        &self.fiche
    }

    pub fn size(&self) -> Size<i32, Physical> {
        let (largeur, hauteur) = self.mode.size();
        (i32::from(largeur), i32::from(hauteur)).into()
    }

    /// The refresh rate, in millihertz.
    pub fn refresh_rate(&self) -> i32 {
        smithay::output::Mode::from(self.mode).refresh
    }

    /// True if an image can leave now: the screen takes only one per scan.
    pub fn ready(&self) -> bool {
        !self.endormi && !self.veille && !self.absent && self.en_vol.is_none()
    }

    /// True while the screen is at rest (`output-power` Mode::Off): the
    /// CRTCs are off, nothing is scanned out.
    pub fn in_standby(&self) -> bool {
        self.veille
    }

    /// The `output-power` protocol asked for rest: the CRTCs go off, and no
    /// image is drawn until the first input event brings the session back.
    /// Unlike a console switch, the device stays ours: the next image drawn
    /// turns the CRTCs on again.
    pub fn standby(&mut self) -> Result<()> {
        if self.veille {
            return Ok(());
        }
        self.forget_flights();
        self.veille = true;
        self.surface.clear().map_err(Into::into)
    }

    /// Takes the screen out of the `output-power` rest: the next image
    /// drawn turns the CRTCs on again.
    pub fn end_standby(&mut self) {
        self.veille = false;
    }

    /// Takes the screen back, whatever the other console did to it.
    fn wake(&mut self) -> Result<()> {
        self.surface.reset_state()?;
        self.forget_flights();
        self.endormi = false;
        // The card may have been reset behind our back while we slept: the
        // next draw rebuilds the images it scans out, and the framebuffers
        // it read directly are not to be trusted either.
        self.tampons.clear();
        self.lues.clear();
        self.refusees.clear();
        // What the reset state made of the vrr is unknown: ask again. The
        // card may have dropped the metadata with the rest: ask again too,
        // and probe the wide formats over.
        self.vrr_demande = None;
        self.hdr_demande = None;
        self.hdr_armed = false;
        self.sondee = false;
        self.formats_larges.clear();
        Ok(())
    }

    pub fn draw(
        &mut self,
        moteur: &mut Moteur,
        dessin: impl FnOnce(&mut Moteur, &mut Cible<'_>, usize) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        if self.tampons.is_empty() {
            for _ in 0..TAMPONS {
                let tampon = self.create_buffer(moteur)?;
                self.tampons.push(tampon);
            }
            let copie = matches!(self.tampons[0].image, Image::Copiee { .. });
            info!(
                copie,
                profondeur = self.profondeur,
                "images de l'écran prêtes"
            );
        }
        if !self.sondee {
            self.sonder_formats_larges(moteur);
        }
        let pris = [
            self.montree.as_ref().and_then(EnVol::composee),
            self.en_vol.as_ref().and_then(EnVol::composee),
        ];
        // The most recent of the free ones: the least to draw again.
        let rang = (0..self.tampons.len())
            .filter(|&rang| !pris.contains(&Some(rang)))
            .max_by_key(|&rang| self.tampons[rang].tenue)
            .context("aucune image libre")?;
        let taille = self.size();
        let tampon = &mut self.tampons[rang];
        // One for the image just before this one. A drawing that fails leaves
        // a buffer nobody can tell anything of.
        let tenue = tampon.tenue.take();
        let age = tenue.map_or(0, |tenue| self.composees - tenue + 1);
        let fini = {
            let mut cible = moteur.bind(&mut tampon.texture)?;
            let Some(fini) = dessin(moteur, &mut cible, age as usize)? else {
                tampon.tenue = tenue;
                return Ok(false);
            };
            self.composees += 1;
            tampon.tenue = Some(self.composees);
            if let Image::Copiee { memoire, .. } = &tampon.image {
                fini.wait()?;
                copy_to_memory(moteur, &cible, memoire, &self.surface, taille)?;
            }
            fini
        };
        let image = tampon.image.framebuffer();
        if !self.flip_when_drawn(image, &fini) {
            fini.wait()?;
            self.flip([plane_state(&self.surface, image, taille)])?;
        }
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
        let acces = &self.acces;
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
        let acces = &self.acces;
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

    /// The bit depth the image on this screen runs at (AFF-6): 10 only
    /// where the display engine took the wide format.
    pub fn profondeur(&self) -> u8 {
        self.profondeur
    }

    /// Asks this screen for the bit depth of its image (AFF-6), Hyprland's
    /// `bitdepth` monitor rule. The buffers already built carry the old
    /// depth: the next draw rebuilds them at the new one, where the card
    /// takes it — a card that refuses the wide format keeps the image in
    /// 8 bits, and the state says both.
    pub fn regler_profondeur(&mut self, dix_bits: bool) {
        let voulu = if dix_bits { 10 } else { 8 };
        if self.profondeur_demandee == voulu {
            return;
        }
        self.profondeur_demandee = voulu;
        self.tampons.clear();
        self.formats_larges.clear();
        self.sondee = false;
    }

    /// Asks the screen for the HDR metadata of its image (AFF-6). Returns
    /// whether it carries it: a screen without the `HDR_OUTPUT_METADATA`
    /// property — a plain SDR one, or any screen behind a card that builds
    /// none — stays refused, and the refusal is journaled. The metadata
    /// rides an atomic commit of its own, written on the device descriptor
    /// by hand the way the asynchronous flip of AFF-5 is: smithay's surface
    /// API builds no HDR property at the pinned revision.
    pub fn regler_hdr(&mut self, voulu: bool) -> bool {
        if self.hdr_demande == Some(voulu) {
            return self.hdr_armed;
        }
        // A commit already in flight owns the atomic state: two writers
        // would fight over it. The decision is asked again at the next
        // frame, the way the asynchronous flip of AFF-5 waits its turn.
        if self.surface.commit_pending() {
            return self.hdr_armed;
        }
        self.hdr_demande = Some(voulu);
        let Some(propriete) = self.hdr.metadonnees_propriete else {
            if voulu {
                info!("hdr demandé : l'écran n'a pas la propriété HDR_OUTPUT_METADATA");
            }
            self.hdr_armed = false;
            return false;
        };
        let metadonnees = MetadataHdr::of(voulu);
        match self.pose_metadonnees(propriete, &metadonnees) {
            Ok(()) => self.hdr_armed = voulu,
            Err(erreur) => {
                info!("métadonnées hdr refusées par l'écran : {erreur:#}");
                self.hdr_armed = false;
            }
        }
        self.hdr_armed
    }

    /// The atomic commit that carries the HDR metadata blob of the image
    /// (AFF-6): the connector property alone, the way Hyprland's
    /// `setHDRMetadata` rides its own commit. The caller kept the commit in
    /// flight clear.
    fn pose_metadonnees(
        &mut self,
        propriete: property::Handle,
        metadonnees: &MetadataHdr,
    ) -> Result<()> {
        let acces = &self.acces;
        let blob = acces.create_property_blob(metadonnees)?;
        let mut demande = AtomicModeReq::new();
        demande.add_property(self.connecteur, propriete, blob);
        acces
            .atomic_commit(AtomicCommitFlags::ALLOW_MODESET, demande)
            .map_err(Into::into)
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

    /// Hands over an image the card still draws, with the fence that says when
    /// it is done: the screen waits for it, and Kinesis goes on serving its
    /// clients meanwhile. False, the caller waits and flips by itself.
    fn flip_when_drawn(&mut self, image: framebuffer::Handle, fini: &SyncPoint) -> bool {
        if !self.barriere || self.surface.commit_pending() {
            return false;
        }
        // Drawn already, or no fence to give.
        let Some(barriere) = fini.export() else {
            return false;
        };
        let mut plan = plane_state(&self.surface, image, self.size());
        if let Some(config) = &mut plan.config {
            config.fence = Some(barriere.as_fd());
        }
        match self.surface.page_flip([plan], true) {
            Ok(()) => true,
            Err(erreur) => {
                info!(
                    nom = self.fiche.nom,
                    "barrière refusée par l'écran : {erreur}"
                );
                self.barriere = false;
                false
            }
        }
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
    fn create_buffer(&mut self, moteur: &mut Moteur) -> Result<Tampon> {
        let taille = self.size();
        let mut choix = FORMAT;
        // The depth the decision asked for first (AFF-6): ten bits, where a
        // rule said so and the display engine takes it. Then the 8-bit
        // orders — not every screen reads both color orders.
        let mut ordre: Vec<Fourcc> = vec![FORMAT, Fourcc::Argb8888];
        if self.profondeur_demandee == 10 {
            ordre.insert(0, DIX_BITS);
        }
        let mut tampon = None;
        for format in ordre {
            match self.shared_buffer(moteur, format) {
                Ok(trouve) => {
                    choix = format;
                    tampon = Some(trouve);
                    break;
                }
                Err(erreur) => debug!(%format, "texture non montrable : {erreur:#}"),
            }
        }
        if let Some(tampon) = tampon {
            self.profondeur = if choix == DIX_BITS { 10 } else { 8 };
            return Ok(tampon);
        }
        self.profondeur = 8;
        Ok(Tampon {
            texture: texture(moteur, FORMAT, taille)?,
            image: self.copied_buffer(taille)?,
            tenue: None,
        })
    }

    /// Probes the wide formats (AFF-6) the image is not already in: a
    /// screen-size buffer of each, offered to the display engine in a test
    /// commit, dropped right after — what the card accepts of 10 bits and
    /// half-float is recorded, what it refuses is said, without assuming
    /// either. The first draw runs this once; a real HDR screen reads its
    /// pixels elsewhere, PARITE.md carries the rest.
    fn sonder_formats_larges(&mut self, moteur: &mut Moteur) {
        for format in [DIX_BITS, FLOTTANT] {
            if format == self.format_en_place() || self.formats_larges.contains(&format) {
                continue;
            }
            let accepte = self.shared_buffer(moteur, format).map(drop).is_ok();
            if accepte {
                self.formats_larges.push(format);
            } else {
                debug!(%format, "format élargi refusé par l'écran");
            }
        }
        self.sondee = true;
        info!(
            profondeur = self.profondeur,
            ?self.formats_larges,
            "formats de l'écran sondés"
        );
    }

    /// The format the image in place is drawn in, from the depth the screen
    /// actually runs at.
    fn format_en_place(&self) -> Fourcc {
        if self.profondeur == 10 {
            DIX_BITS
        } else {
            FORMAT
        }
    }

    fn shared_buffer(&self, moteur: &mut Moteur, format: Fourcc) -> Result<Tampon> {
        let taille = self.size();
        // What this screen reads, and nothing else: the card knows more.
        let formats = self.surface.plane_info().formats.iter();
        let siens: Vec<_> = formats
            .filter(|lu| lu.code == format)
            .map(|lu| lu.modifier)
            .collect();
        let (texture, partage) = moteur.create_shared(format, taille, Some(&siens))?;
        let partagee = Partagee::new(&self.acces, &partage)?;
        let plan = plane_state(&self.surface, partagee.tampon, taille);
        self.surface.test_state([plan], true)?;
        Ok(Tampon {
            texture,
            image: Image::Partagee(partagee),
            tenue: None,
        })
    }

    fn copied_buffer(&self, taille: Size<i32, Physical>) -> Result<Image> {
        let acces = &self.acces;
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
fn plane_state<'a>(
    surface: &DrmSurface,
    tampon: framebuffer::Handle,
    taille: Size<i32, Physical>,
) -> PlaneState<'a> {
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
    moteur: &mut Moteur,
    cible: &Cible<'_>,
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

/// The mode this rule asks of this screen, or the one it prefers.
fn pick_mode(branche: &connector::Info, voulu: Option<&ModeEcran>) -> Option<Mode> {
    let modes = branche.modes();
    let cadence = |mode: &Mode| smithay::output::Mode::from(*mode).refresh;
    let surface = |mode: &Mode| u32::from(mode.size().0) * u32::from(mode.size().1);
    let trouve = match voulu {
        None | Some(ModeEcran::Demande("preferred")) => None,
        Some(ModeEcran::Demande("highres")) => {
            modes.iter().max_by_key(|m| (surface(m), cadence(m)))
        }
        Some(ModeEcran::Demande("highrr")) => modes.iter().max_by_key(|m| (cadence(m), surface(m))),
        Some(ModeEcran::Demande("maxwidth")) => {
            modes.iter().max_by_key(|m| (m.size().0, cadence(m)))
        }
        Some(ModeEcran::Fixe {
            taille,
            cadence: hertz,
        }) => {
            let siens = modes.iter().filter(|mode| {
                let (largeur, hauteur) = mode.size();
                (i32::from(largeur), i32::from(hauteur)) == *taille
            });
            match hertz {
                Some(hertz) => {
                    let voulue = (hertz * 1000.0).round() as i32;
                    siens.min_by_key(|mode| cadence(mode).abs_diff(voulue))
                }
                None => siens.max_by_key(|mode| cadence(mode)),
            }
        }
        Some(ModeEcran::Demande(_) | ModeEcran::Ligne(_)) => None,
    };
    if trouve.is_none() && matches!(voulu, Some(ModeEcran::Fixe { .. } | ModeEcran::Ligne(_))) {
        warn!("{branche} : mode {voulu:?} non servi, mode préféré");
    }
    let prefere = modes
        .iter()
        .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED));
    trouve.or(prefere).or(modes.first()).copied()
}

/// What this connector and the EDID of its screen say.
fn describe(acces: &DrmDeviceFd, branche: &connector::Info) -> Panneau {
    let edid = acces.get_properties(branche.handle()).ok().and_then(|p| {
        p.iter().find_map(|(poignee, valeur)| {
            let info = acces.get_property(*poignee).ok()?;
            let sien = info.name() == c"EDID" && *valeur != 0;
            sien.then(|| acces.get_property_blob(*valeur).ok())
                .flatten()
        })
    });
    let edid = edid.map(|octets| crate::edid::read(&octets));
    let (fabricant, modele, serie) = edid.unwrap_or_default();
    let (largeur, hauteur) = branche.size().unwrap_or_default();
    Panneau {
        nom: branche.to_string(),
        fabricant,
        modele,
        serie,
        millimetres: (largeur as i32, hauteur as i32),
        modes: branche.modes().iter().map(|mode| (*mode).into()).collect(),
    }
}

/// A texture known of the screen.
pub(crate) struct Partagee {
    acces: DrmDeviceFd,
    tampon: framebuffer::Handle,
}

impl Partagee {
    pub(crate) fn new(acces: &DrmDeviceFd, partage: &Dmabuf) -> Result<Self> {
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

/// What the kernel says this screen can carry of the HDR (AFF-6): the
/// properties the connector and the CRTC name. None of them exists on a
/// plain SDR screen — none of the three screens of this machine does — and
/// smithay at the pinned revision builds none into its surface API; the
/// write goes through the device descriptor by hand.
#[derive(Debug)]
pub struct CapaciteHdr {
    /// The connector carries the `HDR_OUTPUT_METADATA` property: the blob
    /// of the image metadata rides it, and this is its handle.
    metadonnees_propriete: Option<property::Handle>,
    /// The CRTC carries the `COLORSPACE` property. Read today: what value
    /// the card takes of it comes with a real HDR screen (PARITE.md).
    couleurs: bool,
    /// The connector carries the `max bpc` property: the bits per channel
    /// the cable carries can go beyond 8. Read today: the value written
    /// comes with the screen that wants it (PARITE.md).
    max_bpc: bool,
}

impl CapaciteHdr {
    /// Reads the HDR properties of this connector and its CRTC.
    fn probe(acces: &DrmDeviceFd, connecteur: connector::Handle, crtc: crtc::Handle) -> Self {
        let nommee = |poignee: &property::Handle, nom: &str| {
            acces
                .get_property(*poignee)
                .is_ok_and(|info| info.name().to_string_lossy() == nom)
        };
        let du_connecteur = |nom: &str| -> Option<property::Handle> {
            let proprietes = acces.get_properties(connecteur).ok()?;
            for (poignee, _) in proprietes.iter() {
                if nommee(poignee, nom) {
                    return Some(*poignee);
                }
            }
            None
        };
        let du_crtc = |nom: &str| {
            let Some(proprietes) = acces.get_properties(crtc).ok() else {
                return false;
            };
            proprietes.iter().any(|(poignee, _)| nommee(poignee, nom))
        };
        Self {
            metadonnees_propriete: du_connecteur("HDR_OUTPUT_METADATA"),
            couleurs: du_crtc("COLORSPACE"),
            max_bpc: du_connecteur("max bpc").is_some(),
        }
    }
}

/// The HDR metadata of the image (AFF-6), the `hdr_output_metadata` UAPI
/// struct the `HDR_OUTPUT_METADATA` property carries, written field for
/// field — smithay knows none of it. The shape of Hyprland's
/// `createHDRMetadata` is followed: a PQ transfer function on BT2020
/// primaries for the HDR side, and the empty metadata of an SDR image
/// otherwise.
#[repr(C)]
struct MetadataHdr {
    /// `HDMI_STATIC_METADATA_TYPE1`.
    metadata_type: u32,
    infoframe: InfoframeHdr,
}

/// `hdr_metadata_infoframe`: where the transfer function, the primaries
/// and the luminances of the image are told. The luminances are counted in
/// nits for the maxima, and in 0.0001 nits for the minimum.
#[repr(C)]
struct InfoframeHdr {
    /// 0 for an SDR image, 2 for SMPTE ST2084 (PQ). Hyprland maps its
    /// ST2084_PQ transfer function to this one, and sends HLG nowhere yet.
    eotf: u8,
    metadata_type: u8,
    /// The primaries of the display, in 0.00002 CIE 1931 coordinates.
    primaries: [[u16; 2]; 3],
    /// The white point, in the same units.
    white_point: [u16; 2],
    max_mastering_luminance: u16,
    min_mastering_luminance: u16,
    /// Unknown here: the content claims its own by the color-management
    /// protocol — not served at the pinned smithay revision — and Kinesis
    /// reads no EDID (PARITE.md).
    max_cll: u16,
    max_fall: u16,
}

impl MetadataHdr {
    /// The metadata of the image asked for: HDR, BT2020 with a PQ transfer
    /// function, or the empty one of an SDR image — the `NO_HDR_METADATA`
    /// of Hyprland, whose eotf of 0 tells the card to show it plain.
    fn of(voulu: bool) -> Self {
        let infoframe = if voulu {
            // BT2020 and D65, in 0.00002 units: the primaries the cm=hdr
            // rule of Hyprland means, the white point of an SDR white.
            InfoframeHdr {
                eotf: 2,
                metadata_type: 0,
                primaries: [[35400, 14600], [8500, 39850], [6550, 2300]],
                white_point: [15635, 16450],
                // The defaults of Hyprland's sdr luminances: the screen's
                // own come from its EDID, which Kinesis reads none of.
                max_mastering_luminance: 80,
                min_mastering_luminance: 2000,
                max_cll: 0,
                max_fall: 0,
            }
        } else {
            InfoframeHdr {
                eotf: 0,
                metadata_type: 0,
                primaries: [[0; 2]; 3],
                white_point: [0; 2],
                max_mastering_luminance: 0,
                min_mastering_luminance: 0,
                max_cll: 0,
                max_fall: 0,
            }
        };
        Self {
            metadata_type: 0,
            infoframe,
        }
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
