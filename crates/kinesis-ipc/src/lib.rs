//! The protocol for driving Kinesis.
//!
//! One JSON message per line on a Unix socket: a request, a response.
//! The compositor gives the socket path to its clients through the
//! [`VARIABLE`] variable.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Environment variable carrying the socket path.
pub const VARIABLE: &str = "KINESIS_SOCKET";

/// What can be asked of the compositor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Demande {
    /// The full state: camera, screen, windows.
    #[serde(rename = "state")]
    Etat,
    /// Launches a program inside the compositor.
    #[serde(rename = "exec")]
    Lancer(Vec<String>),
    /// Brings the view to a virtual screen, with a slide.
    #[serde(rename = "screen")]
    Ecran {
        #[serde(rename = "column")]
        colonne: i32,
        #[serde(rename = "row")]
        ligne: i32,
    },
    /// Plays a shortcut: keys pressed in order, then released.
    /// The codes are the evdev ones. Reserved for tests.
    #[serde(rename = "keys")]
    Touches(Vec<u32>),
    /// Press or release a key (evdev code).
    #[serde(rename = "key")]
    Touche {
        code: u32,
        #[serde(rename = "pressed")]
        enfoncee: bool,
    },
    /// Bring the mouse to this point of the view, then move the left button.
    #[serde(rename = "mouse")]
    Souris {
        x: f64,
        y: f64,
        #[serde(rename = "button")]
        bouton: Option<bool>,
    },
    /// Reserved for tests (QUO-5): moves the mouse by this much, the way a
    /// real one does, where `Souris` says a place.
    #[serde(rename = "push")]
    Pousser { dx: f64, dy: f64 },
    /// Press or release a mouse button (evdev code), without moving the mouse.
    #[serde(rename = "button")]
    Bouton {
        code: u32,
        #[serde(rename = "pressed")]
        enfonce: bool,
    },
    /// Reserved for tests (ENT-3): brings the pen of the virtual tablet to
    /// this point of the view — the first call adds the tablet and the pen
    /// to the seat — and puts the tip down and back up when `appuyer`.
    /// `sortir` makes the pen leave proximity.
    #[serde(rename = "tablet")]
    Tablette {
        x: f64,
        y: f64,
        #[serde(rename = "press")]
        appuyer: bool,
        #[serde(rename = "leave")]
        sortir: bool,
    },
    /// Reserved for tests: a finger of a touchscreen lands or moves at this
    /// place, in shares of the panel, or leaves it.
    #[serde(rename = "touch")]
    Toucher {
        #[serde(rename = "finger")]
        doigt: u32,
        #[serde(rename = "place")]
        place: Option<(f64, f64)>,
    },
    /// Undoes the last change a tool wrote: a setting, or a whole
    /// [`Demande::Configurer`].
    #[serde(rename = "undo")]
    Annuler,
    /// Declares things without Lua (QUO-25), and keeps what the clients have
    /// of their own (QUO-26): all of them, or none. The answer says why it is
    /// refused, and then nothing was written nor applied.
    #[serde(rename = "configure")]
    Configurer(Configurer),
    /// What a client keeps in its domain, whole. Never declared, its version
    /// is 0.
    #[serde(rename = "read-domain")]
    LireDomaine {
        #[serde(rename = "domain")]
        domaine: String,
    },
    /// The domains declared, and their version.
    #[serde(rename = "list-domains")]
    Domaines,
    /// The last batches that touch this domain, the most recent first;
    /// `kinesis` for the settings of the compositor.
    #[serde(rename = "history")]
    Historique {
        #[serde(rename = "domain")]
        domaine: String,
        #[serde(rename = "limit", default = "history_page")]
        combien: u32,
        /// Only those before this one.
        #[serde(rename = "before", default)]
        avant: Option<i64>,
    },
    /// Takes back the last batch that touches this domain, whole: what it
    /// changed elsewhere, and the version, come back with it.
    #[serde(rename = "undo-domain")]
    AnnulerDomaine {
        #[serde(rename = "domain")]
        domaine: String,
    },
    /// Keeps for good a batch that waits for it; none named, all those that
    /// wait.
    #[serde(rename = "confirm")]
    Confirmer {
        #[serde(rename = "batch", default)]
        lot: Option<i64>,
    },
    /// Takes back a batch that waits to be confirmed, without waiting more.
    #[serde(rename = "revert")]
    Reprendre {
        #[serde(rename = "batch")]
        lot: i64,
    },
    /// Follows what changes in these domains: the connection stays open.
    /// First `done`, then a `changed` for each batch that touches one of
    /// them, whoever wrote it, and a `lua-changed`. Who watches first and
    /// reads next misses nothing.
    #[serde(rename = "watch")]
    Suivre {
        #[serde(rename = "domains")]
        domaines: Vec<String>,
    },
    /// What the tools declared, of this kind or of all. The Lua is not in it.
    #[serde(rename = "read-configuration")]
    LireConfiguration {
        #[serde(rename = "kind", default)]
        espece: Option<Espece>,
    },
    /// The Lua the database keeps for this domain: `kinesis`, for the
    /// compositor itself. That of another is kept without being run.
    #[serde(rename = "read-lua")]
    LireLua {
        #[serde(rename = "domain")]
        domaine: String,
    },
    /// Replaces the Lua of this domain (QUO-24). The answer comes once it is
    /// in place, or says why it is not, and then nothing changed.
    #[serde(rename = "inject-lua")]
    Injecter {
        #[serde(rename = "domain")]
        domaine: String,
        /// What the history will say of it.
        #[serde(rename = "reason")]
        motif: String,
        #[serde(rename = "program")]
        programme: Programme,
        /// The settings it lays down anew: what a tool had put in their
        /// place leaves.
        #[serde(rename = "obsolete")]
        perimes: Vec<String>,
    },
    /// Goes back to the Lua of before the last injection.
    #[serde(rename = "undo-lua")]
    AnnulerLua {
        #[serde(rename = "domain")]
        domaine: String,
    },
    /// Follows the view: the connection stays open and the state goes out on
    /// it at every camera or screen change, without anyone having to ask.
    #[serde(rename = "subscribe")]
    Abonner,
    /// Turns the wheel by that many notches; downward when positive.
    #[serde(rename = "wheel")]
    Molette(i32),
    /// What several fingers draw on a touchpad: a swipe, or a pinch (QUO-4).
    #[serde(rename = "gesture")]
    Geste(Geste),
    /// Captures the next frame as a PNG, at this absolute path.
    Capture(PathBuf),
    /// Adds a virtual output, bound to a new screen of the plan: plugging a
    /// screen in.
    #[serde(rename = "output-add")]
    EcranAjouter,
    /// Unplugs this output (`KINESIS-<ecran>`): its windows join another
    /// screen, and none is lost.
    #[serde(rename = "output-remove")]
    EcranRetirer {
        #[serde(rename = "output")]
        ecran: u32,
    },
    /// Adds an output showing the same screen as `KINESIS-<ecran>`: a
    /// mirror. It renders into its own buffer.
    #[serde(rename = "output-mirror")]
    EcranMiroir {
        #[serde(rename = "output")]
        ecran: u32,
    },
    /// Changes this output's scale and/or transform. The transform is the
    /// `wl_output` one: 0 none, 1 90°, 2 180°, 3 270°, 4 flipped, and 5 to 7
    /// the flipped ones.
    #[serde(rename = "output-set")]
    EcranRegler {
        #[serde(rename = "output")]
        ecran: u32,
        #[serde(rename = "scale")]
        echelle: Option<f64>,
        transform: Option<u32>,
    },
    /// Captures this output's next frame as a PNG, at this absolute path.
    /// Turned, the image has the turned dimensions.
    #[serde(rename = "output-capture")]
    CaptureEcran {
        #[serde(rename = "output")]
        ecran: u32,
        #[serde(rename = "file")]
        fichier: PathBuf,
    },
    /// Reserved for tests: plays what an `output-power` client asks for the
    /// screens, lit (true) or at rest (false).
    #[serde(rename = "power")]
    Veille {
        #[serde(rename = "on")]
        allumee: bool,
    },
    /// Reserved for tests: plays what logind's `PrepareForSleep` signal
    /// tells, the machine about to sleep (true) or just woken up (false).
    /// It runs the very handler the signal drives.
    #[serde(rename = "sleep")]
    Sommeil {
        #[serde(rename = "asleep")]
        dort: bool,
    },
    /// Reserved for tests: reads the configuration again, as a save of its
    /// file does.
    #[serde(rename = "reload")]
    Recharger,
    /// Reserved for tests: provokes a deliberate panic at a safe point, once
    /// the session is fully up, to exercise the fall-back (SÛR-1): the
    /// report of the crash, the give back of the session, and the restart.
    #[serde(rename = "crash")]
    Plante,
    /// Lists the input devices Kinesis reads: their name, their kind, and
    /// the keymap a keyboard puts on the seat.
    #[serde(rename = "devices")]
    Appareils,
    /// Stops the compositor.
    #[serde(rename = "quit")]
    Quitter,
}

/// The fingers of a touchpad: they start, they move, they leave.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Geste {
    #[serde(rename = "begin")]
    Debut {
        #[serde(rename = "fingers")]
        doigts: u32,
        #[serde(rename = "pinch")]
        pincement: bool,
    },
    /// By so much since the last time; the spread is 1 at the start.
    #[serde(rename = "update")]
    Suite {
        x: f64,
        y: f64,
        #[serde(rename = "scale")]
        echelle: f64,
    },
    #[serde(rename = "end")]
    Fin {
        #[serde(rename = "cancelled")]
        annule: bool,
    },
}

/// What a tool can declare without Lua: a setting of Kinesis, or what a
/// function of `hl.*` lays down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Espece {
    /// Named by its path, like `windows.border`.
    #[serde(rename = "setting")]
    Reglage,
    /// `{"keys", "action", "submap", "options"}`; without `keys`, its name
    /// says them. No action: the shortcut of the Lua is taken away.
    Bind,
    /// Named by its output; empty, every other one.
    Monitor,
    WindowRule,
    LayerRule,
    WorkspaceRule,
    /// Named by its device.
    Device,
    Gesture,
    Env,
    /// Launched when the session starts.
    Exec,
    /// A named function in Lua, that the shortcuts, the events and the other
    /// ones call by its name (QUO-31): `{"description", "lua", "on",
    /// "replaces"}`. That of a client starts with its domain: `desktop.open`.
    Procedure,
}

impl Espece {
    pub const TOUTES: [Self; 11] = [
        Self::Reglage,
        Self::Bind,
        Self::Monitor,
        Self::WindowRule,
        Self::LayerRule,
        Self::WorkspaceRule,
        Self::Device,
        Self::Gesture,
        Self::Env,
        Self::Exec,
        Self::Procedure,
    ];

    /// The way it is written.
    pub fn name(self) -> &'static str {
        match self {
            Self::Reglage => "setting",
            Self::Bind => "bind",
            Self::Monitor => "monitor",
            Self::WindowRule => "window_rule",
            Self::LayerRule => "layer_rule",
            Self::WorkspaceRule => "workspace_rule",
            Self::Device => "device",
            Self::Gesture => "gesture",
            Self::Env => "env",
            Self::Exec => "exec",
            Self::Procedure => "procedure",
        }
    }

    pub fn from_name(nom: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|espece| espece.name() == nom)
    }
}

/// One thing declared without Lua.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    #[serde(rename = "kind")]
    pub espece: Espece,
    /// Its name in this kind: declared again, it takes the place of the one
    /// before.
    #[serde(rename = "name")]
    pub nom: String,
    /// Absent or null: forgotten, and what the Lua says of it is back.
    #[serde(rename = "value", default)]
    pub valeur: Option<serde_json::Value>,
}

fn history_page() -> u32 {
    50
}

/// What is to be changed at once: in the compositor, and in the domains of
/// its clients.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configurer {
    /// What the history will say of it.
    #[serde(rename = "reason", default)]
    pub motif: String,
    #[serde(rename = "changes", default)]
    pub changements: Vec<Declaration>,
    #[serde(
        rename = "domains",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub domaines: BTreeMap<String, Depot>,
    /// Without a [`Demande::Confirmer`] within these seconds, Kinesis takes
    /// the batch back by itself: a screen no one sees anything on comes back
    /// (QUO-30).
    #[serde(
        rename = "confirm_within",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub delai: Option<u32>,
    /// Without it, a procedure that already exists and says something else is
    /// a fault: no one writes over it unknowingly (QUO-31).
    #[serde(
        rename = "overwrite",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub ecraser: bool,
}

/// What a client puts in its domain. Kinesis keeps it without knowing what it
/// means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Depot {
    /// The version of its schema these values are written for.
    pub version: u32,
    /// The version it comes from, 0 the first time: the domain moves to
    /// `version` along with these values. Absent, it is already there.
    #[serde(rename = "from", default, skip_serializing_if = "Option::is_none")]
    pub depuis: Option<u32>,
    /// Null: forgotten.
    #[serde(rename = "values", default)]
    pub valeurs: BTreeMap<String, Option<serde_json::Value>>,
}

/// Why something is refused: in a kind of the compositor, or in a domain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Faute {
    #[serde(rename = "kind", default, skip_serializing_if = "Option::is_none")]
    pub espece: Option<Espece>,
    #[serde(rename = "domain", default, skip_serializing_if = "Option::is_none")]
    pub domaine: Option<String>,
    /// Empty, it is about the whole.
    #[serde(rename = "name")]
    pub nom: String,
    pub message: String,
}

impl std::fmt::Display for Faute {
    fn fmt(&self, sortie: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ou = self.domaine.as_deref();
        let ou = ou.or(self.espece.map(Espece::name)).unwrap_or_default();
        match (ou, self.nom.as_str()) {
            ("", "") => write!(sortie, "{}", self.message),
            // The screens that no rule names have an empty name.
            (ou, "") if self.espece.is_none() => write!(sortie, "{ou} : {}", self.message),
            (ou, nom) => write!(sortie, "{ou} « {nom} » : {}", self.message),
        }
    }
}

/// Several things changed at once: what, by whom, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lot {
    /// Greater than that of any batch before.
    #[serde(rename = "batch")]
    pub numero: i64,
    /// The batch it takes back, for an undo.
    #[serde(rename = "undoes", default, skip_serializing_if = "Option::is_none")]
    pub defait: Option<i64>,
    /// It has just been written, and comes back in that many seconds unless
    /// it is confirmed.
    #[serde(
        rename = "confirm_within",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub delai: Option<u32>,
    /// In seconds since 1970.
    #[serde(rename = "at")]
    pub instant: i64,
    pub pid: i64,
    #[serde(rename = "program")]
    pub programme: String,
    #[serde(rename = "reason")]
    pub motif: String,
    /// In the compositor.
    #[serde(rename = "changes")]
    pub changements: Vec<Changement>,
    #[serde(rename = "domains")]
    pub domaines: BTreeMap<String, Evolution>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Changement {
    #[serde(rename = "kind")]
    pub espece: Espece,
    #[serde(rename = "name")]
    pub nom: String,
    #[serde(flatten)]
    pub passage: Passage,
}

/// From what to what; null, the database said nothing of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    #[serde(rename = "before")]
    pub avant: Option<serde_json::Value>,
    #[serde(rename = "after")]
    pub apres: Option<serde_json::Value>,
}

/// What changes in the domain of a client.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Evolution {
    /// Only when the version moves: the new one, and the one before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(rename = "from", default, skip_serializing_if = "Option::is_none")]
    pub depuis: Option<u32>,
    #[serde(rename = "values")]
    pub valeurs: BTreeMap<String, Passage>,
}

/// A configuration in Lua: its texts, and the one that runs first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Programme {
    /// The folder they came from: the images they name are still there.
    #[serde(rename = "folder")]
    pub dossier: String,
    #[serde(rename = "entry")]
    pub entree: String,
    /// Each text by its path in the folder; whole, for one from elsewhere.
    pub sources: BTreeMap<String, String>,
}

/// The response to a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reponse {
    #[serde(rename = "done")]
    Fait,
    #[serde(rename = "state")]
    Etat(Etat),
    /// The input devices, and what each one reads with.
    #[serde(rename = "devices")]
    Appareils(Vec<Appareil>),
    /// It is in place and on disk.
    #[serde(rename = "configured")]
    Configure {
        /// Its number in the history.
        #[serde(rename = "batch")]
        lot: i64,
        /// What is worth knowing, though it was accepted.
        #[serde(rename = "remarks")]
        remarques: Vec<String>,
        /// It comes back in that many seconds, unless it is confirmed.
        #[serde(
            rename = "confirm_within",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        delai: Option<u32>,
    },
    /// The batch is not taken: everything that is wrong in it.
    #[serde(rename = "refused")]
    Refuse(Vec<Faute>),
    #[serde(rename = "configuration")]
    Configuration {
        /// The last change these take into account.
        #[serde(rename = "batch")]
        lot: i64,
        #[serde(rename = "declarations")]
        declarations: Vec<Declaration>,
    },
    #[serde(rename = "domain")]
    Domaine {
        version: u32,
        /// The last change these take into account.
        #[serde(rename = "batch")]
        lot: i64,
        #[serde(rename = "values")]
        valeurs: BTreeMap<String, serde_json::Value>,
    },
    #[serde(rename = "domains")]
    Domaines(BTreeMap<String, u32>),
    #[serde(rename = "history")]
    Historique(Vec<Lot>),
    /// What has just changed: to who watches, and to who undoes.
    #[serde(rename = "changed")]
    Change(Lot),
    /// To who watches: the Lua of this domain is another one.
    #[serde(rename = "lua-changed")]
    LuaChange {
        #[serde(rename = "domain")]
        domaine: String,
    },
    /// What was put back the way it was before.
    #[serde(rename = "undone")]
    Annule(Vec<Declaration>),
    /// The Lua asked for; none, the database keeps none.
    Lua(Option<Programme>),
    #[serde(rename = "error")]
    Erreur(String),
}

/// An input device Kinesis reads, and what it reads with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appareil {
    /// Without capital nor space, the way Hyprland writes it.
    #[serde(rename = "name")]
    pub nom: String,
    /// "keyboard", "mouse" or "touchpad".
    #[serde(rename = "kind")]
    pub espece: String,
    /// The keymap a keyboard puts on the seat; none, the global one.
    #[serde(rename = "layout")]
    pub disposition: Option<String>,
}

/// The state of the compositor at the time of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Etat {
    /// Camera position on the plane, in logical pixels.
    pub camera: (f64, f64),
    /// The targeted virtual screen: (column, row).
    #[serde(rename = "screen")]
    pub ecran: (i32, i32),
    /// Its number.
    #[serde(rename = "number")]
    pub numero: u32,
    /// The shortcut sub-mode; empty means none.
    #[serde(rename = "submap")]
    pub sous_mode: String,
    /// True while a move is under way.
    #[serde(rename = "moving")]
    pub en_mouvement: bool,
    /// Windows wait for one another to change size together.
    #[serde(rename = "waiting", default)]
    pub en_attente: bool,
    /// The magnification of the view, the lens of the accessibility (A11Y-1):
    /// 1.0, closed. A client of the view may show where the lens stands.
    pub zoom: f64,
    /// The scale the plane is drawn at, its semantic zoom (ZOO-1): 1.0, the
    /// plain view.
    #[serde(rename = "plane_scale")]
    pub recul: f64,
    /// How the active screen lays its windows out: "dwindle", "master",
    /// "scrolling", "monocle" or "free".
    #[serde(rename = "layout", default)]
    pub rangement: String,
    /// The islands of the active screen (DISP-10).
    #[serde(rename = "islands", default)]
    pub ilots: Vec<Ilot>,
    /// True while the map of the plane shows on the output of the mouse
    /// (DISP-11).
    #[serde(rename = "minimap", default)]
    pub carte: bool,
    /// Number of frames rendered since startup.
    #[serde(rename = "frames")]
    pub images: u64,
    /// Why the last configuration was ignored, if it was.
    #[serde(rename = "error")]
    pub erreur: Option<String>,
    /// The frames of each output, in order.
    #[serde(rename = "renders")]
    pub rendus: Vec<Rendus>,
    #[serde(rename = "windows")]
    pub fenetres: Vec<Fenetre>,
    /// The sleeping windows (DRI-5): closed, their image at their place.
    #[serde(default)]
    #[serde(rename = "sleeping")]
    pub veilleuses: Vec<Veilleuse>,
}

/// Windows of the free plan that go together under a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ilot {
    #[serde(rename = "name")]
    pub nom: String,
    /// Where it stands on the plane, its borders included.
    pub position: (i32, i32),
    #[serde(rename = "size")]
    pub taille: (i32, i32),
    /// How it lays its windows out; "free", they stay where they are.
    #[serde(rename = "layout")]
    pub rangement: String,
    /// How many windows it has.
    #[serde(rename = "windows")]
    pub fenetres: usize,
    /// It holds the active window.
    pub active: bool,
    /// Its color, `#rrggbb`.
    #[serde(rename = "color", default)]
    pub couleur: String,
}

/// A sleeping window and its place on the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Veilleuse {
    #[serde(rename = "app")]
    pub application: String,
    #[serde(rename = "title")]
    pub titre: String,
    pub position: (i32, i32),
    #[serde(rename = "size")]
    pub taille: (i32, i32),
    /// True while its program is starting again.
    #[serde(rename = "starting")]
    pub en_route: bool,
}

/// The frames of one output: those the card composed, and those the
/// display read in a client's own buffer, without the compositor drawing
/// — the direct path of the fullscreen (AFF-4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rendus {
    /// The output, the `rang` of its `KINESIS-<rang>` name.
    #[serde(rename = "output")]
    pub rang: u32,
    /// Frames composed by Kinesis.
    #[serde(rename = "composed")]
    pub composees: u64,
    /// Frames shown from the client's own buffer.
    #[serde(rename = "direct")]
    pub directs: u64,
    /// True while the display reads a client's buffer as is.
    #[serde(rename = "scanout")]
    pub en_direct: bool,
    /// True when, at the last frame, one fullscreen window stood as the
    /// whole image of this output: the decision of the direct path, even
    /// when its execution is out of reach — a client that hands no dmabuf,
    /// a card that refuses it.
    pub eligible: bool,
    /// True when, at the last frame, the display went without waiting for
    /// its scan (AFF-5): the whole-screening window asked for it — by
    /// `tearing-control` or the `immediate` rule — and the settings
    /// allowed it. At the bench, the decision alone: there is no display
    /// engine to tell a torn frame from a timely one.
    #[serde(rename = "tearing")]
    pub dechirure: bool,
    /// The variable refresh rate the decision asks of this screen (AFF-5):
    /// the rules and the settings, on the fullscreen window they read.
    #[serde(rename = "vrr_wanted")]
    pub vrr_voulu: bool,
    /// Whether a screen said yes (AFF-5). No screen, or one that refused:
    /// false.
    #[serde(rename = "vrr_on")]
    pub vrr_arme: bool,
    /// The HDR the decision asks of this screen (AFF-6): the `cm` rule
    /// saying `hdr`, or a fullscreen window claiming an HDR image — a claim
    /// no client can make at the pinned smithay revision.
    #[serde(rename = "hdr_wanted")]
    pub hdr_voulu: bool,
    /// Whether the screen carried the HDR metadata (AFF-6). No screen, or
    /// one without the `HDR_OUTPUT_METADATA` property: false.
    #[serde(rename = "hdr_on")]
    pub hdr_arme: bool,
    /// True when the decision asks ten bits per channel of this screen
    /// (AFF-6), its `bitdepth` rule.
    #[serde(rename = "ten_bits_wanted")]
    pub dix_bits_voulu: bool,
    /// The bit depth the image of this output runs at (AFF-6): 8 at the
    /// bench, and 10 in a session where the display engine took the wide
    /// format.
    #[serde(rename = "depth")]
    pub profondeur: u8,
    /// What applies the color table a night light laid on this screen
    /// (QUO-27); none, it shows its own colors.
    #[serde(rename = "color_table", default)]
    pub table: Option<Table>,
}

/// What applies the color table of a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Table {
    #[serde(rename = "card")]
    Carte,
    /// Its card has none.
    #[serde(rename = "drawing")]
    Dessin,
}

/// A window and its place on the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fenetre {
    #[serde(rename = "app")]
    pub application: String,
    #[serde(rename = "title")]
    pub titre: String,
    pub position: (i32, i32),
    #[serde(rename = "size")]
    pub taille: (i32, i32),
    /// The number of its screen; none when it is pinned to the view.
    #[serde(rename = "screen")]
    pub ecran: Option<u32>,
    #[serde(rename = "state")]
    pub etat: EtatFenetre,
    pub active: bool,
    /// Its open menus, position then size.
    pub menus: Vec<((i32, i32), (i32, i32))>,
}

/// How a window holds its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EtatFenetre {
    #[serde(rename = "tiled")]
    Rangee,
    #[serde(rename = "floating")]
    Flottante,
    #[serde(rename = "fullscreen")]
    PleinEcran,
    #[serde(rename = "maximized")]
    Maximisee,
}

/// Follows these domains: gives what the compositor says, as it comes, the
/// first `done` included. The end: it is no longer there, or we read too
/// slowly.
pub fn watch(
    socket: &Path,
    domaines: Vec<String>,
) -> io::Result<impl Iterator<Item = io::Result<Reponse>> + use<>> {
    let mut flux = UnixStream::connect(socket)?;
    let mut ligne = serde_json::to_vec(&Demande::Suivre { domaines })?;
    ligne.push(b'\n');
    flux.write_all(&ligne)?;
    let lignes = BufReader::new(flux).lines();
    Ok(lignes.map(|ligne| Ok(serde_json::from_str(&ligne?)?)))
}

/// Sends a request and waits for its response.
pub fn request(socket: &Path, demande: &Demande) -> io::Result<Reponse> {
    request_with_timeout(socket, demande, Duration::from_secs(5))
}

/// Like [`request`], giving the response this much time.
pub fn request_with_timeout(
    socket: &Path,
    demande: &Demande,
    patience: Duration,
) -> io::Result<Reponse> {
    let mut flux = UnixStream::connect(socket)?;
    flux.set_read_timeout(Some(patience))?;
    let mut ligne = serde_json::to_vec(demande)?;
    ligne.push(b'\n');
    flux.write_all(&ligne)?;
    let mut reponse = String::new();
    BufReader::new(flux).read_line(&mut reponse)?;
    if reponse.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Kinesis a fermé la connexion sans répondre",
        ));
    }
    Ok(serde_json::from_str(&reponse)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the clients write by hand, in another language: these forms are
    /// a promise.
    #[test]
    fn the_domains_are_written_so() {
        let demande = r#"{"configure":{"reason":"thème","domains":{"desktop":
            {"version":4,"from":3,"values":{"bar.height":32,"dock.size":null}}}}}"#;
        let Demande::Configurer(voulu) = serde_json::from_str(demande).unwrap() else {
            panic!();
        };
        let depot = &voulu.domaines["desktop"];
        assert_eq!((depot.version, depot.depuis), (4, Some(3)));
        assert_eq!(depot.valeurs["bar.height"], Some(32.into()));
        assert_eq!(depot.valeurs["dock.size"], None);
        assert_eq!(voulu.delai, None);
        let demande = r#"{"configure":{"confirm_within":15}}"#;
        let Demande::Configurer(voulu) = serde_json::from_str(demande).unwrap() else {
            panic!();
        };
        assert_eq!(voulu.delai, Some(15));
        for (demande, lot) in [
            (r#"{"confirm":{}}"#, None),
            (r#"{"confirm":{"batch":7}}"#, Some(7)),
        ] {
            let lue: Demande = serde_json::from_str(demande).unwrap();
            assert_eq!(lue, Demande::Confirmer { lot });
        }
        // A misspelt word is said, not ignored.
        let faute = r#"{"configure":{"domain":{}}}"#;
        assert!(serde_json::from_str::<Demande>(faute).is_err());
        let page = serde_json::from_str(r#"{"history":{"domain":"desktop"}}"#).unwrap();
        let Demande::Historique { combien, avant, .. } = page else {
            panic!();
        };
        assert_eq!((combien, avant), (50, None));

        let passage = |avant: Option<i32>, apres: Option<i32>| Passage {
            avant: avant.map(Into::into),
            apres: apres.map(Into::into),
        };
        let lot = Reponse::Change(Lot {
            numero: 118,
            defait: None,
            delai: None,
            instant: 1000,
            pid: 7,
            programme: "essai".into(),
            motif: String::new(),
            changements: vec![Changement {
                espece: Espece::Reglage,
                nom: "windows.border".into(),
                passage: passage(Some(3), Some(4)),
            }],
            domaines: BTreeMap::from([(
                "desktop".into(),
                Evolution {
                    version: Some(4),
                    depuis: Some(3),
                    valeurs: BTreeMap::from([("bar.height".into(), passage(Some(28), None))]),
                },
            )]),
        });
        let texte = serde_json::to_string(&lot).unwrap();
        assert_eq!(
            texte,
            r#"{"changed":{"batch":118,"at":1000,"pid":7,"program":"essai","reason":"","#
                .to_owned()
                + r#""changes":[{"kind":"setting","name":"windows.border","before":3,"after":4}],"#
                + r#""domains":{"desktop":{"version":4,"from":3,"#
                + r#""values":{"bar.height":{"before":28,"after":null}}}}}}"#
        );
        assert_eq!(serde_json::from_str::<Reponse>(&texte).unwrap(), lot);
    }

    #[test]
    fn a_request_survives_the_round_trip() {
        for demande in [
            Demande::Etat,
            Demande::Lancer(vec!["kitty".into(), "--hold".into()]),
            Demande::Ecran {
                colonne: -1,
                ligne: 2,
            },
            Demande::Capture("/tmp/a.png".into()),
            Demande::EcranAjouter,
            Demande::EcranRetirer { ecran: 2 },
            Demande::EcranMiroir { ecran: 2 },
            Demande::EcranRegler {
                ecran: 2,
                echelle: Some(1.25),
                transform: Some(1),
            },
            Demande::CaptureEcran {
                ecran: 1,
                fichier: "/tmp/b.png".into(),
            },
            Demande::Veille { allumee: false },
            Demande::Sommeil { dort: true },
            Demande::Plante,
        ] {
            let texte = serde_json::to_string(&demande).unwrap();
            assert!(!texte.contains('\n'));
            assert_eq!(serde_json::from_str::<Demande>(&texte).unwrap(), demande);
        }
    }
}
