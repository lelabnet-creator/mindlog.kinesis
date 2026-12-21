//! `cargo xtask <commande>` : l'outillage de Kinesis.

use std::process::ExitCode;

use anyhow::{Result, bail};
use xtask::bac;

const USAGE: &str = "\
usage : cargo xtask <commande>
  sandbox [--suivre] [PROGRAMME]...   ouvre Kinesis dans une fenêtre, isolé de la session
                                      --suivre : recompile et relance à chaque enregistrement
  msg etat | ecran C L | capture F | lancer P... | quitter
                                      pilote le bac à sable ouvert
  purity [--rapport]                  vérifie qu'aucune dépendance ne lie de C
                                      --rapport : montre les écarts sans échouer";

fn main() -> ExitCode {
    match commande() {
        Ok(code) => code,
        Err(erreur) => {
            eprintln!("xtask : {erreur:#}");
            ExitCode::FAILURE
        }
    }
}

fn commande() -> Result<ExitCode> {
    let mut arguments = std::env::args().skip(1);
    let nom = arguments.next().unwrap_or_default();
    let reste: Vec<String> = arguments.collect();
    match nom.as_str() {
        "sandbox" => {
            let mut options = bac::Options::default();
            for argument in reste {
                match argument.as_str() {
                    "--suivre" => options.suivre = true,
                    autre if autre.starts_with("--") => bail!("option inconnue : {autre}\n{USAGE}"),
                    _ => options.programmes.push(argument),
                }
            }
            bac::ouvrir(&options)?;
            Ok(ExitCode::SUCCESS)
        }
        "msg" => {
            let statut = bac::message(&reste)?;
            Ok(if statut.success() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        "purity" => {
            let rapport = xtask::purity::run()?;
            println!("{}", rapport.render());
            let tolere = reste.iter().any(|argument| argument == "--rapport");
            Ok(if rapport.is_pure() || tolere {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        _ => bail!("{USAGE}"),
    }
}
