//! The X11 windows nobody manages (QUO-21): the menus, the tooltips and the
//! launchers of the X11 programs (`override_redirect`).
//!
//! The program places them itself, against the screen it believes it is on.
//! They stand in the space like the windows, over all of them, and the plan
//! never hears of them: no tile, no border, no place in the history.

use std::cell::Cell;

use kinesis_core::Numero as Ecran;
use smithay::desktop::{Space, Window, WindowSurfaceType};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::xwayland::X11Surface;
use smithay::xwayland::xwm::{WmInputModel, WmWindowType};

use crate::etat::Kinesis;

/// What we keep of a menu, on its window.
struct Attache {
    /// The screen its coordinates are counted from.
    ecran: Ecran,
    /// It was given the keyboard, or will never be: this happens once.
    servi: Cell<bool>,
}

/// The menus, from the highest to the lowest, with their box on the plane.
pub fn menus(
    espace: &Space<Window>,
) -> impl Iterator<Item = (&X11Surface, Rectangle<i32, Logical>)> {
    espace.elements().rev().filter_map(|fenetre| {
        let x11 = fenetre.x11_surface()?;
        fenetre.user_data().get::<Attache>()?;
        let taille = x11.last_configure().size;
        // Hidden by its program, that keeps it for the next time.
        (taille.w > 1 || taille.h > 1).then(|| {
            Some((
                x11,
                Rectangle::new(espace.element_location(fenetre)?, taille),
            ))
        })?
    })
}

/// A menu does not want the keyboard; a launcher, that says nothing of
/// itself, does. The list is the one of Hyprland (`wantsFocus`).
fn wants_keyboard(x11: &X11Surface) -> bool {
    use WmWindowType as T;
    x11.input_model() != WmInputModel::None
        && !matches!(
            x11.window_type(),
            Some(
                T::Combo
                    | T::Dnd
                    | T::DropdownMenu
                    | T::Menu
                    | T::Notification
                    | T::PopupMenu
                    | T::Splash
                    | T::Desktop
                    | T::Tooltip
                    | T::Utility
            )
        )
}

impl Kinesis {
    /// Shows a menu where its program put it.
    pub fn open_menu(&mut self, x11: X11Surface) {
        self.close_menu(&x11);
        let attache = Attache {
            ecran: self.screen_of_menu(&x11),
            servi: Cell::new(false),
        };
        let lieu = x11.last_configure().loc;
        let fenetre = Window::new_x11_window(x11.clone());
        fenetre.user_data().insert_if_missing(|| attache);
        self.put_menu(fenetre, lieu);
        self.serve_menu(&x11);
    }

    /// The program moved its menu.
    pub fn move_menu(&mut self, x11: &X11Surface, lieu: Point<i32, Logical>) {
        if let Some(fenetre) = self.menu_of(x11) {
            self.put_menu(fenetre, lieu);
        }
    }

    /// Takes a menu away; true if it was one.
    pub fn close_menu(&mut self, x11: &X11Surface) -> bool {
        let Some(fenetre) = self.menu_of(x11) else {
            return false;
        };
        if let Some(surface) = x11.wl_surface() {
            self.keep_last_image(&surface);
        }
        self.espace.unmap_elem(&fenetre);
        // The keyboard it held goes back to the active window.
        self.grant_keyboard();
        self.redraw();
        true
    }

    /// The menu under this point, and where its surface starts.
    pub fn menu_beneath(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        menus(&self.espace).find_map(|(x11, boite)| {
            let (surface, loc) = x11.surface_under(point, boite.loc, WindowSurfaceType::ALL)?;
            Some((surface, loc.to_f64()))
        })
    }

    /// True while a menu shows this surface.
    pub fn is_menu(&self, surface: &WlSurface) -> bool {
        menus(&self.espace).any(|(x11, _)| x11.wl_surface().as_ref() == Some(surface))
    }

    /// Gives the keyboard to a launcher that just opened. X11 deals the keys
    /// itself once one of its windows holds the keyboard: only over a
    /// Wayland window must a launcher be given it.
    pub fn serve_menu(&mut self, x11: &X11Surface) {
        let (Some(fenetre), Some(surface)) = (self.menu_of(x11), x11.wl_surface()) else {
            return;
        };
        let deja = fenetre
            .user_data()
            .get::<Attache>()
            .is_none_or(|attache| attache.servi.replace(true));
        let active = self.active_window();
        if deja
            || self.verrouille
            || !wants_keyboard(x11)
            || active.is_some_and(|suivie| suivie.fenetre.x11_surface().is_some())
            || self.keyboard_layer().is_some()
        {
            return;
        }
        if let Some(clavier) = self.siege.get_keyboard()
            && !clavier.is_grabbed()
        {
            self.clavier_de_couche = Some((surface.clone(), self.monde.active()));
            clavier.set_focus(
                self,
                Some(surface),
                smithay::utils::SERIAL_COUNTER.next_serial(),
            );
        }
    }

    fn menu_of(&self, x11: &X11Surface) -> Option<Window> {
        self.espace
            .elements()
            .find(|f| f.x11_surface() == Some(x11) && f.user_data().get::<Attache>().is_some())
            .cloned()
    }

    /// X11 knows one screen; each of ours is that one (`Kinesis::place`).
    fn put_menu(&mut self, fenetre: Window, lieu: Point<i32, Logical>) {
        let ecran = fenetre
            .user_data()
            .get::<Attache>()
            .map_or(self.monde.active_screen(), |attache| attache.ecran);
        let lieu = lieu + self.corner_of(ecran);
        self.espace.map_element(fenetre, lieu, false);
        self.redraw();
    }

    /// The corner, on the plane, of what the view shows of this screen.
    pub fn corner_of(&self, ecran: Ecran) -> Point<i32, Logical> {
        let case = self.monde.cell_of(ecran).unwrap_or_default();
        let coin = self
            .monde
            .plan()
            .frame_of(case, self.view_size_of(ecran).to_f64().into());
        let derive = self.drift_on(ecran);
        Point::<f64, Logical>::from((coin.x + derive.x, coin.y + derive.y)).to_i32_round()
    }

    /// The screen a menu opens on: the one of its parent when it names one,
    /// else of the window of its program — the active one first.
    fn screen_of_menu(&self, x11: &X11Surface) -> Ecran {
        let actif = self.monde.active_screen();
        // A notification speaks to who looks at the screen.
        if x11.window_type() == Some(WmWindowType::Notification) {
            return actif;
        }
        if let Some(parent) = x11.is_transient_for() {
            let dessous = self.espace.elements().find_map(|fenetre| {
                let sien = fenetre.x11_surface()?.window_id() == parent;
                sien.then(|| fenetre.user_data().get::<Attache>())?
            });
            if let Some(attache) = dessous {
                return attache.ecran;
            }
        }
        let est_parent = |x: &X11Surface| Some(x.window_id()) == x11.is_transient_for();
        let est_frere = |x: &X11Surface| x.pid().is_some() && x.pid() == x11.pid();
        let trouve = |bon: &dyn Fn(&X11Surface) -> bool| {
            let x11 = self.fenetres.iter().filter(|suivie| {
                let x11 = suivie.fenetre.x11_surface();
                suivie.place.is_some() && x11.is_some_and(bon)
            });
            // The active one first.
            x11.max_by_key(|suivie| Some(suivie.numero) == self.monde.active())
        };
        trouve(&est_parent)
            .or_else(|| trouve(&est_frere))
            .and_then(|suivie| self.monde.screen_of(suivie.numero))
            .unwrap_or(actif)
    }
}
