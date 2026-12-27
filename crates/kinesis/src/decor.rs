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
//!
//! The title bands (REN-2) close this list with their own honest gaps,
//! against what the `hyprbars` module of Hyprland does:
//!
//! - the band does not go through the opening animation: a window fades in
//!   without its band, which is there when the window has landed — the
//!   whole window while it opens is drawn by the plain path, and the band
//!   is not part of it;
//! - the blur of a translucent band (`bar_blur`), the weight and the font
//!   of the title (`bar_text_weight`, `bar_text_font`: the bitmap font of
//!   the session is the only one there is), the alignment of the title and
//!   of the buttons (`bar_text_align`, `bar_buttons_alignment`: centered,
//!   right), the hover states of the buttons (`icon_on_hover`,
//!   `buttons_on_hover`), custom buttons (`hyprbars.add_button`), the
//!   window rules of hyprbars (`no_bar`, `bar_color`, `title_color`) and
//!   `bar_precedence_over_border`: none of these are taken;
//! - the glyphs of the buttons are drawn by us — a cross, a square — the
//!   bitmap font carrying none of the glyphs hyprbars lets its buttons
//!   show.
//!
//! The groups carry their strip of tabs (REN-2 bis), the way the core of
//! Hyprland draws its own (`group:groupbar`, no plugin needed — measured at
//! the oracle, Hyprland 0.57.2, with nothing loaded): a band of 21 logical
//! pixels at the top of the tile — upper gap 2, strip of titles 14,
//! indicator 3, gap 2 — where the client begins under it, its corners cut
//! as usual, the band itself painting nothing (the background shows
//! through it, as it does at the oracle). One equal cell per member, the
//! title of the member centered in its cell in white; the indicator, a
//! strip of 3 pixels at the bottom of the band with one pixel kept clear
//! on each side of a cell, tells the visible one: the yellow of
//! `col.active` (alpha 0x66) for it, the gray of `col.inactive` for the
//! others, and their locked pair of `col.locked_*` when the group is
//! locked. The gaps of what the settings of the group would let tune
//! (`font_size`, `text_color`, the gradients, `disable_when_only`...) are
//! the defaults of Hyprland, held as constants: the settings `group.*`
//! wait for their pass (PAR-1). The size of the titles follows the
//! `taille_texte` of the title band (REN-2), for the want of a font of
//! ours under 10 pixels.

use anyhow::{Context, Result};
use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster, get_raster_width};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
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
    /// The title band of a window, and its buttons (REN-2).
    pub bande: GlesPixelProgram,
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
                    UniformName::new("fenetre_coin", UniformType::_2f),
                    UniformName::new("fenetre_taille", UniformType::_2f),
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
                    UniformName::new("texture_taille", UniformType::_2f),
                    UniformName::new("origine", UniformType::_2f),
                    UniformName::new("rayon", UniformType::_1f),
                    UniformName::new("puissance", UniformType::_1f),
                ],
            )
            .context("shader des coins")?;
        let flou = crate::flou::Passe::new(moteur).context("shaders du flou")?;
        let bande = moteur
            .compile_custom_pixel_shader(
                include_str!("../shaders/bande.frag"),
                &[
                    UniformName::new("taille", UniformType::_2f),
                    UniformName::new("rayon", UniformType::_1f),
                    UniformName::new("puissance", UniformType::_1f),
                    UniformName::new("coins_bas", UniformType::_1f),
                    UniformName::new("couleur", UniformType::_3f),
                ],
            )
            .context("shader de la bande de titre")?;
        Ok(Self {
            ombre,
            bord,
            decoupe,
            flou,
            bande,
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
    /// The shadow of a window: what is blurred behind it goes over this one.
    pub(crate) portee: bool,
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
            portee: false,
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

/// True when this window is dressed: it has corners to cut, a shadow to
/// cast, or a title band to draw (REN-2). A full screen window, like an
/// undressed one, stays square and casts nothing: it covers its screen
/// whole, the way Hyprland leaves it.
fn habillee(suivie: &Suivie, place: &Place, decor: &reglages::Decor) -> bool {
    if place.etat == Etat::Pleine(Plein::Entier) {
        return false;
    }
    let muree = suivie.jugement.border().is_none_or(|b| b > 0.0);
    decor.arrondis > 0 || place.barre > 0 || (decor.ombre.actif && muree)
}

/// The box a window is drawn over, in pixels of the plane: the client box,
/// grown at the top by its title band (REN-2). The shadow, the ring and the
/// blurred view behind the window all hold this one.
pub(crate) fn boite_dessinee(place: &Place, echelle: f64) -> Rectangle<i32, Physical> {
    let fois = Scale::from(echelle);
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let taille = place.boite.size.to_physical_precise_round(fois);
    let bande = bande_pixels(place.barre, echelle);
    Rectangle::new(
        coin - Point::from((0, bande)),
        Size::from((taille.w, taille.h + bande)),
    )
}

/// The height of the title band, in pixels of the screen.
fn bande_pixels(barre: u32, echelle: f64) -> i32 {
    ((f64::from(barre) * echelle).round() as i32).max(0)
}

/// A title band seen from the plane (REN-2): where it stands, and where its
/// buttons stand within it, all in pixels of the screen. The drawing and
/// the gestures read this one layout, so a click lands where a pixel is.
pub(crate) struct Bande {
    /// The band itself, above the client box.
    pub place: Rectangle<i32, Physical>,
    /// Each button, and its square in the band.
    pub boutons: Vec<(reglages::BoutonBarre, Rectangle<i32, Physical>)>,
    /// The padding between the buttons, in pixels of the screen: the click
    /// of a button takes it in as well, the way hyprbars takes its own.
    pub marge_boutons: i32,
}

/// The band of a window, from its place and the settings. None when the
/// window carries none, or when its width is nothing.
pub(crate) fn bande_de(place: &Place, barre: &reglages::Barre, echelle: f64) -> Option<Bande> {
    if place.barre == 0 {
        return None;
    }
    let boite = place.boite.to_physical_precise_round(Scale::from(echelle));
    let hauteur = bande_pixels(place.barre, echelle);
    if boite.size.w <= 0 {
        return None;
    }
    let place = Rectangle::new(
        boite.loc - Point::from((0, hauteur)),
        Size::from((boite.size.w, hauteur)),
    );
    Some(Bande {
        place,
        boutons: boutons_barre(barre, hauteur, boite.size.w, echelle),
        marge_boutons: (f64::from(barre.marge_boutons) * echelle).round() as i32,
    })
}

/// Where each button stands, counted from the right edge of the band the
/// way hyprbars lays its own out (renderBarButtons): the first one at the
/// padding, the next ones after their own square and the padding between
/// the buttons, all held to the middle of the band.
fn boutons_barre(
    barre: &reglages::Barre,
    hauteur: i32,
    largeur: i32,
    echelle: f64,
) -> Vec<(reglages::BoutonBarre, Rectangle<i32, Physical>)> {
    let cote = ((f64::from(barre.taille_bouton) * echelle).round() as i32).max(1);
    let pas = (f64::from(barre.marge_boutons) * echelle).round() as i32;
    let marge = (f64::from(barre.marge) * echelle).round() as i32;
    let mut decalage = marge;
    barre
        .boutons
        .iter()
        .map(|bouton| {
            let place = Rectangle::new(
                Point::from((largeur - decalage - cote, (hauteur - cote) / 2)),
                Size::from((cote, cote)),
            );
            decalage += cote + pas;
            (*bouton, place)
        })
        .collect()
}

/// Which button this point of the band touches: the square of the button,
/// grown toward the window by the padding between the buttons, the way
/// hyprbars takes its clicks (doButtonPress).
pub(crate) fn bouton_sous(
    bande: &Bande,
    point: Point<i32, Physical>,
) -> Option<reglages::BoutonBarre> {
    let relatif = point - bande.place.loc;
    bande
        .boutons
        .iter()
        .find(|(_, place)| {
            let frappe = Rectangle::new(
                place.loc - Point::from((bande.marge_boutons, 0)),
                place.size + Size::from((bande.marge_boutons, 0)),
            );
            frappe.contains(relatif)
        })
        .map(|(bouton, _)| *bouton)
}

/// The strip of tabs of a grouped window (REN-2 bis), seen from the plane,
/// in pixels of the screen. The drawing and the gestures read this one
/// layout, so a click lands where a pixel is.
pub(crate) struct BandeOnglets {
    /// The band itself, above the client box.
    pub place: Rectangle<i32, Physical>,
    /// Each tab, counted from the corner of the band: all of it, its title,
    /// its indicator.
    pub cellules: Vec<[Rectangle<i32, Physical>; 3]>,
}

/// The strip of tabs of a window, from its place and its group. None when
/// the window carries no strip — alone, or too small a tile for the band.
pub(crate) fn bande_onglets_de(
    place: &Place,
    onglets: &crate::fenetres::Onglets,
    echelle: f64,
) -> Option<BandeOnglets> {
    let nombre = onglets.membres.len();
    if place.barre == 0 || nombre == 0 {
        return None;
    }
    let boite = place.boite.to_physical_precise_round(Scale::from(echelle));
    let hauteur = bande_pixels(place.barre, echelle);
    if boite.size.w <= 0 || hauteur <= 0 {
        return None;
    }
    let logique = (f64::from(place.boite.size.w), f64::from(place.barre));
    let cellules = onglets.bande.tabs(nombre, logique);
    Some(BandeOnglets {
        place: Rectangle::new(
            boite.loc - Point::from((0, hauteur)),
            Size::from((boite.size.w, hauteur)),
        ),
        cellules: cellules
            .into_iter()
            .map(|parts| {
                parts.map(|part| {
                    let bord = |p: f64| (p * echelle).round() as i32;
                    let coin = Point::from((bord(part.x), bord(part.y)));
                    let fin = Point::from((bord(part.right()), bord(part.bottom())));
                    Rectangle::from_extremities(coin, fin)
                })
            })
            .collect(),
    })
}

/// Which tab this point of the strip touches: the rank of its member in
/// the group. None between two tabs.
pub(crate) fn onglet_sous(bande: &BandeOnglets, point: Point<i32, Physical>) -> Option<usize> {
    let relatif = point - bande.place.loc;
    bande
        .cellules
        .iter()
        .position(|[tout, ..]| tout.contains(relatif))
}

/// Where a window dropped at this point of the strip enters the group:
/// before the tab whose first half it is on, after it otherwise.
pub(crate) fn rang_lache(
    bande: &BandeOnglets,
    point: Point<i32, Physical>,
    empilee: bool,
) -> usize {
    let relatif = (point - bande.place.loc).to_f64();
    let avant = |[tout, ..]: &&[Rectangle<i32, Physical>; 3]| {
        let tout = tout.to_f64();
        if empilee {
            tout.loc.y + tout.size.h / 2.0 <= relatif.y
        } else {
            tout.loc.x + tout.size.w / 2.0 <= relatif.x
        }
    };
    bande.cellules.iter().filter(avant).count()
}

/// A flat rectangle of the strip, its two ends rounded or not.
fn aplat(
    moteur: &mut GlesRenderer,
    place: Rectangle<i32, Physical>,
    reglages::CouleurAlpha([r, v, b, a]): reglages::CouleurAlpha,
    opacite: f32,
    rayon: i32,
    [gauche, droite]: [bool; 2],
) -> Option<Piece> {
    let (l, h) = (place.size.w, place.size.h);
    if l <= 0 || h <= 0 || a <= 0.0 {
        return None;
    }
    let rayon = rayon.min(l / 2).min(h / 2);
    if rayon <= 0 || !(gauche || droite) {
        return Some(Piece::from(SolidColorRenderElement::new(
            Id::new(),
            place,
            CommitCounter::default(),
            Color32F::new(r * a, v * a, b * a, a) * opacite,
            Kind::Unspecified,
        )));
    }
    // How much of this pixel the arc of its corner covers.
    let part = |x: i32, y: i32| {
        let dx = if gauche && x < rayon {
            rayon - x
        } else if droite && x >= l - rayon {
            x + 1 - (l - rayon)
        } else {
            return 1.0;
        };
        let dy = if y < rayon {
            rayon - y
        } else if y >= h - rayon {
            y + 1 - (h - rayon)
        } else {
            return 1.0;
        };
        let distance = (dx as f32 - 0.5).hypot(dy as f32 - 0.5);
        (rayon as f32 - distance + 0.5).clamp(0.0, 1.0)
    };
    let mut pixels = Vec::with_capacity((l * h * 4) as usize);
    for y in 0..h {
        for x in 0..l {
            let a = a * part(x, y);
            pixels.extend([r * a, v * a, b * a, a].map(|c| (c * 255.0).round() as u8));
        }
    }
    let dessin = MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Abgr8888,
        (l, h),
        1,
        Transform::Normal,
        None,
    );
    MemoryRenderBufferRenderElement::from_buffer(
        moteur,
        place.loc.to_f64(),
        &dessin,
        Some(opacite),
        None,
        None,
        Kind::Unspecified,
    )
    .ok()
    .map(Piece::Annonce)
}

/// The pieces of the strip of tabs of a grouped window (REN-2 bis), as the
/// bar of Hyprland draws them: the title of each member in its cell, the
/// indicator under it, and a background behind it if the settings want one.
/// The titles come first in the list: the painter walks it backwards, so
/// they end up over the rest.
pub(crate) fn pieces_onglets(
    moteur: &mut GlesRenderer,
    suivie: &Suivie,
    place: Place,
    membres: &[&Suivie],
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Vec<Piece> {
    let Some(bande) = bande_onglets_de(&place, &suivie.onglets, echelle) else {
        return Vec::new();
    };
    let reglage = suivie.onglets.bande;
    let lieu = bande.place.loc - vue;
    let pixels = |longueur: f64| (longueur * echelle).round() as i32;
    let couleurs = |rang: usize| {
        // The tab that has the keyboard, and not only the one shown.
        let actif = suivie.actif && suivie.onglets.membres.get(rang) == Some(&suivie.numero);
        reglage.colors(actif, suivie.onglets.verrou)
    };
    let mut pieces = Vec::new();
    for (rang, ([_, titre, _], membre)) in bande.cellules.iter().zip(membres).enumerate() {
        if !reglage.titres {
            break;
        }
        // Centered in its cell, and cut at the width it has.
        let marge = pixels(f64::from(reglage.marge_texte));
        let reglages::CouleurAlpha([r, v, b, alpha]) = couleurs(rang).1;
        if let Some((dessin, lieu_titre)) = texte_bande(
            &membre.names().1,
            [r, v, b],
            u32::from(reglage.taille_texte),
            titre.size.w - 2 * marge,
            titre.size.h,
            echelle,
        ) && let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
            moteur,
            (lieu
                + titre.loc
                + lieu_titre
                + Point::from((marge, -pixels(f64::from(reglage.decalage_texte)))))
            .to_f64(),
            &dessin,
            Some(suivie.opacite * alpha),
            None,
            None,
            Kind::Unspecified,
        ) {
            pieces.push(Piece::Annonce(element));
        }
    }
    let derniere = bande.cellules.len() - 1;
    for (rang, [_, titre, trait_]) in bande.cellules.iter().enumerate() {
        let couleur = couleurs(rang).0;
        let mut poser = |part: &Rectangle<i32, Physical>, rayon: u8, aux_bouts: bool| {
            let bouts = [!aux_bouts || rang == 0, !aux_bouts || rang == derniere];
            let part = Rectangle::new(lieu + part.loc, part.size);
            let rayon = i32::from(rayon);
            pieces.extend(aplat(moteur, part, couleur, suivie.opacite, rayon, bouts));
        };
        poser(trait_, reglage.arrondis, reglage.arrondis_aux_bouts);
        if reglage.fonds {
            poser(
                titre,
                reglage.arrondis_fonds,
                reglage.arrondis_fonds_aux_bouts,
            );
        }
    }
    pieces
}

/// The pieces of the band over this window (REN-2, REN-2 bis): its strip
/// of tabs when it is grouped — the titles of the members and the
/// indicator of the visible one — its title band with its buttons
/// otherwise.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pieces_bande(
    moteur: &mut GlesRenderer,
    habillage: Option<&Habillage>,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    membres: &[&Suivie],
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Vec<Piece> {
    if suivie.onglets.membres.is_empty() {
        pieces_barre(moteur, habillage, decor, suivie, place, vue, echelle)
    } else {
        pieces_onglets(moteur, suivie, place, membres, vue, echelle)
    }
}

/// The radius of the contents of a window, computed the way Hyprland does:
/// it grows with the power, to keep the roundness one sees (REN-1).
pub(crate) fn rayon_contenu(decor: &reglages::Decor, echelle: f64) -> i32 {
    let puissance = decor
        .puissance_arrondis
        .clamp(*PUISSANCE_ARRONDIS.start(), *PUISSANCE_ARRONDIS.end());
    ((f64::from(decor.arrondis) * (f64::from(puissance) / 2.0) * echelle).round() as i32).max(0)
}

/// The pieces of a title band (REN-2): the band itself, its title and its
/// buttons, at their place on the view. They come first in the list of a
/// window: the painter walks the list backwards, so they end up over the
/// contents — the band must cover the arcs the corners of the contents cut
/// at their top (REN-1), the way the bar of hyprbars stretches down over
/// the top of its own window.
pub(crate) fn pieces_barre(
    moteur: &mut GlesRenderer,
    habillage: Option<&Habillage>,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Vec<Piece> {
    let Some(bande) = bande_de(&place, &decor.barre, echelle) else {
        return Vec::new();
    };
    let lieu = bande.place.loc - vue;
    let mut pieces = Vec::new();
    let arrondis = rayon_contenu(decor, echelle);
    let bord = (f64::from(suivie.bord) * echelle).round() as i32;
    // The radius of the outside of the window: the rounding, plus the
    // border — the one hyprbars holds its bar at. The band reaches down
    // over the client by exactly it, far enough to cover the arcs the
    // contents cut.
    let rayon_dehors = (arrondis + bord).max(0);
    let haut = bande.place.size.h + rayon_dehors;
    let [fr, fg_, fb, fa] = decor.barre.couleur_fond.0;
    let place_bande = Rectangle::new(lieu, Size::from((bande.place.size.w, haut)));
    // The list of a scene goes from the closest to the farthest and the
    // painter follows it backwards: the title and the buttons come first —
    // they stand over the band — and the band last of the three, over the
    // contents but under its own glyphs.
    let cote = ((f64::from(decor.barre.taille_bouton) * echelle).round() as i32).max(1);
    // The title, held between the paddings and the buttons of both sides,
    // centered in what is left, the way hyprbars holds its own
    // (renderBarTitle). The alignment of hyprbars (`bar_text_align`) is not
    // taken: centered, like its default.
    if decor.barre.texte {
        let pas = (f64::from(decor.barre.marge_boutons) * echelle).round() as i32;
        let nombre = bande.boutons.len() as i32;
        let boutons_total = pas * (nombre + 1) + nombre * cote;
        if let Some((dessin, lieu_titre)) = titre_barre(
            &suivie.names().1,
            &decor.barre,
            decor.barre.couleur_texte.0,
            bande.place.size.w,
            bande.place.size.h,
            boutons_total,
            echelle,
        ) && let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
            moteur,
            (lieu + lieu_titre).to_f64(),
            &dessin,
            Some(suivie.opacite),
            None,
            None,
            Kind::Unspecified,
        ) {
            pieces.push(Piece::Annonce(element));
        }
    }
    // The buttons, from the right edge, each one a filled circle carrying
    // its glyph.
    let cote = ((f64::from(decor.barre.taille_bouton) * echelle).round() as i32).max(1);
    for (bouton, place_bouton) in &bande.boutons {
        if let Some(dessin) = bouton_barre(*bouton, cote)
            && let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                moteur,
                (lieu + place_bouton.loc).to_f64(),
                &dessin,
                Some(suivie.opacite),
                None,
                None,
                Kind::Unspecified,
            )
        {
            pieces.push(Piece::Annonce(element));
        }
    }
    match habillage {
        Some(habillage) if fa * suivie.opacite > 0.001 => {
            let puissance = decor
                .puissance_arrondis
                .clamp(*PUISSANCE_ARRONDIS.start(), *PUISSANCE_ARRONDIS.end());
            let uniforms = vec![
                Uniform::new("taille", [place_bande.size.w as f32, haut as f32]),
                Uniform::new("rayon", rayon_dehors as f32),
                Uniform::new("puissance", puissance),
                Uniform::new("coins_bas", 0.0f32),
                Uniform::new("couleur", [fr, fg_, fb]),
            ];
            pieces.push(Piece::Ombre(Quad::new(
                habillage.bande.clone(),
                place_bande,
                vec![place_bande],
                fa * suivie.opacite,
                uniforms,
            )));
        }
        _ => {
            // No programs of the decor: a square band, the plain color. The
            // contents themselves went to the plain path as well, so the
            // square corners cover exactly what stands under them.
            pieces.push(Piece::from(SolidColorRenderElement::new(
                Id::new(),
                place_bande,
                CommitCounter::default(),
                Color32F::new(fr, fg_, fb, fa) * suivie.opacite,
                Kind::Unspecified,
            )));
        }
    }
    pieces
}

/// The background of a button of the band, and the color of its glyph: the
/// two buttons of the example of hyprbars, and the rule it reads the color
/// of the glyph with (renderBarButtonsText).
fn teinte_bouton(bouton: reglages::BoutonBarre) -> ([f32; 3], [f32; 3]) {
    let fond = match bouton {
        reglages::BoutonBarre::Fermer => [1.0, 0.25, 0.25], // rgb(ff4040)
        reglages::BoutonBarre::Maximiser => [0.93, 0.93, 0.07], // rgb(eeee11)
    };
    // Under a dark button the glyph is white, over a light one it is black.
    let clair = fond.iter().sum::<f32>() < 1.0;
    let glyph = if clair { [1.0; 3] } else { [0.0; 3] };
    (fond, glyph)
}

/// The coverage of a band between two distances, softened on one pixel on
/// each side, the way the shaders of the decor soften their edges.
fn entre(loin: f32, pres: f32, distance: f32) -> f32 {
    (loin - distance).clamp(0.0, 1.0) * (distance - pres).clamp(0.0, 1.0)
}

/// The image of one button: a filled circle, the way hyprbars fills its own
/// (round of half the button, power two), carrying the glyph of its gesture
/// — a cross for closing, a square for covering — since the bitmap font
/// carries none of the glyphs hyprbars lets its buttons show.
fn bouton_barre(bouton: reglages::BoutonBarre, cote: i32) -> Option<MemoryRenderBuffer> {
    if cote <= 0 {
        return None;
    }
    let (fond, glyph) = teinte_bouton(bouton);
    let (largeur, hauteur) = (cote as usize, cote as usize);
    let centre = (largeur as f32 - 1.0) / 2.0;
    let bord_cercle = largeur as f32 / 2.0;
    let epaisseur = (largeur as f32 / 5.0).max(1.0);
    // The glyph stays clear of the edge of the circle, at the scale of the
    // icon of hyprbars (0.62 of the button).
    const PORTION: f32 = 0.62;
    let demi = bord_cercle * PORTION;
    let mut pixels = Vec::with_capacity(largeur * hauteur * 4);
    for y in 0..hauteur {
        for x in 0..largeur {
            let (dx, dy) = (x as f32 - centre, y as f32 - centre);
            let distance = (dx * dx + dy * dy).sqrt();
            let cercle = (bord_cercle - 0.5 - distance).clamp(0.0, 1.0);
            let forme = match bouton {
                reglages::BoutonBarre::Fermer => {
                    // Two diagonals crossing at the center.
                    let diagonale = (dx - dy).abs().min((dx + dy).abs()) / std::f32::consts::SQRT_2;
                    let dehors = (demi + 0.5 - dx.abs().max(dy.abs())).clamp(0.0, 1.0);
                    (epaisseur / 2.0 + 0.5 - diagonale).clamp(0.0, 1.0) * dehors
                }
                reglages::BoutonBarre::Maximiser => {
                    // A square outline, of this half side and thickness.
                    entre(demi + 0.5, demi - epaisseur - 0.5, dx.abs().max(dy.abs()))
                }
            }
            .clamp(0.0, 1.0);
            // The glyph over the circle, premultiplied.
            let a = cercle;
            let pixel = [
                (glyph[0] * forme + fond[0] * (1.0 - forme)) * a,
                (glyph[1] * forme + fond[1] * (1.0 - forme)) * a,
                (glyph[2] * forme + fond[2] * (1.0 - forme)) * a,
                a,
            ];
            pixels.extend_from_slice(&[
                (pixel[0] * 255.0) as u8,
                (pixel[1] * 255.0) as u8,
                (pixel[2] * 255.0) as u8,
                (pixel[3] * 255.0) as u8,
            ]);
        }
    }
    Some(MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Abgr8888,
        (largeur as i32, hauteur as i32),
        1,
        Transform::Normal,
        None,
    ))
}

/// The title of a window, rasterized for its band: a premultiplied buffer
/// of glyphs in the color of the text, cut at the width the band leaves
/// them — the paddings and the buttons of both sides, the way hyprbars
/// holds its title (renderBarTitle) — and centered in what is left.
#[allow(clippy::too_many_arguments)]
fn titre_barre(
    titre: &str,
    barre: &reglages::Barre,
    teinte: [f32; 3],
    largeur: i32,
    hauteur: i32,
    boutons_total: i32,
    echelle: f64,
) -> Option<(MemoryRenderBuffer, Point<i32, Physical>)> {
    let marge = ((f64::from(barre.marge) * echelle).round() as i32).max(0);
    // The width the text may take: the band, less the paddings and the
    // buttons of both sides. The title keeps clear of them; the offset
    // comes back to the caller's band.
    let (dessin, lieu) = texte_bande(
        titre,
        teinte,
        barre.taille_texte,
        largeur - 2 * (marge + boutons_total),
        hauteur,
        echelle,
    )?;
    Some((dessin, lieu + Point::from((marge + boutons_total, 0))))
}

/// A text rasterized for a band of this height: a premultiplied buffer of
/// glyphs in this color, cut at `largeur` — the width it may take — and
/// centered in what is left, at its middle in height. The size asked is
/// the one the settings put in logical pixels; the bitmap font of the
/// session has none that small, and the first raster that covers it is
/// taken (REN-2).
#[allow(clippy::too_many_arguments)]
fn texte_bande(
    texte: &str,
    teinte: [f32; 3],
    taille_texte: u32,
    largeur: i32,
    hauteur: i32,
    echelle: f64,
) -> Option<(MemoryRenderBuffer, Point<i32, Physical>)> {
    let vise = (f64::from(taille_texte) * echelle).round() as usize;
    let corps = [
        RasterHeight::Size16,
        RasterHeight::Size20,
        RasterHeight::Size24,
        RasterHeight::Size32,
    ]
    .into_iter()
    .find(|corps| corps.val() >= vise)
    .unwrap_or(RasterHeight::Size32);
    let chasse = get_raster_width(FontWeight::Regular, corps);
    let raster = corps.val();
    if chasse == 0 || largeur <= 0 || hauteur <= 0 {
        return None;
    }
    let nombre = (largeur / chasse as i32).max(0) as usize;
    let texte: String = texte.chars().take(nombre).collect();
    if texte.is_empty() {
        return None;
    }
    let (largeur_texte, hauteur_texte) = (texte.chars().count() * chasse, raster);
    let mut pixels = vec![0u8; largeur_texte * hauteur_texte * 4];
    for (rang, lettre) in texte.chars().enumerate() {
        let Some(dessin) = get_raster(lettre, FontWeight::Regular, corps)
            .or_else(|| get_raster('?', FontWeight::Regular, corps))
        else {
            continue;
        };
        for (dy, ligne) in dessin.rows().enumerate() {
            for (dx, force) in ligne.iter().enumerate() {
                let case = ((dy * largeur_texte) + rang * chasse + dx) * 4;
                let Some(pixel) = pixels.get_mut(case..case + 4) else {
                    continue;
                };
                let force = f32::from(*force) / 255.0;
                for (composante, voulue) in pixel.iter_mut().zip(teinte).take(3) {
                    *composante = (voulue * force * 255.0) as u8;
                }
                pixel[3] = (force * 255.0) as u8;
            }
        }
    }
    let dessin = MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Abgr8888,
        (largeur_texte as i32, hauteur_texte as i32),
        1,
        Transform::Normal,
        None,
    );
    // Centered in the width it was given, held to the middle of the band
    // the way hyprbars holds its own (yOffset).
    let x = ((largeur - largeur_texte as i32) / 2).max(0);
    let y = ((hauteur - hauteur_texte as i32) / 2).max(0);
    Some((dessin, Point::from((x, y))))
}

/// The whole of one window as rendering pieces, dressed (REN-1, REN-2, REN-2
/// bis): its band on top — the strip of tabs of its group, or its title
/// band — its shadow behind, its contents with the corners cut above, and
/// its border following the arcs. None, this window keeps the plain path of
/// [`direct::fenetre_elements`]: square corners, flat border sides, no
/// shadow.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fenetre_decoree(
    moteur: &mut GlesRenderer,
    habillage: Option<&Habillage>,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    membres: &[&Suivie],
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
    let arrondis = rayon_contenu(decor, echelle);
    // No border here when the window has none: a phantom ring of one pixel
    // would paint over the corners.
    let bord = (f64::from(suivie.bord) * echelle).round() as i32;
    let fois = Scale::from(echelle);
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let boite = Rectangle::new(coin - vue, place.boite.size.to_physical_precise_round(fois));
    // The box the whole window is drawn over: with a title band, it grows
    // at the top (REN-2), and the shadow and the ring follow it.
    let dessinee = Rectangle::new(
        boite_dessinee(&place, echelle).loc - vue,
        boite.size + Size::from((0, bande_pixels(place.barre, echelle))),
    );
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
                    &dessinee,
                    arrondis,
                    bord,
                    echelle,
                    suivie.opacite,
                )
            })
        })
        .flatten();
    // The band first: the painter follows the list backwards, so it ends up
    // over the contents and covers the arcs their corners cut (REN-2). The
    // strip of tabs paints no background (REN-2 bis): the arcs show, as
    // they do at the oracle.
    let mut elements = pieces_bande(
        moteur,
        Some(habillage),
        decor,
        suivie,
        place,
        membres,
        vue,
        echelle,
    );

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
            && let Some(anneau) = anneau(
                &habillage.bord,
                suivie,
                &dessinee,
                bord,
                arrondis,
                puissance,
            )
        {
            elements.push(anneau);
        }
    } else {
        // Corners square, shadow only: the plain pieces, at their place on
        // the view. The flat border wraps the drawn box — with a title
        // band, the band and the client together — so it is drawn here when
        // the plain path would have drawn it around the client alone.
        let pieces = direct::fenetre_elements_sous(
            moteur,
            suivie,
            place,
            vue,
            echelle,
            Point::from((0, 0)),
            place.barre == 0,
        );
        elements.extend(pieces);
        if place.barre > 0 && bord > 0 && muree {
            elements.extend(suivie.cadre.elements(dessinee, bord).map(Piece::from));
        }
    }
    if let Some(ombre) = ombre_portee {
        elements.push(Piece::Ombre(ombre));
    }
    Some(elements)
}

/// The shadow of one window, the way Hyprland spreads it: the window with
/// its border, inflated by the range, scaled about its center, carried by
/// its offset. The square that carries it leaves out the inside of the
/// window, so a redraw shades what stands out of it; the program cuts the
/// rest along the arcs of the corners.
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
    // The centers of the arcs of the shadow, in the quad; and the window.
    let retrait = portee as f32 + rayon;
    let haut_gauche = [retrait, retrait];
    let bas_droite = [taille.w as f32 - retrait, taille.h as f32 - retrait];
    let coin = muree.loc - place.loc;
    let uniforms = vec![
        Uniform::new("taille", [taille.w as f32, taille.h as f32]),
        Uniform::new("fenetre_coin", [coin.x as f32, coin.y as f32]),
        Uniform::new("fenetre_taille", [muree.size.w as f32, muree.size.h as f32]),
        Uniform::new("haut_gauche", haut_gauche),
        Uniform::new("bas_droite", bas_droite),
        Uniform::new("rayon", rayon),
        Uniform::new("puissance_arrondis", puissance_arrondis),
        Uniform::new("portee", portee as f32),
        Uniform::new("puissance", puissance),
        Uniform::new("couleur", [r, g, b]),
    ];
    // Everything but the inside of the window, held back from its corners.
    let creux = rayon.ceil() as i32;
    let dedans = Rectangle::new(
        muree.loc + Point::from((creux, creux)),
        Size::from((
            (muree.size.w - 2 * creux).max(0),
            (muree.size.h - 2 * creux).max(0),
        )),
    );
    let morceaux = place.subtract_rect(dedans);
    let mut quad = Quad::new(programme.clone(), place, morceaux, a * opacite, uniforms);
    quad.portee = true;
    quad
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
            Uniform::new("texture_taille", [taille.w as f32, taille.h as f32]),
            Uniform::new("origine", [0.0, 0.0]),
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
        // Told with the border, as Hyprland does: the program takes the
        // thickness away to find the inner arc.
        Uniform::new("rayon_interieur", (arrondis + bord).max(0) as f32),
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
                Uniform::new(
                    "texture_taille",
                    [animee.boite.size.w as f32, animee.boite.size.h as f32],
                ),
                Uniform::new("origine", [0.0, 0.0]),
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
