//! Kinesis et Hyprland côte à côte, dans deux fenêtres, sur le même scénario.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Child;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use kinesis_banc::{Action, Fenetre, Oracle, Scenario, Taille};
use kinesis_ipc::{Demande, Reponse};
use serde_json::Value;

use crate::bac::{Bac, Options, session_hote};

/// Joue le scénario, puis laisse les deux ouverts jusqu'à ce qu'on en ferme un.
pub fn comparer(racine: &Path, scenario: &str, pause: Duration) -> Result<()> {
    if !Oracle::disponible() {
        bail!("il faut Hyprland et bwrap");
    }
    let fichier = racine.join(format!("essais/scenarios/{scenario}.txt"));
    let texte = fs::read_to_string(&fichier)
        .with_context(|| format!("scénario « {scenario} » ({})", fichier.display()))?;
    let scenario = Scenario::lire(&texte)?;

    let options = Options {
        vide: true,
        ..Options::default()
    };
    let bac = Bac::new(racine)?;
    let (mut kinesis, socket) = bac.demarrer(&options)?;
    let resultat = derouler(&bac, &mut kinesis, &socket, &scenario, pause);
    let _ = kinesis_ipc::demander(&socket, &Demande::Quitter);
    kinesis.wait()?;
    resultat
}

fn derouler(
    bac: &Bac,
    kinesis: &mut Child,
    socket: &Path,
    scenario: &Scenario,
    pause: Duration,
) -> Result<()> {
    let mut oracle = Oracle::lancer(&session_hote()?, &bac.dossier().join("oracle"), "")?;
    let mut fenetres = BTreeMap::new();
    for (ligne, action) in &scenario.actions {
        println!("\n{ligne}");
        let etape = oracle.jouer(ligne, action)?;
        if !matches!(etape.reponse.as_str(), "" | "ok") {
            println!("  Hyprland répond : {}", etape.reponse);
        }
        println!("  Hyprland : {}", places(&etape.etat["fenetres"]));
        match action {
            Action::Ouvrir(nom) | Action::OuvrirFixe(nom) => {
                let voulue = match action {
                    Action::OuvrirFixe(_) => Taille::Fixe(400, 300),
                    _ => Taille::Suivie(400, 300),
                };
                let fenetre =
                    Fenetre::ouvrir(&bac.dossier().join("session/wayland-1"), nom, voulue)?;
                fenetres.insert(nom, fenetre);
            }
            Action::Fermer(nom) => drop(fenetres.remove(nom)),
            Action::Faire(_) | Action::Regler(_) => {
                println!("  Kinesis  : ne connaît pas encore cette commande");
                std::thread::sleep(pause);
                continue;
            }
        }
        std::thread::sleep(pause);
        if let Reponse::Etat(etat) = kinesis_ipc::demander(socket, &Demande::Etat)? {
            let fenetres = etat.fenetres.iter();
            let places: Vec<_> = fenetres
                .map(|f| place(&f.application, f.position, f.taille))
                .collect();
            println!("  Kinesis  : {}", places.join("  "));
        }
    }
    println!("\nScénario joué. Fermez l'une des deux fenêtres pour finir.");
    while kinesis.try_wait()?.is_none() && oracle.vivant() {
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn place(nom: &str, (x, y): (i32, i32), (largeur, hauteur): (i32, i32)) -> String {
    format!("{nom} {largeur}×{hauteur} en {x},{y}")
}

fn places(fenetres: &Value) -> String {
    let couple =
        |valeur: &Value| -> Option<(i32, i32)> { serde_json::from_value(valeur.clone()).ok() };
    let places: Vec<_> = fenetres
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            Some(place(
                f["class"].as_str()?,
                couple(&f["at"])?,
                couple(&f["size"])?,
            ))
        })
        .collect();
    places.join("  ")
}
