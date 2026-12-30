//! The named procedures of `kinesis.db` (QUO-31): one function in Lua per
//! line, that shortcuts, events and the other procedures call by its name.
//!
//! Each is a declaration like the others: the same batches, the same history,
//! the same undo. What is added here is what holds them together: none leaves
//! while something calls it, and none is written over unknowingly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use kinesis_base::{Base, COMPOSITEUR};
use kinesis_config::procedures::{
    APPEL, Citation, Trouvee, check_name, cited, find, same_code, split_name, takes_the_name,
};
use kinesis_config::{Moteur, Pouvoir, Procedure, Valeur, events};
use kinesis_ipc::{
    Configurer, Declaration, Demande, Espece, Faute, Lot, Passage, Programme, Reponse,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::configuration::{DOMAINE, EVENEMENTS};
use crate::declarations::{self, title};
use crate::domaines;
use crate::etat::Kinesis;
use crate::programme::{Acces, open_editor, say};

const USAGE: &str = "\
usage: kinesis proc list                 tells them in the order events call them, and what calls each
       kinesis proc show NAME [BATCH]    its Lua, now or after this change
       kinesis proc create NAME FILE.lua --description TEXT [--on EVENT]... [--replaces NAME]
       kinesis proc edit NAME [FILE.lua] [--description TEXT] [--on EVENT]...
                                         opens it in the editor, unless told what to change
       kinesis proc rename NAME NEW
       kinesis proc forget NAME
       kinesis proc history NAME         its changes, the most recent first
       kinesis proc restore NAME BATCH   puts back what this change had left
The file returns a function: return function(…) … end. --on none: no event anymore.
It is called by proc.NAME(…) in Lua, and by {\"action\": \"proc.NAME\"} in a bind.";

/// How many lines of a difference are shown.
const ECART_MAX: usize = 30;

/// What a declaration of this kind says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texte {
    pub description: String,
    pub lua: String,
    /// The events that call it.
    #[serde(rename = "on", default, skip_serializing_if = "Vec::is_empty")]
    pub evenements: Vec<String>,
    /// The one of another domain it takes the place of.
    #[serde(rename = "replaces", default, skip_serializing_if = "Option::is_none")]
    pub remplace: Option<String>,
}

impl Texte {
    fn read(valeur: &Json) -> Result<Self, String> {
        Self::deserialize(valeur).map_err(|erreur| {
            format!(
                "{{\"description\", \"lua\"}} est attendu, et au besoin \"on\" et \"replaces\" : \
                 {erreur}"
            )
        })
    }

    /// The way a difference shows it.
    fn lines(&self) -> Vec<String> {
        let mut lignes = vec![format!("description : {}", self.description)];
        lignes.extend(self.evenements.iter().map(|un| format!("événement : {un}")));
        lignes.extend(self.remplace.iter().map(|une| format!("remplace : {une}")));
        lignes.extend(self.lua.lines().map(str::to_owned));
        lignes
    }
}

type Toutes = BTreeMap<String, Texte>;

/// Those among these declarations that read, in the same order.
fn all_of(declarations: &[Declaration]) -> impl Iterator<Item = (&str, Texte)> {
    declarations
        .iter()
        .filter(|une| une.espece == Espece::Procedure)
        .filter_map(|une| Some((&*une.nom, Texte::read(une.valeur.as_ref()?).ok()?)))
}

fn by_name(declarations: &[Declaration]) -> Toutes {
    let toutes = all_of(declarations);
    toutes.map(|(nom, texte)| (nom.to_owned(), texte)).collect()
}

/// The way the engine takes them.
pub fn for_engine(declarations: &[Declaration]) -> Vec<Procedure> {
    all_of(declarations)
        .map(|(nom, texte)| Procedure {
            nom: nom.to_owned(),
            texte: texte.lua,
            remplace: texte.remplace,
        })
        .collect()
}

/// Those this event calls, in the order of the list.
pub fn called_by(declarations: &[Declaration], evenement: &str) -> Vec<String> {
    all_of(declarations)
        .filter(|(_, texte)| texte.evenements.iter().any(|un| un == evenement))
        .map(|(nom, _)| nom.to_owned())
        .collect()
}

/// What is wrong in this one, whatever the others are.
pub fn judge_one(nom: &str, valeur: &Json) -> Result<(), Vec<String>> {
    let mut fautes = Vec::new();
    fautes.extend(check_name(nom).err());
    let texte = match Texte::read(valeur) {
        Ok(texte) => texte,
        Err(faute) => {
            fautes.push(faute);
            return Err(fautes);
        }
    };
    if texte.description.trim().is_empty() {
        fautes.push("description : dire en une ligne ce qu'elle fait".into());
    }
    for evenement in &texte.evenements {
        if events().all(|connu| connu != evenement) {
            fautes.push(format!("événement inconnu : « {evenement} »"));
        } else if !EVENEMENTS.contains(&evenement.as_str()) {
            fautes.push(format!(
                "événement « {evenement} » : Kinesis ne l'annonce pas encore (possibles : {})",
                EVENEMENTS.join(", ")
            ));
        }
    }
    if fautes.is_empty() {
        Ok(())
    } else {
        Err(fautes)
    }
}

/// Something that calls procedures, and the way it writes them.
struct Appelant {
    qui: String,
    domaine: Option<String>,
    citations: Vec<Citation>,
}

/// Everything that calls one among these declarations, and in this Lua.
fn callers(declarations: &[Declaration], programme: Option<&Programme>) -> Vec<Appelant> {
    let mut appelants = Vec::new();
    for une in declarations {
        let Some(valeur) = &une.valeur else { continue };
        let citations = match une.espece {
            Espece::Procedure => match Texte::read(valeur) {
                Ok(texte) => cited(&texte.lua),
                Err(_) => continue,
            },
            Espece::Bind => called_by_bind(valeur).into_iter().collect(),
            _ => continue,
        };
        let domaine = match une.espece {
            Espece::Procedure => split_name(&une.nom).0.map(str::to_owned),
            _ => None,
        };
        appelants.push(Appelant {
            qui: match une.espece {
                Espece::Procedure => une.nom.clone(),
                _ => format!("le raccourci « {} »", une.nom),
            },
            domaine,
            citations,
        });
    }
    appelants.extend(programme.into_iter().flat_map(callers_in));
    appelants
}

/// The files of this Lua. One that has a `proc` of its own calls none.
fn callers_in(programme: &Programme) -> Vec<Appelant> {
    if programme
        .sources
        .values()
        .any(|texte| takes_the_name(texte))
    {
        return Vec::new();
    }
    let sources = programme.sources.iter();
    sources
        .map(|(fichier, texte)| Appelant {
            qui: format!("le Lua {fichier}"),
            domaine: None,
            citations: cited(texte),
        })
        .collect()
}

/// `{"action": "proc.open"}`, or `{"action": {"proc.open": "firefox"}}`.
fn called_by_bind(valeur: &Json) -> Option<Citation> {
    let nom = match valeur.get("action")? {
        Json::String(nom) => nom,
        Json::Object(champs) => champs.keys().next()?,
        _ => return None,
    };
    let (domaine, court) = split_name(nom.strip_prefix(APPEL)?);
    Some(Citation {
        chemin: domaine
            .into_iter()
            .chain([court])
            .map(str::to_owned)
            .collect(),
        ligne: 0,
    })
}

impl Appelant {
    /// The procedures it calls, by their whole name.
    fn calls(&self, toutes: &Toutes) -> BTreeSet<String> {
        self.citations
            .iter()
            .filter_map(|citation| self.find(toutes, citation).ok())
            .flatten()
            .collect()
    }

    /// The one this leads to; none, a whole domain. Refused, the name it does
    /// not find.
    fn find(&self, toutes: &Toutes, citation: &Citation) -> Result<Option<String>, String> {
        match find(toutes, self.domaine.as_deref(), &citation.chemin) {
            Trouvee::Procedure(nom) => Ok(Some(nom)),
            Trouvee::Domaine => Ok(None),
            Trouvee::Inconnue(nom) => Err(nom),
        }
    }

    /// What it calls and that does not exist.
    fn missing(&self, toutes: &Toutes) -> Vec<String> {
        let dire = |citation: &Citation| {
            let nom = self.find(toutes, citation).err()?;
            Some(match citation.ligne {
                0 => format!("{APPEL}{nom} : procédure inconnue"),
                ligne => format!("ligne {ligne} : {APPEL}{nom} : procédure inconnue"),
            })
        };
        self.citations.iter().filter_map(dire).collect()
    }
}

/// These declarations, once this batch is in.
fn after(avant: &[Declaration], changements: &[Declaration]) -> Vec<Declaration> {
    let mut apres = avant.to_vec();
    for changement in changements {
        let meme = |une: &Declaration| une.espece == changement.espece && une.nom == changement.nom;
        match apres.iter_mut().find(|une| meme(une)) {
            Some(une) => une.valeur.clone_from(&changement.valeur),
            None => apres.push(changement.clone()),
        }
    }
    apres.retain(|une| une.valeur.is_some());
    apres
}

/// What the others would miss, if we went from one to the other: by the name
/// that leaves, who calls it.
fn orphans(
    avant: &[Declaration],
    apres: &[Declaration],
    programme: Option<&Programme>,
) -> Vec<(String, Vec<String>)> {
    let (toutes, restent) = (by_name(avant), by_name(apres));
    let parties: Vec<_> = toutes
        .keys()
        .filter(|nom| !restent.contains_key(*nom))
        .collect();
    if parties.is_empty() {
        return Vec::new();
    }
    let appelants = callers(apres, programme);
    parties
        .into_iter()
        .filter_map(|partie| {
            // What finds another one in its place misses nothing.
            let perd = |appelant: &&Appelant| {
                appelant.citations.iter().any(|citation| {
                    appelant.find(&toutes, citation) == Ok(Some(partie.clone()))
                        && appelant.find(&restent, citation).is_err()
                })
            };
            let mut qui: Vec<_> = appelants
                .iter()
                .filter(perd)
                .map(|appelant| appelant.qui.clone())
                .collect();
            qui.extend(
                restent
                    .iter()
                    .filter(|(_, texte)| texte.remplace.as_ref() == Some(partie))
                    .map(|(nom, _)| format!("{nom}, qui la remplace")),
            );
            (!qui.is_empty()).then(|| (partie.clone(), qui))
        })
        .collect()
}

fn fault(espece: Espece, nom: &str, message: String) -> Faute {
    Faute {
        espece: Some(espece),
        domaine: None,
        nom: nom.to_owned(),
        message,
    }
}

/// What this batch would break among the procedures and those that call them,
/// and what is worth knowing. Each one was judged alone already.
pub fn judge_batch(
    base: &Base,
    voulu: &Configurer,
    remarques: &mut Vec<String>,
) -> kinesis_base::Resultat<Vec<Faute>> {
    let changements = &voulu.changements;
    let touche = |une: &Declaration| matches!(une.espece, Espece::Procedure | Espece::Bind);
    if !changements.iter().any(touche) {
        return Ok(Vec::new());
    }
    let avant = declarations::from_base(base.declarations()?);
    let apres = after(&avant, changements);
    let programme = base
        .injection(DOMAINE, 0)?
        .map(crate::programme::from_injection);
    let (anciennes, toutes) = (by_name(&avant), by_name(&apres));
    let mut fautes: Vec<_> = orphans(&avant, &apres, programme.as_ref())
        .into_iter()
        .map(|(nom, qui)| {
            fault(
                Espece::Procedure,
                &nom,
                format!("encore appelée par {}", qui.join(", ")),
            )
        })
        .collect();

    // What the batch writes calls only what exists.
    let ecrits: Vec<_> = changements
        .iter()
        .filter(|une| touche(une) && une.valeur.is_some())
        .cloned()
        .collect();
    for ecrit in &ecrits {
        for appelant in callers(std::slice::from_ref(ecrit), None) {
            let manque = appelant.missing(&toutes).into_iter();
            fautes.extend(manque.map(|dit| fault(ecrit.espece, &ecrit.nom, dit)));
        }
    }

    let mut domaines: BTreeSet<_> = base.domains()?.into_keys().collect();
    domaines.extend(voulu.domaines.keys().cloned());
    for ecrit in &ecrits {
        // One that does not read was told already.
        let (Espece::Procedure, Some(texte)) = (ecrit.espece, toutes.get(&ecrit.nom)) else {
            continue;
        };
        let nom = &ecrit.nom;
        let mut dire = |message| fautes.push(fault(Espece::Procedure, nom, message));
        match anciennes.get(nom) {
            Some(ancienne) if ancienne != texte && !voulu.ecraser => dire(format!(
                "existe déjà, et dit autre chose (« overwrite » la remplace) :\n{}",
                difference(&ancienne.lines(), &texte.lines())
            )),
            _ => {}
        }
        match split_name(nom).0 {
            Some(domaine) if !domaines.contains(domaine) => {
                dire(format!("« {domaine} » n'est pas un domaine de kinesis.db"));
            }
            None if domaines.contains(nom) => {
                dire("c'est déjà le nom d'un domaine".into());
            }
            _ => {}
        }
        if let Some(remplacee) = &texte.remplace
            && let Err(message) = check_replacement(&toutes, nom, remplacee)
        {
            dire(message);
        }
        for (autre, le_sien) in &toutes {
            let place = texte.remplace.as_ref() == Some(autre);
            if autre != nom && !place && same_code(&texte.lua, &le_sien.lua) {
                remarques.push(format!("{} : le même code que « {autre} »", title(ecrit)));
            }
        }
    }
    if ecrits.iter().any(|une| une.espece == Espece::Procedure) {
        fautes.extend(run_faults(&apres, |nom| {
            ecrits
                .iter()
                .any(|une| une.espece == Espece::Procedure && une.nom == nom)
        }));
    }
    Ok(fautes)
}

/// Another one may take the place of this one if it is not of the same
/// domain, does not do so itself, and is the only one to want it.
fn check_replacement(toutes: &Toutes, nom: &str, remplacee: &str) -> Result<(), String> {
    let Some(cible) = toutes.get(remplacee) else {
        return Err(format!("replaces : « {remplacee} » n'existe pas"));
    };
    if split_name(nom).0 == split_name(remplacee).0 {
        return Err(format!(
            "replaces : « {remplacee} » est du même domaine : la changer elle-même"
        ));
    }
    if cible.remplace.is_some() {
        return Err(format!(
            "replaces : « {remplacee} » en remplace déjà une autre"
        ));
    }
    let autre = toutes
        .iter()
        .find(|(autre, texte)| *autre != nom && texte.remplace.as_deref() == Some(remplacee));
    autre.map_or(Ok(()), |(autre, _)| {
        Err(format!(
            "replaces : « {autre} » remplace déjà « {remplacee} »"
        ))
    })
}

/// Lays them all in an engine that touches nothing, and tells what is wrong
/// in those asked for.
fn run_faults(toutes: &[Declaration], voulue: impl Fn(&str) -> bool) -> Vec<Faute> {
    let procedures = for_engine(toutes);
    let mut moteur = match Moteur::new(Pouvoir::Aucun) {
        Ok(moteur) => moteur,
        Err(erreur) => return vec![fault(Espece::Procedure, "", erreur.to_string())],
    };
    moteur
        .lay_procedures(&procedures)
        .into_iter()
        .filter_map(|(rang, erreur)| Some((&procedures.get(rang)?.nom, erreur)))
        .filter(|(nom, _)| voulue(nom))
        .map(|(nom, erreur)| fault(Espece::Procedure, nom, erreur.to_string()))
        .collect()
}

/// What is wrong in everything the database keeps, for `kinesis check`.
pub fn judge_all(toutes: &[Declaration], programme: Option<&Programme>) -> Vec<String> {
    let connues = by_name(toutes);
    let manques = callers(toutes, programme).into_iter().flat_map(|appelant| {
        let manque = appelant.missing(&connues).into_iter();
        manque
            .map(move |dit| format!("{} : {dit}", appelant.qui))
            .collect::<Vec<_>>()
    });
    let fautes = run_faults(toutes, |_| true);
    manques.chain(fautes.iter().map(Faute::to_string)).collect()
}

/// What this Lua calls and that the database does not have.
pub fn missing_in(programme: &Programme, declarations: &[Declaration]) -> Vec<String> {
    let toutes = by_name(declarations);
    let appelants = callers_in(programme).into_iter();
    appelants
        .flat_map(|appelant| {
            let manque = appelant.missing(&toutes).into_iter();
            manque
                .map(move |dit| format!("{}, {dit}", appelant.qui))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Undoing the last batch of this domain would take away what something came
/// to call since.
pub fn check_undo(base: &Base, domaine: &str) -> Result<(), String> {
    let dire = |erreur: kinesis_base::Erreur| erreur.to_string();
    let Some(lot) = base.history(domaine, None, 1).map_err(dire)?.pop() else {
        return Ok(());
    };
    let retour: Vec<_> = domaines::tell(lot)
        .changements
        .into_iter()
        .map(|changement| Declaration {
            espece: changement.espece,
            nom: changement.nom,
            valeur: changement.passage.avant,
        })
        .collect();
    if retour.iter().all(|une| une.espece != Espece::Procedure) {
        return Ok(());
    }
    let avant = declarations::from_base(base.declarations().map_err(dire)?);
    let programme = base.injection(DOMAINE, 0).map_err(dire)?;
    let programme = programme.map(crate::programme::from_injection);
    let orphelins = orphans(&avant, &after(&avant, &retour), programme.as_ref());
    if orphelins.is_empty() {
        return Ok(());
    }
    let lignes = orphelins
        .into_iter()
        .map(|(nom, qui)| format!("{nom} est encore appelée par {}", qui.join(", ")));
    Err(format!(
        "rien n'est changé :\n{}",
        lignes.collect::<Vec<_>>().join("\n")
    ))
}

/// What changes from one text to the other, without what they share at both
/// ends.
fn difference(avant: &[String], apres: &[String]) -> String {
    let tete = avant.iter().zip(apres).take_while(|(a, b)| a == b).count();
    let (avant, apres) = (&avant[tete..], &apres[tete..]);
    let queue = avant
        .iter()
        .rev()
        .zip(apres.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (avant, apres) = (&avant[..avant.len() - queue], &apres[..apres.len() - queue]);
    let mut lignes: Vec<_> = avant.iter().map(|ligne| format!("  - {ligne}")).collect();
    lignes.extend(apres.iter().map(|ligne| format!("  + {ligne}")));
    if lignes.len() > ECART_MAX {
        let reste = lignes.len() - ECART_MAX;
        lignes.truncate(ECART_MAX);
        lignes.push(format!("  … et {reste} ligne(s) de plus"));
    }
    lignes.join("\n")
}

/// The procedures of this batch that already exist and say something else:
/// taken out of it, to keep those in place.
pub fn keep_existing(changements: &mut Vec<Declaration>, gardees: &[Declaration]) -> Vec<String> {
    let mut laissees = Vec::new();
    changements.retain(|une| {
        let autre = une.espece == Espece::Procedure
            && une.valeur.is_some()
            && gardees.iter().any(|gardee| {
                gardee.espece == une.espece && gardee.nom == une.nom && gardee.valeur != une.valeur
            });
        if autre {
            laissees.push(une.nom.clone());
        }
        !autre
    });
    laissees
}

impl Kinesis {
    /// Lays in the engine the procedures the database declares.
    pub fn load_procedures(&mut self) {
        let Some(mut moteur) = self.moteur.take() else {
            return;
        };
        let toutes = self.configuration.procedures();
        for (rang, erreur) in moteur.lay_procedures(&toutes) {
            let nom = toutes.get(rang).map_or("", |une| &une.nom);
            tracing::warn!("la procédure « {nom} » ne se lit pas : {erreur}");
        }
        self.moteur = Some(moteur);
    }

    /// Calls a procedure by its name.
    pub fn play_procedure(&mut self, nom: &str, arguments: &[Valeur]) {
        let rendu = self.play(|moteur, hote| moteur.call_procedure(nom, arguments, hote));
        if let Err(erreur) = rendu {
            self.tell_failure(Some(format!("procédure {nom} (kinesis.db)")), None, &erreur);
        }
    }
}

/// What `create` and `edit` are told besides the text.
#[derive(Default)]
struct Dits {
    description: Option<String>,
    evenements: Option<Vec<String>>,
    remplace: Option<String>,
}

/// Takes the options out of these words.
fn read_options(mots: &mut Vec<&str>) -> Result<Dits> {
    let mut dits = Dits::default();
    while let Some(rang) = mots.iter().position(|mot| mot.starts_with("--")) {
        let option = mots.remove(rang);
        ensure!(rang < mots.len(), "{USAGE}");
        let valeur = mots.remove(rang).to_owned();
        match option {
            "--description" => dits.description = Some(valeur),
            "--on" => {
                let evenements = dits.evenements.get_or_insert_default();
                if valeur != "none" {
                    evenements.push(valeur);
                }
            }
            "--replaces" => dits.remplace = Some(valeur),
            _ => bail!("{USAGE}"),
        }
    }
    Ok(dits)
}

fn write_one(motif: String, nom: &str, texte: Option<&Texte>, ecraser: bool) -> Result<()> {
    write_all(motif, vec![declaration(nom, texte)?], ecraser)
}

fn declaration(nom: &str, texte: Option<&Texte>) -> Result<Declaration> {
    Ok(Declaration {
        espece: Espece::Procedure,
        nom: nom.to_owned(),
        valeur: texte.map(serde_json::to_value).transpose()?,
    })
}

fn write_all(motif: String, changements: Vec<Declaration>, ecraser: bool) -> Result<()> {
    declarations::change(Configurer {
        motif,
        changements,
        ecraser,
        ..Configurer::default()
    })
}

fn read_all() -> Result<Vec<Declaration>> {
    declarations::read(&Acces::look()?, None)
}

fn read_text(nom: &str) -> Result<Texte> {
    by_name(&read_all()?)
        .remove(nom)
        .with_context(|| format!("aucune procédure « {nom} » dans kinesis.db"))
}

/// Those of another program come back at its next update: they are not
/// changed by hand.
fn ensure_ours(nom: &str) -> Result<()> {
    if let (Some(domaine), court) = split_name(nom) {
        bail!(
            "« {nom} » est à {domaine} ; pour en changer : \
             kinesis proc create {court} FILE.lua --replaces {nom} --description …"
        );
    }
    Ok(())
}

/// What a batch did of this procedure.
struct Etape {
    lot: Lot,
    passage: Passage,
}

/// Its changes, the most recent first.
fn history(nom: &str) -> Result<Vec<Etape>> {
    let acces = Acces::look()?;
    let mut etapes = Vec::new();
    let mut avant = None;
    loop {
        let combien = 1000;
        let lots = match &acces {
            Acces::Session(socket) => {
                let demande = Demande::Historique {
                    domaine: COMPOSITEUR.into(),
                    combien,
                    avant,
                };
                match declarations::ask(socket, &demande)? {
                    Reponse::Historique(lots) => lots,
                    autre => bail!("réponse inattendue : {autre:?}"),
                }
            }
            Acces::Direct(base) => {
                let lots = base.history(COMPOSITEUR, avant, combien)?;
                lots.into_iter().map(domaines::tell).collect()
            }
            Acces::Absente => Vec::new(),
        };
        let Some(dernier) = lots.last().map(|lot| lot.numero) else {
            return Ok(etapes);
        };
        avant = Some(dernier);
        for mut lot in lots {
            let sienne =
                |c: &kinesis_ipc::Changement| c.espece == Espece::Procedure && c.nom == nom;
            if let Some(rang) = lot.changements.iter().position(sienne) {
                let passage = lot.changements.swap_remove(rang).passage;
                etapes.push(Etape { lot, passage });
            }
        }
    }
}

/// What this batch left of it.
fn at_batch(nom: &str, lot: &str) -> Result<Texte> {
    let numero: i64 = lot.parse().with_context(|| USAGE)?;
    let etapes = history(nom)?;
    let etape = etapes
        .iter()
        .find(|etape| etape.lot.numero == numero)
        .with_context(|| format!("le lot {numero} n'a pas changé « {nom} »"))?;
    let laissee = etape.passage.apres.as_ref();
    let laissee = laissee.with_context(|| format!("le lot {numero} a retiré « {nom} »"))?;
    Texte::read(laissee).map_err(anyhow::Error::msg)
}

/// `kinesis proc …`
pub fn run_command(arguments: &[String]) -> Result<()> {
    let mut mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let dits = read_options(&mut mots)?;
    let rien_de_dit =
        dits.description.is_none() && dits.evenements.is_none() && dits.remplace.is_none();
    ensure!(
        rien_de_dit || matches!(mots.first(), Some(&("create" | "edit"))),
        "{USAGE}"
    );
    match mots[..] {
        ["list"] => list(),
        ["show", nom] => {
            show(&read_text(nom)?);
            Ok(())
        }
        ["show", nom, lot] => {
            show(&at_batch(nom, lot)?);
            Ok(())
        }
        ["create", nom, fichier] => {
            let texte = Texte {
                description: dits
                    .description
                    .context("--description : dire en une ligne ce qu'elle fait")?,
                lua: read_file(fichier)?,
                evenements: dits.evenements.unwrap_or_default(),
                remplace: dits.remplace,
            };
            write_one(format!("create {nom}"), nom, Some(&texte), false)?;
            say(&format!("rangée dans kinesis.db : proc.{nom}"));
            Ok(())
        }
        ["edit", nom] => edit(nom, None, dits),
        ["edit", nom, fichier] => edit(nom, Some(fichier), dits),
        ["rename", nom, nouveau] => {
            ensure_ours(nom)?;
            let texte = read_text(nom)?;
            let changements = vec![declaration(nom, None)?, declaration(nouveau, Some(&texte))?];
            write_all(format!("rename {nom} {nouveau}"), changements, false)
        }
        ["forget", nom] => {
            ensure_ours(nom)?;
            read_text(nom)?;
            write_one(format!("forget {nom}"), nom, None, false)
        }
        ["history", nom] => {
            let etapes = history(nom)?;
            ensure!(
                !etapes.is_empty(),
                "kinesis.db n'a rien changé de « {nom} »"
            );
            for etape in &etapes {
                say(&describe_step(etape));
            }
            Ok(())
        }
        ["restore", nom, lot] => {
            ensure_ours(nom)?;
            let texte = at_batch(nom, lot)?;
            write_one(format!("restore {nom} {lot}"), nom, Some(&texte), true)
        }
        _ => bail!("{USAGE}"),
    }
}

fn read_file(fichier: &str) -> Result<String> {
    std::fs::read_to_string(Path::new(fichier)).with_context(|| format!("lecture de {fichier}"))
}

fn show(texte: &Texte) {
    let mut entete = vec![format!("-- {}", texte.description)];
    entete.extend(
        texte
            .evenements
            .iter()
            .map(|un| format!("-- événement : {un}")),
    );
    entete.extend(
        texte
            .remplace
            .iter()
            .map(|une| format!("-- remplace : {une}")),
    );
    say(&format!("{}\n{}", entete.join("\n"), texte.lua.trim_end()));
}

fn describe_step(etape: &Etape) -> String {
    let Etape { lot, passage } = etape;
    let quoi = match (&passage.avant, &passage.apres) {
        (None, _) => "créée",
        (_, None) => "retirée",
        _ => "changée",
    };
    let quand = u64::try_from(lot.instant).unwrap_or(0);
    let quand = std::time::UNIX_EPOCH + std::time::Duration::from_secs(quand);
    let age = quand.elapsed().unwrap_or_default().as_secs();
    let age = match age {
        0..60 => "à l'instant".to_owned(),
        60..3600 => format!("il y a {} min", age / 60),
        3600..86400 => format!("il y a {} h", age / 3600),
        _ => format!("il y a {} j", age / 86400),
    };
    format!(
        "{:>6}  {quoi}  {age}, {} : {}",
        lot.numero, lot.programme, lot.motif
    )
}

fn list() -> Result<()> {
    let acces = Acces::look()?;
    let declarees = declarations::read(&acces, None)?;
    let programme = acces.read()?;
    let toutes = by_name(&declarees);
    let appelants = callers(&declarees, programme.as_ref());
    if toutes.is_empty() {
        say("kinesis.db n'a aucune procédure");
    }
    for (nom, texte) in all_of(&declarees) {
        let mut ligne = format!("{nom} — {}", texte.description);
        let mut qui: Vec<_> = texte
            .evenements
            .iter()
            .map(|un| format!("l'événement {un}"))
            .collect();
        qui.extend(
            appelants
                .iter()
                .filter(|appelant| appelant.calls(&toutes).contains(nom))
                .map(|appelant| appelant.qui.clone()),
        );
        if !qui.is_empty() {
            ligne.push_str(&format!("\n    appelée par {}", qui.join(", ")));
        }
        if let Some(remplacee) = &texte.remplace {
            ligne.push_str(&format!("\n    remplace {remplacee}"));
        }
        say(&ligne);
    }
    Ok(())
}

/// Changes what is told, or opens the text in the editor.
fn edit(nom: &str, fichier: Option<&str>, dits: Dits) -> Result<()> {
    ensure_ours(nom)?;
    let avant = read_text(nom)?;
    let rien = dits.description.is_none() && dits.evenements.is_none() && dits.remplace.is_none();
    let mut ouvert = None;
    let lua = match fichier {
        Some(fichier) => read_file(fichier)?,
        None if rien => {
            let dossier = tempfile_folder()?;
            let chemin = dossier.join(format!("{nom}.lua"));
            std::fs::write(&chemin, &avant.lua)?;
            open_editor(&chemin)?;
            let lua = read_file(&chemin.to_string_lossy())?;
            ouvert = Some((dossier, chemin));
            lua
        }
        None => avant.lua.clone(),
    };
    let apres = Texte {
        description: dits
            .description
            .unwrap_or_else(|| avant.description.clone()),
        lua,
        evenements: dits.evenements.unwrap_or_else(|| avant.evenements.clone()),
        remplace: dits.remplace.or_else(|| avant.remplace.clone()),
    };
    let fait = if apres == avant {
        say("rien n'a changé");
        Ok(())
    } else if read_text(nom).ok().as_ref() != Some(&avant) {
        // The editor may stay open for long.
        Err(anyhow::anyhow!(
            "« {nom} » a changé pendant ce temps : rien n'est écrit"
        ))
    } else {
        write_one(format!("edit {nom}"), nom, Some(&apres), true)
    };
    let Some((dossier, chemin)) = ouvert else {
        return fait;
    };
    fait.with_context(|| {
        let chemin = chemin.display();
        format!(
            "le texte reste dans {chemin} : le corriger, puis « kinesis proc edit {nom} {chemin} »"
        )
    })?;
    std::fs::remove_dir_all(&dossier)?;
    Ok(())
}

fn tempfile_folder() -> Result<std::path::PathBuf> {
    let dossier = std::env::temp_dir().join(format!("kinesis-proc-{}", std::process::id()));
    std::fs::create_dir(&dossier).with_context(|| format!("{}", dossier.display()))?;
    Ok(dossier)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn une(nom: &str, lua: &str) -> Declaration {
        Declaration {
            espece: Espece::Procedure,
            nom: nom.into(),
            valeur: Some(json!({ "description": "essai", "lua": lua })),
        }
    }

    /// The order events call them in is the one of the list, and one written
    /// again keeps its place.
    #[test]
    fn the_events_follow_the_order_of_the_list() {
        let sur = |nom: &str| Declaration {
            valeur: Some(json!({
                "description": "essai", "lua": "", "on": ["config.reloaded"],
            })),
            ..une(nom, "")
        };
        let avant = [sur("z"), une("muette", ""), sur("a")];
        assert_eq!(called_by(&avant, "config.reloaded"), ["z", "a"]);
        let apres = after(&avant, &[sur("z"), sur("b")]);
        assert_eq!(called_by(&apres, "config.reloaded"), ["z", "a", "b"]);
        assert!(called_by(&apres, "hyprland.start").is_empty());
    }

    #[test]
    fn a_difference_shows_only_what_changes() {
        let lignes = |texte: &str| texte.lines().map(str::to_owned).collect::<Vec<_>>();
        let dite = difference(&lignes("a\nb\nc\nd"), &lignes("a\nx\ny\nd"));
        assert_eq!(dite, "  - b\n  - c\n  + x\n  + y");
        assert_eq!(difference(&lignes("a\na"), &lignes("a\na\na")), "  + a");
        let long = lignes(&"z\n".repeat(99));
        assert!(difference(&[], &long).ends_with("et 69 ligne(s) de plus"));
    }
}
