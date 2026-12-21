//! Kinesis, compositeur Wayland spatial.
//!
//! Il tourne dans une fenêtre d'une session existante (le bac à sable,
//! `cargo xtask sandbox`), ou seul sur l'écran (`--session`).

mod actions;
mod annonce;
mod base;
mod configuration;
mod couches;
mod curseur;
mod ecran;
mod entrees;
mod etat;
mod etrangers;
mod evenements;
mod fenetres;
mod fiches;
mod hl;
mod hote;
mod hyprctl;
mod partage;
mod peripheriques;
mod pilotage;
mod protocoles;
mod raccourcis;
mod reglages;
mod regles;
mod rendu;
mod reponses;
mod services;
mod session;
mod sortie;
mod surface;

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Demande, Reponse};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use smithay::utils::{Physical, Size};

use crate::surface::Surface;

const USAGE: &str = "\
usage : kinesis [--session | --sans-fenetre LARGEURxHAUTEUR[@ECHELLE]] [--lancer PROGRAMME]...
        kinesis check [CONFIGURATION.lua]
        kinesis --types
        kinesis msg etat | quitter | touches alt+droite | ecran COLONNE LIGNE | capture FICHIER | lancer PROGRAMME [ARGUMENT]...";

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let mut programmes = Vec::new();
    let mut ou = Ou::Fenetre;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "msg" => return message(&arguments.collect::<Vec<_>>()),
            "--sans-fenetre" => {
                let texte = arguments.next().context(USAGE)?;
                let (taille, echelle) = texte.split_once('@').unwrap_or((&texte, "1"));
                let (largeur, hauteur) = taille.split_once('x').context(USAGE)?;
                let taille = (largeur.parse()?, hauteur.parse()?).into();
                ou = Ou::Memoire(taille, echelle.parse()?);
            }
            "check" => return verifier(arguments.next()),
            "--types" => {
                print!("{}", include_str!("../../../types/kinesis.meta.lua"));
                return Ok(());
            }
            "--session" => ou = Ou::Session,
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
    composer(programmes, ou)
}

/// `kinesis check` : lit une configuration Hyprland sans rien afficher ni
/// exécuter. Dit ce qu'Hyprland y refuserait, et ce que Kinesis n'applique pas
/// encore ; échoue s'il y a une faute.
fn verifier(fichier: Option<String>) -> Result<()> {
    let fichier = match fichier {
        Some(fichier) => fichier.into(),
        None => Path::new(&std::env::var_os("HOME").context("HOME absent")?)
            .join(".config/hypr/hyprland.lua"),
    };
    let verdict = configuration::verifier(&fichier)?;
    let configuration = &verdict.configuration;
    let sans_effet = configuration.sans_effet.values().map(Vec::len);
    let mut lignes = Vec::new();
    lignes.extend(verdict.fautes.iter().map(|f| format!("faute : {f}")));
    lignes.extend(verdict.a_voir.iter().map(|f| format!("à voir : {f}")));
    lignes.push(format!(
        "{} : {} faute(s), {} appels, {} raccourcis, {} sans effet pour l'instant",
        fichier.display(),
        verdict.fautes.len(),
        verdict.appels,
        configuration.raccourcis.len(),
        sans_effet.sum::<usize>()
    ));
    for ((ticket, quoi), lieux) in &configuration.sans_effet {
        lignes.push(format!("{:4}  {ticket}  {quoi}", lieux.len()));
    }
    // `| head` ferme le tuyau avant la fin : ce n'est pas une erreur.
    let _ = writeln!(std::io::stdout(), "{}", lignes.join("\n"));
    if !verdict.fautes.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// Où Kinesis dessine.
enum Ou {
    /// L'écran de la machine, sans compositeur hôte.
    Session,
    /// Une fenêtre de la session en cours.
    Fenetre,
    /// La mémoire, à cette taille et cette échelle : c'est le mode des essais.
    Memoire(Size<i32, Physical>, f64),
}

/// Fait tourner le compositeur jusqu'à sa fermeture.
fn composer(programmes: Vec<Vec<String>>, ou: Ou) -> Result<()> {
    let filtre = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,kinesis=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filtre)
        .with_writer(std::io::stderr)
        .init();

    let mut boucle: EventLoop<etat::Kinesis> = EventLoop::try_new()?;
    let affichage: Display<etat::Kinesis> = Display::new()?;
    let mut acces = match ou {
        Ou::Session => Some(session::Acces::ouvrir_session(&boucle)?),
        _ => None,
    };
    let surface = match (&ou, &mut acces) {
        (Ou::Session, Some(acces)) => Surface::en_session(&boucle, acces)?,
        (Ou::Memoire(taille, echelle), _) => Surface::en_memoire(&boucle, *taille, *echelle)?,
        _ => Surface::en_fenetre(&boucle)?,
    };
    let mut kinesis = etat::Kinesis::new(&boucle, affichage, surface)?;
    if let Some(mut acces) = acces {
        kinesis.curseur = Some(curseur::Curseur::new(kinesis.souris_ou_milieu()));
        kinesis.souris = Some(kinesis.souris_ou_milieu());
        kinesis.peripheriques = peripheriques::ecouter(&boucle.handle(), &mut acces)?;
        kinesis.acces = Some(acces);
    }
    pilotage::ecouter(&boucle, &kinesis.socket_ipc)?;
    match hyprctl::ecouter(&boucle, &kinesis) {
        Ok(maison) => {
            match evenements::ouvrir(maison.dossier(), &boucle.handle()) {
                Ok(public) => kinesis.public = Some(public),
                Err(erreur) => tracing::warn!("les événements ne partiront pas : {erreur:#}"),
            }
            kinesis.maison = Some(maison);
        }
        Err(erreur) => tracing::warn!("hyprctl ne répondra pas : {erreur:#}"),
    }
    etrangers::poser_la_veille(&kinesis.affichage);
    etrangers::poser_le_gamma(&kinesis.affichage);
    etrangers::poser_les_etranges(&kinesis.affichage);
    etrangers::poser_les_espaces(&kinesis.affichage);
    etrangers::poser_la_gestion_ecran(&kinesis.affichage);
    configuration::surveiller(&boucle, &mut kinesis)?;
    base::ouvrir(&mut kinesis);
    base::reappliquer(&mut kinesis);
    for programme in &programmes {
        kinesis.lancer(programme, Vec::new())?;
    }
    kinesis.redessiner();
    boucle.run(None, &mut kinesis, |kinesis| {
        kinesis.espace.refresh();
        kinesis.menus.cleanup();
        // Un menu qui se ferme rend le clavier à la fenêtre d'alors.
        kinesis.accorder_le_clavier();
        // Un client parti n'empêche pas de servir les autres.
        let _ = kinesis.affichage.flush_clients();
    })?;
    kinesis.annoncer_evenement("hyprland.shutdown", &[]);
    let _ = std::fs::remove_file(&kinesis.socket_ipc);
    Ok(())
}

/// Le code evdev des touches utiles aux essais.
fn code(nom: &str) -> Option<u32> {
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

/// `kinesis msg …` : pilote un Kinesis en marche.
fn message(arguments: &[String]) -> Result<()> {
    let mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let demande = match mots.as_slice() {
        ["etat"] => Demande::Etat,
        ["quitter"] => Demande::Quitter,
        ["ecran", colonne, ligne] => Demande::Ecran {
            colonne: colonne.parse()?,
            ligne: ligne.parse()?,
        },
        ["touches", raccourci] => Demande::Touches(
            raccourci
                .split('+')
                .map(|nom| code(nom).with_context(|| format!("touche inconnue : {nom}")))
                .collect::<Result<_>>()?,
        ),
        ["capture", fichier] => Demande::Capture(std::path::absolute(fichier)?),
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
    match kinesis_ipc::demander(Path::new(&socket), &demande)? {
        Reponse::Fait => {}
        Reponse::Etat(etat) => println!("{}", serde_json::to_string_pretty(&etat)?),
        Reponse::Erreur(erreur) => bail!(erreur),
    }
    Ok(())
}
