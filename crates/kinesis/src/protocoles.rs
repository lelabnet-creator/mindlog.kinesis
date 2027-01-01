//! The Wayland protocols: what Kinesis answers to its clients.
//!
//! Structure taken from `smallvil`, the minimal example of Smithay (MIT, see
//! CREDITS.md).

use kinesis_core::Plein;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use smithay::desktop::{
    PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, Window, find_popup_root_surface,
    get_popup_toplevel_coords,
};
use smithay::input::dnd::{DnDGrab, DndGrabHandler, GrabType, Source};
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::tablet::TabletSeatHandler;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{ContentHint, ContentPurpose};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client as ClientWayland, Resource};
use smithay::utils::{Logical, Rectangle, Serial};
use std::os::fd::OwnedFd;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, add_destruction_hook,
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface, with_states,
};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};
use smithay::wayland::input_method::{InputMethodHandler, PopupSurface as PopupSaisie};
use smithay::wayland::text_input::TextInputActivation;
use smithay::wayland::output::OutputHandler;
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};

use crate::etat::{Client, Kinesis};
use crate::pointe::Pointe;

impl CompositorHandler for Kinesis {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositeur
    }

    fn client_compositor_state<'a>(&self, client: &'a ClientWayland) -> &'a CompositorClientState {
        // Xwayland was inserted with the data smithay gave it at the spawn;
        // the other clients, with a `Client`: see `etat::listen_wayland`.
        if let Some(x11) = crate::x11::compositor_state_of(client) {
            return x11;
        }
        &client
            .get_data::<Client>()
            .expect("client sans données")
            .compositeur
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        // The explicit sync: the commits with acquire points are held until
        // the card signals them (AFF-3).
        crate::synchronisation::surveille(surface);
        // The commit timestamps: the commits with an hour are held until
        // then (PRO-3).
        surveille_horaire(surface);
        crate::transactions::surveille(surface);
        // Before Smithay lets go of its image, that one is kept (QUO-10).
        add_destruction_hook::<Self, _>(surface, |kinesis, surface| {
            kinesis.keep_last_image(surface);
        });
    }

    fn commit(&mut self, surface: &WlSurface) {
        let retiree = with_states(surface, |etats| {
            let mut attributs = etats.cached_state.get::<SurfaceAttributes>();
            matches!(attributs.current().buffer, Some(BufferAssignment::Removed))
        });
        if retiree {
            self.keep_last_image(surface);
        }
        let shows = |surface: &WlSurface| {
            with_renderer_surface_state(surface, |etat| etat.buffer().is_some()).unwrap_or_default()
        };
        let montree = shows(surface);
        on_commit_buffer_handler::<Self>(surface);
        if !montree && shows(surface) {
            self.layer_shown(surface);
        }
        if !is_sync_subsurface(surface) {
            let mut racine = surface.clone();
            while let Some(parent) = get_parent(&racine) {
                racine = parent;
            }
            crate::departs::remember_tree(&racine);
            self.window_committed(&racine);
            // A menu changes the image of its window.
            let menu = self.menus.find_popup(&racine);
            let porteuse = menu.and_then(|menu| find_popup_root_surface(&menu).ok());
            let porteuse = porteuse.unwrap_or(racine);
            if let Some(numero) = self.by_surface(&porteuse).map(|suivie| suivie.numero) {
                self.window_changed(numero);
            }
        }
        self.commit_layer(surface);
        self.arrange_layers();
        if self.verrouille {
            // The first image of a lock surface puts it under the mouse.
            self.refresh_locked_pointer();
        }
        self.initial_configure(surface);
        self.tell_candidates();
        // What a commit moves — a window that opens, a layer that takes its
        // room — asks for its images by itself.
        if montree && shows(surface) {
            match self.outputs_showing(surface) {
                0 => self.wait_for_hidden(),
                sorties => self.redraw_on(sorties),
            }
        } else {
            self.redraw();
        }
    }
}

impl Kinesis {
    /// The outputs whose image this surface is part of, one bit each: none
    /// when nobody sees it, all of them when nothing says which.
    fn outputs_showing(&self, surface: &WlSurface) -> u32 {
        const TOUTES: u32 = u32::MAX;
        let mut racine = surface.clone();
        while let Some(parent) = get_parent(&racine) {
            racine = parent;
        }
        let image = self.curseur.as_ref().map(|curseur| &curseur.image);
        if matches!(image, Some(CursorImageStatus::Surface(sienne)) if *sienne == racine) {
            return 1 << self.mouse_output();
        }
        let menu = self.menus.find_popup(&racine);
        let porteuse = menu.and_then(|menu| find_popup_root_surface(&menu).ok());
        let porteuse = porteuse.as_ref().unwrap_or(&racine);
        let couche = self.layer_output(porteuse);
        let cachee = |une| self.is_hidden(une);
        if self.by_surface(porteuse).is_some_and(cachee) || (couche.is_some() && self.verrouille) {
            return 0;
        }
        // Another view of the plane: a window may show anywhere on it.
        let ailleurs = |rang| self.stepped_back(rang).is_some();
        if self.verrouille || self.zoom.actif() || (0..self.sorties.len()).any(ailleurs) {
            return TOUTES;
        }
        if let Some(rang) = couche {
            return 1 << rang;
        }
        // A menu goes beyond its window, and so does one on its way.
        let suivie = self.by_surface(&racine).filter(|une| !une.en_route);
        let Some((suivie, place)) = suivie.and_then(|une| Some((une, une.place?))) else {
            return TOUTES;
        };
        let sienne = self.window_output(suivie.numero);
        (0..self.sorties.len())
            .filter(|&rang| {
                let une = &self.sorties[rang];
                let vue = Rectangle::from_size(une.vue_pixels());
                let boite = crate::direct::rect_ecran(&place, self.camera_of(rang), une.echelle());
                rang == sienne || boite.overlaps(vue)
            })
            .fold(0, |bits, rang| bits | 1u32.unbounded_shl(rang as u32))
    }
}

/// Watches a surface from its birth: a commit that carries a presentation
/// hour (PRO-3) is held until then. A held commit never reaches the commit
/// handler — nothing would wake the compositor at that hour — so the hook
/// below lays the wake-up itself.
pub(crate) fn surveille_horaire(surface: &WlSurface) {
    use smithay::wayland::compositor::add_pre_commit_hook;
    add_pre_commit_hook::<Kinesis, _>(surface, |kinesis, _, surface| {
        kinesis.holds_until_deadline(surface);
    });
}

impl Kinesis {
    /// Holds this commit until the presentation hour it carries: the timer
    /// wakes the compositor when the hour comes, the held update applies,
    /// and the image says again what the client committed. A client that
    /// never reaches its hour holds its own window, never the compositor.
    pub(crate) fn holds_until_deadline(&mut self, surface: &WlSurface) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        use smithay::utils::{Clock, Monotonic, Time};
        use smithay::wayland::commit_timing::{
            CommitTimerBarrierStateUserData, CommitTimerStateUserData,
        };
        use smithay::wayland::compositor::add_blocker;

        let horodatage = with_states(surface, |etats| {
            etats
                .data_map
                .get::<CommitTimerStateUserData>()?
                .borrow_mut()
                .timestamp
                .take()
        });
        let Some(horodatage) = horodatage else {
            return;
        };
        let barriere = with_states(surface, |etats| {
            etats
                .data_map
                .get_or_insert(CommitTimerBarrierStateUserData::default)
                .lock()
                .unwrap()
                .register(horodatage)
        });
        add_blocker(surface, barriere);
        let maintenant = Clock::<Monotonic>::new().now();
        let deadline: Time<Monotonic> = horodatage.into();
        let reste = Time::elapsed(&maintenant, deadline);
        let _ = self.boucle.insert_source(
            Timer::from_duration(reste),
            move |_, (), kinesis: &mut Kinesis| {
                kinesis.commit_timer_echu();
                TimeoutAction::Drop
            },
        );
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
        let (mut cible, coin) = if let Some(suivie) = self.by_surface(&racine) {
            let Some(place) = suivie.place else {
                return;
            };
            (self.view_frame(suivie), place.boite.loc)
        } else {
            // The menu of a bar stays on the screen with it.
            let Some(une) = self.layer_output(&racine).map(|rang| &self.sorties[rang]) else {
                return;
            };
            let carte = smithay::desktop::layer_map_for_output(&une.poignee);
            let couche = carte.layers().find(|c| *c.wl_surface() == racine);
            let Some(place) = couche.and_then(|couche| carte.layer_geometry(couche)) else {
                return;
            };
            (Rectangle::from_size(une.vue()), place.loc)
        };
        // The computation is done with respect to the parent of the menu.
        cible.loc -= get_popup_toplevel_coords(&sorte);
        cible.loc -= coin;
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

    fn move_request(&mut self, surface: ToplevelSurface, _: WlSeat, serie: Serial) {
        self.carry_for_client(surface.wl_surface(), serie, None);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _: WlSeat,
        serie: Serial,
        bords: xdg_toplevel::ResizeEdge,
    ) {
        use xdg_toplevel::ResizeEdge as Bord;
        let bords = crate::fenetres::Bords {
            gauche: matches!(bords, Bord::Left | Bord::TopLeft | Bord::BottomLeft),
            droite: matches!(bords, Bord::Right | Bord::TopRight | Bord::BottomRight),
            haut: matches!(bords, Bord::Top | Bord::TopLeft | Bord::TopRight),
            bas: matches!(bords, Bord::Bottom | Bord::BottomLeft | Bord::BottomRight),
        };
        self.carry_for_client(surface.wl_surface(), serie, Some(bords));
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

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.keep_last_image(surface.wl_surface());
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
        let echelle = self.sorties[self.focused_output()].echelle();
        with_states(&surface, |etats| {
            with_fractional_scale(etats, |fraction| fraction.set_preferred_scale(echelle));
        });
    }
}

/// The compositor state of a client, through the `CompositorHandler` trait.
pub(crate) fn scale_of_client<'a>(
    kinesis: &'a mut Kinesis,
    client: &'a ClientWayland,
) -> &'a CompositorClientState {
    use CompositorHandler as _;
    kinesis.client_compositor_state(client)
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
            .filter_map(|f| f.surface().map(|s| s.into_owned()))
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
    type PointerFocus = Pointe;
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
        set_data_device_focus(&self.affichage, siege, client.clone());
        set_primary_focus(&self.affichage, siege, client);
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

/// The input methods, like fcitx5: their candidate window (QUO-8). Smithay
/// calls these while it holds the input method: none may ask the seat for it.
impl InputMethodHandler for Kinesis {
    fn new_popup(&mut self, surface: PopupSaisie) {
        self.sorties[self.focused_output()]
            .poignee
            .enter(surface.wl_surface());
        self.candidats = Some(crate::candidats::Candidats::new(surface));
        self.redraw();
    }

    fn dismiss_popup(&mut self, surface: PopupSaisie) {
        self.candidats
            .take_if(|candidats| candidats.fenetre == surface);
        self.redraw();
    }

    fn popup_repositioned(&mut self, surface: PopupSaisie) {
        // Smithay just told the cursor as the field counts it: ours, counted
        // from the window, comes after.
        self.candidats = Some(crate::candidats::Candidats::new(surface));
        self.tell_candidates();
        self.redraw();
    }

    fn parent_geometry(&self, _: &WlSurface) -> Rectangle<i32, Logical> {
        // `candidats.rs` asks the place of the field when it draws: the view
        // and the windows move in between.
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
        if sorte == GrabType::Touch
            && let Some(tactile) = siege.get_touch()
            && let Some(depart) = tactile.grab_start_data()
        {
            let prise = DnDGrab::new_touch(&self.affichage, depart, source, siege);
            tactile.set_grab(self, prise, serie);
            return;
        }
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

    /// The clipboard of a client changes: Xwayland learns of it, so the X11
    /// windows may read it. The Wayland clients need nothing here: smithay
    /// serves the offers itself. The primary selection is told by its own
    /// handler.
    fn new_selection(
        &mut self,
        cible: SelectionTarget,
        source: Option<SelectionSource>,
        siege: Seat<Self>,
    ) {
        let _ = siege;
        let mimes = source.map(|source| source.mime_types());
        self.x11_new_selection(cible, mimes);
    }

    /// A client reads a selection the seat serves for us: it may have come
    /// from an X11 window, and Xwayland fetches it then.
    fn send_selection(
        &mut self,
        cible: SelectionTarget,
        mime: String,
        fd: OwnedFd,
        _: Seat<Self>,
        _: &Self::SelectionUserData,
    ) {
        if let Some(x11) = &mut self.x11
            && let Err(erreur) = x11.wm.send_selection(cible, mime, fd)
        {
            tracing::warn!(%erreur, ?cible, "lecture du presse-papiers X11 impossible");
        }
    }
}

impl PrimarySelectionHandler for Kinesis {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.selection_primaire
    }
}

impl BufferHandler for Kinesis {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl DndGrabHandler for Kinesis {}
impl OutputHandler for Kinesis {}
impl TabletSeatHandler for Kinesis {
    type ToolFocus = WlSurface;
}

smithay::delegate_dispatch2!(Kinesis);
