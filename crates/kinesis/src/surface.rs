//! Where Kinesis draws: a screen, the window of a host session, or memory.
//!
//! Without a window, everything else is the same: same clients, same images,
//! same captures. It is the mode of the automated tests.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::moteur::{self, Choix, Moteur, Texture};
use anyhow::Result;
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::DrmNode;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Offscreen, Texture as _};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::ping::{Ping, make_ping};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Size};
use tracing::{Level, enabled, error, trace};

use crate::ecran::{Carte, Ecran, Panneau};
use crate::etat::Kinesis;
use crate::hote::Hote;
use crate::session::Acces;

/// The format of the images of Kinesis.
pub const FORMAT: Fourcc = Fourcc::Abgr8888;

/// The wide formats of the images (AFF-6): ten bits per channel for the
/// wide-gamut screens (Hyprland's `bitdepth = 10` monitor rule renders its
/// output in `DRM_FORMAT_XRGB2101010`), and half-float for the HDR ones —
/// the image Kinesis composes into carries lights beyond white, the way the
/// P4 decision asks (docs/HDR.md): compose in floating 16 bits in linear
/// light, convert to the screen in one pass. Smithay's GLES renderer knows
/// both (`Abgr2101010` is `GL_RGB10_A2`, `Abgr16161616f` is `GL_RGBA16F`);
/// what a screen accepts of them is probed, not assumed.
pub const DIX_BITS: Fourcc = Fourcc::Abgr2101010;
pub const FLOTTANT: Fourcc = Fourcc::Abgr16161616f;

/// The shm formats Kinesis serves (AFF-6): the 8-bit orders, plus ten bits
/// and half-float — the ones smithay's GLES renderer uploads (its
/// `SUPPORTED_MEM_FORMATS_3`). What is advertised can be rendered, and the
/// buffers a client sends in one of them come as they are; what is not
/// here is refused cleanly, the client told so at its first buffer.
pub const FORMATS_SERVIS: &[Fourcc] = &[
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    DIX_BITS,
    Fourcc::Xbgr2101010,
    FLOTTANT,
    Fourcc::Xbgr16161616f,
];

pub struct Surface {
    moteur: Moteur,
    /// The card that shows, when Kinesis is the session.
    ecran: Option<PathBuf>,
    cible: Cible,
    reveil: Ping,
    /// The outputs whose image is asked for and not drawn yet, one bit each,
    /// by rank.
    voulues: Cell<u32>,
}

enum Cible {
    /// One screen per output, in the order of the outputs.
    Carte(Box<Carte>),
    Fenetre(Box<Hote>),
    /// One texture per output, in the order of the outputs.
    Memoire {
        textures: Vec<Memoire>,
        taille: Size<i32, Physical>,
        echelle: f64,
    },
}

/// The image of an output in memory.
struct Memoire {
    texture: Texture,
    /// It holds the last image drawn.
    tenue: bool,
}

impl Memoire {
    fn new(texture: Texture) -> Self {
        Self {
            texture,
            tenue: false,
        }
    }
}

impl Surface {
    /// The screens of the machine: Kinesis is the session.
    pub fn as_session(boucle: &EventLoop<'static, Kinesis>, session: &mut Acces) -> Result<Self> {
        let (carte, chemin) = Carte::open(boucle, session)?;
        let moteur = create_renderer(Some(&chemin))?;
        let mut surface = Self::with_target(boucle, moteur, Cible::Carte(Box::new(carte)))?;
        surface.ecran = Some(chemin);
        Ok(surface)
    }

    /// A window of the running Wayland session.
    pub fn in_window(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        let hote = Box::new(Hote::open(boucle)?);
        Self::with_target(boucle, create_renderer(None)?, Cible::Fenetre(hote))
    }

    /// A surface in memory, of this size: one texture per output.
    pub fn in_memory(
        boucle: &EventLoop<'static, Kinesis>,
        taille: Size<i32, Physical>,
        echelle: f64,
    ) -> Result<Self> {
        let mut moteur = create_renderer(None)?;
        let texture = texture(&mut moteur, FORMAT, taille)?;
        let cible = Cible::Memoire {
            textures: vec![Memoire::new(texture)],
            taille,
            echelle,
        };
        Self::with_target(boucle, moteur, cible)
    }

    fn with_target(
        boucle: &EventLoop<'static, Kinesis>,
        moteur: Moteur,
        cible: Cible,
    ) -> Result<Self> {
        let (reveil, source) = make_ping()?;
        let poignee = boucle.handle();
        boucle
            .handle()
            .insert_source(source, move |(), (), kinesis| {
                if !matches!(kinesis.surface.cible, Cible::Memoire { .. }) {
                    kinesis.render_if_ready();
                    return;
                }
                // In memory, at the pace of a 60 Hz screen.
                let minuterie = Timer::from_duration(Duration::from_micros(16_667));
                let _ = poignee.insert_source(minuterie, |_, (), kinesis| {
                    kinesis.render_if_ready();
                    TimeoutAction::Drop
                });
            })
            .map_err(|erreur| erreur.error)?;
        Ok(Self {
            moteur,
            cible,
            reveil,
            voulues: Cell::new(0),
            ecran: None,
        })
    }

    pub fn renderer(&mut self) -> &mut Moteur {
        &mut self.moteur
    }

    /// Draws with this renderer from now on. Before the first image only:
    /// what the other one holds is lost.
    pub fn change_renderer(&mut self, choix: Choix) -> Result<()> {
        let mut moteur = Moteur::new(choix, self.ecran.as_deref())?;
        if let Cible::Memoire { textures, .. } = &mut self.cible {
            for image in textures {
                let taille = (image.texture.size().w, image.texture.size().h).into();
                *image = Memoire::new(texture(&mut moteur, FORMAT, taille)?);
            }
        }
        self.moteur = moteur;
        Ok(())
    }

    /// The host window, if there is one.
    pub fn host(&mut self) -> Option<&mut Hote> {
        match &mut self.cible {
            Cible::Fenetre(hote) => Some(hote),
            _ => None,
        }
    }

    /// The card the images are made on; none when no card makes them.
    pub fn render_node(&mut self) -> Option<DrmNode> {
        self.moteur.render_node()
    }

    /// The card of the machine, if Kinesis is the session.
    pub fn card(&mut self) -> Option<&mut Carte> {
        match &mut self.cible {
            Cible::Carte(carte) => Some(carte),
            _ => None,
        }
    }

    /// The real screen of this output.
    pub fn screen(&mut self, rang: usize) -> Option<&mut Ecran> {
        self.card()?.screens_mut().get_mut(rang)
    }

    fn lit(&self, rang: usize) -> Option<&Ecran> {
        match &self.cible {
            Cible::Carte(carte) => carte.screens().get(rang),
            _ => None,
        }
    }

    /// What the real screen of this output says of itself.
    pub fn panel(&self, rang: usize) -> Option<&Panneau> {
        self.lit(rang).map(Ecran::panel)
    }

    /// How many outputs the target holds by itself.
    pub fn screen_count(&self) -> usize {
        match &self.cible {
            Cible::Carte(carte) => carte.screens().len(),
            _ => 1,
        }
    }

    /// True if an image can leave now for this output.
    fn ready(&self, rang: usize) -> bool {
        match &self.cible {
            Cible::Carte(_) => self.lit(rang).is_some_and(Ecran::ready),
            Cible::Fenetre(hote) => hote.ready(),
            Cible::Memoire { .. } => true,
        }
    }

    /// True while Kinesis draws into memory: the only mode where outputs come
    /// and go on request.
    pub fn en_memoire(&self) -> bool {
        matches!(self.cible, Cible::Memoire { .. })
    }

    /// True while this output's screen reads a client's buffer as is, and
    /// Kinesis composes nothing (AFF-4).
    pub fn en_direct(&self, rang: usize) -> bool {
        self.lit(rang).is_some_and(Ecran::en_direct)
    }

    /// One more empty image, for one more output.
    pub fn add_memory_texture(&mut self, taille: Size<i32, Physical>) -> Result<()> {
        if let Cible::Memoire { textures, .. } = &mut self.cible {
            let texture = texture(&mut self.moteur, FORMAT, taille)?;
            textures.push(Memoire::new(texture));
        }
        Ok(())
    }

    /// One image less: its output was unplugged, and its screen goes off.
    pub fn remove_image(&mut self, rang: usize) {
        match &mut self.cible {
            Cible::Memoire { textures, .. } => drop(textures.remove(rang)),
            Cible::Carte(carte) => carte.remove(rang),
            Cible::Fenetre(_) => {}
        }
    }

    /// How many levels the color table of this output tells (QUO-27).
    pub fn table_size(&self, rang: usize) -> u32 {
        let carte = self.lit(rang).and_then(Ecran::table_size);
        carte.unwrap_or(crate::tables::NIVEAUX)
    }

    /// The refresh rate of this output, in millihertz.
    pub fn refresh_rate(&self, rang: usize) -> i32 {
        self.lit(rang).map_or(60_000, Ecran::refresh_rate)
    }

    /// The size of the panel of this output.
    pub fn size(&self, rang: usize) -> Size<i32, Physical> {
        match &self.cible {
            Cible::Carte(_) => self.lit(rang).map(Ecran::size).unwrap_or_default(),
            Cible::Fenetre(hote) => hote.size(),
            Cible::Memoire { taille, .. } => *taille,
        }
    }

    pub fn scale(&self) -> f64 {
        match &self.cible {
            Cible::Fenetre(hote) => hote.scale(),
            Cible::Memoire { echelle, .. } => *echelle,
            Cible::Carte(_) => 1.0,
        }
    }

    /// Where Kinesis draws, in the words of Hyprland.
    pub fn backend_name(&self) -> &'static str {
        match &self.cible {
            Cible::Carte(_) => "drm",
            Cible::Fenetre(_) => "wayland",
            Cible::Memoire { .. } => "headless",
        }
    }

    /// Asks for an image of every output.
    pub fn request_redraw(&self) {
        self.request_redraw_on(u32::MAX);
    }

    /// Asks for an image of these outputs alone, one bit each, by rank.
    pub fn request_redraw_on(&self, sorties: u32) {
        let avant = self.voulues.get();
        if avant | sorties != avant {
            self.voulues.set(avant | sorties);
            self.reveil.ping();
        }
    }

    /// Shows the cursor asked for by a client.
    pub fn set_cursor(&self, image: &CursorImageStatus) {
        // In a window, it is the host session that draws the cursor.
        if let Cible::Fenetre(hote) = &self.cible {
            hote.set_cursor(image);
        }
    }

    /// Draws and shows the image of this output. Drawing is told how old the
    /// image it draws over is — one for the last, none for one it knows
    /// nothing of — and returns `None` if nothing changed. True if an image left.
    pub fn draw(
        &mut self,
        rang: usize,
        dessin: impl FnOnce(&mut Moteur, &mut moteur::Cible<'_>, usize) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        match &mut self.cible {
            Cible::Carte(carte) => match carte.screens_mut().get_mut(rang) {
                Some(ecran) => ecran.draw(&mut self.moteur, dessin),
                None => Ok(false),
            },
            Cible::Fenetre(hote) => hote.draw(&mut self.moteur, dessin),
            Cible::Memoire { textures, .. } => {
                let image = textures
                    .get_mut(rang)
                    .ok_or_else(|| anyhow::anyhow!("pas d'image pour la sortie {rang}"))?;
                let tenue = std::mem::take(&mut image.tenue);
                let mut tampon = self.moteur.bind(&mut image.texture)?;
                let debut = Instant::now();
                let fini = dessin(&mut self.moteur, &mut tampon, usize::from(tenue))?;
                // Waiting for the card costs the image its lead: only the
                // measures ask for it (docs/WGPU.md).
                if let Some(fini) = &fini
                    && enabled!(target: "kinesis::temps", Level::TRACE)
                {
                    self.moteur.flush();
                    let processeur = debut.elapsed().as_micros();
                    let _ = fini.wait();
                    let carte = debut.elapsed().as_micros();
                    trace!(target: "kinesis::temps", "image {processeur} {carte}");
                }
                image.tenue = tenue || fini.is_some();
                Ok(fini.is_some())
            }
        }
    }
}

impl Kinesis {
    /// Draws the asked-for images, as soon as each output can take its own:
    /// the screens do not scan together.
    pub fn render_if_ready(&mut self) {
        let voulues = self.surface.voulues.get();
        let rangs: Vec<usize> = (0..self.sorties.len().min(32))
            .filter(|&rang| voulues & (1 << rang) != 0 && self.surface.ready(rang))
            .collect();
        if rangs.is_empty() {
            return;
        }
        let servies = rangs.iter().fold(0, |bits, rang| bits | 1 << rang);
        self.surface.voulues.set(voulues & !servies);
        if let Err(erreur) = self.render_frame(&rangs) {
            error!("image perdue : {erreur:#}");
        }
    }
}

/// An empty image to draw into.
pub fn texture(
    moteur: &mut Moteur,
    format: Fourcc,
    taille: Size<i32, Physical>,
) -> Result<Texture> {
    Ok(moteur.create_buffer(format, (taille.w, taille.h).into())?)
}

/// Rendering by the card of this screen, or by the first one that answers.
pub(crate) fn create_renderer(ecran: Option<&Path>) -> Result<Moteur> {
    Moteur::new(Choix::imposed().unwrap_or_default(), ecran)
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Offscreen, Renderer};
    use smithay::utils::{Physical, Rectangle, Transform};

    use super::create_renderer;

    /// HDR asks for lights beyond white: GLES must keep them.
    #[test]
    fn gles_garde_les_lumieres_au_dela_du_blanc() {
        let mut moteur = create_renderer(None).unwrap();
        let mut texture: super::Texture = moteur
            .create_buffer(Fourcc::Abgr16161616f, (4, 4).into())
            .unwrap();
        let mut tampon = moteur.bind(&mut texture).unwrap();
        let mut image = moteur
            .render(&mut tampon, (4, 4).into(), Transform::Normal)
            .unwrap();
        let couleur = Color32F::new(4.0, 0.5, 0.0, 1.0);
        image
            .clear(couleur, &[Rectangle::from_size((4, 4).into())])
            .unwrap();
        image.finish().unwrap().wait().unwrap();
        let copie = moteur
            .copy_framebuffer(
                &tampon,
                Rectangle::from_size((4, 4).into()),
                Fourcc::Abgr16161616f,
            )
            .unwrap();
        // In 16-bit float: 4.0; 0.5; 0; 1.
        let attendu = [0x4400_u16, 0x3800, 0, 0x3c00].map(u16::to_ne_bytes);
        let pixels = moteur.map_texture(&copie).unwrap();
        assert_eq!(pixels[..8], *attendu.as_flattened());
    }

    /// Ten bits pass through untouched: two adjacent levels of the 1023 a
    /// 10-bit image holds stay distinct through the chain. An 8-bit squeeze
    /// somewhere — an import that quantizes, a target that rounds too early
    /// — would merge them (AFF-6).
    #[test]
    fn dix_bits_garde_ses_niveaux() {
        let mut moteur = create_renderer(None).unwrap();
        let mut texture: super::Texture = moteur
            .create_buffer(Fourcc::Abgr2101010, (4, 4).into())
            .unwrap();
        let mut tampon = moteur.bind(&mut texture).unwrap();
        let mut image = moteur
            .render(&mut tampon, (4, 4).into(), Transform::Normal)
            .unwrap();
        // Two greys one level apart, over the whole image: the level a
        // 10-bit screen shows of them is the one that went in.
        let bas = Color32F::new(100.0 / 1023.0, 100.0 / 1023.0, 100.0 / 1023.0, 1.0);
        image
            .clear(bas, &[Rectangle::from_size((4, 4).into())])
            .unwrap();
        image.finish().unwrap().wait().unwrap();
        let copie = moteur
            .copy_framebuffer(
                &tampon,
                Rectangle::from_size((4, 4).into()),
                Fourcc::Abgr2101010,
            )
            .unwrap();
        let pixels = moteur.map_texture(&copie).unwrap();
        let lu = u32::from_le_bytes(pixels[..4].try_into().unwrap());
        let rouge = lu & 0x3ff;
        assert_eq!(
            rouge,
            (100.0f32 / 1023.0 * 1023.0).round() as u32,
            "le niveau bas n'est pas revenu"
        );
        let mut texture_haut: super::Texture = moteur
            .create_buffer(Fourcc::Abgr2101010, (4, 4).into())
            .unwrap();
        let mut tampon_haut = moteur.bind(&mut texture_haut).unwrap();
        let mut image_haut = moteur
            .render(&mut tampon_haut, (4, 4).into(), Transform::Normal)
            .unwrap();
        let haut = Color32F::new(101.0 / 1023.0, 101.0 / 1023.0, 101.0 / 1023.0, 1.0);
        image_haut
            .clear(haut, &[Rectangle::from_size((4, 4).into())])
            .unwrap();
        image_haut.finish().unwrap().wait().unwrap();
        let copie_haut = moteur
            .copy_framebuffer(
                &tampon_haut,
                Rectangle::from_size((4, 4).into()),
                Fourcc::Abgr2101010,
            )
            .unwrap();
        let pixels_haut = moteur.map_texture(&copie_haut).unwrap();
        let lu_haut = u32::from_le_bytes(pixels_haut[..4].try_into().unwrap());
        assert_ne!(
            lu & 0x3ff,
            lu_haut & 0x3ff,
            "deux niveaux adjacents sur 10 bits se sont confondus"
        );
    }

    /// The one-pass conversion to the screen (P4): a floating image with
    /// lights beyond white lands on an 8-bit target in a single call, its
    /// over-white clamped where the screen expects it, not scaled, not
    /// wrapped (AFF-6).
    #[test]
    fn le_flottant_se_convertit_en_une_passe() {
        let mut moteur = create_renderer(None).unwrap();
        let mut texture: super::Texture = moteur
            .create_buffer(Fourcc::Abgr16161616f, (4, 4).into())
            .unwrap();
        let mut tampon = moteur.bind(&mut texture).unwrap();
        let mut image = moteur
            .render(&mut tampon, (4, 4).into(), Transform::Normal)
            .unwrap();
        image
            .clear(
                Color32F::new(4.0, 2.0, 0.5, 1.0),
                &[Rectangle::from_size((4, 4).into())],
            )
            .unwrap();
        image.finish().unwrap().wait().unwrap();
        // The screen side: the 8-bit image an SDR screen reads.
        let mut texture_ecran: super::Texture = moteur
            .create_buffer(Fourcc::Abgr8888, (4, 4).into())
            .unwrap();
        let mut ecran = moteur.bind(&mut texture_ecran).unwrap();
        // The conversion, in one pass: the floating image carried onto the
        // 8-bit one.
        let entier = Rectangle::<i32, Physical>::from_size((4, 4).into());
        let region = Rectangle::<i32, smithay::utils::Buffer>::from_size((4, 4).into());
        drop(tampon);
        let mut image = moteur
            .render(&mut ecran, entier.size, Transform::Normal)
            .unwrap();
        image
            .render_texture_from_to(
                &texture,
                region.to_f64(),
                entier,
                &[entier],
                &[],
                Transform::Normal,
                1.0,
                None,
                &[],
            )
            .unwrap();
        image.finish().unwrap().wait().unwrap();
        let copie = moteur
            .copy_framebuffer(&ecran, region, Fourcc::Abgr8888)
            .unwrap();
        let pixels = moteur.map_texture(&copie).unwrap();
        // R; G; B; A, little-endian, of the first pixel: the lights beyond
        // white are clamped to the full channel, the half one keeps its
        // value to the rounding of an 8-bit channel.
        let (rouge, verte, bleue, alpha) = (pixels[0], pixels[1], pixels[2], pixels[3]);
        assert_eq!((rouge, verte, alpha), (0xff, 0xff, 0xff), "lumière perdue");
        assert!(
            bleue.abs_diff(128) <= 1,
            "le demi-blanc dérivé : {bleue} au lieu de 128"
        );
    }
}
