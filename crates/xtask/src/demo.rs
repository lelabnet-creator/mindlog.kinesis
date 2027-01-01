//! `cargo xtask demo`: plays the test book, `docs/CAHIER-DE-TESTS.md`.
//!
//! The book is the only source: what one reads there is what gets played.
//! Each test may carry a block of gestures, played in a sandbox of its own;
//! some are checked by the machine, the eye judges the rest. One without a
//! block is done by hand. The answers go into a report, with a capture of
//! each test.

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use kinesis_ipc::{Configurer, Demande, Etat, Geste, Reponse};

use crate::bac::{Bac, Options, workspace_root};

const CAHIER: &str = "docs/CAHIER-DE-TESTS.md";
/// How long an expected state may take to come.
const ATTENTE: Duration = Duration::from_secs(4);

/// The keys the book names, by their place on the keyboard (evdev codes):
/// the letters are those that AZERTY and QWERTY put at the same place.
const TOUCHES: &[(&str, u32)] = &[
    ("alt", 56),
    ("maj", 42),
    ("ctrl", 29),
    ("entree", 28),
    ("gauche", 105),
    ("droite", 106),
    ("haut", 103),
    ("bas", 108),
    ("debut", 102),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("b", 48),
    ("c", 46),
    ("f", 33),
    ("j", 36),
    ("n", 49),
    ("o", 24),
    ("p", 25),
    ("s", 31),
    ("v", 47),
];

const BOUTON_GAUCHE: u32 = 0x110;

/// What the command line asks for.
#[derive(Debug, Default)]
pub struct Choix {
    /// Tests, tickets or chapters; everything when empty.
    pub voulus: Vec<String>,
    /// One test after the other, without a question.
    pub auto: bool,
    /// Without a window: the checks alone, as fast as they go.
    pub muet: bool,
}

/// One test of the book.
#[derive(Debug, PartialEq, Eq)]
pub struct Epreuve {
    pub code: String,
    pub titre: String,
    pub chapitre: String,
    /// What is read before playing.
    pub texte: String,
    /// The gestures; empty, it is done by hand.
    pub gestes: Vec<String>,
}

/// Reads the tests of the book, in order.
pub fn parse(cahier: &str) -> Vec<Epreuve> {
    let mut epreuves: Vec<Epreuve> = Vec::new();
    let mut chapitre = String::new();
    let (mut dedans, mut bloc) = (false, false);
    for ligne in cahier.lines() {
        if bloc {
            if ligne.starts_with("```") {
                bloc = false;
            } else if let Some(epreuve) = epreuves.last_mut()
                && !ligne.trim().is_empty()
            {
                epreuve.gestes.push(ligne.trim().to_owned());
            }
        } else if let Some(titre) = ligne.strip_prefix("## ") {
            titre.clone_into(&mut chapitre);
            dedans = false;
        } else if let Some((code, titre)) = ligne
            .strip_prefix("### ")
            .and_then(|titre| titre.split_once(" · "))
        {
            dedans = true;
            epreuves.push(Epreuve {
                code: code.to_owned(),
                titre: titre.to_owned(),
                chapitre: chapitre.clone(),
                texte: String::new(),
                gestes: Vec::new(),
            });
        } else if dedans && ligne.starts_with("```demo") {
            bloc = true;
        } else if dedans
            && !ligne.starts_with("- [ ]")
            && let Some(epreuve) = epreuves.last_mut()
        {
            epreuve.texte.push_str(ligne);
            epreuve.texte.push('\n');
        }
    }
    epreuves
}

impl Epreuve {
    /// Asked by its code, its ticket or the letter of its chapter.
    fn answers(&self, voulu: &str) -> bool {
        let voulu = voulu.to_lowercase();
        self.code.to_lowercase() == voulu
            || self
                .titre
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric() && c != '-')
                .any(|mot| mot == voulu)
            || (voulu.len() == 1 && self.code.to_lowercase().starts_with(&voulu))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    Conforme,
    NonConforme(String),
    Passee(&'static str),
}

/// Plays the tests asked for. False, one of them is not as it should be.
pub fn play(choix: &Choix) -> Result<bool> {
    let racine = workspace_root();
    let texte = fs::read_to_string(racine.join(CAHIER)).context(CAHIER)?;
    let mut epreuves = parse(&texte);
    if choix.voulus.iter().any(|voulu| voulu == "list") {
        for epreuve in &epreuves {
            let main = if epreuve.gestes.is_empty() {
                "  (à la main)"
            } else {
                ""
            };
            println!("{:<4} {}{main}", epreuve.code, epreuve.titre);
        }
        return Ok(true);
    }
    if !choix.voulus.is_empty() {
        epreuves.retain(|epreuve| choix.voulus.iter().any(|voulu| epreuve.answers(voulu)));
    }
    if epreuves.is_empty() {
        bail!("aucun test ne répond à ce nom : `cargo xtask demo list` les donne");
    }
    let sans_question = choix.auto || choix.muet;
    let bac = Bac::new(&racine)?;
    let quand = timestamp();
    let dossier = racine.join("target/cahier").join(&quand);
    fs::create_dir_all(&dossier)?;

    let mut verdicts: Vec<(&Epreuve, Verdict)> = Vec::new();
    let nombre = epreuves.len();
    let mut rang = 0;
    let mut rejoue = false;
    while let Some(epreuve) = epreuves.get(rang) {
        println!(
            "\n━━ {}/{nombre} · {} · {}\n{}",
            rang + 1,
            epreuve.code,
            epreuve.titre,
            epreuve.texte.trim()
        );
        if epreuve.gestes.is_empty() && sans_question {
            println!("→ à la main : passé");
            verdicts.push((epreuve, Verdict::Passee("à la main")));
            rang += 1;
            continue;
        }
        let mut scene = None;
        let joue = if epreuve.gestes.is_empty() {
            Ok(())
        } else {
            bac.reset()?;
            Scene::open(&bac, choix.muet).and_then(|ouverte| {
                let scene = scene.insert(ouverte);
                let joue = scene.play_all(&epreuve.gestes);
                scene.capture(&dossier.join(format!("{}.png", epreuve.code)));
                joue
            })
        };
        // The host lays its windows out as it likes: a view resized on the way
        // moves everything, and says nothing of the test.
        if joue.is_err() && !rejoue && scene.as_ref().is_some_and(Scene::was_resized) {
            println!("⟳ la fenêtre a changé de taille pendant le test : on le rejoue");
            rejoue = true;
            continue;
        }
        rejoue = false;
        let verdict = match (joue, sans_question) {
            (Ok(()), true) => Some(Verdict::Conforme),
            (Err(erreur), true) => Some(Verdict::NonConforme(format!("{erreur:#}"))),
            (joue, false) => {
                if let Err(erreur) = &joue {
                    println!("⚠ la machine a relevé un écart : {erreur:#}");
                }
                match ask(&joue)? {
                    Suite::Verdict(verdict) => Some(verdict),
                    Suite::Rejouer => None,
                    Suite::Arreter => break,
                }
            }
        };
        drop(scene);
        if let Some(verdict) = verdict {
            println!("→ {}", say(&verdict));
            verdicts.push((epreuve, verdict));
            rang += 1;
        }
    }

    let rapport = dossier.join("rapport.md");
    fs::write(&rapport, report(&quand, &verdicts, &dossier))?;
    let compte = |quoi: fn(&Verdict) -> bool| verdicts.iter().filter(|(_, v)| quoi(v)).count();
    let ecarts = compte(|v| matches!(v, Verdict::NonConforme(_)));
    println!(
        "\n{} conformes, {ecarts} non conformes, {} passés. Rapport : {}",
        compte(|v| *v == Verdict::Conforme),
        compte(|v| matches!(v, Verdict::Passee(_))),
        rapport.display()
    );
    Ok(ecarts == 0)
}

enum Suite {
    Verdict(Verdict),
    Rejouer,
    Arreter,
}

/// The sandbox stays open while the question waits: one may try by hand.
fn ask(joue: &Result<()>) -> Result<Suite> {
    loop {
        print!(
            "\nEntrée : conforme · n : non conforme · r : rejouer · p : passer · q : arrêter\n\
             (la fenêtre reste ouverte, on peut y essayer à la main) > "
        );
        std::io::stdout().flush()?;
        let mut ligne = String::new();
        if std::io::stdin().lock().read_line(&mut ligne)? == 0 {
            return Ok(Suite::Arreter);
        }
        return Ok(match ligne.trim() {
            "" | "o" => Suite::Verdict(Verdict::Conforme),
            "p" => Suite::Verdict(Verdict::Passee("à la demande")),
            "r" => Suite::Rejouer,
            "q" => Suite::Arreter,
            "n" => {
                print!("Ce qui ne va pas : ");
                std::io::stdout().flush()?;
                let mut mot = String::new();
                std::io::stdin().lock().read_line(&mut mot)?;
                let mut mot = mot.trim().to_owned();
                if let Err(erreur) = joue {
                    let _ = write!(mot, " [machine : {erreur:#}]");
                }
                Suite::Verdict(Verdict::NonConforme(mot))
            }
            _ => continue,
        });
    }
}

fn say(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Conforme => "conforme".into(),
        Verdict::NonConforme(pourquoi) => format!("NON CONFORME : {pourquoi}"),
        Verdict::Passee(pourquoi) => format!("passé ({pourquoi})"),
    }
}

fn report(quand: &str, verdicts: &[(&Epreuve, Verdict)], dossier: &Path) -> String {
    let mut texte = format!(
        "# Cahier de tests, joué le {quand}\n\n| Test | Fonction | Verdict | Capture |\n|---|---|---|---|\n"
    );
    for (epreuve, verdict) in verdicts {
        let image = format!("{}.png", epreuve.code);
        let image = if dossier.join(&image).exists() {
            format!("[voir]({image})")
        } else {
            String::new()
        };
        let dit = say(verdict).replace('|', "\\|").replace('\n', " ");
        let _ = writeln!(
            texte,
            "| {} | {} | {dit} | {image} |",
            epreuve.code, epreuve.titre
        );
    }
    texte
}

/// The local time, as the system says it.
fn timestamp() -> String {
    Command::new("date")
        .arg("+%Y-%m-%d_%Hh%M%S")
        .output()
        .ok()
        .and_then(|sortie| String::from_utf8(sortie.stdout).ok())
        .map_or_else(|| "sans-date".to_owned(), |texte| texte.trim().to_owned())
}

/// A Kinesis open for one test.
/// What is held to carry a window by any of its points.
const MAIN: &[&str] = &["alt", "maj"];

struct Scene<'a> {
    bac: &'a Bac,
    options: Options,
    kinesis: Child,
    socket: PathBuf,
    muet: bool,
    /// The size of the view when the windows started to open.
    vue: Option<(f64, f64)>,
    /// The places kept by `retenir`.
    retenues: Vec<(String, [i32; 4])>,
    /// `amener` left a window in hand, for the image.
    en_main: bool,
}

impl Drop for Scene<'_> {
    fn drop(&mut self) {
        self.stop();
    }
}

impl<'a> Scene<'a> {
    fn open(bac: &'a Bac, muet: bool) -> Result<Self> {
        let configuration = bac.directory().join("config/kinesis.lua");
        fs::copy(workspace_root().join("kinesis.lua"), &configuration)?;
        let options = Options {
            vide: true,
            configuration: Some(configuration),
            sans_fenetre: muet,
            ..Options::default()
        };
        let (kinesis, socket) = bac.start(&options)?;
        Ok(Self {
            bac,
            options,
            kinesis,
            socket,
            muet,
            vue: None,
            retenues: Vec::new(),
            en_main: false,
        })
    }

    fn was_resized(&self) -> bool {
        self.vue.is_some() && self.view_size().ok() != self.vue
    }

    fn stop(&mut self) {
        let _ = kinesis_ipc::request(&self.socket, &Demande::Quitter);
        let limite = Instant::now() + Duration::from_secs(5);
        while matches!(self.kinesis.try_wait(), Ok(None)) {
            if Instant::now() > limite {
                let _ = self.kinesis.kill();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn play_all(&mut self, gestes: &[String]) -> Result<()> {
        for geste in gestes {
            if !geste.starts_with("dire ") && !geste.starts_with('#') {
                println!("  {geste}");
            }
            self.play(geste).with_context(|| format!("« {geste} »"))?;
        }
        Ok(())
    }

    fn play(&mut self, geste: &str) -> Result<()> {
        let (verbe, suite) = geste.split_once(' ').unwrap_or((geste, ""));
        let mots: Vec<&str> = suite.split_whitespace().collect();
        let nombre = |rang: usize| -> Result<f64> {
            let mot = mots.get(rang).context("il manque un nombre")?;
            Ok(mot.parse()?)
        };
        match verbe {
            _ if verbe.starts_with('#') => {}
            "dire" => {
                println!("  ▸ {suite}");
                if !self.muet {
                    let duree = Duration::from_millis(1200 + 45 * suite.chars().count() as u64);
                    let ms = duree.as_millis() + 1500;
                    self.hyprctl(&format!("notify 1 {ms} rgb(73edc2) {suite}"))?;
                    std::thread::sleep(duree);
                }
            }
            "pause" => self.rest(nombre(0)?),
            "ouvrir" => {
                let nom = mots.first().context("il manque un nom")?;
                let fond = mots.get(1).unwrap_or(&"#1b2a30");
                self.open_window(nom, fond)?;
                if self.vue.is_none() {
                    self.vue = Some(self.view_size()?);
                }
            }
            "lancer" => {
                let racine = workspace_root().display().to_string();
                let suite = &suite.replace("{racine}", &racine);
                self.request(&Demande::Lancer(
                    ["sh", "-c", suite].map(str::to_owned).into(),
                ))?;
            }
            "faire" => self.obey(&format!("dispatch {suite}"))?,
            "regler" => self.obey(&format!("eval {suite}"))?,
            "demander" => println!("{}", self.hyprctl(suite)?.trim_end()),
            // As JSON, all or nothing; alone, the last one is undone (QUO-25).
            "declarer" => {
                let demande = match suite {
                    "" => Demande::Annuler,
                    // A whole batch, or only what it changes in Kinesis.
                    suite if suite.starts_with('{') => {
                        Demande::Configurer(serde_json::from_str(suite)?)
                    }
                    suite => Demande::Configurer(Configurer {
                        motif: "cahier".into(),
                        changements: serde_json::from_str(suite)?,
                        ..Configurer::default()
                    }),
                };
                self.request(&demande)?;
            }
            "confirmer" => {
                self.request(&Demande::Confirmer { lot: None })?;
            }
            "configurer" => {
                let fichier = self.options.configuration.as_ref();
                let fichier = fichier.context("sans configuration")?;
                let texte = fs::read_to_string(workspace_root().join("kinesis.lua"))?;
                fs::write(fichier, format!("{texte}\n{suite}\n"))?;
            }
            "touches" => {
                let codes: Result<Vec<u32>> = suite.split('+').map(key_code).collect();
                self.request(&Demande::Touches(codes?))?;
            }
            "souris" => {
                let (l, h) = self.view_size()?;
                // Above 1, pixels: a window put somewhere is found again,
                // whatever the size of the view.
                let place = |part: f64, long: f64| if part > 1.0 { part } else { part * long };
                self.move_mouse(place(nombre(0)?, l), place(nombre(1)?, h))?;
            }
            // So many fingers go so far, in pixels, and spread by so much.
            "doigts" => {
                let ecart = nombre(3).ok();
                let etapes = 40.0;
                self.request(&Demande::Geste(Geste::Debut {
                    doigts: nombre(0)? as u32,
                    pincement: ecart.is_some(),
                }))?;
                for etape in 1..=40 {
                    self.request(&Demande::Geste(Geste::Suite {
                        x: nombre(1)? / etapes,
                        y: nombre(2)? / etapes,
                        echelle: 1.0 + (ecart.unwrap_or(1.0) - 1.0) * f64::from(etape) / etapes,
                    }))?;
                    self.rest(0.02);
                }
                self.request(&Demande::Geste(Geste::Fin { annule: false }))?;
                self.rest(1.0);
            }
            // A window by its name, or a point of the view, in pixels.
            "clic" => {
                let [x, y] = match (nombre(0), nombre(1)) {
                    (Ok(x), Ok(y)) => [x, y],
                    _ => self.middle(mots.first().context("il manque un nom")?)?,
                };
                // A hand never lands at once where it presses, and an X11
                // menu wants to see it move.
                self.move_mouse(x - 1.0, y)?;
                self.move_mouse(x, y)?;
                self.press(true)?;
                self.press(false)?;
            }
            // From a window, or a point of the view, by so much.
            "glisser" => {
                let (depart, rang) = match (nombre(0), nombre(1)) {
                    (Ok(x), Ok(y)) if mots.len() == 4 => ([x, y], 2),
                    _ => (self.middle(mots.first().context("il manque un nom")?)?, 1),
                };
                self.drag(MAIN, depart, [nombre(rang)?, nombre(rang + 1)?])?;
            }
            // The same, still in hand for the image of the scene.
            "amener" => {
                let depart = self.middle(mots.first().context("il manque un nom")?)?;
                let geste = [nombre(1)?, nombre(2)?];
                self.en_main = true;
                self.lead(MAIN, depart, &[(geste, 0.0)])?;
            }
            // A window carried against the right edge, held there so many
            // seconds, then brought back to the middle.
            "porter" => {
                let depart = self.middle(mots.first().context("il manque un nom")?)?;
                self.carry(depart, nombre(1)?)?;
            }
            // So many notches of the wheel, where the mouse is.
            "molette" => {
                self.request(&Demande::Molette(nombre(0)? as i32))?;
            }
            // The left button alone, from one share of the view to another.
            "tirer" => {
                let (l, h) = self.view_size()?;
                let depart = [nombre(0)? * l, nombre(1)? * h];
                let chemin = [nombre(2)? * l - depart[0], nombre(3)? * h - depart[1]];
                self.drag(&[], depart, chemin)?;
            }
            "promener" => {
                let (l, h) = self.view_size()?;
                self.drag(&["alt"], [l / 2.0, h / 2.0], [nombre(0)?, nombre(1)?])?;
            }
            "retenir" => {
                self.settle()?;
                self.retenues = places(&self.state()?);
            }
            "relancer" => {
                self.stop();
                (self.kinesis, self.socket) = self.bac.start(&self.options)?;
            }
            "verifier" => self.check(suite)?,
            _ => bail!("geste inconnu"),
        }
        if ["faire", "touches", "regler", "clic", "molette"].contains(&verbe) {
            self.rest(0.7);
        }
        Ok(())
    }

    fn rest(&self, secondes: f64) {
        let part = if self.muet { 0.1 } else { 1.0 };
        std::thread::sleep(Duration::from_secs_f64((secondes * part).clamp(0.0, 30.0)));
    }

    fn request(&self, demande: &Demande) -> Result<Reponse> {
        match kinesis_ipc::request(&self.socket, demande)? {
            Reponse::Erreur(erreur) => bail!(erreur),
            Reponse::Refuse(fautes) => {
                let lignes: Vec<_> = fautes.iter().map(ToString::to_string).collect();
                bail!(lignes.join("\n"))
            }
            reponse => Ok(reponse),
        }
    }

    fn state(&self) -> Result<Etat> {
        match self.request(&Demande::Etat)? {
            Reponse::Etat(etat) => Ok(etat),
            autre => bail!("état attendu, reçu {autre:?}"),
        }
    }

    fn capture(&mut self, fichier: &Path) {
        // The image of a scene at rest: the last opening is over.
        let _ = self.settle();
        std::thread::sleep(Duration::from_millis(900));
        if let Err(erreur) = self.request(&Demande::Capture(fichier.to_owned())) {
            println!("  capture manquée : {erreur:#}");
        }
        if std::mem::take(&mut self.en_main)
            && let Err(erreur) = self.let_go(MAIN)
        {
            println!("  fenêtre restée en main : {erreur:#}");
        }
    }

    /// Asks like `hyprctl` does, on the socket of this very Kinesis.
    fn hyprctl(&self, demande: &str) -> Result<String> {
        let instances = fs::read_dir(self.bac.directory().join("session/hypr"))?;
        let mut flux = instances
            .flatten()
            .find_map(|instance| UnixStream::connect(instance.path().join(".socket.sock")).ok())
            .context("socket de hyprctl introuvable")?;
        flux.set_read_timeout(Some(Duration::from_secs(10)))?;
        flux.write_all(demande.as_bytes())?;
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse)?;
        Ok(reponse)
    }

    fn obey(&self, demande: &str) -> Result<()> {
        match self.hyprctl(demande)?.trim() {
            "ok" => Ok(()),
            refus => bail!("refusé : {refus}"),
        }
    }

    fn view_size(&self) -> Result<(f64, f64)> {
        let dits: serde_json::Value = serde_json::from_str(&self.hyprctl("j/monitors")?)?;
        let nombre = |nom: &str| dits[0][nom].as_f64().context("taille de la vue");
        let echelle = nombre("scale")?;
        Ok((nombre("width")? / echelle, nombre("height")? / echelle))
    }

    fn open_window(&self, nom: &str, fond: &str) -> Result<()> {
        let avant = self.state()?.fenetres.len();
        let affiche =
            format!("printf '\\033]2;Fenêtre {nom}\\007\\n   Fenêtre {nom}\\n\\n'; exec cat");
        let commande = [
            "kitty",
            "--config",
            "NONE",
            "--class",
            nom,
            "-o",
            &format!("background={fond}"),
            "-o",
            "font_size=15",
            "-o",
            "confirm_os_window_close=0",
            "sh",
            "-c",
            &affiche,
        ];
        self.request(&Demande::Lancer(commande.map(str::to_owned).into()))?;
        self.wait_for(Duration::from_secs(15), || {
            let ouvertes = self.state()?.fenetres.len();
            Ok((ouvertes > avant)
                .then_some(())
                .ok_or("elle ne s'ouvre pas".to_owned()))
        })?;
        self.rest(0.6);
        Ok(())
    }

    fn move_mouse(&self, x: f64, y: f64) -> Result<()> {
        self.request(&Demande::Souris { x, y, bouton: None })?;
        Ok(())
    }

    fn press(&self, enfonce: bool) -> Result<()> {
        let code = BOUTON_GAUCHE;
        self.request(&Demande::Bouton { code, enfonce })?;
        Ok(())
    }

    /// The middle of a window, or of a sleeping one, seen from the view.
    fn middle(&self, nom: &str) -> Result<[f64; 2]> {
        self.settle()?;
        let etat = self.state()?;
        let endormies = etat.veilleuses.iter().map(|v| {
            (
                v.application.clone(),
                [v.position.0, v.position.1, v.taille.0, v.taille.1],
            )
        });
        let (_, [x, y, l, h]) = places(&etat)
            .into_iter()
            .chain(endormies)
            .find(|(autre, _)| autre == nom)
            .with_context(|| format!("pas de fenêtre {nom}"))?;
        Ok([
            f64::from(x) - etat.camera.0 + f64::from(l) / 2.0,
            f64::from(y) - etat.camera.1 + f64::from(h) / 2.0,
        ])
    }

    /// Drags from this point, these keys held, slowly enough to be seen.
    fn drag(&self, tenues: &[&str], depart: [f64; 2], geste: [f64; 2]) -> Result<()> {
        self.drag_through(tenues, depart, &[(geste, 0.0)])
    }

    fn carry(&self, [x, y]: [f64; 2], pause: f64) -> Result<()> {
        let (l, _) = self.view_size()?;
        let bord = [l - 1.0 - x, 0.0];
        let retour = [l / 2.0 - x, 0.0];
        self.drag_through(MAIN, [x, y], &[(bord, pause), (retour, 0.0)])
    }

    /// The same, by several points counted from the first one, with a rest
    /// at each.
    fn drag_through(
        &self,
        tenues: &[&str],
        depart: [f64; 2],
        etapes: &[([f64; 2], f64)],
    ) -> Result<()> {
        self.lead(tenues, depart, etapes)?;
        self.let_go(tenues)?;
        self.rest(0.6);
        Ok(())
    }

    fn let_go(&self, tenues: &[&str]) -> Result<()> {
        self.press(false)?;
        self.hold(tenues, false)
    }

    fn hold(&self, tenues: &[&str], enfoncee: bool) -> Result<()> {
        for touche in tenues {
            let code = key_code(touche)?;
            self.request(&Demande::Touche { code, enfoncee })?;
        }
        Ok(())
    }

    /// The way there, without letting go.
    fn lead(&self, tenues: &[&str], [x, y]: [f64; 2], etapes: &[([f64; 2], f64)]) -> Result<()> {
        self.move_mouse(x, y)?;
        self.hold(tenues, true)?;
        self.press(true)?;
        const PAS: i32 = 50;
        let [mut ax, mut ay] = [0.0, 0.0];
        for ([bx, by], pause) in etapes {
            for pas in 1..=PAS {
                let part = f64::from(pas) / f64::from(PAS);
                self.move_mouse(x + ax + (bx - ax) * part, y + ay + (by - ay) * part)?;
                self.rest(0.02);
            }
            [ax, ay] = [*bx, *by];
            // What it waits for takes its time, seen or not.
            std::thread::sleep(Duration::from_secs_f64(pause.clamp(0.0, 30.0)));
        }
        Ok(())
    }

    /// Waits for the view to stop.
    fn settle(&self) -> Result<()> {
        self.wait_for(ATTENTE, || {
            let bouge = self.state()?.en_mouvement;
            Ok((!bouge)
                .then_some(())
                .ok_or("la vue bouge encore".to_owned()))
        })
    }

    fn wait_for(
        &self,
        duree: Duration,
        mut essai: impl FnMut() -> Result<std::result::Result<(), String>>,
    ) -> Result<()> {
        let limite = Instant::now() + duree;
        loop {
            match essai()? {
                Ok(()) => return Ok(()),
                Err(pourquoi) if Instant::now() > limite => bail!(pourquoi),
                Err(_) => std::thread::sleep(Duration::from_millis(30)),
            }
        }
    }

    /// Checks what the machine can: it must come true within a few seconds.
    fn check(&self, quoi: &str) -> Result<()> {
        let mots: Vec<&str> = quoi.split_whitespace().collect();
        self.wait_for(ATTENTE, || {
            let etat = self.state()?;
            let (vu, voulu) = match mots.as_slice() {
                ["fenetres", n] => (etat.fenetres.len().to_string(), (*n).to_owned()),
                ["veilleuses", n] => (etat.veilleuses.len().to_string(), (*n).to_owned()),
                ["ecran", n] => (etat.numero.to_string(), (*n).to_owned()),
                ["recul", n] => (format!("{:.0}", etat.recul * 100.0), (*n).to_owned()),
                ["zoom", n] => (etat.zoom.to_string(), (*n).to_owned()),
                ["active", nom] => {
                    let active = etat.fenetres.iter().find(|f| f.active);
                    let active = active.map_or("aucune", |f| &f.application);
                    (active.to_owned(), (*nom).to_owned())
                }
                ["etat", nom, voulu] => {
                    let fenetre = etat.fenetres.iter().find(|f| f.application == *nom);
                    let fenetre = fenetre.with_context(|| format!("pas de fenêtre {nom}"))?;
                    let vu = serde_json::to_value(fenetre.etat)?;
                    (
                        vu.as_str().unwrap_or_default().to_owned(),
                        (*voulu).to_owned(),
                    )
                }
                ["erreur", oui @ ("oui" | "non")] => {
                    let vu = if etat.erreur.is_some() { "oui" } else { "non" };
                    (vu.to_owned(), (*oui).to_owned())
                }
                // What applies a night light: `card`, `drawing` or `none`.
                ["couleurs", voulu] => {
                    let table = etat.rendus.first().and_then(|rendus| rendus.table);
                    let vu = serde_json::to_value(table)?;
                    let vu = vu.as_str().unwrap_or("none").to_owned();
                    (vu, (*voulu).to_owned())
                }
                ["places"] => {
                    let mut vues = places(&etat);
                    let mut voulues = self.retenues.clone();
                    vues.sort();
                    voulues.sort();
                    (format!("{vues:?}"), format!("{voulues:?}"))
                }
                ["bouge", nom] => {
                    let ou = |liste: &[(String, [i32; 4])]| {
                        liste.iter().find(|(n, _)| n == nom).map(|(_, p)| *p)
                    };
                    let (vue, avant) = (ou(&places(&etat)), ou(&self.retenues));
                    let vu = if vue == avant { "immobile" } else { "bouge" };
                    (vu.to_owned(), "bouge".to_owned())
                }
                ["reponse", ..] => {
                    let suite = quoi.trim_start_matches("reponse ");
                    let (demande, attendu) =
                        suite.split_once(" => ").context("« => » est attendu")?;
                    let reponse = self.hyprctl(demande)?;
                    // `!`: it must not be there.
                    let juste = match attendu.strip_prefix('!') {
                        Some(refuse) => !reponse.contains(refuse),
                        None => reponse.contains(attendu),
                    };
                    if juste {
                        return Ok(Ok(()));
                    }
                    (reponse, attendu.to_owned())
                }
                // What a client keeps of its own: its version, then its values.
                ["domaine", nom, ..] => {
                    let demande = Demande::LireDomaine {
                        domaine: (*nom).to_owned(),
                    };
                    let Reponse::Domaine {
                        version, valeurs, ..
                    } = self.request(&demande)?
                    else {
                        bail!("domaine attendu");
                    };
                    let suite = quoi.split_once(" => ").context("« => » est attendu")?.1;
                    let vu = format!("{version} {}", serde_json::to_string(&valeurs)?);
                    (vu, suite.to_owned())
                }
                _ => bail!("vérification inconnue"),
            };
            Ok(if vu == voulu {
                Ok(())
            } else {
                Err(format!("attendu {voulu}, vu {vu}"))
            })
        })
    }
}

/// The code of a key the book names.
fn key_code(nom: &str) -> Result<u32> {
    let nom = nom.trim();
    let trouvee = TOUCHES.iter().find(|(autre, _)| *autre == nom);
    Ok(trouvee
        .with_context(|| format!("touche inconnue : {nom}"))?
        .1)
}

fn places(etat: &Etat) -> Vec<(String, [i32; 4])> {
    let fenetres = etat.fenetres.iter();
    fenetres
        .map(|f| {
            let place = [f.position.0, f.position.1, f.taille.0, f.taille.1];
            (f.application.clone(), place)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_book_reads_and_names_each_test_once() {
        let epreuves = parse(include_str!("../../../docs/CAHIER-DE-TESTS.md"));
        assert!(epreuves.len() > 20, "{} tests", epreuves.len());
        let mut codes: Vec<_> = epreuves.iter().map(|e| &e.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), epreuves.len(), "un code sert deux fois");
        for epreuve in &epreuves {
            assert!(
                epreuve.texte.contains("**À voir :**"),
                "{} ne dit pas quoi regarder",
                epreuve.code
            );
            for geste in &epreuve.gestes {
                if let Some(touches) = geste.strip_prefix("touches ") {
                    for touche in touches.split('+') {
                        key_code(touche).unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn a_test_answers_to_its_code_its_ticket_and_its_chapter() {
        let livre = "## E. Lot\n\n### E2 · Aimant (DRI-3)\n\n**À voir :** colle.\n\n\
                     ```demo\nouvrir a\n```\n\n- [ ] Conforme\n";
        let [epreuve] = parse(livre).try_into().unwrap();
        assert_eq!(epreuve.gestes, ["ouvrir a"]);
        assert_eq!(epreuve.chapitre, "E. Lot");
        assert!(!epreuve.texte.contains("[ ]"));
        assert!(!parse("### C2 · Mouvement (A11Y-1)\n")[0].answers("a1"));
        for nom in ["e2", "DRI-3", "e"] {
            assert!(epreuve.answers(nom), "{nom}");
        }
        assert!(!epreuve.answers("DRI-4"));
    }
}
