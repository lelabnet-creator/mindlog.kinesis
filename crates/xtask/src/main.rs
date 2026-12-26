//! `cargo xtask <commande>`: the Kinesis tooling.

use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Result, bail};
use xtask::{bac, comparaison, demo, mesures, vm};

const USAGE: &str = "\
usage : cargo xtask <commande>
  sandbox [--suivre] [PROGRAMME]...   ouvre Kinesis dans une fenêtre, isolé de la session
                                      --suivre : recompile et relance à chaque enregistrement
  msg etat | ecran C L | capture F | lancer P... | quitter
                                      pilote le bac à sable ouvert
  demo [TEST]... | liste [--auto | --muet]
                                      joue le cahier de tests (docs/CAHIER-DE-TESTS.md) :
                                      tout, un chapitre (E), un ticket (DRI-3), un test (A2)
                                      --auto : sans question ; --muet : sans fenêtre non plus
  comparer [SCENARIO] [MS]            joue un scénario de essais/scenarios dans Kinesis et
                                      dans Hyprland, côte à côte ; MS : pause entre actions
  vm [PROGRAMME]...                   démarre Kinesis comme session complète dans une machine
                                      virtuelle : seul maître de l'écran et du clavier
  mesures                             les six chiffres de P5, dans la machine virtuelle :
                                      Hyprland puis Kinesis, même charge, même ordre ;
                                      écrit docs/mesures.md
  session [SECONDES]                  essaie Kinesis sur l'écran réel, depuis une console ;
                                      s'arrête seul, après 30 secondes par défaut
  purity [--rapport]                  vérifie qu'aucune dépendance ne lie de C
                                      --rapport : montre les écarts sans échouer";

fn main() -> ExitCode {
    match run_command() {
        Ok(code) => code,
        Err(erreur) => {
            eprintln!("xtask : {erreur:#}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the command line and dispatches to the matching subcommand.
fn run_command() -> Result<ExitCode> {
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
            bac::open(&options)?;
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
        "demo" => {
            let mut choix = demo::Choix::default();
            for argument in reste {
                match argument.as_str() {
                    "--auto" => choix.auto = true,
                    "--muet" => choix.muet = true,
                    autre if autre.starts_with("--") => bail!("option inconnue : {autre}\n{USAGE}"),
                    _ => choix.voulus.push(argument),
                }
            }
            Ok(if demo::play(&choix)? {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        "comparer" => {
            let scenario = reste.first().map_or("tuiles", String::as_str);
            let pause = reste.get(1).map_or(Ok(700), |ms| ms.parse())?;
            let pause = Duration::from_millis(pause);
            comparaison::compare(&bac::workspace_root(), scenario, pause)?;
            Ok(ExitCode::SUCCESS)
        }
        "vm" => {
            vm::open(&bac::workspace_root(), &reste)?;
            Ok(ExitCode::SUCCESS)
        }
        "mesures" => {
            mesures::run(&bac::workspace_root())?;
            Ok(ExitCode::SUCCESS)
        }
        "session" => {
            let duree = reste.first().map_or(Ok(30), |texte| texte.parse())?;
            bac::session(Duration::from_secs(duree))?;
            Ok(ExitCode::SUCCESS)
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
