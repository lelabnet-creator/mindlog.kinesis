//! Les services du bureau, vus par leurs clients : chaque protocole a le sien.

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

use crate::banc::{Banc, attendre};

/// La configuration des essais : deux raccourcis que le clavier virtuel jouera.
const CONFIG: &str = r#"
hl.config({ input = { follow_mouse = 0 } })
hl.bind("SUPER + SPACE", hl.dsp.window.float({ action = "toggle" }))
hl.bind("ALT + RIGHT", hl.dsp.focus({ direction = "right" }))
"#;

/// Ce que Kinesis a dit à ce client, dans l'ordre.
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
    /// La mise en veille de l'écran, dite par le protocole wlr.
    Veille(zwlr_output_power_v1::Mode),
    /// La taille de table de gamma annoncée.
    GammaTaille(u32),
    /// La table a été refusée.
    GammaEchec,
    /// Le nom d'une tête d'écran vue par la gestion d'écrans.
    EcranNomme(String),
    /// Le résultat d'une configuration d'écran : vraie si passée.
    ConfigurationEcran(bool),
    /// Le clavier du siège est entré sur une surface de ce client.
    ClavierEntree,
    /// Le clavier du siège a quitté ce client.
    ClavierSorti,
}

/// Un espace vu par ext-workspace : sa poignée, et le nom arrivé dessus.
struct PoigneeEspace {
    poignee: ext_workspace_handle_v1::ExtWorkspaceHandleV1,
    nom: Option<String>,
}

/// Un client qui parle les services du bureau.
struct Sujet {
    file: EventQueue<Etat>,
    etat: Etat,
}

/// Tout ce que le client retient, sans la file d'événements.
struct Etat {
    poignee: QueueHandle<Etat>,
    objets: GlobalList,
    compositeur: wl_compositor::WlCompositor,
    siege: wl_seat::WlSeat,
    sortie: wl_output::WlOutput,
    /// Une surface nue, pour l'inhibition et le verrou.
    surface: wl_surface::WlSurface,
    dits: Vec<Dit>,
    /// Les fenêtres aperçues : leur premier titre a-t-il déjà été dit ?
    aperçues: Vec<(
        ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        bool,
    )>,
    /// Les mimes offerts par le presse-papiers.
    offres: Vec<String>,
    /// Ce qui reste en vie sans quoi Kinesis oublie.
    liste: Option<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1>,
    notification: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,
    inhibiteur: Option<zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1>,
    verrou: Option<ext_session_lock_v1::ExtSessionLockV1>,
    surface_verrou: Option<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1>,
    serie_verrou: Option<u32>,
    appareil: Option<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1>,
    clavier: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1>,
    pointeur: Option<zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1>,
    /// Le clavier que ce client a demandé sur le siège, pour voir qui tient
    /// le focus clavier.
    clavier_client: Option<wl_keyboard::WlKeyboard>,
    /// Le matériel du dessin : la couche s'y montre.
    shm: wl_shm::WlShm,
    serie_couche: Option<u32>,
    /// La mise en veille de l'écran.
    veille: Option<zwlr_output_power_v1::ZwlrOutputPowerV1>,
    gamma: Option<zwlr_gamma_control_v1::ZwlrGammaControlV1>,
    /// Les fenêtres étrangères, par titre, dans l'ordre où elles sont venues.
    etrangeres: Vec<(
        zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        String,
    )>,
    /// Les espaces vus par ext-workspace : leur nom, et s'ils sont actifs.
    espaces: BTreeMap<String, bool>,
    manager_espaces: Option<ext_workspace_manager_v1::ExtWorkspaceManagerV1>,
    poignees_espaces: Vec<PoigneeEspace>,
    /// La tête d'écran vue par la gestion wlr, et sa configuration en cours.
    tete: Option<zwlr_output_head_v1::ZwlrOutputHeadV1>,
    configuration: Option<zwlr_output_configuration_v1::ZwlrOutputConfigurationV1>,
}

impl Sujet {
    fn ouvrir(socket: &Path) -> Self {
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
        sujet.tour();
        sujet
    }

    fn tour(&mut self) {
        let Self { file, etat } = self;
        file.roundtrip(etat).unwrap();
    }

    fn dit(&self, quoi: &dyn Fn(&Dit) -> bool) -> bool {
        self.etat.dits.iter().any(quoi)
    }

    /// Demande à être prévenu après ce silence, en millisecondes.
    fn inactivite(&mut self, millisecondes: u32) {
        let Self { file, etat } = self;
        let manager: ext_idle_notifier_v1::ExtIdleNotifierV1 = etat.gale(1..=1);
        etat.notification =
            Some(manager.get_idle_notification(millisecondes, &etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Empêche l'inactivité depuis une surface toute neuve.
    fn inhiber(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1 = etat.gale(1..=1);
        let surface = etat.compositeur.create_surface(&etat.poignee, ());
        surface.commit();
        etat.inhibiteur = Some(manager.create_inhibitor(&surface, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn lacher_l_inhibiteur(&mut self) {
        // La demande `destroy` dit au serveur de lever l'inhibition ; une
        // destruction muette ne le lui dit pas.
        if let Some(inhibiteur) = self.etat.inhibiteur.take() {
            inhibiteur.destroy();
        }
        self.tour();
    }

    /// Verrouille la session et y ouvre sa surface : configuration d'abord,
    /// acceptée, puis montrée.
    fn verrouiller(&mut self) {
        let Self { file, etat } = self;
        let manager: ext_session_lock_manager_v1::ExtSessionLockManagerV1 = etat.gale(1..=1);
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

    /// Rend la session : la demande `unlock_and_destroy` le lève.
    fn deverrouiller(&mut self) {
        let etat = &mut self.etat;
        etat.surface_verrou = None;
        if let Some(verrou) = etat.verrou.take() {
            verrou.unlock_and_destroy();
        }
        self.tour();
    }

    /// Écoute la liste des fenêtres de Kinesis.
    fn ecouter_les_fenetres(&mut self) {
        let Self { file, etat } = self;
        etat.liste = Some(etat.gale(1..=1));
        file.roundtrip(etat).unwrap();
    }

    /// Prépare l'appareil du presse-papiers.
    fn presse_papiers(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 = etat.gale(1..=2);
        etat.appareil = Some(manager.get_data_device(&etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Offre ce contenu au presse-papiers.
    fn offrir(&mut self, mime: &str) {
        let Self { file, etat } = self;
        let manager: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 = etat.gale(1..=2);
        let source: zwlr_data_control_source_v1::ZwlrDataControlSourceV1 =
            manager.create_data_source(&etat.poignee, ());
        source.offer(mime.into());
        etat.appareil.as_ref().unwrap().set_selection(Some(&source));
        file.roundtrip(etat).unwrap();
    }

    /// Crée un clavier virtuel, avec une carte de touches réelle.
    fn clavier_virtuel(&mut self) {
        let Self { file, etat } = self;
        let manager: zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 =
            etat.gale(1..=1);
        let (fichier, taille) = carte_des_touches();
        etat.clavier = Some(manager.create_virtual_keyboard(&etat.siege, &etat.poignee, ()));
        let clavier = etat.clavier.as_ref().unwrap();
        clavier.keymap(1, fichier.as_fd(), taille as u32);
        file.roundtrip(etat).unwrap();
    }

    /// Une touche, en code XKB : ceux que la carte du clavier nomme.
    fn touche(&mut self, code: u32, enfoncee: bool) {
        let Self { file, etat } = self;
        let etat_touche = u32::from(enfoncee);
        etat.clavier.as_ref().unwrap().key(0, code, etat_touche);
        file.roundtrip(etat).unwrap();
    }

    /// Un pointeur virtuel.
    fn pointeur_virtuel(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 =
            etat.gale(1..=2);
        etat.pointeur = Some(manager.create_virtual_pointer(Some(&etat.siege), &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn mener(&mut self, x: u32, y: u32) {
        let Self { file, etat } = self;
        let pointeur = etat.pointeur.as_ref().unwrap();
        pointeur.motion_absolute(0, x, y, 1280, 800);
        pointeur.frame();
        file.roundtrip(etat).unwrap();
    }

    fn cliquer(&mut self, bouton: u32, enfonce: bool) {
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

    /// Une barre de layer-shell, de cette hauteur, ancrée en haut.
    fn couche(&mut self, hauteur: u32, teinte: [u8; 3]) {
        self.une_couche(hauteur, teinte, None);
    }

    /// La même, avec le clavier à la demande : un clic doit lui donner le
    /// clavier.
    fn couche_au_clavier(&mut self, hauteur: u32, teinte: [u8; 3]) {
        self.une_couche(
            hauteur,
            teinte,
            Some(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand),
        );
    }

    /// Une couche de layer-shell ancrée en haut, avec son clavier voulu.
    fn une_couche(
        &mut self,
        hauteur: u32,
        teinte: [u8; 3],
        clavier: Option<zwlr_layer_surface_v1::KeyboardInteractivity>,
    ) {
        let Self { file, etat } = self;
        let manager: zwlr_layer_shell_v1::ZwlrLayerShellV1 = etat.gale(1..=4);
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
        // Elle se montre : un aplat de la teinte voulue.
        let (fichier, taille, _) = aplat(1280, hauteur, teinte);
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

    /// Écoute la mise en veille de l'écran, et la pousse vers le repos ou la
    /// lumière.
    fn veille(&mut self, off: bool) {
        let Self { file, etat } = self;
        let manager: zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1 = etat.gale(1..=1);
        etat.veille = Some(manager.get_output_power(&etat.sortie, &etat.poignee, ()));
        let veille = etat.veille.as_ref().unwrap();
        if off {
            veille.set_mode(zwlr_output_power_v1::Mode::Off);
        }
        file.roundtrip(etat).unwrap();
    }

    /// Écoute les espaces d'ext-workspace.
    fn ecouter_les_espaces(&mut self) {
        let Self { file, etat } = self;
        etat.manager_espaces =
            Some(etat.gale::<ext_workspace_manager_v1::ExtWorkspaceManagerV1>(1..=1));
        file.roundtrip(etat).unwrap();
    }

    /// Demande l'activation de l'espace nommé, puis commite.
    fn activer_l_espace(&mut self, nom: &str) {
        let Self { file, etat } = self;
        let Some((_, actif)) = etat.espaces.iter().find(|(vu, _)| vu.as_str() == nom) else {
            panic!("pas d'espace « {nom} »");
        };
        let _ = actif;
        // La poignée du nom : celle qui porte ce nom.
        let rang = etat
            .poignees_espaces
            .iter()
            .rposition(|poignee| poignee.nom.as_deref() == Some(nom))
            .expect("pas de poignée d'espace à ce nom");
        etat.poignees_espaces[rang].poignee.activate();
        etat.manager_espaces.as_ref().unwrap().commit();
        file.roundtrip(etat).unwrap();
    }

    /// Écoute la gestion d'écrans wlr, et fait tester une configuration.
    fn ecouter_la_gestion_ecran(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_output_manager_v1::ZwlrOutputManagerV1 = etat.gale(1..=4);
        etat.configuration = Some(manager.create_configuration(0, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    /// Fait passer une configuration : la tête est activée telle quelle.
    fn tester_la_configuration(&mut self) {
        let Self { file, etat } = self;
        let configuration = etat.configuration.as_ref().unwrap();
        let tete = etat.tete.as_ref().expect("pas de tête vue");
        configuration.enable_head(tete, &etat.poignee, ());
        configuration.test();
        file.roundtrip(etat).unwrap();
    }

    /// Écoute la liste étrangère wlr.
    fn ecouter_les_etranges(&mut self) {
        let Self { file, etat } = self;
        etat.gale::<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1>(1..=3);
        file.roundtrip(etat).unwrap();
    }

    /// Demande le clavier pour la fenêtre nommée, vue par le protocole wlr.
    fn activer_etrangere(&mut self, titre: &str) {
        let Self { file, etat } = self;
        let Some((poignee, _)) = etat.etrangeres.iter().rev().find(|(_, vue)| vue == titre) else {
            panic!("pas de fenêtre étrangère « {titre} »");
        };
        poignee.activate(&etat.siege);
        file.roundtrip(etat).unwrap();
    }

    /// Ferme la fenêtre nommée, vue par le protocole wlr.
    fn fermer_etrangere(&mut self, titre: &str) {
        let Self { file, etat } = self;
        let Some((poignee, _)) = etat.etrangeres.iter().rev().find(|(_, vue)| vue == titre) else {
            panic!("pas de fenêtre étrangère « {titre} »");
        };
        poignee.close();
        file.roundtrip(etat).unwrap();
    }

    /// Écoute la table de gamma de l'écran, puis y pose une rampe complète.
    fn gamma(&mut self) {
        let Self { file, etat } = self;
        let manager: zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1 = etat.gale(1..=1);
        etat.gamma = Some(manager.get_gamma_control(&etat.sortie, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
    }

    fn poser_la_rampe(&mut self, taille: u32) {
        let Self { file, etat } = self;
        let mut rampe = Vec::new();
        // Rouge montante, verte et bleu pâles : un contenu recognizable.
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
        let chemin = chemin_sans_nom();
        let mut fichier = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&chemin)
            .unwrap();
        fichier.write_all(&octets).unwrap();
        // Le curseur du fichier se partage avec le serveur : on le remet au
        // début, ou il lirait la fin.
        use std::io::Seek as _;
        fichier.rewind().unwrap();
        std::fs::remove_file(&chemin).unwrap();
        etat.gamma.as_ref().unwrap().set_gamma(fichier.as_fd());
        file.roundtrip(etat).unwrap();
    }

    /// Un jeton d'activation tout neuf.
    fn jeton(&mut self) -> String {
        {
            let Self { file, etat } = self;
            let activation: xdg_activation_v1::XdgActivationV1 = etat.gale(1..=1);
            let jeton: xdg_activation_token_v1::XdgActivationTokenV1 =
                activation.get_activation_token(&etat.poignee, ());
            jeton.set_surface(&etat.surface);
            jeton.commit();
            file.roundtrip(etat).unwrap();
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limite {
            self.tour();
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
    /// Lie un global, à la version demandée.
    fn gale<I>(&self, version: std::ops::RangeInclusive<u32>) -> I
    where
        I: wayland_client::Proxy + Clone + 'static,
        Self: Dispatch<I, ()>,
    {
        self.objets.bind(&self.poignee, version, ()).unwrap()
    }
}

/// Un aplat de teinte, en ARGB8888, écrit dans un fichier sans nom : la
/// surface de la couche s'y montre. Rend le fichier, sa taille et la place du
/// contenu.
fn aplat(largeur: u32, hauteur: u32, teinte: [u8; 3]) -> (File, usize, ()) {
    let mut pixels = vec![0u8; (largeur * hauteur * 4) as usize];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        // ARGB8888 se lit en petits bouts : bleu, vert, rouge, opaque.
        *pixel = [teinte[2], teinte[1], teinte[0], 255];
    }
    let chemin = chemin_sans_nom();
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

/// Une carte de touches valable, écrite dans un fichier sans nom.
fn carte_des_touches() -> (File, usize) {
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
    let chemin = chemin_sans_nom();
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

fn chemin_sans_nom() -> std::path::PathBuf {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("kinesis-carte-{}-{rang}", std::process::id()))
}

/// La fin d'inactivité arrive, sauf si un client la retient.
#[test]
fn inactivite_et_inhibition() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.inactivite(150);
    attendre("l'avis d'inactivité", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::Inactif))
    });
    // Un inhibiteur retient l'avis, même sans rien toucher.
    sujet.etat.dits.clear();
    sujet.inhiber();
    std::thread::sleep(Duration::from_millis(300));
    sujet.tour();
    assert!(
        !sujet.dit(&|dit| matches!(dit, Dit::Inactif)),
        "l'inhibiteur n'a pas tenu"
    );
    sujet.lacher_l_inhibiteur();
    attendre("l'avis revient", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::Inactif))
    });
}

/// Le verrou tient, sa surface reçoit sa taille, puis tout se rend.
#[test]
fn verrou_de_session() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.verrouiller();
    attendre("le verrou posé", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::Verrouille))
    });
    attendre("la surface du verrou configurée", || {
        sujet.tour();
        sujet.dit(&|dit| {
            matches!(
                dit,
                Dit::VerrouConfigure {
                    largeur: 1280,
                    hauteur: 800
                }
            )
        })
    });
    sujet.deverrouiller();
    // Le client n'aura pas d'avis de fin : c'est le compositeur qui dit
    // `finished`, quand lui-même lève un verrou que le client tient encore.
    // On vérifie que la session n'est pas restée bloquée.
    let d = banc.fenetre("d", (400, 300));
    attendre("la session repartie", || {
        banc.active().as_deref() == Some("d")
    });
    drop(d);
}

/// Les fenêtres de Kinesis se voient dans la liste étrangère, et leur fin.
#[test]
fn les_fenetres_listees() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.ecouter_les_fenetres();
    let a = banc.fenetre("a", (400, 300));
    attendre("la fenêtre dite", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::Fenetre(titre) if titre == "a"))
    });
    drop(a);
    attendre("la fenêtre partie", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::FenetreFermee))
    });
}

/// Un gestionnaire de presse-papiers offre, l'autre reçoit.
#[test]
fn presse_papiers_controle() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut donneur = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    let mut receveur = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    donneur.presse_papiers();
    receveur.presse_papiers();
    donneur.offrir("texte/pur");
    attendre("l'offre arrivée", || {
        receveur.tour();
        receveur.etat.dits.iter().any(
            |dit| matches!(dit, Dit::Proposee(offres) if offres.contains(&"texte/pur".to_owned())),
        )
    });
}

/// Le clavier virtuel joue un raccourci, comme un vrai clavier.
#[test]
fn clavier_virtuel_joue_un_raccourci() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.tuile("a");
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.clavier_virtuel();
    // SUPER + ESPACE flotte la fenêtre : en codes evdev, ceux que Smithay
    // décale de 8, Super_L est en 125 et Espace en 57.
    sujet.touche(125, true);
    sujet.touche(57, true);
    sujet.touche(57, false);
    sujet.touche(125, false);
    attendre("la fenêtre flotte", || {
        banc.etat()
            .fenetres
            .iter()
            .any(|f| f.application == "a" && f.etat == kinesis_ipc::EtatFenetre::Flottante)
    });
    drop(a);
}

/// Le pointeur virtuel mène et clique, comme une vraie souris.
#[test]
fn pointeur_virtuel_clique() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.tuile("a");
    let b = banc.tuile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.pointeur_virtuel();
    // La moitié droite de la vue : la fenêtre b.
    sujet.mener(900, 400);
    sujet.cliquer(0x110, true);
    sujet.cliquer(0x110, false);
    attendre("b active par le clic", || {
        banc.active().as_deref() == Some("b")
    });
    drop((a, b));
}

/// Un jeton d'activation donne le clavier à la fenêtre qui le présente.
#[test]
fn activation_prend_le_clavier() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.fenetre("a", (400, 300));
    let c = banc.fenetre("c", (400, 300));
    // Une ouverture prend le clavier d'elle-même : on le rend à a, puis c se
    // présente avec son jeton.
    banc.alt(&[106]); // Alt + droite.
    assert_eq!(
        banc.active().as_deref(),
        Some("a"),
        "le clavier ne va pas à a"
    );
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    let jeton = sujet.jeton();
    c.activer(&jeton);
    attendre("c réactive par son jeton", || {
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
                // L'état est un seul entier : actif ou pas.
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

/// Une couche de layer-shell se pose en haut de l'écran et s'y dessine.
#[test]
fn une_couche_se_pose_et_se_dessine() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.couche(40, [255, 40, 40]);
    attendre("la couche configurée", || {
        sujet.dit(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 40, .. }))
    });
    // Le rouge se voit en haut de l'écran, et rien au-dessous de la barre.
    attendre("la barre rouge posée", || {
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

/// Une couche à clavier à la demande le prend au clic et le garde : un
/// réarrangement ne le lui reprend pas, un clic sur une fenêtre si.
#[test]
fn une_couche_au_clavier_le_garde() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.tuile("a");
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.pointeur_virtuel();
    // Une couche interactive couvre le haut : un clic dessus lui donne le
    // clavier, comme il irait à un panneau ouvert par-dessus les fenêtres.
    sujet.couche_au_clavier(200, [40, 40, 255]);
    attendre("la couche configurée", || {
        sujet.dit(&|dit| matches!(dit, Dit::CoucheConfigure { hauteur: 200, .. }))
    });
    sujet.mener(640, 100);
    sujet.cliquer(272, true);
    sujet.cliquer(272, false);
    attendre("le clavier à la couche", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::ClavierEntree))
    });
    // Un réarrangement — une barre exclusive qui refoule les fenêtres —
    // n'est pas une activation : le clavier reste à la couche.
    sujet.couche(40, [255, 40, 40]);
    attendre("le réarrangement passé", || {
        let image = banc.capture();
        image.pixel(10, 220) == [255, 40, 40]
    });
    assert!(
        !sujet.dit(&|dit| matches!(dit, Dit::ClavierSorti)),
        "le clavier a quitté la couche au réarrangement"
    );
    // Un clic sur la fenêtre, en dessous, est une activation délibérée : le
    // clavier lui revient.
    sujet.mener(400, 400);
    sujet.cliquer(272, true);
    sujet.cliquer(272, false);
    attendre("le clavier rendu au clic fenêtre", || {
        sujet.tour();
        sujet.dit(&|dit| matches!(dit, Dit::ClavierSorti))
    });
    drop(a);
}

/// La mise en veille de l'écran se lit, puis se pousse vers le repos.
#[test]
fn la_mise_en_veille_se_demande() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.veille(false);
    attendre("l'écran éclairé", || {
        sujet
            .etat
            .dits
            .contains(&Dit::Veille(zwlr_output_power_v1::Mode::On))
    });
    sujet.veille(true);
    attendre("l'écran mis au repos", || {
        sujet
            .etat
            .dits
            .contains(&Dit::Veille(zwlr_output_power_v1::Mode::Off))
    });
}

/// La table de gamma se lit : sa taille est annoncée et la rampe passe.
#[test]
fn la_table_de_gamma_se_pose() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.gamma();
    attendre("la taille du gamma", || {
        sujet.dit(&|dit| matches!(dit, Dit::GammaTaille(1024)))
    });
    sujet.poser_la_rampe(1024);
    for _ in 0..3 {
        sujet.tour();
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(
        !sujet.dit(&|dit| matches!(dit, Dit::GammaEchec)),
        "la rampe a été refusée"
    );
}

/// La liste étrangère wlr montre les fenêtres et porte leurs ordres.
#[test]
fn la_liste_etrangere_wlr_se_tient() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.tuile("a");
    let b = banc.tuile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.ecouter_les_etranges();
    attendre("les deux fenêtres vues", || {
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
    // Le clavier va à a, à la demande du protocole.
    sujet.activer_etrangere("a");
    attendre("a active par la liste", || {
        banc.active().as_deref() == Some("a")
    });
    // b se ferme, à la demande du protocole.
    sujet.fermer_etrangere("b");
    attendre("b fermée par la liste", || {
        banc.etat().fenetres.iter().all(|f| f.application != "b")
    });
    drop((a, b));
}

/// Les écrans virtuels se voient comme des espaces d'ext-workspace, et
/// l'activation passe.
#[test]
fn les_espaces_se_voient_et_s_activent() {
    let banc = Banc::avec("1280x800", CONFIG);
    let a = banc.tuile("a");
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.ecouter_les_espaces();
    attendre("l'espace 1 vu", || {
        sujet.tour();
        sujet.etat.espaces.contains_key("1")
    });
    // Le 1 est actif au départ. Un second écran naît quand on le visite.
    banc.demander(&kinesis_ipc::Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    attendre("l'espace 2 vu", || {
        sujet.tour();
        sujet.etat.espaces.contains_key("2")
    });
    sujet.activer_l_espace("1");
    attendre("l'espace 1 réactivé", || {
        banc.active().as_deref() == Some("a")
    });
    drop(a);
}

/// La gestion d'écrans wlr annonce la tête et passe les configurations.
#[test]
fn la_gestion_ecran_annonce_et_passe() {
    let banc = Banc::avec("1280x800", CONFIG);
    let mut sujet = Sujet::ouvrir(&banc.dossier.join("wayland-1"));
    sujet.ecouter_la_gestion_ecran();
    attendre("la tête annoncée", || {
        sujet.dit(&|dit| matches!(dit, Dit::EcranNomme(_)))
    });
    sujet.tester_la_configuration();
    attendre("la configuration passée", || {
        sujet.dit(&|dit| matches!(dit, Dit::ConfigurationEcran(true)))
    });
}
