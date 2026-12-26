//! The screen magnifier of the accessibility (A11Y-1): the whole image of
//! the view, drawn again enlarged about the pointer.
//!
//! Hyprland magnifies its screen the same way (`cursor.zoom_factor`, the
//! `MonitorZoomController` of 0.57.2): the render of the monitor is scaled
//! about the pointer, then held inside the screen. Kinesis reads the level
//! from the same setting, and adds the two dispatchers the shortcuts reach
//! — `kinesis.dsp.zoom_in`, `kinesis.dsp.zoom_out`, ours alone, kept out of
//! the corpus Hyprland judges — which walk through the steps of
//! `zoom.etapes`, 150, 200, 300 % by default, the way the magnifiers of the
//! screen readers step. What Hyprland tells by a pinch gesture, a user of
//! the keyboard reaches here by keys.
//!
//! The mechanics: the frame is rendered apart at one, then the square of it
//! the pointer stands in is stretched over the whole screen — sampled at
//! the nearest pixel, so at 200 % one source pixel becomes exactly four,
//! and the text stays sharp, the way the view snapped to the pixel keeps it
//! (ECR-2). Hyprland blends the stretch by default (`zoom_disable_aa`,
//! false) and shows the pixels when asked; the magnifier of Kinesis shows
//! the pixels, and holds no setting for the blend — the écart is kept for
//! PAR-1. The pointer remains the center: the crop follows
//! it as it moves, and the moves of the mouse address the view through the
//! lens, so what one sees under the pointer is what one clicks. At the
//! edges of the frame the crop clamps — there the pointer leaves the
//! center, since the view shows nothing beyond its edge.

use anyhow::{Context, Result, anyhow};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::DamageSnapshot;
use smithay::backend::renderer::{Bind, Offscreen, Renderer as _};
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};

use crate::curseur;
use crate::rendu::{Element, Scene, VIDE};

/// The teal of the settings, for the notice that says the level.
const TEINTE: [u8; 3] = [0x73, 0xed, 0xc2];

/// The time the notice of the level stays.
const DUREE: std::time::Duration = std::time::Duration::from_secs(2);

/// The lens of the view, held by the compositor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    /// The magnification of the view: 1.0, closed.
    pub facteur: f64,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { facteur: 1.0 }
    }
}

impl Zoom {
    /// True while the lens is closed over the view.
    pub fn actif(&self) -> bool {
        self.facteur > 1.0
    }
}

/// The steps of the settings, as factors: ascending, all above one, without
/// a double. A percent at or under 100 is no magnification at all: dropped.
#[must_use]
pub fn etapes(zoom: &crate::reglages::Zoom) -> Vec<f64> {
    let mut pas: Vec<f64> = zoom
        .etapes
        .iter()
        .filter(|etape| **etape > 100)
        .map(|etape| f64::from(*etape) / 100.0)
        .collect();
    pas.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    pas.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    pas
}

impl crate::etat::Kinesis {
    /// Walks the lens one step up (`avant`) or down. Below the first step it
    /// closes; above the last one it stays. The level is told to the user,
    /// the way a magnifier has to say where it stands.
    pub fn zoom_step(&mut self, avant: bool) {
        let etapes = etapes(&self.configuration.reglages.zoom);
        let facteur = self.zoom.facteur;
        let voulu = if avant {
            etapes.iter().copied().find(|&etape| etape > facteur)
        } else {
            Some(
                etapes
                    .iter()
                    .rev()
                    .copied()
                    .find(|&etape| etape < facteur)
                    .unwrap_or(1.0),
            )
        };
        let Some(voulu) = voulu else {
            // Nothing above: the last step is reached. The notice says where
            // the lens stands, once more.
            self.dire_zoom(facteur);
            return;
        };
        if voulu == facteur {
            return;
        }
        self.zoom.facteur = voulu;
        self.dire_zoom(voulu);
        self.redraw();
    }

    /// Says the level of the lens: the percent, or that it is closed.
    fn dire_zoom(&mut self, facteur: f64) {
        let texte = if facteur > 1.0 {
            format!("Zoom : {} % de l'écran", (facteur * 100.0).round() as u32)
        } else {
            "Zoom coupé".to_owned()
        };
        self.show_notice(texte, TEINTE, Some(DUREE));
    }

    /// The square of the rendered frame the lens shows, in pixels of the
    /// frame: held about the pointer, of the size the magnification leaves,
    /// clamped to stay inside the frame. The main view alone is magnified —
    /// the one the camera follows, where the pointer lives.
    #[must_use]
    pub fn recadrage_zoom(&self, taille: Size<i32, Physical>) -> Rectangle<i32, Physical> {
        let echelle = self.scale();
        let ancre: Point<i32, Physical> = self.mouse_or_center().to_physical_precise_round(echelle);
        let facteur = self.zoom.facteur;
        let taille_source = Size::from((
            ((f64::from(taille.w) / facteur).round() as i32).clamp(1, taille.w),
            ((f64::from(taille.h) / facteur).round() as i32).clamp(1, taille.h),
        ));
        let loc: Point<i32, Physical> = Point::from((
            (f64::from(ancre.x) - f64::from(taille_source.w) / 2.0).round() as i32,
            (f64::from(ancre.y) - f64::from(taille_source.h) / 2.0).round() as i32,
        ));
        let loc = Point::from((
            loc.x.clamp(0, taille.w - taille_source.w),
            loc.y.clamp(0, taille.h - taille_source.h),
        ));
        Rectangle::new(loc, taille_source)
    }

    /// The point of the view seen at this place of the screen: through the
    /// lens, the screen shows the view from the square the pointer stands
    /// in, stretched. The moves of the mouse and the clicks of the pointer
    /// go through it, so what one sees under the pointer is what one
    /// addresses. Closed, nothing changes.
    #[must_use]
    pub fn vue_sous(&self, ecran: Point<f64, Logical>) -> Point<f64, Logical> {
        if !self.zoom.actif() {
            return ecran;
        }
        let facteur = self.zoom.facteur;
        let recadrage = self.recadrage_zoom(self.sorties[0].tampon());
        let echelle = self.scale();
        let loc = Point::from((
            f64::from(recadrage.loc.x) / echelle,
            f64::from(recadrage.loc.y) / echelle,
        ));
        loc + Point::from((ecran.x / facteur, ecran.y / facteur))
    }
}

/// The elements of the magnified frame: the whole scene of the view, the
/// cursor on top of it, rendered apart into a texture, and the square the
/// lens shows, stretched back over the whole screen. One element only: the
/// damage of a magnified frame is the whole image anyway, the way Hyprland
/// damages it whole while its zoom stands.
pub(crate) fn elements_grossis(
    moteur: &mut GlesRenderer,
    scene: &Scene<'_>,
    curseur: Option<&mut curseur::Curseur>,
    taille: Size<i32, Physical>,
    echelle: f64,
    recadrage: Rectangle<i32, Physical>,
) -> Result<Vec<Element>> {
    // The frame at one, into a texture: the scene, and the cursor within —
    // magnified with the rest, the way Hyprland locks its software cursors
    // while its zoom stands.
    let mut elements = scene.elements(moteur);
    if let Some(curseur) = curseur {
        let dessus = curseur.elements(moteur, echelle)?;
        elements.splice(0..0, dessus.into_iter().map(Element::from));
    }
    let mut texture = moteur
        .create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())
        .context("tampon de la loupe")?;
    {
        let mut cible = moteur.bind(&mut texture)?;
        let mut suivi = OutputDamageTracker::new(taille, echelle, Transform::Normal);
        suivi
            .render_output(moteur, &mut cible, 0, &elements, VIDE)
            .map_err(|erreur| anyhow!("rendu de la loupe : {erreur}"))?;
    }
    // The square, stretched over the screen. `src` carries pixels of the
    // texture, `size` the logical size of the whole screen: what the draws
    // of the opening do already, the scale falls out of the two.
    let rendu = TextureRenderElement::from_texture_with_damage(
        Id::new(),
        moteur.context_id(),
        Point::<f64, Physical>::from((0.0, 0.0)),
        texture,
        1,
        Transform::Normal,
        None,
        Some(Rectangle::<f64, Logical>::new(
            Point::from((f64::from(recadrage.loc.x), f64::from(recadrage.loc.y))),
            Size::from((f64::from(recadrage.size.w), f64::from(recadrage.size.h))),
        )),
        Some(Size::<i32, Logical>::from((
            (f64::from(taille.w) / echelle).round() as i32,
            (f64::from(taille.h) / echelle).round() as i32,
        ))),
        None,
        DamageSnapshot::empty(),
        Kind::Unspecified,
    );
    Ok(vec![Element::Flou(rendu)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps: percents over one hundred, sorted, without a double.
    #[test]
    fn les_etapes_montent_et_excluent_le_cent() {
        let zoom = |etapes: Vec<u32>| crate::reglages::Zoom {
            facteur: 1.0,
            etapes,
        };
        assert_eq!(etapes(&zoom(vec![300, 150, 200])), [1.5, 2.0, 3.0]);
        // Under one hundred and one, nothing: no magnification at all.
        assert_eq!(etapes(&zoom(vec![100, 50, 200])), [2.0]);
        assert_eq!(etapes(&zoom(vec![200, 200, 150])), [1.5, 2.0]);
    }
}
