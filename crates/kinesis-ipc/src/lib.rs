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
    Etat,
    /// Launches a program inside the compositor.
    Lancer(Vec<String>),
    /// Brings the view to a virtual screen, with a slide.
    Ecran { colonne: i32, ligne: i32 },
    /// Plays a shortcut: keys pressed in order, then released.
    /// The codes are the evdev ones. Reserved for tests.
    Touches(Vec<u32>),
    /// Press or release a key (evdev code).
    Touche { code: u32, enfoncee: bool },
    /// Bring the mouse to this point of the view, then move the left button.
    Souris {
        x: f64,
        y: f64,
        bouton: Option<bool>,
    },
    /// Reserved for tests (QUO-5): moves the mouse by this much, the way a
    /// real one does, where `Souris` says a place.
    Pousser { dx: f64, dy: f64 },
    /// Press or release a mouse button (evdev code), without moving the mouse.
    Bouton { code: u32, enfonce: bool },
    /// Reserved for tests (ENT-3): brings the pen of the virtual tablet to
    /// this point of the view — the first call adds the tablet and the pen
    /// to the seat — and puts the tip down and back up when `appuyer`.
    /// `sortir` makes the pen leave proximity.
    Tablette {
        x: f64,
        y: f64,
        appuyer: bool,
        sortir: bool,
    },
    /// Undoes the last settings change written by a tool.
    Annuler,
    /// The Lua the database keeps for this domain: `kinesis`, for the
    /// compositor itself.
    LireLua { domaine: String },
    /// Replaces the Lua of this domain (QUO-24). The answer comes once it is
    /// in place, or says why it is not, and then nothing changed.
    Injecter {
        domaine: String,
        /// What the history will say of it.
        motif: String,
        programme: Programme,
        /// The settings it lays down anew: what a tool had put in their
        /// place leaves.
        perimes: Vec<String>,
    },
    /// Goes back to the Lua of before the last injection.
    AnnulerLua { domaine: String },
    /// Follows the view: the connection stays open and the state goes out on
    /// it at every camera or screen change, without anyone having to ask.
    Abonner,
    /// Writes the settings database as text into this file.
    Exporter(std::path::PathBuf),
    /// Loads back a database written by [`Demande::Exporter`].
    Importer(std::path::PathBuf),
    /// Turns the wheel by that many notches; downward when positive.
    Molette(i32),
    /// What several fingers draw on a touchpad: a swipe, or a pinch (QUO-4).
    Geste(Geste),
    /// Captures the next frame as a PNG, at this absolute path.
    Capture(PathBuf),
    /// Adds a virtual output, bound to a new screen of the plan: plugging a
    /// screen in.
    EcranAjouter,
    /// Unplugs this output (`KINESIS-<ecran>`): its windows join another
    /// screen, and none is lost.
    EcranRetirer { ecran: u32 },
    /// Adds an output showing the same screen as `KINESIS-<ecran>`: a
    /// mirror. It renders into its own buffer.
    EcranMiroir { ecran: u32 },
    /// Changes this output's scale and/or transform. The transform is the
    /// `wl_output` one: 0 none, 1 90°, 2 180°, 3 270°, 4 flipped, and 5 to 7
    /// the flipped ones.
    EcranRegler {
        ecran: u32,
        echelle: Option<f64>,
        transform: Option<u32>,
    },
    /// Captures this output's next frame as a PNG, at this absolute path.
    /// Turned, the image has the turned dimensions.
    CaptureEcran { ecran: u32, fichier: PathBuf },
    /// Reserved for tests: plays what an `output-power` client asks for the
    /// screens, lit (true) or at rest (false).
    Veille { allumee: bool },
    /// Reserved for tests: plays what logind's `PrepareForSleep` signal
    /// tells, the machine about to sleep (true) or just woken up (false).
    /// It runs the very handler the signal drives.
    Sommeil { dort: bool },
    /// Reserved for tests: reads the configuration again, as a save of its
    /// file does.
    Recharger,
    /// Reserved for tests: provokes a deliberate panic at a safe point, once
    /// the session is fully up, to exercise the fall-back (SÛR-1): the
    /// report of the crash, the give back of the session, and the restart.
    Plante,
    /// Lists the input devices Kinesis reads: their name, their kind, and
    /// the keymap a keyboard puts on the seat.
    Appareils,
    /// Stops the compositor.
    Quitter,
}

/// The fingers of a touchpad: they start, they move, they leave.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Geste {
    Debut {
        doigts: u32,
        pincement: bool,
    },
    /// By so much since the last time; the spread is 1 at the start.
    Suite {
        x: f64,
        y: f64,
        echelle: f64,
    },
    Fin {
        annule: bool,
    },
}

/// A configuration in Lua: its texts, and the one that runs first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Programme {
    /// The folder they came from: the images they name are still there.
    pub dossier: String,
    pub entree: String,
    /// Each text by its path in the folder; whole, for one from elsewhere.
    pub sources: BTreeMap<String, String>,
}

/// The response to a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reponse {
    Fait,
    Etat(Etat),
    /// The input devices, and what each one reads with.
    Appareils(Vec<Appareil>),
    /// The Lua asked for; none, the database keeps none.
    Lua(Option<Programme>),
    Erreur(String),
}

/// An input device Kinesis reads, and what it reads with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appareil {
    /// Without capital nor space, the way Hyprland writes it.
    pub nom: String,
    /// "clavier", "souris" or "pave".
    pub espece: String,
    /// The keymap a keyboard puts on the seat; none, the global one.
    pub disposition: Option<String>,
}

/// The state of the compositor at the time of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Etat {
    /// Camera position on the plane, in logical pixels.
    pub camera: (f64, f64),
    /// The targeted virtual screen: (column, row).
    pub ecran: (i32, i32),
    /// Its number.
    pub numero: u32,
    /// The shortcut sub-mode; empty means none.
    pub sous_mode: String,
    /// True while a move is under way.
    pub en_mouvement: bool,
    /// The magnification of the view, the lens of the accessibility (A11Y-1):
    /// 1.0, closed. A client of the view may show where the lens stands.
    pub zoom: f64,
    /// The scale the plane is drawn at, its semantic zoom (ZOO-1): 1.0, the
    /// plain view.
    pub recul: f64,
    /// Number of frames rendered since startup.
    pub images: u64,
    /// Why the last configuration was ignored, if it was.
    pub erreur: Option<String>,
    /// The frames of each output, in order.
    pub rendus: Vec<Rendus>,
    pub fenetres: Vec<Fenetre>,
    /// The sleeping windows (DRI-5): closed, their image at their place.
    #[serde(default)]
    pub veilleuses: Vec<Veilleuse>,
}

/// A sleeping window and its place on the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Veilleuse {
    pub application: String,
    pub titre: String,
    pub position: (i32, i32),
    pub taille: (i32, i32),
    /// True while its program is starting again.
    pub en_route: bool,
}

/// The frames of one output: those the card composed, and those the
/// display read in a client's own buffer, without the compositor drawing
/// — the direct path of the fullscreen (AFF-4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rendus {
    /// The output, the `rang` of its `KINESIS-<rang>` name.
    pub rang: u32,
    /// Frames composed by Kinesis.
    pub composees: u64,
    /// Frames shown from the client's own buffer.
    pub directs: u64,
    /// True while the display reads a client's buffer as is.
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
    pub dechirure: bool,
    /// The variable refresh rate the decision asks of this screen (AFF-5):
    /// the rules and the settings, on the fullscreen window they read.
    pub vrr_voulu: bool,
    /// Whether a screen said yes (AFF-5). No screen, or one that refused:
    /// false.
    pub vrr_arme: bool,
    /// The HDR the decision asks of this screen (AFF-6): the `cm` rule
    /// saying `hdr`, or a fullscreen window claiming an HDR image — a claim
    /// no client can make at the pinned smithay revision.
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
}

/// A window and its place on the plane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fenetre {
    pub application: String,
    pub titre: String,
    pub position: (i32, i32),
    pub taille: (i32, i32),
    /// The number of its screen; none when it is pinned to the view.
    pub ecran: Option<u32>,
    pub etat: EtatFenetre,
    pub active: bool,
    /// Its open menus, position then size.
    pub menus: Vec<((i32, i32), (i32, i32))>,
}

/// How a window holds its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EtatFenetre {
    Rangee,
    Flottante,
    PleinEcran,
    Maximisee,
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
