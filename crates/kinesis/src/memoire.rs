//! What the rendering keeps from one image to the next, so that an image
//! only redraws what changed.
//!
//! Smithay follows the damage of an image by the identity of its elements:
//! one that comes back under the same identity, at the same place, with the
//! same version, is not drawn again. An element born anew at every image is
//! damaged whole at every image, and wakes the whole screen for nothing. So:
//!
//! - what is drawn from numbers alone — the shadow, the border ring, a title
//!   — has the identity of these numbers ([`identity`], [`drawing`]): the same
//!   numbers are the same element, other numbers are another one;
//! - what is drawn apart into a texture keeps this texture ([`Toile`]), and
//!   repaints it only where its own pieces changed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformValue,
};
use smithay::backend::renderer::utils::{
    CommitCounter, DamageBag, DamageSet, DamageSnapshot, OpaqueRegions,
};
use smithay::backend::renderer::{Bind, Offscreen, Texture as _};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};

/// Whose piece this is: the window, what it is of it, and its rank among the
/// pieces of this kind. Two elements of one image never share an identity:
/// Smithay would not see one of them leave.
pub type Proprietaire = (u64, &'static str, usize);

/// Where a texture is kept for: the output, and what draws there. Two
/// drawings that follow each other at the same place repaint only what
/// differs between them; at two places, they do not disturb each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lieu {
    pub sortie: u32,
    pub usage: Usage,
}

impl Lieu {
    /// One more image without what was kept for this place. False, it waited
    /// long enough: a capture takes its images at its own rhythm, the others
    /// follow the screen.
    pub fn wait(&self, absences: &mut u32) -> bool {
        *absences += 1;
        *absences
            <= match self.usage {
                Usage::Ecran | Usage::Recul => 1,
                Usage::Capture => 60,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Usage {
    Ecran,
    /// The plane seen from farther (ZOO-1).
    Recul,
    Capture,
}

/// How many drawings a generation holds.
const GENERATION: usize = 512;

/// A memory that forgets what is no longer asked for: what was not read
/// during a whole generation leaves with it.
struct DeuxAges<K, V> {
    jeune: HashMap<K, V>,
    vieux: HashMap<K, V>,
}

impl<K: Eq + Hash, V: Clone> DeuxAges<K, V> {
    fn new() -> Self {
        Self {
            jeune: HashMap::new(),
            vieux: HashMap::new(),
        }
    }

    fn get_or(&mut self, cle: K, faire: impl FnOnce() -> V) -> V {
        if let Some(valeur) = self.jeune.get(&cle) {
            return valeur.clone();
        }
        let valeur = self.vieux.remove(&cle).unwrap_or_else(faire);
        if self.jeune.len() >= GENERATION {
            self.vieux = std::mem::take(&mut self.jeune);
        }
        self.jeune.insert(cle, valeur.clone());
        valeur
    }
}

/// An image made of numbers, and its place.
type Dessin = Option<(MemoryRenderBuffer, Point<i32, Physical>)>;

thread_local! {
    static IDENTITES: RefCell<DeuxAges<(Proprietaire, Vec<u32>), Id>> =
        RefCell::new(DeuxAges::new());
    static DESSINS: RefCell<DeuxAges<(Proprietaire, Vec<u32>), Dessin>> =
        RefCell::new(DeuxAges::new());
}

/// The identity of what these numbers draw: the same as long as they are.
pub fn identity(a: Proprietaire, nombres: Vec<u32>) -> Id {
    IDENTITES.with_borrow_mut(|tenues| tenues.get_or((a, nombres), Id::new))
}

/// The image these numbers draw, made once.
pub fn drawing(a: Proprietaire, nombres: Vec<u32>, faire: impl FnOnce() -> Dessin) -> Dessin {
    DESSINS.with_borrow_mut(|tenus| tenus.get_or((a, nombres), faire))
}

/// The numbers of these uniforms. Their names go untold: the piece a program
/// draws always gives it the same ones.
pub fn numbers(uniforms: &[Uniform<'_>]) -> Vec<u32> {
    let mut nombres = Vec::with_capacity(uniforms.len() * 4);
    for uniform in uniforms {
        match uniform.value {
            UniformValue::_1f(a) => nombres.push(a.to_bits()),
            UniformValue::_2f(a, b) => nombres.extend([a, b].map(f32::to_bits)),
            UniformValue::_3f(a, b, c) => nombres.extend([a, b, c].map(f32::to_bits)),
            UniformValue::_4f(a, b, c, d) => nombres.extend([a, b, c, d].map(f32::to_bits)),
            UniformValue::_1i(a) => nombres.push(a as u32),
            ref autre => nombres.extend(format!("{autre:?}").bytes().map(u32::from)),
        }
    }
    nombres
}

/// The numbers of these rectangles, seen from this corner.
pub fn places(
    rectangles: &[Rectangle<i32, Physical>],
    coin: Point<i32, Physical>,
) -> impl Iterator<Item = u32> {
    rectangles.iter().flat_map(move |rect| {
        let loin = rect.loc - coin;
        [loin.x, loin.y, rect.size.w, rect.size.h].map(|nombre| nombre as u32)
    })
}

/// A piece drawn from a texture that stays: only what changed in the texture
/// is damaged, and the piece moves for the price of its two places.
#[derive(Debug)]
pub struct Calque {
    id: Id,
    degats: DamageSnapshot<i32, Physical>,
    texture: GlesTexture,
    place: Rectangle<i32, Physical>,
    alpha: f32,
    decoupe: Option<(GlesTexProgram, Vec<Uniform<'static>>)>,
    /// What of it hides everything behind, from its own corner.
    opaques: Vec<Rectangle<i32, Physical>>,
}

impl Element for Calque {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.degats.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.texture.size().to_f64())
    }

    fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
        self.place
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }

    fn damage_since(
        &self,
        _: Scale<f64>,
        depuis: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let entier = || DamageSet::from_slice(&[Rectangle::from_size(self.place.size)]);
        let taille = self.texture.size();
        match self.degats.damage_since(depuis) {
            Some(degats) if degats.is_empty() => degats,
            // Stretched, a pixel of the texture falls on several.
            Some(degats) if (taille.w, taille.h) == (self.place.size.w, self.place.size.h) => {
                degats
            }
            _ => entier(),
        }
    }

    fn opaque_regions(&self, _: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.alpha < 1.0 {
            return OpaqueRegions::default();
        }
        self.opaques.iter().copied().collect()
    }
}

impl RenderElement<GlesRenderer> for Calque {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        _: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        let (programme, uniforms) = match &self.decoupe {
            Some((programme, uniforms)) => (Some(programme), &uniforms[..]),
            None => (None, &[][..]),
        };
        frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            opaques,
            Transform::Normal,
            self.alpha,
            programme,
            uniforms,
        )
    }
}

/// The identity of a texture that stays, and what changed in it lately.
pub struct Suite {
    id: Id,
    degats: DamageBag<i32, Physical>,
    /// The numbers it was last cut with.
    forme: Vec<u32>,
}

impl Suite {
    pub fn new() -> Self {
        Self {
            id: Id::new(),
            degats: DamageBag::new(8),
            forme: Vec::new(),
        }
    }

    /// These places of the texture were just repainted.
    pub fn repainted(&mut self, places: impl IntoIterator<Item = Rectangle<i32, Physical>>) {
        self.degats.add(places);
    }

    /// The piece that shows this texture there, cut by this program.
    pub fn show(
        &mut self,
        texture: &GlesTexture,
        place: Rectangle<i32, Physical>,
        alpha: f32,
        decoupe: Option<(GlesTexProgram, Vec<Uniform<'static>>)>,
        opaques: Vec<Rectangle<i32, Physical>>,
    ) -> Calque {
        let forme = decoupe
            .as_ref()
            .map_or_else(Vec::new, |(_, uniforms)| numbers(uniforms));
        if forme != self.forme {
            self.forme = forme;
            self.degats.reset();
        }
        Calque {
            id: self.id.clone(),
            degats: self.degats.snapshot(),
            texture: texture.clone(),
            place,
            alpha,
            decoupe,
            opaques,
        }
    }
}

/// A texture pieces are drawn into, and that keeps them.
pub struct Toile {
    pub texture: GlesTexture,
    taille: Size<i32, Physical>,
    echelle: f64,
    suivi: OutputDamageTracker,
    /// It holds an image already.
    peinte: bool,
    /// How many images of its output did without it.
    pub absences: u32,
    pub suite: Suite,
}

impl Toile {
    pub fn new(
        moteur: &mut GlesRenderer,
        taille: Size<i32, Physical>,
        echelle: f64,
    ) -> Option<Self> {
        let texture = moteur
            .create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())
            .ok()?;
        Some(Self {
            texture,
            taille,
            echelle,
            suivi: OutputDamageTracker::new(taille, echelle, Transform::Normal),
            peinte: false,
            absences: 0,
            suite: Suite::new(),
        })
    }

    pub fn fits(&self, taille: Size<i32, Physical>, echelle: f64) -> bool {
        self.taille == taille && self.echelle == echelle
    }

    /// Draws these pieces, where they changed since the last time. Returns
    /// the places repainted; None, the drawing failed and the texture is
    /// worth nothing anymore.
    pub fn paint<E: RenderElement<GlesRenderer>>(
        &mut self,
        moteur: &mut GlesRenderer,
        pieces: &[E],
    ) -> Option<Vec<Rectangle<i32, Physical>>> {
        let age = usize::from(std::mem::replace(&mut self.peinte, true));
        let mut cible = moteur.bind(&mut self.texture).ok()?;
        let rendu = self
            .suivi
            .render_output(moteur, &mut cible, age, pieces, [0.0; 4])
            .ok()?;
        let places = rendu.damage.cloned().unwrap_or_default();
        self.suite.repainted(places.iter().copied());
        Some(places)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_numbers_are_the_same_piece() {
        let une = identity((1, "essai", 0), vec![1, 2, 3]);
        assert_eq!(une, identity((1, "essai", 0), vec![1, 2, 3]));
        assert_ne!(une, identity((1, "essai", 0), vec![1, 2, 4]));
        // Two windows that look alike stay two windows.
        assert_ne!(une, identity((2, "essai", 0), vec![1, 2, 3]));
    }

    #[test]
    fn what_is_read_stays_and_the_rest_leaves() {
        let mut memoire = DeuxAges::new();
        let mut faits = 0;
        for tour in 0..4 * GENERATION {
            memoire.get_or(usize::MAX, || faits += 1);
            memoire.get_or(tour, || ());
        }
        assert_eq!(faits, 1);
        assert!(memoire.jeune.len() + memoire.vieux.len() <= 2 * GENERATION);
    }
}
