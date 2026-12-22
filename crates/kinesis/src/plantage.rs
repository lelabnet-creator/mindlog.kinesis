//! The fall-back of a crash (SÛR-1): Kinesis dies, but leaves behind an
//! exploitable trace and a machine the user still holds.
//!
//! A `tracing` layer keeps the last log lines in memory. A panic hook pours
//! them, with the panic itself and a backtrace, into a dated report appended
//! to a fixed file, then gives the screen and the devices back to `logind`,
//! kills the clients that would block the way, and leaves with a failing
//! status. The session manager restarts the compositor on that status —
//! until its start limit decides the loop is a crash loop, stops it, and
//! leaves the text consoles in charge.

use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

const LOGIND: &str = "org.freedesktop.login1";

/// How many log lines the ring keeps for the report: enough to see what the
/// session did in its last moments, small enough to never weigh.
const BORNE: usize = 400;

/// How long the fall-back may wait for `logind` before giving up: a hung bus
/// must not keep a crashed compositor from dying.
const PATIENCE_RENDU: Duration = Duration::from_secs(3);

/// The last log lines, for the report of a crash.
static ANNEAU: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// The children launched as clients: killed at the crash, so none keeps a
/// socket or a device the next instance would need.
static FILS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The devices `logind` lent us, by their numbers: released at the crash.
static APPAREILS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// The session `logind` granted: its bus connection and the path of the
/// session. Kept for the fall-back, which must ask for the release through
/// the same connection — `logind` ties the control to it. Empty outside of
/// a session: a window or the memory of the tests holds none, and a crash
/// there must not touch any session of the machine.
static SEANCE: Mutex<Option<(Connection, OwnedObjectPath)>> = Mutex::new(None);

/// The layer that keeps the last log lines in memory. It only sees what the
/// journal shows: the same filter decides for both, and the report mirrors
/// what the session really said.
pub struct Anneau;

impl<S: Subscriber> Layer<S> for Anneau {
    fn on_event(&self, evenement: &Event<'_>, _contexte: Context<'_, S>) {
        let mut visiteur = Visiteur::default();
        evenement.record(&mut visiteur);
        let meta = evenement.metadata();
        let mut ligne = format!("[{}] {}: {}", meta.level(), meta.target(), visiteur.message);
        for (champ, valeur) in &visiteur.champs {
            let _ = write!(ligne, " {champ}={valeur}");
        }
        let mut anneau = verrou(&ANNEAU);
        if anneau.len() == BORNE {
            anneau.pop_front();
        }
        anneau.push_back(ligne);
    }
}

/// What a log event says: its message first, its fields beside it.
#[derive(Default)]
struct Visiteur {
    message: String,
    champs: Vec<(String, String)>,
}

impl Visit for Visiteur {
    fn record_str(&mut self, champ: &Field, valeur: &str) {
        self.record_debug(champ, &valeur);
    }

    fn record_debug(&mut self, champ: &Field, valeur: &dyn std::fmt::Debug) {
        if champ.name() == "message" {
            let _ = write!(self.message, "{valeur:?}");
        } else {
            self.champs
                .push((champ.name().to_owned(), format!("{valeur:?}")));
        }
    }
}

/// The guard of the locks, even poisoned: a panic elsewhere must not stop
/// the fall-back from reading what it needs.
fn verrou<T>(verrou: &Mutex<T>) -> MutexGuard<'_, T> {
    verrou
        .lock()
        .unwrap_or_else(|empoisonne| empoisonne.into_inner())
}

/// Installs the panic hook. Called once, when the journal starts: every
/// panic of the compositor then takes the fall-back path.
pub fn installer() {
    std::panic::set_hook(Box::new(|info| {
        // A short line first, for the journal of the machine: the file may
        // be out of reach, the error output never is.
        let message = info.payload_as_str().unwrap_or("panique sans message");
        match info.location() {
            Some(lieu) => eprintln!("plantage : {message} ({}:{})", lieu.file(), lieu.line()),
            None => eprintln!("plantage : {message}"),
        }
        let rapport = rapport(info);
        ecrire_rapport(&rapport);
        rendre_la_session();
        tuer_les_fils();
        // Dying, not unwinding: the screen is already back with `logind`,
        // and a failing status is what asks the session manager to bring a
        // compositor back — or, after too many crashes in a row, to stop
        // trying and leave the text consoles in charge.
        std::process::exit(101);
    }));
}

/// The report of the crash: dated, in French, with the panic, its place,
/// the backtrace, and the last lines of the journal — what a bug report
/// needs, even when nothing answers anymore.
fn rapport(info: &std::panic::PanicHookInfo<'_>) -> String {
    let mut texte = String::new();
    let _ = writeln!(texte, "plantage de Kinesis — {}", maintenant());
    let _ = writeln!(texte, "version : {}", version());
    let pretes = verrou(&APPAREILS).len();
    let session = if verrou(&SEANCE).is_some() {
        format!("logind, {pretes} périphérique(s) prêté(s), rendus au plantage")
    } else {
        "aucune : fenêtre ou mémoire".to_owned()
    };
    let _ = writeln!(texte, "session : {session}");
    let fil = std::thread::current();
    let nom = fil.name().unwrap_or("sans nom");
    let message = info.payload_as_str().unwrap_or("panique sans message");
    let _ = writeln!(texte, "panique : {message} (fil « {nom} »)");
    if let Some(lieu) = info.location() {
        let _ = writeln!(
            texte,
            "lieu : {}:{}:{}",
            lieu.file(),
            lieu.line(),
            lieu.column()
        );
    }
    let _ = writeln!(texte, "pile d'appels :\n{}", Backtrace::force_capture());
    let anneau = verrou(&ANNEAU);
    let _ = writeln!(
        texte,
        "dernières lignes du journal ({} sur {}) :",
        anneau.len(),
        BORNE
    );
    for ligne in anneau.iter() {
        let _ = writeln!(texte, "  {ligne}");
    }
    texte
}

/// What `kinesis doctor` knows of the build: the version, the profile, and
/// the machine it runs on.
fn version() -> String {
    let profil = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let noyau = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    format!(
        "Kinesis {}, profil {profil}, {} {}, noyau {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        std::env::consts::OS,
        noyau.trim(),
    )
}

/// The date and time of now, in UTC: no dependency, only calendar
/// arithmetic from the Unix epoch (1970-01-01).
fn maintenant() -> String {
    let ecoule = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duree| duree.as_secs())
        .unwrap_or(0);
    let (jours, reste) = (ecoule / 86_400, ecoule % 86_400);
    let (annee, mois, jour) = jour_civil(jours);
    format!(
        "{annee:04}-{mois:02}-{jour:02} {:02}:{:02}:{:02} UTC",
        reste / 3600,
        reste % 3600 / 60,
        reste % 60,
    )
}

/// The civil date of this many days since the epoch.
fn jour_civil(mut jours: u64) -> (u64, u64, u64) {
    let mut annee = 1970u64;
    loop {
        let duree = if bissextile(annee) { 366 } else { 365 };
        if jours < duree {
            break;
        }
        jours -= duree;
        annee += 1;
    }
    let longueurs = [
        31,
        if bissextile(annee) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mois = 0;
    while jours >= longueurs[mois] {
        jours -= longueurs[mois];
        mois += 1;
    }
    (annee, mois as u64 + 1, jours + 1)
}

fn bissextile(annee: u64) -> bool {
    annee.is_multiple_of(4) && !annee.is_multiple_of(100) || annee.is_multiple_of(400)
}

/// Where the crash reports go, decided once for all: the state directory of
/// the user (`XDG_STATE_HOME`, then the user's default), and for a session
/// run without a home, a system folder.
pub fn fichier_rapport() -> PathBuf {
    let racine = std::env::var_os("XDG_STATE_HOME")
        .filter(|chemin| !chemin.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|maison| PathBuf::from(maison).join(".local/state"))
        })
        .unwrap_or_else(|| PathBuf::from("/var/lib/kinesis"));
    racine.join("kinesis").join("plantages.log")
}

/// Appends the report to the fixed file. If the file cannot take it — disk
/// full, directory missing — the whole report still goes to the error
/// output, where the journal of the machine keeps it.
fn ecrire_rapport(rapport: &str) {
    let fichier = fichier_rapport();
    let ecrit = fs::create_dir_all(fichier.parent().unwrap_or(&fichier))
        .and_then(|()| OpenOptions::new().create(true).append(true).open(&fichier))
        .and_then(|mut sortie| writeln!(sortie, "{rapport}"));
    match ecrit {
        Ok(()) => eprintln!("plantage : rapport écrit dans {}", fichier.display()),
        Err(erreur) => {
            eprintln!("plantage : rapport indisponible ({erreur}) :\n{rapport}");
        }
    }
}

/// Gives the screen and the devices back to `logind`, through the very
/// connection that took the session: `logind` ties the control of a
/// session to the connection that asked for it, a new one would be refused.
/// The work happens in a side thread and waits its patience at most: at the
/// end, a crashed compositor must die even with a hung bus. Without a
/// session of our own — a window or the memory of the tests — nothing is
/// touched: the host compositor keeps what is its.
fn rendre_la_session() {
    let Some((bus, chemin)) = verrou(&SEANCE).clone() else {
        return;
    };
    let appareils = verrou(&APPAREILS).clone();
    let (envoi, reception) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rendu = donner_logind(&bus, &chemin, &appareils);
        let _ = envoi.send(rendu);
    });
    if let Ok(Err(erreur)) = reception.recv_timeout(PATIENCE_RENDU) {
        // `logind` cleans up a dead session leader all the same: the give
        // back is a courtesy, its failure is not worth a delay.
        eprintln!("plantage : la session n'a pas pu être rendue proprement : {erreur}");
    }
}

/// The `logind` round of the give back: the devices first, then the control
/// of the session.
fn donner_logind(
    bus: &Connection,
    chemin: &OwnedObjectPath,
    appareils: &[(u32, u32)],
) -> Result<(), String> {
    let session = Proxy::new(
        bus,
        LOGIND,
        chemin.clone(),
        "org.freedesktop.login1.Session",
    )
    .map_err(|erreur| erreur.to_string())?;
    for appareil in appareils {
        let _ = session.call::<_, _, ()>("ReleaseDevice", appareil);
    }
    session
        .call::<_, _, ()>("ReleaseControl", &())
        .map_err(|erreur| erreur.to_string())
}

/// Kills the client children: at restart, none must keep a socket, a
/// window or a device the next instance would take.
fn tuer_les_fils() {
    for pid in verrou(&FILS).drain(..) {
        // 0 would mean the whole group of this process: never.
        if pid != 0
            && let Some(pid) = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap_or(0))
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
        }
    }
}

/// Registers a client child, to be killed if the compositor crashes.
pub fn noter_enfant(pid: u32) {
    verrou(&FILS).push(pid);
}

/// Forgets a client child that just left, so the fall-back never signals a
/// pid that another process may hold now.
pub fn oublier_enfant(pid: u32) {
    verrou(&FILS).retain(|un| *un != pid);
}

/// Registers a device `logind` lent us, for the release at the crash.
pub fn noter_appareil(numero: (u32, u32)) {
    verrou(&APPAREILS).push(numero);
}

/// Forgets the lent devices: the session went back to `logind` cleanly.
pub fn oublier_appareils() {
    verrou(&APPAREILS).clear();
}

/// Marks that `logind` granted the session itself, and keeps the connection
/// the release must go through: only then may a crash give it back.
pub fn noter_seance(bus: Connection, chemin: OwnedObjectPath) {
    *verrou(&SEANCE) = Some((bus, chemin));
}

/// Forgets the granted session: it went back to `logind` cleanly.
pub fn oublier_seance() {
    *verrou(&SEANCE) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_of_the_epoch_is_right() {
        assert_eq!(jour_civil(0), (1970, 1, 1));
        // Two whole years, then the leap day of 1972, then the day after.
        assert_eq!(jour_civil(730), (1972, 1, 1));
        assert_eq!(jour_civil(789), (1972, 2, 29));
        assert_eq!(jour_civil(790), (1972, 3, 1));
        // The turn of a century that is not leap: 2100 follows 2099.
        assert_eq!(jour_civil(47_481), (2099, 12, 31));
        assert_eq!(jour_civil(47_482), (2100, 1, 1));
    }

    #[test]
    fn a_registered_child_can_be_forgotten() {
        verrou(&FILS).push(1);
        oublier_enfant(1);
        assert!(verrou(&FILS).is_empty());
    }

    #[test]
    fn the_report_says_the_essential() {
        let annee = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duree| duree.as_secs() / 86_400 / 366 + 1970)
            .unwrap_or(1970);
        let texte = maintenant();
        assert!(texte.contains("UTC"));
        assert!(texte.starts_with(&format!("{annee}")));
        assert_eq!(
            fichier_rapport().file_name(),
            Some("plantages.log".as_ref())
        );
    }
}
