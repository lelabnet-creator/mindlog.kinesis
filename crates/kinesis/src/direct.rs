//! The direct path (AFF-4): a fullscreen window shown from its own buffer.
//!
//! One window, full screen, covering every pixel of an output, opaque, with
//! nothing drawn above it, does not have to be composed: the display reads
//! the window's own buffer. Hyprland calls it direct scanout; its counter of
//! hardware compositions stays at zero while the window redraws itself.
//!
//! Smithay knows how to do this with its `DrmCompositor`, but that one owns
//! the whole render pipeline — buffers it allocates itself, elements it lays
//! out itself. Kinesis renders with the GLES renderer and its own pipeline,
//! and Smithay exposes no present path from there: the way out is the same
//! one the composed frames already take, in reverse. The screen reads our
//! own GL textures today because we import them as DRM framebuffers; a
//! client's dmabuf imports the same way. So the direct path is:
//!
//! - a decision, [`Kinesis::candidat_direct`]: when is one window the whole
//!   image of an output, and is its buffer presentable;
//! - an execution per target: a DRM device gets the client's dmabuf
//!   imported as a framebuffer and a page flip on the primary plane
//!   ([`crate::ecran::Ecran::flip_direct`], with the buffer released only
//!   once off the scan — the explicit sync points of AFF-3 say when the
//!   client may reuse it); a target in memory, the mode of the automated
//!   tests, has no display engine, and the honest analogue is presenting
//!   the window's buffer as the whole image, without composing the scene:
//!   the counter of compositions freezes there too. A window nested in
//!   another session composes: showing it as is would mean handing its
//!   buffer to the host, which is the host's own decision.
//!
//! What is honestly not done, and says so:
//!
//! - the cursor: Kinesis draws it in GLES, and a hardware cursor plane is
//!   another project. While it stands still, its last composed image is
//!   still the right one and the flip may go direct; every motion composes
//!   one frame that shows it, then one more puts the direct path back;
//! - turned outputs: the display engine would have to turn the buffer.
//!   Kinesis's session runs no transform on its screen, and a turned one
//!   composes;
//! - shm buffers in a session: only dmabufs can be scanned out; the bench
//!   of the tests runs in memory and presents them, a real session
//!   composes;
//! - a client redrawing its own cursor surface in place, or a buffer whose
//!   opaque region lies: the pixels on screen would lie the same way.

use smithay::backend::allocator::Buffer as TamponPartage;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::has_alpha;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::{Buffer as TamponClient, with_renderer_surface_state};
use smithay::desktop::PopupManager;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::{self, get_children};
use smithay::wayland::dmabuf::get_dmabuf;

use crate::annonce::Annonce;
use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie, visible_windows};
use crate::rendu::Element;
use kinesis_core::{Etat, Plein};

/// A window that could take an output whole, with what its direct path
/// needs.
pub(crate) struct Candidat {
    /// The tracked window, to be found again in the state once the drawing
    /// has borrowed its fields apart.
    pub(crate) numero: kinesis_core::Fenetre,
    pub(crate) place: Place,
    /// What its buffer allows.
    pub(crate) lisible: Lisible,
}

/// What the buffer of the candidate allows the direct path to do.
pub(crate) enum Lisible {
    /// Nothing: the pixels would not be the composed ones. The output
    /// composes.
    Non,
    /// The buffer is presentable but not a dmabuf a screen could read: the
    /// in-memory target presents it, a session composes.
    Memoire,
    /// The dmabuf itself, and the Wayland buffer held along with it: the
    /// flip keeps the latter until the screen no longer reads the former.
    Ecran(Partage),
}

/// The client's dmabuf a session can put under the scan.
pub(crate) struct Partage {
    pub(crate) dmabuf: Dmabuf,
    pub(crate) garder: TamponClient,
}

impl Kinesis {
    /// The window that could take this output whole: one window, full
    /// screen, covering every pixel, nothing drawn above it. None, the
    /// output keeps composing.
    pub(crate) fn candidat_direct(&self, rang: usize) -> Option<Candidat> {
        if self.verrouille {
            return None;
        }
        let une = &self.sorties[rang];
        // The display engine would have to turn the buffer: a turned output
        // composes.
        if une.transform() != Transform::Normal {
            return None;
        }
        let principale = rang == 0;
        // What the compositor lays above the windows, when it lays any: the
        // notice, and the layers in front (bar, dock). Below the windows, a
        // full screen covers them.
        if principale
            && (self
                .annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(Annonce::drawing)
                .is_some()
                || self.layers().iter().any(|couche| couche.niveau >= 2))
        {
            return None;
        }
        let echelle = une.echelle();
        let vue = self.camera_of(rang);
        let plein = Rectangle::from_size(une.tampon());
        // The image of a sleeping window (DRI-5) is ours to draw.
        if self.veilleuses.iter().any(|v| {
            v.visible_place()
                .is_some_and(|place| rect_ecran(&place, vue, echelle).overlaps(plein))
        }) {
            return None;
        }
        // So are the menu of an X11 program (QUO-21) and the candidates.
        let fois = Scale::from(echelle);
        let menus = crate::menus_x11::menus(&self.espace).map(|(_, boite)| boite);
        let candidats = self.candidates().map(|(_, boite)| boite);
        if menus.chain(candidats).any(|boite| {
            let mut boite = boite.to_physical_precise_round(fois);
            boite.loc -= vue;
            boite.overlaps(plein)
        }) {
            return None;
        }
        let mut trouve: Option<(&Suivie, Place)> = None;
        for (suivie, place) in visible_windows(&self.espace, &self.fenetres) {
            let rect = rect_ecran(&place, vue, echelle);
            if rect != plein {
                // Anything else still visible on this output forbids the
                // direct path, the way a pixel of it would be lost. The
                // windows covered by a full screen are unmapped: they do
                // not pass here.
                if rect.intersection(plein).is_some() {
                    return None;
                }
                continue;
            }
            // The one covering everything: a full screen in name, not a
            // floating window that happens to fill the screen, not one
            // pinned to a view that drifts over it, not one a rule made
            // translucent, and not one still going through its opening — the
            // screen would read it at a size it does not have (REN-1).
            if trouve.is_some()
                || place.etat != Etat::Pleine(Plein::Entier)
                || place.epinglee
                || suivie.opacite != 1.0
                || crate::animations::quelqu_un_anime(
                    std::slice::from_ref(suivie),
                    &self.configuration.reglages.animations,
                    std::time::Instant::now(),
                )
            {
                return None;
            }
            trouve = Some((suivie, place));
        }
        let (suivie, place) = trouve?;
        let surface = suivie.surface()?;
        let surface = surface.as_ref();
        // What floats above the window's own image would vanish from the
        // screen: its menus, and its subsurfaces, which a direct path does
        // not read.
        if PopupManager::popups_for_surface(surface).next().is_some()
            || get_children(surface)
                .iter()
                .any(|enfant| compositor::get_role(enfant) == Some(compositor::SUBSURFACE_ROLE))
        {
            return None;
        }
        let lisible = presentable(surface, &place, plein.size);
        Some(Candidat {
            numero: suivie.numero,
            place,
            lisible,
        })
    }
}

/// The rectangle a window occupies on this output, in pixels of the screen,
/// computed the way the scene computes it: a present that would shift by a
/// pixel is not a present.
pub(crate) fn rect_ecran(
    place: &Place,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Rectangle<i32, Physical> {
    let echelle = Scale::from(echelle);
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(echelle);
    Rectangle::new(
        coin - vue,
        place.boite.size.to_physical_precise_round(echelle),
    )
}

/// What the buffer of this surface allows the direct path: whole, at the
/// size of the output, opaque — a transparent one would black out the
/// pixels under it — and without anything scaled or turned on the way.
pub(crate) fn presentable(
    surface: &WlSurface,
    place: &Place,
    plein: Size<i32, Physical>,
) -> Lisible {
    with_renderer_surface_state(surface, |etat| {
        let garder = etat.buffer().cloned()?;
        // Rescaled, turned, or not the size of the screen: not the image
        // the screen would read.
        if etat.buffer_size() != Some(place.boite.size)
            || etat.buffer_transform() != Transform::Normal
        {
            return Some(Lisible::Non);
        }
        let partage = get_dmabuf(&garder).ok().cloned();
        // A format without an alpha channel is opaque by construction; the
        // rest proves itself with an opaque region covering it whole.
        let opaqe = match &partage {
            Some(dmabuf) => !has_alpha(dmabuf.format().code),
            None => false,
        } || region_couvre(etat.opaque_regions(), place.boite.size);
        if !opaqe {
            return Some(Lisible::Non);
        }
        // A session reads pixels: the buffer must be the screen's own size,
        // to the pixel.
        if let Some(dmabuf) = &partage
            && (dmabuf.width() != plein.w as u32 || dmabuf.height() != plein.h as u32)
        {
            return Some(Lisible::Non);
        }
        Some(match partage {
            Some(dmabuf) => Lisible::Ecran(Partage { dmabuf, garder }),
            None => Lisible::Memoire,
        })
    })
    .flatten()
    .unwrap_or(Lisible::Non)
}

/// True when these regions, laid over a surface of this size, leave no
/// transparent pixel: Smithay folds them into disjoint rectangles.
fn region_couvre(regions: Option<&[Rectangle<i32, Logical>]>, taille: Size<i32, Logical>) -> bool {
    let Some(regions) = regions else {
        return false;
    };
    let plein = f64::from(taille.w) * f64::from(taille.h);
    let aire: f64 = regions
        .iter()
        .map(|region| f64::from(region.size.w) * f64::from(region.size.h))
        .sum();
    aire >= plein
        && regions
            .iter()
            .all(|region| Rectangle::from_size(taille).contains_rect(*region))
}

/// The whole of one window as rendering pieces, seen from this view: its
/// surface tree cropped to its box, its menus above, its border around. The
/// scene draws this among the others; the present path draws it alone.
pub(crate) fn fenetre_elements(
    moteur: &mut GlesRenderer,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Vec<Element> {
    fenetre_elements_sous(
        moteur,
        suivie,
        place,
        vue,
        echelle,
        Point::from((0, 0)),
        true,
    )
}

/// The content of a window and its menus, at its own corner, opaque and
/// without any decor: what the capture of a window shows.
pub(crate) fn contenu_seul(
    moteur: &mut GlesRenderer,
    suivie: &Suivie,
    echelle: f64,
) -> Vec<Element> {
    let Some(surface) = suivie.surface().map(|surface| surface.into_owned()) else {
        return Vec::new();
    };
    let marge: Point<i32, Logical> = suivie.fenetre.geometry().loc;
    let mut elements = Vec::new();
    let mut ajouter = |surface: &WlSurface, coin: Point<i32, Logical>| {
        elements.extend(render_elements_from_surface_tree::<_, Element>(
            moteur,
            surface,
            coin.to_physical_precise_round(echelle),
            Scale::from(echelle),
            1.0,
            Kind::Unspecified,
        ));
    };
    for (menu, decalage) in PopupManager::popups_for_surface(&surface) {
        ajouter(menu.wl_surface(), decalage - menu.geometry().loc);
    }
    ajouter(&surface, Point::from((0, 0)) - marge);
    elements
}

/// The same, shifted under `sous` (the corner the decor renders the window
/// at, from its own corner), and with the flat border left out when the
/// decor draws the ring instead.
pub(crate) fn fenetre_elements_sous(
    moteur: &mut GlesRenderer,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
    sous: Point<i32, Physical>,
    bord_plat: bool,
) -> Vec<Element> {
    let Some(surface) = suivie.surface().map(|surface| surface.into_owned()) else {
        return Vec::new();
    };
    let fois = Scale::from(echelle);
    // The size rounds itself, like the one of the image the client renders:
    // each of its pixels falls onto a pixel of the screen.
    let vue = if place.epinglee {
        let vue: Point<f64, Logical> = vue.to_f64().to_logical(fois);
        vue.to_i32_round::<i32>().to_physical_precise_round(fois)
    } else {
        vue
    };
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let boite = Rectangle::new(coin - vue, place.boite.size.to_physical_precise_round(fois));
    // The shadow a client draws itself overflows its geometry.
    let marge: Point<i32, Logical> = suivie.fenetre.geometry().loc;
    let origine = boite.loc - marge.to_physical_precise_round(fois);

    let mut elements = Vec::new();
    for (menu, decalage) in PopupManager::popups_for_surface(&surface) {
        let decalage = (marge + decalage - menu.geometry().loc).to_physical_precise_round(fois);
        elements.extend(render_elements_from_surface_tree::<_, Element>(
            moteur,
            menu.wl_surface(),
            origine + decalage - sous,
            fois,
            suivie.opacite,
            Kind::Unspecified,
        ));
    }
    // A client bigger than its tile does not overflow onto its neighbors.
    let arbre: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = render_elements_from_surface_tree(
        moteur,
        &surface,
        origine - sous,
        fois,
        suivie.opacite,
        Kind::Unspecified,
    );
    let decoupe = Rectangle::new(boite.loc - sous, boite.size);
    elements.extend(
        arbre
            .into_iter()
            .filter_map(|element| CropRenderElement::from_element(element, fois, decoupe))
            .map(Element::from),
    );
    if !bord_plat || suivie.bord == 0 || place.etat == Etat::Pleine(Plein::Entier) {
        return elements;
    }
    // A border does not disappear under a pixel.
    let bord = (f64::from(suivie.bord) * echelle).round().max(1.0) as i32;
    let boite_bord = Rectangle::new(boite.loc - sous, boite.size);
    elements.extend(suivie.cadre.elements(boite_bord, bord).map(Element::from));
    elements
}
