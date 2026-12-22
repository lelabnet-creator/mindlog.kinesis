//! The Wayland protocols: what Kinesis answers to its clients.
//!
//! Structure taken from `smallvil`, the minimal example of Smithay (MIT, see
//! CREDITS.md).

use kinesis_core::Plein;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, Window, find_popup_root_surface,
    get_popup_toplevel_coords,
};
use smithay::input::dnd::{DnDGrab, DndGrabHandler, GrabType, Source};
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::tablet::TabletSeatHandler;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{ContentHint, ContentPurpose};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client as ClientWayland, Resource};
use smithay::utils::{Logical, Rectangle, Serial};
use std::os::fd::OwnedFd;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface, with_states,
};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};
use smithay::wayland::input_method::{InputMethodHandler, PopupSurface as PopupSaisie};
use smithay::wayland::text_input::TextInputActivation;
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::PointerConstraintsHandler;
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
    set_data_device_selection,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};

use crate::etat::{Client, Kinesis};

impl CompositorHandler for Kinesis {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositeur
    }

    fn client_compositor_state<'a>(&self, client: &'a ClientWayland) -> &'a CompositorClientState {
        // Each client is inserted with a `Client`: see `etat::listen_wayland`.
        &client
            .get_data::<Client>()
            .expect("client sans données")
            .compositeur
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        // The explicit sync: the commits with acquire points are held until
        // the card signals them (AFF-3).
        crate::synchronisation::surveille(surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut racine = surface.clone();
            while let Some(parent) = get_parent(&racine) {
                racine = parent;
            }
            self.window_committed(&racine);
        }
        self.commit_layer(surface);
        self.arrange_layers();
        self.initial_configure(surface);
        self.redraw();
    }
}

impl Kinesis {
    /// Sends their first configure to the windows and the menus.
    fn initial_configure(&mut self, surface: &WlSurface) {
        if self.awaits_configure(surface) {
            self.preconfigure(surface);
        }
        self.menus.commit(surface);
        if let Some(PopupKind::Xdg(menu)) = self.menus.find_popup(surface)
            && !menu.is_initial_configure_sent()
        {
            // A first configure is always allowed.
            let _ = menu.send_configure();
        }
    }

    /// Brings a menu back into the view.
    fn constrain_popup(&self, menu: &PopupSurface) {
        let sorte = PopupKind::Xdg(menu.clone());
        let Ok(racine) = find_popup_root_surface(&sorte) else {
            return;
        };
        let Some(suivie) = self.by_surface(&racine) else {
            return;
        };
        let Some(place) = suivie.place else {
            return;
        };
        let mut cible = self.view_frame(suivie);
        // The computation is done with respect to the parent of the menu.
        cible.loc -= get_popup_toplevel_coords(&sorte);
        cible.loc -= place.boite.loc;
        menu.with_pending_state(|etat| {
            etat.geometry = etat.positioner.get_unconstrained_geometry(cible)
        });
    }
}

/// The protocol wants an answer to each state request, even without change.
fn reply_configure(surface: &ToplevelSurface) {
    if surface.is_initial_configure_sent() {
        surface.send_configure();
    }
}

impl XdgShellHandler for Kinesis {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.track(Window::new_wayland_window(surface));
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.forget_window(surface.wl_surface());
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _: Option<WlOutput>) {
        self.request_fullscreen(surface.wl_surface(), Some(Plein::Entier));
        reply_configure(&surface);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.request_fullscreen(surface.wl_surface(), None);
        reply_configure(&surface);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.request_fullscreen(surface.wl_surface(), Some(Plein::Maximise));
        reply_configure(&surface);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.request_fullscreen(surface.wl_surface(), None);
        reply_configure(&surface);
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.rename(surface.wl_surface());
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.rename(surface.wl_surface());
    }

    fn new_popup(&mut self, surface: PopupSurface, _: PositionerState) {
        self.constrain_popup(&surface);
        let _ = self.menus.track_popup(PopupKind::Xdg(surface));
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positionneur: PositionerState,
        jeton: u32,
    ) {
        surface.with_pending_state(|etat| {
            etat.geometry = positionneur.get_geometry();
            etat.positioner = positionneur;
        });
        self.constrain_popup(&surface);
        surface.send_repositioned(jeton);
    }

    /// A menu takes the mouse and the keyboard: a click elsewhere closes it.
    fn grab(&mut self, menu: PopupSurface, _: WlSeat, serie: Serial) {
        let sorte = PopupKind::Xdg(menu);
        let siege = self.siege.clone();
        let (Ok(racine), Some(clavier), Some(pointeur)) = (
            find_popup_root_surface(&sorte),
            siege.get_keyboard(),
            siege.get_pointer(),
        ) else {
            return;
        };
        let Ok(mut prise) = self.menus.grab_popup(racine, sorte, &siege, serie) else {
            return;
        };
        // Another grab is under way, a drag for example: the menu gives way.
        let avant = prise.previous_serial().unwrap_or(serie);
        let libre = |prise: bool, a: &dyn Fn(Serial) -> bool| !prise || a(serie) || a(avant);
        if !libre(clavier.is_grabbed(), &|s| clavier.has_grab(s))
            || !libre(pointeur.is_grabbed(), &|s| pointeur.has_grab(s))
        {
            prise.ungrab(PopupUngrabStrategy::All);
            return;
        }
        clavier.set_focus(self, prise.current_grab(), serie);
        clavier.set_grab(self, PopupKeyboardGrab::new(&prise), serie);
        pointeur.set_grab(self, PopupPointerGrab::new(&prise), serie, Focus::Keep);
    }
}

impl XdgDecorationHandler for Kinesis {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|etat| etat.decoration_mode = Some(Mode::ServerSide));
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _: Mode) {
        self.new_decoration(toplevel.clone());
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.request_mode(toplevel, Mode::ServerSide);
    }

    fn decoration_destroyed(&mut self, _: ToplevelSurface) {}
}

impl DmabufHandler for Kinesis {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(&mut self, global: &DmabufGlobal, dmabuf: Dmabuf, retour: ImportNotifier) {
        if *global == self.dmabuf_global
            && self.surface.renderer().import_dmabuf(&dmabuf, None).is_ok()
        {
            let _ = retour.successful::<Self>();
        } else {
            retour.failed();
        }
    }
}

impl FractionalScaleHandler for Kinesis {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let echelle = self.sortie().current_scale().fractional_scale();
        with_states(&surface, |etats| {
            with_fractional_scale(etats, |fraction| fraction.set_preferred_scale(echelle));
        });
    }
}

impl Kinesis {
    /// Tells the clients of this screen of the plan the scale of the monitor
    /// that shows it: they render themselves again at this density, and
    /// their image falls on the pixels of the screen. A window that changes
    /// screen or a scale that changes is as much to say again.
    pub fn announce_scale(&mut self, numero: u32) {
        let echelle = self
            .sortie_de(numero)
            .map(crate::sortie::Sortie::echelle)
            .unwrap_or_else(|| self.scale());
        let surfaces: Vec<_> = self
            .fenetres
            .iter()
            .filter(|f| self.monde.screen_of(f.numero) == Some(numero))
            .filter_map(crate::fenetres::Suivie::surface)
            .cloned()
            .collect();
        for surface in surfaces {
            with_states(&surface, |etats| {
                with_fractional_scale(etats, |fraction| fraction.set_preferred_scale(echelle));
            });
        }
    }
}

impl SeatHandler for Kinesis {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.sieges
    }

    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) {
        self.surface.set_cursor(&image);
        if let Some(curseur) = &mut self.curseur {
            curseur.image = image;
            self.redraw();
        }
    }

    fn focus_changed(&mut self, siege: &Seat<Self>, surface: Option<&WlSurface>) {
        let client = surface.and_then(|surface| self.affichage.get_client(surface.id()).ok());
        set_data_device_focus(&self.affichage, siege, client);
    }
}

/// The text entry of the seat: what a field opening or closing means.
impl TextInputActivation for Kinesis {
    fn activated(&mut self, _: Option<(ContentHint, ContentPurpose)>) {
        // A field of the focused surface opened: the composition starts over,
        // nothing of the last one waits anymore.
        self.saisie.reset();
    }

    fn deactivated(&mut self) {
        // The field closed, or the client let it go.
        self.saisie.reset();
    }
}

/// The input methods, like fcitx5: what their candidate windows would do.
impl InputMethodHandler for Kinesis {
    fn new_popup(&mut self, surface: PopupSaisie) {
        // The candidate window is kept, but has no place in the scene of the
        // view yet: it stays invisible until the rendering learns its kind.
        self.popups_saisie.push(surface);
    }

    fn dismiss_popup(&mut self, surface: PopupSaisie) {
        self.popups_saisie.retain(|posee| *posee != surface);
    }

    fn popup_repositioned(&mut self, _: PopupSaisie) {}

    fn parent_geometry(&self, _: &WlSurface) -> Rectangle<i32, Logical> {
        // Where the popup would stand, beside the focused field.
        Rectangle::default()
    }
}

impl WaylandDndGrabHandler for Kinesis {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        _: Option<WlSurface>,
        siege: Seat<Self>,
        serie: Serial,
        sorte: GrabType,
    ) {
        let depart = siege
            .get_pointer()
            .and_then(|p| p.grab_start_data().map(|depart| (p, depart)));
        match (sorte, depart) {
            (GrabType::Pointer, Some((pointeur, depart))) => {
                let prise = DnDGrab::new_pointer(&self.affichage, depart, source, siege);
                pointeur.set_grab(self, prise, serie, Focus::Keep);
            }
            _ => source.cancel(),
        }
    }
}

impl DataDeviceHandler for Kinesis {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.presse_papiers
    }
}

impl ShmHandler for Kinesis {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl SelectionHandler for Kinesis {
    type SelectionUserData = ();

    /// The selection of a client changes: it goes through us to reach everyone
    /// who sees it. The content itself stays at its client: a read will come
    /// back through `send_selection`.
    fn new_selection(
        &mut self,
        cible: SelectionTarget,
        source: Option<SelectionSource>,
        siege: Seat<Self>,
    ) {
        // The primary selection is served by nobody here: only the clipboard
        // goes through.
        if cible != SelectionTarget::Clipboard {
            return;
        }
        let mimes = source.map(|source| source.mime_types()).unwrap_or_default();
        set_data_device_selection(&self.affichage, &siege, mimes, ());
    }

    /// A client reads the selection: whom to ask it from, if we know.
    fn send_selection(
        &mut self,
        _: SelectionTarget,
        _: String,
        _: OwnedFd,
        _: Seat<Self>,
        _: &Self::SelectionUserData,
    ) {
    }
}

impl BufferHandler for Kinesis {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl DndGrabHandler for Kinesis {}
impl OutputHandler for Kinesis {}
impl PointerConstraintsHandler for Kinesis {}
impl TabletSeatHandler for Kinesis {
    type ToolFocus = WlSurface;
}

smithay::delegate_dispatch2!(Kinesis);
