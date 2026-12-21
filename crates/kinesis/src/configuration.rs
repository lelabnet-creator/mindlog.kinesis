//! La configuration Lua de Kinesis : ce qu'elle déclare, et son rechargement.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CStr, OsStr, OsString};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;
use kinesis_config::{Appel, Controle, Erreur, Hote, Moteur, Pouvoir, Valeur, au_repos, options};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use smithay::reexports::calloop::channel::{self, Event};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction, RegistrationToken};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::hl::{self, Action, Refus};
use crate::raccourcis::{self, Declencheur, Modificateurs, Options, Raccourci};
use crate::reglages::Reglages;
use crate::regles::{self, Attentes, Regles};

/// Variable d'environnement qui nomme la configuration.
pub const VARIABLE: &str = "KINESIS_CONFIG";

/// La configuration livrée, quand l'utilisateur n'en a pas.
const LIVREE: &str = include_str!("../../../kinesis.lua");

/// La configuration à lire : celle qu'on nomme, ou celle de l'utilisateur.
pub fn fichier() -> Option<PathBuf> {
    if let Some(fichier) = std::env::var_os(VARIABLE) {
        return Some(fichier.into());
    }
    let dossier = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))?;
    Some(dossier.join("kinesis/kinesis.lua"))
}

/// Tout ce qu'une configuration a déclaré.
#[derive(Default)]
pub struct Configuration {
    pub reglages: Reglages,
    /// Ce qu'`hl.config` a posé, même ce qui n'a pas encore d'effet.
    pub poses: BTreeMap<String, Valeur>,
    pub regles: Regles,
    pub raccourcis: Vec<Raccourci>,
    /// Les sous-modes, et celui où l'on va après un raccourci.
    pub sous_modes: HashMap<String, Option<String>>,
    /// Les variables des programmes lancés.
    pub environnement: BTreeMap<String, String>,
    pub ecoutes: Vec<Ecoute>,
    pub minuteries: Vec<Minuterie>,
    /// Ce qui a été compris mais n'a pas encore d'effet : le ticket, quoi, où.
    pub sans_effet: BTreeMap<(&'static str, String), Vec<String>>,
    /// À faire dès que la configuration est en place.
    pub a_faire: Vec<Action>,
    /// Ce qu'Hyprland refuserait, avec le fichier et la ligne.
    pub fautes: Vec<String>,
    /// Ce qu'il accepte, sans que cela veuille rien dire.
    pub avis: Vec<String>,
    /// Elle tient lieu d'une meilleure : la prochaine la remplace, même si elle
    /// a des fautes.
    provisoire: bool,
    controle: Controle,
    /// Le sous-mode en cours de définition.
    en_cours: String,
}

type Touches = (Modificateurs, Vec<Declencheur>);

fn texte(valeur: &Valeur) -> Option<String> {
    match valeur {
        Valeur::Texte(texte) => Some(texte.clone()),
        Valeur::Entier(entier) => Some(entier.to_string()),
        Valeur::Nombre(nombre) => Some(nombre.to_string()),
        _ => None,
    }
}

/// Ce que rend un appel refusé : `false` dit au prélude de ne rendre aucun
/// objet.
fn refus(appel: &Appel, objet: bool) -> Valeur {
    if objet || appel.nom.contains(".get_") || appel.nom.contains(".is_") {
        Valeur::Rien
    } else {
        false.into()
    }
}

/// Une fonction à appeler quand quelque chose arrive.
pub struct Ecoute {
    pub numero: u64,
    pub evenement: String,
    pub fonction: u64,
}

pub struct Minuterie {
    pub numero: u64,
    pub fonction: u64,
    pub delai: Duration,
    pub repete: bool,
    pub active: bool,
    pub jeton: Option<RegistrationToken>,
}

/// Au-delà, une fonction de la configuration fait perdre une image.
const LENTEUR: Duration = Duration::from_millis(8);

/// Les événements que Kinesis annonce déjà.
const EVENEMENTS: &[&str] = &[
    "hyprland.start",
    "hyprland.shutdown",
    "config.reloaded",
    "keybinds.submap",
];

impl Configuration {
    /// Enregistre ce que dit un appel, et y répond. Comme dans Hyprland, une
    /// faute est notée et la suite se lit ; seul Lua peut tout arrêter.
    pub fn declarer(&mut self, appel: &Appel) -> Result<Valeur, String> {
        if appel.nom == "faute" {
            let message = appel.arguments.first().and_then(Valeur::texte);
            self.refuser(appel, message.unwrap_or_default());
            return Ok(Valeur::Rien);
        }
        if let Err(faute) = self.controle.verifier(appel) {
            if faute.arret {
                return Err(format!("{} : {}", appel.nom, faute.messages.join(", ")));
            }
            for message in &faute.messages {
                self.refuser(appel, &format!("{} : {message}", appel.nom));
            }
            // Les réglages justes d'un `hl.config` prennent effet.
            if appel.nom != "hl.config" {
                return Ok(refus(appel, faute.objet));
            }
        }
        let appel = &kinesis_config::normaliser(appel);
        if appel.nom == "hl.bind"
            && let Err(message) = self.lire_les_touches(appel)
        {
            self.refuser(appel, &format!("hl.bind : {message}"));
            return Ok(refus(appel, false));
        }
        match self.traduire(appel) {
            Ok(valeur) => Ok(valeur),
            Err(Refus::Faute(message)) if appel.nom.starts_with("kinesis.") => Err(message),
            Err(Refus::Faute(message)) => {
                self.prevenir(appel, &message);
                Ok(Valeur::Rien)
            }
            Err(Refus::PlusTard(ticket)) => {
                self.attendre(ticket, appel, appel.nom.clone());
                Ok(au_repos(&appel.nom))
            }
        }
    }

    fn refuser(&mut self, appel: &Appel, message: &str) {
        let (fichier, ligne) = (appel.fichier.display(), appel.ligne);
        self.fautes.push(format!("{fichier}:{ligne}: {message}"));
    }

    fn prevenir(&mut self, appel: &Appel, message: &str) {
        let (fichier, ligne, nom) = (appel.fichier.display(), appel.ligne, &appel.nom);
        self.avis
            .push(format!("{fichier}:{ligne}: {nom} : {message}"));
    }

    /// Les touches d'un `hl.bind`.
    fn lire_les_touches(&self, appel: &Appel) -> Result<Touches, String> {
        let ecrit = appel.arguments.first().and_then(texte).unwrap_or_default();
        let (modificateurs, declencheurs) = raccourcis::lire(&ecrit)?;
        if declencheurs[0] == Declencheur::Toutes
            && modificateurs == Modificateurs::default()
            && self.en_cours.is_empty()
        {
            return Err("catchall ne sert que dans un sous-mode".into());
        }
        Ok((modificateurs, declencheurs))
    }

    fn attendre(&mut self, ticket: &'static str, appel: &Appel, quoi: String) {
        let lieu = format!("{}:{}", appel.fichier.display(), appel.ligne);
        self.sans_effet
            .entry((ticket, quoi))
            .or_default()
            .push(lieu);
    }

    fn attendre_tout(&mut self, appel: &Appel, attentes: Attentes) {
        for (ticket, quoi) in attentes {
            self.attendre(ticket, appel, format!("{} : {quoi}", appel.nom));
        }
    }

    fn traduire(&mut self, appel: &Appel) -> hl::Lu<Valeur> {
        let rien = Valeur::Rien;
        let argument = |rang: usize| appel.arguments.get(rang).unwrap_or(&rien);
        let texte = |rang: usize| {
            texte(argument(rang)).ok_or_else(|| {
                Refus::Faute(format!("argument {} : un texte est attendu", rang + 1))
            })
        };
        let fonction = |rang: usize| match argument(rang) {
            Valeur::Fonction(numero) => Ok(*numero),
            _ => Err(Refus::Faute(format!(
                "argument {} : une fonction est attendue",
                rang + 1
            ))),
        };
        if let Some((objet, methode)) = appel.nom.split_once(':')
            && appel.sur.is_some()
        {
            return self.methode(objet, methode, appel);
        }
        match appel.nom.as_str() {
            "kinesis.config" => {
                self.reglages.appliquer(argument(0)).map_err(Refus::Faute)?;
            }
            "hl.config" => self.regler(appel)?,
            "kinesis.get_config" => return self.reglages.lire(&texte(0)?).map_err(Refus::Faute),
            "hl.get_config" => {
                return Ok(self.valeur_de(&texte(0)?).unwrap_or(Valeur::Rien));
            }
            "hl.bind" => self.lier(appel, &texte(0)?, argument(1), argument(2))?,
            "hl.unbind" => {
                let ecrit = texte(0)?;
                // Un raccourci qu'on ne comprend pas n'a pas pu être posé.
                if let Ok(touches) = raccourcis::lire(&ecrit) {
                    let siennes = |r: &Raccourci| raccourcis::lire(&r.ecrit).ok();
                    let garde = |r: &Raccourci| siennes(r).as_ref() != Some(&touches);
                    self.raccourcis.retain(garde);
                }
            }
            "hl.define_submap" => {
                let retour = argument(1).texte().map(|retour| match retour {
                    "reset" => String::new(),
                    retour => retour.to_owned(),
                });
                self.en_cours = texte(0)?;
                self.sous_modes.insert(self.en_cours.clone(), retour);
            }
            "hl.define_submap:fin" => self.en_cours.clear(),
            "hl.env" => {
                self.environnement.insert(texte(0)?, texte(1)?);
            }
            "hl.exec_cmd" => {
                let mut attentes = Attentes::new();
                let regles = match argument(1) {
                    regles @ Valeur::Table(_) => regles::effets(regles, &mut attentes)?,
                    _ => Vec::new(),
                };
                self.attendre_tout(appel, attentes);
                self.a_faire.push(Action::Lancer(texte(0)?, regles));
            }
            "hl.dispatch" => self.a_faire.push(Action::donnee(appel.arguments.first())?),
            "hl.on" => {
                let evenement = texte(0)?;
                let fonction = fonction(1)?;
                if !EVENEMENTS.contains(&evenement.as_str()) {
                    self.attendre("IPC-2", appel, format!("hl.on {evenement}"));
                }
                self.ecoutes.push(Ecoute {
                    numero: appel.numero,
                    evenement,
                    fonction,
                });
            }
            "hl.timer" => {
                let fonction = fonction(0)?;
                let delai = match argument(1).champ("timeout") {
                    Some(Valeur::Entier(delai)) => u64::try_from(*delai).ok(),
                    Some(Valeur::Nombre(delai)) => Some(*delai as u64),
                    _ => None,
                };
                let repete = match argument(1).champ("type").map(Valeur::texte) {
                    None | Some(Some("oneshot")) => false,
                    Some(Some("repeat")) => true,
                    _ => return Err(Refus::Faute("type : repeat ou oneshot est attendu".into())),
                };
                let Some(delai) = delai.filter(|delai| *delai > 0) else {
                    return Err(Refus::Faute(
                        "timeout : un nombre de millisecondes est attendu".into(),
                    ));
                };
                self.minuteries.push(Minuterie {
                    numero: appel.numero,
                    fonction,
                    delai: Duration::from_millis(delai),
                    repete,
                    active: true,
                    jeton: None,
                });
            }
            "hl.window_rule" => {
                let attentes = self.regles.ajouter(appel.numero, argument(0))?;
                self.attendre_tout(appel, attentes);
            }
            "hl.workspace_rule" => {
                let attentes = self.regles.ajouter_un_ecran(appel.numero, argument(0))?;
                self.attendre_tout(appel, attentes);
            }
            "hl.layer_rule" => {
                regles::verifier_une_couche(argument(0))?;
                return Err(Refus::PlusTard("PRO-1"));
            }
            "hl.version" => return Ok(au_repos("hl.version")),
            // Hors d'un bureau, il n'y a rien à décrire.
            "hl.get_layers" => return Err(Refus::PlusTard("PRO-1")),
            nom if nom.starts_with("hl.get_") => return Ok(au_repos(nom)),
            "print" => info!("{} : {:?}", appel.fichier.display(), appel.arguments),
            // Une action ne fait rien tant qu'on ne la lance pas.
            nom if nom.contains(".dsp.") => {
                let mut attentes = Attentes::new();
                Action::lire_et_dire(appel, &mut attentes)?;
                self.attendre_tout(appel, attentes);
            }
            nom => return Err(Refus::PlusTard(hl::ticket_d_appel(nom))),
        }
        Ok(Valeur::Rien)
    }

    /// `hl.config` : chaque clé à part, car toutes n'ont pas d'effet.
    fn regler(&mut self, appel: &Appel) -> hl::Lu<()> {
        let table = appel.arguments.first().unwrap_or(&Valeur::Rien);
        for (cle, valeur) in kinesis_config::cles(table) {
            // Refusé, il est déjà dans les fautes.
            let Ok(valeur) = kinesis_config::lire_un_reglage(&cle, valeur) else {
                continue;
            };
            self.poses.insert(cle.clone(), valeur.clone());
            // Une valeur que Kinesis ne prend pas n'empêche pas les autres.
            let pose = hl::reglage(&cle, &valeur).and_then(|regle| {
                let regle = regle.map(|(reglage, valeur)| (reglage.to_owned(), valeur));
                let pose = self.reglages.poser(regle.into_iter().collect());
                pose.map_err(Refus::Faute)
            });
            match pose {
                Ok(()) => {}
                Err(Refus::PlusTard(ticket)) => self.attendre(ticket, appel, cle),
                Err(Refus::Faute(message)) => self.prevenir(appel, &message),
            }
        }
        Ok(())
    }

    fn lier(
        &mut self,
        appel: &Appel,
        ecrit: &str,
        action: &Valeur,
        options: &Valeur,
    ) -> hl::Lu<()> {
        let (modificateurs, declencheurs) = self.lire_les_touches(appel).map_err(Refus::Faute)?;
        let declencheur = match declencheurs[..] {
            [Declencheur::Jamais] => {
                self.attendre("ENT-1", appel, "hl.bind : interrupteur".into());
                Declencheur::Jamais
            }
            [seul] => seul,
            _ => {
                self.attendre("ENT-1", appel, "hl.bind : plusieurs touches".into());
                Declencheur::Jamais
            }
        };
        let geste = match action {
            Valeur::Appel(appel) => {
                let nom = appel.nom.rsplit('.').next().unwrap_or_default();
                format!("HL.Dispatcher({nom})")
            }
            Valeur::Fonction(numero) => format!("function: 0x{numero:x}"),
            _ => String::new(),
        };
        let marques = raccourcis::marques(options, declencheur);
        let description = options.champ("description").and_then(texte);
        let action = match Action::donnee(Some(action)) {
            Ok(action) => action,
            // L'action elle-même a déjà dit ce qui manque. Le raccourci reste
            // pris : sa touche ne doit pas arriver au client.
            Err(_) => Action::Rien,
        };
        let (options, a_venir) = Options::lire(options);
        for option in a_venir {
            self.attendre("ENT-1", appel, format!("hl.bind : {option}"));
        }
        self.raccourcis.push(Raccourci {
            numero: appel.numero,
            ecrit: ecrit.to_owned(),
            modificateurs,
            declencheur,
            action,
            options,
            sous_mode: self.en_cours.clone(),
            actif: true,
            geste,
            description,
            marques,
        });
        Ok(())
    }

    /// Ce que vaut une clé d'Hyprland, écrite avec « . » ou « : ». Rien : elle
    /// n'existe pas.
    pub fn valeur_de(&self, cle: &str) -> Option<Valeur> {
        let cle = cle.replace(':', ".");
        let origine = options::origine(&cle)?;
        let posee = self.poses.get(&cle);
        let rendue = |valeur: &Valeur| options::rendue(&cle, valeur);
        let Some(reglage) = hl::reglage_de(&cle) else {
            return Some(posee.map_or(origine, rendue));
        };
        // `kinesis.config` a pu la changer depuis.
        let actuelle = self.reglages.lire(reglage).unwrap_or(Valeur::Rien);
        let tient = |posee: &&Valeur| match hl::reglage(&cle, posee) {
            Ok(Some((_, json))) => Valeur::from(json) == actuelle,
            _ => true,
        };
        Some(match posee.filter(tient) {
            Some(posee) => rendue(posee),
            // Vide, XKB choisit : c'est la valeur d'origine.
            None if actuelle.texte() == Some("") => origine,
            None => rendue(&hl::rendre_un_reglage(&cle, &actuelle)),
        })
    }

    /// `hl.config` a-t-il posé cette clé ?
    pub fn est_posee(&self, cle: &str) -> bool {
        self.poses.contains_key(&cle.replace(':', "."))
    }

    /// Une méthode de ce qu'a rendu `hl.bind`, `hl.on` ou `hl.timer`.
    fn methode(&mut self, objet: &str, methode: &str, appel: &Appel) -> hl::Lu<Valeur> {
        let vise = appel.sur.unwrap_or(0);
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let voulu = premier != &Valeur::Logique(false);
        let raccourci = self.raccourcis.iter_mut().find(|r| r.numero == vise);
        let minuterie = self.minuteries.iter_mut().find(|m| m.numero == vise);
        match (objet, methode) {
            ("hl.window_rule" | "hl.workspace_rule", "set_enabled") => {
                self.regles.activer(vise, voulu);
            }
            ("hl.window_rule" | "hl.workspace_rule", "is_enabled") => {
                return Ok(self.regles.active(vise).into());
            }
            ("hl.bind", "set_enabled") => {
                if let Some(raccourci) = raccourci {
                    raccourci.actif = voulu;
                }
            }
            ("hl.bind", "is_enabled") => return Ok(raccourci.is_some_and(|r| r.actif).into()),
            ("hl.bind", "remove" | "unbind") => self.raccourcis.retain(|r| r.numero != vise),
            ("hl.on", "is_active") => {
                return Ok(self.ecoutes.iter().any(|e| e.numero == vise).into());
            }
            ("hl.on", "remove") => self.ecoutes.retain(|e| e.numero != vise),
            ("hl.timer", "set_enabled") => {
                if let Some(minuterie) = minuterie {
                    minuterie.active = voulu;
                }
            }
            ("hl.timer", "is_enabled") => return Ok(minuterie.is_some_and(|m| m.active).into()),
            ("hl.timer", "set_timeout") => match premier {
                Valeur::Entier(delai @ 1..) => {
                    if let Some(minuterie) = minuterie {
                        minuterie.delai = Duration::from_millis(delai.unsigned_abs());
                    }
                }
                _ => {
                    return Err(Refus::Faute(
                        "un nombre de millisecondes est attendu".into(),
                    ));
                }
            },
            _ => return Err(Refus::PlusTard(hl::ticket_d_appel(objet))),
        }
        Ok(Valeur::Rien)
    }
}

/// L'hôte pendant un chargement : il n'applique rien avant la fin. Une faute
/// laisse ainsi l'ancienne configuration en place.
struct Chargement<Q> {
    /// Répond sur l'état présent du bureau.
    interroger: Q,
    configuration: Configuration,
}

impl<Q: FnMut(&Appel) -> Option<Valeur>> Hote for Chargement<Q> {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        match (self.interroger)(appel) {
            Some(reponse) => Ok(reponse),
            None => self.configuration.declarer(appel),
        }
    }
}

/// Une configuration lue, pas encore en place.
struct Charge {
    rendu: Result<(Moteur, Configuration), Erreur>,
    /// Les fichiers lus, même si l'un d'eux est fautif.
    lus: Vec<PathBuf>,
    depart: Instant,
}

impl Charge {
    fn lire(
        interroger: impl FnMut(&Appel) -> Option<Valeur>,
        lire: impl FnOnce(&mut Moteur, &mut dyn Hote) -> Result<(), Erreur>,
    ) -> Self {
        let depart = Instant::now();
        let mut lus = Vec::new();
        let mut hote = Chargement {
            interroger,
            configuration: Configuration::default(),
        };
        let rendu = Moteur::new(Pouvoir::Entier).and_then(|mut moteur| {
            let bien = lire(&mut moteur, &mut hote);
            lus = moteur.fichiers();
            bien.map(|()| moteur)
        });
        Self {
            rendu: rendu.map(|moteur| (moteur, hote.configuration)),
            lus,
            depart,
        }
    }
}

/// Ce que `kinesis check` a trouvé.
#[derive(Default)]
pub struct Verdict {
    /// Ce qu'Hyprland refuserait au chargement.
    pub fautes: Vec<String>,
    /// Ce qui ne veut rien dire, et ce qui a échoué dans les fonctions, jouées
    /// hors de toute session.
    pub a_voir: Vec<String>,
    pub appels: usize,
    pub configuration: Configuration,
    fonctions: Vec<u64>,
}

impl Hote for Verdict {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        for argument in &appel.arguments {
            argument.fonctions(&mut self.fonctions);
        }
        self.appels += 1;
        self.configuration.declarer(appel)
    }
}

/// Joue une configuration et ses fonctions, sans rien toucher sur la machine.
pub fn verifier(fichier: &Path) -> Result<Verdict> {
    let mut moteur = Moteur::new(Pouvoir::Aucun)?;
    let mut verdict = Verdict::default();
    match moteur.charger(fichier, &mut verdict) {
        Err(erreur @ Erreur::Fichier(..)) => return Err(erreur.into()),
        Err(erreur) => verdict.configuration.fautes.push(erreur.to_string()),
        Ok(()) => {}
    }
    verdict.fautes = std::mem::take(&mut verdict.configuration.fautes);
    verdict.a_voir = std::mem::take(&mut verdict.configuration.avis);
    // Elles en donnent parfois d'autres, qu'on ne joue pas.
    for fonction in std::mem::take(&mut verdict.fonctions) {
        if let Err(erreur) = moteur.rappeler(fonction, &[], &mut verdict) {
            verdict.a_voir.push(erreur.to_string());
        }
    }
    verdict.a_voir.append(&mut verdict.configuration.fautes);
    verdict.a_voir.append(&mut verdict.configuration.avis);
    Ok(verdict)
}

/// Ce qu'on affiche de ces fautes : la première, et combien d'autres.
fn annonce(fautes: &[String]) -> Option<String> {
    let premiere = fautes.first()?;
    Some(match fautes.len() - 1 {
        0 => premiere.clone(),
        autres => format!("{premiere} (et {autres} de plus : kinesis check)"),
    })
}

/// Ce que dit le fil qui lit une configuration.
enum Nouvelle {
    /// Il demande l'état du bureau, et attend la réponse.
    Question(Appel, mpsc::Sender<Option<Valeur>>),
    Finie(Box<Charge>),
}

/// Ce qu'un texte évalué a donné.
#[derive(Default)]
pub struct Evaluation {
    /// Sa valeur, s'il en a une.
    pub valeur: Option<String>,
    pub fautes: Vec<String>,
    /// Ce qui n'a rien fait, et pourquoi.
    pub avis: Vec<String>,
    pub imprime: Vec<String>,
}

/// L'hôte d'un Lua joué après le chargement : tout prend effet aussitôt.
struct Vivant<'a> {
    kinesis: &'a mut Kinesis,
    /// Pour un texte évalué, celui qui l'a envoyé apprend ce qu'il a donné.
    /// Pour une fonction de la configuration, l'écran et le journal le disent.
    evaluation: Option<&'a mut Evaluation>,
}

impl Hote for Vivant<'_> {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        if let Some(reponse) = self.kinesis.interroger(appel) {
            return Ok(reponse);
        }
        if appel.nom == "print"
            && let Some(evaluation) = &mut self.evaluation
        {
            let ligne = appel.arguments.first().and_then(texte);
            evaluation.imprime.push(ligne.unwrap_or_default());
            return Ok(Valeur::Rien);
        }
        let configuration = &mut self.kinesis.configuration;
        let avant = configuration.reglages.clone();
        // Un rappel joué chaque seconde n'allonge pas cette liste sans fin.
        let deja = std::mem::take(&mut configuration.sans_effet);
        let reponse = configuration.declarer(appel);
        let sans_effet = std::mem::replace(&mut configuration.sans_effet, deja);
        let mut avis = std::mem::take(&mut configuration.avis);
        let fautes = std::mem::take(&mut configuration.fautes);
        for (ticket, quoi) in sans_effet.into_keys() {
            let texte = format!("{quoi} : sans effet pour l'instant ({ticket})");
            // Un réglage est gardé, et se relit : Hyprland dirait « ok ».
            if quoi.contains(".dsp.") {
                avis.push(texte);
            } else {
                info!("{texte}");
            }
        }
        avis.extend(self.kinesis.suivre_la_configuration(&avant));
        crate::base::persister(self.kinesis, &avant);
        if let Some(evaluation) = &mut self.evaluation {
            evaluation.fautes.extend(fautes);
            evaluation.avis.extend(avis);
            return reponse;
        }
        for avis in avis {
            warn!("{avis}");
        }
        if !fautes.is_empty() {
            self.kinesis.annoncer(annonce(&fautes));
        }
        reponse
    }
}

/// Ce qui change dans un dossier quand un éditeur enregistre : une écriture
/// finie, ou un nouveau fichier mis à la place de l'ancien.
const CHANGEMENTS: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::ONLYDIR);

/// Prévient quand un fichier de la configuration change. On surveille les
/// dossiers : un éditeur remplace souvent le fichier au lieu de l'écrire.
pub struct Guet {
    inotify: OwnedFd,
    fichier: PathBuf,
    /// Les noms attendus, pour chaque dossier surveillé.
    noms: HashMap<i32, HashSet<OsString>>,
}

impl Guet {
    fn new(fichier: PathBuf) -> Result<Self> {
        let drapeaux = CreateFlags::NONBLOCK | CreateFlags::CLOEXEC;
        Ok(Self {
            inotify: inotify::init(drapeaux)?,
            fichier,
            noms: HashMap::new(),
        })
    }

    /// Surveille ces fichiers, et là où mènent leurs liens.
    fn suivre(&mut self, fichiers: &[PathBuf]) {
        let vrais = fichiers.iter().filter_map(|f| f.canonicalize().ok());
        let tous: Vec<_> = fichiers.iter().cloned().chain(vrais).collect();
        self.noms.clear();
        for fichier in &tous {
            let (Some(dossier), Some(nom)) = (fichier.parent(), fichier.file_name()) else {
                continue;
            };
            // Déjà surveillé, un dossier garde son numéro. Absent, il n'y a
            // rien à surveiller.
            if let Ok(numero) = inotify::add_watch(&self.inotify, dossier, CHANGEMENTS) {
                self.noms.entry(numero).or_default().insert(nom.to_owned());
            }
        }
    }

    /// Vide ce qui est arrivé. Vrai si l'un des fichiers a changé.
    fn change(&self) -> bool {
        let mut tampon = [MaybeUninit::uninit(); 4096];
        let mut evenements = inotify::Reader::new(&self.inotify, &mut tampon);
        let mut change = false;
        while let Ok(evenement) = evenements.next() {
            // File pleine : on ne sait plus, donc on relit.
            change |= evenement.events().contains(ReadFlags::QUEUE_OVERFLOW)
                || self.noms.get(&evenement.wd()).is_some_and(|noms| {
                    let nom = evenement.file_name().map(CStr::to_bytes);
                    nom.is_some_and(|nom| noms.contains(OsStr::from_bytes(nom)))
                });
        }
        change
    }
}

/// Lit la configuration, puis la relit à chaque changement de l'un de ses
/// fichiers.
pub fn surveiller(boucle: &EventLoop<'static, Kinesis>, kinesis: &mut Kinesis) -> Result<()> {
    if let Some(fichier) = fichier() {
        let mut guet = Guet::new(fichier.clone())?;
        // Avant de lire : une écriture pendant la lecture ne se perd pas.
        guet.suivre(std::slice::from_ref(&fichier));
        let source = Generic::new(guet.inotify.try_clone()?, Interest::READ, Mode::Level);
        kinesis.guet = Some(guet);
        boucle
            .handle()
            .insert_source(source, move |_, _, kinesis| {
                if kinesis.guet.as_ref().is_some_and(Guet::change) {
                    kinesis.recharger();
                }
                Ok(PostAction::Continue)
            })
            .map_err(|erreur| erreur.error)?;
        // Au démarrage, on l'attend : il n'y a encore rien à afficher.
        if fichier.exists() {
            let charge = Charge::lire(
                |appel| kinesis.interroger(appel),
                |moteur, hote| moteur.charger(&fichier, hote),
            );
            kinesis.appliquer(charge);
        }
    }
    if kinesis.moteur.is_none() {
        // Ni configuration, ni raccourci : on prend ceux d'origine.
        let faute = kinesis.annonce.take();
        let fautes = std::mem::take(&mut kinesis.fautes);
        let charge = Charge::lire(
            |appel| kinesis.interroger(appel),
            |moteur, hote| moteur.charger_texte("kinesis.lua", LIVREE, hote),
        );
        kinesis.appliquer(charge);
        kinesis.configuration.provisoire = true;
        kinesis.annonce = faute;
        kinesis.fautes = fautes;
    }
    kinesis.annoncer_evenement("hyprland.start", &[]);
    Ok(())
}

impl Kinesis {
    pub fn recharger(&mut self) {
        self.relire();
    }

    /// Relit la configuration de l'utilisateur, si elle existe. Un autre fil la
    /// lit : aucune image ne l'attend, même si elle tourne sans fin. Dit si une
    /// lecture a commencé : [`Kinesis::servir_ceux_qui_attendent`] la suivra.
    pub fn relire(&mut self) -> bool {
        let fichier = self.guet.as_ref().map(|guet| guet.fichier.clone());
        let Some(fichier) = fichier.filter(|fichier| fichier.exists()) else {
            return false;
        };
        self.lecture += 1;
        let lecture = self.lecture;
        let (envoi, reception) = channel::channel();
        let source = self
            .boucle
            .insert_source(reception, move |nouvelle, (), kinesis| {
                // Relue depuis : celle-ci ne compte plus.
                if kinesis.lecture != lecture {
                    return;
                }
                match nouvelle {
                    Event::Msg(Nouvelle::Question(appel, reponse)) => {
                        let _ = reponse.send(kinesis.interroger(&appel));
                    }
                    Event::Msg(Nouvelle::Finie(charge)) => {
                        kinesis.lecture += 1;
                        if kinesis.appliquer(*charge) {
                            kinesis.annoncer_evenement("config.reloaded", &[]);
                        }
                        kinesis.servir_ceux_qui_attendent();
                    }
                    Event::Closed => {
                        kinesis.annoncer(Some("la lecture de la configuration a échoué".into()));
                        kinesis.servir_ceux_qui_attendent();
                    }
                }
            });
        if let Err(erreur) = source {
            warn!("configuration non relue : {erreur}");
            return false;
        }
        let questions = envoi.clone();
        let interroger = move |appel: &Appel| {
            // Le reste ne dépend que de la configuration elle-même.
            if !appel.nom.starts_with("hl.get_") || appel.nom == "hl.get_config" {
                return None;
            }
            let (reponse, attente) = mpsc::channel();
            let question = Nouvelle::Question(appel.clone(), reponse);
            questions.send(question).ok()?;
            attente.recv().ok()?
        };
        let fil = std::thread::Builder::new()
            .name("configuration".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let charge =
                    Charge::lire(interroger, |moteur, hote| moteur.charger(&fichier, hote));
                let _ = envoi.send(Nouvelle::Finie(Box::new(charge)));
            });
        if let Err(erreur) = &fil {
            warn!("configuration non relue : {erreur}");
        }
        fil.is_ok()
    }

    /// Met en place une configuration lue, si elle est sans faute. Dit si elle
    /// l'est.
    fn appliquer(&mut self, charge: Charge) -> bool {
        if let Some(guet) = &mut self.guet {
            let mut lus = charge.lus;
            lus.push(guet.fichier.clone());
            guet.suivre(&lus);
        }
        match charge.rendu {
            Ok((moteur, mut configuration)) => {
                self.fautes = std::mem::take(&mut configuration.fautes);
                for message in self.fautes.iter().chain(&configuration.avis) {
                    warn!("{message}");
                }
                configuration.avis.clear();
                let annonce = annonce(&self.fautes);
                configuration.provisoire |= annonce.is_some();
                if annonce.is_some() && self.moteur.is_some() && !self.configuration.provisoire {
                    // La dernière version sans faute reste.
                    self.annoncer(annonce);
                    return false;
                }
                for ((ticket, quoi), lieux) in &configuration.sans_effet {
                    warn!(
                        "sans effet pour l'instant ({ticket}) : {quoi}, {}",
                        lieux[0]
                    );
                }
                self.cesser_de_repeter();
                for minuterie in &self.configuration.minuteries {
                    if let Some(jeton) = minuterie.jeton {
                        self.boucle.remove(jeton);
                    }
                }
                self.annoncer(annonce);
                let avant = std::mem::replace(&mut self.configuration, configuration).reglages;
                self.moteur = Some(moteur);
                // Les règles d'avant ont pu partir.
                self.configuration.regles.changees = true;
                for avis in self.suivre_la_configuration(&avant) {
                    warn!("{avis}");
                }
                self.redessiner();
                info!("configuration appliquée en {:?}", charge.depart.elapsed());
                self.evenement("configreloaded", "");
                true
            }
            Err(erreur) => {
                // Les derniers réglages valides restent.
                let cause = match &erreur {
                    Erreur::Fichier(_, cause) => format!(" : {cause}"),
                    _ => String::new(),
                };
                warn!("configuration ignorée : {erreur}{cause}");
                self.fautes = vec![format!("{erreur}{cause}")];
                self.annoncer(Some(format!("{erreur}{cause}")));
                false
            }
        }
    }

    /// Met Kinesis en accord avec sa configuration, après un changement. Rend
    /// ce qui était impossible.
    fn suivre_la_configuration(&mut self, avant: &Reglages) -> Vec<String> {
        if self.configuration.reglages != *avant {
            self.regler(avant);
        }
        if std::mem::take(&mut self.configuration.regles.changees) {
            for lieu in self.configuration.regles.permanents().collect::<Vec<_>>() {
                let numero = self.numero_de(&lieu);
                self.monde.preparer(numero);
            }
            self.arranger();
        }
        self.armer_les_minuteries();
        let mut impossibles = Vec::new();
        for action in std::mem::take(&mut self.configuration.a_faire) {
            if let Err(erreur) = self.tenter(&action) {
                impossibles.push(format!("hl.dispatch : {erreur:#}"));
            }
        }
        impossibles
    }

    /// Ce que vaut une clé d'Hyprland.
    pub fn valeur_de(&self, cle: &str) -> Option<Valeur> {
        self.configuration.valeur_de(cle)
    }

    /// Joue un texte, comme `hyprctl eval`.
    pub fn evaluer(&mut self, texte: &str) -> Evaluation {
        let mut evaluation = Evaluation::default();
        let Some(mut moteur) = self.moteur.take() else {
            evaluation
                .fautes
                .push("la configuration est occupée".into());
            return evaluation;
        };
        let mut hote = Vivant {
            kinesis: self,
            evaluation: Some(&mut evaluation),
        };
        let rendu = moteur.evaluer(texte, &mut hote);
        self.moteur = Some(moteur);
        match rendu {
            Ok(valeur) => evaluation.valeur = valeur,
            Err(erreur) => evaluation.fautes.push(erreur.to_string()),
        }
        evaluation
    }

    /// Rejoue une fonction de la configuration.
    pub fn rappeler(&mut self, fonction: u64, arguments: &[Valeur]) {
        // Absent : une fonction est déjà en cours, et ne se relance pas.
        let Some(mut moteur) = self.moteur.take() else {
            return;
        };
        let depart = Instant::now();
        let mut hote = Vivant {
            kinesis: self,
            evaluation: None,
        };
        if let Err(erreur) = moteur.rappeler(fonction, arguments, &mut hote) {
            warn!("{erreur}");
            self.annoncer(Some(erreur.to_string()));
        }
        // Une commande qu'elle attend ne se coupe pas : on le dit, au moins.
        let duree = depart.elapsed();
        if duree > LENTEUR {
            warn!("une fonction de la configuration a retenu l'affichage {duree:?}");
        }
        self.moteur = Some(moteur);
    }

    /// Appelle ceux qui attendent cet événement.
    pub fn annoncer_evenement(&mut self, evenement: &str, arguments: &[Valeur]) {
        let ecoutes = self.configuration.ecoutes.iter();
        let fonctions: Vec<_> = ecoutes
            .filter(|ecoute| ecoute.evenement == evenement)
            .map(|ecoute| ecoute.fonction)
            .collect();
        for fonction in fonctions {
            self.rappeler(fonction, arguments);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Hote for Configuration {
        fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
            self.declarer(appel)
        }
    }

    /// La configuration livrée dit les réglages d'origine, tous, et n'emploie
    /// rien qui n'ait d'effet.
    #[test]
    fn la_configuration_livree_reprend_les_reglages_d_origine() {
        struct Livree(Valeur, Configuration);
        impl Hote for Livree {
            fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
                if appel.nom == "kinesis.config" {
                    self.0 = appel.arguments[0].clone();
                }
                self.1.declarer(appel)
            }
        }
        let mut livree = Livree(Valeur::Rien, Configuration::default());
        let mut moteur = Moteur::new(Pouvoir::Entier).unwrap();
        moteur
            .charger_texte("kinesis.lua", LIVREE, &mut livree)
            .unwrap();
        let Livree(table, configuration) = livree;
        assert_eq!(configuration.reglages, Reglages::default());
        assert!(configuration.sans_effet.is_empty());
        assert_eq!(configuration.raccourcis.len(), 12 + 18 + 1 + 8 + 3);
        let origine = serde_json::to_value(&configuration.reglages).unwrap();
        for (groupe, contenu) in origine.as_object().unwrap() {
            for (nom, valeur) in contenu.as_object().unwrap() {
                let dite = table.champ(groupe).and_then(|g| g.champ(nom));
                assert!(dite.is_some() || valeur.is_null(), "{groupe}.{nom} manque");
            }
        }
    }
}
