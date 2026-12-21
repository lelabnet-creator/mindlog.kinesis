//! Les protocoles Wayland : ce que Kinesis répond à ses clients.
//!
//! Structure reprise de `smallvil`, l'exemple minimal de Smithay (MIT, voir
//! CREDITS.md).

use kinesis_core::Plein;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{PopupKind, Window, find_popup_root_surface, get_popup_toplevel_coords};
use smithay::input::dnd::{DnDGrab, DndGrabHandler, GrabType, Source};
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::tablet::TabletSeatHandler;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client as ClientWayland, Resource};
use smithay::utils::Serial;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface, with_states,
};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::PointerConstraintsHandler;
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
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
        // Chaque client est inséré avec un `Client` : voir `etat::ecouter`.
        &client
            .get_data::<Client>()
            .expect("client sans données")
            .compositeur
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut racine = surface.clone();
            while let Some(parent) = get_parent(&racine) {
                racine = parent;
            }
            self.suivre(&racine);
        }
        self.configurer(surface);
        self.redessiner();
    }
}

impl Kinesis {
    /// Envoie leur première configuration aux fenêtres et aux menus.
    fn configurer(&mut self, surface: &WlSurface) {
        if self.attend_une_place(surface) {
            self.proposer(surface);
        }
        self.menus.commit(surface);
        if let Some(PopupKind::Xdg(menu)) = self.menus.find_popup(surface)
            && !menu.is_initial_configure_sent()
        {
            // Une première configuration est toujours permise.
            let _ = menu.send_configure();
        }
    }

    /// Ramène un menu dans la vue.
    fn contraindre(&self, menu: &PopupSurface) {
        let sorte = PopupKind::Xdg(menu.clone());
        let Ok(racine) = find_popup_root_surface(&sorte) else {
            return;
        };
        let place = self.suivie(&racine).and_then(|suivie| suivie.place);
        let (Some(mut cible), Some(place)) = (self.espace.output_geometry(&self.sortie), place)
        else {
            return;
        };
        // Le calcul se fait par rapport au parent du menu.
        cible.loc -= get_popup_toplevel_coords(&sorte);
        cible.loc -= place.boite.loc;
        menu.with_pending_state(|etat| {
            etat.geometry = etat.positioner.get_unconstrained_geometry(cible)
        });
    }
}

/// Le protocole veut une réponse à chaque demande d'état, même sans changement.
fn repondre(surface: &ToplevelSurface) {
    if surface.is_initial_configure_sent() {
        surface.send_configure();
    }
}

impl XdgShellHandler for Kinesis {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.accueillir(Window::new_wayland_window(surface));
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.oublier(surface.wl_surface());
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _: Option<WlOutput>) {
        self.couvrir(surface.wl_surface(), Some(Plein::Entier));
        repondre(&surface);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.couvrir(surface.wl_surface(), None);
        repondre(&surface);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.couvrir(surface.wl_surface(), Some(Plein::Maximise));
        repondre(&surface);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.couvrir(surface.wl_surface(), None);
        repondre(&surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, _: PositionerState) {
        self.contraindre(&surface);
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
        self.contraindre(&surface);
        surface.send_repositioned(jeton);
    }

    fn grab(&mut self, _: PopupSurface, _: WlSeat, _: Serial) {}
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
            && self.surface.moteur().import_dmabuf(&dmabuf, None).is_ok()
        {
            let _ = retour.successful::<Self>();
        } else {
            retour.failed();
        }
    }
}

impl FractionalScaleHandler for Kinesis {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let echelle = self.sortie.current_scale().fractional_scale();
        with_states(&surface, |etats| {
            with_fractional_scale(etats, |fraction| fraction.set_preferred_scale(echelle));
        });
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
        self.surface.curseur(&image);
        if let Some(curseur) = &mut self.curseur {
            curseur.image = image;
            self.redessiner();
        }
    }

    fn focus_changed(&mut self, siege: &Seat<Self>, surface: Option<&WlSurface>) {
        let client = surface.and_then(|surface| self.affichage.get_client(surface.id()).ok());
        set_data_device_focus(&self.affichage, siege, client);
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
