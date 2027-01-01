//! The renderer of Kinesis: GLES, or wgpu on Vulkan (DISP-6, docs/WGPU.md).
//!
//! Everything above draws through [`Moteur`], and does not know which of the
//! two answers. GLES is the default; `render.backend = "wgpu"` asks for the
//! other, which gives way to GLES where Vulkan is missing. Both draw the same
//! image: `verification::moteurs` compares them, scene by scene.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use kinesis_gpu as gpu;
use serde::{Deserialize, Serialize};
use smithay::backend::SwapBuffersError;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Fourcc, Modifier};
use smithay::backend::drm::DrmNode;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesMapping, GlesPixelProgram, GlesRenderer, GlesTarget, GlesTexProgram,
    GlesTexture, Uniform, UniformName, UniformType, ffi,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{
    Bind, Color32F, ContextId, DebugFlags, ExportMem, Frame, ImportDma, ImportDmaWl, ImportMem,
    ImportMemWl, Offscreen, Renderer, RendererSuper, TextureFilter, TextureMapping,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::SurfaceData;
use tracing::{info, warn};

use crate::decor::Habillage;
use crate::etat::Kinesis;
use crate::rendu::Fond;

/// Environment variable that names the renderer, in the place of the
/// setting: for the tests, and for a session whose screen would stay black.
pub const VARIABLE: &str = "KINESIS_RENDU";

/// Which renderer is asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Choix {
    #[default]
    Gles,
    Wgpu,
}

impl Choix {
    pub fn from_name(nom: &str) -> Option<Self> {
        match nom {
            "gles" => Some(Self::Gles),
            "wgpu" => Some(Self::Wgpu),
            _ => None,
        }
    }

    /// The one the environment imposes.
    pub fn imposed() -> Option<Self> {
        Self::from_name(std::env::var(VARIABLE).ok()?.as_str())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Gles => "gles",
            Self::Wgpu => "wgpu",
        }
    }
}

/// A shader, written once for each renderer.
pub struct Nuance<'a> {
    pub glsl: &'a str,
    pub wgsl: &'a str,
    pub nombres: &'a [UniformName<'a>],
    /// The name of the second texture it reads, if it reads one.
    pub seconde: Option<&'a str>,
}

/// Reads the two twins of a shader.
#[macro_export]
macro_rules! nuance {
    ($nom:literal, $nombres:expr) => {
        $crate::nuance!($nom, $nombres, None)
    };
    ($nom:literal, $nombres:expr, $seconde:expr) => {
        $crate::moteur::Nuance {
            glsl: include_str!(concat!("../shaders/", $nom, ".frag")),
            wgsl: include_str!(concat!("../shaders/", $nom, ".wgsl")),
            nombres: $nombres,
            seconde: $seconde,
        }
    };
}

#[derive(Debug)]
pub enum Moteur {
    Gles(Box<GlesRenderer>),
    Wgpu(Box<gpu::Rendu>),
}

#[derive(Debug, Clone)]
pub enum Texture {
    Gles(GlesTexture),
    Wgpu(gpu::Texture),
}

#[derive(Debug)]
pub enum Cible<'a> {
    Gles(GlesTarget<'a>),
    Wgpu(gpu::Cible<'a>),
}

#[derive(Debug)]
pub enum Trame<'frame, 'buffer> {
    Gles(GlesFrame<'frame, 'buffer>),
    Wgpu(gpu::Trame<'frame, 'buffer>),
}

#[derive(Debug)]
pub enum Copie {
    Gles(GlesMapping),
    Wgpu(gpu::Copie),
}

/// A program that draws by itself: a shadow, a border.
#[derive(Debug, Clone)]
pub enum Trait {
    Gles(GlesPixelProgram),
    Wgpu(gpu::Programme),
}

/// A program a texture goes through.
#[derive(Debug, Clone)]
pub enum Passage {
    Gles(GlesTexProgram),
    Wgpu(gpu::Programme),
}

#[derive(Debug)]
pub enum Erreur {
    Gles(GlesError),
    Wgpu(gpu::Erreur),
    /// A texture of one renderer given to the other.
    Etrangere,
}

impl std::fmt::Display for Erreur {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gles(erreur) => erreur.fmt(f),
            Self::Wgpu(erreur) => erreur.fmt(f),
            Self::Etrangere => f.write_str("image d'un autre moteur de rendu"),
        }
    }
}

impl std::error::Error for Erreur {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Gles(erreur) => erreur.source(),
            Self::Wgpu(erreur) => erreur.source(),
            Self::Etrangere => None,
        }
    }
}

impl From<GlesError> for Erreur {
    fn from(erreur: GlesError) -> Self {
        Self::Gles(erreur)
    }
}

impl From<gpu::Erreur> for Erreur {
    fn from(erreur: gpu::Erreur) -> Self {
        Self::Wgpu(erreur)
    }
}

impl From<Erreur> for SwapBuffersError {
    fn from(erreur: Erreur) -> Self {
        match erreur {
            Erreur::Gles(erreur) => erreur.into(),
            Erreur::Wgpu(erreur) => erreur.into(),
            Erreur::Etrangere => Self::TemporaryFailure(Box::new(erreur)),
        }
    }
}

/// The same call on whichever renderer is there.
macro_rules! chacun {
    ($soi:expr, $lui:ident => $fait:expr) => {
        match $soi {
            Self::Gles($lui) => $fait,
            Self::Wgpu($lui) => $fait,
        }
    };
}

impl Moteur {
    /// The renderer asked for, on the card of this screen, or on the first
    /// one that answers.
    pub fn new(choix: Choix, ecran: Option<&Path>) -> Result<Self> {
        if choix == Choix::Wgpu {
            let noeud = ecran.and_then(|chemin| DrmNode::from_path(chemin).ok());
            let essai = gpu::Carte::open(noeud).and_then(|carte| Ok(gpu::Rendu::new(carte)?));
            match essai {
                Ok(rendu) => {
                    return Ok(Self::Wgpu(Box::new(rendu)).presented());
                }
                Err(erreur) => warn!("wgpu indisponible, rendu par GLES : {erreur:#}"),
            }
        }
        let mut cartes: Vec<_> = EGLDevice::enumerate()
            .context("cartes graphiques")?
            .collect();
        cartes.sort_by_key(|carte| {
            let chemin = carte.drm_device_path().ok();
            ecran.is_some() && chemin.as_deref() != ecran
        });
        cartes
            .into_iter()
            .find_map(|carte| gles_on(carte).ok())
            .map(|moteur| Self::Gles(Box::new(moteur)).presented())
            .context("aucune carte graphique utilisable")
    }

    /// Says in the journal who draws, and on which card.
    fn presented(self) -> Self {
        let noeud = self
            .render_node()
            .map_or_else(|| "sans carte".to_owned(), |noeud| noeud.to_string());
        info!("rendu par {} sur {noeud}", self.choice().name());
        self
    }

    /// Which of the two answers.
    pub fn choice(&self) -> Choix {
        match self {
            Self::Gles(_) => Choix::Gles,
            Self::Wgpu(_) => Choix::Wgpu,
        }
    }

    /// Sends what is drawn and waits for company (wgpu): before anything
    /// leaves for the clients, a buffer given back being theirs at once. GLES
    /// sends each image as it comes.
    pub fn flush(&mut self) {
        if let Self::Wgpu(moteur) = self {
            moteur.flush();
        }
    }

    /// The card the images are made on; none when no card makes them.
    pub fn render_node(&self) -> Option<DrmNode> {
        match self {
            Self::Gles(moteur) => {
                let carte = EGLDevice::device_for_display(moteur.egl_context().display()).ok()?;
                carte.try_get_render_node().ok().flatten()
            }
            Self::Wgpu(moteur) => moteur.card().node,
        }
    }

    /// The buffers of others it can draw into.
    pub fn render_formats(&self) -> &FormatSet {
        match self {
            Self::Gles(moteur) => moteur.egl_context().dmabuf_render_formats(),
            Self::Wgpu(moteur) => moteur.render_formats(),
        }
    }

    pub fn pixel_program(&mut self, nuance: &Nuance<'_>) -> Result<Trait, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => {
                Trait::Gles(moteur.compile_custom_pixel_shader(nuance.glsl, nuance.nombres)?)
            }
            Self::Wgpu(moteur) => Trait::Wgpu(moteur.pixel_program(nuance.wgsl, nuance.nombres)?),
        })
    }

    pub fn texture_program(&mut self, nuance: &Nuance<'_>) -> Result<Passage, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => {
                // For GLES, the second texture is the number of its unit.
                let mut nombres = nuance.nombres.to_vec();
                let seconde = nuance.seconde.iter();
                nombres.extend(seconde.map(|nom| UniformName::new(*nom, UniformType::_1i)));
                Passage::Gles(moteur.compile_custom_texture_shader(nuance.glsl, &nombres)?)
            }
            Self::Wgpu(moteur) => Passage::Wgpu(moteur.texture_program(
                nuance.wgsl,
                nuance.nombres,
                nuance.seconde,
            )?),
        })
    }

    /// Gives the next image the second texture its programs read, under the
    /// unit `1`.
    pub fn attach_second(
        &mut self,
        texture: &Texture,
        filtre: TextureFilter,
    ) -> Result<(), Erreur> {
        match (self, texture) {
            (Self::Gles(moteur), Texture::Gles(texture)) => {
                let nom = texture.tex_id();
                let filtre = match filtre {
                    TextureFilter::Linear => ffi::LINEAR,
                    TextureFilter::Nearest => ffi::NEAREST,
                };
                moteur.with_context(|gl| {
                    // Smithay draws from the first unit, and never touches
                    // this one. Without mipmaps, the default filter would
                    // read an opaque black everywhere.
                    // SAFETY: plain calls, on a texture of this context.
                    #[allow(unsafe_code)]
                    unsafe {
                        gl.ActiveTexture(ffi::TEXTURE1);
                        gl.BindTexture(ffi::TEXTURE_2D, nom);
                        for sens in [ffi::TEXTURE_MIN_FILTER, ffi::TEXTURE_MAG_FILTER] {
                            gl.TexParameteri(ffi::TEXTURE_2D, sens, filtre as i32);
                        }
                        gl.ActiveTexture(ffi::TEXTURE0);
                    }
                })?;
                Ok(())
            }
            (Self::Wgpu(moteur), Texture::Wgpu(texture)) => {
                moteur.attach_second(texture, filtre);
                Ok(())
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    /// Has the reads past the edges of this texture give its edges. wgpu
    /// always reads this way; a bare GLES texture repeats itself.
    pub fn clamp(&mut self, texture: &Texture) -> Result<(), Erreur> {
        if let (Self::Gles(moteur), Texture::Gles(texture)) = (self, texture) {
            let nom = texture.tex_id();
            moteur.with_context(|gl| {
                // SAFETY: plain calls, on a texture of this context.
                #[allow(unsafe_code)]
                unsafe {
                    gl.BindTexture(ffi::TEXTURE_2D, nom);
                    for sens in [ffi::TEXTURE_WRAP_S, ffi::TEXTURE_WRAP_T] {
                        gl.TexParameteri(ffi::TEXTURE_2D, sens, ffi::CLAMP_TO_EDGE as i32);
                    }
                    gl.BindTexture(ffi::TEXTURE_2D, 0);
                }
            })?;
        }
        Ok(())
    }

    /// A texture another program reads too: the host session, or the screen.
    /// `rangements`: those it reads; none, whatever the card likes.
    pub fn create_shared(
        &mut self,
        format: Fourcc,
        taille: Size<i32, Physical>,
        rangements: Option<&[Modifier]>,
    ) -> Result<(Texture, Dmabuf)> {
        match self {
            Self::Gles(moteur) => {
                let brute: GlesTexture =
                    moteur.create_buffer(format, (taille.w, taille.h).into())?;
                let partage = crate::partage::export(moteur, &brute, taille)?;
                Ok((Texture::Gles(brute), partage))
            }
            Self::Wgpu(moteur) => {
                let tous: Vec<Modifier>;
                let rangements = match rangements {
                    Some(rangements) => rangements,
                    None => {
                        let formats = moteur.render_formats().iter();
                        let siens = formats.filter(|un| un.code == format);
                        tous = siens.map(|un| un.modifier).collect();
                        &tous
                    }
                };
                let (texture, partage) = moteur.create_shared(format, taille, rangements)?;
                Ok((Texture::Wgpu(texture), partage))
            }
        }
    }
}

impl Kinesis {
    /// The setting changed once the session draws: the images of every client
    /// are on the card of the other one. It says when it will count.
    pub fn tell_renderer_waits(&mut self) {
        let choix = self.configuration.reglages.rendu.moteur;
        if !self.moteur_choisi || Choix::imposed().is_some() {
            return;
        }
        if choix == self.surface.renderer().choice() {
            return;
        }
        let texte = format!(
            "render.backend : {} dessinera à la prochaine session.",
            choix.name()
        );
        warn!("{texte}");
        self.show_notice(texte, [235, 190, 90], Some(Duration::from_secs(6)));
    }

    /// Takes the renderer the configuration asks for, which is read once
    /// everything is in place, and before anything shows.
    pub fn follow_renderer(&mut self) -> Result<()> {
        self.moteur_choisi = true;
        let choix = self.configuration.reglages.rendu.moteur;
        if Choix::imposed().is_some() || choix == self.surface.renderer().choice() {
            return Ok(());
        }
        self.surface.change_renderer(choix)?;
        if self.surface.renderer().choice() != choix {
            return Ok(());
        }
        // All that was made on the other one.
        let moteur = self.surface.renderer();
        for fond in &mut self.fond {
            *fond = Fond::new(moteur)?;
        }
        self.habillage = Habillage::new(moteur)
            .inspect_err(|erreur| warn!("décor indisponible : {erreur:#}"))
            .ok();
        let (etat, global) = crate::sortie::dmabuf(&self.affichage, &mut self.surface)?;
        let ancien = std::mem::replace(&mut self.dmabuf_global, global);
        let mut avant = std::mem::replace(&mut self.dmabuf, etat);
        avant.destroy_global::<Self>(&self.affichage, ancien);
        Ok(())
    }
}

/// GLES on this card.
pub(crate) fn gles_on(carte: EGLDevice) -> Result<GlesRenderer> {
    // SAFETY: the display is born of a card enumerated by EGL and lives as
    // long as the context; this context is current on no other thread.
    #[allow(unsafe_code)]
    let moteur = unsafe {
        let affichage = EGLDisplay::new(carte)?;
        GlesRenderer::new(EGLContext::new(&affichage)?)?
    };
    Ok(moteur)
}

macro_rules! image {
    ($sorte:ty) => {
        impl smithay::backend::renderer::Texture for $sorte {
            fn width(&self) -> u32 {
                chacun!(self, un => un.width())
            }

            fn height(&self) -> u32 {
                chacun!(self, un => un.height())
            }

            fn format(&self) -> Option<Fourcc> {
                chacun!(self, un => smithay::backend::renderer::Texture::format(un))
            }
        }
    };
}
image!(Texture);
image!(Cible<'_>);
image!(Copie);

impl TextureMapping for Copie {
    fn flipped(&self) -> bool {
        chacun!(self, un => un.flipped())
    }
}

impl RendererSuper for Moteur {
    type Error = Erreur;
    type TextureId = Texture;
    type Framebuffer<'a> = Cible<'a>;
    type Frame<'frame, 'buffer>
        = Trame<'frame, 'buffer>
    where
        'buffer: 'frame;
}

impl Renderer for Moteur {
    fn context_id(&self) -> ContextId<Texture> {
        chacun!(self, un => un.context_id().map())
    }

    fn downscale_filter(&mut self, filtre: TextureFilter) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.downscale_filter(filtre)?))
    }

    fn upscale_filter(&mut self, filtre: TextureFilter) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.upscale_filter(filtre)?))
    }

    fn set_debug_flags(&mut self, drapeaux: DebugFlags) {
        chacun!(self, un => un.set_debug_flags(drapeaux));
    }

    fn debug_flags(&self) -> DebugFlags {
        chacun!(self, un => un.debug_flags())
    }

    fn render<'frame, 'buffer>(
        &'frame mut self,
        cible: &'frame mut Cible<'buffer>,
        taille: Size<i32, Physical>,
        transform: Transform,
    ) -> Result<Trame<'frame, 'buffer>, Erreur>
    where
        'buffer: 'frame,
    {
        match (self, cible) {
            (Self::Gles(moteur), Cible::Gles(cible)) => {
                Ok(Trame::Gles(moteur.render(cible, taille, transform)?))
            }
            (Self::Wgpu(moteur), Cible::Wgpu(cible)) => {
                Ok(Trame::Wgpu(moteur.render(cible, taille, transform)?))
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    fn wait(&mut self, barriere: &SyncPoint) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.wait(barriere)?))
    }

    fn cleanup_texture_cache(&mut self) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.cleanup_texture_cache()?))
    }
}

impl Trame<'_, '_> {
    /// Draws a texture, through a program of ours if there is one.
    #[allow(clippy::too_many_arguments)]
    pub fn render_texture_from_to(
        &mut self,
        texture: &Texture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        transform: Transform,
        alpha: f32,
        passage: Option<&Passage>,
        nombres: &[Uniform<'_>],
    ) -> Result<(), Erreur> {
        match (self, texture) {
            (Self::Gles(trame), Texture::Gles(texture)) => {
                let passage = match passage {
                    None => None,
                    Some(Passage::Gles(passage)) => Some(passage),
                    Some(Passage::Wgpu(_)) => return Err(Erreur::Etrangere),
                };
                Ok(trame.render_texture_from_to(
                    texture, src, dst, degats, opaques, transform, alpha, passage, nombres,
                )?)
            }
            (Self::Wgpu(trame), Texture::Wgpu(texture)) => {
                let passage = match passage {
                    None => None,
                    Some(Passage::Wgpu(passage)) => Some(passage),
                    Some(Passage::Gles(_)) => return Err(Erreur::Etrangere),
                };
                Ok(trame.render_texture_from_to(
                    texture, src, dst, degats, opaques, transform, alpha, passage, nombres,
                )?)
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    /// Draws a program that reads no texture.
    #[allow(clippy::too_many_arguments)]
    pub fn render_pixel_shader_to(
        &mut self,
        dessin: &Trait,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        taille: Size<i32, Buffer>,
        degats: Option<&[Rectangle<i32, Physical>]>,
        alpha: f32,
        nombres: &[Uniform<'_>],
    ) -> Result<(), Erreur> {
        match (self, dessin) {
            (Self::Gles(trame), Trait::Gles(dessin)) => {
                Ok(trame
                    .render_pixel_shader_to(dessin, src, dst, taille, degats, alpha, nombres)?)
            }
            (Self::Wgpu(trame), Trait::Wgpu(dessin)) => {
                Ok(trame
                    .render_pixel_shader_to(dessin, src, dst, taille, degats, alpha, nombres)?)
            }
            _ => Err(Erreur::Etrangere),
        }
    }
}

impl Frame for Trame<'_, '_> {
    type Error = Erreur;
    type TextureId = Texture;

    fn context_id(&self) -> ContextId<Texture> {
        chacun!(self, un => un.context_id().map())
    }

    fn clear(
        &mut self,
        couleur: Color32F,
        places: &[Rectangle<i32, Physical>],
    ) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.clear(couleur, places)?))
    }

    fn draw_solid(
        &mut self,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        couleur: Color32F,
    ) -> Result<(), Erreur> {
        chacun!(self, un => Ok(Frame::draw_solid(un, dst, degats, couleur)?))
    }

    fn render_texture_from_to(
        &mut self,
        texture: &Texture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        transform: Transform,
        alpha: f32,
    ) -> Result<(), Erreur> {
        self.render_texture_from_to(
            texture,
            src,
            dst,
            degats,
            opaques,
            transform,
            alpha,
            None,
            &[],
        )
    }

    fn transformation(&self) -> Transform {
        chacun!(self, un => un.transformation())
    }

    fn output_size(&self) -> Size<i32, Physical> {
        chacun!(self, un => un.output_size())
    }

    fn wait(&mut self, barriere: &SyncPoint) -> Result<(), Erreur> {
        chacun!(self, un => Ok(un.wait(barriere)?))
    }

    fn finish(self) -> Result<SyncPoint, Erreur> {
        chacun!(self, un => Ok(un.finish()?))
    }
}

impl Bind<Texture> for Moteur {
    fn bind<'a>(&mut self, texture: &'a mut Texture) -> Result<Cible<'a>, Erreur> {
        match (self, texture) {
            (Self::Gles(moteur), Texture::Gles(texture)) => Ok(Cible::Gles(moteur.bind(texture)?)),
            (Self::Wgpu(moteur), Texture::Wgpu(texture)) => Ok(Cible::Wgpu(moteur.bind(texture)?)),
            _ => Err(Erreur::Etrangere),
        }
    }
}

impl Bind<Dmabuf> for Moteur {
    fn bind<'a>(&mut self, tampon: &'a mut Dmabuf) -> Result<Cible<'a>, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => Cible::Gles(moteur.bind(tampon)?),
            Self::Wgpu(moteur) => Cible::Wgpu(moteur.bind(tampon)?),
        })
    }

    fn supported_formats(&self) -> Option<FormatSet> {
        Some(self.render_formats().clone())
    }
}

impl Offscreen<Texture> for Moteur {
    fn create_buffer(
        &mut self,
        format: Fourcc,
        taille: Size<i32, Buffer>,
    ) -> Result<Texture, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => Texture::Gles(moteur.create_buffer(format, taille)?),
            Self::Wgpu(moteur) => Texture::Wgpu(moteur.create_buffer(format, taille)?),
        })
    }
}

impl ImportMem for Moteur {
    fn import_memory(
        &mut self,
        octets: &[u8],
        format: Fourcc,
        taille: Size<i32, Buffer>,
        inverse: bool,
    ) -> Result<Texture, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => {
                Texture::Gles(moteur.import_memory(octets, format, taille, inverse)?)
            }
            Self::Wgpu(moteur) => {
                Texture::Wgpu(moteur.import_memory(octets, format, taille, inverse)?)
            }
        })
    }

    fn update_memory(
        &mut self,
        texture: &Texture,
        octets: &[u8],
        zone: Rectangle<i32, Buffer>,
    ) -> Result<(), Erreur> {
        match (self, texture) {
            (Self::Gles(moteur), Texture::Gles(texture)) => {
                Ok(moteur.update_memory(texture, octets, zone)?)
            }
            (Self::Wgpu(moteur), Texture::Wgpu(texture)) => {
                Ok(moteur.update_memory(texture, octets, zone)?)
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        chacun!(self, un => un.mem_formats())
    }
}

impl ImportMemWl for Moteur {
    fn import_shm_buffer(
        &mut self,
        tampon: &WlBuffer,
        surface: Option<&SurfaceData>,
        degats: &[Rectangle<i32, Buffer>],
    ) -> Result<Texture, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => Texture::Gles(moteur.import_shm_buffer(tampon, surface, degats)?),
            Self::Wgpu(moteur) => Texture::Wgpu(moteur.import_shm_buffer(tampon, surface, degats)?),
        })
    }
}

impl ImportDma for Moteur {
    fn dmabuf_formats(&self) -> FormatSet {
        chacun!(self, un => un.dmabuf_formats())
    }

    fn import_dmabuf(
        &mut self,
        tampon: &Dmabuf,
        degats: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<Texture, Erreur> {
        Ok(match self {
            Self::Gles(moteur) => Texture::Gles(moteur.import_dmabuf(tampon, degats)?),
            Self::Wgpu(moteur) => Texture::Wgpu(moteur.import_dmabuf(tampon, degats)?),
        })
    }
}

impl ImportDmaWl for Moteur {}

impl ExportMem for Moteur {
    type TextureMapping = Copie;

    fn copy_framebuffer(
        &mut self,
        cible: &Cible<'_>,
        zone: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<Copie, Erreur> {
        match (self, cible) {
            (Self::Gles(moteur), Cible::Gles(cible)) => {
                Ok(Copie::Gles(moteur.copy_framebuffer(cible, zone, format)?))
            }
            (Self::Wgpu(moteur), Cible::Wgpu(cible)) => {
                Ok(Copie::Wgpu(moteur.copy_framebuffer(cible, zone, format)?))
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    fn copy_texture(
        &mut self,
        texture: &Texture,
        zone: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<Copie, Erreur> {
        match (self, texture) {
            (Self::Gles(moteur), Texture::Gles(texture)) => {
                Ok(Copie::Gles(moteur.copy_texture(texture, zone, format)?))
            }
            (Self::Wgpu(moteur), Texture::Wgpu(texture)) => {
                Ok(Copie::Wgpu(moteur.copy_texture(texture, zone, format)?))
            }
            _ => Err(Erreur::Etrangere),
        }
    }

    fn can_read_texture(&mut self, texture: &Texture) -> Result<bool, Erreur> {
        match (self, texture) {
            (Self::Gles(moteur), Texture::Gles(texture)) => Ok(moteur.can_read_texture(texture)?),
            (Self::Wgpu(moteur), Texture::Wgpu(texture)) => Ok(moteur.can_read_texture(texture)?),
            _ => Err(Erreur::Etrangere),
        }
    }

    fn map_texture<'a>(&mut self, copie: &'a Copie) -> Result<&'a [u8], Erreur> {
        match (self, copie) {
            (Self::Gles(moteur), Copie::Gles(copie)) => Ok(moteur.map_texture(copie)?),
            (Self::Wgpu(moteur), Copie::Wgpu(copie)) => Ok(moteur.map_texture(copie)?),
            _ => Err(Erreur::Etrangere),
        }
    }
}

/// An element a program draws by itself: the twin of Smithay's
/// `PixelShaderElement`, for either renderer.
#[derive(Debug, Clone)]
pub struct Peinture {
    dessin: Trait,
    id: Id,
    version: CommitCounter,
    zone: Rectangle<i32, Logical>,
    nombres: Vec<Uniform<'static>>,
}

impl Peinture {
    pub fn new(dessin: Trait) -> Self {
        Self {
            dessin,
            id: Id::new(),
            version: CommitCounter::default(),
            zone: Rectangle::default(),
            nombres: Vec::new(),
        }
    }

    pub fn resize(&mut self, zone: Rectangle<i32, Logical>) {
        if self.zone != zone {
            self.zone = zone;
            self.version.increment();
        }
    }

    pub fn update_uniforms(&mut self, nombres: Vec<Uniform<'static>>) {
        self.nombres = nombres;
        self.version.increment();
    }
}

impl Element for Peinture {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.version
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.zone.size.to_f64().to_buffer(1.0, Transform::Normal))
    }

    fn geometry(&self, echelle: Scale<f64>) -> Rectangle<i32, Physical> {
        self.zone.to_physical_precise_round(echelle)
    }

    /// It covers all it is drawn on, whole.
    fn opaque_regions(&self, echelle: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.geometry(echelle).size)])
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<Moteur> for Peinture {
    fn draw(
        &self,
        trame: &mut Trame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        _: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), Erreur> {
        let taille = self.zone.size.to_buffer(1, Transform::Normal);
        trame.render_pixel_shader_to(
            &self.dessin,
            src,
            dst,
            taille,
            Some(degats),
            1.0,
            &self.nombres,
        )
    }
}

/// A texture drawn through a program of ours: the twin of Smithay's
/// `TextureShaderElement`, for either renderer.
#[derive(Debug)]
pub struct Peinte {
    rendu: TextureRenderElement<Texture>,
    texture: Texture,
    passage: Passage,
    id: Id,
    nombres: Vec<Uniform<'static>>,
}

impl Peinte {
    /// The element, and the texture it draws, which it does not lend.
    pub fn new(
        (rendu, texture): (TextureRenderElement<Texture>, Texture),
        passage: Passage,
        nombres: Vec<Uniform<'static>>,
    ) -> Self {
        Self {
            rendu,
            texture,
            passage,
            id: Id::new(),
            nombres,
        }
    }
}

impl Element for Peinte {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.rendu.current_commit()
    }

    fn geometry(&self, echelle: Scale<f64>) -> Rectangle<i32, Physical> {
        self.rendu.geometry(echelle)
    }

    fn transform(&self) -> Transform {
        self.rendu.transform()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.rendu.src()
    }

    fn damage_since(
        &self,
        echelle: Scale<f64>,
        version: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.rendu.damage_since(echelle, version)
    }

    fn opaque_regions(&self, echelle: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.rendu.opaque_regions(echelle)
    }

    fn alpha(&self) -> f32 {
        self.rendu.alpha()
    }

    fn kind(&self) -> Kind {
        self.rendu.kind()
    }

    fn location(&self, echelle: Scale<f64>) -> Point<i32, Physical> {
        self.rendu.location(echelle)
    }
}

impl RenderElement<Moteur> for Peinte {
    fn draw(
        &self,
        trame: &mut Trame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), Erreur> {
        trame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            degats,
            opaques,
            self.transform(),
            self.alpha(),
            Some(&self.passage),
            &self.nombres,
        )
    }
}
