//! Un écran réel : Kinesis est la session, sans compositeur hôte (DRM/KMS).
//!
//! Les images sont des textures GL que l'écran lit directement. Une carte qui
//! ne sait pas les partager reçoit une copie en mémoire. `libgbm`, le chemin
//! habituel, est écrit en C : on s'en passe.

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
use smithay::backend::renderer::{Bind, ExportMem};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::buffer::{Handle, PlanarBuffer};
use smithay::reexports::drm::control::connector::State;
use smithay::reexports::drm::control::{
    Device as _, FbCmd2Flags, Mode, ModeTypeFlags, connector, crtc, framebuffer,
};
use smithay::utils::{DeviceFd, Physical, Rectangle, Size, Transform};
use tracing::{debug, error, info, warn};

use crate::etat::Kinesis;
use crate::partage::exporter;
use crate::session::Acces;
use crate::surface::{FORMAT, texture};

/// L'image montrée, celle qui la remplace, celle qu'on dessine.
const TAMPONS: usize = 3;

pub struct Ecran {
    surface: DrmSurface,
    peripherique: DrmDevice,
    mode: Mode,
    tampons: Vec<Tampon>,
    /// L'image à l'écran, et celle qui attend le prochain balayage.
    montree: Option<usize>,
    en_vol: Option<usize>,
    /// Une autre console a l'écran.
    endormi: bool,
}

struct Tampon {
    texture: GlesTexture,
    image: Image,
}

enum Image {
    /// L'écran lit la texture.
    Partagee(Partagee),
    /// L'écran lit une copie.
    Copiee {
        memoire: DumbBuffer,
        tampon: DumbFramebuffer,
    },
}

impl Image {
    fn tampon(&self) -> framebuffer::Handle {
        match self {
            Self::Partagee(partagee) => partagee.tampon,
            Self::Copiee { tampon, .. } => *tampon.as_ref(),
        }
    }
}

impl Ecran {
    /// Prend le premier écran branché.
    pub fn ouvrir(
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
            match Self::prendre(session, &carte) {
                Ok((ecran, evenements)) => {
                    ecran.suivre(boucle, evenements)?;
                    return Ok((ecran, carte));
                }
                Err(erreur) => warn!("{} : {erreur:#}", carte.display()),
            }
        }
        bail!("aucun écran utilisable")
    }

    fn prendre(session: &mut Acces, carte: &Path) -> Result<(Self, DrmDeviceNotifier)> {
        let acces = DrmDeviceFd::new(DeviceFd::from(session.ouvrir(carte)?));
        let (mut peripherique, evenements) = DrmDevice::new(acces, true)?;
        let (connecteur, mode, crtc) = choisir(&peripherique)?;
        let surface = peripherique.create_surface(crtc, mode, &[connecteur])?;
        let (largeur, hauteur) = mode.size();
        info!(
            carte = %carte.display(),
            largeur, hauteur,
            frequence = mode.vrefresh(),
            atomique = peripherique.is_atomic(),
            "écran pris"
        );
        let ecran = Self {
            surface,
            peripherique,
            mode,
            tampons: Vec::new(),
            montree: None,
            en_vol: None,
            endormi: false,
        };
        Ok((ecran, evenements))
    }

    fn suivre(
        &self,
        boucle: &EventLoop<'static, Kinesis>,
        evenements: DrmDeviceNotifier,
    ) -> Result<()> {
        boucle
            .handle()
            .insert_source(evenements, |evenement, _, kinesis| match evenement {
                DrmEvent::VBlank(_) => {
                    if let Some(ecran) = kinesis.surface.ecran() {
                        ecran.montree = ecran.en_vol.take();
                    }
                    kinesis.image_voulue();
                }
                DrmEvent::Error(erreur) => error!("écran : {erreur}"),
            })
            .map_err(|erreur| erreur.error)
            .context("événements de l'écran")?;
        Ok(())
    }

    pub fn taille(&self) -> Size<i32, Physical> {
        let (largeur, hauteur) = self.mode.size();
        (i32::from(largeur), i32::from(hauteur)).into()
    }

    /// La fréquence, en millihertz.
    pub fn frequence(&self) -> i32 {
        i32::try_from(self.mode.vrefresh()).map_or(60_000, |hertz| hertz.saturating_mul(1000))
    }

    /// Vrai si une image peut partir maintenant : l'écran n'en prend qu'une
    /// par balayage.
    pub fn pret(&self) -> bool {
        !self.endormi && self.en_vol.is_none()
    }

    /// Rend l'écran à une autre console.
    pub fn endormir(&mut self) {
        self.endormi = true;
        self.peripherique.pause();
    }

    /// Reprend l'écran, quoi que l'autre console en ait fait.
    pub fn reveiller(&mut self) -> Result<()> {
        self.peripherique.activate(false)?;
        self.surface.reset_state()?;
        // Un balayage promis avant la pause peut ne jamais venir.
        self.montree = None;
        self.en_vol = None;
        self.endormi = false;
        Ok(())
    }

    pub fn dessiner(
        &mut self,
        moteur: &mut GlesRenderer,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        if self.tampons.is_empty() {
            for _ in 0..TAMPONS {
                let tampon = self.tampon(moteur)?;
                self.tampons.push(tampon);
            }
            let copie = matches!(self.tampons[0].image, Image::Copiee { .. });
            info!(copie, "images de l'écran prêtes");
        }
        let pris = [self.montree, self.en_vol];
        let rang = (0..self.tampons.len())
            .find(|&rang| !pris.contains(&Some(rang)))
            .context("aucune image libre")?;
        let taille = self.taille();
        let tampon = &mut self.tampons[rang];
        {
            let mut cible = moteur.bind(&mut tampon.texture)?;
            let Some(fini) = dessin(moteur, &mut cible)? else {
                return Ok(false);
            };
            fini.wait()?;
            if let Image::Copiee { memoire, .. } = &tampon.image {
                copier(moteur, &cible, memoire, &self.surface, taille)?;
            }
        }
        let plan = plan(&self.surface, tampon.image.tampon(), taille);
        if self.surface.commit_pending() {
            self.surface.commit([plan], true)?;
        } else {
            self.surface.page_flip([plan], true)?;
        }
        self.en_vol = Some(rang);
        Ok(true)
    }

    /// Une texture que l'écran peut montrer, directement si la carte le permet.
    fn tampon(&self, moteur: &mut GlesRenderer) -> Result<Tampon> {
        let taille = self.taille();
        // Tous les écrans ne lisent pas les deux ordres de couleurs.
        for format in [FORMAT, Fourcc::Argb8888] {
            match self.partagee(moteur, format) {
                Ok(tampon) => return Ok(tampon),
                Err(erreur) => debug!(%format, "texture non montrable : {erreur:#}"),
            }
        }
        Ok(Tampon {
            texture: texture(moteur, FORMAT, taille)?,
            image: self.copie(taille)?,
        })
    }

    fn partagee(&self, moteur: &mut GlesRenderer, format: Fourcc) -> Result<Tampon> {
        let taille = self.taille();
        let texture = texture(moteur, format, taille)?;
        let partage = exporter(moteur, &texture, taille)?;
        let partagee = Partagee::new(self.peripherique.device_fd(), &partage)?;
        let plan = plan(&self.surface, partagee.tampon, taille);
        self.surface.test_state([plan], true)?;
        Ok(Tampon {
            texture,
            image: Image::Partagee(partagee),
        })
    }

    fn copie(&self, taille: Size<i32, Physical>) -> Result<Image> {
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

/// Ce que l'écran montre : cette image, en entier.
fn plan(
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

/// Recopie l'image dessinée dans la mémoire que lit l'écran.
fn copier(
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

/// Le premier écran branché, son meilleur mode, et de quoi l'alimenter.
fn choisir(peripherique: &DrmDevice) -> Result<(connector::Handle, Mode, crtc::Handle)> {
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

/// Une texture connue de l'écran.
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
                // Une carte sans modificateurs lit quand même les images linéaires.
                plans.modificateur = Modifier::Invalid;
                return acces.add_planar_framebuffer(&plans, FbCmd2Flags::empty());
            }
            essai
        });
        // Le tampon garde la mémoire : les poignées ne servent plus. Deux plans
        // peuvent partager la même, à ne rendre qu'une fois.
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
    /// Le format des textures, sans sa transparence : l'écran n'a rien dessous.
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
