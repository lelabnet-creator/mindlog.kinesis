//! The candidate window of the input method (QUO-8): the words fcitx5
//! proposes, shown under the text cursor (`zwp_input_popup_surface_v2`).
//!
//! It stands over everything while the field it serves holds the keyboard,
//! placed like Hyprland does (`CInputPopup::updateBox`): under the cursor,
//! above it when the bottom of the view is too close, and pushed left when
//! the right side is.

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{PopupManager, find_popup_root_surface, layer_map_for_output};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{get_parent, with_states};
use smithay::wayland::input_method::PopupSurface;

use crate::etat::Kinesis;

/// The place of a field that says nothing of its cursor.
const SANS_CURSEUR: (i32, i32) = (500, 500);

/// The candidate window, and the last cursor told to its input method.
pub struct Candidats {
    pub fenetre: PopupSurface,
    dit: Option<Rectangle<i32, Logical>>,
}

impl Candidats {
    pub fn new(fenetre: PopupSurface) -> Self {
        Self { fenetre, dit: None }
    }
}

/// Where the window goes, from the corner of the cursor.
fn beside(
    curseur: Rectangle<i32, Logical>,
    taille: Size<i32, Logical>,
    vue: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let bas = curseur.loc.y + curseur.size.h + taille.h;
    let y = if bas > vue.loc.y + vue.size.h {
        -taille.h
    } else {
        curseur.size.h
    };
    let deborde = curseur.loc.x + taille.w - (vue.loc.x + vue.size.w);
    Point::from((-deborde.max(0), y))
}

impl Kinesis {
    /// The candidate window, and its box on the plane. None while it is
    /// empty, or while its field does not hold the keyboard.
    pub fn candidates(&self) -> Option<(WlSurface, Rectangle<i32, Logical>)> {
        let (curseur, place, taille) = self.candidates_beside()?;
        let surface = self.candidats.as_ref()?.fenetre.wl_surface().clone();
        Some((surface, Rectangle::new(curseur.loc + place, taille)))
    }

    /// The cursor on the plane, the place of the window from it, its size.
    #[allow(clippy::type_complexity)]
    fn candidates_beside(
        &self,
    ) -> Option<(
        Rectangle<i32, Logical>,
        Point<i32, Logical>,
        Size<i32, Logical>,
    )> {
        let fenetre = &self.candidats.as_ref()?.fenetre;
        if self.verrouille || !fenetre.alive() {
            return None;
        }
        let champ = &fenetre.get_parent()?.surface;
        if self.siege.get_keyboard()?.current_focus().as_ref() != Some(champ) {
            return None;
        }
        let taille = with_renderer_surface_state(fenetre.wl_surface(), |etat| etat.surface_size());
        let taille = taille.flatten()?;
        let mut curseur = fenetre.text_input_rectangle();
        if curseur.size == Size::default() {
            curseur = Rectangle::from_size(SANS_CURSEUR.into());
        }
        let (origine, rang) = self.surface_origin(champ)?;
        curseur.loc += origine;
        let coin = self.camera_of(rang).to_f64();
        let coin = coin.to_logical(self.sorties[rang].echelle()).to_i32_round();
        let vue = Rectangle::new(coin, self.sorties[rang].vue());
        Some((curseur, beside(curseur, taille, vue), taille))
    }

    /// Where this surface starts on the plane, and the rank of the output
    /// that shows it: a window, a layer, or a piece or a menu of theirs.
    fn surface_origin(&self, surface: &WlSurface) -> Option<(Point<i32, Logical>, usize)> {
        use smithay::wayland::compositor::SubsurfaceCachedState;
        let mut racine = surface.clone();
        let mut ecart = Point::default();
        while let Some(parent) = get_parent(&racine) {
            ecart += with_states(&racine, |etats| {
                let mut place = etats.cached_state.get::<SubsurfaceCachedState>();
                place.current().location
            });
            racine = parent;
        }
        let mut menu = None;
        if let Some(sorte) = self.menus.find_popup(&racine) {
            let porteuse = find_popup_root_surface(&sorte).ok()?;
            let (_, place) = PopupManager::popups_for_surface(&porteuse)
                .find(|(menu, _)| *menu.wl_surface() == racine)?;
            menu = Some(place - sorte.geometry().loc);
            racine = porteuse;
        }
        if let Some(suivie) = self.by_surface(&racine) {
            let place = suivie.place?;
            let marge = suivie.fenetre.geometry().loc;
            let ecran = self.monde.screen_of(suivie.numero);
            let rang = self
                .sorties
                .iter()
                .position(|une| Some(une.numero) == ecran)
                .unwrap_or(0);
            // A menu counts from the geometry, a surface from its corner.
            return Some((
                place.boite.loc + menu.unwrap_or_default() + ecart
                    - if menu.is_some() {
                        Point::default()
                    } else {
                        marge
                    },
                rang,
            ));
        }
        let rang = self.layer_output(&racine)?;
        let carte = layer_map_for_output(&self.sorties[rang].poignee);
        let couche = carte.layers().find(|c| *c.wl_surface() == racine)?;
        let place = carte.layer_geometry(couche)?.loc + self.view_of(rang).to_i32_round();
        Some((place + menu.unwrap_or_default() + ecart, rang))
    }

    /// Tells the input method where the cursor is, seen from its window: it
    /// may draw an arrow, or grow the other way.
    pub fn tell_candidates(&mut self) {
        let Some((curseur, place, _)) = self.candidates_beside() else {
            return;
        };
        let curseur = Rectangle::new(Point::default() - place, curseur.size);
        if let Some(candidats) = &mut self.candidats
            && candidats.dit != Some(curseur)
        {
            candidats.dit = Some(curseur);
            let Rectangle { loc, size } = curseur;
            let role = &candidats.fenetre.surface_role;
            role.text_input_rectangle(loc.x, loc.y, size.w, size.h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_stands_under_the_cursor_or_where_there_is_room() {
        let vue = Rectangle::new((1000, 0).into(), (1280, 800).into());
        let place = |x, y| {
            let curseur = Rectangle::new((x, y).into(), (2, 20).into());
            let place = beside(curseur, (200, 100).into(), vue);
            (place.x, place.y)
        };
        assert_eq!(place(1100, 100), (0, 20));
        assert_eq!(place(1100, 680), (0, 20));
        assert_eq!(place(1100, 681), (0, -100));
        assert_eq!(place(2180, 100), (-100, 20));
    }
}
