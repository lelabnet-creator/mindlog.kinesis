//! L'état du compositeur, et ce qui le fait vivre.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use kinesis_config::Moteur;
use kinesis_core::tuiles::Coin;
use kinesis_core::{Case, Marges, Monde, Plan, Point as PointDuPlan};
use kinesis_motion::Ressort;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::desktop::LayerSurface as CouchePosee;
use smithay::desktop::{PopupManager, Space, Window};
use smithay::input::{Seat, SeatState, keyboard::XkbConfig};
use smithay::output::Output;
use smithay::reexports::calloop::{
    EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken,
    generic::Generic,
};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Physical, Point, Size};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListState};
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::idle_notify::IdleNotifierState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::wlr_data_control::DataControlState;
use smithay::wayland::session_lock::{LockSurface, SessionLockManagerState};
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::wayland::virtual_pointer::VirtualPointerManagerState;
use smithay::wayland::xdg_activation::XdgActivationState;
use tracing::{info, warn};

use crate::annonce::Annonce;
use crate::configuration::{Configuration, Guet};
use crate::curseur::Curseur;
use crate::evenements::{Instantane, Public};
use crate::fenetres::Suivie;
use crate::hl::Prise;
use crate::hyprctl::{Echange, Maison};
use crate::peripheriques::Branche;
use crate::raccourcis::{Modificateurs, Touche};
use crate::reglages::Reglages;
use crate::regles::Effet;
use crate::rendu::Fond;
use crate::session::Acces;
use crate::surface::Surface;

/// Un déplacement de la vue à la souris, bouton tenu.
pub struct Glisse {
    pub bouton: u32,
    /// Où la souris était sur la vue au dernier mouvement.
    pub souris: Point<f64, Logical>,
    pub instant: Instant,
    /// Vitesse lissée de la vue, en pixels par seconde.
    pub vitesse: (f64, f64),
}

/// Une touche ou un bouton qu'on n'a pas encore relâché.
pub struct Tenue {
    pub touche: Touche,
    /// Les modificateurs quand on l'a enfoncé.
    pub modificateurs: Modificateurs,
    pub sous_mode: String,
    /// Le client n'en sait rien.
    pub avalee: bool,
}

/// Une fenêtre qu'on déplace, ou dont on tire un coin.
pub struct FenetrePrise {
    pub numero: kinesis_core::Fenetre,
    pub bouton: u32,
    pub sorte: Prise,
    /// Où la souris était sur la vue.
    pub souris: Point<f64, Logical>,
    pub coin: Coin,
    /// Elle était rangée : elle le sera de nouveau, là où on la lâche.
    pub rangee: bool,
}

pub struct Kinesis {
    pub demarrage: Instant,
    pub affichage: DisplayHandle,
    pub arret: LoopSignal,
    pub boucle: LoopHandle<'static, Self>,
    /// Ce qui nous prête l'écran et les claviers, si Kinesis est la session.
    pub acces: Option<Acces>,
    pub socket_wayland: OsString,
    pub socket_ipc: PathBuf,
    programmes: Vec<Child>,
    /// Ce qui s'applique aux fenêtres de ces programmes.
    lances: Vec<(u32, Vec<(String, Effet)>)>,

    // Rendu.
    pub surface: Surface,
    pub sortie: Output,
    pub degats: OutputDamageTracker,
    pub fond: Fond,
    pub images: u64,

    // L'espace.
    pub configuration: Configuration,
    /// Ce qui dit que ses fichiers ont changé.
    pub guet: Option<Guet>,
    /// Le Lua de la configuration en cours, avec les fonctions qu'elle a données.
    pub moteur: Option<Moteur>,
    /// La lecture de la configuration en cours ; les autres sont dépassées.
    pub lecture: u64,
    /// Ce qu'il faut dire à l'utilisateur, en haut de la vue.
    pub annonce: Option<Annonce>,
    /// Ce qu'un programme veut dire, et quand cela s'efface.
    pub avis: Option<Annonce>,
    pub fin_de_l_avis: Option<RegistrationToken>,
    /// Les fautes de la dernière lecture de la configuration.
    pub fautes: Vec<String>,
    /// Là où `hyprctl` nous trouve.
    pub maison: Option<Maison>,
    /// Ceux qui écoutent ses événements.
    pub public: Option<Public>,
    /// Ce qu'on leur a dit pour la dernière fois.
    pub(crate) dernier_instantane: Instantane,
    /// La fenêtre déplacée dont le focus a suivi : à dire à part.
    pub(crate) refocus: Option<kinesis_core::Fenetre>,
    /// Les demandes qui attendent la fin d'une relecture.
    pub en_attente: Vec<Echange>,
    /// Le prochain clic arrête un programme.
    pub a_tuer: bool,
    /// Les claviers et les souris lus par Kinesis.
    pub peripheriques: Vec<Branche>,
    /// Les écrans virtuels et leurs fenêtres : lui seul décide des places.
    pub monde: Monde,
    pub fenetres: Vec<Suivie>,
    /// Le dernier numéro donné à une fenêtre.
    pub prochain: u64,
    /// Les fenêtres visibles, là où elles sont, de la plus basse à la plus haute.
    pub espace: Space<Window>,
    pub menus: PopupManager,
    pub camera: [Ressort; 2],
    pub derniere_image: Option<Instant>,
    pub glisse: Option<Glisse>,
    /// Une fenêtre tenue à la souris.
    pub prise: Option<FenetrePrise>,
    /// Où est la souris sur la vue : elle y reste quand la vue bouge. Absente
    /// tant qu'aucune n'est entrée.
    pub souris: Option<Point<f64, Logical>>,
    /// Le curseur, si c'est à nous de le dessiner.
    pub curseur: Option<Curseur>,

    // Les raccourcis.
    /// Le sous-mode en cours ; vide, aucun.
    pub sous_mode: String,
    /// Les touches et boutons tenus.
    pub tenues: HashMap<u32, Tenue>,
    /// Celles dont les raccourcis se taisent jusqu'au prochain relâchement.
    pub masquees: Vec<Touche>,
    /// Le raccourci qui se répète.
    pub repetition: Option<RegistrationToken>,
    /// Quand la molette a joué un raccourci pour la dernière fois.
    pub molette: Option<Instant>,
    /// L'écran d'où l'on vient, et celui où l'on est.
    pub precedent: u32,
    /// Les noms donnés aux écrans.
    pub noms: BTreeMap<u32, String>,
    /// Les fenêtres affichées, de la dernière active à la plus ancienne.
    pub recentes: Vec<kinesis_core::Fenetre>,
    /// Un geste porte sur une autre fenêtre que l'active : rien ne se place
    /// avant sa fin.
    pub en_visee: bool,
    /// Les écrans déjà vus : un nouveau, vide, lance ce que veut sa règle.
    pub connus: BTreeSet<u32>,
    pub dernier: u32,

    // Protocoles.
    pub compositeur: CompositorState,
    pub xdg: XdgShellState,
    pub shm: ShmState,
    pub dmabuf: DmabufState,
    pub dmabuf_global: DmabufGlobal,
    pub sieges: SeatState<Self>,
    pub siege: Seat<Self>,
    pub presse_papiers: DataDeviceState,

    // Les services du bureau.
    /// L'inactivité : quand plus rien ne bouge, il le dit.
    pub repos: IdleNotifierState<Self>,
    /// Les surfaces qui l'en empêchent.
    pub inhibiteurs: HashSet<WlSurface>,
    /// Le verrou de session, posé par son client.
    pub verrou: SessionLockManagerState,
    pub verrouille: bool,
    pub surfaces_verrou: Vec<LockSurface>,
    /// Ce que les autres compositeurs voient de nos fenêtres.
    pub etrangers: ForeignToplevelListState,
    pub etrangers_connus: BTreeMap<u64, ForeignToplevelHandle>,
    /// Le presse-papiers des gestionnaires de presse-papiers.
    pub controles: DataControlState,
    /// Les demandes d'activation d'une fenêtre.
    pub activation: XdgActivationState,
    /// Les couches du bureau (barres, docks), posées sur l'écran.
    pub couches: WlrLayerShellState,
    pub couches_attendues: Vec<CouchePosee>,
    /// Ce que ces couches réservent sur les bords de la vue, la dernière
    /// fois qu'on l'a mesuré : si cela change, les fenêtres s'écartent.
    pub reserve: Marges,
    /// La couche qui tient le clavier après un clic sur elle, et la fenêtre
    /// active à ce moment : un réarrangement ne doit pas le lui reprendre,
    /// seule une activation délibérée d'ailleurs le peut.
    pub clavier_de_couche: Option<(WlSurface, Option<kinesis_core::Fenetre>)>,
    /// Les mises en veille demandées, écran par écran.
    pub veilles: crate::etrangers::Veilles,
    /// Les tables de gamma posées, écran par écran.
    pub gammas: crate::etrangers::Gammas,
    /// Ce que les clients de la liste étrangère wlr voient de nos fenêtres.
    pub etranges_wlr: crate::etrangers::Etranges,
    /// Ce que les clients d'ext-workspace voient de nos écrans.
    pub espaces_wlr: crate::etrangers::Espaces,
    /// Ce que les clients de la gestion d'écrans wlr en voient.
    pub gestion_ecran: crate::etrangers::Germecran,
    /// La base des réglages que les outils écrivent, s'il y en a une.
    pub base: Option<kinesis_base::Base>,
    /// Le processus qui tient la requête en cours, pour dire qui écrit.
    pub qui_ecrit: Option<i64>,
    /// Une annulation est en cours : son rejeu ne se raconte pas.
    pub annule: bool,
    /// Les clients abonnés à la vue, par le numéro de leur descripteur.
    pub souscriptions: BTreeMap<i64, std::os::unix::net::UnixStream>,
    /// Ce qu'on leur a poussé pour la dernière fois : la vue arrondie,
    /// l'écran actif, et si le mouvement va encore. Rien ne part tant que ce
    /// triple ne change pas.
    pub derniere_vue_poussee: Option<((i32, i32), u32, bool)>,

    // Gardés en vie pour que leurs objets globaux restent annoncés.
    _inhibes: IdleInhibitManagerState,
    _claviers_virtuels: VirtualKeyboardManagerState,
    _pointeurs_virtuels: VirtualPointerManagerState,
    _sorties: OutputManagerState,
    _decorations: XdgDecorationState,
    _curseurs: CursorShapeManagerState,
    _vues: ViewporterState,
    _echelles: FractionalScaleManagerState,
}

impl Kinesis {
    pub fn new(
        boucle: &EventLoop<'static, Self>,
        affichage: Display<Self>,
        mut surface: Surface,
    ) -> Result<Self> {
        let poignee = affichage.handle();
        let sortie = crate::sortie::sortie(&poignee, &surface);
        let degats = OutputDamageTracker::from_output(&sortie);
        let fond = Fond::new(surface.moteur())?;
        let (dmabuf, dmabuf_global) = crate::sortie::dmabuf(&poignee, &mut surface)?;

        let reglages = Reglages::default();
        let ressort = Ressort::immobile(0.0, reglages.mouvement.raideur);

        let mut sieges = SeatState::new();
        let mut siege = sieges.new_wl_seat(&poignee, "kinesis");
        siege
            .add_keyboard(XkbConfig::default(), 400, 30)
            .context("clavier")?;
        siege.add_pointer();

        let mut espace = Space::default();
        espace.map_output(&sortie, (0, 0));
        let vue = espace.output_geometry(&sortie).map(|vue| vue.size);
        let vue = vue.unwrap_or_default();
        let plan = plan(vue, &reglages);
        let monde = Monde::new(plan, reglages.regles());

        let socket_wayland = ecouter(boucle, affichage)?;
        let dossier = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
        let socket_ipc = PathBuf::from(dossier)
            .join(format!("kinesis-{}.sock", socket_wayland.to_string_lossy()));

        // Les services du bureau : leurs globals vivent avec nous.
        let repos = IdleNotifierState::new(&poignee, boucle.handle());
        let inhibes = IdleInhibitManagerState::new::<Self>(&poignee);
        let verrou = SessionLockManagerState::new::<Self, _>(&poignee, |_| true);
        let etrangers = ForeignToplevelListState::new::<Self>(&poignee);
        let controles = DataControlState::new::<Self, _>(&poignee, None, |_| true);
        let claviers_virtuels = VirtualKeyboardManagerState::new::<Self, _>(&poignee, |_| true);
        let pointeurs_virtuels = VirtualPointerManagerState::new::<Self, _>(&poignee, |_| true);
        let activation = XdgActivationState::new::<Self>(&poignee);

        Ok(Self {
            demarrage: Instant::now(),
            arret: boucle.get_signal(),
            boucle: boucle.handle(),
            acces: None,
            socket_wayland,
            socket_ipc,
            programmes: Vec::new(),
            lances: Vec::new(),
            connus: BTreeSet::new(),
            noms: BTreeMap::new(),
            recentes: Vec::new(),
            en_visee: false,
            surface,
            sortie,
            degats,
            fond,
            images: 0,
            espace,
            monde,
            fenetres: Vec::new(),
            prochain: 0,
            menus: PopupManager::default(),
            configuration: Configuration::default(),
            guet: None,
            moteur: None,
            lecture: 0,
            annonce: None,
            avis: None,
            fin_de_l_avis: None,
            fautes: Vec::new(),
            maison: None,
            public: None,
            dernier_instantane: Instantane::default(),
            refocus: None,
            en_attente: Vec::new(),
            a_tuer: false,
            peripheriques: Vec::new(),
            camera: [ressort; 2],
            derniere_image: None,
            glisse: None,
            prise: None,
            souris: None,
            curseur: None,
            sous_mode: String::new(),
            tenues: HashMap::new(),
            masquees: Vec::new(),
            repetition: None,
            molette: None,
            precedent: 1,
            dernier: 1,
            compositeur: CompositorState::new_v6::<Self>(&poignee),
            xdg: XdgShellState::new::<Self>(&poignee),
            shm: ShmState::new::<Self>(&poignee, vec![]),
            dmabuf,
            dmabuf_global,
            sieges,
            siege,
            presse_papiers: DataDeviceState::new::<Self>(&poignee),
            repos,
            inhibiteurs: HashSet::new(),
            verrou,
            verrouille: false,
            surfaces_verrou: Vec::new(),
            etrangers,
            etrangers_connus: BTreeMap::new(),
            controles,
            activation,
            couches: WlrLayerShellState::new::<Self>(&poignee),
            couches_attendues: Vec::new(),
            clavier_de_couche: None,
            reserve: Marges::default(),
            veilles: Default::default(),
            gammas: Default::default(),
            etranges_wlr: Default::default(),
            espaces_wlr: Default::default(),
            gestion_ecran: Default::default(),
            base: None,
            qui_ecrit: None,
            annule: false,
            souscriptions: BTreeMap::new(),
            derniere_vue_poussee: None,
            _inhibes: inhibes,
            _claviers_virtuels: claviers_virtuels,
            _pointeurs_virtuels: pointeurs_virtuels,
            _sorties: OutputManagerState::new_with_xdg_output::<Self>(&poignee),
            _decorations: XdgDecorationState::new::<Self>(&poignee),
            _curseurs: CursorShapeManagerState::new::<Self>(&poignee),
            _vues: ViewporterState::new::<Self>(&poignee),
            _echelles: FractionalScaleManagerState::new::<Self>(&poignee),
            affichage: poignee,
        })
    }

    /// Demande une image. Sans appel, rien n'est rendu.
    pub fn redessiner(&self) {
        self.surface.redessiner();
    }

    /// Lance un programme comme client de Kinesis, et de lui seul.
    pub fn lancer(&mut self, commande: &[String], regles: Vec<(String, Effet)>) -> Result<()> {
        self.programmes
            .retain_mut(|programme| matches!(programme.try_wait(), Ok(None)));
        let vivants: Vec<_> = self.programmes.iter().map(Child::id).collect();
        self.lances.retain(|(pid, _)| vivants.contains(pid));
        let (programme, arguments) = commande.split_first().context("commande vide")?;
        let mut enfant = Command::new(programme);
        enfant
            .args(arguments)
            .env("XDG_CURRENT_DESKTOP", "kinesis")
            .envs(&self.configuration.environnement)
            .env("WAYLAND_DISPLAY", &self.socket_wayland)
            .env(kinesis_ipc::VARIABLE, &self.socket_ipc)
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove("DISPLAY")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .stdin(Stdio::null());
        if let Some(maison) = &self.maison {
            enfant.env("HYPRLAND_INSTANCE_SIGNATURE", maison.signature());
        }
        let enfant = enfant
            .spawn()
            .with_context(|| format!("lancement de {programme}"))?;
        info!(programme, pid = enfant.id(), "lancé");
        if !regles.is_empty() {
            self.lances.push((enfant.id(), regles));
        }
        self.programmes.push(enfant);
        Ok(())
    }

    /// Ce qui s'applique aux fenêtres de ce programme, s'il vient d'un
    /// lancement, directement ou par un intermédiaire.
    pub fn regles_du_lancement(&self, mut pid: u32) -> Vec<(String, Effet)> {
        if self.lances.is_empty() {
            return Vec::new();
        }
        for _ in 0..32 {
            if let Some((_, regles)) = self.lances.iter().find(|(lance, _)| *lance == pid) {
                return regles.clone();
            }
            // Le nom entre parenthèses peut contenir n'importe quoi.
            let parent = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| {
                    stat.rsplit_once(')')?
                        .1
                        .split_whitespace()
                        .nth(1)?
                        .parse()
                        .ok()
                });
            match parent {
                Some(parent) if parent > 1 => pid = parent,
                _ => break,
            }
        }
        Vec::new()
    }

    /// La taille de la vue, en pixels logiques.
    pub fn taille_vue(&self) -> Size<i32, Logical> {
        self.espace
            .output_geometry(&self.sortie)
            .map_or_else(|| (1, 1).into(), |vue| vue.size)
    }

    /// La souris sur la vue, au milieu à défaut.
    pub fn souris_ou_milieu(&self) -> Point<f64, Logical> {
        self.souris
            .unwrap_or_else(|| self.taille_vue().to_f64().downscale(2.0).to_point())
    }

    /// Refait la place après un changement de taille, de réglages ou de
    /// zones exclusives des couches : les tuiles s'arrêtent là où elles
    /// commencent, comme chez Hyprland.
    pub fn mesurer(&mut self) {
        let reglages = &self.configuration.reglages;
        let plan = plan(self.taille_vue(), reglages);
        let regles = reglages.regles();
        self.reserve = self.zones_exclusives();
        self.monde.regler(plan, self.reserve, regles);
        self.arranger();
    }

    pub fn echelle(&self) -> f64 {
        self.sortie.current_scale().fractional_scale()
    }

    /// Le coin haut gauche de la vue sur le plan, au pixel de l'écran : une vue
    /// posée entre deux pixels rendrait tout le texte flou.
    pub fn vue_au_pixel(&self) -> Point<i32, Physical> {
        Point::<f64, Logical>::from((self.camera[0].position, self.camera[1].position))
            .to_physical(self.echelle())
            .to_i32_round()
    }

    /// Le même coin, en pixels logiques.
    pub fn vue(&self) -> Point<f64, Logical> {
        self.vue_au_pixel().to_f64().to_logical(self.echelle())
    }

    /// Applique les réglages qui viennent de changer, sans rien interrompre.
    pub fn regler(&mut self, avant: &Reglages) {
        let reglages = &self.configuration.reglages;
        for ressort in &mut self.camera {
            ressort.raideur = reglages.mouvement.raideur;
        }
        self.fond.oublier();
        if reglages.clavier != avant.clavier {
            self.regler_le_clavier(&avant.clavier);
        }
        self.mesurer();
    }

    /// Mène la vue à l'écran de cette case, en glissant depuis là où elle est.
    pub fn visiter(&mut self, case: Case) {
        self.monde.visiter(case);
        self.derniere_image = None;
        self.arranger();
    }

    /// Relâche la vue : elle rejoint l'écran vers lequel son élan la porte.
    pub fn relacher(&mut self, vitesse: (f64, f64)) {
        let elan = self.configuration.reglages.mouvement.elan;
        let portee = |ressort: &Ressort, v: f64| ressort.position + v * elan;
        let vise = PointDuPlan {
            x: portee(&self.camera[0], vitesse.0),
            y: portee(&self.camera[1], vitesse.1),
        };
        self.camera[0].vitesse = vitesse.0;
        self.camera[1].vitesse = vitesse.1;
        let plan = self.monde.plan();
        let marge = plan.marge(self.taille_vue().to_f64().into());
        self.visiter(plan.plus_proche(PointDuPlan {
            x: vise.x - marge.x,
            y: vise.y - marge.y,
        }));
    }

    /// Avance l'animation de la vue. Vrai s'il reste du chemin.
    pub fn avancer(&mut self) -> bool {
        if self.glisse.is_some() {
            return false;
        }
        let maintenant = Instant::now();
        let dt = self
            .derniere_image
            .map_or(1.0 / 120.0, |avant| (maintenant - avant).as_secs_f64());
        let mut en_route = false;
        for ressort in &mut self.camera {
            ressort.avancer(dt);
            en_route |= !ressort.conclure();
        }
        self.derniere_image = en_route.then_some(maintenant);
        en_route
    }

    /// Vrai tant que la vue n'a pas rejoint son écran.
    pub fn en_mouvement(&self) -> bool {
        self.glisse.is_some()
            || self
                .camera
                .iter()
                .any(|ressort| ressort.position != ressort.cible)
    }
}

/// Une case a la taille réglée, ou celle de la vue.
fn plan(vue: Size<i32, Logical>, reglages: &Reglages) -> Plan {
    let reglee = reglages.espace.case.map(|(l, h)| (l.get(), h.get()));
    let (largeur, hauteur) = reglee.map_or_else(
        || (vue.w.into(), vue.h.into()),
        |(largeur, hauteur)| (largeur.into(), hauteur.into()),
    );
    Plan {
        largeur,
        hauteur,
        ecart: reglages.espace.ecart,
    }
}

/// Ouvre le socket Wayland de Kinesis et sert ses clients.
fn ecouter(boucle: &EventLoop<'static, Kinesis>, affichage: Display<Kinesis>) -> Result<OsString> {
    let source = ListeningSocketSource::new_auto().context("socket Wayland")?;
    let nom = source.socket_name().to_os_string();
    let poignee = boucle.handle();
    poignee
        .insert_source(source, |flux, (), kinesis| {
            if let Err(erreur) = kinesis
                .affichage
                .insert_client(flux, Arc::new(Client::default()))
            {
                warn!(%erreur, "client refusé");
            }
        })
        .map_err(|erreur| erreur.error)?;
    poignee
        .insert_source(
            Generic::new(affichage, Interest::READ, Mode::Level),
            |_, affichage, kinesis| {
                // SAFETY: la source garde l'affichage jusqu'à la fin de la boucle ;
                // on ne le remplace ni ne le ferme ici.
                #[allow(unsafe_code)]
                let affichage = unsafe { affichage.get_mut() };
                affichage.dispatch_clients(kinesis)?;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(nom)
}

/// Ce que Kinesis retient de chaque client.
#[derive(Default)]
pub struct Client {
    pub compositeur: CompositorClientState,
}

impl ClientData for Client {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}
