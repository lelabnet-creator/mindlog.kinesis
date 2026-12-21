//! Les couches du bureau : ce que les barres, docks et fonds posent sur
//! l'écran, par layer-shell. Elles sont fixes devant la vue, là où la caméra
//! ne les suit pas.

use smithay::desktop::LayerSurface as CouchePosee;
use smithay::desktop::layer_map_for_output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Anchor, ExclusiveZone, KeyboardInteractivity, Layer, LayerSurface as Couche, LayerSurfaceData,
    WlrLayerShellHandler, WlrLayerShellState,
};

use kinesis_core::Marges;

use crate::etat::Kinesis;

/// Ce qu'`hyprctl layers` raconte d'une couche.
pub struct FicheCouche {
    pub namespace: String,
    /// De 0 (fond) à 3 (au-dessus de tout).
    pub niveau: u8,
    pub place: Rectangle<i32, Logical>,
}

impl Kinesis {
    /// Une couche demandée : elle entrera à son premier commit.
    pub fn nouvelle_couche(&mut self, couche: Couche, namespace: String) {
        self.couches_attendues
            .push(CouchePosee::new(couche, namespace));
        self.redessiner();
    }

    /// Une surface vient d'être engagée : si c'est une couche attendue, elle
    /// entre sur l'écran. Le protocole veut sa place d'abord, puis sa première
    /// configuration en réponse.
    pub fn engager_la_couche(&mut self, surface: &WlSurface) {
        let Some(rang) = self
            .couches_attendues
            .iter()
            .position(|couche| couche.wl_surface() == surface)
        else {
            return;
        };
        let couche = self.couches_attendues.swap_remove(rang);
        layer_map_for_output(&self.sortie).map_layer(&couche).ok();
        self.arranger_les_couches();
        if !configure_envoyee(&couche) && couche.layer_surface().has_pending_changes() {
            couche.layer_surface().send_pending_configure();
        }
        self.redessiner();
    }

    /// Met les couches en accord avec ce que les clients ont demandé. Une
    /// couche qui arrive ou part peut vouloir, ou rendre, le clavier ; et si
    /// ses zones exclusives changent, les fenêtres s'écartent d'elles-mêmes.
    pub fn arranger_les_couches(&mut self) {
        let changee = {
            let mut carte = layer_map_for_output(&self.sortie);
            carte.cleanup();
            carte.arrange()
        };
        self.accorder_le_clavier();
        if self.reserve != self.zones_exclusives() {
            // Le refoulement refait toute la place : plus rien à faire ici.
            self.mesurer();
            return;
        }
        if changee {
            self.redessiner();
        }
    }

    /// Les couches posées, avec leur niveau (0 fond à 3 au-dessus de tout) et
    /// leur place sur l'écran.
    pub fn les_couches(&self) -> Vec<(CouchePosee, u8, Rectangle<i32, Logical>)> {
        let carte = layer_map_for_output(&self.sortie);
        carte
            .layers()
            .filter_map(|couche| {
                Some((
                    couche.clone(),
                    couche.layer() as u8,
                    carte.layer_geometry(couche)?,
                ))
            })
            .collect()
    }

    /// Ce qu'`hyprctl layers` raconte : namespace, niveau et place de chacune.
    pub fn ficher_les_couches(&self) -> Vec<FicheCouche> {
        let carte = layer_map_for_output(&self.sortie);
        carte
            .layers()
            .enumerate()
            .filter_map(|(rang, couche)| {
                Some(FicheCouche {
                    namespace: couche.namespace().to_owned(),
                    niveau: rang as u8,
                    place: carte.layer_geometry(couche)?,
                })
            })
            .collect()
    }

    /// La surface d'une couche qui exige le clavier (interactive exclusive),
    /// s'il y en a une. Une couche *à la demande* ne l'a qu'après un clic.
    pub fn couche_qui_veut_le_clavier(&self) -> Option<WlSurface> {
        let carte = layer_map_for_output(&self.sortie);
        carte
            .layers()
            .rev()
            .find(|couche| {
                couche.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
            })
            .map(|couche| couche.wl_surface().clone())
    }

    /// Ce que les couches à zone exclusive réservent sur les bords de la vue :
    /// la place des barres et des docks, d'où les fenêtres s'écartent. Chez
    /// Hyprland, une couche ne réserve qu'un bord — celui de son bord
    /// exclusif, de son ancre seule ou de son ancre avec ses deux bords
    /// opposés (une barre ancrée haut, gauche et droite réserve le haut) —
    /// et les couches se cumulent bord par bord.
    pub fn zones_exclusives(&self) -> Marges {
        let mut reserve = Marges::default();
        for couche in layer_map_for_output(&self.sortie).layers() {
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

    /// Une couche cliquée veut-elle le clavier ? Les interactives (exclusive
    /// ou à la demande) oui ; un fond qui ne veut rien, non.
    pub fn couche_veut_le_clavier(&self, surface: &WlSurface) -> bool {
        layer_map_for_output(&self.sortie).layers().any(|couche| {
            couche.wl_surface() == surface
                && couche.cached_state().keyboard_interactivity != KeyboardInteractivity::None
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
        _: Option<WlOutput>,
        _: Layer,
        namespace: String,
    ) {
        self.nouvelle_couche(surface, namespace);
    }

    fn layer_destroyed(&mut self, _: Couche) {
        self.arranger_les_couches();
    }
}

/// Sa première configuration est-elle déjà partie ?
fn configure_envoyee(couche: &CouchePosee) -> bool {
    with_states(couche.wl_surface(), |etats| {
        etats
            .data_map
            .get::<LayerSurfaceData>()
            .map(|donnees| donnees.lock().unwrap().initial_configure_sent)
            .unwrap_or_default()
    })
}
