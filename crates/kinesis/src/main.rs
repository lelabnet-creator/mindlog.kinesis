//! Kinesis, compositeur Wayland spatial.
//!
//! Aujourd'hui il ne tourne qu'imbriqué, dans une fenêtre d'une session
//! existante : c'est le bac à sable (`cargo xtask sandbox`).

mod entrees;
mod etat;
mod fenetre;
mod pilotage;
mod protocoles;
mod reglages;
mod rendu;
mod surface;

use std::path::Path;

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Demande, Reponse};
use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use smithay::utils::{Physical, Size};

use crate::surface::Surface;

const USAGE: &str = "\
usage : kinesis [--sans-fenetre LARGEURxHAUTEUR] [--lancer PROGRAMME]...
        kinesis msg etat | quitter | touches alt+droite | ecran COLONNE LIGNE | capture FICHIER | lancer PROGRAMME [ARGUMENT]...";

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let mut programmes = Vec::new();
    let mut taille = None;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "msg" => return message(&arguments.collect::<Vec<_>>()),
            "--sans-fenetre" => {
                let texte = arguments.next().context(USAGE)?;
                let (largeur, hauteur) = texte.split_once('x').context(USAGE)?;
                taille = Some((largeur.parse()?, hauteur.parse()?).into());
            }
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
    composer(programmes, taille)
}

/// Fait tourner le compositeur jusqu'à sa fermeture : dans une fenêtre, ou en
/// mémoire si une taille est donnée.
fn composer(programmes: Vec<Vec<String>>, taille: Option<Size<i32, Physical>>) -> Result<()> {
    let filtre = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,kinesis=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filtre)
        .with_writer(std::io::stderr)
        .init();

    let mut boucle: EventLoop<etat::Kinesis> = EventLoop::try_new()?;
    let affichage: Display<etat::Kinesis> = Display::new()?;
    let (surface, evenements) = match taille {
        Some(taille) => (Surface::en_memoire(&boucle, taille)?, None),
        None => {
            let (fenetre, evenements) = fenetre::ouvrir()?;
            (Surface::Fenetre(Box::new(fenetre)), Some(evenements))
        }
    };
    let mut kinesis = etat::Kinesis::new(&boucle, affichage, surface)?;
    if let Some(evenements) = evenements {
        fenetre::brancher(&boucle, evenements)?;
    }
    reglages::surveiller(&boucle)?;
    pilotage::ecouter(&boucle, &kinesis.socket_ipc)?;
    for programme in &programmes {
        kinesis.lancer(programme)?;
    }
    kinesis.redessiner();
    boucle.run(None, &mut kinesis, |kinesis| {
        kinesis.espace.refresh();
        kinesis.menus.cleanup();
        // Un client parti n'empêche pas de servir les autres.
        let _ = kinesis.affichage.flush_clients();
    })?;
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
