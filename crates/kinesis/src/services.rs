//! The desktop services: the protocols that do not open a window, but listen,
//! lock or command. Each has its client in `tests/essais/protocoles.rs`.
//!
//! Those that draw (layer-shell) or that Smithay does not serve
//! (foreign-toplevel wlr, ext-workspace, gamma, outputs) live elsewhere:
//! `couches.rs` and `etrangers.rs`.

use kinesis_core::Fenetre as Numero;
use smithay::backend::input::{
    AbsolutePositionEvent, Event as EvenementEntree, InputEvent, InputTime, KeyboardKeyEvent,
    PointerButtonEvent,
};
use smithay::desktop::WindowSurfaceType;
use smithay::desktop::utils::under_from_surface_tree;
use smithay::input::pointer::{MotionEvent, PointerHandle};
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point as PointSmithay, Rectangle, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelListHandler, ForeignToplevelListState,
};
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::wayland::input_method::InputMethodSeat;
use smithay::wayland::pointer_constraints::{
    ConstraintRemove, PointerConstraintsHandler, with_pointer_constraint,
};
use smithay::wayland::pointer_warp::PointerWarpHandler;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
};
use smithay::wayland::selection::ext_data_control;
use smithay::wayland::selection::wlr_data_control::{DataControlHandler, DataControlState};
use smithay::wayland::session_lock::{
    LockSurface, LockSurfaceConfigure, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use smithay::wayland::virtual_keyboard::{VirtualKeyboardBackend, VirtualKeyboardHandler};
use smithay::wayland::virtual_pointer::{VirtualPointerBackend, VirtualPointerHandler};
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use tracing::{info, warn};

use crate::etat::{Client, Kinesis};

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
        // The one under the mouse, like in Hyprland.
        self.lock_surface_of(self.mouse_output()).or_else(|| {
            let mut vivantes = self.surfaces_verrou.iter().filter(|s| s.alive());
            vivantes.next().map(|surface| surface.wl_surface().clone())
        })
    }

    /// The lock surface under this point of the view, and where it starts in
    /// the plane: while locked, the only thing the mouse may touch.
    pub fn lock_beneath(
        &self,
        sur_vue: PointSmithay<f64, Logical>,
    ) -> Option<(WlSurface, PointSmithay<f64, Logical>)> {
        let surface = self.lock_surface_of(self.mouse_output())?;
        let (dessous, decalage) =
            under_from_surface_tree(&surface, sur_vue, (0, 0), WindowSurfaceType::ALL)?;
        Some((dessous, self.mouse_view() + decalage.to_f64()))
    }

    /// Puts the mouse back on what it touches under the lock.
    pub fn refresh_locked_pointer(&mut self) {
        let (Some(pointeur), Some(souris)) = (self.siege.get_pointer(), self.souris) else {
            return;
        };
        let dessous = self.lock_beneath(souris);
        let dessous = self.pointed_at(dessous);
        if pointeur.current_focus().as_ref() == dessous.as_ref().map(|(vise, _)| vise) {
            return;
        }
        let mouvement = MotionEvent {
            location: souris + self.mouse_view(),
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::now(),
        };
        pointeur.motion(self, dessous, &mouvement);
        pointeur.frame(self);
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
        // Before the lock: the fingers leave the clients they touched.
        self.cancel_touch();
        self.verrouille = true;
        // The interrupted gestures have no meaning under the lock.
        self.stop_repeat();
        self.frappes.clear();
        self.doigte = None;
        self.glisse = None;
        self.prise = None;
        // An open menu or a drag held the inputs: the lock takes them back,
        // or the keys of the password would go to the menu.
        let (serie, temps) = (SERIAL_COUNTER.next_serial(), InputTime::now());
        if let Some(clavier) = self.siege.get_keyboard()
            && clavier.is_grabbed()
            && !self.siege.input_method().keyboard_grabbed()
        {
            clavier.unset_grab(self);
        }
        if let Some(pointeur) = self.siege.get_pointer() {
            pointeur.unset_grab(self, serie, temps);
        }
        // The surfaces of a defunct lock are gone with its client.
        self.surfaces_verrou.retain(|surface| surface.alive());
        self.grant_keyboard();
        self.refresh_locked_pointer();
        self.redraw();
    }

    fn unlock(&mut self) {
        // The only way out of a lock: the living holder asked for it
        // (`unlock_and_destroy`).
        self.end_lock();
    }

    fn new_surface(&mut self, surface: LockSurface, sortie: WlOutput) {
        // A lock surface exists only under a lock: an unlocked session
        // tracks nothing.
        if !self.verrouille {
            return;
        }
        // The lock covers its output, at its size.
        let sortie = smithay::output::Output::from_resource(&sortie);
        let rang = sortie.and_then(|sortie| self.rank_of_output(&sortie));
        let sortie = &self.sorties[rang.unwrap_or(0)];
        let (vue, sortie) = (sortie.vue(), sortie.rang);
        surface.with_pending_state(|etat| {
            etat.size = Some(smithay::utils::Size::<u32, smithay::utils::Logical>::from(
                (vue.w as u32, vue.h as u32),
            ))
        });
        surface.send_configure();
        self.surfaces_verrou
            .push(crate::moniteurs::SurfaceVerrou { surface, sortie });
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
        self.refresh_pointer_focus();
        self.redraw();
    }
}

impl ForeignToplevelListHandler for Kinesis {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.etrangers
    }
}

/// The standard twin of the protocol of wlroots: the clipboard managers of
/// today ask for it first.
impl ext_data_control::DataControlHandler for Kinesis {
    fn data_control_state(&mut self) -> &mut ext_data_control::DataControlState {
        &mut self.controles_ext
    }
}

impl DataControlHandler for Kinesis {
    fn data_control_state(&mut self) -> &mut DataControlState {
        &mut self.controles
    }
}

impl VirtualKeyboardHandler for Kinesis {
    fn process_virtual_keyboard_event(&mut self, evenement: InputEvent<VirtualKeyboardBackend>) {
        if let InputEvent::Keyboard { event } = evenement {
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
    }
}

impl VirtualPointerHandler for Kinesis {
    fn process_virtual_pointer_event(&mut self, evenement: InputEvent<VirtualPointerBackend>) {
        match evenement {
            InputEvent::PointerMotionAbsolute { event } => {
                let cadre = self.layout();
                let point = cadre.loc.to_f64() + event.position_transformed(cadre.size);
                let temps = event.time();
                self.note_activity();
                self.move_on_layout(point, temps);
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

/// On a token: the user had just acted in the client that asked for it.
struct Merite;

impl XdgActivationHandler for Kinesis {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _: XdgActivationToken, jeton: XdgActivationTokenData) -> bool {
        // Only what the user just did in the client gives the right to the
        // keyboard; without it, the token can still call for attention.
        let recent = jeton.serial.is_some_and(|(serie, _)| {
            let clavier = self.siege.get_keyboard().and_then(|k| k.last_enter());
            let souris = self.siege.get_pointer().and_then(|p| p.last_enter());
            let entrees = [clavier, souris];
            entrees
                .iter()
                .flatten()
                .any(|entree| serie.is_no_older_than(entree))
        });
        if recent {
            jeton.user_data.insert_if_missing_threadsafe(|| Merite);
        }
        true
    }

    fn request_activation(
        &mut self,
        _: XdgActivationToken,
        jeton: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        // While locked, no activation: the keyboard goes to the lock alone.
        if self.verrouille {
            return;
        }
        let mut racine = surface.clone();
        while let Some(parent) = get_parent(&racine) {
            racine = parent;
        }
        let Some(suivie) = self.by_surface(&racine) else {
            return;
        };
        self.ask_keyboard(suivie.numero, jeton.user_data.get::<Merite>().is_some());
    }
}

impl Kinesis {
    /// A window asks for the keyboard. It becomes urgent, and gets it only
    /// if the rules or the settings let it (`focus_on_activate`), the way
    /// Hyprland answers; `merite`, false, never.
    pub(crate) fn ask_keyboard(&mut self, numero: Numero, merite: bool) {
        if self.monde.active() == Some(numero) {
            if merite {
                self.bring_active();
                self.arrange();
            }
            return;
        }
        let Some(suivie) = self.fenetres.iter_mut().find(|f| f.numero == numero) else {
            return;
        };
        suivie.reperes.urgente = Some(std::time::Instant::now());
        let accorde = merite
            && suivie
                .jugement
                .sur_demande
                .unwrap_or(self.configuration.reglages.fenetres.clavier_sur_demande)
            && !suivie.jugement.ignores("activate")
            && !suivie.jugement.ignores("activatefocus");
        let adresse = self.adresse_de(numero);
        self.emit_event("urgent", &adresse);
        if accorde {
            self.monde.focus(numero);
        }
        self.arrange();
    }
}

impl PointerWarpHandler for Kinesis {
    /// A client asks the cursor to jump inside its own window (PRO-3). It is
    /// honored only while the pointer already rests on the asking surface —
    /// a client may not steal the cursor from elsewhere — and only to a
    /// position inside the surface: outside, the wish is dropped. While the
    /// session is locked, the cursor does not move at all.
    fn warp_pointer(
        &mut self,
        surface: WlSurface,
        _: WlPointer,
        pos: PointSmithay<f64, Logical>,
        _: Serial,
    ) {
        if self.verrouille {
            return;
        }
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        if pointeur
            .current_focus()
            .is_none_or(|vise| vise.surface != surface)
        {
            return;
        }
        let Some(boite) = self.surface_extent(&surface) else {
            return;
        };
        if pos.x < 0.0 || pos.y < 0.0 || pos.x >= boite.size.w || pos.y >= boite.size.h {
            return;
        }
        // The wish is a place of the surface: on the view, it sits at the
        // origin of the surface plus this difference.
        let cible = boite.loc + pos - self.mouse_view();
        self.move_pointer(cible, InputTime::now());
    }
}

impl PointerConstraintsHandler for Kinesis {
    /// A lock or a confinement born while its surface already holds the
    /// pointer wakes at once, if the pointer is inside the region it
    /// watches. The others wake when the move brings the pointer into it.
    fn new_constraint(&mut self, surface: &WlSurface, pointeur: &PointerHandle<Self>) {
        if self.verrouille {
            return;
        }
        let Some(point) = self.pointer_point_on_surface(surface) else {
            return;
        };
        self.wake_constraint(surface, pointeur, point);
    }

    /// A constraint gone. The lock hands the cursor back where it was
    /// before, when the client had said where that was: nothing to do for
    /// the rest, the pointer follows the mouse again from now on.
    fn remove_constraint(&mut self, _: &WlSurface, _: &PointerHandle<Self>, _: ConstraintRemove) {}
}

impl Kinesis {
    /// The constraint of this surface takes the pointer, at this point of it,
    /// if it watches there — unless the user lifted it.
    pub(crate) fn wake_constraint(
        &self,
        surface: &WlSurface,
        pointeur: &PointerHandle<Self>,
        point: PointSmithay<i32, Logical>,
    ) {
        if self.souris_liberee.as_ref() == Some(surface) {
            return;
        }
        with_pointer_constraint(surface, pointeur, |constraint| {
            if let Some(constraint) = constraint
                && !constraint.is_active()
                && constraint
                    .region()
                    .is_none_or(|region| region.contains(point))
            {
                constraint.activate();
            }
        });
    }

    /// Lifts the hold of a program on the mouse (QUO-11). The program is
    /// told; it takes the mouse again when its window is clicked, not before,
    /// even if it asks.
    pub fn release_pointer(&mut self) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let Some(surface) = pointeur.current_focus().map(|vise| vise.surface) else {
            return;
        };
        let tenue = with_pointer_constraint(&surface, &pointeur, |constraint| {
            let active = constraint.filter(|constraint| constraint.is_active());
            active.map(|constraint| constraint.deactivate()).is_some()
        });
        if tenue {
            self.souris_liberee = Some(surface);
        }
    }

    /// A click on the surface that had lost the mouse gives it back.
    pub(crate) fn hand_pointer_back(&mut self) {
        let Some(surface) = self.souris_liberee.clone() else {
            return;
        };
        if let Some(pointeur) = self.siege.get_pointer()
            && let Some(point) = self.pointer_point_on_surface(&surface)
        {
            self.souris_liberee = None;
            self.wake_constraint(&surface, &pointeur, point);
        }
    }

    /// Where the pointer rests on this surface, in surface coordinates, when
    /// it rests on it at all.
    fn pointer_point_on_surface(&self, surface: &WlSurface) -> Option<PointSmithay<i32, Logical>> {
        let pointeur = self.siege.get_pointer()?;
        if pointeur
            .current_focus()
            .is_none_or(|vise| vise.surface != *surface)
        {
            return None;
        }
        let boite = self.surface_extent(surface)?;
        Some((pointeur.current_location() - boite.loc).to_i32_round())
    }

    /// The box of this surface on the plane: where its origin sits, and how
    /// large it is. A window is asked at its place; a layer, at its own
    /// geometry. The menus follow their parent and are left out.
    pub(crate) fn surface_extent(&self, surface: &WlSurface) -> Option<Rectangle<f64, Logical>> {
        for suivie in &self.fenetres {
            if suivie.surface().is_some_and(|s| s.as_ref() == surface) {
                let place = suivie.place?;
                let geometry = suivie.fenetre.geometry();
                let origine = place.boite.loc - geometry.loc;
                return Some(Rectangle::new(origine.to_f64(), geometry.size.to_f64()));
            }
        }
        let rang = self.layer_output(surface)?;
        let carte = smithay::desktop::layer_map_for_output(&self.sorties[rang].poignee);
        for couche in carte.layers() {
            if couche.wl_surface() == surface {
                // The layers stay on the view, wherever it looks.
                let mut boite = carte.layer_geometry(couche)?.to_f64();
                boite.loc += self.view_of(rang);
                return Some(boite);
            }
        }
        None
    }
}

/// The security contexts (PRO-3): a client lent a listener, and the clients
/// that connect on it carry its context with them. The policy of Kinesis is
/// the one of an ordinary desktop: a context is a label the compositor
/// reads, never a door it closes — the refusals stay a decision of the
/// security work (QUA-3, SEC-1), not of the protocol plumbing. What is true
/// already: a client that came through a context never sees the manager
/// itself, so no client may lend listeners on and on. The guests read the
/// same doors as anyone else at their connection (SEC-2): a permission is
/// a matter of the protocol, not of the label.
impl SecurityContextHandler for Kinesis {
    fn context_created(
        &mut self,
        source: SecurityContextListenerSource,
        contexte: SecurityContext,
    ) {
        info!(
            moteur = contexte.sandbox_engine.as_deref().unwrap_or("-"),
            appli = contexte.app_id.as_deref().unwrap_or("-"),
            instance = contexte.instance_id.as_deref().unwrap_or("-"),
            "contexte de sécurité posé : les clients de ce écouteur le porteront"
        );
        let _ = self.boucle.insert_source(source, move |flux, (), kinesis| {
            // The guests of a context read the doors of this moment too
            // (SEC-2), and are named in the journal like the others.
            let donnees = std::sync::Arc::new(Client {
                pid: crate::permissions::pid_of(&flux),
                permissions: kinesis.configuration.reglages.permissions,
                contexte: Some(contexte.clone()),
                ..Default::default()
            });
            if let Err(erreur) = kinesis.affichage.insert_client(flux, donnees) {
                warn!(%erreur, "client du contexte refusé");
            }
        });
    }
}
