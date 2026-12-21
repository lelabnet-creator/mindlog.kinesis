//! Le bac à sable : Kinesis dans une fenêtre, isolé de la session.
//!
//! Tout ce que Kinesis et ses clients écrivent va dans un dossier temporaire,
//! effacé à la fermeture. La session hôte n'est vue que par son socket
//! Wayland, le temps d'ouvrir la fenêtre.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Demande, Reponse};

/// Le terminal d'essai, sans la configuration de l'utilisateur.
const TERMINAL: &str = "kitty --config NONE -o confirm_os_window_close=0";

/// Le journal d'un essai sur l'écran réel, où rien d'autre ne s'affiche.
const JOURNAL: &str = "target/session.log";

/// Ce que demande la ligne de commande.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Recompile et relance à chaque enregistrement.
    pub suivre: bool,
    /// Programmes d'essai ; un terminal si la liste est vide.
    pub programmes: Vec<String>,
    /// Rien n'est lancé dans le bac, pas même un terminal.
    pub vide: bool,
    /// Kinesis prend l'écran, au lieu d'ouvrir une fenêtre dans la session.
    pub session: bool,
}

/// Le dossier temporaire du bac, effacé quand on le quitte.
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
        // Les clients d'essai se ferment juste après Kinesis, et recréent
        // volontiers leur dossier : on attend leur fin avant d'effacer, en
        // l'imposant à ceux qui traînent.
        for tour in 0..40 {
            let occupants = occupants(&self.0);
            if occupants.is_empty() {
                break;
            }
            if tour == 20 {
                let _ = Command::new("kill").args(&occupants).status();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Err(erreur) = fs::remove_dir_all(&self.0) {
            eprintln!("à effacer à la main : {} ({erreur})", self.0.display());
        }
    }
}

/// Les programmes nés dans ce bac : ceux dont l'environnement nomme son
/// dossier, unique à chaque ouverture.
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

/// Le chemin absolu du socket Wayland de la session hôte.
fn socket_hote(affichage: Option<&OsStr>, session: Option<&OsStr>) -> Result<PathBuf> {
    let affichage =
        affichage.context("WAYLAND_DISPLAY absent : le bac s'ouvre dans une session Wayland")?;
    // `join` garde un chemin déjà absolu.
    let socket = Path::new(session.unwrap_or_default()).join(affichage);
    if !socket.is_absolute() {
        bail!("XDG_RUNTIME_DIR absent : socket Wayland introuvable");
    }
    Ok(socket)
}

/// Le fichier qui dit où parler au bac ouvert.
pub(crate) fn repere(racine: &Path) -> PathBuf {
    racine.join("target/bac-a-sable")
}

pub fn racine() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

fn compiler(racine: &Path) -> Result<bool> {
    let statut = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "-p", "kinesis"])
        .current_dir(racine)
        .status()
        .context("cargo build")?;
    Ok(statut.success())
}

/// Le socket Wayland de la session hôte.
pub(crate) fn session_hote() -> Result<PathBuf> {
    socket_hote(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
    )
}

/// Un bac compilé et prêt, pour les autres commandes.
pub(crate) struct Bac {
    racine: PathBuf,
    dossier: Dossier,
}

impl Bac {
    pub fn new(racine: &Path) -> Result<Self> {
        if !compiler(racine)? {
            bail!("la compilation a échoué");
        }
        // Ctrl-C arrête Kinesis ; nous lui survivons le temps de tout effacer.
        ctrlc::set_handler(|| {}).context("interception de Ctrl-C")?;
        Ok(Self {
            racine: racine.to_owned(),
            dossier: Dossier::new()?,
        })
    }

    pub fn dossier(&self) -> &Path {
        &self.dossier.0
    }

    /// Lance Kinesis et rend son socket de pilotage.
    pub fn demarrer(&self, options: &Options) -> Result<(Child, PathBuf)> {
        let mut kinesis = demarrer(&self.racine, &self.dossier.0, options)?;
        let socket = attendre(&self.racine, &self.dossier.0, &mut kinesis)?;
        Ok((kinesis, socket))
    }
}

impl Drop for Bac {
    fn drop(&mut self) {
        let _ = fs::remove_file(repere(&self.racine));
    }
}

fn demarrer(racine: &Path, dossier: &Path, options: &Options) -> Result<Child> {
    let mut commande = Command::new(racine.join("target/debug/kinesis"));
    if options.session {
        let journal = fs::File::create(racine.join(JOURNAL))?;
        commande
            .arg("--session")
            .env_remove("WAYLAND_DISPLAY")
            .stdout(journal.try_clone()?)
            .stderr(journal);
    } else {
        commande.env("WAYLAND_DISPLAY", session_hote()?);
    }
    if options.programmes.is_empty() && !options.vide {
        commande.args(["--lancer", TERMINAL]);
    }
    for programme in &options.programmes {
        commande.args(["--lancer", programme]);
    }
    commande
        .current_dir(dossier.join("maison"))
        .env("KINESIS_TERMINAL", TERMINAL)
        .env("KINESIS_REGLAGES", racine.join("reglages.toml"))
        .env("XDG_RUNTIME_DIR", dossier.join("session"))
        .env("HOME", dossier.join("maison"))
        .env("XDG_CONFIG_HOME", dossier.join("config"))
        .env("XDG_DATA_HOME", dossier.join("donnees"))
        .env("XDG_CACHE_HOME", dossier.join("cache"))
        .env("XDG_STATE_HOME", dossier.join("etat"));
    // Rien de la session hôte ne doit pouvoir être commandé depuis le bac.
    let hote = std::env::vars_os().map(|(nom, _)| nom).filter(|nom| {
        let nom = nom.as_encoded_bytes();
        nom.starts_with(b"HYPR") || nom.starts_with(b"KITTY")
    });
    for variable in hote.chain(["DISPLAY".into(), "DBUS_SESSION_BUS_ADDRESS".into()]) {
        commande.env_remove(variable);
    }
    commande.spawn().context("lancement de Kinesis")
}

/// Attend que Kinesis réponde, et note où lui parler.
fn attendre(racine: &Path, dossier: &Path, kinesis: &mut Child) -> Result<PathBuf> {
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
            && kinesis_ipc::demander(&socket, &Demande::Etat).is_ok()
        {
            fs::write(repere(racine), socket.as_os_str().as_encoded_bytes())?;
            return Ok(socket);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = kinesis.kill();
    bail!("Kinesis ne répond pas après 10 secondes");
}

/// La date de la dernière modification des sources.
fn derniere_modification(racine: &Path) -> SystemTime {
    fn parcourir(chemin: &Path, plus_recent: &mut SystemTime) {
        let Ok(entrees) = fs::read_dir(chemin) else {
            return;
        };
        for entree in entrees.filter_map(Result::ok) {
            let Ok(details) = entree.metadata() else {
                continue;
            };
            if details.is_dir() {
                parcourir(&entree.path(), plus_recent);
            } else if let Ok(date) = details.modified() {
                *plus_recent = (*plus_recent).max(date);
            }
        }
    }
    let mut plus_recent = SystemTime::UNIX_EPOCH;
    for crate_suivie in ["kinesis", "kinesis-core", "kinesis-motion", "kinesis-ipc"] {
        parcourir(&racine.join("crates").join(crate_suivie), &mut plus_recent);
    }
    plus_recent
}

/// Ouvre le bac et le garde ouvert jusqu'à la fermeture de sa fenêtre.
pub fn ouvrir(options: &Options) -> Result<()> {
    let racine = racine();
    let bac = Bac::new(&racine)?;
    let statut = garder(&bac, options)?;
    if !statut.success() {
        bail!("Kinesis s'est arrêté : {statut}");
    }
    Ok(())
}

fn garder(bac: &Bac, options: &Options) -> Result<ExitStatus> {
    let racine = &bac.racine;
    let mut vues = derniere_modification(racine);
    let mut ecran = None;
    loop {
        let depart = Instant::now();
        let (mut kinesis, socket) = bac.demarrer(options)?;
        eprintln!("bac à sable ouvert en {} ms", depart.elapsed().as_millis());
        if let Some((colonne, ligne)) = ecran {
            let _ = kinesis_ipc::demander(&socket, &Demande::Ecran { colonne, ligne });
        }
        if !options.suivre {
            return Ok(kinesis.wait()?);
        }
        loop {
            if let Some(statut) = kinesis.try_wait()? {
                return Ok(statut);
            }
            let date = derniere_modification(racine);
            if date > vues {
                vues = date;
                eprintln!("modification vue : compilation…");
                // Une erreur laisse le bac en cours ouvert.
                if compiler(racine)? {
                    if let Ok(Reponse::Etat(etat)) = kinesis_ipc::demander(&socket, &Demande::Etat)
                    {
                        ecran = Some(etat.ecran);
                    }
                    let _ = kinesis_ipc::demander(&socket, &Demande::Quitter);
                    kinesis.wait()?;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// `cargo xtask session` : essaie Kinesis sur l'écran réel, depuis une console.
///
/// L'essai se termine seul : un écran resté noir ne bloque personne.
pub fn session(duree: Duration) -> Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some() {
        bail!(
            "une session graphique tient déjà cet écran. Ouvrir une console \
             (Ctrl + Alt + F3), s'y connecter, et relancer la commande là"
        );
    }
    let racine = racine();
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
        .demarrer(&options)
        .with_context(|| format!("voir {JOURNAL}"))?;
    let _ = kinesis_ipc::demander(
        &socket,
        &Demande::Capture(racine.join("target/session.png")),
    );
    let fin = Instant::now() + duree;
    while Instant::now() < fin && kinesis.try_wait()?.is_none() {
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Ok(Reponse::Etat(etat)) = kinesis_ipc::demander(&socket, &Demande::Etat) {
        println!("{} images dessinées", etat.images);
    }
    let _ = kinesis_ipc::demander(&socket, &Demande::Quitter);
    let limite = Instant::now() + Duration::from_secs(3);
    while Instant::now() < limite && kinesis.try_wait()?.is_none() {
        std::thread::sleep(Duration::from_millis(20));
    }
    // Sans effet s'il s'est arrêté : logind remet la console en état.
    let _ = kinesis.kill();
    let statut = kinesis.wait()?;
    println!("Kinesis s'est arrêté ({statut}). Journal : {JOURNAL}");
    Ok(())
}

/// Transmet une commande `kinesis msg …` au bac ouvert.
pub fn message(arguments: &[String]) -> Result<ExitStatus> {
    let racine = racine();
    let socket = fs::read_to_string(repere(&racine)).context("aucun bac à sable ouvert")?;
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
    fn le_socket_hote_devient_absolu() {
        let chemin = |affichage: &str, session: Option<&str>| {
            socket_hote(Some(OsStr::new(affichage)), session.map(OsStr::new)).ok()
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
    fn le_dossier_disparait_avec_le_bac() {
        let dossier = Dossier::new().unwrap();
        let chemin = dossier.0.clone();
        assert!(chemin.join("session").is_dir());
        drop(dossier);
        assert!(!chemin.exists());
    }
}
