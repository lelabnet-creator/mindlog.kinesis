//! Les services du bureau : les protocoles qui n'ouvrent pas de fenêtre, mais
//! écoutent, verrouillent ou commandent. Chacun a son client dans
//! `tests/essais/protocoles.rs`.
//!
//! Ceux qui dessinent (layer-shell) ou que Smithay ne sert pas (foreign-toplevel
//! wlr, ext-workspace, gamma, écrans) vivent ailleurs : `couches.rs` et
//! `etrangers.rs`.

use kinesis_core::Fenetre as Numero;
use smithay::backend::input::{
    AbsolutePositionEvent, Event as EvenementEntree, InputEvent, KeyboardKeyEvent,
    PointerButtonEvent,
};
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::IsAlive;
use smithay::wayland::compositor::get_parent;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelListHandler, ForeignToplevelListState,
};
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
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
    /// Une entrée vient d'arriver : l'inactivité repart de là.
    pub fn activite(&mut self) {
        self.repos.notify_activity(&self.siege);
    }

    /// L'inhibition d'inactivité, revue : un seul inhibiteur vivant suffit.
    /// Une surface morte n'empêche plus de dormir : son client a pu partir sans
    /// le dire.
    fn repeser_le_repos(&mut self) {
        self.inhibiteurs.retain(|surface| surface.alive());
        let tenu = !self.inhibiteurs.is_empty();
        self.repos.set_is_inhibited(tenu);
    }

    /// Une fenêtre de plus à dire à ceux qui les listent. Déjà connue, elle est
    /// seulement renommée.
    pub fn dire_les_fenetres(&mut self, numero: Numero) {
        let Some((classe, titre)) = self
            .fenetres
            .iter()
            .find(|suivie| suivie.numero == numero)
            .map(|suivie| suivie.noms())
        else {
            return;
        };
        let active = self.monde.active() == Some(numero);
        if let Some(handle) = self.etrangers_connus.get(&numero.0) {
            handle.send_title(&titre);
            handle.send_done();
            self.etranges_wlr.renommer(numero, &classe, &titre, active);
            return;
        }
        let handle = self.etrangers.new_toplevel::<Self>(&titre, &classe);
        self.etrangers_connus.insert(numero.0, handle);
        let affichage = self.affichage.clone();
        self.etranges_wlr
            .ouvrir(&affichage, numero, &classe, &titre, active);
    }

    /// Une fenêtre de moins à dire à ceux qui les listent.
    pub fn taire_une_fenetre(&mut self, numero: Numero) {
        if let Some(handle) = self.etrangers_connus.remove(&numero.0) {
            handle.send_closed();
        }
        self.etranges_wlr.fermer(numero);
    }

    /// La surface qui tient le clavier pendant un verrouillage, sinon rien.
    pub fn surface_verrou(&self) -> Option<WlSurface> {
        if !self.verrouille {
            return None;
        }
        self.surfaces_verrou
            .first()
            .map(|surface| surface.wl_surface().clone())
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
        self.repeser_le_repos();
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.inhibiteurs.remove(&surface);
        self.repeser_le_repos();
    }
}

impl SessionLockHandler for Kinesis {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.verrou
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        confirmation.lock();
        self.verrouille = true;
        self.accorder_le_clavier();
        self.redessiner();
    }

    fn unlock(&mut self) {
        self.deverrouiller();
    }

    fn new_surface(&mut self, surface: LockSurface, _: WlOutput) {
        // Le verrou couvre la vue, à sa taille.
        let vue = self.taille_vue();
        surface.with_pending_state(|etat| {
            etat.size = Some(smithay::utils::Size::<u32, smithay::utils::Logical>::from(
                (vue.w as u32, vue.h as u32),
            ))
        });
        surface.send_configure();
        self.surfaces_verrou.push(surface);
        self.redessiner();
    }

    fn ack_configure(&mut self, _: WlSurface, _: LockSurfaceConfigure) {}

    fn lock_destroyed(&mut self, _: &ExtSessionLockV1) {
        self.deverrouiller();
    }
}

impl Kinesis {
    fn deverrouiller(&mut self) {
        self.verrouille = false;
        self.surfaces_verrou.clear();
        self.accorder_le_clavier();
        self.redessiner();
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
                self.activite();
                self.frapper(event.key_code(), event.state(), temps);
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
                let vue = self.taille_vue();
                let point = event.position_transformed(vue);
                let temps = event.time();
                self.activite();
                self.souris(point, temps);
            }
            InputEvent::PointerButton { event } => {
                let temps = event.time();
                self.activite();
                self.bouton(event.button_code(), event.state(), temps);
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
        // On suit : la fenêtre visée prend le clavier, comme une ouverture.
        let mut racine = surface.clone();
        while let Some(parent) = get_parent(&racine) {
            racine = parent;
        }
        let Some(suivie) = self.suivie(&racine) else {
            return;
        };
        let numero = suivie.numero;
        self.monde.activer(numero);
        self.arranger();
    }
}
