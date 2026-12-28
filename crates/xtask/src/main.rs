//! `cargo xtask <command>`: the Kinesis tooling.

use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Result, bail};
use xtask::{bac, comparaison, demo, lettres, mesures, vm};

const USAGE: &str = "\
usage: cargo xtask <command>
  sandbox [--watch] [PROGRAM]...      opens Kinesis in a window, apart from the session
                                      --watch: builds and starts again at every save
  msg state | screen C R | capture F | exec P... | quit
                                      drives the open sandbox
  demo [TEST]... | list [--auto | --headless]
                                      plays the test book (docs/CAHIER-DE-TESTS.md):
                                      all of it, a chapter (E), a ticket (DRI-3), a test (A2)
                                      --auto: no question; --headless: no window either
  compare [SCENARIO] [MS]             plays a scenario of essais/scenarios in Kinesis and in
                                      Hyprland, side by side; MS: the pause between actions
  vm [PROGRAM]...                     starts Kinesis as a whole session in a virtual machine:
                                      alone with the screen and the keyboard
  measure                             the six figures of P5, in the virtual machine: Hyprland
                                      then Kinesis, same load, same order; writes
                                      docs/mesures.md
  session [SECONDS]                   tries Kinesis on the real screen, from a console; stops
                                      by itself, after 30 seconds by default
  purity [--report]                   checks that no dependency links C
                                      --report: shows the gaps without failing
  glyphs [DIRECTORY]                  draws the signs of crates/kinesis/polices again, from the
                                      Noto fonts of DIRECTORY (/usr/share/fonts/noto)";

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
                    "--watch" => options.suivre = true,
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
                    "--headless" => choix.muet = true,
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
        "compare" => {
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
        "measure" => {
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
            let tolere = reste.iter().any(|argument| argument == "--report");
            Ok(if rapport.is_pure() || tolere {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        "glyphs" => {
            let dossier = reste
                .first()
                .map_or("/usr/share/fonts/noto", String::as_str);
            lettres::draw(&bac::workspace_root(), dossier.as_ref())?;
            Ok(ExitCode::SUCCESS)
        }
        _ => bail!("{USAGE}"),
    }
}
