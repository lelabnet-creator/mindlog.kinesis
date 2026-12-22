//! The services of the desktop, seen by their clients: each protocol has
//! its own.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1, ext_workspace_handle_v1, ext_workspace_manager_v1,
};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1, zwp_idle_inhibitor_v1,
};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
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
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1, zwlr_virtual_pointer_v1,
};
use xkbcommon::xkb;

use crate::banc::{Banc, Image, wait_for};

/// The configuration of the tests: two shortcuts that the virtual keyboard
/// will play.
const CONFIG: &str = r#"
hl.config({ input = { follow_mouse = 0 } })
hl.bind("SUPER + SPACE", hl.dsp.window.float({ action = "toggle" }))
hl.bind("ALT + RIGHT", hl.dsp.focus({ direction = "right" }))
"#;

/// What Kinesis told this client, in order.
#[derive(Debug, PartialEq, Eq)]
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
    /// The seat's keyboard left this client.
    ClavierSorti,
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
    /// The hardware of drawing: the layer shows itself there.
    shm: wl_shm::WlShm,
    serie_couche: Option<u32>,
    /// The screen's power saving.
    veille: Option<zwlr_output_power_v1::ZwlrOutputPowerV1>,
    gamma: Option<zwlr_gamma_control_v1::ZwlrGammaControlV1>,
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
}

impl Sujet {
    fn open(socket: &Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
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
            gamma: None,
            tete: None,
            configuration: None,
            etrangeres: Vec::new(),
            espaces: BTreeMap::new(),
            manager_espaces: None,
            poignees_espaces: Vec::new(),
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
        let reserve: wl_shm_pool::WlShmPool =
            etat.shm
                .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
        let tampon: wl_buffer::WlBuffer = reserve.create_buffer(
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

    /// Listens to the screen's gamma table, then lays a complete ramp in it.
    fn listen_gamma(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1 =
            etat.bind_global(1..=1);
        etat.gamma = Some(manager.get_gamma_control(&etat.sortie, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn set_gamma_ramp(&mut self, taille: u32) {
        let Self { file, etat } = self;
        let mut rampe = Vec::new();
        // Rising red, pale green and blue: a recognizable content.
        for canal in 0..3 {
            for rang in 0..taille {
                rampe.push(match canal {
                    0 => (rang * 257) as u16,
                    _ => u16::MAX / 2,
                });
            }
        }
        let mut octets = Vec::new();
        for valeur in &rampe {
            octets.extend_from_slice(&valeur.to_le_bytes());
        }
        let chemin = unnamed_path();
        let mut fichier = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&chemin)
            .unwrap();
        fichier.write_all(&octets).unwrap();
        // The file's cursor is shared with the server: we set it back to the
        // beginning, or it would read the end.
        use std::io::Seek as _;
        fichier.rewind().unwrap();
        std::fs::remove_file(&chemin).unwrap();
        etat.gamma.as_ref().unwrap().set_gamma(fichier.as_fd());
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

/// A lock client that dies leaves the session locked: the view falls back to
/// a plain black, no input reaches any window, and a new client takes the
/// lock over, whose own unlock hands the session back.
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

/// An activation token gives the keyboard to the window that presents it.
#[test]
fn activation_takes_the_keyboard() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let a = banc.window("a", (400, 300));
    let c = banc.window("c", (400, 300));
    // An opening takes the keyboard by itself: we give it back to a, then c
    // presents itself with its token.
    banc.alt(&[106]); // Alt + droite.
    assert_eq!(
        banc.active().as_deref(),
        Some("a"),
        "le clavier ne va pas à a"
    );
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let jeton = sujet.activation_token();
    c.activate(&jeton);
    wait_for("c réactive par son jeton", || {
        banc.active().as_deref() == Some("c")
    });
    drop((a, c));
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
            && capacites.contains(wl_seat::Capability::Keyboard)
        {
            etat.clavier_client = Some(siege.get_keyboard(poignee, ()));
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
            wl_keyboard::Event::Enter { .. } => etat.dits.push(Dit::ClavierEntree),
            wl_keyboard::Event::Leave { .. } => etat.dits.push(Dit::ClavierSorti),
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

/// The gamma table can be read: its size is announced and the ramp goes
/// through.
#[test]
fn the_gamma_table_is_set() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.listen_gamma();
    wait_for("la taille du gamma", || {
        sujet.said(&|dit| matches!(dit, Dit::GammaTaille(1024)))
    });
    sujet.set_gamma_ramp(1024);
    for _ in 0..3 {
        sujet.roundtrip();
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(
        !sujet.said(&|dit| matches!(dit, Dit::GammaEchec)),
        "la rampe a été refusée"
    );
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
