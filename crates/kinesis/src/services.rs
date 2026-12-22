//! The desktop services: the protocols that do not open a window, but listen,
//! lock or command. Each has its client in `tests/essais/protocoles.rs`.
//!
//! Those that draw (layer-shell) or that Smithay does not serve
//! (foreign-toplevel wlr, ext-workspace, gamma, outputs) live elsewhere:
//! `couches.rs` and `etrangers.rs`.

use kinesis_core::Fenetre as Numero;
use smithay::backend::input::{
    AbsolutePositionEvent, Event as EvenementEntree, InputEvent, KeyboardKeyEvent,
    PointerButtonEvent,
};
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, SERIAL_COUNTER};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelListHandler, ForeignToplevelListState,
};
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::wayland::input_method::InputMethodSeat;
use smithay::wayland::selection::wlr_data_control::{DataControlHandler, DataControlState};
use smithay::wayland::session_lock::{
    LockSurface, LockSurfaceConfigure, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use smithay::wayland::virtual_keyboard::{VirtualKeyboardBackend, VirtualKeyboardHandler};
use smithay::wayland::virtual_pointer::{VirtualPointerBackend, VirtualPointerHandler};
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use crate::etat::Kinesis;

impl Kinesis {
    /// An input just arrived: idleness starts over from there, the screen
    /// put at rest by `output-power` comes back — the protocol makes the
    /// first input event its wake-up call — and a session paused by a
    /// machine sleep takes its screen back, even when logind's notice of
    /// the wake never arrived.
    pub fn note_activity(&mut self) {
        self.wake_screen();
        self.wake_after_suspend();
        self.repos.notify_activity(&self.siege);
    }

    /// The idle inhibition, reviewed: a single living inhibitor is enough. A
    /// dead surface no longer prevents sleeping: its client may have left
    /// without saying so.
    fn refresh_idle_inhibit(&mut self) {
        self.inhibiteurs.retain(|surface| surface.alive());
        let tenu = !self.inhibiteurs.is_empty();
        self.repos.set_is_inhibited(tenu);
    }

    /// One more window to tell to those listing them. Already known, it is
    /// only renamed.
    pub fn sync_foreign_window(&mut self, numero: Numero) {
        let Some((classe, titre)) = self
            .fenetres
            .iter()
            .find(|suivie| suivie.numero == numero)
            .map(|suivie| suivie.names())
        else {
            return;
        };
        let active = self.monde.active() == Some(numero);
        if let Some(handle) = self.etrangers_connus.get(&numero.0) {
            handle.send_title(&titre);
            handle.send_done();
            self.etranges_wlr
                .update_window(numero, &classe, &titre, active);
            return;
        }
        let handle = self.etrangers.new_toplevel::<Self>(&titre, &classe);
        // The capture sources of the windows read their number back from
        // here: a source born from this handle aims at this window.
        handle
            .user_data()
            .insert_if_missing(|| crate::capture::NumeroFenetre(numero.0));
        self.etrangers_connus.insert(numero.0, handle);
        let affichage = self.affichage.clone();
        self.etranges_wlr
            .add_window(&affichage, numero, &classe, &titre, active);
    }

    /// One window less to tell to those listing them.
    pub fn forget_foreign_window(&mut self, numero: Numero) {
        if let Some(handle) = self.etrangers_connus.remove(&numero.0) {
            handle.send_closed();
        }
        self.etranges_wlr.remove_window(numero);
    }

    /// The surface that holds the keyboard during a locking, else nothing. A
    /// dead lock surface (its client gone) holds nothing: the keyboard then
    /// goes to no one.
    pub fn locked_surface(&self) -> Option<WlSurface> {
        if !self.verrouille {
            return None;
        }
        self.surfaces_verrou
            .iter()
            .find(|surface| surface.alive())
            .map(|surface| surface.wl_surface().clone())
    }

    /// Reviews the lock from time to time. When the client that holds the
    /// session dies, the session stays locked — this is what ext-session-lock
    /// wants: the dead client's surfaces disappear, the view falls back to
    /// plain black, the input stays swallowed, and a new client may take the
    /// lock over. Only an unlock asked by a living holder lifts the session.
    pub fn maintain_lock(&mut self) {
        if !self.verrouille {
            return;
        }
        match self.verrou_actif.as_ref() {
            Some(lock) if lock.is_alive() => {
                // A living holder: just forget the surfaces a gone racer may
                // have left behind.
                self.surfaces_verrou.retain(|surface| surface.alive());
            }
            Some(_) => {
                // The holder's client is gone, noticed just now: from there
                // the lock is defunct, taken over by nothing yet.
                self.verrou_actif = None;
                self.surfaces_verrou.clear();
                self.grant_keyboard();
                self.redraw();
            }
            None => {}
        }
    }
}

impl IdleNotifierHandler for Kinesis {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.repos
    }
}

impl IdleInhibitHandler for Kinesis {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibiteurs.insert(surface);
        self.refresh_idle_inhibit();
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.inhibiteurs.remove(&surface);
        self.refresh_idle_inhibit();
    }
}

impl SessionLockHandler for Kinesis {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.verrou
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        // A lock held by a living client keeps the session: a second client
        // racing for it is refused, and must not unlock anything. Once the
        // holder is gone (its lock defunct), a new client takes the lock
        // over, and its own unlock will lift the session.
        if self
            .verrou_actif
            .as_ref()
            .is_some_and(|lock| lock.is_alive())
        {
            // Dropping the confirmation without locking tells the client of
            // the refusal.
            return;
        }
        let lock = confirmation.ext_session_lock().clone();
        confirmation.lock();
        self.verrou_actif = Some(lock);
        self.verrouille = true;
        // The interrupted gestures have no meaning under the lock.
        self.stop_repeat();
        self.tenues.clear();
        self.masquees.clear();
        self.glisse = None;
        self.prise = None;
        // The surfaces of a defunct lock are gone with its client.
        self.surfaces_verrou.retain(|surface| surface.alive());
        self.grant_keyboard();
        self.redraw();
    }

    fn unlock(&mut self) {
        // The only way out of a lock: the living holder asked for it
        // (`unlock_and_destroy`).
        self.end_lock();
    }

    fn new_surface(&mut self, surface: LockSurface, _: WlOutput) {
        // A lock surface exists only under a lock: an unlocked session
        // tracks nothing.
        if !self.verrouille {
            return;
        }
        // The lock covers the view, at its size.
        let vue = self.view_size();
        surface.with_pending_state(|etat| {
            etat.size = Some(smithay::utils::Size::<u32, smithay::utils::Logical>::from(
                (vue.w as u32, vue.h as u32),
            ))
        });
        surface.send_configure();
        self.surfaces_verrou.push(surface);
        self.redraw();
    }

    fn ack_configure(&mut self, _: WlSurface, _: LockSurfaceConfigure) {}

    fn lock_destroyed(&mut self, _: &ExtSessionLockV1) {
        // Not an unlock: per ext-session-lock, a lock object destroyed by
        // its client never lifts the session (smithay refuses the destroy of
        // a lock that holds it anyway, so this only tells of a refused or
        // already-unlocked lock). The session stays locked until the holder
        // unlocks, or a new client takes the lock over.
    }
}

impl Kinesis {
    fn end_lock(&mut self) {
        self.verrouille = false;
        self.verrou_actif = None;
        self.surfaces_verrou.clear();
        self.grant_keyboard();
        self.redraw();
    }
}

impl ForeignToplevelListHandler for Kinesis {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.etrangers
    }
}

impl DataControlHandler for Kinesis {
    fn data_control_state(&mut self) -> &mut DataControlState {
        &mut self.controles
    }
}

impl VirtualKeyboardHandler for Kinesis {
    fn process_virtual_keyboard_event(&mut self, evenement: InputEvent<VirtualKeyboardBackend>) {
        match evenement {
            InputEvent::Keyboard { event } => {
                let temps = event.time();
                self.note_activity();
                // The keys an input method forwards come back through its own
                // virtual keyboard: they reach the focused surface directly,
                // without falling into its grab again, and without playing
                // the shortcuts a second time.
                let de_la_prise = self.siege.input_method().keyboard_grab_client();
                let forwarded = event
                    .device()
                    .client()
                    .zip(de_la_prise)
                    .is_some_and(|(appareil, prise)| appareil == prise);
                if forwarded {
                    let Some(clavier) = self.siege.get_keyboard() else {
                        return;
                    };
                    clavier.input_forward_bypassing_grab(
                        self,
                        event.key_code(),
                        event.state(),
                        SERIAL_COUNTER.next_serial(),
                        temps,
                        true,
                    );
                } else {
                    self.press_key(event.key_code(), event.state(), temps, true);
                }
            }
            autre => {
                eprintln!("DEBUG clavier virtuel : autre événement {autre:?}");
            }
        }
    }
}

impl VirtualPointerHandler for Kinesis {
    fn process_virtual_pointer_event(&mut self, evenement: InputEvent<VirtualPointerBackend>) {
        match evenement {
            InputEvent::PointerMotionAbsolute { event } => {
                let vue = self.view_size();
                let point = event.position_transformed(vue);
                let temps = event.time();
                self.note_activity();
                self.move_pointer(point, temps);
            }
            InputEvent::PointerButton { event } => {
                let temps = event.time();
                self.note_activity();
                self.button(event.button_code(), event.state(), temps);
            }
            InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. } => {}
            _ => {}
        }
    }
}

impl XdgActivationHandler for Kinesis {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn request_activation(
        &mut self,
        _: XdgActivationToken,
        _: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        // While locked, no activation: the keyboard goes to the lock alone.
        if self.verrouille {
            return;
        }
        // We follow: the aimed window takes the keyboard, like an opening.
        let mut racine = surface.clone();
        while let Some(parent) = get_parent(&racine) {
            racine = parent;
        }
        let Some(suivie) = self.by_surface(&racine) else {
            return;
        };
        let numero = suivie.numero;
        self.monde.focus(numero);
        self.arrange();
    }
}
