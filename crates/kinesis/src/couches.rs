//! The desktop layers: what bars, docks and backgrounds put on the screen,
//! through layer-shell. They are fixed in front of the view, where the camera
//! does not follow them.

use smithay::desktop::LayerSurface as CouchePosee;
use smithay::desktop::layer_map_for_output;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Anchor, ExclusiveZone, KeyboardInteractivity, Layer, LayerSurface as Couche, LayerSurfaceData,
    WlrLayerShellHandler, WlrLayerShellState,
};

use kinesis_core::Marges;

use crate::departs::{layer_box, surface_veil};
use crate::etat::Kinesis;
use crate::regles::{AnimationCouche, FlouCouche};

/// What `hyprctl layers` tells of a layer.
pub struct FicheCouche {
    pub namespace: String,
    /// From 0 (background) to 3 (above everything).
    pub niveau: u8,
    pub place: Rectangle<i32, Logical>,
}

/// A laid-out layer, the way the scene draws it.
#[derive(Clone)]
pub struct CoucheMontree {
    pub couche: CouchePosee,
    /// From 0 (background) to 3 (above everything).
    pub niveau: u8,
    pub place: Rectangle<i32, Logical>,
    /// Where it is seen, when it still enters (QUO-10), and how far it has
    /// faded in.
    pub boite: Rectangle<i32, Logical>,
    pub voile: f32,
    /// What the rules say of its animations.
    pub animation: AnimationCouche,
    /// What the rules say of the blur behind it.
    pub flou: FlouCouche,
}

impl Kinesis {
    /// A layer was asked: it will enter at its first commit.
    pub fn new_layer(&mut self, couche: Couche, sortie: Output, namespace: String) {
        self.couches_attendues
            .push((CouchePosee::new(couche, namespace), sortie));
        self.redraw();
    }

    /// A surface has just been committed: if it is an awaited layer, it enters
    /// the screen. The protocol wants its place first, then its first
    /// configure in answer.
    pub fn commit_layer(&mut self, surface: &WlSurface) {
        let Some(rang) = self
            .couches_attendues
            .iter()
            .position(|(couche, _)| couche.wl_surface() == surface)
        else {
            return;
        };
        let (couche, sortie) = self.couches_attendues.swap_remove(rang);
        if self.rank_of_output(&sortie).is_none() {
            // Its monitor left before it came.
            couche.layer_surface().send_close();
            return;
        }
        layer_map_for_output(&sortie).map_layer(&couche).ok();
        self.arrange_layers();
        if !configure_sent(&couche) && couche.layer_surface().has_pending_changes() {
            couche.layer_surface().send_pending_configure();
        }
        self.redraw();
    }

    /// A layer has just shown its first image: if it accepts the keyboard, it
    /// takes it, the way Hyprland gives it (`CLayerSurface::onMap`) — a
    /// password card reads what is typed without a click first. Not while a
    /// program holds the mouse: a game keeps its keys.
    pub fn layer_shown(&mut self, surface: &WlSurface) {
        if !self.verrouille && !self.pointer_held() && self.layer_wants_keyboard(surface) {
            self.clavier_de_couche = Some((surface.clone(), self.monde.active()));
        }
    }

    /// Puts the layers in accord with what the clients asked. A layer that
    /// arrives or leaves may want, or give back, the keyboard; and if its
    /// exclusive zones change, the windows move aside on their own.
    pub fn arrange_layers(&mut self) {
        let mut changee = false;
        for une in &self.sorties {
            let mut carte = layer_map_for_output(&une.poignee);
            carte.cleanup();
            changee |= carte.arrange();
        }
        self.grant_keyboard();
        if self.reserves != self.exclusive_zones() {
            // The reflow re-does the whole place: nothing more to do here.
            self.remeasure();
            return;
        }
        if changee {
            self.redraw();
        }
    }

    /// The laid-out layers, with their level (0 background to 3 above
    /// everything) and their place on the screen of this output. From the
    /// front to the back, the order of the render: the highest level first,
    /// and the latest come first within a level — the one the pointer finds.
    pub fn layers_of(&self, rang: usize) -> Vec<CoucheMontree> {
        let une = &self.sorties[rang];
        let carte = layer_map_for_output(&une.poignee);
        let animations = &self.configuration.reglages.animations;
        let (vue, maintenant) = (une.vue(), std::time::Instant::now());
        let mut montrees: Vec<_> = carte
            .layers()
            .rev()
            .filter_map(|couche| {
                let place = carte.layer_geometry(couche)?;
                let surface = couche.wl_surface();
                let animation = self
                    .configuration
                    .regles
                    .layer_animation(couche.namespace());
                Some(CoucheMontree {
                    boite: layer_box(surface, place, vue, &animation, animations, maintenant),
                    voile: surface_veil(surface, animations, maintenant),
                    animation,
                    couche: couche.clone(),
                    niveau: couche.layer() as u8,
                    place,
                    flou: self.configuration.regles.layer_blur(couche.namespace()),
                })
            })
            .collect();
        montrees.sort_by_key(|montree| std::cmp::Reverse(montree.niveau));
        montrees
    }

    /// What `hyprctl layers` tells: namespace, level and place of each.
    pub fn describe_layers(&self, rang: usize) -> Vec<FicheCouche> {
        let carte = layer_map_for_output(&self.sorties[rang].poignee);
        carte
            .layers()
            .filter_map(|couche| {
                Some(FicheCouche {
                    namespace: couche.namespace().to_owned(),
                    niveau: couche.layer() as u8,
                    place: carte.layer_geometry(couche)?,
                })
            })
            .collect()
    }

    /// The surface of a layer that demands the keyboard (interactive
    /// exclusive), if there is one. An *on demand* layer has it when it shows
    /// or when it is clicked, until a window is activated.
    pub fn keyboard_layer(&self) -> Option<WlSurface> {
        // The one of the monitor that has the focus first.
        let actif = self.focused_output();
        let autres = (0..self.sorties.len()).filter(|rang| *rang != actif);
        std::iter::once(actif).chain(autres).find_map(|rang| {
            let carte = layer_map_for_output(&self.sorties[rang].poignee);
            carte
                .layers()
                .rev()
                .find(|couche| {
                    couche.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
                .map(|couche| couche.wl_surface().clone())
        })
    }

    /// What the layers with an exclusive zone reserve on the edges of the
    /// view: the place of bars and docks, from which the windows move aside.
    /// In Hyprland, a layer only reserves one edge — that of its exclusive
    /// edge, of its sole anchor or of its anchor with its two opposite edges
    /// (a bar anchored top, left and right reserves the top) — and the layers
    /// add up edge by edge.
    pub fn exclusive_zones(&self) -> Vec<Marges> {
        let sorties = self.sorties.iter();
        sorties.map(|une| zones_of(&une.poignee)).collect()
    }

    /// Does a clicked layer want the keyboard? The interactive ones
    /// (exclusive or on demand) do; a background that wants nothing, no.
    pub fn layer_wants_keyboard(&self, surface: &WlSurface) -> bool {
        self.sorties.iter().any(|une| {
            layer_map_for_output(&une.poignee).layers().any(|couche| {
                couche.wl_surface() == surface
                    && couche.cached_state().keyboard_interactivity != KeyboardInteractivity::None
            })
        })
    }
}

impl WlrLayerShellHandler for Kinesis {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.couches
    }

    fn new_layer_surface(
        &mut self,
        surface: Couche,
        sortie: Option<WlOutput>,
        _: Layer,
        namespace: String,
    ) {
        // Without a wish, it goes where the focus is, like in Hyprland.
        let sortie = sortie
            .and_then(|sortie| Output::from_resource(&sortie))
            .unwrap_or_else(|| self.sorties[self.focused_output()].poignee.clone());
        self.new_layer(surface, sortie, namespace);
    }

    fn layer_destroyed(&mut self, couche: Couche) {
        self.keep_last_image(couche.wl_surface());
        self.arrange_layers();
    }
}

/// Has its first configure already left?
fn configure_sent(couche: &CouchePosee) -> bool {
    with_states(couche.wl_surface(), |etats| {
        etats
            .data_map
            .get::<LayerSurfaceData>()
            .map(|donnees| donnees.lock().unwrap().initial_configure_sent)
            .unwrap_or_default()
    })
}

/// What the layers of this output reserve on its edges.
fn zones_of(sortie: &Output) -> Marges {
    let mut reserve = Marges::default();
    for couche in layer_map_for_output(sortie).layers() {
        let etat = couche.cached_state();
        let ExclusiveZone::Exclusive(zone) = etat.exclusive_zone else {
            continue;
        };
        let marge_de = |bord: Anchor| match bord {
            Anchor::TOP => etat.margin.top,
            Anchor::BOTTOM => etat.margin.bottom,
            Anchor::LEFT => etat.margin.left,
            Anchor::RIGHT => etat.margin.right,
            _ => 0,
        };
        let bord = etat.exclusive_edge.or_else(|| {
            [
                (Anchor::TOP, Anchor::TOP | Anchor::LEFT | Anchor::RIGHT),
                (
                    Anchor::BOTTOM,
                    Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                ),
                (Anchor::LEFT, Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM),
                (Anchor::RIGHT, Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM),
            ]
            .into_iter()
            .find(|(seule, triplet)| etat.anchor == *seule || etat.anchor == *triplet)
            .map(|(seule, _)| seule)
        });
        let Some(bord) = bord else {
            continue;
        };
        let place = i32::try_from(zone).unwrap_or(i32::MAX) + marge_de(bord);
        if place <= 0 {
            continue;
        }
        let place = f64::from(place);
        match bord {
            Anchor::TOP => reserve.haut += place,
            Anchor::BOTTOM => reserve.bas += place,
            Anchor::LEFT => reserve.gauche += place,
            Anchor::RIGHT => reserve.droite += place,
            _ => {}
        }
    }
    reserve
}
