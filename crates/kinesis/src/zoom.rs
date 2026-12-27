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
//!
//! The steps may sit under one as well (DRI-2): the lens then shows the
//! whole frame drawn again smaller, held about the pointer so the point it
//! stands on stays under it — the crop is the frame itself, for the view
//! holds nothing beyond. The sampling stays the nearest pixel on both
//! senses: at 50 %, two pixels of the view share each pixel of the screen
//! and one of them is taken whole, where a blend would smear the two into
//! one — a checkerboard would read as a flat grey. Pixels whole, at any
//! scale: what a capture taken at 50 % of a still window must be for its
//! characters to stay characters.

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
    /// The level of the lens: 1.0, closed; above one, the magnification;
    /// under one, the frame drawn again smaller (DRI-2).
    pub facteur: f64,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { facteur: 1.0 }
    }
}

impl Zoom {
    /// True while the lens stands over the view — magnifying it or drawing
    /// it again smaller (DRI-2). One is the closed lens: the frame as it is.
    pub fn actif(&self) -> bool {
        (self.facteur - 1.0).abs() > 1e-9
    }
}

/// The steps of the settings, as factors: ascending, without a double, and
/// without the one hundred itself — the closed lens, no step at all. The
/// percents under it are steps of the dezoom (DRI-2), kept like the others.
#[must_use]
pub fn etapes(zoom: &crate::reglages::Zoom) -> Vec<f64> {
    let mut pas: Vec<f64> = zoom
        .etapes
        .iter()
        .filter(|etape| **etape > 0 && **etape != 100)
        .map(|etape| f64::from(*etape) / 100.0)
        .collect();
    pas.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    pas.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    pas
}

/// Where the reduced frame sits on the screen, at this factor under one:
/// the frame of this size drawn again this much smaller, at the offset that
/// keeps the point the anchor stands on under it — so no level of the lens
/// moves what is under the pointer. Held this way, the reduced frame stays
/// inside the screen of itself: the anchor lives in it. The anchor comes in
/// pixels of the frame.
#[must_use]
fn place_reduit(
    facteur: f64,
    taille: Size<i32, Physical>,
    echelle: f64,
    ancre: Point<i32, Physical>,
) -> (Point<i32, Physical>, Size<i32, Logical>) {
    let place = Point::from((
        (f64::from(ancre.x) * (1.0 - facteur)).round() as i32,
        (f64::from(ancre.y) * (1.0 - facteur)).round() as i32,
    ));
    let taille_placee = Size::<i32, Logical>::from((
        (f64::from(taille.w) / echelle * facteur).round() as i32,
        (f64::from(taille.h) / echelle * facteur).round() as i32,
    ));
    (place, taille_placee)
}

/// The geometry of the lens over the screen: which square of the rendered
/// frame it reads, and where that square is drawn. Above one, the square is
/// stretched over the whole screen; under one (DRI-2), the whole frame is
/// drawn again smaller, held about the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recadrage {
    /// The level the lens stands at, the factor of the drawing.
    pub facteur: f64,
    /// The square of the rendered frame the lens reads, in pixels of the
    /// frame.
    pub source: Rectangle<i32, Physical>,
    /// Where the drawn frame sits on the screen, in pixels: the origin
    /// above one — the square covers the screen whole — and the corner of
    /// the reduced frame of the dezoom.
    pub place: Point<i32, Physical>,
    /// The size the drawn frame takes on the screen, in logical pixels.
    pub taille_placee: Size<i32, Logical>,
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
        self.set_zoom(voulu);
    }

    /// Puts the lens at this level, and says it if that changes anything.
    pub fn set_zoom(&mut self, voulu: f64) {
        if voulu == self.zoom.facteur {
            return;
        }
        if voulu != 1.0 {
            // One zoom at a time.
            self.plane_zoom(crate::recul::Pas::A(100.0));
        }
        self.zoom.facteur = voulu;
        self.dire_zoom(voulu);
        self.redraw();
    }

    /// Says the level of the lens: the percent, or that it is closed.
    fn dire_zoom(&mut self, facteur: f64) {
        let texte = if facteur != 1.0 {
            format!("Zoom : {} % de l'écran", (facteur * 100.0).round() as u32)
        } else {
            "Zoom coupé".to_owned()
        };
        self.show_notice(texte, TEINTE, Some(DUREE));
    }

    /// The geometry of the lens over the frame (see [`Recadrage`]). The view
    /// the pointer is on is magnified — or drawn again smaller, at the
    /// dezoom — alone, like in Hyprland.
    #[must_use]
    pub fn recadrage_zoom(&self, taille: Size<i32, Physical>) -> Recadrage {
        let echelle = self.sorties[self.mouse_output()].echelle();
        let ancre: Point<i32, Physical> = self.mouse_or_center().to_physical_precise_round(echelle);
        let facteur = self.zoom.facteur;
        let ecran = Size::<i32, Logical>::from((
            (f64::from(taille.w) / echelle).round() as i32,
            (f64::from(taille.h) / echelle).round() as i32,
        ));
        if facteur < 1.0 {
            // The dezoom (DRI-2): the crop is the frame itself — the view
            // shows nothing beyond — drawn again smaller, held about the
            // anchor.
            let (place, taille_placee) = place_reduit(facteur, taille, echelle, ancre);
            return Recadrage {
                facteur,
                source: Rectangle::from_size(taille),
                place,
                taille_placee,
            };
        }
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
        Recadrage {
            facteur,
            source: Rectangle::new(loc, taille_source),
            place: Point::from((0, 0)),
            taille_placee: ecran,
        }
    }

    /// The point of the view seen at this place of the screen: through the
    /// lens, the screen shows the view from the square the pointer stands
    /// in, stretched — or the whole frame drawn again smaller, at the
    /// dezoom. The moves of the mouse and the clicks of the pointer go
    /// through it, so what one sees under the pointer is what one
    /// addresses. Closed, nothing changes.
    #[must_use]
    pub fn vue_sous(&self, ecran: Point<f64, Logical>) -> Point<f64, Logical> {
        if !self.zoom.actif() {
            return self.through_plane(ecran);
        }
        let sortie = &self.sorties[self.mouse_output()];
        let recadrage = self.recadrage_zoom(sortie.vue_pixels());
        let echelle = sortie.echelle();
        if recadrage.facteur < 1.0 {
            // The reduced frame: what the screen shows at this place is the
            // view at the same share of the drawn frame (DRI-2).
            let offset = Point::<f64, Logical>::from((
                f64::from(recadrage.place.x) / echelle,
                f64::from(recadrage.place.y) / echelle,
            ));
            return Point::from((
                (ecran.x - offset.x) / recadrage.facteur,
                (ecran.y - offset.y) / recadrage.facteur,
            ));
        }
        let loc = Point::from((
            f64::from(recadrage.source.loc.x) / echelle,
            f64::from(recadrage.source.loc.y) / echelle,
        ));
        loc + Point::from((ecran.x / recadrage.facteur, ecran.y / recadrage.facteur))
    }
}

/// The elements of the lens: the whole scene of the view, the cursor on top
/// of it, rendered apart into a texture, and the square the lens shows,
/// stretched back over the whole screen — or the whole frame drawn again
/// smaller, at the dezoom (DRI-2). One element only: the damage of a lens
/// frame is the whole image anyway, the way Hyprland damages it whole while
/// its zoom stands.
pub(crate) fn elements_grossis(
    moteur: &mut GlesRenderer,
    scene: &Scene<'_>,
    curseur: Option<&mut curseur::Curseur>,
    taille: Size<i32, Physical>,
    echelle: f64,
    recadrage: Recadrage,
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
    // The square over the screen. `src` carries pixels of the texture,
    // `size` the logical size the drawn frame takes, `location` its corner:
    // the scale falls out of the two. Above one, the square is stretched
    // over the whole screen; under one, the whole frame is drawn again
    // smaller at the corner the lens held it about (DRI-2).
    let ecran = Size::<i32, Logical>::from((
        (f64::from(taille.w) / echelle).round() as i32,
        (f64::from(taille.h) / echelle).round() as i32,
    ));
    let rendu = if recadrage.facteur < 1.0 {
        TextureRenderElement::from_texture_with_damage(
            Id::new(),
            moteur.context_id(),
            Point::<f64, Physical>::from((
                f64::from(recadrage.place.x),
                f64::from(recadrage.place.y),
            )),
            texture,
            1,
            Transform::Normal,
            None,
            Some(Rectangle::<f64, Logical>::new(
                Point::from((0.0, 0.0)),
                Size::from((f64::from(taille.w), f64::from(taille.h))),
            )),
            Some(recadrage.taille_placee),
            None,
            DamageSnapshot::empty(),
            Kind::Unspecified,
        )
    } else {
        TextureRenderElement::from_texture_with_damage(
            Id::new(),
            moteur.context_id(),
            Point::<f64, Physical>::from((0.0, 0.0)),
            texture,
            1,
            Transform::Normal,
            None,
            Some(Rectangle::<f64, Logical>::new(
                Point::from((
                    f64::from(recadrage.source.loc.x),
                    f64::from(recadrage.source.loc.y),
                )),
                Size::from((
                    f64::from(recadrage.source.size.w),
                    f64::from(recadrage.source.size.h),
                )),
            )),
            Some(ecran),
            None,
            DamageSnapshot::empty(),
            Kind::Unspecified,
        )
    };
    Ok(vec![Element::Flou(rendu)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps: the percents sorted, without a double, without the one
    /// hundred itself — the closed lens. The ones under it are steps of the
    /// dezoom, kept.
    #[test]
    fn les_etapes_montent_et_excluent_le_cent() {
        let zoom = |etapes: Vec<u32>| crate::reglages::Zoom {
            facteur: 1.0,
            etapes,
            plan: Vec::new(),
        };
        assert_eq!(etapes(&zoom(vec![300, 150, 200])), [1.5, 2.0, 3.0]);
        // The dezoom walks with the rest (DRI-2); the one hundred is no
        // step at all, and a zero percent would divide the mapping by it.
        assert_eq!(
            etapes(&zoom(vec![100, 50, 75, 300, 150, 200, 0])),
            [0.5, 0.75, 1.5, 2.0, 3.0]
        );
        assert_eq!(etapes(&zoom(vec![200, 200, 150])), [1.5, 2.0]);
    }

    /// The reduced frame of the dezoom: at 50 % of a 1280×800 frame at
    /// scale one, 640×400, held so the anchor at the center keeps its point
    /// — the corner at (320, 200). At a corner, the reduced frame hugs the
    /// same corner: it never leaves the screen of itself.
    #[test]
    fn la_vue_reduite_se_tient_sur_son_ancre() {
        let taille = Size::<i32, Physical>::from((1280, 800));
        let (place, taille_placee) = place_reduit(0.5, taille, 1.0, Point::from((640, 400)));
        assert_eq!(taille_placee, Size::<i32, Logical>::from((640, 400)));
        assert_eq!(place, Point::<i32, Physical>::from((320, 200)));
        let (place, taille_placee) = place_reduit(0.75, taille, 1.0, Point::from((0, 0)));
        assert_eq!(taille_placee, Size::<i32, Logical>::from((960, 600)));
        assert_eq!(place, Point::<i32, Physical>::from((0, 0)));
    }
}
