//! Where Kinesis draws: a screen, the window of a host session, or memory.
//!
//! Without a window, everything else is the same: same clients, same images,
//! same captures. It is the mode of the automated tests.

use std::cell::Cell;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Offscreen};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::ping::{Ping, make_ping};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Size};
use tracing::error;

use crate::ecran::Ecran;
use crate::etat::Kinesis;
use crate::hote::Hote;
use crate::session::Acces;

/// The format of the images of Kinesis.
pub const FORMAT: Fourcc = Fourcc::Abgr8888;

pub struct Surface {
    moteur: GlesRenderer,
    cible: Cible,
    reveil: Ping,
    /// True when an image is asked for and not drawn yet.
    voulue: Cell<bool>,
}

enum Cible {
    Ecran(Box<Ecran>),
    Fenetre(Box<Hote>),
    /// One texture per output, in the order of the outputs.
    Memoire {
        textures: Vec<GlesTexture>,
        taille: Size<i32, Physical>,
        echelle: f64,
    },
}

impl Surface {
    /// The screen of the machine: Kinesis is the session.
    pub fn as_session(boucle: &EventLoop<'static, Kinesis>, session: &mut Acces) -> Result<Self> {
        let (ecran, carte) = Ecran::open(boucle, session)?;
        Self::with_target(
            boucle,
            create_renderer(Some(&carte))?,
            Cible::Ecran(Box::new(ecran)),
        )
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
            textures: vec![texture],
            taille,
            echelle,
        };
        Self::with_target(boucle, moteur, cible)
    }

    fn with_target(
        boucle: &EventLoop<'static, Kinesis>,
        moteur: GlesRenderer,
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
            voulue: Cell::new(false),
        })
    }

    pub fn renderer(&mut self) -> &mut GlesRenderer {
        &mut self.moteur
    }

    /// The host window, if there is one.
    pub fn host(&mut self) -> Option<&mut Hote> {
        match &mut self.cible {
            Cible::Fenetre(hote) => Some(hote),
            _ => None,
        }
    }

    pub fn screen(&mut self) -> Option<&mut Ecran> {
        match &mut self.cible {
            Cible::Ecran(ecran) => Some(ecran),
            _ => None,
        }
    }

    /// True if an image can leave now.
    fn ready(&self) -> bool {
        match &self.cible {
            Cible::Ecran(ecran) => ecran.ready(),
            Cible::Fenetre(hote) => hote.ready(),
            Cible::Memoire { .. } => true,
        }
    }

    /// True while Kinesis draws into memory: the only mode where outputs come
    /// and go.
    pub fn en_memoire(&self) -> bool {
        matches!(self.cible, Cible::Memoire { .. })
    }

    /// True while this output's screen reads a client's buffer as is, and
    /// Kinesis composes nothing (AFF-4). The screen exists only at the
    /// first rank.
    pub fn en_direct(&self, rang: u32) -> bool {
        rang == 0 && matches!(&self.cible, Cible::Ecran(ecran) if ecran.en_direct())
    }

    /// One more empty image, for one more output.
    pub fn add_memory_texture(&mut self, taille: Size<i32, Physical>) -> Result<()> {
        if let Cible::Memoire { textures, .. } = &mut self.cible {
            let texture = texture(&mut self.moteur, FORMAT, taille)?;
            textures.push(texture);
        }
        Ok(())
    }

    /// One image less: its output was unplugged.
    pub fn remove_memory_texture(&mut self, rang: usize) {
        if let Cible::Memoire { textures, .. } = &mut self.cible {
            textures.remove(rang);
        }
    }

    /// Replaces the image of this output: its sides were swapped by a
    /// rotation.
    pub fn replace_memory_texture(
        &mut self,
        rang: usize,
        taille: Size<i32, Physical>,
    ) -> Result<()> {
        if let Cible::Memoire { textures, .. } = &mut self.cible {
            textures[rang] = texture(&mut self.moteur, FORMAT, taille)?;
        }
        Ok(())
    }

    /// The refresh rate of the screen, in millihertz.
    pub fn refresh_rate(&self) -> i32 {
        match &self.cible {
            Cible::Ecran(ecran) => ecran.refresh_rate(),
            _ => 60_000,
        }
    }

    pub fn size(&self) -> Size<i32, Physical> {
        match &self.cible {
            Cible::Ecran(ecran) => ecran.size(),
            Cible::Fenetre(hote) => hote.size(),
            Cible::Memoire { taille, .. } => *taille,
        }
    }

    pub fn scale(&self) -> f64 {
        match &self.cible {
            Cible::Fenetre(hote) => hote.scale(),
            Cible::Memoire { echelle, .. } => *echelle,
            Cible::Ecran(_) => 1.0,
        }
    }

    /// Where Kinesis draws, in the words of Hyprland.
    pub fn backend_name(&self) -> &'static str {
        match &self.cible {
            Cible::Ecran(_) => "drm",
            Cible::Fenetre(_) => "wayland",
            Cible::Memoire { .. } => "headless",
        }
    }

    /// Asks for an image.
    pub fn request_redraw(&self) {
        if !self.voulue.replace(true) {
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

    /// Draws and shows the image of this output. Drawing returns `None` if
    /// nothing changed. True if an image left.
    pub fn draw(
        &mut self,
        rang: usize,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        match &mut self.cible {
            Cible::Ecran(ecran) => ecran.draw(&mut self.moteur, dessin),
            Cible::Fenetre(hote) => hote.draw(&mut self.moteur, dessin),
            Cible::Memoire { textures, .. } => {
                let texture = textures
                    .get_mut(rang)
                    .ok_or_else(|| anyhow::anyhow!("pas d'image pour la sortie {rang}"))?;
                let mut tampon = self.moteur.bind(texture)?;
                Ok(dessin(&mut self.moteur, &mut tampon)?.is_some())
            }
        }
    }
}

impl Kinesis {
    /// Draws the asked-for image, as soon as the target can take it.
    pub fn render_if_ready(&mut self) {
        if !self.surface.ready() || !self.surface.voulue.replace(false) {
            return;
        }
        if let Err(erreur) = self.render_frame() {
            error!("image perdue : {erreur:#}");
        }
    }
}

/// An empty image to draw into.
pub fn texture(
    moteur: &mut GlesRenderer,
    format: Fourcc,
    taille: Size<i32, Physical>,
) -> Result<GlesTexture> {
    Ok(moteur.create_buffer(format, (taille.w, taille.h).into())?)
}

/// Rendering by the card of this screen, or by the first one that answers.
fn create_renderer(ecran: Option<&Path>) -> Result<GlesRenderer> {
    let mut cartes: Vec<_> = EGLDevice::enumerate()
        .context("cartes graphiques")?
        .collect();
    cartes.sort_by_key(|carte| {
        let chemin = carte.drm_device_path().ok();
        ecran.is_some() && chemin.as_deref() != ecran
    });
    cartes
        .into_iter()
        .find_map(|carte| renderer_for(carte).ok())
        .context("aucune carte graphique utilisable")
}

fn renderer_for(carte: EGLDevice) -> Result<GlesRenderer> {
    // SAFETY: the display is born of a card enumerated by EGL and lives as
    // long as the context; this context is current on no other thread.
    #[allow(unsafe_code)]
    let moteur = unsafe {
        let affichage = EGLDisplay::new(carte)?;
        GlesRenderer::new(EGLContext::new(&affichage)?)?
    };
    Ok(moteur)
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Offscreen, Renderer};
    use smithay::utils::{Rectangle, Transform};

    use super::create_renderer;

    /// HDR asks for lights beyond white: GLES must keep them.
    #[test]
    fn gles_garde_les_lumieres_au_dela_du_blanc() {
        let mut moteur = create_renderer(None).unwrap();
        let mut texture: super::GlesTexture = moteur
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
}
