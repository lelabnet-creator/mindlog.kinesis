//! The capture of the inputs: `hyprland_input_capture_v1` (ENT-3).
//!
//! The InputCapture portal of hyprdesk binds this protocol the way xdph
//! does (`portal_capture_entrees_wayland.rs`): a manager global, one
//! session per portal session, barriers on the edges of the screens, and
//! an EIS descriptor handed over at the birth of the session. Kinesis
//! serves the whole Wayland contract, with the behavior of Hyprland 0.57.2
//! for the oracle:
//!
//! - a barrier is a segment that covers a whole side of exactly one screen
//!   (`isBarrierValid` of its `src/protocols/InputCapture.cpp`, with the
//!   same `+1` on the far side); anything else dies of the protocol error
//!   `invalid_barrier`, the way its `input-capture:enforce_barriers` (on
//!   by default) does;
//! - the pointer crosses a barrier of an enabled session: the session is
//!   `activated` (the activation id grows by 5, the way Hyprland counts),
//!   and the pointer, the keys and the buttons are all the session's until
//!   a `release`, a `disable`, or the `release_input_capture` dispatcher
//!   gives them back;
//! - the positions of `activated` and `release` are told with the quirk of
//!   Hyprland, measured at the bench by hyprdesk: it reads and writes the
//!   `fixed` of this protocol as raw pixels, so a pixel travels as
//!   value/256 (see `depuis_pixel` and `vers_pixel`);
//! - a session that dies (its client left, or `destroy` of the version 2)
//!   releases everything it held.
//!
//! The honest gap (ENT-3): the captured inputs go nowhere yet. Hyprland
//! sends them over EIS (`libeis`), the descriptor of which the `eis_fd`
//! event carries; Kinesis hands over a real socket pair at the birth of
//! the session — the contract is met, a portal may take it — but speaks no
//! EIS on it: the inputs of a capture stay swallowed, not forwarded, until
//! the EIS server of Kinesis exists.

#[allow(
    dead_code,
    non_camel_case_types,
    non_snake_case,
    unused_imports,
    clippy::all
)]
mod protocole {
    // The generated code reads `wayland_server` one module up — the same
    // build Smithay re-exports, so the resources it serves are ours to
    // dispatch — and names the pure-Rust `wayland_backend` of its
    // interfaces, a direct dependency here.
    use smithay::reexports::wayland_server;

    pub mod __interfaces {
        wayland_scanner::generate_interfaces!("src/hyprland-input-capture-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("src/hyprland-input-capture-v1.xml");
}

use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use smithay::backend::input::InputTime;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource as _};
use smithay::utils::{Logical, Physical, Point};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use tracing::{info, warn};

use crate::etat::Kinesis;
use protocole::hyprland_input_capture_manager_v1::HyprlandInputCaptureManagerV1 as Gestionnaire;
use protocole::hyprland_input_capture_manager_v1::Request as RequeteGestion;
use protocole::hyprland_input_capture_v1::HyprlandInputCaptureV1 as SessionCapture;
use protocole::hyprland_input_capture_v1::Request as RequeteSession;

/// The version of the manager Kinesis lays down: the one of the XML.
const VERSION: u32 = 2;

/// A pixel that travels in the `fixed` of the protocol, the way Hyprland
/// writes it: the raw pixel, told as if it were a fixed point number. Its
/// client reads `fixed` the way its library gives it — pixel/256 — and
/// multiplies back (hyprdesk: `depuis_hyprland`).
fn depuis_pixel(pixel: i32) -> f64 {
    pixel as f64 / 256.0
}

/// The reverse trip: the `fixed` of a `release` comes back as pixel/256,
/// and Hyprland warps to the raw number. `(-1, -1)` means "leave it".
fn vers_pixel(valeur: f64) -> f64 {
    valeur * 256.0
}

/// A barrier: a segment on the edge of a screen, in the global pixels.
struct Barriere {
    /// The session that laid it down.
    session: String,
    /// The id its client chose.
    id: u32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
}

/// Where a session stands: the states of Hyprland — born, allowed to
/// capture, or capturing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Statut {
    Creee,
    Accordee,
    Active,
}

/// A living session: its resource, the handle its client gave, its state,
/// and the socket the EIS descriptor came from (our half, kept so the
/// client's half does not hang up).
struct SessionVivante {
    poignee: String,
    session: SessionCapture,
    statut: Statut,
    activation: u32,
    /// Our half of the EIS socket pair. Nothing is spoken on it yet (the
    /// honest gap); dropped with the session, the client sees it close.
    _eis: UnixStream,
}

impl SessionVivante {
    /// The activation ends, if one runs: `deactivated` leaves.
    fn desactiver(&mut self) {
        if self.statut != Statut::Active {
            return;
        }
        info!(
            session = self.poignee,
            "capture des entrées : activation rendue"
        );
        self.statut = Statut::Accordee;
        self.session.deactivated(self.activation);
    }

    /// No more capture for this session: `disabled` leaves, unless the
    /// session had not been allowed yet.
    fn interdire(&mut self) {
        self.desactiver();
        if self.statut != Statut::Accordee {
            return;
        }
        self.statut = Statut::Creee;
        self.session.disabled();
    }

    /// The capture begins: `activated` leaves, with the position and the
    /// barrier that woke it. False when the session was not allowed to.
    fn activer(&mut self, x: i32, y: i32, barriere: u32) -> bool {
        if self.statut != Statut::Accordee {
            return false;
        }
        // Hyprland counts its activations by five.
        self.activation += 5;
        self.statut = Statut::Active;
        info!(
            session = self.poignee,
            activation = self.activation,
            barriere,
            "capture des entrées : le pointeur a franchi une barrière"
        );
        self.session
            .activated(self.activation, depuis_pixel(x), depuis_pixel(y), barriere);
        true
    }
}

/// What the capture of the inputs keeps, beyond its clients.
#[derive(Default)]
pub struct CapturesEntrees {
    /// The barriers of every session, in the order they arrived.
    barrieres: Vec<Barriere>,
    /// The sessions, in the order they were born.
    sessions: Vec<SessionVivante>,
    /// The handle of the session that holds the inputs, if one does.
    active: Option<String>,
}

/// Lays the manager global down. The clients the settings refuse (SEC-2)
/// do not see it at all, like the other doors.
pub fn create_capture_entrees_global(affichage: &DisplayHandle) {
    affichage.create_global::<Kinesis, Gestionnaire, GestionCaptureEntrees>(
        VERSION,
        GestionCaptureEntrees {
            filter: Box::new(crate::permissions::capture_entrees_filter()),
        },
    );
}

impl CapturesEntrees {
    /// The session of this handle, mutable.
    fn session_mut(&mut self, poignee: &str) -> Option<&mut SessionVivante> {
        self.sessions
            .iter_mut()
            .find(|session| session.poignee == poignee)
    }

    /// A session left (its client closed it, or died): its barriers go
    /// with it. True when it was the one that held the inputs.
    fn oublier_session(&mut self, poignee: &str) -> bool {
        self.barrieres
            .retain(|barriere| barriere.session != poignee);
        self.sessions.retain(|session| session.poignee != poignee);
        let tenait = self.active.as_deref() == Some(poignee);
        if tenait {
            self.active = None;
        }
        tenait
    }
}

impl Kinesis {
    /// True while a capture holds the seat: every input is its (over EIS,
    /// in the contract — the gap that says otherwise is told at the top of
    /// this file).
    pub fn inputs_captured(&self) -> bool {
        self.capture_entrees.active.is_some()
    }

    /// The pointer moved, seen by the capture: the segment it drew, from
    /// its old global place to the new one, may cross a barrier of an
    /// enabled session. The session then wakes (`activated`) and takes the
    /// inputs; the move itself is swallowed — the pointer stays where it
    /// was, the capture owns it from now on. True: the move stops here.
    pub fn capture_entrees_motion(
        &mut self,
        ancien: Point<f64, Logical>,
        nouveau: Point<f64, Logical>,
    ) -> bool {
        if self.inputs_captured() {
            return true;
        }
        // The barriers are told in the pixels of the screens: the segment
        // of the pointer is turned there before the test.
        let ancien = ancien.to_physical(self.scale());
        let nouveau = nouveau.to_physical(self.scale());
        let Some((index, id)) = self.traversee(ancien, nouveau) else {
            return false;
        };
        let poignee = self.capture_entrees.barrieres[index].session.clone();
        let reveille = {
            let Some(session) = self.capture_entrees.session_mut(&poignee) else {
                return false;
            };
            session.activer(nouveau.x as i32, nouveau.y as i32, id)
        };
        if reveille {
            self.capture_entrees.active = Some(poignee);
        }
        reveille
    }

    /// The index of the first barrier of an enabled session the segment
    /// crosses, and its id. The test is the one of Hyprland: the two
    /// segments cross when the parameters s and t of their intersection
    /// both fall in [0, 1].
    fn traversee(
        &self,
        ancien: Point<f64, Physical>,
        nouveau: Point<f64, Physical>,
    ) -> Option<(usize, u32)> {
        for (index, barriere) in self.capture_entrees.barrieres.iter().enumerate() {
            let Some(session) = self
                .capture_entrees
                .sessions
                .iter()
                .find(|session| session.poignee == barriere.session)
            else {
                continue;
            };
            if session.statut != Statut::Accordee {
                continue;
            }
            let bout = Point::from((barriere.x1 as f64, barriere.y1 as f64));
            let cote = Point::from((barriere.x2 as f64, barriere.y2 as f64));
            if se_croisent(ancien, nouveau, bout, cote) {
                return Some((index, barriere.id));
            }
        }
        None
    }

    /// The dispatcher `release_input_capture`: the inputs go back to the
    /// session, every activation ends.
    pub fn force_release_input_capture(&mut self) {
        let Some(poignee) = self.capture_entrees.active.clone() else {
            return;
        };
        info!("capture des entrées : relâche forcée");
        // Hyprland's forceRelease deactivates then disables the session:
        // the client sees `deactivated`, then `disabled`.
        if let Some(session) = self.capture_entrees.session_mut(&poignee) {
            session.desactiver();
            session.interdire();
        }
        self.capture_entrees.active = None;
    }

    /// The rectangles of the screens, in the global pixels, in the order
    /// of the outputs: what a barrier is judged against. Hyprland counts
    /// its monitors up to `width - 1`, and the far side of the next one at
    /// `+1`; the same here.
    fn rectangles_ecrans(&self) -> Vec<(i32, i32, i32, i32)> {
        self.sorties
            .iter()
            .filter_map(|sortie| {
                let geometrie = self.espace.output_geometry(&sortie.poignee)?;
                let loc = geometrie.loc;
                Some((
                    loc.x,
                    loc.y,
                    loc.x + geometrie.size.w - 1,
                    loc.y + geometrie.size.h - 1,
                ))
            })
            .collect()
    }
}

/// Two segments cross, the test of Hyprland (`isLineIntersect`): the
/// parameters s and t of their intersection both fall in [0, 1].
fn se_croisent(
    de: Point<f64, Physical>,
    vers: Point<f64, Physical>,
    bout_a: Point<f64, Physical>,
    bout_b: Point<f64, Physical>,
) -> bool {
    let (s1x, s1y) = (vers.x - de.x, vers.y - de.y);
    let (s2x, s2y) = (bout_b.x - bout_a.x, bout_b.y - bout_a.y);
    let diviseur = -s2x * s1y + s1x * s2y;
    if diviseur == 0.0 {
        return false;
    }
    let s = (-s1y * (de.x - bout_a.x) + s1x * (de.y - bout_a.y)) / diviseur;
    let t = (s2x * (de.y - bout_a.y) - s2y * (de.x - bout_a.x)) / diviseur;
    (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)
}

/// The verdicts of a barrier against one screen: covers its whole side,
/// overlaps it partly, or misses it.
enum Verdict {
    Entiere,
    Partielle,
    Ratee,
}

/// One screen against a barrier, the way Hyprland judges: from its origin
/// to its last pixel on each axis, with the far side of the next screen at
/// `+1`.
fn barriere_contre_ecran(
    (mut x1, mut y1, mut x2, mut y2): (i32, i32, i32, i32),
    ecran: (i32, i32, i32, i32),
) -> Verdict {
    let (mx1, my1, mx2, my2) = ecran;
    if (x1 != x2 && y1 != y2) || (x1 == x2 && y1 == y2) {
        return Verdict::Ratee;
    }
    if x1 > x2 {
        std::mem::swap(&mut x1, &mut x2);
    }
    if y1 > y2 {
        std::mem::swap(&mut y1, &mut y2);
    }
    if x1 == x2 {
        if x1 != mx1 && x1 != mx2 + 1 {
            return Verdict::Ratee;
        }
        if y1 != my1 || y2 != my2 {
            return if (my1 <= y1 && y1 <= my2) || (my1 <= y2 && y2 <= my2) {
                Verdict::Partielle
            } else {
                Verdict::Ratee
            };
        }
    } else if y1 != my1 && y1 != my2 + 1 {
        return Verdict::Ratee;
    } else if x1 != mx1 || x2 != mx2 {
        return if (mx1 <= x1 && x1 <= mx2) || (mx1 <= x2 && x2 <= mx2) {
            Verdict::Partielle
        } else {
            Verdict::Ratee
        };
    }
    Verdict::Entiere
}

/// A barrier is valid when it covers a whole side of exactly one screen,
/// and overlaps no other partly (the same rule as Hyprland).
fn barriere_valide(coordonnees: (i32, i32, i32, i32), ecrans: &[(i32, i32, i32, i32)]) -> bool {
    let mut entieres = 0;
    let mut partielles = 0;
    for ecran in ecrans {
        match barriere_contre_ecran(coordonnees, *ecran) {
            Verdict::Entiere => entieres += 1,
            Verdict::Partielle => partielles += 1,
            Verdict::Ratee => {}
        }
    }
    entieres == 1 && partielles == 0
}

/// The data of the manager global: the door of its clients (SEC-2).
pub struct GestionCaptureEntrees {
    filter: Box<dyn for<'c> Fn(&'c Client) -> bool + Send + Sync>,
}

impl GlobalDispatch2<Gestionnaire, Kinesis> for GestionCaptureEntrees {
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        _: &Client,
        resource: New<Gestionnaire>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        data_init.init(resource, DonneesGestion);
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.filter)(client)
    }
}

/// The data of a manager resource: nothing, the sessions carry their own.
pub struct DonneesGestion;

impl Dispatch2<Gestionnaire, Kinesis> for DonneesGestion {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &Gestionnaire,
        request: RequeteGestion,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            RequeteGestion::CreateSession { session, handle } => {
                // A real socket pair: the descriptor the contract hands
                // over at the birth of the session. Nothing is spoken on
                // it yet — the honest gap of this file.
                let (nous, eux) = match UnixStream::pair() {
                    Ok(couple) => couple,
                    Err(erreur) => {
                        warn!(
                            erreur = %erreur,
                            "capture des entrées : paire de sockets EIS impossible"
                        );
                        return;
                    }
                };
                let session = data_init.init(session, DonneesSession { poignee: handle });
                let poignee = session
                    .data::<DonneesSession>()
                    .map(|donnees| donnees.poignee.clone())
                    .unwrap_or_default();
                info!(session = poignee, "capture des entrées : nouvelle session");
                session.eis_fd(eux.as_fd());
                etat.capture_entrees.sessions.push(SessionVivante {
                    poignee,
                    session,
                    statut: Statut::Creee,
                    activation: 0,
                    _eis: nous,
                });
            }
        }
    }
}

/// The data of a session resource: the handle its client gave.
pub struct DonneesSession {
    poignee: String,
}

impl Dispatch2<SessionCapture, Kinesis> for DonneesSession {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        session: &SessionCapture,
        request: RequeteSession,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            RequeteSession::ClearBarriers => {
                etat.capture_entrees
                    .barrieres
                    .retain(|barriere| barriere.session != self.poignee);
            }
            RequeteSession::AddBarrier {
                zone_set: _,
                id,
                x1,
                y1,
                x2,
                y2,
            } => {
                // Hyprland 0.57 reinterprets the uint as i32: the screens
                // of the left or above carry negative coordinates, told in
                // two's complement.
                let coordonnees = (x1 as i32, y1 as i32, x2 as i32, y2 as i32);
                let ecrans = etat.rectangles_ecrans();
                if !barriere_valide(coordonnees, &ecrans) {
                    session.post_error(
                        protocole::hyprland_input_capture_v1::Error::InvalidBarrier,
                        format!("la barrière {} ne couvre aucun côté entier d'un écran", id),
                    );
                    return;
                }
                etat.capture_entrees.barrieres.push(Barriere {
                    session: self.poignee.clone(),
                    id,
                    x1: coordonnees.0,
                    y1: coordonnees.1,
                    x2: coordonnees.2,
                    y2: coordonnees.3,
                });
            }
            RequeteSession::Enable => {
                if let Some(session_vivante) = etat.capture_entrees.session_mut(&self.poignee) {
                    session_vivante.statut = Statut::Accordee;
                }
            }
            RequeteSession::Disable => {
                if let Some(session_vivante) = etat.capture_entrees.session_mut(&self.poignee) {
                    session_vivante.interdire();
                }
            }
            RequeteSession::Release {
                activation_id,
                x,
                y,
            } => {
                if let Some(session_vivante) = etat.capture_entrees.session_mut(&self.poignee) {
                    if activation_id != session_vivante.activation {
                        // An id we do not know: Hyprland warns and releases
                        // all the same — the inputs must come back
                        // whatever the client says.
                        warn!(
                            session = self.poignee,
                            activation = activation_id,
                            attendue = session_vivante.activation,
                            "capture des entrées : activation inconnue, relâche quand même"
                        );
                    }
                    session_vivante.desactiver();
                }
                etat.capture_entrees.active = None;
                if x != -1.0 && y != -1.0 {
                    // Hyprland warps straight to the point, without going
                    // through the capture again: a release that lands
                    // across the barrier must not wake it back. The point
                    // is a global pixel; the view wants it logical, past
                    // the camera.
                    let echelle = etat.scale();
                    let vue = etat.view();
                    let point = Point::from((
                        vers_pixel(x) / echelle - vue.x,
                        vers_pixel(y) / echelle - vue.y,
                    ));
                    etat.move_pointer_point(point, InputTime::now());
                }
            }
            RequeteSession::Destroy => {
                // The destructor: the object leaves after this request,
                // the cleaning happens in `destroyed`.
            }
        }
    }

    fn destroyed(
        &self,
        etat: &mut Kinesis,
        _: smithay::reexports::wayland_server::backend::ClientId,
        _: &SessionCapture,
    ) {
        if etat.capture_entrees.oublier_session(&self.poignee) {
            info!(
                session = self.poignee,
                "capture des entrées : la session est partie, relâche"
            );
        }
    }
}
