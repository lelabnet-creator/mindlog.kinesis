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
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Offscreen};
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::ping::{Ping, make_ping};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Size};
use tracing::error;

use crate::etat::Kinesis;
use crate::hote::Hote;

/// Le format des images de Kinesis.
const FORMAT: Fourcc = Fourcc::Abgr8888;

pub struct Surface {
    moteur: GlesRenderer,
    cible: Cible,
    reveil: Ping,
    /// Vrai quand une image est demandée et pas encore dessinée.
    voulue: Cell<bool>,
}

enum Cible {
    Fenetre(Box<Hote>),
    Memoire {
        texture: GlesTexture,
        taille: Size<i32, Physical>,
    },
}

impl Surface {
    /// Une fenêtre de la session Wayland en cours.
    pub fn en_fenetre(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        let hote = Box::new(Hote::ouvrir(boucle)?);
        Self::vers(boucle, moteur()?, Cible::Fenetre(hote))
    }

    /// Une surface en mémoire de cette taille.
    pub fn en_memoire(
        boucle: &EventLoop<'static, Kinesis>,
        taille: Size<i32, Physical>,
    ) -> Result<Self> {
        let mut moteur = moteur()?;
        let texture = texture(&mut moteur, taille)?;
        Self::vers(boucle, moteur, Cible::Memoire { texture, taille })
    }

    fn vers(
        boucle: &EventLoop<'static, Kinesis>,
        moteur: GlesRenderer,
        cible: Cible,
    ) -> Result<Self> {
        let (reveil, source) = make_ping()?;
        let poignee = boucle.handle();
        boucle
            .handle()
            .insert_source(source, move |(), (), kinesis| {
                if matches!(kinesis.surface.cible, Cible::Fenetre(_)) {
                    kinesis.image_voulue();
                    return;
                }
                // En mémoire, au rythme d'un écran à 60 Hz.
                let minuterie = Timer::from_duration(Duration::from_micros(16_667));
                let _ = poignee.insert_source(minuterie, |_, (), kinesis| {
                    kinesis.image_voulue();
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

    pub fn moteur(&mut self) -> &mut GlesRenderer {
        &mut self.moteur
    }

    /// La fenêtre hôte, s'il y en a une.
    pub fn hote(&mut self) -> Option<&mut Hote> {
        match &mut self.cible {
            Cible::Fenetre(hote) => Some(hote),
            Cible::Memoire { .. } => None,
        }
    }

    pub fn taille(&self) -> Size<i32, Physical> {
        match &self.cible {
            Cible::Fenetre(hote) => hote.taille(),
            Cible::Memoire { taille, .. } => *taille,
        }
    }

    pub fn echelle(&self) -> f64 {
        match &self.cible {
            Cible::Fenetre(hote) => hote.echelle(),
            Cible::Memoire { .. } => 1.0,
        }
    }

    /// Demande une image.
    pub fn redessiner(&self) {
        if !self.voulue.replace(true) {
            self.reveil.ping();
        }
    }

    /// Montre le curseur demandé par un client.
    pub fn curseur(&self, image: &CursorImageStatus) {
        // Dans une fenêtre, c'est la session hôte qui dessine le curseur.
        if let Cible::Fenetre(hote) = &self.cible {
            hote.curseur(image);
        }
    }

    /// Dessine et montre une image. Le dessin rend `None` si rien n'a changé.
    /// Vrai si une image est partie.
    pub fn dessiner(
        &mut self,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        match &mut self.cible {
            Cible::Fenetre(hote) => hote.dessiner(&mut self.moteur, dessin),
            Cible::Memoire { texture, .. } => {
                let mut tampon = self.moteur.bind(texture)?;
                Ok(dessin(&mut self.moteur, &mut tampon)?.is_some())
            }
        }
    }
}

impl Kinesis {
    /// Dessine l'image demandée, dès que la cible peut la recevoir.
    pub fn image_voulue(&mut self) {
        let prete = self.surface.hote().is_none_or(|hote| hote.pret());
        if !prete || !self.surface.voulue.replace(false) {
            return;
        }
        if let Err(erreur) = self.image() {
            error!("image perdue : {erreur:#}");
        }
    }
}

/// Une image vide où dessiner.
pub fn texture(moteur: &mut GlesRenderer, taille: Size<i32, Physical>) -> Result<GlesTexture> {
    Ok(moteur.create_buffer(FORMAT, (taille.w, taille.h).into())?)
}

/// Le rendu par la première carte graphique qui répond.
fn moteur() -> Result<GlesRenderer> {
    EGLDevice::enumerate()
        .context("cartes graphiques")?
        .find_map(|carte| moteur_de(carte).ok())
        .context("aucune carte graphique utilisable")
}

fn moteur_de(carte: EGLDevice) -> Result<GlesRenderer> {
    // SAFETY: l'affichage naît d'une carte énumérée par EGL et vit aussi
    // longtemps que le contexte ; ce contexte n'est courant sur aucun autre fil.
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

    use super::moteur;

    /// Le HDR demande des lumières au-delà du blanc : GLES doit les garder.
    #[test]
    fn gles_garde_les_lumieres_au_dela_du_blanc() {
        let mut moteur = moteur().unwrap();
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
        // En flottant 16 bits : 4,0 ; 0,5 ; 0 ; 1.
        let attendu = [0x4400_u16, 0x3800, 0, 0x3c00].map(u16::to_ne_bytes);
        let pixels = moteur.map_texture(&copie).unwrap();
        assert_eq!(pixels[..8], *attendu.as_flattened());
    }
}
