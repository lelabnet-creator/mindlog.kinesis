//! `kinesis doctor`: the environment diagnostic, without any compositor
//! running. Section by section, it says what a bug report needs, and says
//! plainly "absent" or "rien trouvé" where this machine has nothing: what
//! only a live session can tell is written as such.

use std::io::Write;
use std::path::Path;

use anyhow::Result;

use crate::configuration::{self, Verdict};
use crate::reponses;

/// What reading the configuration gave, honest about what it could not read.
#[derive(Default)]
struct Verification {
    /// Where it comes from: the file named by `KINESIS_CONFIG`, the database,
    /// or Kinesis itself.
    source: Option<String>,
    /// What `kinesis check` says about it: played entirely, nothing applied.
    verdict: Option<Verdict>,
    /// Why the configuration could not be read at all.
    erreur: Option<String>,
}

/// `kinesis doctor`: the whole report on stdout, and success even where the
/// environment misses something: a missing thing is information, not a
/// failure.
pub fn run() -> Result<()> {
    crate::init_journal();
    tracing::info!("diagnostic demandé");
    let verification = read_configuration();
    let sections = [
        ("version", version_section()),
        ("modes", modes_section()),
        ("configuration", configuration_section(&verification)),
        ("instance", instance_section()),
        ("réglages", settings_section(&verification)),
        ("journaux", journal_section()),
    ];
    let mut rapport = vec![
        "kinesis doctor : diagnostic de l'environnement, sans compositeur lancé".to_owned(),
        String::new(),
    ];
    for (titre, lignes) in sections {
        rapport.push(titre.to_owned());
        rapport.push(lignes);
        rapport.push(String::new());
    }
    // `| head` closes the pipe before the end: it is not an error.
    let _ = writeln!(std::io::stdout(), "{}", rapport.join("\n"));
    Ok(())
}

/// The version, as `hyprctl version` says it, and what was actually built.
fn version_section() -> String {
    let profil = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    // Every line of what `hyprctl version` says gets the report's indent.
    let dite = reponses::version_text(false)
        .trim_end()
        .replace('\n', "\n  ");
    format!(
        "  {dite}\n  paquet compilé : {} {}, profil {profil}\n  cible : {}, {}",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        std::env::consts::OS,
    )
}

/// The three ways of running, and what this system offers to each of them.
fn modes_section() -> String {
    let mut lignes = Vec::new();
    // A window of the session of the host compositor.
    lignes.push(match std::env::var_os("WAYLAND_DISPLAY") {
        Some(nom) => format!("  fenêtre : WAYLAND_DISPLAY={}", nom.to_string_lossy()),
        None => "  fenêtre : WAYLAND_DISPLAY absent : aucun compositeur à l'écoute ici".to_owned(),
    });
    lignes.push(match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dossier) => format!("    sockets cherchés dans {}", dossier.to_string_lossy()),
        None => "    XDG_RUNTIME_DIR absent : les sockets ne peuvent pas être trouvés".to_owned(),
    });
    lignes.push(match std::env::var_os("XDG_SESSION_TYPE") {
        Some(genre) => format!("    session de l'hôte : {}", genre.to_string_lossy()),
        None => "    XDG_SESSION_TYPE absent : genre de session de l'hôte inconnu".to_owned(),
    });
    // Alone on the screen: the DRM devices, then who lends them.
    let cartes = directory_names(Path::new("/dev/dri"));
    if cartes.is_empty() {
        lignes.push("  session : /dev/dri : rien trouvé : aucune carte à ouvrir".to_owned());
    } else {
        lignes.push(format!(
            "  session : cartes vues dans /dev/dri : {}",
            cartes.join(", ")
        ));
    }
    let sieges = directory_names(Path::new("/run/systemd/seats"));
    if sieges.is_empty() {
        lignes.push(
            "    logind : rien trouvé dans /run/systemd/seats : la session ne peut pas être \
             revendiquée"
                .to_owned(),
        );
    } else {
        let siege = sieges.join(", ");
        lignes.push(match std::env::var_os("XDG_SESSION_ID") {
            Some(numero) => format!(
                "    logind : siège {siege}, session {} : la session peut être revendiquée",
                numero.to_string_lossy()
            ),
            None => format!(
                "    logind : siège {siege}, XDG_SESSION_ID absent : la session ne peut pas \
                 être revendiquée"
            ),
        });
    }
    lignes.push(
        "    seatd : hors du chemin de Kinesis : logind répond, ou root ouvre les \
         périphériques directement"
            .to_owned(),
    );
    // In memory: the mode of the tests, no screen needed.
    lignes.push(
        "  mémoire : toujours disponible (--sans-fenetre LARGEURxHAUTEUR) : rendu logiciel, \
         sans écran"
            .to_owned(),
    );
    lignes.push(
        "  écart : les écrans réels, les périphériques d'entrée et les échanges avec les \
         clients ne se diagnostiquent qu'en session"
            .to_owned(),
    );
    lignes.join("\n")
}

/// The configuration: named, found, and what `kinesis check` refuses in it.
fn configuration_section(verification: &Verification) -> String {
    let mut lignes = Vec::new();
    lignes.push(match std::env::var_os(configuration::VARIABLE) {
        Some(fichier) => format!("  KINESIS_CONFIG={}", fichier.to_string_lossy()),
        None => "  KINESIS_CONFIG absent : la configuration est celle de kinesis.db".to_owned(),
    });
    // The folder of the user, then the file looked for.
    let maison = std::env::var_os("HOME").map(|h| Path::new(&h).join(".config/kinesis"));
    lignes.push(match maison {
        Some(dossier) if dossier.is_dir() => format!("  {} : présent", dossier.display()),
        Some(dossier) => format!("  {} : absent", dossier.display()),
        None => {
            "  HOME absent : le dossier de configuration de l'utilisateur est inconnu".to_owned()
        }
    });
    if let Some(source) = &verification.source {
        lignes.push(format!("  configuration : {source}"));
    }
    let Some(base) = configuration::database_file() else {
        lignes.push("  base : rien trouvé : ni KINESIS_CONFIG ni HOME".to_owned());
        return lignes.join("\n");
    };
    lignes.push(if base.exists() {
        format!("  base : {}", base.display())
    } else {
        format!("  base : rien trouvé ({})", base.display())
    });
    if let Some(ancien) = configuration::file_of_before() {
        lignes.push(format!(
            "  {0} n'est plus lu : « kinesis lua injecter {0} » le range dans la base",
            ancien.display()
        ));
    }
    match (&verification.verdict, &verification.erreur) {
        (Some(verdict), _) => {
            if verdict.fautes.is_empty() {
                lignes.push(format!(
                    "  kinesis check : {} appels, aucune faute",
                    verdict.appels
                ));
            } else {
                lignes.push(format!(
                    "  kinesis check : {} faute(s) :",
                    verdict.fautes.len()
                ));
                for faute in verdict.fautes.iter().take(5) {
                    lignes.push(format!("    {faute}"));
                }
                let reste = verdict.fautes.len().saturating_sub(5);
                if reste > 0 {
                    lignes.push(format!("    … et {reste} autres : kinesis check"));
                }
            }
            if !verdict.a_voir.is_empty() {
                lignes.push(format!("    à voir : {} remarque(s)", verdict.a_voir.len()));
            }
        }
        (None, Some(erreur)) => {
            lignes.push(format!("  kinesis check : impossible : {erreur}"));
        }
        (None, None) => lignes.push("  kinesis check : rien à vérifier".to_owned()),
    }
    lignes.join("\n")
}

/// The sockets of an instance in the Hyprland fashion: ours are the
/// `kinesis_*` folders, the running ones and the forgotten ones.
fn instance_section() -> String {
    let mut lignes = Vec::new();
    lignes.push(match std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        Some(signature) => {
            format!(
                "  HYPRLAND_INSTANCE_SIGNATURE={}",
                signature.to_string_lossy()
            )
        }
        None => "  HYPRLAND_INSTANCE_SIGNATURE absent : aucune instance à qui parler".to_owned(),
    });
    let racine = std::env::var_os("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join("hypr"));
    let dossiers = racine.as_deref().map(directory_names).unwrap_or_default();
    match racine {
        Some(racine) if !dossiers.is_empty() => {
            lignes.push(format!("  dossiers d'instance dans {} :", racine.display()));
            for nom in dossiers {
                let socket = racine.join(&nom).join(".socket.sock");
                let etat = if socket.exists() {
                    "socket présent"
                } else {
                    "pas de socket"
                };
                lignes.push(format!("    {nom} ({etat})"));
            }
        }
        _ => lignes.push("  dossiers d'instance : rien trouvé".to_owned()),
    }
    lignes.join("\n")
}

/// The settings that shape the desktop, if a configuration could be read.
fn settings_section(verification: &Verification) -> String {
    let Some(verdict) = &verification.verdict else {
        return "  configuration illisible : les réglages ne sont pas montrés".to_owned();
    };
    let reglages = &verdict.configuration.reglages;
    let case = match reglages.espace.case {
        Some((largeur, hauteur)) => format!("{largeur}x{hauteur} pixels logiques"),
        None => "absent : la vue fait écran virtuel".to_owned(),
    };
    format!(
        "  rangement : {:?}\n  écran virtuel : {case}\n  écart de l'espace : {} pixels",
        reglages.fenetres.rangement, reglages.espace.ecart
    )
}

/// Where the journals are, and how to make them say more.
fn journal_section() -> String {
    let mut lignes = Vec::new();
    lignes.push(
        "  sortie : la sortie d'erreur, aucun fichier ; en session, le gestionnaire de \
         session les recueille (journalctl --user)"
            .to_owned(),
    );
    lignes.push(match std::env::var_os("RUST_LOG") {
        Some(filtre) => format!("  filtrage : RUST_LOG=« {} »", filtre.to_string_lossy()),
        None => "  filtrage : RUST_LOG non posée ; défaut « warn,kinesis=info »".to_owned(),
    });
    lignes.push(
        "  plus de détails : RUST_LOG=debug, ou RUST_LOG=kinesis=trace pour le seul \
         compositeur"
            .to_owned(),
    );
    lignes.push(
        "  format structuré : KINESIS_LOG_FORMAT=json, une ligne JSON par événement".to_owned(),
    );
    // SÛR-1: a crash leaves its dated report there — panic, backtrace, and
    // the last lines of the journal — appended, one crash after another.
    lignes.push(format!(
        "  plantages : le rapport de chaque plantage s'ajoute à {}",
        crate::plantage::fichier_rapport().display()
    ));
    lignes.push(
        "    il porte la panique, son lieu, la pile d'appels et les dernières lignes du \
         journal ; en session, le compositeur repart après (journalctl pour la suite)"
            .to_owned(),
    );
    // OBS-1 names Tracy: planned, not wired yet. Said, not hidden.
    lignes
        .push("  profilage Tracy : prévu en option, pas encore branché (écart honnête)".to_owned());
    lignes.join("\n")
}

/// Reads the configuration as `kinesis check` would: played entirely,
/// nothing applied. Its verdict serves the configuration and settings
/// sections.
fn read_configuration() -> Verification {
    if let Some(fichier) = configuration::config_file().filter(|fichier| !fichier.exists()) {
        return Verification {
            source: Some(format!("{} : absent", fichier.display())),
            erreur: Some("fichier absent".into()),
            ..Verification::default()
        };
    }
    match crate::programme::check_current() {
        Ok((source, verdict)) => Verification {
            source: Some(source),
            verdict: Some(verdict),
            erreur: None,
        },
        Err(erreur) => Verification {
            erreur: Some(format!("{erreur:#}")),
            ..Verification::default()
        },
    }
}

/// The names in this directory, sorted; nothing if there is nothing to read.
fn directory_names(dossier: &Path) -> Vec<String> {
    let mut noms: Vec<String> = std::fs::read_dir(dossier)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entree| entree.file_name().to_string_lossy().into_owned())
        .collect();
    noms.sort();
    noms
}
