//! The services of the desktop, seen by their clients: each protocol has
//! its own.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry,
    wl_seat, wl_shm, wl_shm_pool, wl_surface, wl_touch,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1,
    ext_output_image_capture_source_manager_v1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1;
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1, ext_workspace_handle_v1, ext_workspace_manager_v1,
};
use wayland_protocols::wp::alpha_modifier::v1::client::{
    wp_alpha_modifier_surface_v1, wp_alpha_modifier_v1,
};
use wayland_protocols::wp::commit_timing::v1::client::{
    wp_commit_timer_v1, wp_commit_timing_manager_v1,
};
use wayland_protocols::wp::drm_lease::v1::client::{
    wp_drm_lease_connector_v1, wp_drm_lease_device_v1, wp_drm_lease_request_v1, wp_drm_lease_v1,
};
use wayland_protocols::wp::fifo::v1::client::{wp_fifo_manager_v1, wp_fifo_v1};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1, zwp_idle_inhibitor_v1,
};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1, zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1, zwp_pointer_gestures_v1,
};
use wayland_protocols::wp::pointer_warp::v1::client::wp_pointer_warp_v1;
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1,
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1, wp_security_context_v1,
};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2, zwp_tablet_pad_v2, zwp_tablet_seat_v2, zwp_tablet_tool_v2, zwp_tablet_v2,
};
use wayland_protocols::wp::tearing_control::v1::client::{
    wp_tearing_control_manager_v1, wp_tearing_control_v1,
};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1,
    zwlr_data_control_source_v1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1, zwlr_foreign_toplevel_manager_v1,
};
use wayland_protocols_wlr::gamma_control::v1::client::{
    zwlr_gamma_control_manager_v1, zwlr_gamma_control_v1,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1, zwlr_output_configuration_v1, zwlr_output_head_v1,
    zwlr_output_manager_v1, zwlr_output_mode_v1,
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1, zwlr_output_power_v1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1;
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1, zwlr_virtual_pointer_v1,
};
use xkbcommon::xkb;

use crate::banc::{Banc, Image, wait_for};

mod couches;
pub(crate) mod glisser;
mod hyprlock;
mod moniteurs;
mod niveaux;
mod recul;
pub mod reperes;
mod tables;

/// The capture of the inputs of Hyprland, generated from the XML of the
/// sources: the very description the server serves (ENT-3), and the one
/// the essai of the permissions uses to force a refused bind (SEC-2).
#[allow(clippy::all, dead_code, non_camel_case_types, unused_imports)]
pub mod capture_entrees {
    // The generated code speaks of `wayland_client` and, in the interfaces,
    // of `wayland_backend`: they are the re-exports of the client library,
    // which is a dependency here, not a dependency of the essais.
    use wayland_client;
    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        wayland_scanner::generate_interfaces!("src/hyprland-input-capture-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("src/hyprland-input-capture-v1.xml");
}

/// The configuration of the tests: two shortcuts that the virtual keyboard
/// will play.
const CONFIG: &str = r#"
hl.config({ input = { follow_mouse = 0 } })
hl.bind("SUPER + SPACE", hl.dsp.window.float({ action = "toggle" }))
hl.bind("ALT + RIGHT", hl.dsp.focus({ direction = "right" }))
"#;

/// What Kinesis told this client, in order.
#[derive(Debug, PartialEq)]
enum Dit {
    Inactif,
    Verrouille,
    Deverrouille,
    VerrouConfigure {
        largeur: u32,
        hauteur: u32,
    },
    Fenetre(String),
    FenetreRenommee(String),
    FenetreFermee,
    Proposee(Vec<String>),
    Jeton(String),
    CoucheConfigure {
        serie: u32,
        largeur: u32,
        hauteur: u32,
    },
    /// The time came to draw the next image.
    Image,
    /// A button of the mouse moved over this client.
    Clic,
    /// The screen's power saving, told by the wlr protocol.
    Veille(zwlr_output_power_v1::Mode),
    /// The announced gamma table size.
    GammaTaille(u32),
    /// The table was refused.
    GammaEchec,
    /// The name of a screen head seen by output management.
    EcranNomme(String),
    /// The result of a screen configuration: true if passed.
    ConfigurationEcran(bool),
    /// The seat's keyboard entered a surface of this client.
    ClavierEntree,
    /// The seat's keyboard sent a key to this client (ENT-3: none while a
    /// capture holds the seat).
    ToucheRecue,
    /// The seat's keyboard left this client.
    ClavierSorti,
    /// A frame of this client reached the screen (PRO-3): when (the
    /// monotonic clock), at which rhythm (nanoseconds), and which count.
    Presente {
        tv_sec: u64,
        tv_nsec: u32,
        refresh: u32,
        serie: u64,
    },
    /// A relative move of the mouse (PRO-3): the delta it carried.
    /// A pinch on the pad: how many steps it had, the last spread, and
    /// whether it is over.
    Pincement {
        echelle: f64,
        fini: bool,
    },
    Relatif {
        dx: f64,
        dy: f64,
    },
    /// The seat's pointer entered a surface of this client (PRO-3).
    PointeurEntre {
        serie: u32,
    },
    /// The seat's pointer moved over a surface of this client (PRO-3).
    PointeurBouge {
        x: f64,
        y: f64,
    },
    /// The seat's pointer left every surface of this client (PRO-3).
    PointeurSorti,
    /// The pointer constraint answered (PRO-3): it holds the pointer.
    ContrainteActive,
    /// The pointer constraint gave the pointer back (PRO-3).
    ContrainteRetiree,
    /// The DRM lease device told the card to speak of (PRO-3).
    BailOuvert,
    /// A connector offered to lease (PRO-3): none is expected at the bench.
    BailConnecteur,
    /// The capture of the inputs gave its EIS descriptor (ENT-3): the
    /// session contract holds.
    CaptureEis,
    /// The capture began (ENT-3): the activation, the position the
    /// compositor told (in the fixed of the protocol), the barrier hit.
    CaptureActivee {
        activation: u32,
        x: f64,
        y: f64,
        barriere: u32,
    },
    /// The capture ended (ENT-3).
    CaptureRelachee {
        activation: u32,
    },
    /// No more capture for this session (ENT-3).
    CaptureInterdite,
    /// A tablet joined the seat (ENT-3).
    TabletteAjoutee,
    /// A pen joined the seat (ENT-3).
    StyloAjoute,
    /// The pen moved, at the position told (ENT-3): the one of the
    /// proximity too, since the position follows right after it.
    StyloBouge {
        x: f64,
        y: f64,
    },
    /// The pen told its pressure (ENT-3).
    StyloPression(u32),
    /// The pen touched the tablet (ENT-3).
    StyloAppuye,
    /// The pen left the tablet (ENT-3).
    StyloSorti,
    /// A finger landed on the window, at this place of it.
    DoigtPose {
        doigt: i32,
        x: f64,
        y: f64,
    },
    DoigtBouge {
        doigt: i32,
        x: f64,
        y: f64,
    },
    DoigtLeve(i32),
    /// The fingers are no longer told.
    DoigtsAnnules,
}

/// A workspace seen by ext-workspace: its handle, and the name that arrived
/// on it.
struct PoigneeEspace {
    poignee: ext_workspace_handle_v1::ExtWorkspaceHandleV1,
    nom: Option<String>,
}

/// A client that speaks the desktop's services.
struct Sujet {
    file: EventQueue<Etat>,
    etat: Etat,
}

/// Everything the client keeps, without the event queue.
struct Etat {
    /// The drag this client gives or receives.
    glisse: glisser::Glisse,
    poignee: QueueHandle<Etat>,
    objets: GlobalList,
    compositeur: wl_compositor::WlCompositor,
    siege: wl_seat::WlSeat,
    sortie: wl_output::WlOutput,
    /// A bare surface, for inhibition and the lock.
    surface: wl_surface::WlSurface,
    dits: Vec<Dit>,
    /// The windows caught sight of: has their first title already been told?
    aperçues: Vec<(
        ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        bool,
    )>,
    /// The mimes offered by the clipboard.
    offres: Vec<String>,
    /// What stays alive, without which Kinesis forgets.
    liste: Option<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1>,
    notification: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,
    inhibiteur: Option<zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1>,
    verrou: Option<ext_session_lock_v1::ExtSessionLockV1>,
    surface_verrou: Option<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1>,
    serie_verrou: Option<u32>,
    appareil: Option<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1>,
    clavier: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1>,
    pointeur: Option<zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1>,
    /// The keyboard this client asked on the seat, to see who holds the
    /// keyboard focus.
    clavier_client: Option<wl_keyboard::WlKeyboard>,
    /// The pointer this client asked on the seat, to see where it goes.
    pointeur_client: Option<wl_pointer::WlPointer>,
    /// The hardware of drawing: the layer shows itself there.
    shm: wl_shm::WlShm,
    serie_couche: Option<u32>,
    /// The screen's power saving.
    veille: Option<zwlr_output_power_v1::ZwlrOutputPowerV1>,
    /// The foreign windows, by title, in the order they came.
    etrangeres: Vec<(
        zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        String,
    )>,
    /// The workspaces seen by ext-workspace: their name, and whether they
    /// are active.
    espaces: BTreeMap<String, bool>,
    manager_espaces: Option<ext_workspace_manager_v1::ExtWorkspaceManagerV1>,
    poignees_espaces: Vec<PoigneeEspace>,
    /// The screen head seen by wlr management, and its configuration in
    /// progress.
    tete: Option<zwlr_output_head_v1::ZwlrOutputHeadV1>,
    configuration: Option<zwlr_output_configuration_v1::ZwlrOutputConfigurationV1>,
    // — The PRO-3 clients. —
    /// The shell of our own window: the essais of the pointer and of the
    /// alpha need a real window at a known place.
    base: Option<xdg_wm_base::XdgWmBase>,
    /// Our window: its toplevel, its xdg surface, its surface, and the
    /// serial of its last configure.
    fenetre_toplevel: Option<xdg_toplevel::XdgToplevel>,
    fenetre_xdg: Option<xdg_surface::XdgSurface>,
    fenetre: Option<wl_surface::WlSurface>,
    serie_fenetre: Option<u32>,
    /// The open layer (for the essais that commit at known moments).
    couche: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    surface_couche: Option<wl_surface::WlSurface>,
    hauteur_couche: u32,
    /// The relative pointer: the deltas of the moves.
    relatif: Option<zwp_relative_pointer_v1::ZwpRelativePointerV1>,
    /// The enter serial of the pointer, for the warps.
    serie_pointeur: Option<u32>,
    /// The serial of the last time the keyboard came to this client.
    serie_clavier: Option<u32>,
    /// The pointer constraint we asked: a lock or a confinement.
    contrainte: Option<zwp_locked_pointer_v1::ZwpLockedPointerV1>,
    confinement: Option<zwp_confined_pointer_v1::ZwpConfinedPointerV1>,
    /// The presentation manager, and the feedback waiting for the next
    /// commit.
    presentation: Option<wp_presentation::WpPresentation>,
    /// The commit timer of our layer.
    minuteur: Option<wp_commit_timer_v1::WpCommitTimerV1>,
    /// The presentation feedback waiting for the next commit.
    retour: Option<wp_presentation_feedback::WpPresentationFeedback>,
    /// The alpha multiplier surface of our window.
    modificateur_alpha: Option<wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1>,
    /// The DRM lease device, when Kinesis can name a card.
    bail: Option<wp_drm_lease_device_v1::WpDrmLeaseDeviceV1>,
    /// The lease request under way.
    demande_lease: Option<wp_drm_lease_request_v1::WpDrmLeaseRequestV1>,
    /// The connectors the lease device offers: none at the bench.
    connecteurs: u32,
    /// The images drawn, alive so the server may read them again.
    dessins: Vec<wl_buffer::WlBuffer>,
    /// The close ends of the lent security contexts, alive so the contexts
    /// live.
    fermetures: Vec<UnixStream>,
    /// The lease objects asked, alive until the answer.
    dessins_lease: Vec<wp_drm_lease_v1::WpDrmLeaseV1>,
    /// The capture session, alive so the events keep coming.
    capture: Option<capture_entrees::hyprland_input_capture_v1::HyprlandInputCaptureV1>,
    /// The seat of the tablet, alive so its children do too.
    siege_tablette: Option<zwp_tablet_seat_v2::ZwpTabletSeatV2>,
}

impl Sujet {
    fn open(socket: &Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        Self::de_flux(flux)
    }

    /// A client on this already-open stream: the one the security contexts
    /// send, through the listener of another client.
    fn de_flux(flux: UnixStream) -> Self {
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) =
            wayland_client::globals::registry_queue_init::<Etat>(&connexion).unwrap();
        let poignee = file.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ()).unwrap();
        let siege: wl_seat::WlSeat = objets.bind(&poignee, 1..=9, ()).unwrap();
        let sortie: wl_output::WlOutput = objets.bind(&poignee, 1..=4, ()).unwrap();
        let surface = compositeur.create_surface(&poignee, ());
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ()).unwrap();
        let etat = Etat {
            poignee: poignee.clone(),
            objets,
            compositeur,
            siege,
            sortie,
            surface,
            dits: Vec::new(),
            aperçues: Vec::new(),
            offres: Vec::new(),
            liste: None,
            notification: None,
            inhibiteur: None,
            verrou: None,
            surface_verrou: None,
            serie_verrou: None,
            appareil: None,
            clavier: None,
            pointeur: None,
            clavier_client: None,
            shm,
            serie_couche: None,
            veille: None,
            tete: None,
            configuration: None,
            etrangeres: Vec::new(),
            espaces: BTreeMap::new(),
            manager_espaces: None,
            poignees_espaces: Vec::new(),
            base: None,
            fenetre_toplevel: None,
            fenetre_xdg: None,
            fenetre: None,
            serie_fenetre: None,
            couche: None,
            surface_couche: None,
            hauteur_couche: 0,
            relatif: None,
            serie_pointeur: None,
            serie_clavier: None,
            contrainte: None,
            confinement: None,
            presentation: None,
            minuteur: None,
            retour: None,
            modificateur_alpha: None,
            bail: None,
            demande_lease: None,
            connecteurs: 0,
            pointeur_client: None,
            dessins: Vec::new(),
            fermetures: Vec::new(),
            dessins_lease: Vec::new(),
            capture: None,
            siege_tablette: None,
            glisse: glisser::Glisse::default(),
        };
        let mut sujet = Self { file, etat };
        sujet.roundtrip();
        sujet
    }

    fn roundtrip(&mut self) {
        let Self { file, etat } = self;
        file.roundtrip(etat).unwrap();
    }

    fn said(&self, quoi: &dyn Fn(&Dit) -> bool) -> bool {
        self.etat.dits.iter().any(quoi)
    }

    /// Asks to be warned after this silence, in milliseconds.
    fn await_idle(&mut self, millisecondes: u32) {
        let Self { file, etat } = self;
        let manager: ext_idle_notifier_v1::ExtIdleNotifierV1 = etat.bind_global(1..=1);
        etat.notification =
            Some(manager.get_idle_notification(millisecondes, &etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Prevents idleness from a brand new surface.
    fn inhibit(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1 = etat.bind_global(1..=1);
        let surface = etat.compositeur.create_surface(&etat.poignee, ());
        surface.commit();
        etat.inhibiteur = Some(manager.create_inhibitor(&surface, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn release_inhibitor(&mut self) {
        // The `destroy` request tells the server to lift the inhibition; a
        // mute destruction does not tell it so.
        if let Some(inhibiteur) = self.etat.inhibiteur.take() {
            inhibiteur.destroy();
        }
        self.roundtrip();
    }

    /// Locks the session and opens its surface there: configuration first,
    /// accepted, then shown.
    fn lock(&mut self) {
        self.lock_unpainted();
        self.paint_lock();
    }

    /// The first image of the lock surface.
    fn paint_lock(&mut self) {
        let Self { file, etat } = self;
        let (fichier, taille, _) = flat_fill(1280, 800, [20, 60, 20]);
        let reserve: wl_shm_pool::WlShmPool =
            etat.shm
                .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
        let format = wl_shm::Format::Xrgb8888;
        let tampon = reserve.create_buffer(0, 1280, 800, 1280 * 4, format, &etat.poignee, ());
        etat.surface.attach(Some(&tampon), 0, 0);
        etat.surface.damage(0, 0, 1280, 800);
        etat.surface.commit();
        etat.dessins.push(tampon);
        file.roundtrip(etat).unwrap();
    }

    /// The lock and its configured surface, which shows nothing yet.
    fn lock_unpainted(&mut self) {
        let Self { file, etat } = self;
        let manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = etat.bind_global(1..=1);
        etat.verrou = Some(manager.lock(&etat.poignee, ()));
        file.roundtrip(etat).unwrap();
        let surface = etat.verrou.as_ref().unwrap().get_lock_surface(
            &etat.surface,
            &etat.sortie,
            &etat.poignee,
            (),
        );
        etat.surface_verrou = Some(surface);
        file.roundtrip(etat).unwrap();
        let Some(serie) = etat.serie_verrou else {
            panic!("pas de configuration pour la surface du verrou");
        };
        etat.surface_verrou.as_ref().unwrap().ack_configure(serie);
        etat.surface.commit();
        file.roundtrip(etat).unwrap();
    }

    /// Hands the session back: the `unlock_and_destroy` request lifts it.
    fn unlock(&mut self) {
        let etat = &mut self.etat;
        etat.surface_verrou = None;
        if let Some(verrou) = etat.verrou.take() {
            verrou.unlock_and_destroy();
        }
        self.roundtrip();
    }

    /// Asks for the lock, and nothing more: the client a second lock racing
    /// against a held one is refused this way, told by `finished`.
    fn lock_bare(&mut self) {
        let Self { file, etat } = self;
        let manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = etat.bind_global(1..=1);
        etat.verrou = Some(manager.lock(&etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Listens to the list of Kinesis's windows.
    fn listen_toplevel_list(&mut self) {
        let Self { file, etat } = self;
        etat.liste = Some(etat.bind_global(1..=1));
        file.roundtrip(etat).unwrap();
    }

    /// Prepares the clipboard's device.
    fn prepare_clipboard(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 =
            etat.bind_global(1..=2);
        etat.appareil = Some(manager.get_data_device(&etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Offers this content to the clipboard.
    fn offer(&mut self, mime: &str) {
        let Self { file, etat } = self;
        let manager: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 =
            etat.bind_global(1..=2);
        let source: zwlr_data_control_source_v1::ZwlrDataControlSourceV1 =
            manager.create_data_source(&etat.poignee, ());
        source.offer(mime.into());
        etat.appareil.as_ref().unwrap().set_selection(Some(&source));
        file.roundtrip(etat).unwrap();
    }

    /// Creates a virtual keyboard, with a real keymap.
    fn virtual_keyboard(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 =
            etat.bind_global(1..=1);
        let (fichier, taille) = keymap_file();
        etat.clavier = Some(manager.create_virtual_keyboard(&etat.siege, &etat.poignee, ()));
        let clavier = etat.clavier.as_ref().unwrap();
        clavier.keymap(1, fichier.as_fd(), taille as u32);
        file.roundtrip(etat).unwrap();
    }

    /// A key, as an XKB code: those that the keyboard's keymap names.
    fn key(&mut self, code: u32, enfoncee: bool) {
        let Self { file, etat } = self;
        let etat_touche = u32::from(enfoncee);
        etat.clavier.as_ref().unwrap().key(0, code, etat_touche);
        file.roundtrip(etat).unwrap();
    }

    /// A virtual pointer.
    fn virtual_pointer(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 =
            etat.bind_global(1..=2);
        etat.pointeur = Some(manager.create_virtual_pointer(Some(&etat.siege), &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn move_pointer(&mut self, x: u32, y: u32) {
        let Self { file, etat } = self;
        let pointeur = etat.pointeur.as_ref().unwrap();
        pointeur.motion_absolute(0, x, y, 1280, 800);
        pointeur.frame();
        file.roundtrip(etat).unwrap();
    }

    fn click(&mut self, bouton: u32, enfonce: bool) {
        let Self { file, etat } = self;
        let pointeur = etat.pointeur.as_ref().unwrap();
        pointeur.button(
            0,
            bouton,
            if enfonce {
                wl_pointer::ButtonState::Pressed
            } else {
                wl_pointer::ButtonState::Released
            },
        );
        pointeur.frame();
        file.roundtrip(etat).unwrap();
    }

    /// A layer-shell bar, of this height, anchored on top.
    fn layer(&mut self, hauteur: u32, teinte: [u8; 3]) {
        self.add_layer(hauteur, teinte, None);
    }

    /// A layer of this level that reserves nothing and pays no heed to what
    /// the others reserve: several of them pile up at the same place.
    fn stacked_layer(&mut self, niveau: zwlr_layer_shell_v1::Layer, hauteur: u32, teinte: [u8; 3]) {
        self.lay_layer(niveau, -1, hauteur, teinte, None);
    }

    /// The same, with the keyboard on demand: a click must give it the
    /// keyboard.
    fn on_demand_layer(&mut self, hauteur: u32, teinte: [u8; 3]) {
        self.add_layer(
            hauteur,
            teinte,
            Some(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand),
        );
    }

    /// A layer-shell layer anchored on top, with its wanted keyboard.
    fn add_layer(
        &mut self,
        hauteur: u32,
        teinte: [u8; 3],
        clavier: Option<zwlr_layer_surface_v1::KeyboardInteractivity>,
    ) {
        let niveau = zwlr_layer_shell_v1::Layer::Top;
        self.lay_layer(niveau, hauteur as i32, hauteur, teinte, clavier);
    }

    fn lay_layer(
        &mut self,
        niveau: zwlr_layer_shell_v1::Layer,
        reserve: i32,
        hauteur: u32,
        teinte: [u8; 3],
        clavier: Option<zwlr_layer_surface_v1::KeyboardInteractivity>,
    ) {
        let Self { file, etat } = self;
        let manager: zwlr_layer_shell_v1::ZwlrLayerShellV1 = etat.bind_global(1..=4);
        let surface = etat.compositeur.create_surface(&etat.poignee, ());
        let couche = manager.get_layer_surface(
            &surface,
            Some(&etat.sortie),
            niveau,
            "essai".into(),
            &etat.poignee,
            (),
        );
        use zwlr_layer_surface_v1::Anchor;
        couche.set_anchor(Anchor::Top.union(Anchor::Left).union(Anchor::Right));
        couche.set_size(0, hauteur);
        couche.set_exclusive_zone(reserve);
        if let Some(clavier) = clavier {
            couche.set_keyboard_interactivity(clavier);
        }
        surface.commit();
        file.roundtrip(etat).unwrap();
        let Some(serie) = etat.serie_couche else {
            panic!("pas de configuration pour la couche");
        };
        couche.ack_configure(serie);
        // It shows itself: a flat fill of the wanted tint.
        let (fichier, taille, _) = flat_fill(1280, hauteur, teinte);
        let bassin: wl_shm_pool::WlShmPool =
            etat.shm
                .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
        let tampon: wl_buffer::WlBuffer = bassin.create_buffer(
            0,
            1280,
            hauteur as i32,
            1280 * 4,
            wl_shm::Format::Argb8888,
            &etat.poignee,
            (),
        );
        surface.attach(Some(&tampon), 0, 0);
        surface.commit();
        file.roundtrip(etat).unwrap();
    }

    /// Listens to the screen's power saving, and pushes it towards rest or
    /// light.
    fn screen_power(&mut self, off: bool) {
        let Self { file, etat } = self;
        let manager: zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1 =
            etat.bind_global(1..=1);
        etat.veille = Some(manager.get_output_power(&etat.sortie, &etat.poignee, ()));
        let veille = etat.veille.as_ref().unwrap();
        if off {
            veille.set_mode(zwlr_output_power_v1::Mode::Off);
        }
        file.roundtrip(etat).unwrap();
    }

    /// Listens to ext-workspace's workspaces.
    fn listen_workspaces(&mut self) {
        let Self { file, etat } = self;
        etat.manager_espaces =
            Some(etat.bind_global::<ext_workspace_manager_v1::ExtWorkspaceManagerV1>(1..=1));
        file.roundtrip(etat).unwrap();
    }

    /// Asks for the activation of the workspace so named, then commits.
    fn activate_workspace(&mut self, nom: &str) {
        let Self { file, etat } = self;
        let Some((_, actif)) = etat.espaces.iter().find(|(vu, _)| vu.as_str() == nom) else {
            panic!("pas d'espace « {nom} »");
        };
        let _ = actif;
        // The handle of the name: the one that carries this name.
        let rang = etat
            .poignees_espaces
            .iter()
            .rposition(|poignee| poignee.nom.as_deref() == Some(nom))
            .expect("pas de poignée d'espace à ce nom");
        etat.poignees_espaces[rang].poignee.activate();
        etat.manager_espaces.as_ref().unwrap().commit();
        file.roundtrip(etat).unwrap();
    }

    /// Listens to wlr output management, and has a configuration tested.
    fn listen_output_manager(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_output_manager_v1::ZwlrOutputManagerV1 = etat.bind_global(1..=4);
        etat.configuration = Some(manager.create_configuration(0, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Has a configuration go through: the head is enabled as it is.
    fn test_configuration(&mut self) {
        let Self { file, etat } = self;
        let configuration = etat.configuration.as_ref().unwrap();
        let tete = etat.tete.as_ref().expect("pas de tête vue");
        configuration.enable_head(tete, &etat.poignee, ());
        configuration.test();
        file.roundtrip(etat).unwrap();
    }

    /// Listens to the wlr foreign list.
    fn listen_wlr_toplevels(&mut self) {
        let Self { file, etat } = self;
        etat.bind_global::<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1>(1..=3);
        file.roundtrip(etat).unwrap();
    }

    /// Asks the keyboard for the named window, seen by the wlr protocol.
    fn activate_toplevel(&mut self, titre: &str) {
        let Self { file, etat } = self;
        let Some((poignee, _)) = etat.etrangeres.iter().rev().find(|(_, vue)| vue == titre) else {
            panic!("pas de fenêtre étrangère « {titre} »");
        };
        poignee.activate(&etat.siege);
        file.roundtrip(etat).unwrap();
    }

    /// Closes the named window, seen by the wlr protocol.
    fn close_toplevel(&mut self, titre: &str) {
        let Self { file, etat } = self;
        let Some((poignee, _)) = etat.etrangeres.iter().rev().find(|(_, vue)| vue == titre) else {
            panic!("pas de fenêtre étrangère « {titre} »");
        };
        poignee.close();
        file.roundtrip(etat).unwrap();
    }

    /// A brand new activation token.
    fn activation_token(&mut self) -> String {
        {
            let Self { file, etat } = self;
            let activation: xdg_activation_v1::XdgActivationV1 = etat.bind_global(1..=1);
            let jeton: xdg_activation_token_v1::XdgActivationTokenV1 =
                activation.get_activation_token(&etat.poignee, ());
            jeton.set_surface(&etat.surface);
            if let Some(serie) = etat.serie_clavier {
                jeton.set_serial(serie, &etat.siege);
            }
            jeton.commit();
            file.roundtrip(etat).unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limite {
            self.roundtrip();
            if let Some(Dit::Jeton(dit)) = self
                .etat
                .dits
                .iter()
                .rev()
                .find(|dit| matches!(dit, Dit::Jeton(_)))
            {
                return dit.clone();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("pas de jeton d'activation");
    }

    // — The PRO-3 clients. —

    /// True when this global is advertised to us.
    fn has_global(&self, nom: &str) -> bool {
        self.etat
            .objets
            .contents()
            .with_list(|globals| globals.iter().any(|global| global.interface == nom))
    }

    /// Our own window, of this size: announced as its only accepted size, it
    /// floats — a known box, for the pointer and the alpha to be judged on.
    fn window(&mut self, nom: &str, largeur: u32, hauteur: u32, teinte: [u8; 3]) {
        {
            let Self { file, etat } = self;
            let base: xdg_wm_base::XdgWmBase = etat.bind_global(1..=6);
            let surface = etat.compositeur.create_surface(&etat.poignee, ());
            // The surface rides with its xdg surface: the configure of an
            // older window must never draw into the new one.
            let xdg = base.get_xdg_surface(&surface, &etat.poignee, surface.clone());
            etat.base = Some(base);
            let toplevel = xdg.get_toplevel(&etat.poignee, ());
            toplevel.set_app_id(nom.into());
            toplevel.set_title(nom.into());
            toplevel.set_min_size(largeur as i32, hauteur as i32);
            toplevel.set_max_size(largeur as i32, hauteur as i32);
            surface.commit();
            etat.fenetre_toplevel = Some(toplevel);
            etat.fenetre_xdg = Some(xdg);
            etat.fenetre = Some(surface);
            etat.serie_fenetre = None;
            // The drawing waits for the configure: it goes through the event.
            let (fichier, taille, _) = flat_fill(largeur, hauteur, teinte);
            let pool: wl_shm_pool::WlShmPool =
                etat.shm
                    .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
            let tampon: wl_buffer::WlBuffer = pool.create_buffer(
                0,
                largeur as i32,
                hauteur as i32,
                largeur as i32 * 4,
                wl_shm::Format::Argb8888,
                &etat.poignee,
                (),
            );
            etat.dessins.push(tampon);
            file.roundtrip(etat).unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while self.etat.serie_fenetre.is_none() && Instant::now() < limite {
            self.roundtrip();
        }
        assert!(
            self.etat.serie_fenetre.is_some(),
            "pas de configuration pour la fenêtre"
        );
        // The image was attached in the configure event: one more turn to
        // flush it, or the commit never leaves.
        self.roundtrip();
    }

    /// Asks for our window to be carried, with the last button received.
    fn carry_window(&mut self) {
        let Self { file, etat } = self;
        let toplevel = etat.fenetre_toplevel.as_ref().unwrap();
        toplevel._move(&etat.siege, etat.glisse.serie);
        file.roundtrip(etat).unwrap();
    }

    /// Asks the compositor to resize our window by its right edge.
    fn pull_window(&mut self) {
        let Self { file, etat } = self;
        let toplevel = etat.fenetre_toplevel.as_ref().unwrap();
        let bord = xdg_toplevel::ResizeEdge::Right;
        toplevel.resize(&etat.siege, etat.glisse.serie, bord);
        file.roundtrip(etat).unwrap();
    }

    /// Draws our window again: a new image of this tint, attached and
    /// committed — one more update for the presentation feedback or the
    /// alpha to ride on.
    fn redraw_window(&mut self, largeur: u32, hauteur: u32, teinte: [u8; 3]) {
        let Self { file, etat } = self;
        let (fichier, taille, _) = flat_fill(largeur, hauteur, teinte);
        let pool: wl_shm_pool::WlShmPool =
            etat.shm
                .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
        let tampon: wl_buffer::WlBuffer = pool.create_buffer(
            0,
            largeur as i32,
            hauteur as i32,
            largeur as i32 * 4,
            wl_shm::Format::Argb8888,
            &etat.poignee,
            (),
        );
        etat.fenetre.as_ref().unwrap().attach(Some(&tampon), 0, 0);
        etat.fenetre.as_ref().unwrap().commit();
        etat.dessins.push(tampon);
        file.roundtrip(etat).unwrap();
    }

    /// Opens a top layer of this height, and waits for its configure: from
    /// there, commits happen at the moments the essai chooses.
    fn open_layer(&mut self, hauteur: u32) {
        {
            let Self { file, etat } = self;
            let manager: zwlr_layer_shell_v1::ZwlrLayerShellV1 = etat.bind_global(1..=4);
            let surface = etat.compositeur.create_surface(&etat.poignee, ());
            let couche = manager.get_layer_surface(
                &surface,
                Some(&etat.sortie),
                zwlr_layer_shell_v1::Layer::Top,
                "essai".into(),
                &etat.poignee,
                (),
            );
            use zwlr_layer_surface_v1::Anchor;
            couche.set_anchor(Anchor::Top.union(Anchor::Left).union(Anchor::Right));
            couche.set_size(0, hauteur);
            couche.set_exclusive_zone(hauteur as i32);
            surface.commit();
            etat.couche = Some(couche);
            etat.surface_couche = Some(surface);
            etat.hauteur_couche = hauteur;
            etat.serie_couche = None;
            file.roundtrip(etat).unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while self.etat.serie_couche.is_none() && Instant::now() < limite {
            self.roundtrip();
        }
        let serie = self
            .etat
            .serie_couche
            .expect("pas de configuration pour la couche");
        self.etat.couche.as_ref().unwrap().ack_configure(serie);
        self.roundtrip();
    }

    /// The same, anchored at the bottom of the view: a second layer that
    /// must not fight the first for the same pixels.
    fn open_layer_bas(&mut self, hauteur: u32) {
        {
            let Self { file, etat } = self;
            let manager: zwlr_layer_shell_v1::ZwlrLayerShellV1 = etat.bind_global(1..=4);
            let surface = etat.compositeur.create_surface(&etat.poignee, ());
            let couche = manager.get_layer_surface(
                &surface,
                Some(&etat.sortie),
                zwlr_layer_shell_v1::Layer::Top,
                "essai".into(),
                &etat.poignee,
                (),
            );
            use zwlr_layer_surface_v1::Anchor;
            couche.set_anchor(Anchor::Bottom.union(Anchor::Left).union(Anchor::Right));
            couche.set_size(0, hauteur);
            couche.set_exclusive_zone(hauteur as i32);
            surface.commit();
            etat.couche = Some(couche);
            etat.surface_couche = Some(surface);
            etat.hauteur_couche = hauteur;
            etat.serie_couche = None;
            file.roundtrip(etat).unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while self.etat.serie_couche.is_none() && Instant::now() < limite {
            self.roundtrip();
        }
        let serie = self
            .etat
            .serie_couche
            .expect("pas de configuration pour la couche");
        self.etat.couche.as_ref().unwrap().ack_configure(serie);
        self.roundtrip();
    }

    /// Draws this tint on the open layer. When a fifo order is given, it is
    /// told just before the commit, like the protocol wants.
    fn draw_layer(&mut self, teinte: [u8; 3], fifo: Option<(&wp_fifo_v1::WpFifoV1, Fifo)>) {
        let Self { file, etat } = self;
        if let Some((fifo, ordre)) = fifo {
            match ordre {
                Fifo::Poser => fifo.set_barrier(),
                Fifo::Attendre => fifo.wait_barrier(),
            }
        }
        let hauteur = etat.hauteur_couche;
        let (fichier, taille, _) = flat_fill(1280, hauteur, teinte);
        let pool: wl_shm_pool::WlShmPool =
            etat.shm
                .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
        let tampon: wl_buffer::WlBuffer = pool.create_buffer(
            0,
            1280,
            hauteur as i32,
            1280 * 4,
            wl_shm::Format::Argb8888,
            &etat.poignee,
            (),
        );
        etat.surface_couche
            .as_ref()
            .unwrap()
            .attach(Some(&tampon), 0, 0);
        etat.surface_couche.as_ref().unwrap().commit();
        etat.dessins.push(tampon);
        file.roundtrip(etat).unwrap();
    }

    /// Binds the fifo manager, and hangs a fifo on this surface.
    fn fifo_of(&mut self, surface: &wl_surface::WlSurface) -> wp_fifo_v1::WpFifoV1 {
        let Self { file, etat } = self;
        let manager: wp_fifo_manager_v1::WpFifoManagerV1 = etat.bind_global(1..=1);
        let fifo = manager.get_fifo(surface, &etat.poignee, ());
        file.roundtrip(etat).unwrap();
        fifo
    }

    /// Binds the commit timing manager, and hangs a timer on this surface.
    fn timer_of(&mut self, surface: &wl_surface::WlSurface) -> wp_commit_timer_v1::WpCommitTimerV1 {
        let Self { file, etat } = self;
        let manager: wp_commit_timing_manager_v1::WpCommitTimingManagerV1 = etat.bind_global(1..=1);
        let minuteur = manager.get_timer(surface, &etat.poignee, ());
        file.roundtrip(etat).unwrap();
        etat.minuteur = Some(minuteur);
        file.roundtrip(etat).unwrap();
        etat.minuteur.as_ref().unwrap().clone()
    }

    /// Asks the presentation feedback for the next commit of our window.
    fn ask_presentation(&mut self, surface: &wl_surface::WlSurface) {
        let Self { file, etat } = self;
        if etat.presentation.is_none() {
            etat.presentation = Some(etat.bind_global(1..=2));
        }
        etat.retour = Some(etat.presentation.as_ref().unwrap().feedback(
            surface,
            &etat.poignee,
            (),
        ));
        file.roundtrip(etat).unwrap();
    }

    /// Hangs a relative pointer on the seat's pointer: the deltas arrive.
    /// Listens to the pinches of the touchpad.
    fn pinches(&mut self) -> zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1 {
        let Self { file, etat } = self;
        let manager: zwp_pointer_gestures_v1::ZwpPointerGesturesV1 = etat.bind_global(1..=1);
        let pointeur = etat.pointeur_client.as_ref();
        let pointeur = pointeur.expect("pas de pointeur du siège");
        let pincement = manager.get_pinch_gesture(pointeur, &etat.poignee, ());
        file.roundtrip(etat).unwrap();
        pincement
    }

    fn relative_pointer(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1 =
            etat.bind_global(1..=1);
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège")
            .clone();
        etat.relatif = Some(manager.get_relative_pointer(&pointeur, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Asks for the pointer to be warped to this place of this surface, at
    /// this enter serial.
    fn warp_pointer(&mut self, surface: &wl_surface::WlSurface, x: u32, y: u32, serie: u32) {
        let Self { file, etat } = self;
        let deformation: wp_pointer_warp_v1::WpPointerWarpV1 = etat.bind_global(1..=1);
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège");
        deformation.warp_pointer(surface, pointeur, x as f64, y as f64, serie);
        file.roundtrip(etat).unwrap();
    }

    /// Locks the pointer in place on this surface: it freezes.
    fn lock_pointer(
        &mut self,
        surface: &wl_surface::WlSurface,
        vie: zwp_pointer_constraints_v1::Lifetime,
    ) {
        let Self { file, etat } = self;
        let manager: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1 = etat.bind_global(1..=1);
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège");
        etat.contrainte =
            Some(manager.lock_pointer(surface, pointeur, None, vie, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Confines the pointer to this surface: it may not leave it.
    fn confine_pointer(
        &mut self,
        surface: &wl_surface::WlSurface,
        vie: zwp_pointer_constraints_v1::Lifetime,
    ) {
        let Self { file, etat } = self;
        let manager: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1 = etat.bind_global(1..=1);
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège");
        etat.confinement =
            Some(manager.confine_pointer(surface, pointeur, None, vie, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Destroys the constraint we hold: the pointer follows the mouse again.
    fn release_constraint(&mut self) {
        let Self { file, etat } = self;
        if let Some(constraint) = etat.contrainte.take() {
            constraint.destroy();
        }
        if let Some(confinement) = etat.confinement.take() {
            confinement.destroy();
        }
        file.roundtrip(etat).unwrap();
    }

    /// Sets the alpha multiplier of this surface: it renders this much
    /// opaque.
    fn set_alpha(&mut self, surface: &wl_surface::WlSurface, facteur: u32) {
        let Self { file, etat } = self;
        let manager: wp_alpha_modifier_v1::WpAlphaModifierV1 = etat.bind_global(1..=1);
        let modificateur = manager.get_surface(surface, &etat.poignee, ());
        modificateur.set_multiplier(facteur);
        etat.modificateur_alpha = Some(modificateur);
        file.roundtrip(etat).unwrap();
    }

    /// Lends a listening socket to Kinesis, as a security context: the
    /// clients that connect on it carry this identity. The close end stays
    /// with us — the compositor watches it, and its closing ends the
    /// context.
    fn lend_context(&mut self, chemin: &Path, moteur: &str, appli: &str) {
        let Self { file, etat } = self;
        let manager: wp_security_context_manager_v1::WpSecurityContextManagerV1 =
            etat.bind_global(1..=1);
        let ecoute = UnixListener::bind(chemin).expect("écouteur du contexte");
        let (proche, loin) = UnixStream::pair().expect("descripteur de fermeture");
        etat.fermetures.push(loin);
        let contexte: wp_security_context_v1::WpSecurityContextV1 =
            manager.create_listener(ecoute.as_fd(), proche.as_fd(), &etat.poignee, ());
        contexte.set_sandbox_engine(moteur.into());
        contexte.set_app_id(appli.into());
        contexte.commit();
        file.roundtrip(etat).unwrap();
    }

    /// Listens to the DRM lease device: its card, and the connectors it
    /// offers to lease.
    fn listen_lease(&mut self) -> bool {
        if !self.has_global("wp_drm_lease_device_v1") {
            return false;
        }
        let Self { file, etat } = self;
        etat.bail = Some(etat.bind_global(1..=1));
        file.roundtrip(etat).unwrap();
        true
    }

    /// Asks for a lease, and sends it. With no connector to name, the
    /// request is empty: the protocol refuses it — the answer comes at the
    /// next reading of the events.
    fn request_lease(&mut self) {
        let etat = &mut self.etat;
        let bail = etat.bail.as_ref().unwrap();
        let demande: wp_drm_lease_request_v1::WpDrmLeaseRequestV1 =
            bail.create_lease_request(&etat.poignee, ());
        let lease: wp_drm_lease_v1::WpDrmLeaseV1 = demande.submit(&etat.poignee, ());
        etat.demande_lease = Some(demande);
        etat.dessins_lease.push(lease);
    }

    /// Forces the bind of this manager, with a name taken in the advertised
    /// list: a client that has heard of a protocol may bind it blind, by
    /// the number its session of before had. What the server answers comes
    /// at the next reading of the events.
    fn force_global<I>(&mut self) -> I
    where
        I: wayland_client::Proxy + Clone + 'static,
        Etat: Dispatch<I, ()>,
    {
        let nom = self
            .etat
            .objets
            .contents()
            .with_list(|globals| globals.first().map(|global| global.name))
            .unwrap_or(1);
        let brut = self.etat.objets.registry();
        brut.bind(nom, 1, &self.etat.poignee, ())
    }

    /// Binds the capture of the inputs and opens a session of this name
    /// (ENT-3): the EIS descriptor follows, told at the next reading.
    fn open_capture(&mut self, poignee: &str) {
        let Self { file, etat } = self;
        let manager: capture_entrees::hyprland_input_capture_manager_v1::HyprlandInputCaptureManagerV1 =
            etat.bind_global(1..=2);
        let session = manager.create_session(poignee.into(), &etat.poignee, ());
        etat.capture = Some(session);
        file.roundtrip(etat).unwrap();
    }

    /// Lays a barrier down on the session (ENT-3). An invalid one kills
    /// the client at the next reading: the error comes back to the caller.
    fn barrier_of_capture(
        &mut self,
        id: u32,
        x1: u32,
        y1: u32,
        x2: u32,
        y2: u32,
    ) -> Result<usize, wayland_client::DispatchError> {
        let Self { file, etat } = self;
        let session = etat.capture.as_ref().expect("pas de session ouverte");
        session.add_barrier(0, id, x1, y1, x2, y2);
        file.roundtrip(etat)
    }

    /// Lets the capture be woken by the barriers (ENT-3).
    fn allow_capture(&mut self) {
        let Self { file, etat } = self;
        let session = etat.capture.as_ref().expect("pas de session ouverte");
        session.enable();
        file.roundtrip(etat).unwrap();
    }

    /// Stops the capture (ENT-3): `disabled` follows.
    fn forbid_capture(&mut self) {
        let Self { file, etat } = self;
        let session = etat.capture.as_ref().expect("pas de session ouverte");
        session.disable();
        file.roundtrip(etat).unwrap();
    }

    /// Gives the inputs back, and warps the cursor to this place, told in
    /// the fixed of the protocol (ENT-3).
    fn release_capture(&mut self, activation: u32, x: f64, y: f64) {
        let Self { file, etat } = self;
        let session = etat.capture.as_ref().expect("pas de session ouverte");
        session.release(activation, x, y);
        file.roundtrip(etat).unwrap();
    }

    /// Destroys the session (ENT-3, version 2).
    fn destroy_capture(&mut self) {
        let Self { file, etat } = self;
        if let Some(session) = etat.capture.take()
            && wayland_client::Proxy::version(&session) >= 2
        {
            session.destroy();
        }
        file.roundtrip(etat).unwrap();
    }

    /// Listens to the seat of the tablets (ENT-3): the manager, then the
    /// seat, whose children (tablets, tools, pads) are created by its
    /// events.
    fn listen_tablets(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_tablet_manager_v2::ZwpTabletManagerV2 = etat.bind_global(1..=1);
        etat.siege_tablette = Some(manager.get_tablet_seat(&etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }
}

/// The fifo order told before a commit.
#[derive(Clone, Copy)]
enum Fifo {
    /// This update carries the barrier the next one will wait for.
    Poser,
    /// This update waits for the barrier of the one before.
    Attendre,
}

impl Etat {
    /// Binds a global, at the asked version.
    fn bind_global<I>(&self, version: std::ops::RangeInclusive<u32>) -> I
    where
        I: wayland_client::Proxy + Clone + 'static,
        Self: Dispatch<I, ()>,
    {
        self.objets.bind(&self.poignee, version, ()).unwrap()
    }
}

/// A flat fill of tint, in ARGB8888, written into an unnamed file: the
/// layer's surface shows itself there. Returns the file, its size and the
/// place of the content.
fn flat_fill(largeur: u32, hauteur: u32, teinte: [u8; 3]) -> (File, usize, ()) {
    let mut pixels = vec![0u8; (largeur * hauteur * 4) as usize];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        // ARGB8888 is read in little chunks: blue, green, red, opaque.
        *pixel = [teinte[2], teinte[1], teinte[0], 255];
    }
    let chemin = unnamed_path();
    let mut fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)
        .unwrap();
    fichier.write_all(&pixels).unwrap();
    std::fs::remove_file(&chemin).unwrap();
    (fichier, pixels.len(), ())
}

/// A valid keymap, written into an unnamed file.
fn keymap_file() -> (File, usize) {
    let contexte = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let carte = xkb::Keymap::new_from_names(
        &contexte,
        "",
        "",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .unwrap();
    let texte = carte.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
    let chemin = unnamed_path();
    let mut fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)
        .unwrap();
    fichier.write_all(texte.as_bytes()).unwrap();
    std::fs::remove_file(&chemin).unwrap();
    (fichier, texte.len())
}

fn unnamed_path() -> std::path::PathBuf {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("kinesis-carte-{}-{rang}", std::process::id()))
}

/// The end of idleness arrives, unless a client holds it back.
#[test]
fn idle_and_inhibition() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.await_idle(150);
    wait_for("l'avis d'inactivité", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Inactif))
    });
    // An inhibitor holds the notice back, even without touching anything.
    sujet.etat.dits.clear();
    sujet.inhibit();
    std::thread::sleep(Duration::from_millis(300));
    sujet.roundtrip();
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::Inactif)),
        "l'inhibiteur n'a pas tenu"
    );
    sujet.release_inhibitor();
    wait_for("l'avis revient", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Inactif))
    });
}

/// The lock holds, its surface receives its size, then everything hands
/// back.
#[test]
fn session_lock() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.lock();
    wait_for("le verrou posé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Verrouille))
    });
    wait_for("la surface du verrou configurée", || {
        sujet.roundtrip();
        sujet.said(&|dit| {
            matches!(
                dit,
                Dit::VerrouConfigure {
                    largeur: 1280,
                    hauteur: 800
                }
            )
        })
    });
    sujet.unlock();
    // The client will have no end notice: it is the compositor that tells
    // `finished`, when itself lifts a lock that the client still holds.
    // We check that the session did not stay stuck.
    let d = banc.window("d", (400, 300));
    wait_for("la session repartie", || {
        banc.active().as_deref() == Some("d")
    });
    drop(d);
}

/// A clicked layer holds the keyboard on demand — until the session locks:
/// hyprlock must then receive the keys, and give them back at the unlock.
#[test]
fn a_clicked_layer_yields_the_keyboard_to_the_lock() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    // A clicked layer takes the keyboard on demand.
    let mut couche = Sujet::open(&banc.dossier.join("wayland-1"));
    couche.virtual_keyboard();
    couche.virtual_pointer();
    couche.on_demand_layer(200, [40, 40, 255]);
    wait_for("la couche configurée", || {
        couche.roundtrip();
        couche.said(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 200, .. }))
    });
    couche.move_pointer(640, 100);
    couche.click(272, true);
    couche.click(272, false);
    wait_for("le clavier à la couche", || {
        couche.roundtrip();
        couche.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // The session locks: hyprlock takes the keys, whatever holds them.
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.lock();
    wait_for("le verrou posé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Verrouille))
    });
    wait_for("le clavier au verrou", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // A key played by the spectator stays away from the windows: the screen
    // does not change.
    let avant = banc.active().as_deref().map(str::to_owned);
    joue(&mut couche, 1, 36); // ALT + RIGHT
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        banc.active().as_deref().map(str::to_owned),
        avant,
        "une frappe est passée à une fenêtre pendant le verrou"
    );
    // The unlock gives the keyboard back to the desktop: a new window takes
    // the focus, and ALT + RIGHT works again. The client has no end notice —
    // the compositor says nothing on unlock_and_destroy.
    sujet.unlock();
    let d = banc.window("d", (400, 300));
    wait_for("le clavier rendu au bureau", || {
        joue(&mut couche, 1, 36); // ALT + RIGHT
        banc.active() == Some("d".to_owned())
    });
    drop(d);
    drop(a);
    drop(b);
}

/// The lock is told when to draw its next image, or it would stay on its
/// first one and never show the password being typed (hyprdesk, QUO-3). The
/// mouse and its clicks reach it too, and nothing else.
#[test]
fn the_lock_draws_on_and_takes_the_mouse() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    banc.move_mouse(300.0, 300.0);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.lock_unpainted();
    for image in 1..=3 {
        sujet.etat.surface.frame(&sujet.etat.poignee, ());
        sujet.paint_lock();
        wait_for("le tour de l'image suivante", || {
            sujet.roundtrip();
            let tours = sujet.etat.dits.iter().filter(|dit| **dit == Dit::Image);
            tours.count() == image
        });
    }
    wait_for("le clavier et la souris au verrou", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierEntree))
            && sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    banc.button(272, true);
    banc.button(272, false);
    banc.press_keys(&[30]);
    wait_for("le clic et la touche au verrou", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Clic))
            && sujet.said(&|dit| matches!(dit, Dit::ToucheRecue))
    });
    sujet.unlock();
    wait_for("la souris quitte le verrou", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurSorti))
    });
    wait_for("le bureau revient", || {
        banc.active().as_deref() == Some("a")
    });
    drop(a);
}

/// Another bar at the top of the screen, for the essais of hyprdesk: it
/// stands as long as what is given back lives.
pub(crate) fn other_bar(socket: &Path, hauteur: u32) -> Box<dyn std::any::Any> {
    let mut sujet = Sujet::open(socket);
    sujet.on_demand_layer(hauteur, [40, 40, 255]);
    Box::new(sujet)
}

#[test]
fn a_dead_lock_leaves_the_session_locked() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    // A locks the session, its surface configured: the keyboard goes to it.
    let mut sujet_a = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet_a.lock();
    wait_for("le verrou posé", || {
        sujet_a.roundtrip();
        sujet_a.said(&|dit| matches!(dit, Dit::Verrouille))
    });
    wait_for("la surface du verrou configurée", || {
        sujet_a.roundtrip();
        sujet_a.said(&|dit| {
            matches!(
                dit,
                Dit::VerrouConfigure {
                    largeur: 1280,
                    hauteur: 800
                }
            )
        })
    });
    wait_for("le clavier au verrou", || {
        sujet_a.roundtrip();
        sujet_a.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // A second client racing for the held lock is refused, and the lock of A
    // stands.
    let mut concurrent = Sujet::open(&banc.dossier.join("wayland-1"));
    concurrent.lock_bare();
    wait_for("le concurrent refusé", || {
        concurrent.roundtrip();
        concurrent.said(&|dit| matches!(dit, Dit::Deverrouille))
    });
    drop(concurrent);
    // A "crashes": its connection closes, and no unlock ever came. The
    // session must stay locked: the view is a plain black, without anything
    // of the desktop showing through.
    drop(sujet_a);
    wait_for("l'écran noir", || toute_noire(&banc.capture()));
    // While the black stands, no window takes the keyboard and no shortcut
    // acts: a client plays Alt + droite and clicks on a, and nothing moves —
    // no window holds the keyboard, the screen aimed stays the same.
    let ecran_avant = banc.state().ecran;
    let mut spectateur = Sujet::open(&banc.dossier.join("wayland-1"));
    spectateur.virtual_keyboard();
    spectateur.virtual_pointer();
    joue(&mut spectateur, 56, 106);
    clique(&mut spectateur, 400, 400);
    std::thread::sleep(Duration::from_millis(300));
    spectateur.roundtrip();
    assert_eq!(banc.state().ecran, ecran_avant, "l'écran actif a changé");
    assert!(
        banc.active().is_none(),
        "une fenêtre a le clavier pendant le noir"
    );
    assert!(
        !spectateur.said(&|dit| matches!(dit, Dit::ClavierEntree)),
        "le clavier a été donné à une fenêtre pendant le noir"
    );
    // B takes the lock over: a new client may lock a defunct session, its
    // surface configured, the keyboard to it.
    let mut repreneur = Sujet::open(&banc.dossier.join("wayland-1"));
    repreneur.lock();
    wait_for("le verrou repris", || {
        repreneur.roundtrip();
        repreneur.said(&|dit| matches!(dit, Dit::Verrouille))
    });
    wait_for("la surface du repreneur configurée", || {
        repreneur.roundtrip();
        repreneur.said(&|dit| {
            matches!(
                dit,
                Dit::VerrouConfigure {
                    largeur: 1280,
                    hauteur: 800
                }
            )
        })
    });
    wait_for("le clavier au repreneur", || {
        repreneur.roundtrip();
        repreneur.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // B's lock is a real lock: still no window holds the keyboard, and the
    // shortcut stays mute.
    joue(&mut spectateur, 56, 106);
    std::thread::sleep(Duration::from_millis(300));
    spectateur.roundtrip();
    assert_eq!(banc.state().ecran, ecran_avant, "l'écran actif a changé");
    assert!(
        banc.active().is_none(),
        "une fenêtre a le clavier sous le verrou repris"
    );
    // B unlocks properly: the keyboard comes back to the window of before,
    // the shortcut plays again, the click activates, the view leaves the
    // black.
    repreneur.unlock();
    wait_for("le clavier rendu", || banc.active().as_deref() == Some("b"));
    joue(&mut spectateur, 56, 106);
    wait_for("le raccourci remis", || {
        banc.active().as_deref() == Some("a")
    });
    clique(&mut spectateur, 900, 400);
    wait_for("le clic remis", || banc.active().as_deref() == Some("b"));
    let image = banc.capture();
    assert!(
        !toute_noire(&image),
        "l'écran est resté noir après le déverrouillage"
    );
    drop((a, b, spectateur, repreneur));
}

/// Plays this shortcut on the virtual keyboard: the modifier, then the key,
/// as the evdev codes that the server shifts by 8.
fn joue(sujet: &mut Sujet, modificateur: u32, touche: u32) {
    sujet.key(modificateur, true);
    sujet.key(touche, true);
    sujet.key(touche, false);
    sujet.key(modificateur, false);
    sujet.roundtrip();
}

/// Clicks here with the virtual pointer: the left button, pressed, released.
fn clique(sujet: &mut Sujet, x: u32, y: u32) {
    sujet.move_pointer(x, y);
    sujet.click(0x110, true);
    sujet.click(0x110, false);
    sujet.roundtrip();
}

/// True when every pixel of the image is the plain black of the lock.
fn toute_noire(image: &Image) -> bool {
    image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| *pixel == [0, 0, 0, 255])
}

/// Kinesis's windows are seen in the foreign list, and their end too.
#[test]
fn windows_are_listed() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_toplevel_list();
    let a = banc.window("a", (400, 300));
    wait_for("la fenêtre dite", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Fenetre(titre) if titre == "a"))
    });
    drop(a);
    wait_for("la fenêtre partie", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::FenetreFermee))
    });
}

/// One clipboard manager offers, the other receives.
#[test]
fn clipboard_control() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut donneur = Sujet::open(&banc.dossier.join("wayland-1"));
    let mut receveur = Sujet::open(&banc.dossier.join("wayland-1"));
    donneur.prepare_clipboard();
    receveur.prepare_clipboard();
    donneur.offer("texte/pur");
    wait_for("l'offre arrivée", || {
        receveur.roundtrip();
        receveur.etat.dits.iter().any(
            |dit| matches!(dit, Dit::Proposee(offres) if offres.contains(&"texte/pur".to_owned())),
        )
    });
}

/// The virtual keyboard plays a shortcut, like a real keyboard.
#[test]
fn virtual_keyboard_plays_a_shortcut() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.virtual_keyboard();
    // SUPER + ESPACE floats the window: as evdev codes, those that Smithay
    // shifts by 8, Super_L is at 125 and Space at 57.
    sujet.key(125, true);
    sujet.key(57, true);
    sujet.key(57, false);
    sujet.key(125, false);
    wait_for("la fenêtre flotte", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "a" && f.etat == kinesis_ipc::EtatFenetre::Flottante)
    });
    drop(a);
}

/// The virtual pointer leads and clicks, like a real mouse.
#[test]
fn virtual_pointer_clicks() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.virtual_pointer();
    // The right half of the view: window b.
    sujet.move_pointer(900, 400);
    sujet.click(0x110, true);
    sujet.click(0x110, false);
    wait_for("b active par le clic", || {
        banc.active().as_deref() == Some("b")
    });
    drop((a, b));
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Etat {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_idle_notification_v1::ExtIdleNotificationV1,
        evenement: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_idle_notification_v1::Event::Idled = evenement {
            etat.dits.push(Dit::Inactif);
        }
    }
}

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_session_lock_v1::ExtSessionLockV1,
        evenement: ext_session_lock_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            ext_session_lock_v1::Event::Locked => etat.dits.push(Dit::Verrouille),
            ext_session_lock_v1::Event::Finished => etat.dits.push(Dit::Deverrouille),
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        evenement: ext_session_lock_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = evenement
        {
            etat.serie_verrou = Some(serial);
            etat.dits.push(Dit::VerrouConfigure {
                largeur: width,
                hauteur: height,
            });
        }
    }
}

impl Dispatch<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        [
            ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (
                ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        evenement: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = evenement {
            etat.aperçues.push((toplevel, false));
        }
    }
}

impl Dispatch<ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        handle: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        evenement: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            ext_foreign_toplevel_handle_v1::Event::Title { title } => {
                let Some(rang) = etat.aperçues.iter().position(|(vue, _)| vue == handle) else {
                    return;
                };
                if etat.aperçues[rang].1 {
                    etat.dits.push(Dit::FenetreRenommee(title));
                } else {
                    etat.aperçues[rang].1 = true;
                    etat.dits.push(Dit::Fenetre(title));
                }
            }
            ext_foreign_toplevel_handle_v1::Event::Closed => {
                etat.dits.push(Dit::FenetreFermee);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (
                zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
                ()
            ),
            zwlr_data_control_device_v1::EVT_PRIMARY_SELECTION_OPCODE => (
                zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
                ()
            ),
            zwlr_data_control_device_v1::EVT_SELECTION_OPCODE => (
                zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        evenement: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_device_v1::Event::Selection { id: Some(_) } = evenement {
            etat.dits.push(Dit::Proposee(etat.offres.clone()));
        }
    }
}

impl Dispatch<zwlr_data_control_offer_v1::ZwlrDataControlOfferV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
        evenement: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = evenement {
            etat.offres.push(mime_type);
        }
    }
}

impl Dispatch<zwlr_output_manager_v1::ZwlrOutputManagerV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        zwlr_output_manager_v1::ZwlrOutputManagerV1,
        [
            zwlr_output_manager_v1::EVT_HEAD_OPCODE => (
                zwlr_output_head_v1::ZwlrOutputHeadV1,
                ()
            ),
        ]
    );

    fn event(
        _: &mut Self,
        _: &zwlr_output_manager_v1::ZwlrOutputManagerV1,
        _: zwlr_output_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_output_head_v1::ZwlrOutputHeadV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        zwlr_output_head_v1::ZwlrOutputHeadV1,
        [
            zwlr_output_head_v1::EVT_MODE_OPCODE => (
                zwlr_output_mode_v1::ZwlrOutputModeV1,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        tete: &zwlr_output_head_v1::ZwlrOutputHeadV1,
        evenement: zwlr_output_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_output_head_v1::Event::Name { name } = evenement {
            etat.dits.push(Dit::EcranNomme(name));
            etat.tete = Some(tete.clone());
        }
    }
}

impl Dispatch<zwlr_output_configuration_v1::ZwlrOutputConfigurationV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_output_configuration_v1::ZwlrOutputConfigurationV1,
        evenement: zwlr_output_configuration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwlr_output_configuration_v1::Event::Succeeded => {
                etat.dits.push(Dit::ConfigurationEcran(true));
            }
            zwlr_output_configuration_v1::Event::Failed => {
                etat.dits.push(Dit::ConfigurationEcran(false));
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_workspace_manager_v1::ExtWorkspaceManagerV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        ext_workspace_manager_v1::ExtWorkspaceManagerV1,
        [
            ext_workspace_manager_v1::EVT_WORKSPACE_GROUP_OPCODE => (
                ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
                ()
            ),
            ext_workspace_manager_v1::EVT_WORKSPACE_OPCODE => (
                ext_workspace_handle_v1::ExtWorkspaceHandleV1,
                ()
            ),
        ]
    );

    fn event(
        _: &mut Self,
        _: &ext_workspace_manager_v1::ExtWorkspaceManagerV1,
        _: ext_workspace_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
        []
    );

    fn event(
        etat: &mut Self,
        _: &ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
        evenement: ext_workspace_group_handle_v1::Event,
        _: &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let ext_workspace_group_handle_v1::Event::WorkspaceEnter { workspace } = evenement {
            etat.poignees_espaces.push(PoigneeEspace {
                poignee: workspace,
                nom: None,
            });
            let _ = poignee;
        }
    }
}

impl Dispatch<ext_workspace_handle_v1::ExtWorkspaceHandleV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_workspace_handle_v1::ExtWorkspaceHandleV1,
        evenement: ext_workspace_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            ext_workspace_handle_v1::Event::Name { name } => {
                if let Some(derniere) = etat.poignees_espaces.last_mut()
                    && derniere.nom.is_none()
                {
                    derniere.nom = Some(name.clone());
                }
                etat.espaces.entry(name).or_insert(false);
            }
            ext_workspace_handle_v1::Event::State {
                state: WEnum::Value(ext_workspace_handle_v1::State::Active),
            } => {
                // The state is a single integer: active or not.
                for actif in etat.espaces.values_mut() {
                    *actif = false;
                }
                if let Some((_, actif)) = etat.espaces.iter_mut().last() {
                    *actif = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        poignee: &zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        evenement: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_handle_v1::Event::Title { title } = evenement {
            match etat.etrangeres.iter_mut().find(|(vue, _)| vue == poignee) {
                Some((_, vue)) => *vue = title,
                None => etat.etrangeres.push((poignee.clone(), title)),
            }
        }
    }
}

impl Dispatch<zwlr_gamma_control_v1::ZwlrGammaControlV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_gamma_control_v1::ZwlrGammaControlV1,
        evenement: zwlr_gamma_control_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                etat.dits.push(Dit::GammaTaille(size));
            }
            zwlr_gamma_control_v1::Event::Failed => etat.dits.push(Dit::GammaEchec),
            _ => {}
        }
    }
}

impl Dispatch<zwlr_output_power_v1::ZwlrOutputPowerV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_output_power_v1::ZwlrOutputPowerV1,
        evenement: zwlr_output_power_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_output_power_v1::Event::Mode { mode } = evenement {
            let mode = match mode {
                WEnum::Value(mode) => mode,
                WEnum::Unknown(_) => return,
            };
            etat.dits.push(Dit::Veille(mode));
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        evenement: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = evenement
        {
            etat.serie_couche = Some(serial);
            etat.dits.push(Dit::CoucheConfigure {
                serie: serial,
                largeur: width,
                hauteur: height,
            });
        }
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &xdg_activation_token_v1::XdgActivationTokenV1,
        evenement: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = evenement {
            etat.dits.push(Dit::Jeton(token));
        }
    }
}

delegate_noop!(Etat: ignore wl_compositor::WlCompositor);

impl Dispatch<wl_seat::WlSeat, ()> for Etat {
    fn event(
        etat: &mut Self,
        siege: &wl_seat::WlSeat,
        evenement: wl_seat::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capacites),
        } = evenement
        {
            if capacites.contains(wl_seat::Capability::Keyboard) {
                etat.clavier_client = Some(siege.get_keyboard(poignee, ()));
            }
            if capacites.contains(wl_seat::Capability::Pointer) {
                etat.pointeur_client = Some(siege.get_pointer(poignee, ()));
            }
            if capacites.contains(wl_seat::Capability::Touch) {
                siege.get_touch(poignee, ());
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        etat.dits.push(Dit::Image);
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_pointer::WlPointer,
        evenement: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_pointer::Event::Enter { serial, .. } => {
                etat.serie_pointeur = Some(serial);
                etat.dits.push(Dit::PointeurEntre { serie: serial });
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                etat.dits.push(Dit::PointeurBouge {
                    x: surface_x,
                    y: surface_y,
                });
            }
            wl_pointer::Event::Leave { .. } => etat.dits.push(Dit::PointeurSorti),
            wl_pointer::Event::Button { serial, .. } => {
                etat.glisse.serie = serial;
                etat.dits.push(Dit::Clic);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_touch::WlTouch,
        evenement: wl_touch::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        etat.dits.push(match evenement {
            wl_touch::Event::Down {
                id: doigt, x, y, ..
            } => Dit::DoigtPose { doigt, x, y },
            wl_touch::Event::Motion {
                id: doigt, x, y, ..
            } => Dit::DoigtBouge { doigt, x, y },
            wl_touch::Event::Up { id, .. } => Dit::DoigtLeve(id),
            wl_touch::Event::Cancel => Dit::DoigtsAnnules,
            _ => return,
        });
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Etat {
    fn event(
        etat: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
            let _ = etat;
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, wl_surface::WlSurface> for Etat {
    fn event(
        etat: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        surface: &wl_surface::WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            xdg.ack_configure(serial);
            // Only the configure of the window being opened draws: the ones
            // of the older windows are answered, nothing more.
            if etat.fenetre_xdg.as_ref() != Some(xdg) {
                return;
            }
            etat.serie_fenetre = Some(serial);
            // The one image prepared at the opening goes up at once.
            if let Some(tampon) = etat.dessins.last() {
                surface.attach(Some(tampon), 0, 0);
                surface.commit();
            }
        }
    }
}

impl Dispatch<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
        evenement: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_pointer_gesture_pinch_v1::Event;
        let (echelle, fini) = match evenement {
            Event::Update { scale, .. } => (scale, false),
            Event::End { .. } => (0.0, true),
            _ => return,
        };
        etat.dits.push(Dit::Pincement { echelle, fini });
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        evenement: zwp_relative_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = evenement {
            etat.dits.push(Dit::Relatif { dx, dy });
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        evenement: zwp_locked_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_locked_pointer_v1::Event::Locked => {
                etat.dits.push(Dit::ContrainteActive);
            }
            zwp_locked_pointer_v1::Event::Unlocked => {
                etat.dits.push(Dit::ContrainteRetiree);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_confined_pointer_v1::ZwpConfinedPointerV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_confined_pointer_v1::ZwpConfinedPointerV1,
        evenement: zwp_confined_pointer_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_confined_pointer_v1::Event::Confined => {
                etat.dits.push(Dit::ContrainteActive);
            }
            zwp_confined_pointer_v1::Event::Unconfined => {
                etat.dits.push(Dit::ContrainteRetiree);
            }
            _ => {}
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wp_presentation_feedback::WpPresentationFeedback,
        evenement: wp_presentation_feedback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation_feedback::Event::Presented {
            tv_sec_hi,
            tv_sec_lo,
            tv_nsec,
            refresh,
            seq_hi,
            seq_lo,
            ..
        } = evenement
        {
            etat.dits.push(Dit::Presente {
                tv_sec: ((tv_sec_hi as u64) << 32) | tv_sec_lo as u64,
                tv_nsec,
                refresh,
                serie: ((seq_hi as u64) << 32) | seq_lo as u64,
            });
        }
    }
}

impl Dispatch<wp_drm_lease_device_v1::WpDrmLeaseDeviceV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        wp_drm_lease_device_v1::WpDrmLeaseDeviceV1,
        [
            wp_drm_lease_device_v1::EVT_CONNECTOR_OPCODE => (
                wp_drm_lease_connector_v1::WpDrmLeaseConnectorV1,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &wp_drm_lease_device_v1::WpDrmLeaseDeviceV1,
        evenement: wp_drm_lease_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wp_drm_lease_device_v1::Event::DrmFd { .. } => etat.dits.push(Dit::BailOuvert),
            wp_drm_lease_device_v1::Event::Connector { .. } => {
                etat.connecteurs += 1;
                etat.dits.push(Dit::BailConnecteur);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        evenement: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_keyboard::Event::Enter { serial, .. } => {
                etat.serie_clavier = Some(serial);
                etat.dits.push(Dit::ClavierEntree);
            }
            wl_keyboard::Event::Leave { .. } => etat.dits.push(Dit::ClavierSorti),
            wl_keyboard::Event::Key { .. } => etat.dits.push(Dit::ToucheRecue),
            _ => {}
        }
    }
}
delegate_noop!(Etat: ignore ext_idle_notifier_v1::ExtIdleNotifierV1);
delegate_noop!(Etat: ignore zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1);
delegate_noop!(Etat: ignore ext_session_lock_manager_v1::ExtSessionLockManagerV1);
delegate_noop!(Etat: ignore zwlr_data_control_manager_v1::ZwlrDataControlManagerV1);
delegate_noop!(Etat: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);
delegate_noop!(Etat: ignore zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1);
delegate_noop!(Etat: ignore zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1);
delegate_noop!(Etat: ignore zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1);
delegate_noop!(Etat: ignore zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1);
delegate_noop!(Etat: ignore zwlr_output_mode_v1::ZwlrOutputModeV1);
delegate_noop!(Etat: ignore zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1);
delegate_noop!(Etat: ignore ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1);
delegate_noop!(Etat: ignore ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(
    Etat: ignore ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1
);
delegate_noop!(
    Etat: ignore capture_entrees::hyprland_input_capture_manager_v1::HyprlandInputCaptureManagerV1
);
impl Dispatch<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        [
            zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (
                zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
                ()
            ),
        ]
    );

    fn event(
        _: &mut Self,
        _: &zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        _: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
/// The session of the capture of the inputs: what Hyprland's protocol
/// tells it (ENT-3). The positions arrive in the fixed of the protocol,
/// told the way Hyprland writes them — pixels/256 —, read as they come.
impl Dispatch<capture_entrees::hyprland_input_capture_v1::HyprlandInputCaptureV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &capture_entrees::hyprland_input_capture_v1::HyprlandInputCaptureV1,
        evenement: capture_entrees::hyprland_input_capture_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use capture_entrees::hyprland_input_capture_v1::Event as Capture;
        match evenement {
            Capture::EisFd { .. } => etat.dits.push(Dit::CaptureEis),
            Capture::Activated {
                activation_id,
                x,
                y,
                barrier_id,
            } => etat.dits.push(Dit::CaptureActivee {
                activation: activation_id,
                x,
                y,
                barriere: barrier_id,
            }),
            Capture::Deactivated { activation_id } => {
                etat.dits.push(Dit::CaptureRelachee {
                    activation: activation_id,
                });
            }
            Capture::Disabled => etat.dits.push(Dit::CaptureInterdite),
        }
    }
}

delegate_noop!(Etat: ignore zwp_tablet_manager_v2::ZwpTabletManagerV2);
delegate_noop!(Etat: ignore zwp_tablet_v2::ZwpTabletV2);
delegate_noop!(Etat: ignore zwp_tablet_pad_v2::ZwpTabletPadV2);

impl Dispatch<zwp_tablet_seat_v2::ZwpTabletSeatV2, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        zwp_tablet_seat_v2::ZwpTabletSeatV2,
        [
            zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (zwp_tablet_v2::ZwpTabletV2, ()),
            zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (zwp_tablet_tool_v2::ZwpTabletToolV2, ()),
            zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (zwp_tablet_pad_v2::ZwpTabletPadV2, ()),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &zwp_tablet_seat_v2::ZwpTabletSeatV2,
        evenement: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_tablet_seat_v2::Event::TabletAdded { .. } => etat.dits.push(Dit::TabletteAjoutee),
            zwp_tablet_seat_v2::Event::ToolAdded { .. } => etat.dits.push(Dit::StyloAjoute),
            _ => {}
        }
    }
}

impl Dispatch<zwp_tablet_tool_v2::ZwpTabletToolV2, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_tablet_tool_v2::ZwpTabletToolV2,
        evenement: zwp_tablet_tool_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event as Stylo;
        match evenement {
            // The positions of tablet-v2 are normalized against the
            // extents the tablet told (the whole view here, 1280x800).
            Stylo::Motion { x, y } => etat.dits.push(Dit::StyloBouge { x, y }),
            Stylo::Pressure { pressure } => etat.dits.push(Dit::StyloPression(pressure)),
            Stylo::Down { .. } => etat.dits.push(Dit::StyloAppuye),
            Stylo::ProximityOut => etat.dits.push(Dit::StyloSorti),
            _ => {}
        }
    }
}

delegate_noop!(Etat: ignore wl_output::WlOutput);
delegate_noop!(Etat: ignore wl_surface::WlSurface);
delegate_noop!(Etat: ignore zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1);
delegate_noop!(Etat: ignore zwlr_data_control_source_v1::ZwlrDataControlSourceV1);
delegate_noop!(Etat: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);
delegate_noop!(Etat: ignore zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1);
delegate_noop!(Etat: ignore xdg_activation_v1::XdgActivationV1);
delegate_noop!(Etat: ignore wl_shm::WlShm);
delegate_noop!(Etat: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Etat: ignore wl_buffer::WlBuffer);
delegate_noop!(Etat: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(Etat: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(Etat: ignore wp_presentation::WpPresentation);
delegate_noop!(Etat: ignore wp_fifo_manager_v1::WpFifoManagerV1);
delegate_noop!(Etat: ignore wp_fifo_v1::WpFifoV1);
delegate_noop!(Etat: ignore wp_tearing_control_manager_v1::WpTearingControlManagerV1);
delegate_noop!(Etat: ignore wp_tearing_control_v1::WpTearingControlV1);
delegate_noop!(Etat: ignore wp_commit_timing_manager_v1::WpCommitTimingManagerV1);
delegate_noop!(Etat: ignore wp_commit_timer_v1::WpCommitTimerV1);
delegate_noop!(Etat: ignore wp_alpha_modifier_v1::WpAlphaModifierV1);
delegate_noop!(Etat: ignore wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1);
delegate_noop!(Etat: ignore wp_pointer_warp_v1::WpPointerWarpV1);
delegate_noop!(Etat: ignore zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1);
delegate_noop!(Etat: ignore zwp_pointer_gestures_v1::ZwpPointerGesturesV1);
delegate_noop!(Etat: ignore zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(Etat: ignore wp_security_context_manager_v1::WpSecurityContextManagerV1);
delegate_noop!(Etat: ignore wp_security_context_v1::WpSecurityContextV1);
delegate_noop!(Etat: ignore wp_drm_lease_connector_v1::WpDrmLeaseConnectorV1);
delegate_noop!(Etat: ignore wp_drm_lease_request_v1::WpDrmLeaseRequestV1);
delegate_noop!(Etat: ignore wp_drm_lease_v1::WpDrmLeaseV1);

/// A layer-shell layer sits at the top of the screen and draws itself there.
#[test]
fn a_layer_sits_and_draws() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.layer(40, [255, 40, 40]);
    wait_for("la couche configurée", || {
        sujet.said(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 40, .. }))
    });
    // The red is seen at the top of the screen, and nothing below the bar.
    wait_for("la barre rouge posée", || {
        let image = banc.capture();
        image.pixel(10, 10) == [255, 40, 40]
    });
    let image = banc.capture();
    assert_ne!(
        image.pixel(10, 100),
        [255, 40, 40],
        "la couche couvre plus que sa place"
    );
}

/// The layers stand by level, whatever the order they came in: a background
/// never covers a *bottom* layer. Within a level, the latest is in front.
#[test]
fn layers_stand_by_level_then_by_age() {
    use zwlr_layer_shell_v1::Layer;
    const FOND: [u8; 3] = [40, 40, 255];
    const BAS: [u8; 3] = [255, 40, 40];
    const RECENTE: [u8; 3] = [40, 255, 40];
    let banc = Banc::with_config("1280x800", CONFIG);
    let ouvrir = |niveau, hauteur, teinte| {
        let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
        sujet.stacked_layer(niveau, hauteur, teinte);
        sujet
    };
    let montre = |y, teinte| banc.capture().pixel(10, y) == teinte;
    // The background comes first, the way a desktop lays its wallpaper.
    let _fond = ouvrir(Layer::Background, 300, FOND);
    wait_for("le fond", || montre(250, FOND));
    let _bas = ouvrir(Layer::Bottom, 200, BAS);
    wait_for("la couche basse devant le fond", || montre(150, BAS));
    // Another background, come last, still stays behind the bottom layer.
    let _second = ouvrir(Layer::Background, 400, FOND);
    wait_for("le second fond", || montre(350, FOND));
    assert!(montre(150, BAS), "un fond couvre la couche basse");
    // Same level: the latest is in front.
    let _recente = ouvrir(Layer::Bottom, 100, RECENTE);
    wait_for("la plus récente devant", || montre(50, RECENTE));
    assert!(montre(150, BAS), "la couche basse reste sous elle");
}

/// A layer stays on the view: the mouse finds it on every screen of the
/// plan, not only on the first one.
#[test]
fn a_layer_answers_the_mouse_on_every_screen() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let _a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.virtual_pointer();
    sujet.on_demand_layer(200, [40, 40, 255]);
    wait_for("la couche configurée", || {
        sujet.said(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 200, .. }))
    });
    let demande = kinesis_ipc::Demande::Ecran {
        colonne: 1,
        ligne: 0,
    };
    assert_eq!(banc.request(&demande), kinesis_ipc::Reponse::Fait);
    wait_for("l'écran voisin", || {
        let etat = banc.state();
        etat.ecran == (1, 0) && !etat.en_mouvement
    });
    sujet.move_pointer(640, 100);
    sujet.click(272, true);
    sujet.click(272, false);
    wait_for("le clavier à la couche", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
}

/// A layer with on-demand keyboard takes it at a click and keeps it: a
/// rearrangement does not take it back, a click on a window does.
#[test]
fn an_on_demand_layer_keeps_the_keyboard() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.virtual_pointer();
    // An interactive layer covers the top: a click on it gives it the
    // keyboard, as it would go to a panel opened over the windows.
    sujet.on_demand_layer(200, [40, 40, 255]);
    wait_for("la couche configurée", || {
        sujet.said(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 200, .. }))
    });
    sujet.move_pointer(640, 100);
    sujet.click(272, true);
    sujet.click(272, false);
    wait_for("le clavier à la couche", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // A rearrangement — an exclusive bar that pushes the windows away —
    // is not an activation: the keyboard stays with the layer.
    sujet.layer(40, [255, 40, 40]);
    wait_for("le réarrangement passé", || {
        let image = banc.capture();
        image.pixel(10, 220) == [255, 40, 40]
    });
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::ClavierSorti)),
        "le clavier a quitté la couche au réarrangement"
    );
    // A click on the window, below, is a deliberate activation: the
    // keyboard comes back to it.
    sujet.move_pointer(400, 400);
    sujet.click(272, true);
    sujet.click(272, false);
    wait_for("le clavier rendu au clic fenêtre", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierSorti))
    });
    drop(a);
}

/// The screen's power saving can be read, then pushed towards rest.
#[test]
fn screen_power_can_be_requested() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.screen_power(false);
    wait_for("l'écran éclairé", || {
        sujet
            .etat
            .dits
            .contains(&Dit::Veille(zwlr_output_power_v1::Mode::On))
    });
    sujet.screen_power(true);
    wait_for("l'écran mis au repos", || {
        sujet
            .etat
            .dits
            .contains(&Dit::Veille(zwlr_output_power_v1::Mode::Off))
    });
}

/// The wlr foreign list shows the windows and carries their orders.
#[test]
fn the_wlr_toplevel_list_holds_up() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_wlr_toplevels();
    wait_for("les deux fenêtres vues", || {
        sujet
            .etat
            .etrangeres
            .iter()
            .map(|(_, vue)| vue.as_str())
            .eq(["a", "b"])
            || sujet
                .etat
                .etrangeres
                .iter()
                .map(|(_, vue)| vue.as_str())
                .eq(["b", "a"])
    });
    // The keyboard goes to a, at the protocol's request.
    sujet.activate_toplevel("a");
    wait_for("a active par la liste", || {
        banc.active().as_deref() == Some("a")
    });
    // b closes, at the protocol's request.
    sujet.close_toplevel("b");
    wait_for("b fermée par la liste", || {
        banc.state().fenetres.iter().all(|f| f.application != "b")
    });
    drop((a, b));
}

/// The virtual screens are seen as ext-workspace workspaces, and the
/// activation goes through.
#[test]
fn workspaces_are_seen_and_activate() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_workspaces();
    wait_for("l'espace 1 vu", || {
        sujet.roundtrip();
        sujet.etat.espaces.contains_key("1")
    });
    // The 1 is active at the start. A second screen is born when we visit
    // it.
    banc.request(&kinesis_ipc::Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    wait_for("l'espace 2 vu", || {
        sujet.roundtrip();
        sujet.etat.espaces.contains_key("2")
    });
    sujet.activate_workspace("1");
    wait_for("l'espace 1 réactivé", || {
        banc.active().as_deref() == Some("a")
    });
    drop(a);
}

/// wlr output management announces the head and passes the configurations.
#[test]
fn output_management_announces_and_passes() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_output_manager();
    wait_for("la tête annoncée", || {
        sujet.said(&|dit| matches!(dit, Dit::EcranNomme(_)))
    });
    sujet.test_configuration();
    wait_for("la configuration passée", || {
        sujet.said(&|dit| matches!(dit, Dit::ConfigurationEcran(true)))
    });
}

// — PRO-3 : les protocoles restants. —

/// The presentation feedback of one surface, as (seconds, nanoseconds,
/// refresh in nanoseconds, count of the frame).
fn presentes(sujet: &Sujet) -> Vec<(u64, u32, u32, u64)> {
    sujet
        .etat
        .dits
        .iter()
        .filter_map(|dit| match dit {
            Dit::Presente {
                tv_sec,
                tv_nsec,
                refresh,
                serie,
            } => Some((*tv_sec, *tv_nsec, *refresh, *serie)),
            _ => None,
        })
        .collect()
}

/// A frame of this client reaches the screen: the presentation feedback says
/// when — the monotonic clock —, at which rhythm, and which count, and each
/// new frame says more.
#[test]
fn the_frames_are_presented() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.open_layer(40);
    let surface = sujet.etat.surface_couche.as_ref().unwrap().clone();
    // One frame: its feedback answers.
    sujet.ask_presentation(&surface);
    sujet.draw_layer([255, 40, 40], None);
    wait_for("la première image présentée", || {
        sujet.roundtrip();
        !presentes(&sujet).is_empty()
    });
    let (premiere_sec, premiere_nsec, refresh, premiere_serie) = presentes(&sujet)[0];
    // The rhythm is the one of the screen: sixty images a second, told in
    // nanoseconds — 16 666 666 and a third, rounded down.
    assert!(
        refresh.abs_diff(16_666_666) <= 10,
        "rythme annoncé {refresh} au lieu de celui d'un écran à 60 Hz"
    );
    // A second frame: the clock moves forward, the count climbs.
    sujet.ask_presentation(&surface);
    sujet.draw_layer([40, 40, 255], None);
    wait_for("la seconde image présentée", || {
        sujet.roundtrip();
        presentes(&sujet).len() >= 2
    });
    let (seconde_sec, seconde_nsec, _, seconde_serie) = presentes(&sujet)[1];
    assert!(
        (seconde_sec, seconde_nsec) > (premiere_sec, premiere_nsec),
        "l'heure de la seconde image ne suit pas la première"
    );
    assert!(
        seconde_serie > premiere_serie,
        "le compte des images n'a pas monté"
    );
}

/// A program that draws its own title bar has its window carried by the
/// button held in it — a pinned one too, and never without a button.
#[test]
fn a_program_has_its_window_carried() {
    for epinglee in [false, true] {
        let regle = format!(
            "{CONFIG}\nhl.window_rule({{ match = {{ class = \"essai\" }}, float = true, pin = {epinglee} }})"
        );
        let banc = Banc::with_config("1280x800", &regle);
        let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
        sujet.window("essai", 400, 300, [40, 40, 255]);
        sujet.virtual_pointer();
        sujet.move_pointer(640, 400);
        wait_for("le pointeur entré", || {
            sujet.roundtrip();
            sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
        });
        let [x, y, ..] = banc.place("essai");
        // Asked without a button: nothing holds it.
        sujet.carry_window();
        sujet.move_pointer(660, 420);
        sujet.move_pointer(640, 400);
        assert_eq!(banc.place("essai")[..2], [x, y]);
        sujet.click(272, true);
        wait_for("le bouton reçu", || {
            sujet.roundtrip();
            sujet.said(&|dit| matches!(dit, Dit::Clic))
        });
        sujet.carry_window();
        sujet.move_pointer(690, 370);
        sujet.move_pointer(740, 340);
        wait_for("la fenêtre portée", || {
            banc.place("essai")[..2] == [x + 100, y - 60]
        });
        sujet.click(272, false);
        sujet.move_pointer(600, 500);
        sujet.roundtrip();
        assert_eq!(banc.place("essai")[..2], [x + 100, y - 60], "lâchée");
    }
}

/// A program that draws its own frame has its window resized by it
/// (`xdg_toplevel.resize`): the edge it names, one way only.
#[test]
fn a_program_has_its_window_resized() {
    let regle =
        format!("{CONFIG}\nhl.window_rule({{ match = {{ class = \"essai\" }}, float = true }})");
    let banc = Banc::with_config("1280x800", &regle);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    sujet.virtual_pointer();
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let [x, y, l, h] = banc.place("essai");
    sujet.click(272, true);
    wait_for("le bouton reçu", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Clic))
    });
    sujet.pull_window();
    sujet.move_pointer(690, 450);
    wait_for("la fenêtre élargie", || {
        banc.place("essai") == [x, y, l + 50, h]
    });
    sujet.click(272, false);
    sujet.move_pointer(600, 500);
    sujet.roundtrip();
    assert_eq!(banc.place("essai"), [x, y, l + 50, h], "lâchée");
}

/// A move of the virtual mouse reads as a relative motion on the window it
/// crosses: the deltas follow the true path, one move, one delta.
#[test]
fn the_relative_moves_are_told() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    sujet.virtual_pointer();
    sujet.relative_pointer();
    // The first move only enters the window: no place of before, no delta.
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    // Two moves: the deltas tell the difference with the place of before.
    sujet.etat.dits.clear();
    sujet.move_pointer(690, 420);
    wait_for("le premier delta", || {
        sujet.roundtrip();
        sujet.said(&|dit| {
            matches!(dit, Dit::Relatif { dx, dy } if (dx - 50.0).abs() < 0.5 && (dy - 20.0).abs() < 0.5)
        })
    });
    sujet.etat.dits.clear();
    sujet.move_pointer(790, 520);
    wait_for("le second delta", || {
        sujet.roundtrip();
        sujet.said(&|dit| {
            matches!(dit, Dit::Relatif { dx, dy } if (dx - 100.0).abs() < 0.5 && (dy - 100.0).abs() < 0.5)
        })
    });
}

/// A game holds the mouse and looks around: the moves keep coming well past
/// the width of the screen, and the mouse is found where it was held.
#[test]
fn a_held_mouse_turns_without_end() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    sujet.virtual_pointer();
    sujet.relative_pointer();
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let surface = sujet.etat.fenetre.as_ref().unwrap().clone();
    sujet.lock_pointer(&surface, zwp_pointer_constraints_v1::Lifetime::Persistent);
    wait_for("le verrou actif", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ContrainteActive))
    });
    sujet.etat.dits.clear();
    let pousse = |dx, dy| {
        let demande = kinesis_ipc::Demande::Pousser { dx, dy };
        assert_eq!(banc.request(&demande), kinesis_ipc::Reponse::Fait);
    };
    for _ in 0..50 {
        pousse(100.0, -30.0);
    }
    let tourne = |sujet: &Sujet| {
        let dits = sujet.etat.dits.iter();
        dits.fold((0.0, 0.0), |(x, y), dit| match dit {
            Dit::Relatif { dx, dy } => (x + dx, y + dy),
            _ => (x, y),
        })
    };
    wait_for("cinquante mouvements", || {
        sujet.roundtrip();
        tourne(&sujet) == (5000.0, -1500.0)
    });
    // Let go, the mouse is still over the window: one step moves it by one.
    sujet.release_constraint();
    sujet.etat.dits.clear();
    pousse(5.0, 5.0);
    wait_for("le mouvement libre", || {
        sujet.roundtrip();
        tourne(&sujet) == (5.0, 5.0)
    });
    assert!(!sujet.said(&|dit| matches!(dit, Dit::PointeurSorti)));
}

/// A client asks the cursor to jump inside its own window: it jumps, and
/// the client sees itself. A wish outside the surface is dropped.
#[test]
fn the_pointer_warps_on_demand() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    let surface = sujet.etat.fenetre.as_ref().unwrap().clone();
    sujet.virtual_pointer();
    // The pointer must rest on the asking surface first.
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let serie = sujet.etat.serie_pointeur.expect("pas de série d'entrée");
    sujet.warp_pointer(&surface, 10, 20, serie);
    wait_for("le pointeur déplacé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurBouge { x, y } if *x == 10.0 && *y == 20.0))
    });
    // A wish outside the surface is refused: no move follows it, and the
    // compositor holds — the client asked nonsense, not a crash.
    sujet.etat.dits.clear();
    sujet.warp_pointer(&surface, 5_000, 20, serie);
    std::thread::sleep(Duration::from_millis(300));
    sujet.roundtrip();
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::PointeurBouge { x, .. } if *x > 400.0)),
        "le pointeur est sorti de la fenêtre à la demande"
    );
    assert!(
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat
        )
        .is_ok(),
        "le compositeur n'a pas tenu le refus du warp"
    );
}

/// The same jump on another screen of the plan, where the view no longer
/// starts at zero; and a lock asked there wakes at once.
#[test]
fn the_pointer_warps_and_locks_on_the_second_screen() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let demande = kinesis_ipc::Demande::Ecran {
        colonne: 1,
        ligne: 0,
    };
    assert_eq!(banc.request(&demande), kinesis_ipc::Reponse::Fait);
    wait_for("l'écran voisin", || {
        let etat = banc.state();
        etat.ecran == (1, 0) && !etat.en_mouvement
    });
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    let surface = sujet.etat.fenetre.as_ref().unwrap().clone();
    sujet.virtual_pointer();
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let serie = sujet.etat.serie_pointeur.expect("pas de série d'entrée");
    sujet.warp_pointer(&surface, 10, 20, serie);
    wait_for("le pointeur déplacé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurBouge { x, y } if *x == 10.0 && *y == 20.0))
    });
    sujet.lock_pointer(&surface, zwp_pointer_constraints_v1::Lifetime::Persistent);
    wait_for("le verrou actif", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ContrainteActive))
    });
}

/// The fifo holds the updates in line: a second update that asks to wait
/// for the barrier of the first only shows once the first was presented —
/// and a client that waits for nothing is not left hanging.
#[test]
fn the_fifo_orders_the_updates() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.open_layer(60);
    let surface = sujet.etat.surface_couche.as_ref().unwrap().clone();
    let fifo = sujet.fifo_of(&surface);
    // First update: it carries the barrier.
    sujet.draw_layer([255, 40, 40], Some((&fifo, Fifo::Poser)));
    wait_for("la première teinte posée", || {
        banc.capture().pixel(10, 10) == [255, 40, 40]
    });
    // Second update: it waits for the barrier — already answered, since the
    // first was presented. It shows in its turn.
    sujet.draw_layer([40, 40, 255], Some((&fifo, Fifo::Attendre)));
    wait_for("la seconde teinte passée", || {
        banc.capture().pixel(10, 10) == [40, 40, 255]
    });
    // A client that waits for a barrier nobody set: the commit goes
    // through, nothing hangs.
    let mut patient = Sujet::open(&banc.dossier.join("wayland-1"));
    patient.open_layer_bas(1);
    let couche_patient = patient.etat.surface_couche.as_ref().unwrap().clone();
    let fifo_patient = patient.fifo_of(&couche_patient);
    patient.draw_layer([90, 200, 90], Some((&fifo_patient, Fifo::Attendre)));
    wait_for("l'attente passée sans barrière", || {
        banc.capture().pixel(10, 799) == [90, 200, 90]
    });
    drop(patient);
    // A second fifo on the same surface is a protocol error: the compositor
    // kills the faulty client, and stands.
    let mut fautif = Sujet::open(&banc.dossier.join("wayland-1"));
    let surface_fautif = fautif.etat.surface.clone();
    fautif.fifo_of(&surface_fautif);
    {
        let Sujet { file, etat } = &mut fautif;
        let manager: wp_fifo_manager_v1::WpFifoManagerV1 = etat.bind_global(1..=1);
        manager.get_fifo(&etat.surface, &etat.poignee, ());
        let resultat = file.roundtrip(etat);
        assert!(resultat.is_err(), "le second fifo n'a pas été refusé");
    }
    drop(fautif);
    wait_for("le compositeur tient", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The wish of tearing (`wp_tearing_control_v1`, AFF-5): the client lays
/// it on its surface, and it is taken; a second controller on the same
/// surface is a protocol error, the compositor stands.
#[test]
fn the_tearing_wish_is_taken_and_the_double_refused() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    {
        let Sujet { file, etat } = &mut sujet;
        let manager: wp_tearing_control_manager_v1::WpTearingControlManagerV1 =
            etat.bind_global(1..=1);
        let controle = manager.get_tearing_control(&etat.surface, &etat.poignee, ());
        controle.set_presentation_hint(wp_tearing_control_v1::PresentationHint::Async);
        file.roundtrip(etat).unwrap();
    }
    // A second controller on the same surface is a protocol error: the
    // compositor kills the faulty client, and stands.
    let mut fautif = Sujet::open(&banc.dossier.join("wayland-1"));
    {
        let Sujet { file, etat } = &mut fautif;
        let manager: wp_tearing_control_manager_v1::WpTearingControlManagerV1 =
            etat.bind_global(1..=1);
        manager.get_tearing_control(&etat.surface, &etat.poignee, ());
        manager.get_tearing_control(&etat.surface, &etat.poignee, ());
        let resultat = file.roundtrip(etat);
        assert!(resultat.is_err(), "le second contrôleur n'a pas été refusé");
    }
    drop(fautif);
    wait_for("le compositeur tient", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
    // The first client still speaks, its wish intact.
    sujet.roundtrip();
}

/// A commit that asks for an hour is presented at that hour, and not
/// before: the held update shows once the clock passed, and its feedback
/// says an hour at or after the one asked.
///
/// The protocol version served here (v1) carries no `commit_timing_state`
/// event — it exists in no published version: the contract of v1 is the
/// hold itself, and that is what is judged.
#[test]
fn the_commit_waits_for_its_timestamp() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.open_layer(40);
    let surface = sujet.etat.surface_couche.as_ref().unwrap().clone();
    sujet.draw_layer([255, 40, 40], None);
    wait_for("la teinte de départ posée", || {
        banc.capture().pixel(10, 10) == [255, 40, 40]
    });
    // The hour asked: four hundred milliseconds from now, on the monotonic
    // clock — the one the compositor presents with.
    let minuteur = sujet.timer_of(&surface);
    let maintenant = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let cible_brute = maintenant.tv_nsec as u64 + 400_000_000;
    let cible_sec = maintenant.tv_sec as u64 + cible_brute / 1_000_000_000;
    let cible_nsec = (cible_brute % 1_000_000_000) as u32;
    minuteur.set_timestamp(
        (cible_sec >> 32) as u32,
        (cible_sec & 0xffff_ffff) as u32,
        cible_nsec,
    );
    sujet.ask_presentation(&surface);
    sujet.draw_layer([40, 200, 40], None);
    // Not yet: the old tint still holds the screen.
    std::thread::sleep(Duration::from_millis(150));
    sujet.roundtrip();
    assert!(
        banc.capture().pixel(10, 10) == [255, 40, 40],
        "l'attente de l'heure n'a pas tenu"
    );
    // Then it comes, at or after the hour asked.
    wait_for("l'heure passée et l'image venue", || {
        sujet.roundtrip();
        presentes(&sujet)
            .iter()
            .any(|(sec, nsec, _, _)| (*sec, *nsec) >= (cible_sec, cible_nsec))
    });
    wait_for("la teinte de l'heure posée", || {
        banc.capture().pixel(10, 10) == [40, 200, 40]
    });
    // A client that sets two timestamps for one commit is a protocol error:
    // the compositor kills it, and stands.
    let mut fautif = Sujet::open(&banc.dossier.join("wayland-1"));
    fautif.open_layer(1);
    let couche_fautif = fautif.etat.surface_couche.as_ref().unwrap().clone();
    let minuteur_fautif = fautif.timer_of(&couche_fautif);
    minuteur_fautif.set_timestamp(0, 1, 0);
    minuteur_fautif.set_timestamp(0, 2, 0);
    let resultat = fautif.file.roundtrip(&mut fautif.etat);
    assert!(resultat.is_err(), "le double horodatage n'a pas été refusé");
    drop(fautif);
    wait_for("le compositeur tient", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The alpha multiplier dims a window to the asked share: over a known red,
/// a half-opaque blue reads as half of each — the pixel says so.
#[test]
fn the_alpha_multiplier_shows_through() {
    let banc = Banc::with_config("1280x800", CONFIG);
    // Two clients, one window each: the same floating box, the second on
    // top of the first.
    let mut rouge = Sujet::open(&banc.dossier.join("wayland-1"));
    rouge.window("dessous", 400, 300, [255, 0, 0]);
    let mut bleu = Sujet::open(&banc.dossier.join("wayland-1"));
    bleu.window("dessus", 400, 300, [0, 0, 255]);
    wait_for("le bleu posé sur le rouge", || {
        banc.capture().pixel(640, 400) == [0, 0, 255]
    });
    let surface = bleu.etat.fenetre.as_ref().unwrap().clone();
    // Half of everything: blue at half over red at full.
    bleu.set_alpha(&surface, u32::MAX / 2);
    bleu.redraw_window(400, 300, [0, 0, 255]);
    wait_for("la moitié d'opacité", || {
        let pixel = banc.capture().pixel(640, 400);
        pixel[0].abs_diff(128) <= 4 && pixel[1] <= 4 && pixel[2].abs_diff(128) <= 4
    });
}

/// The user takes the mouse back from the program that holds it (QUO-11): a
/// shortcut lifts a lock or a confinement, the program is told, and nothing
/// it asks gives it the mouse again before a click in its window.
#[test]
fn a_shortcut_frees_the_held_mouse() {
    let config =
        format!("{CONFIG}\nkinesis.bind(\"ALT + Escape\", kinesis.dsp.release_pointer())\n");
    let banc = Banc::with_config("1280x800", &config);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    let surface = sujet.etat.fenetre.as_ref().unwrap().clone();
    sujet.virtual_pointer();
    let hears = |sujet: &mut Sujet, quoi: &str, dit: &dyn Fn(&Dit) -> bool| {
        wait_for(quoi, || {
            sujet.roundtrip();
            sujet.said(dit)
        });
    };
    let vie = zwp_pointer_constraints_v1::Lifetime::Persistent;
    for verrou in [true, false] {
        sujet.move_pointer(640, 400);
        hears(&mut sujet, "le pointeur entré", &|d| {
            matches!(d, Dit::PointeurEntre { .. })
        });
        if verrou {
            sujet.lock_pointer(&surface, vie);
        } else {
            sujet.confine_pointer(&surface, vie);
        }
        hears(&mut sujet, "la souris tenue", &|d| {
            *d == Dit::ContrainteActive
        });
        sujet.etat.dits.clear();
        banc.alt(&[1]);
        hears(&mut sujet, "le programme prévenu", &|d| {
            *d == Dit::ContrainteRetiree
        });
        // Free, it leaves; and comes back without being taken.
        sujet.move_pointer(30, 760);
        hears(&mut sujet, "la souris sortie", &|d| {
            *d == Dit::PointeurSorti
        });
        sujet.move_pointer(640, 400);
        sujet.move_pointer(650, 410);
        std::thread::sleep(Duration::from_millis(200));
        sujet.roundtrip();
        assert!(
            !sujet.said(&|d| *d == Dit::ContrainteActive),
            "reprise sans clic"
        );
        // Asking anew does not help the program either.
        sujet.release_constraint();
        if verrou {
            sujet.lock_pointer(&surface, vie);
        } else {
            sujet.confine_pointer(&surface, vie);
        }
        std::thread::sleep(Duration::from_millis(200));
        sujet.roundtrip();
        assert!(
            !sujet.said(&|d| *d == Dit::ContrainteActive),
            "reprise sur demande"
        );
        sujet.click(0x110, true);
        sujet.click(0x110, false);
        hears(&mut sujet, "la souris rendue", &|d| {
            *d == Dit::ContrainteActive
        });
        sujet.etat.dits.clear();
        sujet.move_pointer(30, 760);
        std::thread::sleep(Duration::from_millis(200));
        sujet.roundtrip();
        assert!(
            !sujet.said(&|d| *d == Dit::PointeurSorti),
            "elle n'est plus tenue"
        );
        sujet.release_constraint();
        sujet.move_pointer(30, 760);
        hears(&mut sujet, "la souris sortie", &|d| {
            *d == Dit::PointeurSorti
        });
        sujet.etat.dits.clear();
    }
}

/// A confinement holds the pointer inside its window: the mouse asks for
/// far away, the pointer stays and the window never loses it; the destroy
/// of the constraint hands the pointer back. A second constraint on the
/// same surface is a protocol error, and the compositor stands.
#[test]
fn the_pointer_stays_in_the_confinement() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    let surface = sujet.etat.fenetre.as_ref().unwrap().clone();
    sujet.virtual_pointer();
    sujet.move_pointer(640, 400);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    sujet.confine_pointer(&surface, zwp_pointer_constraints_v1::Lifetime::Persistent);
    wait_for("le confinement actif", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ContrainteActive))
    });
    // The mouse asks for the corners of the screen: the pointer does not
    // follow, the window keeps it.
    sujet.etat.dits.clear();
    sujet.move_pointer(30, 760);
    std::thread::sleep(Duration::from_millis(300));
    sujet.roundtrip();
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::PointeurSorti)),
        "le pointeur a quitté la fenêtre malgré le confinement"
    );
    // A lock freezes the pointer on the spot, until it is destroyed. The
    // destroy says nothing to the client — the object is gone by its own
    // hand — but the pointer follows the mouse again, and the leave says so.
    sujet.release_constraint();
    sujet.lock_pointer(&surface, zwp_pointer_constraints_v1::Lifetime::Persistent);
    wait_for("le verrou actif", || {
        sujet.roundtrip();
        // The lock wakes at once: the pointer rests inside already.
        sujet.said(&|dit| matches!(dit, Dit::ContrainteActive))
    });
    sujet.etat.dits.clear();
    sujet.move_pointer(30, 760);
    std::thread::sleep(Duration::from_millis(300));
    sujet.roundtrip();
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::PointeurSorti)),
        "le pointeur a quitté la fenêtre malgré le verrou"
    );
    sujet.release_constraint();
    // Free again: this time the leave comes.
    sujet.move_pointer(30, 760);
    wait_for("le pointeur rendu à la souris", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurSorti))
    });
    // Misuse: a second constraint on the same surface is refused by the
    // protocol — the client dies, the compositor holds.
    let mut fautif = Sujet::open(&banc.dossier.join("wayland-1"));
    fautif.window("fautif", 400, 300, [200, 40, 40]);
    {
        let Sujet { file, etat } = &mut fautif;
        let manager: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1 = etat.bind_global(1..=1);
        let surface = etat.fenetre.as_ref().unwrap().clone();
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège");
        manager.confine_pointer(
            &surface,
            pointeur,
            None,
            zwp_pointer_constraints_v1::Lifetime::Persistent,
            &etat.poignee,
            (),
        );
        file.roundtrip(etat).unwrap();
        let pointeur = etat
            .pointeur_client
            .as_ref()
            .expect("pas de pointeur du siège");
        manager.confine_pointer(
            &surface,
            pointeur,
            None,
            zwp_pointer_constraints_v1::Lifetime::Persistent,
            &etat.poignee,
            (),
        );
        let resultat = file.roundtrip(etat);
        assert!(
            resultat.is_err(),
            "la double contrainte n'a pas été refusée"
        );
    }
    drop(fautif);
    wait_for("le compositeur tient", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The clients that come through a security context arrive with their
/// identity, and never see the manager itself — so no client may lend
/// listeners on and on. The ordinary clients stay welcome: Kinesis reads
/// the context, it is not a door.
#[test]
fn the_sandboxed_clients_come_with_their_context() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let chemin = banc.dossier.join("contexte.sock");
    sujet.lend_context(&chemin, "essai-sable", "fenetre-essai");
    // A client connects through the lent listener: it is accepted, and it
    // works.
    let flux = UnixStream::connect(&chemin).expect("connexion par le contexte");
    let mut invite = Sujet::de_flux(flux);
    assert!(
        !invite.has_global("wp_security_context_manager_v1"),
        "le gestionnaire des contextes est visible d'un client de contexte"
    );
    invite
        .etat
        .compositeur
        .create_surface(&invite.etat.poignee, ())
        .commit();
    invite.roundtrip();
    // The lender stands, and the compositor too.
    sujet.roundtrip();
    assert!(
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat
        )
        .is_ok(),
        "le compositeur n'a pas tenu le client de contexte"
    );
}

/// The permissions (SEC-2): with the capture and the virtual doors refused
/// in the settings, a non-authorized client is answered and the journal
/// names it. The hidden managers do not exist for it; the wlr screencopy,
/// in the open, says why at the bind; the capture of the inputs, served
/// since ENT-3, closes its door the same way as the others. Each death of
/// refusal is clean — the compositor carries on — and journaled with the
/// pid of who asked.
#[test]
fn the_permissions_refuse_and_tell_it() {
    let config = format!(
        "{CONFIG}\nkinesis.config({{ permissions = {{ capture = \"deny\", \
         virtual_keyboard = \"deny\", virtual_pointer = \"deny\", \
         input_capture = \"deny\" }} }})"
    );
    let banc = Banc::with_config("1280x800", &config);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    // The doors are shut: what the settings refuse is not advertised at
    // all — for this client, these protocols do not exist.
    assert!(
        !sujet.has_global("zwp_virtual_keyboard_manager_v1"),
        "le clavier virtuel est visible d'un client refusé"
    );
    assert!(
        !sujet.has_global("zwlr_virtual_pointer_manager_v1"),
        "le pointeur virtuel est visible d'un client refusé"
    );
    assert!(
        !sujet.has_global("ext_image_copy_capture_manager_v1"),
        "la copie d'image est visible d'un client refusé"
    );
    assert!(
        !sujet.has_global("ext_output_image_capture_source_manager_v1"),
        "la source d'écran de la capture est visible d'un client refusé"
    );
    assert!(
        !sujet.has_global("ext_foreign_toplevel_image_capture_source_manager_v1"),
        "la source de fenêtre de la capture est visible d'un client refusé"
    );
    assert!(
        !sujet.has_global("hyprland_input_capture_manager_v1")
            && sujet.has_global("zwlr_screencopy_manager_v1"),
        "le wlr screencopy doit rester en vue, et la capture d'entrées absente"
    );
    // The compositor's own protocols are untouched by the refusals.
    assert!(sujet.has_global("wl_compositor"));

    // The screencopy manager answers the bind of the refused client by a
    // protocol error: it dies cleanly, the compositor carries on (QUA-3).
    {
        let Sujet { file, etat } = &mut sujet;
        let _: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 = etat.bind_global(1..=3);
        assert!(
            file.roundtrip(etat).is_err(),
            "le refus de la capture n'a pas été dit au client"
        );
    }
    drop(sujet);
    wait_for("le compositeur tient après le refus de la capture", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
    // The journal says the refusal: who (the pid — this client is the test
    // process), which protocol, why.
    wait_for("le refus de la capture au journal", || {
        banc.journal()
            .contains("la capture d'écran est refusée à ce client")
    });
    let journal = banc.journal();
    assert!(
        journal.contains(&format!("pid={}", std::process::id())),
        "le pid du client refusé manque au journal :\n{journal}"
    );
    assert!(
        journal.contains("zwlr_screencopy_manager_v1"),
        "le protocole du refus manque au journal :\n{journal}"
    );

    // A client that forces the bind of a hidden global dies of the protocol
    // error any unknown global brings — and the journal qualifies the door
    // it tried to force (SEC-2).
    let mut forceur = Sujet::open(&banc.dossier.join("wayland-1"));
    let _: zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 = forceur.force_global();
    {
        let Sujet { file, etat } = &mut forceur;
        assert!(
            file.roundtrip(etat).is_err(),
            "la liaison forcée du clavier virtuel n'a pas été refusée"
        );
    }
    drop(forceur);
    wait_for("le refus du clavier forcé au journal", || {
        banc.journal()
            .contains("le clavier virtuel refusé à ce client")
    });

    // The ext family hides behind the same door: forcing the copy manager
    // dies the same way, named in the journal.
    let mut capteur = Sujet::open(&banc.dossier.join("wayland-1"));
    let _: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1 = capteur.force_global();
    {
        let Sujet { file, etat } = &mut capteur;
        assert!(
            file.roundtrip(etat).is_err(),
            "la liaison forcée de la copie d'image n'a pas été refusée"
        );
    }
    drop(capteur);
    wait_for("le refus de la copie forcée au journal", || {
        banc.journal()
            .contains("la capture d'image (ext) refusée à ce client")
    });

    // The capture of the inputs is behind its door too (ENT-3): forcing it
    // dies the same way, and the journal names the door.
    let mut capteur_entrees = Sujet::open(&banc.dossier.join("wayland-1"));
    let _: capture_entrees::hyprland_input_capture_manager_v1::HyprlandInputCaptureManagerV1 =
        capteur_entrees.force_global();
    {
        let Sujet { file, etat } = &mut capteur_entrees;
        assert!(
            file.roundtrip(etat).is_err(),
            "la liaison de la capture d'entrées n'a pas été refusée"
        );
    }
    drop(capteur_entrees);
    wait_for("le refus de la capture d'entrées au journal", || {
        banc.journal()
            .contains("la capture d'entrées refusée à ce client")
    });
    wait_for("le compositeur tient à la fin", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The DRM lease device speaks of a card when there is one, and lends
/// nothing: no connector is offered, and a lease request is refused. A
/// client that asks the impossible is answered — the compositor holds.
#[test]
fn the_lease_refuses_cleanly() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    if !sujet.listen_lease() {
        // No card to speak of on this machine: the absence is the answer,
        // and the compositor stands.
        eprintln!("drm-lease non essayé : aucune carte à nommer ici");
        assert!(
            kinesis_ipc::request(
                &banc.dossier.join("kinesis-wayland-1.sock"),
                &kinesis_ipc::Demande::Etat
            )
            .is_ok()
        );
        return;
    }
    wait_for("la carte annoncée", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::BailOuvert))
    });
    // The `done` of the device follows the connectors it offers: with none,
    // nothing more comes.
    std::thread::sleep(Duration::from_millis(100));
    sujet.roundtrip();
    assert_eq!(
        sujet.etat.connecteurs, 0,
        "un connecteur a été offert à la location alors que rien n'est louable"
    );
    // An empty lease request: the protocol refuses it on the spot.
    sujet.request_lease();
    let resultat = sujet.file.roundtrip(&mut sujet.etat);
    assert!(
        resultat.is_err(),
        "la demande de bail vide n'a pas été refusée"
    );
    drop(sujet);
    wait_for("le compositeur tient", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The event socket of Kinesis, at the place of its instance: the portals
/// read their custom events there (ENT-3).
fn event_socket(banc: &Banc) -> std::path::PathBuf {
    let mut instances = std::fs::read_dir(banc.dossier.join("hypr"))
        .unwrap()
        .flatten();
    let instance = instances
        .find(|instance| {
            instance
                .file_name()
                .to_string_lossy()
                .starts_with("kinesis")
        })
        .expect("instance de Kinesis au banc");
    instance.path().join(".socket2.sock")
}

/// The global shortcuts (ENT-3), the way the portals of hyprdesk use them:
/// the binds of the GlobalShortcuts portal — the press told with
/// `release = true`, the payload `hyprdesk-gs:p:<app>:<id>`, the plain
/// one for the `r:` — must leave on the event socket, one line
/// `custom>>…`, when the keys are played, like a real user's would be.
#[test]
fn the_global_shortcuts_leave_on_the_event_socket() {
    let config = format!(
        "{CONFIG}\n\
         hl.bind(\"ALT + E\", hl.dsp.event(\"hyprdesk-gs:p:programme%3Abrave:lecture\"), \
         {{ release = true, submap_universal = true, description = \"essai : lecture\" }})\n\
         hl.bind(\"ALT + F\", hl.dsp.event(\"hyprdesk-gs:r:programme%3Abrave:lecture\"))"
    );
    let banc = Banc::with_config("1280x800", &config);
    let chemin = event_socket(&banc);
    // The listener arrives first: an event of before is told again to
    // nobody.
    let ecoute = UnixStream::connect(&chemin).expect("socket des événements");
    ecoute
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    // ALT + E held and released: the bind with `release = true` tells the
    // appui in its turn. ALT + F pressed: the plain bind answers at once.
    banc.request(&kinesis_ipc::Demande::Touches(vec![56, 18]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![18, 56]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![56, 33]));
    std::thread::sleep(Duration::from_millis(300));
    let mut dits = String::new();
    let mut lecteur = std::io::BufReader::new(ecoute);
    let _ = std::io::Read::read_to_string(&mut lecteur, &mut dits);
    assert!(
        dits.contains("custom>>hyprdesk-gs:p:programme%3Abrave:lecture"),
        "l'appui du raccourci global n'a pas quitté : {dits:?}"
    );
    assert!(
        dits.contains("custom>>hyprdesk-gs:r:programme%3Abrave:lecture"),
        "le relâchement du raccourci global n'a pas quitté : {dits:?}"
    );
    assert!(
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat
        )
        .is_ok()
    );
}

/// The capture of the inputs (ENT-3), the portal path: the session is born
/// with its EIS descriptor, the barriers are judged like Hyprland's — a
/// segment that covers no whole side dies of the protocol error —, the
/// pointer crossing one wakes the session, and the inputs of the seat stop
/// being served (the keyboard no longer plays the shortcuts), until a
/// `release` gives them back, or the dispatcher
/// `release_input_capture` forces it.
#[test]
fn the_input_capture_serves_the_portals() {
    let config = format!(
        "{CONFIG}\n\
         hl.bind(\"ALT + R\", hl.dsp.release_input_capture())\n\
         hl.bind(\"ALT + E\", hl.dsp.event(\"essai:sonde\"))"
    );
    let banc = Banc::with_config("1280x800", &config);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    // A window to hold the keyboard: the essai reads what a captured seat
    // stops telling it.
    sujet.window("essai", 400, 300, [40, 40, 255]);
    wait_for("le clavier à la fenêtre", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    let chemin = event_socket(&banc);
    let sonde = UnixStream::connect(&chemin).expect("socket des événements");
    sonde
        .set_read_timeout(Some(Duration::from_millis(400)))
        .unwrap();
    sujet.open_capture("essai-portail");
    wait_for("le descripteur EIS de la session", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::CaptureEis))
    });
    // The right edge, told the way Hyprland counts: from the far left of
    // the screen to its last pixel, on the column just after it.
    sujet.barrier_of_capture(42, 1280, 0, 1280, 799).unwrap();
    sujet.allow_capture();

    // The pointer goes to the edge, then across: the session wakes, with
    // the activation number 5 (Hyprland counts by five), the position
    // told in the fixed of the protocol, and the barrier hit.
    banc.request(&kinesis_ipc::Demande::Souris {
        x: 1270.0,
        y: 400.0,
        bouton: None,
    });
    banc.request(&kinesis_ipc::Demande::Souris {
        x: 1290.0,
        y: 400.0,
        bouton: None,
    });
    wait_for("la capture réveillée par la barrière", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::CaptureActivee { .. }))
    });
    let Dit::CaptureActivee {
        activation,
        x,
        y,
        barriere,
    } = sujet
        .etat
        .dits
        .iter()
        .find(|dit| matches!(dit, Dit::CaptureActivee { .. }))
        .expect("l'activation trouvée plus haut")
    else {
        unreachable!()
    };
    assert_eq!(*activation, 5, "Hyprland compte ses activations par cinq");
    assert_eq!(*barriere, 42);
    // 1290/256 and 400/256: the pixels, told the way Hyprland tells them.
    assert!((x - 1290.0 / 256.0).abs() < 0.01, "position x : {x}");
    assert!((y - 400.0 / 256.0).abs() < 0.01, "position y : {y}");

    // Captured: the keys stop reaching the client (they would go to the
    // capture client over EIS), but the shortcuts still play, the way
    // Hyprland runs its binds before the capture. A bare E, bound to
    // nothing, arrives nowhere.
    sujet.etat.dits.clear();
    banc.request(&kinesis_ipc::Demande::Touches(vec![18]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![18]));
    std::thread::sleep(Duration::from_millis(200));
    sujet.roundtrip();
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::ToucheRecue)),
        "un clavier capturé a parlé à la fenêtre"
    );
    banc.request(&kinesis_ipc::Demande::Touches(vec![56, 18]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![18, 56]));
    std::thread::sleep(Duration::from_millis(200));
    {
        let mut dits = String::new();
        let mut lecteur = sonde.try_clone().expect("la sonde est là");
        let _ = std::io::Read::read_to_string(&mut lecteur, &mut dits);
        assert!(
            dits.contains("custom>>essai:sonde"),
            "un clavier capturé ne joue plus ses raccourcis : {dits:?}"
        );
    }

    // The client gives the inputs back and asks for the cursor: the warp
    // lands on the view, without waking the barrier again.
    sujet.release_capture(5, 200.0 / 256.0, 300.0 / 256.0);
    wait_for("la capture rendue par le release", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::CaptureRelachee { activation: 5 }))
    });
    // The keyboard came back: a bare E reaches the window again.
    sujet.etat.dits.clear();
    banc.request(&kinesis_ipc::Demande::Touches(vec![18]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![18]));
    wait_for("le clavier rendu à la fenêtre", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::ToucheRecue))
    });

    // Crossing again: a second activation.
    banc.request(&kinesis_ipc::Demande::Souris {
        x: 1270.0,
        y: 400.0,
        bouton: None,
    });
    banc.request(&kinesis_ipc::Demande::Souris {
        x: 1290.0,
        y: 400.0,
        bouton: None,
    });
    wait_for("la seconde activation", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::CaptureActivee { activation: 10, .. }))
    });

    // The dispatcher forces the release: `deactivated`, then `disabled`,
    // the way Hyprland's forceRelease tells them.
    banc.request(&kinesis_ipc::Demande::Touches(vec![56, 19]));
    banc.request(&kinesis_ipc::Demande::Touches(vec![19, 56]));
    wait_for("le relâchement forcé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::CaptureRelachee { activation: 10 }))
            && sujet.said(&|dit| matches!(dit, Dit::CaptureInterdite))
    });

    // A barrier that covers no whole side dies of the protocol error, the
    // client with it, and the compositor carries on (QUA-3).
    let mut fautif = Sujet::open(&banc.dossier.join("wayland-1"));
    fautif.open_capture("essai-faute");
    assert!(
        fautif.barrier_of_capture(7, 500, 500, 700, 500).is_err(),
        "la barrière hors des bords n'a pas été refusée"
    );
    drop(fautif);
    wait_for("le compositeur tient après la barrière fautive", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });

    // A `disable` before any capture: `disabled` leaves, no activation
    // happens.
    let mut sage = Sujet::open(&banc.dossier.join("wayland-1"));
    sage.open_capture("essai-sage");
    wait_for("le descripteur EIS du sage", || {
        sage.roundtrip();
        sage.said(&|dit| matches!(dit, Dit::CaptureEis))
    });
    // A disable of a session that was never enabled says nothing (the
    // states of Hyprland): the sage is allowed first, then forbidden.
    sage.allow_capture();
    sage.forbid_capture();
    wait_for("le disabled du sage", || {
        sage.roundtrip();
        sage.said(&|dit| matches!(dit, Dit::CaptureInterdite))
    });
    // The destroy of the version 2 takes the session back without a word.
    sage.destroy_capture();
    wait_for("le compositeur tient à la fin de la capture", || {
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat,
        )
        .is_ok()
    });
}

/// The tablet (ENT-3): the seat serves tablet-v2, and the pen of the
/// virtual device of the bench walks like a real one — `tablet_added`,
/// `tool_added`, `proximity_in` at the right place, `pressure`, `down`,
/// `up`, then `proximity_out`. The pads are the honest gap: Smithay
/// serves none, none arrives.
#[test]
fn the_tablet_serves_its_clients() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_tablets();
    // The pen only tells its moves to the client of the surface it hovers:
    // the essai puts its window under the point first, like a real tablet
    // would write on the window of an application.
    sujet.window("essai", 400, 300, [40, 40, 255]);
    let reponse = banc.request(&kinesis_ipc::Demande::Tablette {
        x: 640.0,
        y: 400.0,
        appuyer: true,
        sortir: false,
    });
    assert!(
        matches!(reponse, kinesis_ipc::Reponse::Fait),
        "le stylo n'a pas été marché : {reponse:?}"
    );
    wait_for("la tablette et le stylo ajoutés", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::TabletteAjoutee))
            && sujet.said(&|dit| matches!(dit, Dit::StyloAjoute))
    });
    wait_for("le stylo en proximité, appuyé", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::StyloAppuye))
    });
    // The positions are normalized against the extents of the view:
    // 640/1280 and 400/800.
    let (arrive, ou) = sujet
        .etat
        .dits
        .iter()
        .find_map(|dit| match dit {
            Dit::StyloBouge { x, y } => Some((true, (*x, *y))),
            _ => None,
        })
        .unwrap_or((false, (0.0, 0.0)));
    assert!(arrive, "le stylo n'a pas bougé");
    // The convention of Smithay tells the place in the pixels of the
    // client's surface (here 400x300, the point is on it): inside it.
    assert!(
        (0.0..=400.0).contains(&ou.0) && (0.0..=300.0).contains(&ou.1),
        "le stylo n'est pas arrivé sur la fenêtre : {ou:?}"
    );
    assert!(
        sujet.said(&|dit| matches!(dit, Dit::StyloPression(_))),
        "la pression n'a pas été dite"
    );
    // The pen leaves, and no pad ever came.
    banc.request(&kinesis_ipc::Demande::Tablette {
        x: 640.0,
        y: 400.0,
        appuyer: false,
        sortir: true,
    });
    wait_for("le stylo parti", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::StyloSorti))
    });
    assert!(
        kinesis_ipc::request(
            &banc.dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Etat
        )
        .is_ok()
    );
}

/// A finger of the touchscreen, at this point of the view of the bench, or
/// gone.
fn touch(banc: &Banc, doigt: u32, place: Option<(f64, f64)>) {
    let place = place.map(|(x, y)| (x / 1280.0, y / 800.0));
    let demande = kinesis_ipc::Demande::Toucher { doigt, place };
    assert_eq!(banc.request(&demande), kinesis_ipc::Reponse::Fait);
}

/// The fingers reach the window they land on, and stay on it out of its
/// edges; the mouse hears nothing of them.
#[test]
fn the_fingers_reach_the_window_they_touch() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    wait_for("la fenêtre", || {
        sujet.roundtrip();
        banc.active().as_deref() == Some("essai")
    });
    // The seat says it has a touchscreen: the client asks for it.
    touch(&banc, 0, None);
    sujet.roundtrip();
    sujet.roundtrip();
    sujet.etat.dits.clear();
    let [x, y, ..] = banc.place("essai").map(f64::from);
    touch(&banc, 0, Some((x + 100.0, y + 50.0)));
    touch(&banc, 1, Some((x + 200.0, y + 60.0)));
    touch(&banc, 0, Some((x - 30.0, y + 50.0)));
    touch(&banc, 0, None);
    touch(&banc, 1, None);
    sujet.roundtrip();
    let arrondi = |v: &f64| v.round() as i32;
    let dits: Vec<_> = sujet
        .etat
        .dits
        .iter()
        .filter_map(|dit| match dit {
            Dit::DoigtPose { doigt, x, y } => Some(("pose", *doigt, arrondi(x), arrondi(y))),
            Dit::DoigtBouge { doigt, x, y } => Some(("bouge", *doigt, arrondi(x), arrondi(y))),
            Dit::DoigtLeve(doigt) => Some(("leve", *doigt, 0, 0)),
            Dit::DoigtsAnnules => Some(("annule", 0, 0, 0)),
            Dit::PointeurEntre { .. } | Dit::PointeurBouge { .. } | Dit::Clic => {
                Some(("souris", 0, 0, 0))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        dits,
        [
            ("pose", 0, 100, 50),
            ("pose", 1, 200, 60),
            ("bouge", 0, -30, 50),
            ("leve", 0, 0, 0),
            ("leve", 1, 0, 0),
        ]
    );
}

/// The lock takes the fingers back from the window they were on.
#[test]
fn the_lock_takes_the_fingers_back() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    wait_for("la fenêtre", || {
        sujet.roundtrip();
        banc.active().as_deref() == Some("essai")
    });
    touch(&banc, 0, None);
    sujet.roundtrip();
    sujet.roundtrip();
    let [x, y, ..] = banc.place("essai").map(f64::from);
    touch(&banc, 0, Some((x + 100.0, y + 50.0)));
    let mut verrou = Sujet::open(&banc.dossier.join("wayland-1"));
    verrou.lock();
    wait_for("le verrou posé", || {
        verrou.roundtrip();
        verrou.said(&|dit| matches!(dit, Dit::Verrouille))
    });
    touch(&banc, 0, None);
    sujet.roundtrip();
    assert!(sujet.said(&|dit| matches!(dit, Dit::DoigtsAnnules)));
    sujet.etat.dits.clear();
    touch(&banc, 0, Some((x + 100.0, y + 50.0)));
    wait_for("le doigt sur le verrou", || {
        verrou.roundtrip();
        verrou.said(&|dit| matches!(dit, Dit::DoigtPose { .. }))
    });
    sujet.roundtrip();
    assert!(!sujet.said(&|dit| matches!(dit, Dit::DoigtPose { .. })));
    verrou.unlock();
}

/// The window under the pointer hears a pinch, the way a browser zooms its
/// page — even one the configuration plays, as in Hyprland.
#[test]
fn the_client_hears_the_pinches() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.gesture({ direction = 'pinch', fingers = 4, action = function() end })",
    );
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    banc.move_mouse(600.0, 400.0);
    banc.move_mouse(640.0, 400.0);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let _pincement = sujet.pinches();
    for doigts in [2, 4] {
        sujet.etat.dits.clear();
        crate::gestes::play(&banc, doigts, (0.0, 0.0), Some(2.0));
        wait_for("le pincement", || {
            sujet.roundtrip();
            let double = |echelle: f64| (echelle - 2.0).abs() < 0.01;
            sujet.said(&|dit| matches!(dit, Dit::Pincement { echelle, .. } if double(*echelle)))
                && sujet.said(&|dit| matches!(dit, Dit::Pincement { fini: true, .. }))
        });
    }
}

/// On the plane without an edge, three fingers are for the plane: the page
/// under them does not zoom too. Two are still for the page.
#[test]
fn the_plane_keeps_its_pinch_from_the_client() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.workspace_rule({ workspace = 'm[*]', universe = 'pan', workspaces = 4 })",
    );
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.window("essai", 400, 300, [40, 40, 255]);
    banc.move_mouse(600.0, 400.0);
    banc.move_mouse(640.0, 400.0);
    wait_for("le pointeur entré", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::PointeurEntre { .. }))
    });
    let _pincement = sujet.pinches();
    sujet.etat.dits.clear();
    crate::gestes::play(&banc, 3, (0.0, 0.0), Some(0.5));
    crate::gestes::play(&banc, 3, (0.0, 0.0), Some(4.0));
    wait_for("le plan est revenu", || {
        !banc.state().en_mouvement && (banc.state().recul - 1.0).abs() < 1e-6
    });
    sujet.roundtrip();
    assert!(!sujet.said(&|dit| matches!(dit, Dit::Pincement { .. })));
    crate::gestes::play(&banc, 2, (0.0, 0.0), Some(2.0));
    wait_for("le pincement", || {
        sujet.roundtrip();
        sujet.said(&|dit| matches!(dit, Dit::Pincement { fini: true, .. }))
    });
    assert_eq!(banc.state().recul, 1.0);
}
