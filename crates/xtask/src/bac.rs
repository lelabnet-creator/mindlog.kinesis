//! The sandbox: Kinesis in a window, isolated from the session.
//!
//! Everything Kinesis and its test clients write goes into a temporary
//! directory, deleted on close. The host session is only seen through its
//! Wayland socket, for the time it takes to open the window.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Demande, Reponse};

/// The test terminal, without the user's configuration.
const TERMINAL: &str = "kitty --config NONE -o confirm_os_window_close=0";

/// The log of a run on the real screen, where nothing else is displayed.
const JOURNAL: &str = "target/session.log";

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Rebuilds and restarts on every file save.
    pub suivre: bool,
    /// Test programs; a terminal when the list is empty.
    pub programmes: Vec<String>,
    /// Nothing is launched in the sandbox, not even a terminal.
    pub vide: bool,
    /// Kinesis takes the screen, instead of opening a window in the session.
    pub session: bool,
    /// The configuration to read; none, the one of the repository.
    pub configuration: Option<PathBuf>,
    /// Kinesis opens nothing on screen: only its answers are of interest.
    pub sans_fenetre: bool,
}

/// The sandbox temporary directory, deleted when it is left.
struct Dossier(PathBuf);

impl Dossier {
    fn new() -> Result<Self> {
        let chemin = std::env::temp_dir().join(format!("kinesis-bac-{}", std::process::id()));
        fs::create_dir(&chemin).with_context(|| format!("création de {}", chemin.display()))?;
        let dossier = Self(chemin);
        for nom in ["session", "maison", "config", "donnees", "cache", "etat"] {
            let sous_dossier = dossier.0.join(nom);
            fs::create_dir(&sous_dossier)?;
            fs::set_permissions(&sous_dossier, fs::Permissions::from_mode(0o700))?;
        }
        Ok(dossier)
    }
}

impl Drop for Dossier {
    fn drop(&mut self) {
        // Test clients shut down right after Kinesis, and readily recreate
        // their directory: we wait for them to end before deleting, forcing
        // the stragglers out.
        wait_for_departures(&self.0);
        if let Err(erreur) = fs::remove_dir_all(&self.0) {
            eprintln!("à effacer à la main : {} ({erreur})", self.0.display());
        }
    }
}

/// Waits for the programs of this sandbox to end, and forces the stragglers
/// out: they still write in its directory.
fn wait_for_departures(dossier: &Path) {
    for tour in 0..40 {
        let occupants = occupants(dossier);
        if occupants.is_empty() {
            break;
        }
        if tour == 20 {
            let _ = Command::new("kill").args(&occupants).status();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The programs born in this sandbox: those whose environment names its
/// directory, unique to each opening.
fn occupants(dossier: &Path) -> Vec<String> {
    let marque = format!("XDG_RUNTIME_DIR={}/", dossier.display());
    let Ok(processus) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    processus
        .filter_map(Result::ok)
        .filter_map(|entree| entree.file_name().into_string().ok())
        .filter(|nom| nom.bytes().all(|octet| octet.is_ascii_digit()))
        .filter(|pid| {
            fs::read(format!("/proc/{pid}/environ")).is_ok_and(|environ| {
                environ
                    .split(|&octet| octet == 0)
                    .any(|variable| variable.starts_with(marque.as_bytes()))
            })
        })
        .collect()
}

/// The absolute path of the host session's Wayland socket.
fn host_socket(affichage: Option<&OsStr>, session: Option<&OsStr>) -> Result<PathBuf> {
    let affichage =
        affichage.context("WAYLAND_DISPLAY absent : le bac s'ouvre dans une session Wayland")?;
    // `join` keeps an already absolute path.
    let socket = Path::new(session.unwrap_or_default()).join(affichage);
    if !socket.is_absolute() {
        bail!("XDG_RUNTIME_DIR absent : socket Wayland introuvable");
    }
    Ok(socket)
}

/// The file that says where to talk to the open sandbox.
pub(crate) fn pointer_file(racine: &Path) -> PathBuf {
    racine.join("target/bac-a-sable")
}

/// The absolute path of the workspace root.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

fn compile(racine: &Path) -> Result<bool> {
    let statut = Command::new(env!("CARGO"))
        // With the programs of the demonstrations.
        .args(["build", "--quiet", "-p", "kinesis", "-p", "kinesis-banc"])
        .current_dir(racine)
        .status()
        .context("cargo build")?;
    Ok(statut.success())
}

/// The host session's Wayland socket, read from the environment.
pub(crate) fn host_session_socket() -> Result<PathBuf> {
    host_socket(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
    )
}

/// A built and ready sandbox, for the other commands.
pub(crate) struct Bac {
    racine: PathBuf,
    dossier: Dossier,
}

impl Bac {
    pub fn new(racine: &Path) -> Result<Self> {
        if !compile(racine)? {
            bail!("la compilation a échoué");
        }
        // Ctrl-C stops Kinesis; we outlive it for the time it takes to clean
        // everything up.
        ctrlc::set_handler(|| {}).context("interception de Ctrl-C")?;
        Ok(Self {
            racine: racine.to_owned(),
            dossier: Dossier::new()?,
        })
    }

    /// The sandbox temporary directory.
    pub fn directory(&self) -> &Path {
        &self.dossier.0
    }

    /// Forgets what the previous Kinesis kept: settings, favorites.
    pub fn reset(&self) -> Result<()> {
        wait_for_departures(&self.dossier.0);
        // The database of settings stands beside the configuration.
        for nom in ["config", "donnees", "etat", "cache"] {
            let dossier = self.dossier.0.join(nom);
            fs::remove_dir_all(&dossier)?;
            fs::create_dir(&dossier)?;
            fs::set_permissions(&dossier, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    /// Starts Kinesis and returns its control socket.
    pub fn start(&self, options: &Options) -> Result<(Child, PathBuf)> {
        let mut kinesis = spawn_kinesis(&self.racine, &self.dossier.0, options)?;
        let socket = wait_until_ready(&self.racine, &self.dossier.0, &mut kinesis)?;
        Ok((kinesis, socket))
    }
}

impl Drop for Bac {
    fn drop(&mut self) {
        let _ = fs::remove_file(pointer_file(&self.racine));
    }
}

/// Spawns the Kinesis binary with the sandbox environment.
fn spawn_kinesis(racine: &Path, dossier: &Path, options: &Options) -> Result<Child> {
    let mut commande = Command::new(racine.join("target/debug/kinesis"));
    if options.session {
        let journal = fs::File::create(racine.join(JOURNAL))?;
        commande
            .arg("--session")
            .env_remove("WAYLAND_DISPLAY")
            .stdout(journal.try_clone()?)
            .stderr(journal);
    } else if options.sans_fenetre {
        commande
            .args(["--headless", "1280x800"])
            .env_remove("WAYLAND_DISPLAY");
    } else {
        commande.env("WAYLAND_DISPLAY", host_session_socket()?);
    }
    let configuration = options.configuration.clone();
    let configuration = configuration.unwrap_or_else(|| racine.join("kinesis.lua"));
    if options.programmes.is_empty() && !options.vide {
        commande.args(["--exec", TERMINAL]);
    }
    for programme in &options.programmes {
        commande.args(["--exec", programme]);
    }
    commande
        .current_dir(dossier.join("maison"))
        .env("KINESIS_TERMINAL", TERMINAL)
        .env("KINESIS_CONFIG", configuration)
        .env("XDG_RUNTIME_DIR", dossier.join("session"))
        .env("HOME", dossier.join("maison"))
        .env("XDG_CONFIG_HOME", dossier.join("config"))
        .env("XDG_DATA_HOME", dossier.join("donnees"))
        .env("XDG_CACHE_HOME", dossier.join("cache"))
        .env("XDG_STATE_HOME", dossier.join("etat"));
    // Nothing from the host session may be commanded from the sandbox.
    let hote = std::env::vars_os().map(|(nom, _)| nom).filter(|nom| {
        let nom = nom.as_encoded_bytes();
        nom.starts_with(b"HYPR") || nom.starts_with(b"KITTY")
    });
    for variable in hote.chain(["DISPLAY".into(), "DBUS_SESSION_BUS_ADDRESS".into()]) {
        commande.env_remove(variable);
    }
    commande.spawn().context("lancement de Kinesis")
}

/// Waits for Kinesis to answer, and records where to talk to it.
fn wait_until_ready(racine: &Path, dossier: &Path, kinesis: &mut Child) -> Result<PathBuf> {
    let limite = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limite {
        if let Some(statut) = kinesis.try_wait()? {
            bail!("Kinesis s'est arrêté au démarrage ({statut})");
        }
        let socket = fs::read_dir(dossier.join("session"))?
            .filter_map(Result::ok)
            .map(|entree| entree.path())
            .find(|chemin| {
                chemin
                    .extension()
                    .is_some_and(|extension| extension == "sock")
            });
        if let Some(socket) = socket
            && kinesis_ipc::request(&socket, &Demande::Etat).is_ok()
        {
            fs::write(pointer_file(racine), socket.as_os_str().as_encoded_bytes())?;
            return Ok(socket);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = kinesis.kill();
    bail!("Kinesis ne répond pas après 10 secondes");
}

/// The date of the last modification of the sources.
fn latest_modification(racine: &Path) -> SystemTime {
    fn walk(chemin: &Path, plus_recent: &mut SystemTime) {
        let Ok(entrees) = fs::read_dir(chemin) else {
            return;
        };
        for entree in entrees.filter_map(Result::ok) {
            let Ok(details) = entree.metadata() else {
                continue;
            };
            if details.is_dir() {
                walk(&entree.path(), plus_recent);
            } else if let Ok(date) = details.modified() {
                *plus_recent = (*plus_recent).max(date);
            }
        }
    }
    let mut plus_recent = SystemTime::UNIX_EPOCH;
    for crate_suivie in ["kinesis", "kinesis-core", "kinesis-motion", "kinesis-ipc"] {
        walk(&racine.join("crates").join(crate_suivie), &mut plus_recent);
    }
    plus_recent
}

/// Opens the sandbox and keeps it open until its window is closed.
pub fn open(options: &Options) -> Result<()> {
    let racine = workspace_root();
    let bac = Bac::new(&racine)?;
    let statut = keep_open(&bac, options)?;
    if !statut.success() {
        bail!("Kinesis s'est arrêté : {statut}");
    }
    Ok(())
}

/// Runs Kinesis in the sandbox, restarting it on source changes when
/// `options.suivre` is set.
fn keep_open(bac: &Bac, options: &Options) -> Result<ExitStatus> {
    let racine = &bac.racine;
    let mut vues = latest_modification(racine);
    let mut ecran = None;
    loop {
        let depart = Instant::now();
        let (mut kinesis, socket) = bac.start(options)?;
        eprintln!("bac à sable ouvert en {} ms", depart.elapsed().as_millis());
        if let Some((colonne, ligne)) = ecran {
            let _ = kinesis_ipc::request(&socket, &Demande::Ecran { colonne, ligne });
        }
        if !options.suivre {
            return Ok(kinesis.wait()?);
        }
        loop {
            if let Some(statut) = kinesis.try_wait()? {
                return Ok(statut);
            }
            let date = latest_modification(racine);
            if date > vues {
                vues = date;
                eprintln!("modification vue : compilation…");
                // An error leaves the running sandbox open.
                if compile(racine)? {
                    if let Ok(Reponse::Etat(etat)) = kinesis_ipc::request(&socket, &Demande::Etat) {
                        ecran = Some(etat.ecran);
                    }
                    let _ = kinesis_ipc::request(&socket, &Demande::Quitter);
                    kinesis.wait()?;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// `cargo xtask session`: tries Kinesis on the real screen, from a console.
///
/// The run ends on its own: a screen left black blocks no one.
pub fn session(duree: Duration) -> Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some() {
        bail!(
            "une session graphique tient déjà cet écran. Ouvrir une console \
             (Ctrl + Alt + F3), s'y connecter, et relancer la commande là"
        );
    }
    let racine = workspace_root();
    let bac = Bac::new(&racine)?;
    let options = Options {
        session: true,
        ..Options::default()
    };
    println!(
        "Kinesis prend l'écran pour {} secondes. Ctrl + Alt + F1 à F12 : autre console.",
        duree.as_secs()
    );
    let (mut kinesis, socket) = bac
        .start(&options)
        .with_context(|| format!("voir {JOURNAL}"))?;
    let _ = kinesis_ipc::request(
        &socket,
        &Demande::Capture(racine.join("target/session.png")),
    );
    let fin = Instant::now() + duree;
    while Instant::now() < fin && kinesis.try_wait()?.is_none() {
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Ok(Reponse::Etat(etat)) = kinesis_ipc::request(&socket, &Demande::Etat) {
        println!("{} images dessinées", etat.images);
    }
    let _ = kinesis_ipc::request(&socket, &Demande::Quitter);
    let limite = Instant::now() + Duration::from_secs(3);
    while Instant::now() < limite && kinesis.try_wait()?.is_none() {
        std::thread::sleep(Duration::from_millis(20));
    }
    // No effect if it already stopped: logind restores the console.
    let _ = kinesis.kill();
    let statut = kinesis.wait()?;
    println!("Kinesis s'est arrêté ({statut}). Journal : {JOURNAL}");
    Ok(())
}

/// Forwards a `kinesis msg …` command to the open sandbox.
pub fn message(arguments: &[String]) -> Result<ExitStatus> {
    let racine = workspace_root();
    let socket = fs::read_to_string(pointer_file(&racine)).context("aucun bac à sable ouvert")?;
    Command::new(racine.join("target/debug/kinesis"))
        .arg("msg")
        .args(arguments)
        .env(kinesis_ipc::VARIABLE, socket)
        .status()
        .context("kinesis msg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_socket_becomes_absolute() {
        let chemin = |affichage: &str, session: Option<&str>| {
            host_socket(Some(OsStr::new(affichage)), session.map(OsStr::new)).ok()
        };
        assert_eq!(
            chemin("wayland-1", Some("/run/user/1000")),
            Some("/run/user/1000/wayland-1".into())
        );
        assert_eq!(
            chemin("/tmp/w", Some("/run/user/1000")),
            Some("/tmp/w".into())
        );
        assert_eq!(chemin("wayland-1", None), None);
    }

    #[test]
    fn directory_disappears_with_the_sandbox() {
        let dossier = Dossier::new().unwrap();
        let chemin = dossier.0.clone();
        assert!(chemin.join("session").is_dir());
        drop(dossier);
        assert!(!chemin.exists());
    }
}
