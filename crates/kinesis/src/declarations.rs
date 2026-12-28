//! What the tools declare without Lua (QUO-25): settings, shortcuts, screens,
//! rules, devices, variables, launches, all kept in `kinesis.db`.
//!
//! Each one becomes the call of `hl.*` a Lua would have made, laid over what
//! the Lua laid down: the same reading, the same refusals. A batch is judged
//! apart, then written, then applied: refused, it leaves no trace.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use kinesis_base::{Auteur, Base, COMPOSITEUR};
use kinesis_config::procedures::APPEL;
use kinesis_config::{Appel, Controle, NOMS, Valeur};
use kinesis_ipc::{Configurer, Declaration, Demande, Espece, Faute, Lot, Reponse};
use regex::Regex;
use serde_json::Value as Json;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use tracing::{info, warn};

use crate::configuration::Configuration;
use crate::domaines;
use crate::etat::Kinesis;
use crate::hl::Refus;
use crate::procedures;
use crate::programme::{Acces, say};

const USAGE: &str = "\
usage: kinesis config list [KIND]              tells what is declared without Lua, as JSON
       kinesis config set KIND NAME VALUE      declares it: VALUE is JSON, or a plain text
       kinesis config forget KIND NAME         gives the word back to the Lua
       kinesis config apply FILE.json          several at once, as list writes them: all, or none
       kinesis config undo                     takes the last change back
       kinesis config confirm                  keeps what waits for it
set and apply refuse a procedure that exists and says something else: --overwrite writes over it, --keep leaves it
set, forget and apply take --confirm-within SECONDS: without a confirm by then, what was before comes back
KIND: setting, bind, monitor, window_rule, layer_rule, workspace_rule, device, gesture, env, exec, procedure";

/// The numbers from here on are those of the calls made for the database: the
/// engine counts its own from 1.
pub const RESERVE: u64 = 1 << 40;

/// What is said when the session runs without its database.
pub const SANS_BASE: &str = "cette session n'a pas pu ouvrir kinesis.db";

/// The longest a batch waits to be confirmed, in seconds.
const DELAI_MAX: u32 = 300;

/// Where these calls say they come from.
const ORIGINE: &str = "kinesis.db";

/// The calls a declaration is worth.
pub struct Traduction {
    /// The action of a shortcut.
    pub action: Option<Appel>,
    /// None for a shortcut that is only taken away.
    pub pose: Option<Appel>,
    /// The keys and the sub-mode of a shortcut.
    pub touches: Option<(String, String)>,
}

fn call(declaration: &Declaration, nom: &str, arguments: Vec<Valeur>) -> Appel {
    // Always the same for the same name: a held key finds its shortcut again,
    // whatever was declared since.
    let mut empreinte = DefaultHasher::new();
    (declaration.espece.name(), &declaration.nom).hash(&mut empreinte);
    Appel {
        numero: RESERVE | (empreinte.finish() % RESERVE),
        nom: nom.to_owned(),
        sur: None,
        arguments,
        fichier: ORIGINE.into(),
        ligne: 0,
    }
}

/// An absent field and a null one say the same thing, as in Lua.
fn without_nulls(json: &Json) -> Json {
    match json {
        Json::Object(champs) => champs
            .iter()
            .filter(|(_, valeur)| !valeur.is_null())
            .map(|(nom, valeur)| (nom.clone(), without_nulls(valeur)))
            .collect(),
        Json::Array(valeurs) => valeurs.iter().map(without_nulls).collect(),
        autre => autre.clone(),
    }
}

/// `"hl.dsp.window.close"`, or `{"hl.dsp.exec_cmd": "kitty"}`; a list holds
/// several arguments.
fn action(declaration: &Declaration, json: &Json) -> Result<Appel, String> {
    let attendue = "action : « hl.dsp.window.close » ou {\"hl.dsp.exec_cmd\": \"kitty\"} \
                    est attendu";
    let (nom, arguments) = match json {
        Json::String(nom) => (nom, &Json::Null),
        Json::Object(champs) if champs.len() == 1 => champs.iter().next().ok_or(attendue)?,
        _ => return Err(attendue.into()),
    };
    let connue = nom.starts_with(APPEL)
        || nom.starts_with("hl.dsp.") && NOMS.lines().any(|connu| connu == nom)
        || nom.starts_with("kinesis.dsp.") && kinesis_config::is_own_call(nom);
    if !connue {
        return Err(format!("action inconnue : {nom}"));
    }
    let arguments = match arguments {
        Json::Null => Vec::new(),
        Json::Array(plusieurs) => plusieurs
            .iter()
            .map(|un| without_nulls(un).into())
            .collect(),
        un => vec![without_nulls(un).into()],
    };
    Ok(call(declaration, nom, arguments))
}

/// The value as a table, with its name laid in this field.
fn named_table(valeur: &Json, champ: &str, nom: &str) -> Result<Valeur, String> {
    let Json::Object(mut champs) = without_nulls(valeur) else {
        return Err("une table est attendue".into());
    };
    if champs.insert(champ.to_owned(), nom.into()).is_some() {
        return Err(format!("{champ} : le nom de la déclaration le dit déjà"));
    }
    Ok(Json::Object(champs).into())
}

pub fn translate(declaration: &Declaration) -> Result<Traduction, String> {
    let Declaration {
        espece,
        nom,
        valeur,
    } = declaration;
    let valeur = valeur.as_ref().unwrap_or(&Json::Null);
    let seule = |nom: &str, arguments| Traduction {
        action: None,
        pose: Some(call(declaration, nom, arguments)),
        touches: None,
    };
    let simple = |json: &Json| match json {
        Json::String(texte) => Some(texte.clone()),
        Json::Number(nombre) => Some(nombre.to_string()),
        _ => None,
    };
    // Two rules of the same name complete each other: these ones stay apart
    // from those of the Lua.
    let nom_de_regle = format!("{ORIGINE}/{nom}");
    Ok(match espece {
        Espece::Reglage | Espece::Procedure => return Err("ce n'est pas un appel".into()),
        Espece::Bind => {
            let Json::Object(champs) = valeur else {
                return Err("une table est attendue : {\"action\": …}".into());
            };
            for champ in champs.keys() {
                if !matches!(champ.as_str(), "keys" | "action" | "submap" | "options") {
                    return Err(format!(
                        "champ inconnu : {champ} (possibles : keys, action, submap, options)"
                    ));
                }
            }
            let texte = |champ: &str| match champs.get(champ) {
                None | Some(Json::Null) => Ok(None),
                Some(Json::String(texte)) => Ok(Some(texte.clone())),
                Some(_) => Err(format!("{champ} : un texte est attendu")),
            };
            let touches = texte("keys")?.unwrap_or_else(|| nom.clone());
            let sous_mode = texte("submap")?.unwrap_or_default();
            let action = match champs.get("action") {
                None => {
                    return Err("action : elle manque ; null retire le raccourci du Lua".into());
                }
                Some(Json::Null) => None,
                Some(json) => Some(action(declaration, json)?),
            };
            let pose = action.as_ref().map(|action| {
                let mut arguments = vec![
                    touches.as_str().into(),
                    Valeur::Appel(Box::new(action.clone())),
                ];
                arguments.extend(champs.get("options").map(|json| without_nulls(json).into()));
                call(declaration, "hl.bind", arguments)
            });
            Traduction {
                action,
                pose,
                touches: Some((touches, sous_mode)),
            }
        }
        Espece::Monitor => seule("hl.monitor", vec![named_table(valeur, "output", nom)?]),
        Espece::Device => seule("hl.device", vec![named_table(valeur, "name", nom)?]),
        Espece::WindowRule => {
            let table = named_table(valeur, "name", &nom_de_regle)?;
            seule("hl.window_rule", vec![table])
        }
        Espece::LayerRule => {
            let table = named_table(valeur, "name", &nom_de_regle)?;
            seule("hl.layer_rule", vec![table])
        }
        Espece::WorkspaceRule if valeur.get("workspace").is_some() => {
            seule("hl.workspace_rule", vec![without_nulls(valeur).into()])
        }
        Espece::WorkspaceRule => {
            let table = named_table(valeur, "workspace", nom)?;
            seule("hl.workspace_rule", vec![table])
        }
        Espece::Gesture => seule("hl.gesture", vec![without_nulls(valeur).into()]),
        Espece::Env => {
            let valeur = simple(valeur).ok_or("un texte est attendu")?;
            seule("hl.env", vec![nom.as_str().into(), valeur.into()])
        }
        Espece::Exec => {
            let (commande, regles) = match valeur {
                Json::Object(champs) => {
                    for champ in champs.keys() {
                        if !matches!(champ.as_str(), "command" | "rules") {
                            return Err(format!(
                                "champ inconnu : {champ} (possibles : command, rules)"
                            ));
                        }
                    }
                    (champs.get("command").and_then(simple), champs.get("rules"))
                }
                autre => (simple(autre), None),
            };
            let commande = commande.filter(|commande| !commande.trim().is_empty());
            let mut arguments = vec![commande.ok_or("une commande est attendue")?.into()];
            arguments.extend(regles.map(|json| without_nulls(json).into()));
            seule("hl.exec_cmd", arguments)
        }
    })
}

pub fn title(declaration: &Declaration) -> String {
    format!("{} « {} »", declaration.espece.name(), declaration.nom)
}

/// Judges a batch without touching anything: what is worth knowing, or
/// everything that is wrong.
pub fn judge(declarations: &[Declaration]) -> Result<Vec<String>, Vec<Faute>> {
    let mut vues = HashSet::new();
    let (mut fautes, mut remarques) = (Vec::new(), Vec::new());
    for declaration in declarations {
        let titre = title(declaration);
        let faute = |message| Faute {
            espece: Some(declaration.espece),
            domaine: None,
            nom: declaration.nom.clone(),
            message,
        };
        if !vues.insert((declaration.espece.name(), &declaration.nom)) {
            fautes.push(faute("déclaré deux fois".into()));
            continue;
        }
        match judge_one(declaration) {
            Ok(dits) => remarques.extend(dits.into_iter().map(|dit| format!("{titre} : {dit}"))),
            Err(dites) => fautes.extend(dites.into_iter().map(faute)),
        }
    }
    if fautes.is_empty() {
        Ok(remarques)
    } else {
        Err(fautes)
    }
}

fn judge_one(declaration: &Declaration) -> Result<Vec<String>, Vec<String>> {
    let une = |faute: String| vec![faute];
    // The screens that no rule names have an empty name.
    if declaration.nom.trim().is_empty() && declaration.espece != Espece::Monitor {
        return Err(une("un nom est attendu".into()));
    }
    let Some(valeur) = &declaration.valeur else {
        return Ok(Vec::new());
    };
    let mut essai = Configuration::default();
    if declaration.espece == Espece::Reglage {
        essai
            .reglages
            .lay(&declaration.nom, valeur.clone())
            .map_err(une)?;
        return Ok(Vec::new());
    }
    if declaration.espece == Espece::Procedure {
        return procedures::judge_one(&declaration.nom, valeur).map(|()| Vec::new());
    }
    let traduction = translate(declaration).map_err(une)?;
    // What a procedure does is judged with the procedures.
    let action = traduction.action.as_ref();
    let action = action.filter(|action| !action.nom.starts_with(APPEL));
    let mut controle = Controle::default();
    for appel in action.into_iter().chain(&traduction.pose) {
        if let Err(faute) = controle.check(appel) {
            return Err(faute.messages);
        }
    }
    let refus = |refus| match refus {
        Refus::Faute(message) => une(message),
        Refus::PlusTard(ticket) => une(format!("pas encore pris en charge ({ticket})")),
    };
    if let Some(action) = action {
        essai.try_action(action).map_err(refus)?;
    }
    essai.lay(&traduction).map_err(refus)?;
    let table = traduction.pose.as_ref().and_then(|p| p.arguments.first());
    if let Some(dite) = useless_match(table) {
        return Err(une(dite));
    }
    let debut = format!("{ORIGINE}:0: ");
    let avis = essai.avis.iter().map(|avis| avis.replacen(&debut, "", 1));
    let attentes = essai.sans_effet.keys();
    Ok(avis
        .chain(
            attentes.map(|(ticket, quoi)| format!("{quoi} : sans effet pour l'instant ({ticket})")),
        )
        .collect())
}

/// In a Lua, a rule whose criteria are badly written serves nothing, and at
/// best the journal says so. Here, there is someone to tell it to.
fn useless_match(table: Option<&Valeur>) -> Option<String> {
    let Valeur::Table(criteres) = table?.field("match")? else {
        return Some("match : une table est attendue".into());
    };
    criteres.iter().find_map(|(nom, motif)| {
        let (nom, motif) = (nom.as_text()?, motif.as_text()?);
        let motif = motif.strip_prefix("negative:").unwrap_or(motif);
        let faute = Regex::new(motif).err()?;
        (nom != "workspace").then(|| format!("match.{nom} : expression illisible\n{faute}"))
    })
}

/// What the database keeps, the way it is told. What no longer reads is left
/// out, and said.
pub fn from_base(lignes: Vec<kinesis_base::Declaration>) -> Vec<Declaration> {
    let lire = |ligne: kinesis_base::Declaration| {
        let lue = Espece::from_name(&ligne.espece).and_then(|espece| {
            let valeur = ligne
                .valeur
                .as_deref()
                .map(serde_json::from_str)
                .transpose();
            Some(Declaration {
                espece,
                nom: ligne.nom.clone(),
                valeur: valeur.ok()?,
            })
        });
        if lue.is_none() {
            warn!("illisible dans la base : {} {}", ligne.espece, ligne.nom);
        }
        lue
    };
    lignes.into_iter().filter_map(lire).collect()
}

pub fn to_base(declarations: &[Declaration]) -> Vec<kinesis_base::Declaration> {
    let ecrire = |declaration: &Declaration| kinesis_base::Declaration {
        domaine: COMPOSITEUR.to_owned(),
        espece: declaration.espece.name().to_owned(),
        nom: declaration.nom.clone(),
        valeur: declaration.valeur.as_ref().map(Json::to_string),
    };
    declarations.iter().map(ecrire).collect()
}

/// Forgetting what is not there is no fault: a tool resets everything at once.
fn already_absent(
    base: &Base,
    declarations: &[Declaration],
) -> kinesis_base::Resultat<Vec<String>> {
    let gardees = base.declarations()?;
    let absente = |voulue: &&Declaration| {
        voulue.valeur.is_none()
            && !gardees
                .iter()
                .any(|g| g.espece == voulue.espece.name() && g.nom == voulue.nom)
    };
    let absentes = declarations.iter().filter(absente);
    Ok(absentes
        .map(|une| format!("{} : la base n'en disait rien", title(une)))
        .collect())
}

/// Why a batch was not taken.
pub enum Rejet {
    Fautes(Vec<Faute>),
    Base(kinesis_base::Erreur),
}

impl From<kinesis_base::Erreur> for Rejet {
    fn from(erreur: kinesis_base::Erreur) -> Self {
        Self::Base(erreur)
    }
}

/// Everything that is wrong, one per line.
pub fn say_faults(fautes: &[Faute]) -> String {
    let lignes: Vec<_> = fautes.iter().map(Faute::to_string).collect();
    format!("rien n'est changé :\n{}", lignes.join("\n"))
}

/// Judges this batch and writes it. Nothing is written if it is refused.
fn keep(
    base: &Base,
    auteur: &Auteur,
    voulu: &Configurer,
) -> Result<(kinesis_base::Lot, Vec<String>), Rejet> {
    let Configurer {
        motif,
        changements,
        domaines,
        delai,
        ..
    } = voulu;
    let (mut fautes, mut remarques) = (Vec::new(), Vec::new());
    let mut sur_le_tout = |message: String| {
        fautes.push(Faute {
            espece: None,
            domaine: None,
            nom: String::new(),
            message,
        });
    };
    if changements.is_empty() && domaines.is_empty() {
        sur_le_tout("rien à déclarer".into());
    }
    if delai.is_some_and(|delai| !(1..=DELAI_MAX).contains(&delai)) {
        sur_le_tout(format!("confirm_within : de 1 à {DELAI_MAX} secondes"));
    }
    match judge(changements) {
        Ok(dites) => remarques = dites,
        Err(dites) => fautes.extend(dites),
    }
    let mut lignes = to_base(changements);
    for (domaine, depot) in domaines {
        let version = base.domain_version(domaine)?;
        fautes.extend(domaines::judge(domaine, depot, version));
        lignes.extend(domaines::to_base(domaine, depot));
    }
    for ligne in &lignes {
        if let Some(lot) = base.held_by(ligne)? {
            fautes.push(held(ligne, lot));
        }
    }
    fautes.extend(procedures::judge_batch(base, voulu, &mut remarques)?);
    if !fautes.is_empty() {
        return Err(Rejet::Fautes(fautes));
    }
    remarques.extend(already_absent(base, changements)?);
    let lot = if delai.is_some() {
        base.amend_to_confirm(auteur, motif, &lignes)?
    } else {
        base.amend(auteur, motif, &lignes)?
    };
    Ok((lot, remarques))
}

/// The refusal of what would cross a batch that waits: once back, it would no
/// longer be what was before.
fn held(ligne: &kinesis_base::Declaration, lot: i64) -> Faute {
    let ailleurs = ligne.domaine != COMPOSITEUR;
    Faute {
        espece: Espece::from_name(&ligne.espece).filter(|_| !ailleurs),
        domaine: ailleurs.then(|| ligne.domaine.clone()),
        nom: ligne.nom.clone(),
        message: format!("le lot {lot}, qui attend d'être confirmé, y touche déjà"),
    }
}

/// Said to who confirms, or takes back, what does not wait.
pub fn nothing_awaits(lot: Option<i64>) -> String {
    match lot {
        Some(lot) => format!("le lot {lot} n'attend pas d'être confirmé"),
        None => "rien n'attend d'être confirmé".into(),
    }
}

/// This very process, as an author.
pub fn myself() -> Auteur {
    let pid = i64::from(rustix::process::getpid().as_raw_pid());
    author(pid)
}

/// The program that has this number now: later, another may take it.
fn author(pid: i64) -> Auteur {
    let nom = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    Auteur {
        pid,
        programme: nom.trim_end().to_owned(),
    }
}

impl Kinesis {
    /// Declares these things: all of them, or none.
    pub fn configure(&mut self, voulu: &Configurer) -> Reponse {
        let Some(base) = &self.base else {
            return Reponse::Erreur(SANS_BASE.into());
        };
        match keep(base, &self.writer(), voulu) {
            Err(Rejet::Fautes(fautes)) => Reponse::Refuse(fautes),
            Err(Rejet::Base(erreur)) => Reponse::Erreur(erreur.to_string()),
            Ok((lot, remarques)) => {
                let mut lot = domaines::tell(lot);
                // What already was so has nothing to come back from.
                let change = !lot.changements.is_empty() || !lot.domaines.is_empty();
                lot.delai = voulu.delai.filter(|_| change);
                // Before anything moves: what follows may well be what fails.
                if let Some(delai) = lot.delai {
                    self.await_confirmation(lot.numero, Duration::from_secs(delai.into()));
                }
                self.take_up(&voulu.changements);
                self.announce_batch(&lot);
                Reponse::Configure {
                    lot: lot.numero,
                    remarques,
                    delai: lot.delai,
                }
            }
        }
    }

    /// Takes this batch back after this time, if it still waits by then.
    fn await_confirmation(&self, lot: i64, delai: Duration) {
        let minuterie = Timer::from_duration(delai);
        let suite = self.boucle.insert_source(minuterie, move |_, (), kinesis| {
            match kinesis.revert_batch(lot) {
                Ok(Some(_)) => info!("sans confirmation, repris : lot {lot}"),
                Ok(None) => {}
                // A full disk is no reason to stay in the dark.
                Err(erreur) => {
                    warn!("lot {lot} pas encore repris : {erreur}");
                    return TimeoutAction::ToDuration(Duration::from_secs(1));
                }
            }
            TimeoutAction::Drop
        });
        if let Err(erreur) = suite {
            warn!("le lot {lot} ne reviendra pas seul : {}", erreur.error);
        }
    }

    /// Takes back a batch that waits, in the session too. None, it does not
    /// wait.
    pub fn revert_batch(&mut self, lot: i64) -> Result<Option<Lot>, String> {
        let base = self.base.as_ref().ok_or(SANS_BASE)?;
        let repris = base.revert(lot, &self.writer());
        let Some(lot) = repris.map_err(|erreur| erreur.to_string())? else {
            return Ok(None);
        };
        let lot = domaines::tell(lot);
        self.take_up(&domaines::declared(&lot));
        self.announce_batch(&lot);
        Ok(Some(lot))
    }

    pub fn confirm_batch(&self, lot: Option<i64>) -> Reponse {
        let Some(base) = &self.base else {
            return Reponse::Erreur(SANS_BASE.into());
        };
        match base.confirm(lot) {
            Ok(true) => Reponse::Fait,
            Ok(false) => Reponse::Erreur(nothing_awaits(lot)),
            Err(erreur) => Reponse::Erreur(erreur.to_string()),
        }
    }

    /// Who is writing: the program that asks, or Kinesis itself.
    pub fn writer(&self) -> Auteur {
        self.qui_ecrit.map_or_else(myself, author)
    }

    pub fn read_configuration(&self, espece: Option<Espece>) -> Reponse {
        let Some(base) = &self.base else {
            return Reponse::Erreur(SANS_BASE.into());
        };
        let lire = || Ok((base.last_batch()?, base.declarations()?));
        let lues: kinesis_base::Resultat<_> = lire();
        match lues {
            Ok((lot, lignes)) => {
                let mut declarations = from_base(lignes);
                declarations.retain(|une| espece.is_none_or(|voulue| une.espece == voulue));
                Reponse::Configuration { lot, declarations }
            }
            Err(erreur) => Reponse::Erreur(erreur.to_string()),
        }
    }

    /// Takes the last batch back.
    pub fn undo_change(&mut self) -> Reponse {
        match self.undo_domain(COMPOSITEUR) {
            Ok(lot) => Reponse::Annule(domaines::declared(&lot)),
            Err(erreur) => Reponse::Erreur(erreur),
        }
    }

    /// Puts the session in accord with what the database now keeps. What a
    /// client keeps of its own redraws nothing.
    pub fn take_up(&mut self, changees: &[Declaration]) {
        if changees.is_empty() {
            return;
        }
        let configuration = &mut self.configuration;
        let avant = configuration.reglages.clone();
        for changee in changees.iter().filter(|c| c.espece == Espece::Reglage) {
            let pose = match &changee.valeur {
                Some(valeur) => configuration.reglages.lay(&changee.nom, valeur.clone()),
                None => configuration
                    .reglages
                    .put_back(&changee.nom, &configuration.socle),
            };
            if let Err(erreur) = pose {
                warn!("{erreur}");
            }
        }
        if changees.iter().any(|c| c.espece != Espece::Reglage) {
            self.load_declarations();
        }
        for avis in self.sync_configuration(&avant) {
            warn!("{avis}");
        }
        self.redraw();
    }

    /// Lays over the Lua what the database declares, the settings left out.
    pub fn load_declarations(&mut self) {
        let Some(base) = &self.base else { return };
        match base.declarations() {
            Ok(lignes) => {
                let mut toutes = from_base(lignes);
                toutes.retain(|une| une.espece != Espece::Reglage);
                self.configuration.cover(&toutes);
                self.load_procedures();
            }
            Err(erreur) => warn!("la base est illisible : {erreur}"),
        }
    }

    /// Launches what is declared for the start of the session.
    pub fn launch_declared(&mut self) {
        for declaration in self.configuration.launches() {
            let pose = translate(&declaration).ok().and_then(|t| t.pose);
            let faite = pose
                .ok_or_else(|| "illisible".to_owned())
                .and_then(|appel| self.launch_call(&appel));
            if let Err(erreur) = faite {
                warn!("{} : {erreur}", title(&declaration));
            }
        }
    }
}

/// `kinesis config …`
pub fn run_command(arguments: &[String]) -> Result<()> {
    let mut mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let delai = match mots.iter().position(|&mot| mot == "--confirm-within") {
        Some(rang) => {
            ensure!(rang + 1 < mots.len(), "{USAGE}");
            mots.remove(rang);
            Some(mots.remove(rang).parse().with_context(|| USAGE)?)
        }
        None => None,
    };
    ensure!(
        delai.is_none() || matches!(mots.first(), Some(&("set" | "forget" | "apply"))),
        "{USAGE}"
    );
    let mut dite = |option: &str| {
        let nombre = mots.len();
        mots.retain(|mot| *mot != option);
        mots.len() < nombre
    };
    let (ecraser, garder) = (dite("--overwrite"), dite("--keep"));
    ensure!(
        !(ecraser && garder)
            && (!(ecraser || garder) || matches!(mots.first(), Some(&("set" | "apply")))),
        "{USAGE}"
    );
    let espece = |mot: &str| {
        Espece::from_name(mot).with_context(|| format!("sorte inconnue : {mot}\n{USAGE}"))
    };
    match mots[..] {
        ["list"] => list(None),
        ["list", mot] => list(Some(espece(mot)?)),
        ["set", mot, nom, valeur] => {
            // `wayland` or `20px`: a text needs no quotes.
            let valeur: Json = serde_json::from_str(valeur).unwrap_or_else(|_| valeur.into());
            ensure!(!valeur.is_null(), "pour l'oublier : kinesis config forget");
            declare(
                format!("set {mot} {nom}"),
                vec![Declaration {
                    espece: espece(mot)?,
                    nom: nom.into(),
                    valeur: Some(valeur),
                }],
                delai,
                ecraser,
                garder,
            )
        }
        ["forget", mot, nom] => declare(
            format!("forget {mot} {nom}"),
            vec![Declaration {
                espece: espece(mot)?,
                nom: nom.into(),
                valeur: None,
            }],
            delai,
            false,
            false,
        ),
        ["apply", fichier] => {
            let texte = std::fs::read_to_string(Path::new(fichier))
                .with_context(|| format!("lecture de {fichier}"))?;
            let voulues = serde_json::from_str(&texte).with_context(|| {
                format!("{fichier} : une liste de {{\"kind\", \"name\", \"value\"}} est attendue")
            })?;
            declare(format!("apply {fichier}"), voulues, delai, ecraser, garder)
        }
        ["confirm"] => {
            // Opened outside a session, the database took them back already.
            let Acces::Session(socket) = Acces::look()? else {
                bail!(nothing_awaits(None));
            };
            ask(&socket, &Demande::Confirmer { lot: None })?;
            say("gardé");
            Ok(())
        }
        ["undo"] => {
            let rendues = match Acces::look()? {
                Acces::Session(socket) => match ask(&socket, &Demande::Annuler)? {
                    Reponse::Annule(rendues) => rendues,
                    autre => bail!("réponse inattendue : {autre:?}"),
                },
                Acces::Direct(base) => {
                    let lot = domaines::undo(&base, COMPOSITEUR, &myself());
                    domaines::declared(&lot.map_err(anyhow::Error::msg)?)
                }
                Acces::Absente => bail!("rien à annuler"),
            };
            for rendue in &rendues {
                say(&format!("comme avant : {}", title(rendue)));
            }
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

/// Asks the session; what it refuses is an error.
pub fn ask(socket: &Path, demande: &Demande) -> Result<Reponse> {
    match kinesis_ipc::request(socket, demande)? {
        Reponse::Erreur(erreur) => bail!(erreur),
        Reponse::Refuse(fautes) => bail!(say_faults(&fautes)),
        reponse => Ok(reponse),
    }
}

/// What the database declares, from the session or not.
pub fn read(acces: &Acces, espece: Option<Espece>) -> Result<Vec<Declaration>> {
    let mut toutes = match acces {
        Acces::Session(socket) => match ask(socket, &Demande::LireConfiguration { espece })? {
            Reponse::Configuration { declarations, .. } => declarations,
            autre => bail!("réponse inattendue : {autre:?}"),
        },
        Acces::Direct(base) => from_base(base.declarations()?),
        Acces::Absente => Vec::new(),
    };
    toutes.retain(|une| espece.is_none_or(|voulue| une.espece == voulue));
    Ok(toutes)
}

/// One per line, in a list `apply` reads back.
fn list(espece: Option<Espece>) -> Result<()> {
    let toutes = read(&Acces::look()?, espece)?;
    let lignes: Vec<_> = toutes
        .iter()
        .map(|une| serde_json::to_string(une).map(|ligne| format!("  {ligne}")))
        .collect::<Result<_, _>>()?;
    let texte = if lignes.is_empty() {
        "[]".to_owned()
    } else {
        format!("[\n{}\n]", lignes.join(",\n"))
    };
    say(&texte);
    Ok(())
}

fn declare(
    motif: String,
    mut changements: Vec<Declaration>,
    delai: Option<u32>,
    ecraser: bool,
    garder: bool,
) -> Result<()> {
    if garder {
        let gardees = read(&Acces::look()?, Some(Espece::Procedure))?;
        for nom in procedures::keep_existing(&mut changements, &gardees) {
            say(&format!("laissée comme elle est : {nom}"));
        }
        if changements.is_empty() {
            return Ok(());
        }
    }
    change(Configurer {
        motif,
        changements,
        delai,
        ecraser,
        ..Configurer::default()
    })
}

/// Changes this, from the session or not, and says what is worth knowing.
pub fn change(voulu: Configurer) -> Result<()> {
    let remarques = match Acces::open()? {
        Acces::Session(socket) => match ask(&socket, &Demande::Configurer(voulu))? {
            Reponse::Configure {
                remarques, delai, ..
            } => {
                if let Some(delai) = delai {
                    say(&format!(
                        "revient dans {delai} s, sauf avec : kinesis config confirm"
                    ));
                }
                remarques
            }
            autre => bail!("réponse inattendue : {autre:?}"),
        },
        Acces::Direct(_) if voulu.delai.is_some() => {
            bail!("sans session, rien ne se voit : il n'y a rien à confirmer")
        }
        Acces::Direct(base) => match keep(&base, &myself(), &voulu) {
            Ok((_, remarques)) => remarques,
            Err(Rejet::Fautes(fautes)) => bail!(say_faults(&fautes)),
            Err(Rejet::Base(erreur)) => return Err(erreur.into()),
        },
        Acces::Absente => bail!("kinesis.db n'existe pas"),
    };
    for remarque in remarques {
        let _ = writeln!(std::io::stderr(), "à voir : {remarque}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn declare(espece: Espece, nom: &str, valeur: Json) -> Declaration {
        Declaration {
            espece,
            nom: nom.into(),
            valeur: Some(valeur),
        }
    }

    /// What no test bench has under its fingers: a device, a gesture. Laid
    /// over what the Lua said of them, they give it back when they leave.
    #[test]
    fn a_device_and_a_gesture_cover_the_ones_of_the_lua() {
        let mut configuration = Configuration::default();
        let mut dire = |nom: &str, table: Json| {
            let appel = Appel {
                numero: 1,
                nom: nom.into(),
                sur: None,
                arguments: vec![table.into()],
                fichier: "t.lua".into(),
                ligne: 1,
            };
            configuration.declare(&appel).unwrap();
        };
        dire(
            "hl.device",
            json!({ "name": "clavier", "kb_layout": "fr", "repeat_rate": 30 }),
        );
        dire(
            "hl.gesture",
            json!({ "fingers": 3, "direction": "left", "action": "close" }),
        );
        let vue = |configuration: &Configuration| {
            let clavier = &configuration.appareils[0];
            (
                clavier.disposition.clone(),
                clavier.cadence,
                format!("{:?}", configuration.gestes),
            )
        };
        let avant = vue(&configuration);
        let declarees = [
            declare(Espece::Device, "clavier", json!({ "kb_layout": "de" })),
            declare(
                Espece::Gesture,
                "g",
                json!({ "fingers": 3, "direction": "left", "action": "float" }),
            ),
        ];
        assert_eq!(judge(&declarees), Ok(Vec::new()));
        configuration.cover(&declarees);
        let (disposition, cadence, gestes) = vue(&configuration);
        assert_eq!((disposition.as_deref(), cadence), (Some("de"), None));
        assert!(gestes.contains("Flotter"), "{gestes}");
        assert_eq!(configuration.gestes.len(), 1);
        assert!(configuration.also_says(&declarees[0]));
        configuration.cover(&[]);
        assert_eq!(vue(&configuration), avant);
    }

    /// What is accepted without having an effect is said to who declares it.
    #[test]
    fn what_has_no_effect_is_told() {
        let device = declare(Espece::Device, "pavé", json!({ "tap_and_drag": true }));
        let dits = judge(&[device]).unwrap();
        assert_eq!(dits.len(), 1);
        assert!(
            dits[0].starts_with("device « pavé » : hl.device"),
            "{dits:?}"
        );
        assert!(dits[0].contains("tap_and_drag"), "{dits:?}");
    }

    /// The numbers of the shortcuts of the database never meet those of the
    /// engine, and do not change from one time to the next.
    #[test]
    fn the_numbers_stay_apart_and_stable() {
        let numero = |nom: &str| {
            let bind = declare(Espece::Bind, nom, json!({ "action": "hl.dsp.no_op" }));
            translate(&bind).unwrap().pose.unwrap().numero
        };
        assert_eq!(numero("SUPER + T"), numero("SUPER + T"));
        assert_ne!(numero("SUPER + T"), numero("SUPER + U"));
        assert!(numero("SUPER + T") >= RESERVE);
        assert!(i64::try_from(numero("SUPER + T")).is_ok());
    }
}
