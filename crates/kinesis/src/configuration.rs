//! The Lua configuration of Kinesis: what it declares, and its reloading.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CStr, OsStr, OsString};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;
use kinesis_config::{
    Appel, Controle, Erreur, Hote, Moteur, Pouvoir, Procedure, RAPPEL, Valeur, at_rest, options,
};
use kinesis_ipc::{Declaration, Espece, Programme};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use smithay::reexports::calloop::channel::{self, Event};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction, RegistrationToken};
use tracing::{info, warn};

use crate::declarations::{self, RESERVE, Traduction};
use crate::etat::Kinesis;
use crate::gestes::Geste;
use crate::hl::{self, Action, Refus, RegleAppareil};
use crate::procedures;
use crate::raccourcis::{self, Declencheur, Modificateurs, Options, Raccourci};
use crate::reglages::{Courbe, Feuille, Reglages};
use crate::regles::{self, Attentes, Regles};

/// Environment variable that names a configuration file, read in the place of
/// the database: for the tests, and for a login screen.
pub const VARIABLE: &str = "KINESIS_CONFIG";

/// The domain of the Lua of the compositor in the database.
pub const DOMAINE: &str = "kinesis";

/// The delivered configuration, when the user has none.
const LIVREE: &str = include_str!("../../../kinesis.lua");

/// The configuration file we name; none, the database holds everything.
pub fn config_file() -> Option<PathBuf> {
    std::env::var_os(VARIABLE).map(PathBuf::from)
}

/// The database: the one of the user, or beside the file we name.
pub fn database_file() -> Option<PathBuf> {
    if let Some(fichier) = config_file() {
        return Some(fichier.parent().unwrap_or(&fichier).join("kinesis.db"));
    }
    let dossier = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))?;
    Some(dossier.join("kinesis/kinesis.db"))
}

/// The file Kinesis used to read, if it is still there.
pub fn file_of_before() -> Option<PathBuf> {
    let fichier = database_file()?.with_file_name("kinesis.lua");
    (config_file().is_none() && fichier.exists()).then_some(fichier)
}

/// The configuration that applies when the user has none.
pub fn delivered() -> Programme {
    Programme {
        dossier: "/".into(),
        entree: "kinesis.lua".into(),
        sources: BTreeMap::from([("kinesis.lua".into(), LIVREE.into())]),
    }
}

/// Everything a configuration declared.
#[derive(Default)]
pub struct Configuration {
    pub reglages: Reglages,
    /// What `hl.config` laid down, even what has no effect yet.
    pub poses: BTreeMap<String, Valeur>,
    pub regles: Regles,
    pub raccourcis: Vec<Raccourci>,
    /// What `hl.device` laid down, device by device; the others read the
    /// global settings.
    pub appareils: Vec<RegleAppareil>,
    /// What `hl.monitor` laid down, output by output (AFF-2). The ones that
    /// name an output of the session decide it; the others wait, and
    /// `hyprctl monitors` says what was asked of them.
    pub moniteurs: Vec<hl::RegleMoniteur>,
    /// The sub-modes, and the one we go to after a shortcut.
    pub sous_modes: HashMap<String, Option<String>>,
    /// The variables of the launched programs.
    pub environnement: BTreeMap<String, String>,
    /// What the fingers do on the touchpad (QUO-4).
    pub gestes: Vec<Geste>,
    pub ecoutes: Vec<Ecoute>,
    pub minuteries: Vec<Minuterie>,
    /// What was understood but has no effect yet: the ticket, what, where.
    pub sans_effet: BTreeMap<(&'static str, String), Vec<String>>,
    /// To do as soon as the configuration is in place.
    pub a_faire: Vec<Action>,
    /// What Hyprland would refuse, with the file and the line.
    pub fautes: Vec<String>,
    /// What it accepts, without it meaning anything.
    pub avis: Vec<String>,
    /// It stands in for a better one: the next one replaces it, even if it
    /// has faults.
    provisoire: bool,
    controle: Controle,
    /// The sub-mode being defined.
    en_cours: String,
    /// The settings the Lua laid down, before those of the tools.
    pub socle: Reglages,
    /// What the database declares over the Lua (QUO-25), and what the Lua
    /// said underneath: none, nothing is laid over it.
    couverture: Vec<Declaration>,
    dessous: Option<Box<Dessous>>,
}

/// What the declarations of the database can change, as the Lua left it.
struct Dessous {
    regles: Regles,
    raccourcis: Vec<Raccourci>,
    appareils: Vec<RegleAppareil>,
    moniteurs: Vec<hl::RegleMoniteur>,
    sous_modes: HashMap<String, Option<String>>,
    environnement: BTreeMap<String, String>,
    gestes: Vec<Geste>,
}

type Touches = (Modificateurs, Vec<Declencheur>);

/// What a table holds, in order, as long as the indexes follow one another:
/// `points = { {0, 0}, {1, 1} }`.
fn liste(valeur: &Valeur) -> Vec<&Valeur> {
    let Valeur::Table(paires) = valeur else {
        return Vec::new();
    };
    (1..)
        .map_while(|rang| {
            let rang = Valeur::Entier(rang);
            paires.iter().find(|(cle, _)| *cle == rang).map(|(_, v)| v)
        })
        .collect()
}

fn as_string(valeur: &Valeur) -> Option<String> {
    match valeur {
        Valeur::Texte(texte) => Some(texte.clone()),
        Valeur::Entier(entier) => Some(entier.to_string()),
        Valeur::Nombre(nombre) => Some(nombre.to_string()),
        _ => None,
    }
}

/// Does this call change something the database can declare over the Lua?
fn lays_down(nom: &str) -> bool {
    let nom = nom.split(':').next().unwrap_or_default();
    matches!(
        nom,
        "hl.bind"
            | "hl.unbind"
            | "hl.define_submap"
            | "hl.monitor"
            | "hl.device"
            | "hl.gesture"
            | "hl.env"
            | "hl.window_rule"
            | "hl.layer_rule"
            | "hl.workspace_rule"
    )
}

/// What a refused call gives back: `false` tells the prelude to give back no
/// object.
fn refusal(appel: &Appel, objet: bool) -> Valeur {
    if objet || appel.nom.contains(".get_") || appel.nom.contains(".is_") {
        Valeur::Rien
    } else {
        false.into()
    }
}

/// A function to call when something happens.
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

/// Beyond this, a function of the configuration makes an image lost.
const LENTEUR: Duration = Duration::from_millis(8);

/// The events Kinesis already announces.
pub const EVENEMENTS: &[&str] = &[
    "hyprland.start",
    "hyprland.shutdown",
    "config.reloaded",
    "keybinds.submap",
];

impl Configuration {
    /// What calls this function, as the user knows it. None: a gesture, or a
    /// timer that has already left.
    fn trigger_of(&self, fonction: u64) -> Option<String> {
        let raccourci = self.raccourcis.iter().find(
            |raccourci| matches!(raccourci.action, Action::Fonction(sienne) if sienne == fonction),
        );
        if let Some(raccourci) = raccourci {
            let description = raccourci.description.as_ref();
            let description = description.map_or(String::new(), |dit| format!(" ({dit})"));
            return Some(format!("raccourci {}{description}", raccourci.ecrit));
        }
        if let Some(ecoute) = self.ecoutes.iter().find(|e| e.fonction == fonction) {
            return Some(format!("événement {}", ecoute.evenement));
        }
        let minuterie = self.minuteries.iter().find(|m| m.fonction == fonction)?;
        let delai = minuterie.delai.as_millis();
        Some(if minuterie.repete {
            format!("minuterie, toutes les {delai} ms")
        } else {
            format!("minuterie, après {delai} ms")
        })
    }

    /// Records what a call says, and answers it. Like in Hyprland, a fault is
    /// noted and the rest is read; only Lua can stop everything.
    pub fn declare(&mut self, appel: &Appel) -> Result<Valeur, String> {
        if self.dessous.is_none() || !lays_down(&appel.nom) {
            return self.declare_here(appel);
        }
        // The Lua speaks under the database, even once started.
        let couverture = self.uncover();
        let reponse = self.declare_here(appel);
        self.cover(&couverture);
        reponse
    }

    /// Lays these declarations over the Lua, in the place of those of before.
    pub fn cover(&mut self, declarations: &[Declaration]) {
        self.uncover();
        if declarations.is_empty() {
            return;
        }
        self.dessous = Some(Box::new(Dessous {
            regles: self.regles.clone(),
            raccourcis: self.raccourcis.clone(),
            appareils: self.appareils.clone(),
            moniteurs: self.moniteurs.clone(),
            sous_modes: self.sous_modes.clone(),
            environnement: self.environnement.clone(),
            gestes: self.gestes.clone(),
        }));
        self.couverture = declarations.to_vec();
        let en_cours = std::mem::take(&mut self.en_cours);
        // What is worth saying of them was said when they came in.
        let avis = std::mem::take(&mut self.avis);
        let sans_effet = std::mem::take(&mut self.sans_effet);
        for declaration in declarations {
            // Those two wait to be played: at the start, or when called.
            if matches!(declaration.espece, Espece::Exec | Espece::Procedure) {
                continue;
            }
            let posee = declarations::translate(declaration).and_then(|traduction| {
                self.lay(&traduction).map_err(|refus| match refus {
                    Refus::Faute(message) => message,
                    Refus::PlusTard(ticket) => format!("pas encore pris en charge ({ticket})"),
                })
            });
            if let Err(erreur) = posee {
                let (espece, nom) = (declaration.espece.name(), &declaration.nom);
                warn!("la base déclare {espece} « {nom} », laissé de côté : {erreur}");
            }
        }
        self.avis = avis;
        self.sans_effet = sans_effet;
        self.en_cours = en_cours;
        self.regles.changees = true;
    }

    /// Takes them off, and gives them back.
    fn uncover(&mut self) -> Vec<Declaration> {
        if let Some(dessous) = self.dessous.take() {
            let Dessous {
                regles,
                raccourcis,
                appareils,
                moniteurs,
                sous_modes,
                environnement,
                gestes,
            } = *dessous;
            self.regles = regles;
            self.regles.changees = true;
            self.raccourcis = raccourcis;
            self.appareils = appareils;
            self.moniteurs = moniteurs;
            self.sous_modes = sous_modes;
            self.environnement = environnement;
            self.gestes = gestes;
        }
        std::mem::take(&mut self.couverture)
    }

    /// Does the Lua say something of this too? Then the database hides it.
    pub fn also_says(&self, declaration: &Declaration) -> bool {
        let nom = &declaration.nom;
        match declaration.espece {
            Espece::Bind => {
                let touches = declarations::translate(declaration).ok();
                let touches = touches.and_then(|traduction| traduction.touches);
                touches.is_some_and(|(touches, sous_mode)| {
                    let Ok((modificateurs, declencheurs)) = raccourcis::parse(&touches) else {
                        return false;
                    };
                    self.raccourcis.iter().any(|r| {
                        r.sous_mode == sous_mode
                            && (r.modificateurs, &r.touches) == (modificateurs, &declencheurs)
                    })
                })
            }
            Espece::Monitor => self.moniteurs.iter().any(|regle| regle.nom == *nom),
            Espece::Device => self.appareils.iter().any(|regle| regle.nom == *nom),
            Espece::Env => self.environnement.contains_key(nom),
            _ => false,
        }
    }

    /// Lays one of them. A shortcut takes the place of those the Lua put on
    /// the same keys; without an action, it only takes them away.
    pub fn lay(&mut self, traduction: &Traduction) -> hl::Lu<()> {
        if let Some((touches, sous_mode)) = &traduction.touches {
            sous_mode.clone_into(&mut self.en_cours);
            let lues = self.read_keys(touches);
            self.en_cours.clear();
            let (modificateurs, declencheurs) = lues.map_err(Refus::Faute)?;
            self.raccourcis.retain(|r| {
                r.numero >= RESERVE
                    || r.sous_mode != *sous_mode
                    || (r.modificateurs, &r.touches) != (modificateurs, &declencheurs)
            });
            if !sous_mode.is_empty() {
                self.sous_modes.entry(sous_mode.clone()).or_insert(None);
            }
        }
        let Some(appel) = &traduction.pose else {
            return Ok(());
        };
        if let Some((_, sous_mode)) = &traduction.touches {
            sous_mode.clone_into(&mut self.en_cours);
        }
        let pose = self.translate(&kinesis_config::normalize(appel));
        self.en_cours.clear();
        pose.map(|_| ())
    }

    /// Does Kinesis know how to do this action?
    pub fn try_action(&mut self, appel: &Appel) -> hl::Lu<()> {
        self.translate(&kinesis_config::normalize(appel))
            .map(|_| ())
    }

    /// What the database declares for the start of the session.
    pub fn launches(&self) -> Vec<Declaration> {
        let exec = |une: &&Declaration| une.espece == Espece::Exec;
        self.couverture.iter().filter(exec).cloned().collect()
    }

    /// The procedures the database declares, for the engine.
    pub fn procedures(&self) -> Vec<Procedure> {
        procedures::for_engine(&self.couverture)
    }

    fn declare_here(&mut self, appel: &Appel) -> Result<Valeur, String> {
        if appel.nom == "faute" {
            let message = appel.arguments.first().and_then(Valeur::as_text);
            self.record_fault(appel, message.unwrap_or_default());
            return Ok(Valeur::Rien);
        }
        if let Err(faute) = self.controle.check(appel) {
            if faute.arret {
                return Err(format!("{} : {}", appel.nom, faute.messages.join(", ")));
            }
            for message in &faute.messages {
                self.record_fault(appel, &format!("{} : {message}", appel.nom));
            }
            // The right settings of a `hl.config` take effect.
            if appel.nom != "hl.config" {
                return Ok(refusal(appel, faute.objet));
            }
        }
        let appel = &kinesis_config::normalize(appel);
        if appel.nom == "hl.bind"
            && let Err(message) = self.parse_keys(appel)
        {
            self.record_fault(appel, &format!("hl.bind : {message}"));
            return Ok(refusal(appel, false));
        }
        match self.translate(appel) {
            Ok(valeur) => Ok(valeur),
            Err(Refus::Faute(message)) if appel.nom.starts_with("kinesis.") => Err(message),
            Err(Refus::Faute(message)) => {
                self.record_notice(appel, &message);
                Ok(Valeur::Rien)
            }
            Err(Refus::PlusTard(ticket)) => {
                self.defer(ticket, appel, appel.nom.clone());
                Ok(at_rest(&appel.nom))
            }
        }
    }

    fn record_fault(&mut self, appel: &Appel, message: &str) {
        let (fichier, ligne) = (appel.fichier.display(), appel.ligne);
        self.fautes.push(format!("{fichier}:{ligne}: {message}"));
    }

    fn record_notice(&mut self, appel: &Appel, message: &str) {
        let (fichier, ligne, nom) = (appel.fichier.display(), appel.ligne, &appel.nom);
        self.avis
            .push(format!("{fichier}:{ligne}: {nom} : {message}"));
    }

    /// The rule of this output (AFF-2): the one that names it, else the one
    /// that names none — Hyprland's fallback, which any screen without a
    /// rule of its own reads.
    pub fn regle_moniteur(&self, nom: &str) -> Option<&hl::RegleMoniteur> {
        self.moniteurs
            .iter()
            .find(|regle| regle.nom == nom)
            .or_else(|| self.moniteurs.iter().find(|regle| regle.nom.is_empty()))
    }

    /// The keys of a `hl.bind`.
    fn parse_keys(&self, appel: &Appel) -> Result<Touches, String> {
        let ecrit = appel.arguments.first().and_then(as_string);
        self.read_keys(&ecrit.unwrap_or_default())
    }

    fn read_keys(&self, ecrit: &str) -> Result<Touches, String> {
        let (modificateurs, declencheurs) = raccourcis::parse(ecrit)?;
        if declencheurs[0] == Declencheur::Toutes
            && modificateurs == Modificateurs::default()
            && self.en_cours.is_empty()
        {
            return Err("catchall ne sert que dans un sous-mode".into());
        }
        Ok((modificateurs, declencheurs))
    }

    fn defer(&mut self, ticket: &'static str, appel: &Appel, quoi: String) {
        let lieu = format!("{}:{}", appel.fichier.display(), appel.ligne);
        self.sans_effet
            .entry((ticket, quoi))
            .or_default()
            .push(lieu);
    }

    fn defer_all(&mut self, appel: &Appel, attentes: Attentes) {
        for (ticket, quoi) in attentes {
            self.defer(ticket, appel, format!("{} : {quoi}", appel.nom));
        }
    }

    fn translate(&mut self, appel: &Appel) -> hl::Lu<Valeur> {
        let rien = Valeur::Rien;
        let argument = |rang: usize| appel.arguments.get(rang).unwrap_or(&rien);
        let texte = |rang: usize| {
            as_string(argument(rang)).ok_or_else(|| {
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
            return self.call_method(objet, methode, appel);
        }
        match appel.nom.as_str() {
            "kinesis.config" => {
                self.reglages.apply(argument(0)).map_err(Refus::Faute)?;
            }
            "hl.config" => self.apply_hl_config(appel)?,
            "kinesis.get_config" => return self.reglages.read(&texte(0)?).map_err(Refus::Faute),
            // Before the session, there is no window yet.
            "kinesis.get_islands" => return Ok(Valeur::list([])),
            "hl.get_config" => {
                return Ok(self.value_of(&texte(0)?).unwrap_or(Valeur::Rien));
            }
            "hl.bind" => self.bind(appel, &texte(0)?, argument(1), argument(2))?,
            "hl.unbind" => {
                let ecrit = texte(0)?;
                // A shortcut we do not understand could not be laid down.
                if let Ok(touches) = raccourcis::parse(&ecrit) {
                    let siennes = |r: &Raccourci| raccourcis::parse(&r.ecrit).ok();
                    let garde = |r: &Raccourci| siennes(r).as_ref() != Some(&touches);
                    self.raccourcis.retain(garde);
                }
            }
            "hl.define_submap" => {
                let retour = argument(1).as_text().map(|retour| match retour {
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
                    regles @ Valeur::Table(_) => regles::effects_from(regles, &mut attentes)?,
                    _ => Vec::new(),
                };
                self.defer_all(appel, attentes);
                self.a_faire.push(Action::Lancer(texte(0)?, regles));
            }
            "hl.dispatch" => self
                .a_faire
                .push(Action::from_value(appel.arguments.first())?),
            "hl.on" => {
                let evenement = texte(0)?;
                let fonction = fonction(1)?;
                if !EVENEMENTS.contains(&evenement.as_str()) {
                    self.defer("IPC-2", appel, format!("hl.on {evenement}"));
                }
                self.ecoutes.push(Ecoute {
                    numero: appel.numero,
                    evenement,
                    fonction,
                });
            }
            "hl.timer" => {
                let fonction = fonction(0)?;
                let delai = match argument(1).field("timeout") {
                    Some(Valeur::Entier(delai)) => u64::try_from(*delai).ok(),
                    Some(Valeur::Nombre(delai)) => Some(*delai as u64),
                    _ => None,
                };
                let repete = match argument(1).field("type").map(Valeur::as_text) {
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
                let attentes = self.regles.add(appel.numero, argument(0))?;
                self.defer_all(appel, attentes);
            }
            "hl.device" => {
                let mut regle = hl::device_for(appel)?;
                for champ in &regle.sans_effet {
                    self.record_notice(
                        appel,
                        &format!("hl.device {champ} : sans effet sur ce périphérique"),
                    );
                }
                regle.sans_effet.clear();
                // The rule of this device replaces the one of before.
                self.appareils.retain(|ancienne| ancienne.nom != regle.nom);
                self.appareils.push(regle);
            }
            "hl.monitor" => {
                let mut regle = hl::monitor_for(appel)?;
                for champ in &regle.sans_effet {
                    self.record_notice(appel, &format!("hl.monitor {champ} : sans effet"));
                }
                regle.sans_effet.clear();
                // The rule of this output replaces the one of before, the way
                // Hyprland keeps one rule per name (AFF-2).
                self.moniteurs.retain(|ancienne| ancienne.nom != regle.nom);
                self.moniteurs.push(regle);
            }
            "hl.gesture" => {
                let (geste, retirer) = Geste::parse(argument(0))?;
                self.gestes.retain(|autre| !autre.is_twin(&geste));
                if !retirer {
                    self.gestes.push(geste);
                }
            }
            "hl.workspace_rule" => {
                let attentes = self.regles.add_screen(appel.numero, argument(0))?;
                self.defer_all(appel, attentes);
            }
            "hl.curve" => self.curve(appel)?,
            "hl.animation" => self.animation(appel)?,
            "hl.layer_rule" => {
                let attentes = self.regles.add_layer(appel.numero, argument(0))?;
                self.defer_all(appel, attentes);
            }
            "hl.version" => return Ok(at_rest("hl.version")),
            // Out of a desktop, there is nothing to describe.
            "hl.get_layers" => return Err(Refus::PlusTard("PRO-1")),
            nom if nom.starts_with("hl.get_") => return Ok(at_rest(nom)),
            "print" => info!("{} : {:?}", appel.fichier.display(), appel.arguments),
            // An action does nothing until we launch it.
            nom if nom.contains(".dsp.") => {
                let mut attentes = Attentes::new();
                Action::parse_and_expect(appel, &mut attentes)?;
                self.defer_all(appel, attentes);
            }
            nom => return Err(Refus::PlusTard(hl::call_ticket(nom))),
        }
        Ok(Valeur::Rien)
    }

    /// `hl.config`: each key apart, since not all have an effect.
    fn apply_hl_config(&mut self, appel: &Appel) -> hl::Lu<()> {
        let table = appel.arguments.first().unwrap_or(&Valeur::Rien);
        for (cle, valeur) in kinesis_config::flat_keys(table) {
            // Refused, it is already among the faults.
            let Ok(valeur) = kinesis_config::read_setting(&cle, valeur) else {
                continue;
            };
            self.poses.insert(cle.clone(), valeur.clone());
            // A value Kinesis does not take does not prevent the others.
            let pose = hl::setting_for(&cle, &valeur).and_then(|regle| {
                let regle = regle.map(|(reglage, valeur)| (reglage.to_owned(), valeur));
                let pose = self.reglages.set(regle.into_iter().collect());
                pose.map_err(Refus::Faute)
            });
            match pose {
                Ok(()) => {}
                Err(Refus::PlusTard(ticket)) => self.defer(ticket, appel, cle),
                Err(Refus::Faute(message)) => self.record_notice(appel, &message),
            }
        }
        Ok(())
    }

    /// `hl.curve("nom", { type = "bezier", points = ... })`: a curve, held
    /// for the animations that name it. The shapes were checked already, the
    /// way `kinesis check` does it.
    fn curve(&mut self, appel: &Appel) -> hl::Lu<()> {
        let nom = appel
            .arguments
            .first()
            .and_then(Valeur::as_text)
            .unwrap_or_default()
            .to_owned();
        let table = appel.arguments.get(1).unwrap_or(&Valeur::Rien);
        let nombre =
            |table: &Valeur, champ: &str| hl::number(table.field(champ)).unwrap_or_default();
        let courbe = match table.field("type").and_then(Valeur::as_text) {
            Some("spring") => Courbe::Ressort {
                raideur: nombre(table, "stiffness") as f32,
                frein: nombre(
                    table,
                    if table.field("damping").is_some() {
                        "damping"
                    } else {
                        "dampening"
                    },
                ) as f32,
                masse: nombre(table, "mass") as f32,
            },
            _ => {
                // Les points d'un tableau Lua: des tables à clés numériques
                // ({ 0.1, 0.3 }), pas des champs nommés.
                let points = table.field("points").unwrap_or(&Valeur::Rien);
                let coordonnee = |point: &Valeur, rang: i64| {
                    let Valeur::Table(paires) = point else {
                        return 0.0;
                    };
                    paires
                        .iter()
                        .find(|(cle, _)| *cle == Valeur::Entier(rang))
                        .and_then(|(_, valeur)| hl::number(Some(valeur)))
                        .unwrap_or_default()
                };
                let point = |rang: i64| {
                    liste(points)
                        .get(rang.saturating_sub(1) as usize)
                        .map(|point| (coordonnee(point, 1), coordonnee(point, 2)))
                        .unwrap_or_default()
                };
                Courbe::Bezier([point(1), point(2)])
            }
        };
        self.reglages.animations.courbes.insert(nom, courbe);
        Ok(())
    }

    /// `hl.animation({ leaf = "windowsIn", enabled = true, speed = 5,
    /// bezier = "nom" })`: one leaf of the animation tree. What the leaf
    /// says is kept; what it leaves out stays `None`, and the parent will be
    /// asked (REN-1).
    fn animation(&mut self, appel: &Appel) -> hl::Lu<()> {
        let table = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let feuille = table
            .field("leaf")
            .and_then(Valeur::as_text)
            .unwrap_or_default()
            .to_owned();
        let texte = |champ: &str| {
            table
                .field(champ)
                .and_then(Valeur::as_text)
                .map(str::to_owned)
        };
        self.reglages.animations.feuilles.insert(
            feuille,
            Feuille {
                actif: match table.field("enabled") {
                    Some(Valeur::Logique(oui)) => Some(*oui),
                    _ => None,
                },
                vitesse: hl::number(table.field("speed")).map(|nombre| nombre as f32),
                courbe: match table.field("bezier").or_else(|| table.field("spring")) {
                    Some(Valeur::Texte(nom)) => Some(nom.clone()),
                    _ => None,
                },
                style: texte("style"),
            },
        );
        Ok(())
    }

    fn bind(
        &mut self,
        appel: &Appel,
        ecrit: &str,
        action: &Valeur,
        options: &Valeur,
    ) -> hl::Lu<()> {
        let (modificateurs, declencheurs) = self.parse_keys(appel).map_err(Refus::Faute)?;
        if declencheurs.contains(&Declencheur::Jamais) {
            self.defer("ENT-1", appel, "hl.bind : interrupteur".into());
        }
        let declencheur = declencheurs.last().copied();
        let declencheur = declencheur.unwrap_or(Declencheur::Jamais);
        let geste = match action {
            Valeur::Appel(appel) => {
                let nom = appel.nom.rsplit('.').next().unwrap_or_default();
                format!("HL.Dispatcher({nom})")
            }
            Valeur::Fonction(numero) => format!("function: 0x{numero:x}"),
            _ => String::new(),
        };
        let marques = raccourcis::flags(options, declencheur);
        let description = options.field("description").and_then(as_string);
        let action = match Action::from_value(Some(action)) {
            Ok(action) => action,
            // The action itself already said what is missing. The shortcut
            // stays taken: its key must not reach the client.
            Err(_) => Action::Rien,
        };
        let (options, a_venir) = Options::parse(options);
        for option in a_venir {
            self.defer("ENT-1", appel, format!("hl.bind : {option}"));
        }
        self.raccourcis.push(Raccourci {
            numero: appel.numero,
            ecrit: ecrit.to_owned(),
            modificateurs,
            touches: declencheurs,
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

    /// What a key of Hyprland is worth, written with « . » or « : ». Nothing:
    /// it does not exist.
    pub fn value_of(&self, cle: &str) -> Option<Valeur> {
        let cle = cle.replace(':', ".");
        let origine = options::default_value(&cle)?;
        let posee = self.poses.get(&cle);
        let rendue = |valeur: &Valeur| options::returned_value(&cle, valeur);
        let Some(reglage) = hl::setting_key(&cle) else {
            return Some(posee.map_or(origine, rendue));
        };
        // `kinesis.config` may have changed it since.
        let actuelle = self.reglages.read(reglage).unwrap_or(Valeur::Rien);
        let tient = |posee: &&Valeur| match hl::setting_for(&cle, posee) {
            Ok(Some((_, json))) => Valeur::from(json) == actuelle,
            _ => true,
        };
        Some(match posee.filter(tient) {
            Some(posee) => rendue(posee),
            // Empty, XKB chooses: it is the original value. Nothing either
            // (an option left absent, like the inactive shadow color): the
            // original value again, the one Hyprland answers with.
            None if actuelle.as_text() == Some("") || actuelle == Valeur::Rien => origine,
            None => rendue(&hl::reverse_setting(&cle, &actuelle)),
        })
    }

    /// Did `hl.config` lay this key down?
    pub fn is_set(&self, cle: &str) -> bool {
        self.poses.contains_key(&cle.replace(':', "."))
    }

    /// A method of what `hl.bind`, `hl.on` or `hl.timer` returned.
    fn call_method(&mut self, objet: &str, methode: &str, appel: &Appel) -> hl::Lu<Valeur> {
        let vise = appel.sur.unwrap_or(0);
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let voulu = premier != &Valeur::Logique(false);
        let raccourci = self.raccourcis.iter_mut().find(|r| r.numero == vise);
        let minuterie = self.minuteries.iter_mut().find(|m| m.numero == vise);
        match (objet, methode) {
            ("hl.window_rule" | "hl.workspace_rule" | "hl.layer_rule", "set_enabled") => {
                self.regles.set_enabled(vise, voulu);
            }
            ("hl.window_rule" | "hl.workspace_rule" | "hl.layer_rule", "is_enabled") => {
                return Ok(self.regles.enabled(vise).into());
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
            _ => return Err(Refus::PlusTard(hl::call_ticket(objet))),
        }
        Ok(Valeur::Rien)
    }
}

/// The host during a loading: it applies nothing before the end. A fault thus
/// leaves the old configuration in place.
struct Chargement<Q> {
    /// Answers on the present state of the desktop.
    interroger: Q,
    configuration: Configuration,
}

impl<Q: FnMut(&Appel) -> Option<Valeur>> Hote for Chargement<Q> {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        match (self.interroger)(appel) {
            Some(reponse) => Ok(reponse),
            None => self.configuration.declare(appel),
        }
    }
}

/// A configuration read, not yet in place.
struct Charge {
    rendu: Result<(Moteur, Configuration), Erreur>,
    /// The files read, even if one of them is faulty.
    lus: Vec<PathBuf>,
    depart: Instant,
}

impl Charge {
    fn run(
        procedures: &[Procedure],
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
            // A faulty one is told once in place, and does not stop the rest.
            moteur.lay_procedures(procedures);
            let bien = lire(&mut moteur, &mut hote);
            lus = moteur.loaded_files();
            bien.map(|()| moteur)
        });
        Self {
            rendu: rendu.map(|moteur| (moteur, hote.configuration)),
            lus,
            depart,
        }
    }
}

impl Charge {
    /// What it says wrong, if it says anything wrong.
    fn faults(&self) -> Option<String> {
        match &self.rendu {
            Ok((_, configuration)) if configuration.fautes.is_empty() => None,
            Ok((_, configuration)) => Some(configuration.fautes.join("\n")),
            Err(erreur) => Some(erreur.to_string()),
        }
    }
}

/// What remains to be done once a configuration is in place, or refused.
pub type Ensuite = Box<dyn FnOnce(&mut Kinesis, Result<(), String>)>;

/// What `kinesis check` found.
#[derive(Default)]
pub struct Verdict {
    /// What Hyprland would refuse at loading.
    pub fautes: Vec<String>,
    /// What means nothing, and what failed in the functions, played out of
    /// any session.
    pub a_voir: Vec<String>,
    pub appels: usize,
    pub configuration: Configuration,
    /// The files it read.
    pub lus: Vec<PathBuf>,
    fonctions: Vec<u64>,
}

impl Hote for Verdict {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        for argument in &appel.arguments {
            argument.collect_functions(&mut self.fonctions);
        }
        self.appels += 1;
        self.configuration.declare(appel)
    }
}

/// Plays a configuration and its functions, without touching anything on the
/// machine.
pub fn check_config(fichier: &Path, declarees: &[Declaration]) -> Result<Verdict> {
    judge(declarees, |moteur, hote| moteur.run_file(fichier, hote))
}

/// The same, for a configuration of the database: what its functions would
/// call is told too, played or not.
pub fn check_programme(programme: &Programme, declarees: &[Declaration]) -> Result<Verdict> {
    let mut verdict = judge(declarees, |moteur, hote| {
        run_programme(moteur, programme, hote)
    })?;
    // Met while playing it, it stopped everything there.
    if verdict.fautes.is_empty() {
        verdict.fautes = procedures::missing_in(programme, declarees);
    }
    Ok(verdict)
}

fn run_programme(
    moteur: &mut Moteur,
    programme: &Programme,
    hote: &mut dyn Hote,
) -> Result<(), Erreur> {
    let Programme {
        dossier,
        entree,
        sources,
    } = programme;
    moteur.run_sources(dossier, entree, sources, hote)
}

fn judge(
    declarees: &[Declaration],
    lire: impl FnOnce(&mut Moteur, &mut dyn Hote) -> Result<(), Erreur>,
) -> Result<Verdict> {
    let mut moteur = Moteur::new(Pouvoir::Aucun)?;
    moteur.lay_procedures(&procedures::for_engine(declarees));
    let mut verdict = Verdict::default();
    match lire(&mut moteur, &mut verdict) {
        Err(erreur @ Erreur::Fichier(..)) => return Err(erreur.into()),
        Err(erreur) => verdict.configuration.fautes.push(erreur.to_string()),
        Ok(()) => {}
    }
    verdict.fautes = std::mem::take(&mut verdict.configuration.fautes);
    verdict.a_voir = std::mem::take(&mut verdict.configuration.avis);
    // They sometimes give others, which we do not play.
    for fonction in std::mem::take(&mut verdict.fonctions) {
        if let Err(erreur) = moteur.replay(fonction, &[], &mut verdict) {
            verdict.a_voir.push(erreur.to_string());
        }
    }
    verdict.a_voir.append(&mut verdict.configuration.fautes);
    verdict.a_voir.append(&mut verdict.configuration.avis);
    verdict.lus = moteur.loaded_files();
    Ok(verdict)
}

/// What we show of these faults: the first, and how many others.
fn summarize_faults(fautes: &[String]) -> Option<String> {
    let premiere = fautes.first()?;
    Some(match fautes.len() - 1 {
        0 => premiere.clone(),
        autres => format!("{premiere} (et {autres} de plus : kinesis check)"),
    })
}

/// What the banner says of a function that failed, one thing per line.
fn describe_failure(lieu: Option<String>, declencheur: Option<String>, erreur: &Erreur) -> String {
    let cause = match erreur {
        Erreur::Interrompue(coupee) => {
            let coupee = match coupee.trim_end_matches([':', ' ']) {
                "" => String::new(),
                coupee => format!(" (arrêtée à {coupee})"),
            };
            let borne = RAPPEL.as_millis();
            format!("trop longue, plus de {borne} ms, ou trop de mémoire{coupee}")
        }
        autre => autre.to_string(),
    };
    [
        ("Fichier", lieu),
        ("Déclenchée par", declencheur),
        ("Cause", Some(cause)),
    ]
    .into_iter()
    .filter_map(|(quoi, dit)| Some(format!("{quoi} : {}", dit?)))
    .collect::<Vec<_>>()
    .join("\n")
}

/// What the thread reading a configuration says.
enum Nouvelle {
    /// It asks for the state of the desktop, and waits for the answer.
    Question(Appel, mpsc::Sender<Option<Valeur>>),
    Finie(Box<Charge>),
}

/// What an evaluated text gave.
#[derive(Default)]
pub struct Evaluation {
    /// Its value, if it has one.
    pub valeur: Option<String>,
    pub fautes: Vec<String>,
    /// What did nothing, and why.
    pub avis: Vec<String>,
    pub imprime: Vec<String>,
}

/// The host of a Lua played after loading: everything takes effect at once.
struct Vivant<'a> {
    kinesis: &'a mut Kinesis,
    /// For an evaluated text, whoever sent it learns what it gave. For a
    /// function of the configuration, the screen and the journal tell it.
    evaluation: Option<&'a mut Evaluation>,
}

impl Hote for Vivant<'_> {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        if let Some(reponse) = self.kinesis.answer(appel) {
            return Ok(reponse);
        }
        if appel.nom == "print"
            && let Some(evaluation) = &mut self.evaluation
        {
            let ligne = appel.arguments.first().and_then(as_string);
            evaluation.imprime.push(ligne.unwrap_or_default());
            return Ok(Valeur::Rien);
        }
        let configuration = &mut self.kinesis.configuration;
        let avant = configuration.reglages.clone();
        // A callback played every second does not lengthen this list without
        // end.
        let deja = std::mem::take(&mut configuration.sans_effet);
        let reponse = configuration.declare(appel);
        let sans_effet = std::mem::replace(&mut configuration.sans_effet, deja);
        let mut avis = std::mem::take(&mut configuration.avis);
        let fautes = std::mem::take(&mut configuration.fautes);
        for (ticket, quoi) in sans_effet.into_keys() {
            let texte = format!("{quoi} : sans effet pour l'instant ({ticket})");
            // A setting is kept, and read again: Hyprland would say "ok".
            if quoi.contains(".dsp.") {
                avis.push(texte);
            } else {
                info!("{texte}");
            }
        }
        avis.extend(self.kinesis.sync_configuration(&avant));
        crate::base::persist(self.kinesis, &avant);
        if let Some(evaluation) = &mut self.evaluation {
            evaluation.fautes.extend(fautes);
            evaluation.avis.extend(avis);
            return reponse;
        }
        for avis in avis {
            warn!("{avis}");
        }
        if !fautes.is_empty() {
            self.kinesis
                .announce_failed_function(summarize_faults(&fautes));
        }
        reponse
    }
}

/// What changes in a directory when an editor saves: a finished write, or a
/// new file put in the place of the old one.
const CHANGEMENTS: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::ONLYDIR);

/// Warns when a file of the configuration changes. We watch the directories:
/// an editor often replaces the file instead of writing it.
pub struct Guet {
    inotify: OwnedFd,
    fichier: PathBuf,
    /// The expected names, for each watched directory.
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

    /// Watches these files, and where their links lead.
    fn watch_files(&mut self, fichiers: &[PathBuf]) {
        let vrais = fichiers.iter().filter_map(|f| f.canonicalize().ok());
        let tous: Vec<_> = fichiers.iter().cloned().chain(vrais).collect();
        self.noms.clear();
        for fichier in &tous {
            let (Some(dossier), Some(nom)) = (fichier.parent(), fichier.file_name()) else {
                continue;
            };
            // Already watched, a directory keeps its number. Absent, there is
            // nothing to watch.
            if let Ok(numero) = inotify::add_watch(&self.inotify, dossier, CHANGEMENTS) {
                self.noms.entry(numero).or_default().insert(nom.to_owned());
            }
        }
    }

    /// Empties what arrived. True if one of the files changed.
    fn has_changed(&self) -> bool {
        let mut tampon = [MaybeUninit::uninit(); 4096];
        let mut evenements = inotify::Reader::new(&self.inotify, &mut tampon);
        let mut change = false;
        while let Ok(evenement) = evenements.next() {
            // Queue full: we do not know anymore, so we read again.
            change |= evenement.events().contains(ReadFlags::QUEUE_OVERFLOW)
                || self.noms.get(&evenement.wd()).is_some_and(|noms| {
                    let nom = evenement.file_name().map(CStr::to_bytes);
                    nom.is_some_and(|nom| noms.contains(OsStr::from_bytes(nom)))
                });
        }
        change
    }
}

/// Reads the configuration, then reads it again at each change of one of its
/// files.
pub fn watch_config(boucle: &EventLoop<'static, Kinesis>, kinesis: &mut Kinesis) -> Result<()> {
    if config_file().is_none() {
        if let Some(programme) = kinesis.kept_programme() {
            let charge = Charge::run(
                &kinesis.configuration.procedures(),
                |appel| kinesis.answer(appel),
                |moteur, hote| run_programme(moteur, &programme, hote),
            );
            kinesis.apply(charge);
        } else if let Some(ancien) = file_of_before() {
            warn!(
                "{0} n'est plus lu : « kinesis lua inject {0} » le range dans kinesis.db",
                ancien.display()
            );
        }
    }
    if let Some(fichier) = config_file() {
        let mut guet = Guet::new(fichier.clone())?;
        // Before reading: a write during the reading is not lost.
        guet.watch_files(std::slice::from_ref(&fichier));
        let source = Generic::new(guet.inotify.try_clone()?, Interest::READ, Mode::Level);
        kinesis.guet = Some(guet);
        boucle
            .handle()
            .insert_source(source, move |_, _, kinesis| {
                if kinesis.guet.as_ref().is_some_and(Guet::has_changed) {
                    kinesis.reload();
                }
                Ok(PostAction::Continue)
            })
            .map_err(|erreur| erreur.error)?;
        // At start-up, we wait for it: there is nothing to show yet.
        if fichier.exists() {
            let charge = Charge::run(
                &kinesis.configuration.procedures(),
                |appel| kinesis.answer(appel),
                |moteur, hote| moteur.run_file(&fichier, hote),
            );
            kinesis.apply(charge);
        }
    }
    if kinesis.moteur.is_none() {
        // Neither configuration, nor shortcut: we take the original ones.
        let faute = kinesis.annonce.take();
        let fautes = std::mem::take(&mut kinesis.fautes);
        let charge = Charge::run(
            &kinesis.configuration.procedures(),
            |appel| kinesis.answer(appel),
            |moteur, hote| moteur.run_text("kinesis.lua", LIVREE, hote),
        );
        kinesis.apply(charge);
        kinesis.configuration.provisoire = true;
        kinesis.annonce = faute;
        kinesis.fautes = fautes;
    }
    kinesis.announce_event("hyprland.start", &[]);
    Ok(())
}

impl Kinesis {
    pub fn reload(&mut self) {
        self.reload_config();
    }

    /// Reads the configuration of the user again, if it exists.
    /// Says whether a reading started: [`Kinesis::serve_waiting`] will follow
    /// it.
    pub fn reload_config(&mut self) -> bool {
        if let Some(guet) = &self.guet {
            let fichier = guet.fichier.clone();
            return fichier.exists()
                && self.start_reading(move |moteur, hote| moteur.run_file(&fichier, hote), None);
        }
        let Some(programme) = self.kept_programme() else {
            return false;
        };
        self.start_reading(
            move |moteur, hote| run_programme(moteur, &programme, hote),
            None,
        )
    }

    /// The Lua the database keeps for the compositor.
    pub fn kept_programme(&self) -> Option<Programme> {
        match self.base.as_ref()?.injection(DOMAINE, 0) {
            Ok(injection) => injection.map(crate::programme::from_injection),
            Err(erreur) => {
                warn!("le Lua de la base est illisible : {erreur}");
                None
            }
        }
    }

    /// Puts this Lua in place, then lets `ensuite` keep it, or say what is
    /// wrong. A fault leaves everything as it was.
    pub fn try_programme(&mut self, programme: Programme, ensuite: Ensuite) {
        let partie = self.start_reading(
            move |moteur, hote| run_programme(moteur, &programme, hote),
            Some(ensuite),
        );
        if !partie && let Some(ensuite) = self.injection.take() {
            ensuite(self, Err("la lecture n'a pas pu commencer".into()));
        }
    }

    /// Another thread reads: no image waits for it, even if it spins without
    /// end.
    fn start_reading(
        &mut self,
        lire: impl FnOnce(&mut Moteur, &mut dyn Hote) -> Result<(), Erreur> + Send + 'static,
        ensuite: Option<Ensuite>,
    ) -> bool {
        // The one it cuts short will never come: whoever waits for it learns
        // it now.
        if let Some(ensuite) = self.injection.take() {
            ensuite(self, Err("une autre lecture a pris sa place".into()));
        }
        self.injection = ensuite;
        self.lecture += 1;
        let lecture = self.lecture;
        let (envoi, reception) = channel::channel();
        let source = self
            .boucle
            .insert_source(reception, move |nouvelle, (), kinesis| {
                // Re-read from the start: this one does not count anymore.
                if kinesis.lecture != lecture {
                    return;
                }
                match nouvelle {
                    Event::Msg(Nouvelle::Question(appel, reponse)) => {
                        let _ = reponse.send(kinesis.answer(&appel));
                    }
                    Event::Msg(Nouvelle::Finie(charge)) => {
                        kinesis.lecture += 1;
                        kinesis.finish_reading(*charge);
                        kinesis.serve_waiting();
                    }
                    Event::Closed => {
                        if let Some(ensuite) = kinesis.injection.take() {
                            ensuite(kinesis, Err("la lecture a échoué".into()));
                        }
                        kinesis
                            .announce_fault(Some("la lecture de la configuration a échoué".into()));
                        kinesis.serve_waiting();
                    }
                }
            });
        if let Err(erreur) = source {
            warn!("configuration non relue : {erreur}");
            return false;
        }
        let questions = envoi.clone();
        let interroger = move |appel: &Appel| {
            // The rest only depends on the configuration itself.
            let vivante = appel.nom.starts_with("hl.get_") || appel.nom == "kinesis.get_islands";
            if !vivante || appel.nom == "hl.get_config" {
                return None;
            }
            let (reponse, attente) = mpsc::channel();
            let question = Nouvelle::Question(appel.clone(), reponse);
            questions.send(question).ok()?;
            attente.recv().ok()?
        };
        let procedures = self.configuration.procedures();
        let fil = std::thread::Builder::new()
            .name("configuration".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let charge = Charge::run(&procedures, interroger, lire);
                let _ = envoi.send(Nouvelle::Finie(Box::new(charge)));
            });
        if let Err(erreur) = &fil {
            warn!("configuration non relue : {erreur}");
        }
        fil.is_ok()
    }

    fn finish_reading(&mut self, charge: Charge) {
        let ensuite = self.injection.take();
        // What is injected has no fault, or changes nothing at all.
        if let Some(fautes) = ensuite.as_ref().and_then(|_| charge.faults()) {
            if let Some(ensuite) = ensuite {
                ensuite(self, Err(fautes));
            }
            return;
        }
        let en_place = self.apply(charge);
        if let Some(ensuite) = ensuite {
            ensuite(
                self,
                if en_place {
                    Ok(())
                } else {
                    Err("la configuration n'a pas pris".into())
                },
            );
        }
        if en_place {
            // The database holds both the Lua and what the tools changed: one
            // does not come back without the other.
            if self.guet.is_none() {
                crate::base::reapply(self);
            }
            self.announce_event("config.reloaded", &[]);
        }
    }

    /// Puts a read configuration in place, if it is faultless. Says whether
    /// it is.
    fn apply(&mut self, charge: Charge) -> bool {
        if let Some(guet) = &mut self.guet {
            let mut lus = charge.lus;
            lus.push(guet.fichier.clone());
            guet.watch_files(&lus);
        }
        match charge.rendu {
            Ok((moteur, mut configuration)) => {
                self.fautes = std::mem::take(&mut configuration.fautes);
                for message in self.fautes.iter().chain(&configuration.avis) {
                    warn!("{message}");
                }
                configuration.avis.clear();
                let annonce = summarize_faults(&self.fautes);
                configuration.provisoire |= annonce.is_some();
                if annonce.is_some() && self.moteur.is_some() && !self.configuration.provisoire {
                    // The last faultless version stays.
                    self.announce_fault(annonce);
                    return false;
                }
                for ((ticket, quoi), lieux) in &configuration.sans_effet {
                    warn!(
                        "sans effet pour l'instant ({ticket}) : {quoi}, {}",
                        lieux[0]
                    );
                }
                self.stop_repeat();
                for minuterie in &self.configuration.minuteries {
                    if let Some(jeton) = minuterie.jeton {
                        self.boucle.remove(jeton);
                    }
                }
                self.announce_fault(annonce);
                configuration.socle = configuration.reglages.clone();
                // What the database declares stays over the new Lua.
                configuration.cover(&self.configuration.couverture);
                let avant = std::mem::replace(&mut self.configuration, configuration).reglages;
                self.moteur = Some(moteur);
                // They may have changed since the reading began.
                self.load_procedures();
                // The rules of before may have left.
                self.configuration.regles.changees = true;
                for avis in self.sync_configuration(&avant) {
                    warn!("{avis}");
                }
                self.redraw();
                info!("configuration appliquée en {:?}", charge.depart.elapsed());
                self.emit_event("configreloaded", "");
                true
            }
            Err(erreur) => {
                // The last valid settings stay.
                let cause = match &erreur {
                    Erreur::Fichier(_, cause) => format!(" : {cause}"),
                    _ => String::new(),
                };
                warn!("configuration ignorée : {erreur}{cause}");
                self.fautes = vec![format!("{erreur}{cause}")];
                self.announce_fault(Some(format!("{erreur}{cause}")));
                false
            }
        }
    }

    /// Makes this call of `hl.exec_cmd`, right away.
    pub fn launch_call(&mut self, appel: &Appel) -> Result<(), String> {
        let appel = kinesis_config::normalize(appel);
        let lue = self.configuration.translate(&appel);
        lue.map_err(|refus| format!("{refus:?}"))?;
        for action in std::mem::take(&mut self.configuration.a_faire) {
            self.try_perform(&action)
                .map_err(|erreur| format!("{erreur:#}"))?;
        }
        Ok(())
    }

    /// Puts Kinesis in accord with its configuration, after a change. Returns
    /// what was impossible.
    pub fn sync_configuration(&mut self, avant: &Reglages) -> Vec<String> {
        if self.configuration.reglages != *avant {
            self.apply_settings(avant);
        }
        // The rules of the devices may have moved, or their settings: each
        // one reads with what its rule says now.
        self.apply_device_settings();
        // The rules of the monitors too (AFF-2): each output reads its own.
        self.apply_monitor_rules();
        if std::mem::take(&mut self.configuration.regles.changees) {
            self.apply_universes();
            for lieu in self.configuration.regles.persistent().collect::<Vec<_>>() {
                let numero = self.screen_number(&lieu);
                // A monitor that counts its screens has them all, and no more.
                let bloc = kinesis_core::univers::split(numero).map(|(bloc, _)| bloc);
                if bloc.is_none_or(|bloc| self.monde.universe(bloc).is_none()) {
                    self.monde.prepare(numero);
                }
            }
            self.arrange();
        }
        self.arm_timers();
        let mut impossibles = Vec::new();
        for action in std::mem::take(&mut self.configuration.a_faire) {
            if let Err(erreur) = self.try_perform(&action) {
                impossibles.push(format!("hl.dispatch : {erreur:#}"));
            }
        }
        impossibles
    }

    /// What a key of Hyprland is worth.
    pub fn value_of(&self, cle: &str) -> Option<Valeur> {
        self.configuration.value_of(cle)
    }

    /// Plays a text, like `hyprctl eval`.
    pub fn evaluate(&mut self, texte: &str) -> Evaluation {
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
        let rendu = moteur.eval(texte, &mut hote);
        self.moteur = Some(moteur);
        match rendu {
            Ok(valeur) => evaluation.valeur = valeur,
            Err(erreur) => evaluation.fautes.push(erreur.to_string()),
        }
        evaluation
    }

    /// Replays a function of the configuration.
    pub fn replay_function(&mut self, fonction: u64, arguments: &[Valeur]) {
        let rendu = self.play(|moteur, hote| moteur.replay(fonction, arguments, hote));
        if let Err(erreur) = rendu {
            let lieu = self.moteur.as_mut().and_then(|m| m.place_of(fonction));
            let declencheur = self.configuration.trigger_of(fonction);
            self.tell_failure(lieu, declencheur, &erreur);
        }
    }

    /// Tells on the screen and in the journal which function failed: where it
    /// is written, what called it, and why.
    pub fn tell_failure(
        &mut self,
        lieu: Option<String>,
        declencheur: Option<String>,
        erreur: &Erreur,
    ) {
        let texte = describe_failure(lieu, declencheur, erreur);
        warn!(
            "fonction de la configuration en échec : {}",
            texte.replace('\n', " ; ")
        );
        self.announce_failed_function(Some(texte));
    }

    /// Runs this in the engine, everything taking effect at once.
    pub fn play(
        &mut self,
        jouer: impl FnOnce(&mut Moteur, &mut dyn Hote) -> Result<Valeur, Erreur>,
    ) -> Result<(), Erreur> {
        // Absent: a function is already running, and does not start again.
        let Some(mut moteur) = self.moteur.take() else {
            return Ok(());
        };
        let depart = Instant::now();
        let mut hote = Vivant {
            kinesis: self,
            evaluation: None,
        };
        let rendu = jouer(&mut moteur, &mut hote);
        // A command it waits for is not cut: we say it, at least.
        let duree = depart.elapsed();
        if duree > LENTEUR {
            warn!("une fonction de la configuration a retenu l'affichage {duree:?}");
        }
        self.moteur = Some(moteur);
        rendu.map(drop)
    }

    /// Calls those waiting for this event: the functions of the Lua, then the
    /// procedures in the order `kinesis proc list` tells them.
    pub fn announce_event(&mut self, evenement: &str, arguments: &[Valeur]) {
        let ecoutes = self.configuration.ecoutes.iter();
        let fonctions: Vec<_> = ecoutes
            .filter(|ecoute| ecoute.evenement == evenement)
            .map(|ecoute| ecoute.fonction)
            .collect();
        let nommees = procedures::called_by(&self.configuration.couverture, evenement);
        for fonction in fonctions {
            self.replay_function(fonction, arguments);
        }
        for nom in nommees {
            self.play_procedure(&nom, arguments);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule of `hl.device` is stored device by device, and what the raw
    /// reading cannot do is told.
    #[test]
    fn les_regles_d_appareil_se_posent_et_se_disent() {
        let mut configuration = Configuration::default();
        let appel = |table: Valeur| Appel {
            numero: 1,
            nom: "hl.device".into(),
            sur: None,
            arguments: vec![table],
            fichier: "t.lua".into(),
            ligne: 1,
        };
        configuration
            .on_call(&appel(Valeur::from_fields([
                ("name", "clavier-interne".into()),
                ("kb_layout", "fr".into()),
                ("tap_and_drag", true.into()),
            ])))
            .unwrap();
        assert_eq!(configuration.appareils.len(), 1);
        assert_eq!(configuration.appareils[0].nom, "clavier-interne");
        assert_eq!(
            configuration.appareils[0].disposition.as_deref(),
            Some("fr")
        );
        assert!(
            configuration
                .avis
                .iter()
                .any(|avis| avis.contains("tap_and_drag")),
            "{:?}",
            configuration.avis
        );
        // The rule of a device replaces the one of before.
        configuration
            .on_call(&appel(Valeur::from_fields([
                ("name", "clavier-interne".into()),
                ("kb_layout", "de".into()),
            ])))
            .unwrap();
        assert_eq!(configuration.appareils.len(), 1);
        assert_eq!(
            configuration.appareils[0].disposition.as_deref(),
            Some("de")
        );
    }

    impl Hote for Configuration {
        fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
            self.declare(appel)
        }
    }

    /// The delivered configuration tells the original settings, all of them,
    /// and uses nothing that has no effect.
    #[test]
    fn la_configuration_livree_reprend_les_reglages_d_origine() {
        struct Livree(Valeur, Configuration);
        impl Hote for Livree {
            fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
                if appel.nom == "kinesis.config" {
                    self.0 = appel.arguments[0].clone();
                }
                self.1.declare(appel)
            }
        }
        let mut livree = Livree(Valeur::Rien, Configuration::default());
        let mut moteur = Moteur::new(Pouvoir::Entier).unwrap();
        moteur.run_text("kinesis.lua", LIVREE, &mut livree).unwrap();
        let Livree(table, configuration) = livree;
        assert_eq!(configuration.reglages, Reglages::default());
        assert!(configuration.sans_effet.is_empty());
        // Les raccourcis de la configuration livrée : les flèches et leurs
        // envois, les chiffres et le Home, le terminal et les gestes de
        // fenêtre, la souris, les deux pas de la loupe (A11Y-1) — et le
        // favori qu'on garde et qu'on rappelle (DRI-4), la veille et le
        // réveil d'une fenêtre (DRI-5), le widget fixé au plan (DRI-7), la
        // souris libérée (QUO-11), les trois du zoom du plan (ZOO-1),
        // l'atlas (ZOO-2), la disposition suivante (DISP-2), les quatre des
        // îlots (DISP-10) et la carte (DISP-11).
        assert_eq!(
            configuration.raccourcis.len(),
            12 + 18 + 1 + 8 + 3 + 2 + 2 + 2 + 1 + 1 + 3 + 1 + 1 + 4 + 1
        );
        let origine = serde_json::to_value(&configuration.reglages).unwrap();
        for (groupe, contenu) in origine.as_object().unwrap() {
            for (nom, valeur) in contenu.as_object().unwrap() {
                let dite = table.field(groupe).and_then(|g| g.field(nom));
                assert!(dite.is_some() || valeur.is_null(), "{groupe}.{nom} manque");
            }
        }
    }
}
