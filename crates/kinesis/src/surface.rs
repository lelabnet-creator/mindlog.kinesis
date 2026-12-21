//! Là où Kinesis dessine : la fenêtre d'une session hôte, ou la mémoire.
//!
//! Sans fenêtre, tout le reste est identique : mêmes clients, mêmes images,
//! mêmes captures. C'est le mode des essais automatiques.

use std::cell::Cell;
use std::time::Duration;

use anyhow::{Context, Result};
use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::{Bind, Offscreen};
use smithay::backend::winit::WinitGraphicsBackend;
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::ping::{Ping, make_ping};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Rectangle, Size, Transform};
use tracing::error;

use crate::etat::Kinesis;

type Degats = Option<Vec<Rectangle<i32, Physical>>>;

pub enum Surface {
    Fenetre(Box<WinitGraphicsBackend<GlesRenderer>>),
    Memoire(Box<Memoire>),
}

/// Un écran sans écran.
pub struct Memoire {
    moteur: GlesRenderer,
    texture: GlesTexture,
    taille: Size<i32, Physical>,
    reveil: Ping,
    /// Vrai quand une image est déjà prévue.
    prevue: Cell<bool>,
}

impl Surface {
    /// Une surface en mémoire de cette taille, rendue par la première carte
    /// graphique qui répond.
    pub fn en_memoire(
        boucle: &EventLoop<'static, Kinesis>,
        taille: Size<i32, Physical>,
    ) -> Result<Self> {
        let mut moteur = EGLDevice::enumerate()
            .context("cartes graphiques")?
            .find_map(|carte| moteur(carte).ok())
            .context("aucune carte graphique utilisable")?;
        let texture = moteur.create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())?;
        let (reveil, source) = make_ping()?;
        let poignee = boucle.handle();
        boucle
            .handle()
            .insert_source(source, move |(), (), _| {
                // Au rythme d'un écran à 60 Hz.
                let minuterie = Timer::from_duration(Duration::from_micros(16_667));
                let _ = poignee.insert_source(minuterie, |_, (), kinesis| {
                    kinesis.surface.image_partie();
                    if let Err(erreur) = kinesis.image() {
                        error!("image perdue : {erreur:#}");
                    }
                    TimeoutAction::Drop
                });
            })
            .map_err(|erreur| erreur.error)?;
        Ok(Self::Memoire(Box::new(Memoire {
            moteur,
            texture,
            taille,
            reveil,
            prevue: Cell::new(false),
        })))
    }

    pub fn moteur(&mut self) -> &mut GlesRenderer {
        match self {
            Self::Fenetre(fenetre) => fenetre.renderer(),
            Self::Memoire(memoire) => &mut memoire.moteur,
        }
    }

    pub fn taille(&self) -> Size<i32, Physical> {
        match self {
            Self::Fenetre(fenetre) => fenetre.window_size(),
            Self::Memoire(memoire) => memoire.taille,
        }
    }

    pub fn echelle(&self) -> f64 {
        match self {
            Self::Fenetre(fenetre) => fenetre.scale_factor(),
            Self::Memoire(_) => 1.0,
        }
    }

    /// Le sens de l'image : le tampon d'une fenêtre EGL est à l'envers.
    pub fn sens(&self) -> Transform {
        match self {
            Self::Fenetre(_) => Transform::Flipped180,
            Self::Memoire(_) => Transform::Normal,
        }
    }

    /// Demande une image.
    pub fn redessiner(&self) {
        match self {
            Self::Fenetre(fenetre) => fenetre.window().request_redraw(),
            Self::Memoire(memoire) => {
                if !memoire.prevue.replace(true) {
                    memoire.reveil.ping();
                }
            }
        }
    }

    fn image_partie(&self) {
        if let Self::Memoire(memoire) = self {
            memoire.prevue.set(false);
        }
    }

    /// Montre le curseur demandé par un client.
    pub fn curseur(&self, image: CursorImageStatus) {
        // Dans une fenêtre, c'est la session hôte qui dessine le curseur.
        let Self::Fenetre(fenetre) = self else {
            return;
        };
        let fenetre = fenetre.window();
        fenetre.set_cursor_visible(!matches!(image, CursorImageStatus::Hidden));
        if let CursorImageStatus::Named(forme) = image {
            fenetre.set_cursor(forme.into());
        }
    }

    /// Dessine et montre une image. Vrai si quelque chose a changé.
    pub fn dessiner(
        &mut self,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Degats>,
    ) -> Result<bool> {
        match self {
            Self::Fenetre(fenetre) => {
                let degats = {
                    let (moteur, mut tampon) = fenetre.bind()?;
                    dessin(moteur, &mut tampon)?
                };
                if let Some(degats) = &degats {
                    fenetre.submit(Some(degats))?;
                }
                Ok(degats.is_some())
            }
            Self::Memoire(memoire) => {
                let Memoire {
                    moteur, texture, ..
                } = &mut **memoire;
                let mut tampon = moteur.bind(texture)?;
                Ok(dessin(moteur, &mut tampon)?.is_some())
            }
        }
    }
}

fn moteur(carte: EGLDevice) -> Result<GlesRenderer> {
    // SAFETY: l'affichage naît d'une carte énumérée par EGL et vit aussi
    // longtemps que le contexte ; ce contexte n'est courant sur aucun autre fil.
    #[allow(unsafe_code)]
    let moteur = unsafe {
        let affichage = EGLDisplay::new(carte)?;
        GlesRenderer::new(EGLContext::new(&affichage)?)?
    };
    Ok(moteur)
}
