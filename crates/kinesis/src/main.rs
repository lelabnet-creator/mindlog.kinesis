//! Kinesis, spatial Wayland compositor.
//!
//! It runs in a window of a running session (the sandbox,
//! `cargo xtask sandbox`), or alone on the screen (`--session`).

mod actions;
mod animations;
mod annonce;
mod base;
mod bords;
mod branchement;
mod bus;
mod candidats;
mod capture;
mod capture_entrees;
mod configuration;
mod couches;
mod curseur;
mod decor;
mod departs;
mod direct;
mod doctor;
mod ecran;
mod edid;
mod entrees;
mod environnement;
mod etat;
mod etrangers;
mod evenements;
mod favoris;
mod fenetres;
mod fiches;
mod flou;
mod gestes;
mod glisse;
mod hl;
mod hote;
mod hyprctl;
mod lease;
mod menus_x11;
mod moniteurs;
mod partage;
mod peripheriques;
mod permissions;
mod pilotage;
mod plantage;
mod pointe;
mod programme;
mod protocoles;
mod raccourcis;
mod recul;
mod reglages;
mod regles;
mod rendu;
mod reperes;
mod reponses;
mod reprise;
mod saisie;
mod services;
mod session;
mod sortie;
mod surface;
mod synchronisation;
mod tablette;
mod tearing;
mod veille;
mod vie;
mod x11;
mod zoom;

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Demande, Reponse};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use smithay::utils::{Physical, Size};

use crate::surface::Surface;

const USAGE: &str = "\
usage : kinesis [--session | --sans-fenetre LARGEURxHAUTEUR[@ECHELLE] [--ecrans N]] [--lancer PROGRAMME]...
                [--publier]   dit au bus de session où est Kinesis, comme --session
        kinesis check [CONFIGURATION.lua]
        kinesis lua injecter FICHIER.lua | editer [NOM] | extraire DOSSIER | liste | annuler
                      range ce Lua et ses modules dans kinesis.db, l'ouvre dans l'éditeur, le ressort
        kinesis doctor
        kinesis --types
        kinesis msg etat | quitter | touches alt+droite | ecran COLONNE LIGNE | capture FICHIER | lancer PROGRAMME [ARGUMENT]... | plante
        kinesis msg ecran-ajouter | ecran-retirer N | ecran-regler N [ECHELLE] [TRANSFORM] | capture-ecran N FICHIER";

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let mut programmes = Vec::new();
    let mut ou = Ou::Fenetre;
    let mut ecrans = 1;
    let mut publier = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "msg" => return send_message(&arguments.collect::<Vec<_>>()),
            "--sans-fenetre" => {
                let texte = arguments.next().context(USAGE)?;
                let (taille, echelle) = texte.split_once('@').unwrap_or((&texte, "1"));
                let (largeur, hauteur) = taille.split_once('x').context(USAGE)?;
                let taille = (largeur.parse()?, hauteur.parse()?).into();
                ou = Ou::Memoire(taille, echelle.parse()?, ecrans);
            }
            "--ecrans" => {
                let texte = arguments.next().context(USAGE)?;
                ecrans = texte.parse()?;
                if let Ou::Memoire(_, _, a_mettre) = &mut ou {
                    *a_mettre = ecrans;
                }
            }
            "check" => return run_check(arguments.next()),
            "lua" => return programme::run_command(&arguments.collect::<Vec<_>>()),
            "doctor" => return doctor::run(),
            "--types" => {
                print!("{}", include_str!("../../../types/kinesis.meta.lua"));
                return Ok(());
            }
            "--session" => {
                ou = Ou::Session;
                publier = true;
            }
            "--publier" => publier = true,
            "--lancer" => {
                let ligne = arguments.next().context(USAGE)?;
                programmes.push(ligne.split_whitespace().map(str::to_owned).collect());
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            autre => bail!("argument inconnu : {autre}\n{USAGE}"),
        }
    }
    run_compositor(programmes, ou, publier)
}

/// `kinesis check`: reads a configuration, the one of Kinesis or this file,
/// without showing or running anything. Says what Hyprland would refuse in it,
/// and what Kinesis does not apply yet; fails if there is a fault.
fn run_check(fichier: Option<String>) -> Result<()> {
    let (quoi, verdict) = match fichier.map(std::path::PathBuf::from) {
        Some(fichier) => (
            fichier.display().to_string(),
            configuration::check_config(&fichier)?,
        ),
        None => programme::check_current()?,
    };
    let configuration = &verdict.configuration;
    let sans_effet = configuration.sans_effet.values().map(Vec::len);
    let mut lignes = Vec::new();
    lignes.extend(verdict.fautes.iter().map(|f| format!("faute : {f}")));
    lignes.extend(verdict.a_voir.iter().map(|f| format!("à voir : {f}")));
    lignes.push(format!(
        "{} : {} faute(s), {} appels, {} raccourcis, {} sans effet pour l'instant",
        quoi,
        verdict.fautes.len(),
        verdict.appels,
        configuration.raccourcis.len(),
        sans_effet.sum::<usize>()
    ));
    for ((ticket, quoi), lieux) in &configuration.sans_effet {
        lignes.push(format!("{:4}  {ticket}  {quoi}", lieux.len()));
    }
    // `| head` closes the pipe before the end: it is not an error.
    let _ = writeln!(std::io::stdout(), "{}", lignes.join("\n"));
    if !verdict.fautes.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// Where Kinesis draws.
enum Ou {
    /// The screen of the machine, without a host compositor.
    Session,
    /// A window of the running session.
    Fenetre,
    /// Memory, at this size, this scale, and this many screens: it is the
    /// mode of the tests.
    Memoire(Size<i32, Physical>, f64, u32),
}

/// The journal: on the error output, filtered by `RUST_LOG` (default
/// `warn,kinesis=info`), or one JSON line per event with
/// `KINESIS_LOG_FORMAT=json`. A layer keeps the same lines in memory, for
/// the report the panic hook will pour into the crash file; the hook comes
/// with it.
fn init_journal() {
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let filtre = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,kinesis=info"));
    let format_json = std::env::var_os("KINESIS_LOG_FORMAT").is_some_and(|valeur| valeur == "json");
    let sortie = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    let journal = if format_json {
        sortie.json().boxed()
    } else {
        sortie.boxed()
    };
    tracing_subscriber::registry()
        .with(plantage::Anneau)
        .with(filtre)
        .with(journal)
        .init();
    plantage::installer();
}

/// Runs the compositor until it closes.
fn run_compositor(programmes: Vec<Vec<String>>, ou: Ou, publier: bool) -> Result<()> {
    init_journal();

    let mut boucle: EventLoop<etat::Kinesis> = EventLoop::try_new()?;
    let affichage: Display<etat::Kinesis> = Display::new()?;
    let mut acces = match ou {
        Ou::Session => Some(session::Acces::open_session(&boucle)?),
        _ => None,
    };
    let surface = match (&ou, &mut acces) {
        (Ou::Session, Some(acces)) => Surface::as_session(&boucle, acces)?,
        (Ou::Memoire(taille, echelle, ..), _) => Surface::in_memory(&boucle, *taille, *echelle)?,
        _ => Surface::in_window(&boucle)?,
    };
    let ecrans = match ou {
        Ou::Memoire(_, _, ecrans) => ecrans,
        _ => 1,
    };
    let mut kinesis = etat::Kinesis::new(&boucle, affichage, surface, ecrans)?;
    // The X11 applications, through Xwayland — in every mode: the tests run
    // without a window of their own and still serve them. The banc asks for
    // silence (`KINESIS_SANS_X11`) when X11 is not the subject: the hundred
    // benches of the suite would each hold an Xwayland, and the machine has
    // only thirty-three X11 displays to give.
    if std::env::var_os("KINESIS_SANS_X11").is_none() {
        x11::start(&mut kinesis);
    }
    if let Some(mut acces) = acces {
        kinesis.curseur = Some(curseur::Curseur::new(kinesis.mouse_or_center()));
        kinesis.souris = Some(kinesis.mouse_or_center());
        // The watch comes first: a device appearing during the enumeration
        // is not lost. Its events wait for the loop anyway.
        peripheriques::watch_inputs(&boucle.handle())?;
        branchement::watch_screens(&boucle.handle())?;
        kinesis.peripheriques = peripheriques::listen_devices(
            &boucle.handle(),
            &mut acces,
            &kinesis.configuration.reglages,
        )?;
        // The names are final: the rules of the configuration apply.
        kinesis.apply_device_settings();
        kinesis.acces = Some(acces);
    }
    pilotage::listen_ipc(&boucle, &kinesis.socket_ipc)?;
    match hyprctl::listen_hyprctl(&boucle, &kinesis) {
        Ok(maison) => {
            match evenements::listen_events(maison.directory(), &boucle.handle()) {
                Ok(public) => kinesis.public = Some(public),
                Err(erreur) => tracing::warn!("les événements ne partiront pas : {erreur:#}"),
            }
            let carte = kinesis.surface.render_node();
            if let Some(chemin) = carte.and_then(|carte| carte.dev_path())
                && let Err(erreur) = maison.name_card(&chemin)
            {
                tracing::warn!("la carte de rendu ne sera pas dite : {erreur}");
            }
            kinesis.maison = Some(maison);
        }
        Err(erreur) => tracing::warn!("hyprctl ne répondra pas : {erreur:#}"),
    }
    etrangers::create_output_power_global(&kinesis.affichage);
    etrangers::create_gamma_global(&kinesis.affichage);
    etrangers::create_foreign_toplevel_global(&kinesis.affichage);
    etrangers::create_workspace_global(&kinesis.affichage);
    etrangers::create_output_manager_global(&kinesis.affichage);
    capture::create_screencopy_global(&kinesis.affichage);
    capture_entrees::create_capture_entrees_global(&kinesis.affichage);
    // Before any program: the first one may call a portal.
    if publier {
        kinesis.publish_environment();
    }
    base::open(&mut kinesis);
    configuration::watch_config(&boucle, &mut kinesis)?;
    base::reapply(&mut kinesis);
    kinesis.restore_session();
    kinesis.read_favorites();
    for programme in &programmes {
        kinesis.launch_at_start(programme)?;
    }
    kinesis.redraw();
    boucle.run(None, &mut kinesis, |kinesis| {
        kinesis.espace.refresh();
        kinesis.menus.cleanup();
        // The capture sessions that died with their client leave.
        kinesis.captures.cleanup();
        // The shares get the image that has just been made.
        kinesis.serve_shares();
        // A lock client gone leaves the session locked, black, silent.
        kinesis.maintain_lock();
        // A menu that closes gives the keyboard back to the window of then.
        kinesis.grant_keyboard();
        // A client gone does not prevent serving the others.
        let _ = kinesis.affichage.flush_clients();
    })?;
    kinesis.close_session();
    kinesis.announce_event("hyprland.shutdown", &[]);
    kinesis.withdraw_environment();
    let _ = std::fs::remove_file(&kinesis.socket_ipc);
    Ok(())
}

/// The evdev code of the keys useful to the tests.
fn evdev_code(nom: &str) -> Option<u32> {
    Some(match nom {
        "alt" => 56,
        "maj" => 42,
        "ctrl" => 29,
        "entree" => 28,
        "origine" => 102,
        "haut" => 103,
        "gauche" => 105,
        "droite" => 106,
        "bas" => 108,
        _ => return None,
    })
}

/// `kinesis msg …`: drives a running Kinesis.
fn send_message(arguments: &[String]) -> Result<()> {
    let mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let demande = match mots.as_slice() {
        ["etat"] => Demande::Etat,
        ["appareils"] => Demande::Appareils,
        ["recharger"] => Demande::Recharger,
        ["quitter"] => Demande::Quitter,
        ["plante"] => Demande::Plante,
        ["ecran", colonne, ligne] => Demande::Ecran {
            colonne: colonne.parse()?,
            ligne: ligne.parse()?,
        },
        ["touches", raccourci] => Demande::Touches(
            raccourci
                .split('+')
                .map(|nom| evdev_code(nom).with_context(|| format!("touche inconnue : {nom}")))
                .collect::<Result<_>>()?,
        ),
        // Reserved for tests (ENT-3): the pen of the virtual tablet, at
        // "x,y"; the tip goes down with a third word "appui", the pen
        // leaves the tablet with "sort".
        ["tablette", coordonnees, reste @ ..] => {
            let (x, y) = coordonnees
                .split_once(',')
                .context("coordonnées attendues : x,y")?;
            Demande::Tablette {
                x: x.parse()?,
                y: y.parse()?,
                appuyer: reste.first().is_some_and(|mot| *mot == "appui"),
                sortir: reste.first().is_some_and(|mot| *mot == "sort"),
            }
        }
        ["capture", fichier] => Demande::Capture(std::path::absolute(fichier)?),
        ["ecran-ajouter"] => Demande::EcranAjouter,
        ["ecran-retirer", ecran] => Demande::EcranRetirer {
            ecran: ecran.parse()?,
        },
        ["ecran-miroir", ecran] => Demande::EcranMiroir {
            ecran: ecran.parse()?,
        },
        ["ecran-regler", ecran, reste @ ..] => {
            let (echelle, transform) = match reste {
                [] => (None, None),
                [echelle] => match echelle.parse::<f64>() {
                    Ok(echelle) => (Some(echelle), None),
                    Err(_) => (None, Some(echelle.parse()?)),
                },
                [echelle, transform] => (echelle.parse().ok(), Some(transform.parse()?)),
                _ => bail!("{USAGE}"),
            };
            Demande::EcranRegler {
                ecran: ecran.parse()?,
                echelle,
                transform,
            }
        }
        ["capture-ecran", ecran, fichier] => Demande::CaptureEcran {
            ecran: ecran.parse()?,
            fichier: std::path::absolute(fichier)?,
        },
        ["lancer", programme @ ..] if !programme.is_empty() => {
            Demande::Lancer(programme.iter().map(|&mot| mot.to_owned()).collect())
        }
        _ => bail!("{USAGE}"),
    };
    let socket = std::env::var_os(kinesis_ipc::VARIABLE).with_context(|| {
        format!(
            "{} absent : aucun Kinesis à qui parler",
            kinesis_ipc::VARIABLE
        )
    })?;
    match kinesis_ipc::request(Path::new(&socket), &demande)? {
        Reponse::Fait => {}
        Reponse::Etat(etat) => println!("{}", serde_json::to_string_pretty(&etat)?),
        Reponse::Appareils(appareils) => {
            println!("{}", serde_json::to_string_pretty(&appareils)?)
        }
        // Only `kinesis lua` asks for it.
        Reponse::Lua(_) => {}
        Reponse::Erreur(erreur) => bail!(erreur),
    }
    Ok(())
}
