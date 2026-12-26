//! The decor of the windows (REN-1): the rounded corners, the border ring,
//! the shadow, the blur behind the translucent ones, and the opening they
//! all go through.
//!
//! Hyprland carves the corners of its windows in the fragment shader of each
//! surface, and draws the border and the shadow as quads around them, with
//! the falloffs of `rounding.glsl`, `border.glsl` and `shadow.glsl`.
//! Kinesis does the same, with its own programs: the contents of a window
//! with corners are rendered apart into a texture — the corner of a rounded
//! window may show what lies beneath it, another window as well as the
//! background, so the cut cannot be painted over — and the shadow and the
//! border are quads drawn by their own programs.
//!
//! A window opens the way Hyprland opens it: it fades in and pops in from a
//! few pixels about the center of its tile, along the curve the leaves of
//! `hl.animation` declare ([`crate::animations`]). While it runs, the whole
//! window is rendered apart at its goal and drawn again at the box of the
//! instant, the way the transformed windows of Hyprland are.
//!
//! What is honestly not done, and says so:
//!
//! - the blur of a window whose own buffer is translucent while its opacity
//!   is one: the blur wakes on the opacity (and the fade of the opening),
//!   the way the rules of Hyprland make theirs; the windows whose pixels
//!   alone are see-through keep the plain view behind them;
//! - the variants of the blur of Hyprland 0.57 beyond the Kawase (`variant`
//!   0), the `xray` mode, and the blur of the popups and the input methods;
//!   the settings are held, the passes are not drawn;
//! - the closing of the windows, the moves of `slide` and `gnome`, and the
//!   fade of the layers and of the borders: the opening alone is animated;
//! - the mouse through a curved corner: Hyprland lets it fall onto the
//!   window below (`isInCurvedCorner`), Kinesis still aims at the square
//!   window.

use anyhow::{Context, Result};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind, RenderElement};
use smithay::backend::renderer::gles::element::TextureShaderElement;
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture, Uniform,
    UniformName, UniformType,
};
use smithay::backend::renderer::utils::{CommitCounter, DamageSnapshot};
use smithay::backend::renderer::{Bind, ContextId, Offscreen, Renderer};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};

use crate::direct;
use crate::fenetres::{Place, Suivie};
use crate::reglages;
use crate::rendu::Element as Piece;
use kinesis_core::{Etat, Plein};

/// The programs of the decor, compiled once, reused at every image.
pub struct Habillage {
    /// The shadow, behind a window.
    pub ombre: GlesPixelProgram,
    /// The border ring, around a window with corners.
    pub bord: GlesPixelProgram,
    /// The cut of the corners, over the texture of a window's contents.
    pub decoupe: GlesTexProgram,
    /// The blur behind the translucent windows (REN-1).
    pub flou: crate::flou::Passe,
}

/// Hyprland clamps its powers like this, and its rounding grows with the
/// power, to keep the roundness one sees.
const PUISSANCE_ARRONDIS: std::ops::RangeInclusive<f32> = 1.0..=10.0;
const PUISSANCE_OMBRE: std::ops::RangeInclusive<f32> = 1.0..=4.0;

impl Habillage {
    pub fn new(moteur: &mut GlesRenderer) -> Result<Self> {
        let ombre = moteur
            .compile_custom_pixel_shader(
                include_str!("../shaders/ombre.frag"),
                &[
                    UniformName::new("taille", UniformType::_2f),
                    UniformName::new("haut_gauche", UniformType::_2f),
                    UniformName::new("bas_droite", UniformType::_2f),
                    UniformName::new("rayon", UniformType::_1f),
                    UniformName::new("puissance_arrondis", UniformType::_1f),
                    UniformName::new("portee", UniformType::_1f),
                    UniformName::new("puissance", UniformType::_1f),
                    UniformName::new("couleur", UniformType::_3f),
                ],
            )
            .context("shader de l'ombre")?;
        let bord = moteur
            .compile_custom_pixel_shader(
                include_str!("../shaders/bord.frag"),
                &[
                    UniformName::new("taille", UniformType::_2f),
                    UniformName::new("epaisseur", UniformType::_1f),
                    UniformName::new("rayon_interieur", UniformType::_1f),
                    UniformName::new("rayon_exterieur", UniformType::_1f),
                    UniformName::new("puissance_arrondis", UniformType::_1f),
                    UniformName::new("couleur", UniformType::_3f),
                ],
            )
            .context("shader de la bordure")?;
        let decoupe = moteur
            .compile_custom_texture_shader(
                include_str!("../shaders/fenetre.frag"),
                &[
                    UniformName::new("taille", UniformType::_2f),
                    UniformName::new("rayon", UniformType::_1f),
                    UniformName::new("puissance", UniformType::_1f),
                ],
            )
            .context("shader des coins")?;
        let flou = crate::flou::Passe::new(moteur).context("shaders du flou")?;
        Ok(Self {
            ombre,
            bord,
            decoupe,
            flou,
        })
    }
}

/// A quad drawn by one of the decor's programs: the shadow, or the border
/// ring. The drawing keeps one geometry and one set of uniforms; what the
/// program shades is told by `morceaux` — the damage of the draw, cut to
/// the bands that stand out of the window, so a redraw only shades what
/// shows instead of the whole inflated square.
#[derive(Debug, Clone)]
pub struct Quad {
    programme: GlesPixelProgram,
    id: Id,
    version: CommitCounter,
    place: Rectangle<i32, Physical>,
    morceaux: Vec<Rectangle<i32, Physical>>,
    alpha: f32,
    uniforms: Vec<Uniform<'static>>,
}

impl Quad {
    pub fn new(
        programme: GlesPixelProgram,
        place: Rectangle<i32, Physical>,
        morceaux: Vec<Rectangle<i32, Physical>>,
        alpha: f32,
        uniforms: Vec<Uniform<'static>>,
    ) -> Self {
        Self {
            programme,
            id: Id::new(),
            version: CommitCounter::default(),
            place,
            morceaux,
            alpha,
            uniforms,
        }
    }
}

impl smithay::backend::renderer::element::Element for Quad {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.version
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::<f64, Buffer>::from_size(Size::<f64, Buffer>::from((
            self.place.size.w as f64,
            self.place.size.h as f64,
        )))
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.place
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for Quad {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), GlesError> {
        // The damage comes in the space of the whole drawing; the bands sit
        // at their place on the view. Each band shades the part of the
        // damage that falls on itself, read at its own place. The bands are
        // disjoint, and so stay the pieces of the cut.
        let sienne: Vec<_> = damage
            .iter()
            .flat_map(|rect| {
                let origine = Point::from((-self.place.loc.x, -self.place.loc.y));
                self.morceaux.iter().filter_map(move |bande| {
                    let locale = Rectangle::new(bande.loc + origine, bande.size);
                    rect.intersection(locale)
                })
            })
            .collect();
        if sienne.is_empty() {
            return Ok(());
        }
        frame.render_pixel_shader_to(
            &self.programme,
            src,
            dst,
            Size::<i32, Buffer>::from((self.place.size.w, self.place.size.h)),
            Some(&sienne),
            self.alpha,
            &self.uniforms,
        )
    }
}

/// True when this window is dressed: it has corners to cut, or a shadow to
/// cast. A full screen window, like an undressed one, stays square and casts
/// nothing: it covers its screen whole, the way Hyprland leaves it.
fn habillee(suivie: &Suivie, place: &Place, decor: &reglages::Decor) -> bool {
    if place.etat == Etat::Pleine(Plein::Entier) {
        return false;
    }
    let muree = suivie.jugement.border().is_none_or(|b| b > 0.0);
    decor.arrondis > 0 || (decor.ombre.actif && muree)
}

/// The whole of one window as rendering pieces, dressed (REN-1): its shadow
/// behind, its contents with the corners cut above, and its border following
/// the arcs. None, this window keeps the plain path of
/// [`direct::fenetre_elements`]: square corners, flat border sides, no
/// shadow.
pub(crate) fn fenetre_decoree(
    moteur: &mut GlesRenderer,
    habillage: Option<&Habillage>,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Option<Vec<Piece>> {
    let habillage = habillage?;
    if !habillee(suivie, &place, decor) {
        return None;
    }
    let puissance = decor
        .puissance_arrondis
        .clamp(*PUISSANCE_ARRONDIS.start(), *PUISSANCE_ARRONDIS.end());
    // The radius of the contents, the way Hyprland computes it: it grows
    // with the power, to keep the roundness one sees.
    let arrondis =
        (f64::from(decor.arrondis) * (f64::from(puissance) / 2.0) * echelle).round() as i32;
    // No border here when the window has none: a phantom ring of one pixel
    // would paint over the corners.
    let bord = (f64::from(suivie.bord) * echelle).round() as i32;
    let fois = Scale::from(echelle);
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let boite = Rectangle::new(coin - vue, place.boite.size.to_physical_precise_round(fois));
    let muree = suivie.jugement.border().is_none_or(|b| b > 0.0);
    // The shadow, if there is one. The list of a scene goes from the closest
    // to the farthest and the painter follows it backwards: the shadow,
    // pushed last, stands behind its window — and over the windows below it,
    // the way Hyprland lets its shadows fall.
    let ombre_portee = (decor.ombre.actif && muree && place.etat != Etat::Pleine(Plein::Entier))
        .then(|| {
            let teinte = if suivie.actif {
                decor.ombre.couleur
            } else {
                decor.ombre.couleur_inactive.unwrap_or(decor.ombre.couleur)
            };
            (teinte.0[3] > 0.001).then(|| {
                ombre(
                    &habillage.ombre,
                    decor,
                    teinte,
                    &boite,
                    arrondis,
                    bord,
                    echelle,
                    suivie.opacite,
                )
            })
        })
        .flatten();
    let mut elements = Vec::new();

    if arrondis > 0 {
        // The contents, rendered apart at their own corner: they come back
        // with the corners cut, and the border follows the arcs instead of
        // the flat sides.
        let pieces =
            direct::fenetre_elements_sous(moteur, suivie, place, vue, echelle, coin, false);
        elements.push(contenu_coupe(
            moteur, habillage, &pieces, &boite, arrondis, puissance, echelle,
        )?);
        if bord > 0
            && muree
            && let Some(anneau) = anneau(&habillage.bord, suivie, &boite, bord, arrondis, puissance)
        {
            elements.push(anneau);
        }
    } else {
        // Corners square, shadow only: the plain pieces, flat border with
        // them, at their place on the view.
        let pieces = direct::fenetre_elements_sous(
            moteur,
            suivie,
            place,
            vue,
            echelle,
            Point::from((0, 0)),
            true,
        );
        elements.extend(pieces);
    }
    if let Some(ombre) = ombre_portee {
        elements.push(Piece::Ombre(ombre));
    }
    Some(elements)
}

/// The shadow of one window, the way Hyprland spreads it: the window with
/// its border, inflated by the range, scaled about its center, carried by
/// its offset. The square that carries it draws only its four bands —
/// above, below, and one on each side between them — so a redraw shades
/// what stands out of the window instead of the pixels the window covers.
#[allow(clippy::too_many_arguments)]
fn ombre(
    programme: &GlesPixelProgram,
    decor: &reglages::Decor,
    teinte: reglages::CouleurAlpha,
    boite: &Rectangle<i32, Physical>,
    arrondis: i32,
    bord: i32,
    echelle: f64,
    opacite: f32,
) -> Quad {
    let portee = (f64::from(decor.ombre.portee) * echelle).round() as i32;
    let echelle_ombre = f64::from(decor.ombre.echelle.clamp(0.01, 2.0));
    // The window box, with its border: the shadow hugs it.
    let muree = Rectangle::new(
        boite.loc - Point::from((bord, bord)),
        boite.size + Size::from((2 * bord, 2 * bord)),
    );
    let taille = Size::from((
        (f64::from(muree.size.w) * echelle_ombre).round() as i32,
        (f64::from(muree.size.h) * echelle_ombre).round() as i32,
    )) + Size::from((2 * portee, 2 * portee));
    let centre = muree.loc + muree.size.downscale(2);
    let decalage = Point::from((
        (f64::from(decor.ombre.decalage[0]) * echelle).round() as i32,
        (f64::from(decor.ombre.decalage[1]) * echelle).round() as i32,
    ));
    let place = Rectangle::new(centre - taille.downscale(2) + decalage, taille);
    // Where the window stands in the quad, after the scale and the offset.
    let haut_gauche = [
        f64::from(place.loc.x - muree.loc.x) as f32,
        f64::from(place.loc.y - muree.loc.y) as f32,
    ];
    let bas_droite = [
        haut_gauche[0] + muree.size.w as f32,
        haut_gauche[1] + muree.size.h as f32,
    ];
    let [r, g, b, a] = teinte.0;
    let puissance = decor
        .ombre
        .puissance
        .clamp(*PUISSANCE_OMBRE.start(), *PUISSANCE_OMBRE.end());
    let puissance_arrondis = decor
        .puissance_arrondis
        .clamp(*PUISSANCE_ARRONDIS.start(), *PUISSANCE_ARRONDIS.end());
    let rayon = if arrondis > 0 {
        (arrondis + bord).max(0) as f32
    } else {
        0.0
    };
    let uniforms = vec![
        Uniform::new("taille", [taille.w as f32, taille.h as f32]),
        Uniform::new("haut_gauche", haut_gauche),
        Uniform::new("bas_droite", bas_droite),
        Uniform::new("rayon", rayon),
        Uniform::new("puissance_arrondis", puissance_arrondis),
        Uniform::new("portee", portee as f32),
        Uniform::new("puissance", puissance),
        Uniform::new("couleur", [r, g, b]),
    ];
    // The four bands, in the square's own space: above and below, the whole
    // width — they carry the corners — and the sides between the two.
    let bande = portee.max(0);
    let morceaux = [
        Rectangle::new(place.loc, Size::from((place.size.w, bande))),
        Rectangle::new(
            Point::from((place.loc.x, place.loc.y + place.size.h - bande)),
            Size::from((place.size.w, bande)),
        ),
        Rectangle::new(
            Point::from((place.loc.x, place.loc.y + bande)),
            Size::from((bande, place.size.h - 2 * bande)),
        ),
        Rectangle::new(
            Point::from((place.loc.x + place.size.w - bande, place.loc.y + bande)),
            Size::from((bande, place.size.h - 2 * bande)),
        ),
    ]
    .into_iter()
    .filter(|bande| bande.size.w > 0 && bande.size.h > 0)
    .collect();
    Quad::new(programme.clone(), place, morceaux, a * opacite, uniforms)
}

/// The contents of a window, rendered apart into a texture and handed back
/// with the corners cut: the piece that draws them. The pieces were built
/// under `coin` (their screen corner): they fill the texture from its own
/// corner.
#[allow(clippy::too_many_arguments)]
fn contenu_coupe(
    moteur: &mut GlesRenderer,
    habillage: &Habillage,
    pieces: &[Piece],
    boite: &Rectangle<i32, Physical>,
    arrondis: i32,
    puissance: f32,
    echelle: f64,
) -> Option<Piece> {
    let taille = Size::from((boite.size.w.max(1), boite.size.h.max(1)));
    let mut texture: GlesTexture = moteur
        .create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())
        .ok()?;
    {
        let mut cible = moteur.bind(&mut texture).ok()?;
        let mut suivi = OutputDamageTracker::new(taille, echelle, Transform::Normal);
        suivi
            .render_output(moteur, &mut cible, 0, pieces, [0.0, 0.0, 0.0, 0.0])
            .ok()?;
    }
    let rendu = TextureRenderElement::from_texture_with_damage(
        Id::new(),
        ContextId::new(),
        boite.loc.to_f64(),
        texture,
        1,
        Transform::Normal,
        None,
        Some(Rectangle::<f64, Logical>::from_size(
            Size::<f64, Logical>::from((taille.w as f64, taille.h as f64)),
        )),
        Some(Size::from((
            (f64::from(taille.w) / echelle).round() as i32,
            (f64::from(taille.h) / echelle).round() as i32,
        ))),
        None,
        DamageSnapshot::empty(),
        Kind::Unspecified,
    );
    let element = TextureShaderElement::new(
        rendu,
        habillage.decoupe.clone(),
        vec![
            Uniform::new("taille", [taille.w as f32, taille.h as f32]),
            Uniform::new("rayon", arrondis.max(0) as f32),
            Uniform::new("puissance", puissance),
        ],
    );
    Some(Piece::Decore(element))
}

/// The border ring of a window with corners: between the box of the contents
/// and the one of the whole window.
#[allow(clippy::too_many_arguments)]
fn anneau(
    programme: &GlesPixelProgram,
    suivie: &Suivie,
    boite: &Rectangle<i32, Physical>,
    bord: i32,
    arrondis: i32,
    puissance: f32,
) -> Option<Piece> {
    let teinte = suivie.cadre.teinte()?;
    let place = Rectangle::new(
        boite.loc - Point::from((bord, bord)),
        boite.size + Size::from((2 * bord, 2 * bord)),
    );
    // The same correction as Hyprland: the outer arc of the border keeps
    // clear of the corners when the power bends them harder.
    let correction =
        f64::from(bord) * (std::f64::consts::SQRT_2 - 1.0) * (2.0 - f64::from(puissance)).max(0.0);
    let rayon_exterieur = (f64::from(arrondis) + f64::from(bord) - correction).max(0.0);
    let uniforms = vec![
        Uniform::new("taille", [place.size.w as f32, place.size.h as f32]),
        Uniform::new("epaisseur", bord as f32),
        Uniform::new("rayon_interieur", arrondis.max(0) as f32),
        Uniform::new("rayon_exterieur", rayon_exterieur as f32),
        Uniform::new("puissance_arrondis", puissance),
        Uniform::new("couleur", [teinte[0], teinte[1], teinte[2]]),
    ];
    Some(Piece::Ombre(Quad::new(
        programme.clone(),
        place,
        vec![place],
        suivie.opacite,
        uniforms,
    )))
}

/// A window while its opening still runs (REN-1): what it is drawn as, and
/// where.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Animee {
    /// The box it is drawn at, in pixels of the view: smaller than its own
    /// while it pops in, held about the center of the goal box.
    pub boite: Rectangle<i32, Physical>,
    /// Where the curve stands: the fade of the whole window, from 0 to 1.
    pub pointe: f32,
}

/// The opening of this window at this instant. None when it is done: the
/// window then goes through the plain paths.
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn en_ouverture(
    place: &Place,
    pas: crate::animations::Pas,
    recit: &crate::animations::Ouverture,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Option<Animee> {
    if pas.finie {
        return None;
    }
    let fois = Scale::from(echelle);
    // The goal box, in pixels of the view.
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let but = Rectangle::new(coin - vue, place.boite.size.to_physical_precise_round(fois));
    if but.size.w < 1 || but.size.h < 1 {
        return None;
    }
    // The size the popin starts from: the part of the style of the goal
    // size, held to at least five logical pixels and to the goal size — the
    // clamp of Hyprland — about the center of the goal box.
    let part = crate::animations::part_du_style(&recit.style);
    let debut = Size::<i32, Logical>::from((
        ((f64::from(place.boite.size.w) * part).round() as i32).clamp(5, place.boite.size.w.max(1)),
        ((f64::from(place.boite.size.h) * part).round() as i32).clamp(5, place.boite.size.h.max(1)),
    ));
    let pointe = f64::from(pas.pointe.clamp(0.0, 1.0));
    let taille = Size::from((
        (f64::from(debut.w) + (f64::from(but.size.w) - f64::from(debut.w)) * pointe).round() as i32,
        (f64::from(debut.h) + (f64::from(but.size.h) - f64::from(debut.h)) * pointe).round() as i32,
    ));
    let taille = taille.clamp(Size::from((1, 1)), but.size);
    let centre = but.loc + but.size.downscale(2);
    Some(Animee {
        boite: Rectangle::new(centre - taille.downscale(2), taille),
        pointe: pas.pointe,
    })
}

/// The whole of one window while it opens (REN-1): everything it shows at
/// its goal — contents, menus, flat border — rendered apart into a texture
/// and drawn again at the box of the instant, scaled about the center, with
/// the corners cut there and the shadow behind. None, and the plain path
/// draws it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fenetre_en_ouverture(
    moteur: &mut GlesRenderer,
    habillage: Option<&Habillage>,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
    animee: Animee,
) -> Option<Vec<Piece>> {
    let fois = Scale::from(echelle);
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let but = Rectangle::new(coin - vue, place.boite.size.to_physical_precise_round(fois));
    if but.size.w < 1 || but.size.h < 1 {
        return None;
    }
    // The window at its goal, into a texture: the plain pieces, built under
    // `coin` so they fill it from its own corner.
    let pieces = direct::fenetre_elements_sous(moteur, suivie, place, vue, echelle, coin, true);
    let mut texture: GlesTexture = moteur
        .create_buffer(Fourcc::Abgr8888, (but.size.w, but.size.h).into())
        .ok()?;
    {
        let mut cible = moteur.bind(&mut texture).ok()?;
        let mut suivi = OutputDamageTracker::new(but.size, echelle, Transform::Normal);
        suivi
            .render_output(moteur, &mut cible, 0, &pieces, [0.0, 0.0, 0.0, 0.0])
            .ok()?;
    }
    // The draw of the instant: the texture read whole, drawn at the box of
    // the instant — `src` carries pixels, like the cut of the corners does,
    // and `size` the true logical size of the box.
    let rendu = TextureRenderElement::from_texture_with_damage(
        Id::new(),
        moteur.context_id(),
        animee.boite.loc.to_f64(),
        texture,
        1,
        Transform::Normal,
        Some(animee.pointe),
        Some(Rectangle::<f64, Logical>::from_size(
            Size::<f64, Logical>::from((but.size.w as f64, but.size.h as f64)),
        )),
        Some(Size::from((
            (f64::from(animee.boite.size.w) / echelle).round() as i32,
            (f64::from(animee.boite.size.h) / echelle).round() as i32,
        ))),
        None,
        DamageSnapshot::empty(),
        Kind::Unspecified,
    );
    // The radius of the corners, at the size of the instant: it grows with
    // the window, the way the rounding of Hyprland does on its transformed
    // windows.
    let puissance = decor
        .puissance_arrondis
        .clamp(*PUISSANCE_ARRONDIS.start(), *PUISSANCE_ARRONDIS.end());
    let arrondis =
        (f64::from(decor.arrondis) * (f64::from(puissance) / 2.0) * echelle).round() as i32;
    let partie = f64::from(animee.boite.size.w) / f64::from(but.size.w);
    let rayon_anime = (f64::from(arrondis) * partie).round().max(0.0) as f32;
    let element = if arrondis > 0 {
        let habillage = habillage?;
        Piece::Decore(TextureShaderElement::new(
            rendu,
            habillage.decoupe.clone(),
            vec![
                Uniform::new(
                    "taille",
                    [animee.boite.size.w as f32, animee.boite.size.h as f32],
                ),
                Uniform::new("rayon", rayon_anime),
                Uniform::new("puissance", puissance),
            ],
        ))
    } else {
        Piece::Flou(rendu)
    };
    let mut elements = vec![element];
    // The shadow follows the box of the instant, and fades with it.
    let muree = suivie.jugement.border().is_none_or(|b| b > 0.0);
    if let Some(habillage) = habillage
        && decor.ombre.actif
        && muree
    {
        let teinte = if suivie.actif {
            decor.ombre.couleur
        } else {
            decor.ombre.couleur_inactive.unwrap_or(decor.ombre.couleur)
        };
        if teinte.0[3] > 0.001 {
            let arrondis_anime = (f64::from(arrondis) * partie).round().max(0.0) as i32;
            elements.push(Piece::Ombre(ombre(
                &habillage.ombre,
                decor,
                teinte,
                &animee.boite,
                arrondis_anime,
                suivie.bord,
                echelle,
                suivie.opacite * animee.pointe,
            )));
        }
    }
    Some(elements)
}
