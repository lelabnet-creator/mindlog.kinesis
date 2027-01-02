//! The state of the compositor, and what keeps it alive.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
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
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Physical, Point, Size};
use smithay::wayland::alpha_modifier::AlphaModifierState;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::content_type::ContentTypeState;
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::fifo::FifoManagerState;
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListState};
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::idle_notify::IdleNotifierState;
use smithay::wayland::input_method::InputMethodManagerState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::pointer_gestures::PointerGesturesState;
use smithay::wayland::pointer_warp::PointerWarpManager;
use smithay::wayland::presentation::PresentationState;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::security_context::{SecurityContext, SecurityContextState};
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::ext_data_control;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::selection::wlr_data_control::DataControlState;
use smithay::wayland::session_lock::SessionLockManagerState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::tablet_manager::TabletManagerState;
use smithay::wayland::text_input::{TextInputManagerState, TextInputSeat};
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::wayland::virtual_pointer::VirtualPointerManagerState;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::wayland::xwayland_shell::XWaylandShellState;
use tracing::{info, warn};

use crate::annonce::Annonce;
use crate::configuration::{Configuration, Guet};
use crate::curseur::Curseur;
use crate::doigts::Allure;
use crate::evenements::{Instantane, Public, Siege};
use crate::fenetres::Suivie;
use crate::hl::Prise;
use crate::hyprctl::{Echange, Maison};
use crate::peripheriques::Branche;
use crate::reglages::{Clavier, Reglages};
use crate::regles::Effet;
use crate::rendu::Fond;
use crate::saisie::Saisie;
use crate::session::Acces as AccesSession;
use crate::surface::Surface;

/// A move of the view with the mouse, button held.
pub struct Glisse {
    pub bouton: u32,
    /// Where the mouse was on the view at the last move.
    pub souris: Point<f64, Logical>,
    pub allure: Allure,
    /// The mouse went beyond the threshold of a drag.
    pub partie: bool,
}

/// What the subscribers were last told: the place of the view, its screen,
/// whether it moves, its two zooms, and the layout of this screen.
pub type VuePoussee = ((i32, i32), u32, bool, [f64; 2], &'static str);

/// A window being moved, or one of its corners being dragged.
pub struct FenetrePrise {
    pub numero: kinesis_core::Fenetre,
    pub bouton: u32,
    pub sorte: Prise,
    /// Where the mouse was on the view.
    pub souris: Point<f64, Logical>,
    pub coin: Coin,
    /// The part of the mouse a resize takes on each axis: an edge moves one
    /// way only.
    pub axes: (f64, f64),
    /// It was tiled: it will be again, where it is dropped.
    pub rangee: bool,
    /// What the magnet of the free plan added to the last move (DRI-3).
    pub retenue: (f64, f64),
    /// The mouse went beyond the threshold of a drag.
    pub partie: bool,
    /// The screen it was taken from, once it crossed to another monitor.
    pub depuis: Option<u32>,
}

/// The frames of one output: those the card composed, and those the
/// display read in a client's own buffer, without Kinesis drawing (AFF-4).
#[derive(Default)]
pub struct SortieRendus {
    /// The clients nobody sees have their turn at the next image.
    pub tour_des_caches: bool,
    /// When the clients it shows were last told to draw their next image.
    pub rappel: Option<Instant>,
    /// Its next image is asked for already, at a later time.
    pub plus_tard: bool,
    pub composees: u64,
    pub directs: u64,
    /// True when, at the last frame, one fullscreen window stood as the
    /// whole image of this output: the decision of the direct path.
    pub candidat: bool,
    /// True when, at the last frame, the display went without waiting for
    /// its scan: the window asked for it and the settings allowed it
    /// (AFF-5). In a session, the flip said so; at the bench, the decision
    /// alone — the honest analogue, there is no display engine to ask.
    pub dechirure: bool,
    /// The variable refresh rate the decision asks of this screen (AFF-5).
    pub vrr_voulu: bool,
    /// Whether the screen said yes (AFF-5). No screen, or one that
    /// refused: false.
    pub vrr_arme: bool,
    /// The HDR the decision asks of this screen (AFF-6): the `cm` rule
    /// saying `hdr`, or a fullscreen window claiming an HDR image — a claim
    /// no client can make yet (PARITE.md).
    pub hdr_voulu: bool,
    /// Whether the screen carried the HDR metadata (AFF-6). No screen, or
    /// one without the `HDR_OUTPUT_METADATA` property: false.
    pub hdr_arme: bool,
    /// True when the decision asks ten bits per channel of this screen
    /// (AFF-6), its `bitdepth` rule.
    pub dix_bits_voulu: bool,
    /// The bit depth the image of this output runs at (AFF-6): 8 at the
    /// bench, and 10 in a session where the display engine took the wide
    /// format.
    pub profondeur: u8,
    /// The card of this screen applies the color table laid on it (QUO-27).
    pub table_carte: bool,
    /// It has none: the drawing does.
    pub teinte: Option<crate::tables::Teinte>,
}

pub struct Kinesis {
    pub demarrage: Instant,
    pub affichage: DisplayHandle,
    pub arret: LoopSignal,
    pub boucle: LoopHandle<'static, Self>,
    /// What lends us the screen and the keyboards, if Kinesis is the session.
    pub acces: Option<AccesSession>,
    pub socket_wayland: OsString,
    pub socket_ipc: PathBuf,
    pub(crate) programmes: Vec<Child>,
    /// What applies to the windows of these programs.
    lances: Vec<(u32, Vec<(String, Effet)>)>,

    // Rendering.
    pub surface: Surface,
    /// The outputs, in the order of their creation: the first one carries the
    /// view, the others show their cell of the plan.
    pub sorties: Vec<crate::sortie::Sortie>,
    /// One background per output: each one looks elsewhere.
    pub fond: Vec<Fond>,
    /// The programs of the decor (REN-1): absent, the windows stay square
    /// and undressed, and say so.
    pub habillage: Option<crate::decor::Habillage>,
    pub images: u64,
    /// The count of the frames the presentation feedback already told about
    /// (PRO-3): each presented frame carries the next one.
    pub serie_presentation: u64,
    /// The frames of each output, in the order of the outputs: those the
    /// card composed, and those the display read in a client's own buffer
    /// (AFF-4).
    pub rendus: Vec<SortieRendus>,

    // The space.
    pub configuration: Configuration,
    /// What says its files have changed.
    pub guet: Option<Guet>,
    /// The Lua of the running configuration, with the functions it gave.
    pub moteur: Option<Moteur>,
    /// The reading of the running configuration; the older ones are stale.
    pub lecture: u64,
    /// What must be told to the user, at the top of the view.
    pub annonce: Option<Annonce>,
    /// What a program wants to say, and when it fades away.
    pub avis: Option<Annonce>,
    pub fin_de_l_avis: Option<RegistrationToken>,
    /// Where the last window of each program stood on the free plan (DISP-9).
    pub(crate) dernieres: BTreeMap<String, (f64, f64)>,
    /// The islands put aside, and the one that shows its frame (DISP-10).
    pub(crate) ilots_gardes: crate::ilots::Gardes,
    pub(crate) ilot_montre: crate::ilots::Montre,
    pub(crate) ilot_tenu: Option<crate::ilots::Tenu>,
    /// The renderer of the session is chosen: another one waits for the next.
    pub moteur_choisi: bool,
    /// The maps of the plane (DISP-11).
    pub(crate) cartes: crate::carte::Cartes,
    /// Which window `monocle` shows, told for a while (DISP-8).
    pub(crate) indicateur: crate::monocle::Indicateur,
    /// The faults of the last reading of the configuration.
    pub fautes: Vec<String>,
    /// Where `hyprctl` finds us.
    pub maison: Option<Maison>,
    /// Those listening to its events.
    pub public: Option<Public>,
    /// What we told them the last time.
    pub(crate) dernier_instantane: Instantane,
    /// The moved window whose focus followed: to be told apart.
    pub(crate) refocus: Option<kinesis_core::Fenetre>,
    /// The events that Hyprland tells at their own place, not with the diff:
    /// a special shown, a window in or out of a group. They wait for their
    /// place in the telling, and go in order within it.
    pub(crate) a_dire: Vec<(Siege, String, String)>,
    /// The groups of every screen are locked: none takes a window in.
    pub groupes_verrouilles: bool,
    /// The requests waiting for the end of a re-read.
    pub en_attente: Vec<Echange>,
    /// The next click stops a program.
    pub a_tuer: bool,
    /// The keyboards and mice read by Kinesis.
    pub peripheriques: Vec<Branche>,
    /// The keymap the seat holds right now: a device with a keymap of its
    /// own puts its own on it at its first key, and the global one comes
    /// back with the next device.
    pub clavier_en_place: Clavier,
    /// The virtual screens and their windows: it alone decides the places.
    pub monde: Monde,
    pub fenetres: Vec<Suivie>,
    /// The last number given to a window.
    pub prochain: u64,
    /// The visible windows, where they are, from the lowest to the highest.
    pub espace: Space<Window>,
    pub menus: PopupManager,
    /// The `rang` of the output the mouse is on (QUO-23).
    pub souris_sur: u32,
    /// What the bars of each output take, in the order of `sorties`.
    pub reserves: Vec<kinesis_core::Marges>,
    /// The screen magnifier of the accessibility (A11Y-1): the lens the
    /// shortcuts walk through. 1.0, closed.
    pub zoom: crate::zoom::Zoom,
    /// The semantic zoom of the plane (ZOO-1).
    pub recul: crate::recul::Recul,
    pub derniere_image: Option<Instant>,
    pub glisse: Option<Glisse>,
    /// A window held by the mouse.
    pub prise: Option<FenetrePrise>,
    /// The mouse is over an edge one can pull, and the cursor says so.
    pub sur_un_bord: bool,
    /// Where the mouse is on the view: it stays there when the view moves.
    /// Absent until one entered.
    pub souris: Option<Point<f64, Logical>>,
    /// The relative move being played, when the mouse says one.
    pub pousse: Option<crate::entrees::Pousse>,
    /// The cursor, if drawing it is up to us.
    pub curseur: Option<Curseur>,

    // The shortcuts.
    /// The current sub-mode; empty, none.
    pub sous_mode: String,
    /// The held keys and buttons, and what they silence.
    pub frappes: crate::raccourcis::Clavier,
    /// The shortcut that repeats.
    pub repetition: Option<RegistrationToken>,
    /// The shortcut that waits for its key to stay held.
    pub appui_long: Option<RegistrationToken>,
    /// What the fingers play on the touchpad (QUO-4).
    pub doigte: Option<crate::gestes::Doigte>,
    /// The edge the mouse rests at (DRI-8).
    pub repos_au_bord: Option<crate::bords::Repos>,
    /// The window in hand takes the view along an edge of the plane.
    pub pousse_au_bord: bool,
    /// When the wheel last played a shortcut.
    pub molette: Option<Instant>,
    /// The screen we come from, and the one we are on.
    pub precedent: u32,
    /// The names given to the screens.
    pub noms: BTreeMap<u32, String>,
    /// The output each screen was last on, by its rank: where a hidden one
    /// comes back.
    pub foyers: BTreeMap<u32, u32>,
    /// The screens of the plan an unplugged output showed, by its name: they
    /// come back with it.
    pub partis: BTreeMap<String, Vec<u32>>,
    /// The rank of the output that has the focus.
    pub sortie_active: u32,
    /// The favorites of place, by name (DRI-4).
    pub favoris: BTreeMap<String, crate::favoris::Favori>,
    /// The places chosen on the planes without an edge, by monitor and rank.
    pub reperes: crate::lieux::Reperes,
    /// The sleeping windows (DRI-5): their image holds their place.
    pub veilleuses: Vec<crate::veille::Veilleuse>,
    /// The surface whose hold on the mouse was lifted, until it is clicked
    /// (QUO-11).
    pub souris_liberee: Option<WlSurface>,
    /// What is gone, and still fades out (QUO-10).
    pub departs: Vec<crate::departs::Depart>,
    /// The session, written as it goes (DRI-6).
    pub memoire: crate::reprise::Memoire,
    /// The layout chosen at run time, until the configuration is read again.
    pub rangement_choisi: Option<crate::reglages::Rangement>,
    /// The layout chosen for one screen, over its rules (DISP-2). It outlives
    /// a configuration read again, and the session.
    pub rangements_choisis: BTreeMap<u32, kinesis_core::tuiles::Rangement>,
    /// The shown windows, from the last active to the oldest.
    pub recentes: Vec<kinesis_core::Fenetre>,
    /// The window the view was led to last: another one that gets the
    /// keyboard, even by the end of this one, has to come into the view.
    pub menee: Option<kinesis_core::Fenetre>,
    /// The hand that points at a window just gave it the keyboard: the
    /// plane does not move under it.
    pub de_la_main: bool,
    /// A gesture bears on another window than the active one: nothing is
    /// placed before its end.
    pub en_visee: bool,
    /// The windows that change size together, until they all have (DISP-4).
    pub transaction: Option<crate::transactions::Transaction>,
    /// How many there were.
    pub transactions: u64,
    /// The screens already seen: a new, empty one launches what its rule
    /// wants.
    pub connus: BTreeSet<u32>,
    pub dernier: u32,

    // Protocols.
    pub compositeur: CompositorState,
    /// The explicit synchronization: the acquire points of the clients'
    /// dmabufs, held until the card signals them.
    pub(crate) syncobj: crate::synchronisation::Syncobj,
    pub xdg: XdgShellState,
    pub shm: ShmState,
    pub dmabuf: DmabufState,
    pub dmabuf_global: DmabufGlobal,
    pub sieges: SeatState<Self>,
    pub siege: Seat<Self>,
    pub presse_papiers: DataDeviceState,
    /// The primary selection, that the X11 windows read and write too.
    pub selection_primaire: PrimarySelectionState,
    /// The X11 world: its window manager while Xwayland lives, and the
    /// display it serves.
    pub x11: Option<crate::x11::X11>,
    /// The display of Xwayland, known before it serves: a program launched
    /// with the session waits at its door, and does not leave without one.
    pub ecran_x11: Option<u32>,
    /// What systemd was told of this session, to be taken back at its end.
    pub publiees: Vec<String>,
    /// The shell protocol Xwayland binds to attach its windows: kept alive so
    /// its global stays advertised.
    pub coquille_x11: XWaylandShellState,
    /// The text entry: the compose table of the keyboard, and the keys it
    /// ate while a field of the focused surface was enabled.
    pub saisie: Saisie,
    /// The candidate window of the input method (QUO-8).
    pub candidats: Option<crate::candidats::Candidats>,

    // The desktop services.
    /// Idleness: when nothing moves anymore, it says so.
    pub repos: IdleNotifierState<Self>,
    /// The surfaces that prevent it.
    pub inhibiteurs: HashSet<WlSurface>,
    /// The session lock, laid down by its client.
    pub verrou: SessionLockManagerState,
    pub verrouille: bool,
    /// The turn of the clients nobody sees is asked for already.
    pub caches_attendus: bool,
    /// The lock object of the client that holds the session, while it lives.
    /// None while locked means its client is gone: the session stays locked
    /// (black, no input), until a new client takes the lock over.
    pub verrou_actif: Option<ExtSessionLockV1>,
    pub surfaces_verrou: Vec<crate::moniteurs::SurfaceVerrou>,
    /// What the other compositors see of our windows.
    pub etrangers: ForeignToplevelListState,
    pub etrangers_connus: BTreeMap<u64, ForeignToplevelHandle>,
    /// The clipboard of the clipboard managers.
    pub controles: DataControlState,
    pub controles_ext: ext_data_control::DataControlState,
    /// The requests to activate a window.
    pub activation: XdgActivationState,
    /// The desktop layers (bars, docks), laid onto the screen.
    pub couches: WlrLayerShellState,
    pub couches_attendues: Vec<(CouchePosee, Output)>,
    /// What these layers reserve on the edges of the view, the last time it
    /// was measured: if it changes, the windows move aside.
    pub reserve: Marges,
    /// The layer that holds the keyboard since it showed or was clicked, and
    /// the active window at that moment: a rearrangement must not take it
    /// back from it, only a deliberate activation from elsewhere can.
    pub clavier_de_couche: Option<(WlSurface, Option<kinesis_core::Fenetre>)>,
    /// The standby states asked for, screen by screen.
    pub veilles: crate::etrangers::Veilles,
    /// Who holds the colors of the screens (QUO-27).
    pub tables: crate::tables::Tables,
    /// What the clients of the wlr foreign list see of our windows.
    pub etranges_wlr: crate::etrangers::Etranges,
    /// What the clients of ext-workspace see of our screens.
    pub espaces_wlr: crate::etrangers::Espaces,
    /// What the clients of the wlr output management see of it.
    pub gestion_ecran: crate::etrangers::Germecran,
    /// The capture protocols: what their clients copy, screen by screen and
    /// window by window.
    pub captures: crate::capture::Captures,
    /// The presentation feedback: what tells each committing client when its
    /// frame reached the screen, and at which rhythm (PRO-3).
    pub(crate) _presentation: PresentationState,
    /// The pointer warps the clients ask for (PRO-3).
    pub(crate) _deformation: PointerWarpManager,
    /// The pointer constraints: locks and confinements (PRO-3).
    pub(crate) _contraintes: PointerConstraintsState,
    /// The security contexts: the sandboxed clients that connect through a
    /// listener of another client (PRO-3).
    pub(crate) _contextes: SecurityContextState,
    /// The capture of the inputs (ENT-3): the sessions of the portals, their
    /// barriers, and the one that holds the inputs, if a capture runs.
    pub capture_entrees: crate::capture_entrees::CapturesEntrees,
    /// The DRM lease device, when a card can be lent from (PRO-3). Nothing is
    /// ever leasable while the bench renders in software: the clients get the
    /// refusal, never a lease.
    pub leases: Option<crate::lease::Bail>,
    /// The database of settings written by the tools, if there is one.
    pub base: Option<kinesis_base::Base>,
    /// The Lua being tried: what to do of it once read (QUO-24).
    pub injection: Option<crate::configuration::Ensuite>,
    /// The process holding the request being served, to tell who writes.
    pub qui_ecrit: Option<i64>,
    /// The clients subscribed to the view, by the number of their descriptor.
    pub souscriptions: BTreeMap<i64, std::os::unix::net::UnixStream>,
    /// Those that follow what changes in the database, and the last number
    /// given to one.
    pub veilleurs: BTreeMap<u64, crate::domaines::Veilleur>,
    pub dernier_veilleur: u64,
    /// What we pushed to them the last time: the snapped view, the active
    /// screen, whether the movement still goes, and the lens of the
    /// magnifier (A11Y-1). Nothing leaves as long as
    /// this quadruple does not change.
    pub derniere_vue_poussee: Option<VuePoussee>,

    // Kept alive so their global objects stay advertised.
    _inhibes: IdleInhibitManagerState,
    _claviers_virtuels: VirtualKeyboardManagerState,
    _pointeurs_virtuels: VirtualPointerManagerState,
    _sorties: OutputManagerState,
    _decorations: XdgDecorationState,
    _curseurs: CursorShapeManagerState,
    _vues: ViewporterState,
    _echelles: FractionalScaleManagerState,
    /// The text fields the clients declare (`zwp_text_input_manager_v3`).
    _entree_texte: TextInputManagerState,
    /// The input methods that may connect (`zwp_input_method_manager_v2`).
    _methodes_saisie: InputMethodManagerState,
    /// The tablets (`zwp_tablet_manager_v2`, ENT-3): the global alone — no
    /// tablet hardware is read at the bench (ENT-1), the essai adds a
    /// virtual device (`tablette.rs`).
    _tablettes: TabletManagerState,
    // The protocols that Smithay serves whole, once their global is laid
    // down (PRO-3): the relative moves, the fifo of the updates, the commit
    // timestamps, the alpha multiplier.
    _relatifs: RelativePointerManagerState,
    _gestes: PointerGesturesState,
    _fifos: FifoManagerState,
    _temps_commis: CommitTimingManagerState,
    _modificateurs_alpha: AlphaModifierState,
    /// The content a client declares for its surfaces (`wp_content_type_v1`),
    /// served whole by smithay: the game or video mark a fullscreen window
    /// carries arms VRR in its `fullscreen_game` mode (AFF-5).
    _content_types: ContentTypeState,
    /// The presentation wish of the clients' surfaces
    /// (`wp_tearing_control_v1`, AFF-5): served here, smithay does not have
    /// it at the pinned revision.
    _tearing: crate::tearing::TearingState,
    /// The virtual tablet of the bench (ENT-3), when a simulation has
    /// brought one in.
    pub tablette: crate::tablette::Tablette,
    /// The fingers on the touchscreen.
    pub tactile: crate::tactile::Tactile,
}

/// This process, then those it comes from, the nearest first.
pub fn lineage(pid: u32) -> impl Iterator<Item = u32> {
    std::iter::successors(Some(pid), |pid| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name between the parentheses may contain anything.
        let suite = stat.rsplit_once(')')?.1;
        let parent: u32 = suite.split_whitespace().nth(1)?.parse().ok()?;
        (parent > 1).then_some(parent)
    })
    .take(32)
}

/// True for a process and for all those it started.
pub fn descends_from(pid: u32, ancetre: u32) -> bool {
    lineage(pid).any(|pid| pid == ancetre)
}

impl Kinesis {
    pub fn new(
        boucle: &EventLoop<'static, Self>,
        affichage: Display<Self>,
        mut surface: Surface,
        ecrans: u32,
    ) -> Result<Self> {
        let poignee = affichage.handle();
        let (sortie, global) =
            crate::sortie::create_output(&poignee, &surface, 0, 1, (0, 0).into());
        let degats = OutputDamageTracker::from_output(&sortie);
        // One background per output: each one looks elsewhere.
        let ressort = Ressort::immobile(0.0, Reglages::default().mouvement.raideur);
        let sortie_principale = crate::sortie::Sortie {
            rang: 1,
            numero: 1,
            miroir: false,
            camera: [ressort; 2],
            derive: None,
            poignee: sortie,
            global,
            degats,
            avant_regle: (None, None),
        };
        let compte = if surface.en_memoire() {
            usize::try_from(ecrans)?.max(1)
        } else {
            surface.screen_count()
        };
        let fond = vec![Fond::new(surface.renderer())?];
        // The decor may refuse to compile: the windows keep their plain
        // path, and the reason is told once.
        let habillage = match crate::decor::Habillage::new(surface.renderer()) {
            Ok(habillage) => Some(habillage),
            Err(erreur) => {
                info!("décor indisponible : {erreur:#} ; fenêtres sans arrondis ni ombre");
                None
            }
        };
        let (dmabuf, dmabuf_global) = crate::sortie::dmabuf(&poignee, &mut surface)?;
        // The explicit sync: its global lives on the card of the screen when
        // we hold it, on the first render node that can watch the points
        // otherwise (AFF-3).
        let carte = surface.card().map(|carte| carte.device_fd().clone());
        let syncobj = crate::synchronisation::Syncobj::open(&poignee, carte.clone());
        // The DRM lease device, on the same card. Without one, there is no
        // global at all (PRO-3).
        let leases = crate::lease::Bail::open(&poignee, carte);

        let reglages = Reglages::default();

        let mut sieges = SeatState::new();
        let mut siege = sieges.new_wl_seat(&poignee, "kinesis");
        siege
            .add_keyboard(XkbConfig::default(), 400, 30)
            .context("clavier")?;
        siege.add_pointer();
        // Kinesis is the input method of the seat until a real one connects:
        // without it, the text-input requests of the clients would be thrown
        // away before any field could open.
        siege.text_input().set_compositor_input_method(true);

        let mut espace = Space::default();
        espace.map_output(&sortie_principale.poignee, (0, 0));
        let vue = sortie_principale.vue();
        let plan = plan_for(vue, &reglages);
        let monde = Monde::new(plan, reglages.rules());

        let socket_wayland = listen_wayland(boucle, affichage)?;
        let dossier = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
        let socket_ipc = PathBuf::from(dossier)
            .join(format!("kinesis-{}.sock", socket_wayland.to_string_lossy()));

        // The desktop services: their globals live with us.
        let repos = IdleNotifierState::new(&poignee, boucle.handle());
        let inhibes = IdleInhibitManagerState::new::<Self>(&poignee);
        let verrou = SessionLockManagerState::new::<Self, _>(&poignee, |_| true);
        let etrangers = ForeignToplevelListState::new::<Self>(&poignee);
        let selection_primaire = PrimarySelectionState::new::<Self>(&poignee);
        let controles =
            DataControlState::new::<Self, _>(&poignee, Some(&selection_primaire), |_| true);
        let controles_ext = ext_data_control::DataControlState::new::<Self, _>(
            &poignee,
            Some(&selection_primaire),
            |_| true,
        );
        let claviers_virtuels = VirtualKeyboardManagerState::new::<Self, _>(
            &poignee,
            crate::permissions::keyboard_filter(),
        );
        let pointeurs_virtuels = VirtualPointerManagerState::new::<Self, _>(
            &poignee,
            crate::permissions::pointer_filter(),
        );
        let activation = XdgActivationState::new::<Self>(&poignee);
        // The capture protocols: their globals live with us; the wlr one is
        // laid down beside the others in `main`.
        let captures = crate::capture::Captures::new(&poignee);
        // The text entry: the fields of the clients, and the methods that
        // write into them.
        let entree_texte = TextInputManagerState::new::<Self>(&poignee);
        let methodes_saisie = InputMethodManagerState::new::<Self, _>(&poignee, |_| true);
        // The presentation feedback, on the monotonic clock — the one of the
        // frames (PRO-3).
        let presentation = PresentationState::new::<Self>(&poignee, 1);
        // The pointer warps, locks and confinements (PRO-3).
        let deformation = PointerWarpManager::new::<Self>(&poignee);
        let contraintes = PointerConstraintsState::new::<Self>(&poignee);
        // The security contexts: a client that lent a listener is never shown
        // the manager itself, or a lent client could lend again (PRO-3).
        let contextes = SecurityContextState::new::<Self, _>(&poignee, |client| {
            client
                .get_data::<Client>()
                .is_none_or(|donnees| donnees.contexte.is_none())
        });
        // The ones Smithay serves whole, once bound (PRO-3). The commit
        // timers alone come unmanaged: a held commit never reaches the
        // commit handler, so the wake-up at the asked hour is laid down by
        // our own commit hook (see `holds_until_deadline`).
        let relatifs = RelativePointerManagerState::new::<Self>(&poignee);
        let gestes = PointerGesturesState::new::<Self>(&poignee);
        let fifos = FifoManagerState::new::<Self>(&poignee);
        let temps_commis = CommitTimingManagerState::unmanaged::<Self>(&poignee);
        let modificateurs_alpha = AlphaModifierState::new::<Self>(&poignee);
        // The declared content types (AFF-5): the VRR of a fullscreen window
        // that says game or video arms in the `fullscreen_game` mode.
        let content_types = ContentTypeState::new::<Self>(&poignee);
        // The presentation wishes (AFF-5): the global alone, the decisions
        // read the surfaces at their commit.
        let tearing = crate::tearing::TearingState::new::<Self>(&poignee);
        let tablettes = TabletManagerState::new::<Self>(&poignee);

        let mut mut_kinesis = Self {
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
            foyers: BTreeMap::new(),
            partis: BTreeMap::new(),
            sortie_active: 1,
            favoris: BTreeMap::new(),
            reperes: crate::lieux::Reperes::new(),
            veilleuses: Vec::new(),
            departs: Vec::new(),
            souris_liberee: None,
            memoire: crate::reprise::Memoire::default(),
            rangement_choisi: None,
            rangements_choisis: BTreeMap::new(),
            recentes: Vec::new(),
            menee: None,
            de_la_main: false,
            en_visee: false,
            transaction: None,
            transactions: 0,
            surface,
            sorties: vec![sortie_principale],
            fond,
            habillage,
            images: 0,
            serie_presentation: 0,
            rendus: vec![SortieRendus::default()],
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
            indicateur: crate::monocle::Indicateur::default(),
            cartes: crate::carte::Cartes::default(),
            moteur_choisi: false,
            dernieres: BTreeMap::new(),
            ilots_gardes: BTreeMap::new(),
            ilot_montre: crate::ilots::Montre::default(),
            ilot_tenu: None,
            fautes: Vec::new(),
            maison: None,
            public: None,
            dernier_instantane: Instantane::default(),
            refocus: None,
            a_dire: Vec::new(),
            groupes_verrouilles: false,
            en_attente: Vec::new(),
            a_tuer: false,
            peripheriques: Vec::new(),
            clavier_en_place: Clavier::default(),
            souris_sur: 1,
            reserves: Vec::new(),
            zoom: crate::zoom::Zoom::default(),
            recul: crate::recul::Recul::default(),
            derniere_image: None,
            glisse: None,
            prise: None,
            sur_un_bord: false,
            souris: None,
            pousse: None,
            curseur: None,
            sous_mode: String::new(),
            frappes: crate::raccourcis::Clavier::default(),
            appui_long: None,
            doigte: None,
            repetition: None,
            repos_au_bord: None,
            pousse_au_bord: false,
            molette: None,
            precedent: 1,
            dernier: 1,
            compositeur: CompositorState::new_v6::<Self>(&poignee),
            syncobj,
            xdg: XdgShellState::new::<Self>(&poignee),
            // The orders and depths the renderer produces (AFF-6): the
            // 8-bit ones the protocol asks for, plus ten bits and
            // half-float, so a wide client's buffers come as they are. What
            // is advertised can be rendered; the rest is refused cleanly.
            shm: ShmState::new::<Self>(
                &poignee,
                crate::surface::FORMATS_SERVIS
                    .iter()
                    .filter_map(|&format| smithay::wayland::shm::fourcc_to_shm_format(format)),
            ),
            dmabuf,
            dmabuf_global,
            sieges,
            siege,
            presse_papiers: DataDeviceState::new::<Self>(&poignee),
            selection_primaire,
            x11: None,
            ecran_x11: None,
            publiees: Vec::new(),
            coquille_x11: XWaylandShellState::new::<Self>(&poignee),
            saisie: Saisie::new(),
            candidats: None,
            repos,
            inhibiteurs: HashSet::new(),
            verrou,
            verrouille: false,
            caches_attendus: false,
            verrou_actif: None,
            surfaces_verrou: Vec::new(),
            etrangers,
            etrangers_connus: BTreeMap::new(),
            controles,
            controles_ext,
            activation,
            couches: WlrLayerShellState::new::<Self>(&poignee),
            couches_attendues: Vec::new(),
            clavier_de_couche: None,
            reserve: Marges::default(),
            veilles: Default::default(),
            tables: Default::default(),
            etranges_wlr: Default::default(),
            espaces_wlr: Default::default(),
            gestion_ecran: Default::default(),
            captures,
            _presentation: presentation,
            _deformation: deformation,
            _contraintes: contraintes,
            _contextes: contextes,
            leases,
            base: None,
            injection: None,
            qui_ecrit: None,
            souscriptions: BTreeMap::new(),
            veilleurs: BTreeMap::new(),
            dernier_veilleur: 0,
            derniere_vue_poussee: None,
            _inhibes: inhibes,
            _claviers_virtuels: claviers_virtuels,
            _pointeurs_virtuels: pointeurs_virtuels,
            _sorties: OutputManagerState::new_with_xdg_output::<Self>(&poignee),
            _decorations: XdgDecorationState::new::<Self>(&poignee),
            _curseurs: CursorShapeManagerState::new::<Self>(&poignee),
            _vues: ViewporterState::new::<Self>(&poignee),
            _echelles: FractionalScaleManagerState::new::<Self>(&poignee),
            _entree_texte: entree_texte,
            _methodes_saisie: methodes_saisie,
            _relatifs: relatifs,
            _gestes: gestes,
            _fifos: fifos,
            _temps_commis: temps_commis,
            _modificateurs_alpha: modificateurs_alpha,
            _content_types: content_types,
            _tearing: tearing,
            capture_entrees: Default::default(),
            tablette: crate::tablette::Tablette::default(),
            tactile: crate::tactile::Tactile::default(),
            _tablettes: tablettes,
            affichage: poignee,
        };
        // The screens asked for at startup, beside the first one.
        for _ in 1..compte {
            if let Err(erreur) = mut_kinesis.add_output() {
                warn!("écran non branché : {erreur:#}");
            }
        }
        Ok(mut_kinesis)
    }
    /// Asks for an image. Without a call, nothing is rendered.
    pub fn redraw(&self) {
        self.surface.request_redraw();
    }

    /// Asks for an image of these outputs alone, one bit each, by rank.
    pub fn redraw_on(&self, sorties: u32) {
        self.surface.request_redraw_on(sorties);
    }

    /// Restarts whole-image rendering, after a time the screen went dark:
    /// the image shown then is gone with the CRTCs that turned off, so the
    /// next one is drawn whole.
    pub(crate) fn restart_image(&mut self) {
        for une in &mut self.sorties {
            une.degats = OutputDamageTracker::from_output(&une.poignee);
        }
        self.redraw();
        // An image asked during the darkness is still waiting: no scan will
        // come to wake it anymore.
        self.render_if_ready();
    }

    /// Takes the screen back after a machine sleep whose return notice was
    /// lost: on a real machine, logind tells of the wake, and the first
    /// input event must find a live session even when the notice drowned
    /// on the way.
    pub fn wake_after_suspend(&mut self) {
        let Some(AccesSession::Logind(logind)) = &mut self.acces else {
            return;
        };
        if !logind.suspendu {
            return;
        }
        logind.suspendu = false;
        info!("réveil : l'écran revient");
        self.wake_card();
        self.restart_image();
    }

    /// Takes the screens of the machine back. Some may have come or gone
    /// meanwhile.
    pub(crate) fn wake_card(&mut self) {
        let Some(carte) = self.surface.card() else {
            return;
        };
        if let Err(erreur) = carte.wake() {
            warn!("réveil : {erreur:#}");
        }
        self.restore_tables();
        self.recheck_screens(true);
    }

    /// Launches a program as a client of Kinesis, and of it alone.
    pub fn launch(&mut self, commande: &[String], regles: Vec<(String, Effet)>) -> Result<()> {
        self.launch_in(commande, regles, None).map(|_| ())
    }

    /// The same, from this folder; says which process it is.
    pub fn launch_in(
        &mut self,
        commande: &[String],
        regles: Vec<(String, Effet)>,
        dossier: Option<&Path>,
    ) -> Result<u32> {
        self.programmes.retain_mut(|programme| {
            let vivant = matches!(programme.try_wait(), Ok(None));
            if !vivant {
                // Gone: the fall-back must not signal its pid again.
                crate::plantage::oublier_enfant(programme.id());
            }
            vivant
        });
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
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .stdin(Stdio::null());
        if let Some(maison) = &self.maison {
            enfant.env("HYPRLAND_INSTANCE_SIGNATURE", maison.signature());
        }
        if let Some(dossier) = dossier {
            enfant.current_dir(dossier);
        }
        // The X11 programs go through Xwayland, when it serves.
        if let Some(ecran) = self.ecran_x11 {
            enfant.env("DISPLAY", format!(":{ecran}"));
        } else {
            enfant.env_remove("DISPLAY");
        }
        let enfant = enfant
            .spawn()
            .with_context(|| format!("lancement de {programme}"))?;
        info!(programme, pid = enfant.id(), "lancé");
        // Registered for the fall-back: at a crash, the child is killed, so
        // none keeps a socket or a device the next instance would need.
        crate::plantage::noter_enfant(enfant.id());
        let pid = enfant.id();
        if !regles.is_empty() {
            self.lances.push((pid, regles));
        }
        self.programmes.push(enfant);
        Ok(pid)
    }

    /// What applies to the windows of this program, if it comes from a launch,
    /// directly or through an intermediary.
    pub fn launch_rules(&self, pid: u32) -> Vec<(String, Effet)> {
        if self.lances.is_empty() {
            return Vec::new();
        }
        lineage(pid)
            .find_map(|pid| self.lances.iter().find(|(lance, _)| *lance == pid))
            .map_or_else(Vec::new, |(_, regles)| regles.clone())
    }

    /// The main output: the one the camera follows, where the layers, the
    /// cursor and the seat live.
    pub fn sortie(&self) -> &Output {
        &self.sorties[0].poignee
    }

    /// The size of the view, in logical pixels.
    pub fn view_size(&self) -> Size<i32, Logical> {
        self.sorties[0].vue()
    }

    /// The mouse on the view of its output, at the center by default.
    pub fn mouse_or_center(&self) -> Point<f64, Logical> {
        self.souris
            .unwrap_or_else(|| self.mouse_view_size().to_f64().downscale(2.0).to_point())
    }

    /// Re-does the place after a change of size, of settings or of the
    /// exclusive zones of the layers: the tiles stop where they start, the way
    /// they do in Hyprland.
    pub fn remeasure(&mut self) {
        let reglages = &self.configuration.reglages;
        let plan = plan_for(self.largest_view(), reglages);
        let regles = reglages.rules();
        self.reserves = self.exclusive_zones();
        self.reserve = self.reserves[0];
        self.monde.configure(plan, self.reserve, regles);
        self.arrange();
    }

    pub fn scale(&self) -> f64 {
        self.sorties[0].echelle()
    }

    /// The top left corner of the view on the plane, snapped to the pixel of
    /// the screen: a view set between two pixels would render all the text
    /// blurry.
    pub fn view_at_pixel(&self) -> Point<i32, Physical> {
        self.camera_of(0)
    }

    /// The same corner, in logical pixels.
    pub fn view(&self) -> Point<f64, Logical> {
        self.view_at_pixel().to_f64().to_logical(self.scale())
    }

    /// Where this output looks, snapped to its own pixel.
    pub fn camera_of(&self, rang: usize) -> Point<i32, Physical> {
        let une = &self.sorties[rang];
        let [x, y] = &une.camera;
        Point::<f64, Logical>::from((x.position, y.position))
            .to_physical(une.echelle())
            .to_i32_round()
    }

    /// Applies the settings that just changed, without interrupting anything.
    pub fn apply_settings(&mut self, avant: &Reglages) {
        let reglages = &self.configuration.reglages;
        for ressort in self.sorties.iter_mut().flat_map(|une| &mut une.camera) {
            ressort.raideur = reglages.camera_stiffness();
        }
        // The magnifier follows the setting: Hyprland lays its zoom down by
        // `cursor.zoom_factor` (A11Y-1), and a step the settings walk over
        // shows at once. The shortcuts move the lens besides it.
        if reglages.zoom.facteur != avant.zoom.facteur {
            self.zoom.facteur = reglages.zoom.facteur.clamp(1.0, 100.0);
        }
        for fond in &mut self.fond {
            fond.invalidate();
        }
        // The reduced motion asks the camera to pose, where it stands: the
        // way it would look once settled, this very image (A11Y-1).
        if reglages.animations.still() {
            for ressort in self.sorties.iter_mut().flat_map(|une| &mut une.camera) {
                ressort.poser(ressort.cible, 0.0);
            }
        }
        let clavier_change =
            reglages.clavier != avant.clavier || self.clavier_en_place != reglages.clavier;
        let echelle_x11_change = reglages.xwayland != avant.xwayland;
        let moteur_change = reglages.rendu != avant.rendu;
        if clavier_change {
            // A device with a keymap of its own may have left the global one
            // on the seat: it comes back even if the settings did not move.
            self.set_keyboard();
        }
        if echelle_x11_change {
            // The scale Xwayland draws its clients at follows the choice.
            let echelle = crate::x11::X11::client_scale(self);
            let client = self.x11.as_ref().map(|x11| x11.client.clone());
            if let Some(client) = &client {
                crate::protocoles::scale_of_client(self, client).set_client_scale(echelle);
            }
        }
        if moteur_change {
            self.tell_renderer_waits();
        }
        self.remeasure();
    }

    /// Leads the view to the screen of this cell, gliding from where it is.
    pub fn visit_cell(&mut self, case: Case) {
        self.monde.visit(case);
        self.derniere_image = None;
        self.arrange();
    }

    /// Releases the view: it joins the screen its momentum carries it to.
    pub fn release_view(&mut self, rang: usize, vitesse: (f64, f64)) {
        // The reduced motion keeps the view where the hand left it: a throw
        // is movement nobody asked to see (A11Y-1).
        let vitesse = if self.configuration.reglages.animations.still() {
            (0.0, 0.0)
        } else {
            vitesse
        };
        let elan = self.configuration.reglages.mouvement.elan;
        let portee = |ressort: &Ressort, v: f64| ressort.position + v * elan;
        let camera = &mut self.sorties[rang].camera;
        let vise = PointDuPlan {
            x: portee(&camera[0], vitesse.0),
            y: portee(&camera[1], vitesse.1),
        };
        camera[0].vitesse = vitesse.0;
        camera[1].vitesse = vitesse.1;
        self.settle_view(rang, vise);
    }

    /// Leads the view of this output there: to this very place of the plane
    /// if it stops anywhere, to the closest screen otherwise.
    pub fn settle_view(&mut self, rang: usize, vise: PointDuPlan) {
        let vue = self.sorties[rang].vue().to_f64();
        let plan = self.monde.plan();
        let marge = plan.margin(vue.into());
        let case = plan.closest(PointDuPlan {
            x: vise.x - marge.x,
            y: vise.y - marge.y,
        });
        // A ball comes to rest with a screen in front.
        if self.ball_of(rang).is_some() || !self.leave_view(rang, vise, case) {
            self.visit_cell(case);
        }
    }

    /// Advances the animation of the view. True if some way remains.
    pub fn advance(&mut self) -> bool {
        let maintenant = Instant::now();
        self.follow_views(maintenant);
        let anime = self.animate(maintenant);
        if self.glisse.is_some() {
            return anime;
        }
        let dt = self
            .derniere_image
            .map_or(1.0 / 120.0, |avant| (maintenant - avant).as_secs_f64());
        let mut en_route = false;
        for ressort in self.sorties.iter_mut().flat_map(|une| &mut une.camera) {
            ressort.avancer(dt);
            en_route |= !ressort.conclure();
        }
        en_route |= self.advance_plane(dt);
        self.derniere_image = en_route.then_some(maintenant);
        // What moves or fades keeps the images coming until it lands
        // (REN-1, QUO-10).
        en_route || anime
    }

    /// True as long as the view has not joined its screen.
    pub fn is_moving(&self) -> bool {
        self.glisse.is_some()
            || self.plane_moves()
            || self
                .sorties
                .iter()
                .flat_map(|une| &une.camera)
                .any(|ressort| ressort.position != ressort.cible)
    }
}

/// A cell has the set size, or the one of the view.
fn plan_for(vue: Size<i32, Logical>, reglages: &Reglages) -> Plan {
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

/// Opens the Wayland socket of Kinesis and serves its clients.
fn listen_wayland(
    boucle: &EventLoop<'static, Kinesis>,
    affichage: Display<Kinesis>,
) -> Result<OsString> {
    let source = ListeningSocketSource::new_auto().context("socket Wayland")?;
    let nom = source.socket_name().to_os_string();
    let poignee = boucle.handle();
    poignee
        .insert_source(
            source,
            |flux: std::os::unix::net::UnixStream, (), kinesis| {
                // The doors of the client are read once, here: the settings of
                // this moment follow it (SEC-2), and the system says who it is.
                let donnees = Client {
                    pid: crate::permissions::pid_of(&flux),
                    permissions: kinesis.configuration.reglages.permissions,
                    ..Default::default()
                };
                if let Err(erreur) = kinesis.affichage.insert_client(flux, Arc::new(donnees)) {
                    warn!(%erreur, "client refusé");
                }
            },
        )
        .map_err(|erreur| erreur.error)?;
    poignee
        .insert_source(
            Generic::new(affichage, Interest::READ, Mode::Level),
            |_, affichage, kinesis| {
                // SAFETY: the source keeps the display until the end of the
                // loop; we neither replace nor close it here.
                #[allow(unsafe_code)]
                let affichage = unsafe { affichage.get_mut() };
                affichage.dispatch_clients(kinesis)?;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(nom)
}

/// What Kinesis keeps of each client.
#[derive(Default)]
pub struct Client {
    pub compositeur: CompositorClientState,
    /// The security context the client came through, when it connected on a
    /// listener another client lent (PRO-3). The ordinary clients have none.
    pub contexte: Option<SecurityContext>,
    /// The pid of the client, told by the system (SO_PEERCRED) when it
    /// connected: the journal of the refusals names it (SEC-2). Zero when
    /// the system could not say.
    pub pid: i64,
    /// The doors this client was given at its connection (SEC-2): what the
    /// sensitive protocols let it ask for.
    pub permissions: crate::reglages::Permissions,
}

impl ClientData for Client {
    fn initialized(&self, _: ClientId) {}

    /// A death of protocol fault is journaled with who it was (the pid) and
    /// why: the forced binds of the doors the settings keep shut say so
    /// (SEC-2), the ordinary faults of the clients say what they died of.
    fn disconnected(&self, _: ClientId, raison: DisconnectReason) {
        let DisconnectReason::ProtocolError(faute) = raison else {
            return;
        };
        match crate::permissions::refusal_of(&faute.message) {
            Some(refus) => warn!(pid = self.pid, faute = %faute.message, "{refus}"),
            None => warn!(
                pid = self.pid,
                faute = %faute.message,
                "client tué pour une faute de protocole sur {}",
                faute.object_interface
            ),
        }
    }
}
