//! What the clients keep of their own in `kinesis.db` (QUO-26): each in its
//! domain, with the version of its own schema and its values, as JSON.
//!
//! Kinesis does not know what they mean. It keeps them, all of a batch or
//! none, along with what the batch changes in the compositor; it tells who
//! watches; and its history gives them back.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::{Context, Result, bail};
use kinesis_base::{Auteur, Base, COMPOSITEUR, VALEUR, VERSION};
use kinesis_ipc::{
    Changement, Configurer, Declaration, Demande, Depot, Espece, Evolution, Faute, Lot, Passage,
    Programme, Reponse,
};
use serde::Serialize;
use serde_json::Value as Json;
use smithay::reexports::calloop::{Interest, Mode, PostAction, generic::Generic};
use tracing::warn;

use crate::etat::Kinesis;
use crate::pilotage::{LIGNE_MAX, push_bytes};
use crate::programme::{Acces, from_injection, say};
use crate::{configuration, declarations, procedures};

const USAGE: &str = "\
usage: kinesis domain list                 tells the domains of kinesis.db, and their version
       kinesis domain read NAME            what this one keeps, as JSON
       kinesis domain lua NAME             its Lua, as JSON
       kinesis domain history NAME [N]     its last changes, the most recent first
       kinesis domain apply FILE.json      {\"NAME\": {\"version\", \"from\", \"values\"}}: all, or none
       kinesis domain undo NAME            takes its last change back
       kinesis domain watch NAME...        tells its changes as they come, from a session
list, read, lua and history take --database FILE: that kinesis.db, read without ever writing in it";

/// The longest name, and the longest value, as JSON.
const NOM_MAX: usize = 256;
const VALEUR_MAX: usize = 1 << 20;

/// How many batches one answer of the history holds at most.
const PAGE_MAX: u32 = 1000;

/// What waits for a client that does not read; beyond, we part with it.
const RETARD_MAX: usize = 4 * LIGNE_MAX;

/// A client that follows some domains.
pub struct Veilleur {
    flux: UnixStream,
    domaines: BTreeSet<String>,
    /// What its stream did not take yet.
    reste: Vec<u8>,
}

/// A name that reads the same in a command, a path and a message.
pub fn check_name(domaine: &str) -> Result<(), String> {
    let permis = |lettre: char| {
        lettre.is_ascii_lowercase() || lettre.is_ascii_digit() || "-_.".contains(lettre)
    };
    if domaine.is_empty() || domaine.len() > NOM_MAX || !domaine.chars().all(permis) {
        return Err(format!(
            "« {domaine} » ne nomme pas un domaine : a-z, 0-9, « - », « _ » et « . » seulement"
        ));
    }
    Ok(())
}

/// What is wrong in this deposit, the domain being at this version.
pub fn judge(domaine: &str, depot: &Depot, version: u32) -> Vec<Faute> {
    let faute = |nom: &str, message: String| Faute {
        espece: None,
        domaine: Some(domaine.to_owned()),
        nom: nom.to_owned(),
        message,
    };
    if let Err(message) = check_name(domaine) {
        return vec![faute("", message)];
    }
    if domaine == COMPOSITEUR {
        let message = "ce domaine est celui du compositeur, réglé par « changes »";
        return vec![faute("", message.into())];
    }
    let mut fautes = Vec::new();
    let attendue = depot.depuis.unwrap_or(depot.version);
    if depot.version == 0 {
        fautes.push(faute("", "une version commence à 1".into()));
    } else if depot.depuis.is_some_and(|depuis| depuis >= depot.version) {
        let message = format!("la version {} ne suit pas la {attendue}", depot.version);
        fautes.push(faute("", message));
    } else if attendue != version {
        fautes.push(faute(
            "",
            if version == 0 {
                "jamais déclaré : commencer par « from » à 0".into()
            } else {
                format!("la base en est à la version {version}, pas {attendue}")
            },
        ));
    }
    for (nom, valeur) in &depot.valeurs {
        if nom.trim().is_empty() {
            fautes.push(faute(nom, "un nom est attendu".into()));
        } else if nom.len() > NOM_MAX {
            fautes.push(faute(nom, format!("un nom tient en {NOM_MAX} octets")));
        }
        let taille = valeur.as_ref().map_or(0, |valeur| valeur.to_string().len());
        if taille > VALEUR_MAX {
            let message = format!("{taille} octets, au plus {VALEUR_MAX}");
            fautes.push(faute(nom, message));
        }
    }
    fautes
}

/// What this deposit writes. The version first: the history reads better.
pub fn to_base(domaine: &str, depot: &Depot) -> Vec<kinesis_base::Declaration> {
    let ecrire = |espece: &str, nom: &str, valeur: Option<String>| kinesis_base::Declaration {
        domaine: domaine.to_owned(),
        espece: espece.to_owned(),
        nom: nom.to_owned(),
        valeur,
    };
    let version = depot
        .depuis
        .map(|_| ecrire(VERSION, "", Some(depot.version.to_string())));
    let valeurs = depot
        .valeurs
        .iter()
        .map(|(nom, valeur)| ecrire(VALEUR, nom, valeur.as_ref().map(Json::to_string)));
    version.into_iter().chain(valeurs).collect()
}

/// A batch of the database, the way it is told.
pub fn tell(lot: kinesis_base::Lot) -> Lot {
    let mut dit = Lot {
        numero: lot.numero,
        defait: lot.defait,
        delai: None,
        instant: lot.instant,
        pid: lot.auteur.pid,
        programme: lot.auteur.programme,
        motif: lot.motif,
        changements: Vec::new(),
        domaines: BTreeMap::new(),
    };
    for ligne in lot.lignes {
        let lire = |json: &Option<String>| serde_json::from_str(json.as_deref()?).ok();
        let passage = Passage {
            avant: lire(&ligne.ancienne),
            apres: lire(&ligne.nouvelle),
        };
        if ligne.domaine == COMPOSITEUR {
            match Espece::from_name(&ligne.espece) {
                Some(espece) => dit.changements.push(Changement {
                    espece,
                    nom: ligne.nom,
                    passage,
                }),
                None => warn!("illisible dans la base : {} {}", ligne.espece, ligne.nom),
            }
            continue;
        }
        let evolution: &mut Evolution = dit.domaines.entry(ligne.domaine).or_default();
        if ligne.espece == VERSION {
            let version = |json: Option<Json>| {
                let version = json.and_then(|json| u32::try_from(json.as_u64()?).ok());
                Some(version.unwrap_or(0))
            };
            evolution.version = version(passage.apres);
            evolution.depuis = version(passage.avant);
        } else {
            evolution.valeurs.insert(ligne.nom, passage);
        }
    }
    dit
}

/// Takes back the last batch of this domain, unless it would take away a
/// procedure something calls.
pub fn undo(base: &Base, domaine: &str, auteur: &Auteur) -> Result<Lot, String> {
    procedures::check_undo(base, domaine)?;
    let lot = base
        .undo(domaine, auteur)
        .map_err(|erreur| erreur.to_string())?;
    Ok(tell(lot.ok_or("rien à annuler")?))
}

/// What this batch leaves in the compositor.
pub fn declared(lot: &Lot) -> Vec<Declaration> {
    let declarer = |changement: &Changement| Declaration {
        espece: changement.espece,
        nom: changement.nom.clone(),
        valeur: changement.passage.apres.clone(),
    };
    lot.changements.iter().map(declarer).collect()
}

fn read(base: &Base, domaine: &str) -> kinesis_base::Resultat<Reponse> {
    let (version, valeurs) = base.domain(domaine)?;
    let lire = |(nom, valeur): (String, String)| match serde_json::from_str(&valeur) {
        Ok(valeur) => Some((nom, valeur)),
        Err(erreur) => {
            warn!("illisible dans la base : {domaine} {nom} : {erreur}");
            None
        }
    };
    Ok(Reponse::Domaine {
        version,
        lot: base.last_batch()?,
        valeurs: valeurs.into_iter().filter_map(lire).collect(),
    })
}

fn history(
    base: &Base,
    domaine: &str,
    avant: Option<i64>,
    combien: u32,
) -> kinesis_base::Resultat<Reponse> {
    let lots = base.history(domaine, avant, combien.min(PAGE_MAX))?;
    Ok(Reponse::Historique(lots.into_iter().map(tell).collect()))
}

impl Kinesis {
    /// Answers with what the database says of this domain.
    fn ask_base(
        &self,
        domaine: &str,
        lire: impl FnOnce(&Base) -> kinesis_base::Resultat<Reponse>,
    ) -> Reponse {
        if let Err(erreur) = check_name(domaine) {
            return Reponse::Erreur(erreur);
        }
        let Some(base) = &self.base else {
            return Reponse::Erreur(declarations::SANS_BASE.into());
        };
        lire(base).unwrap_or_else(|erreur| Reponse::Erreur(erreur.to_string()))
    }

    pub fn read_domain(&self, domaine: &str) -> Reponse {
        if domaine == COMPOSITEUR {
            return Reponse::Erreur("le compositeur se lit par « read-configuration »".into());
        }
        self.ask_base(domaine, |base| read(base, domaine))
    }

    pub fn list_domains(&self) -> Reponse {
        self.ask_base(COMPOSITEUR, |base| Ok(Reponse::Domaines(base.domains()?)))
    }

    pub fn read_history(&self, domaine: &str, avant: Option<i64>, combien: u32) -> Reponse {
        self.ask_base(domaine, |base| history(base, domaine, avant, combien))
    }

    /// Takes back the last batch of this domain, in the session too.
    pub fn undo_domain(&mut self, domaine: &str) -> Result<Lot, String> {
        check_name(domaine)?;
        let base = self.base.as_ref().ok_or(declarations::SANS_BASE)?;
        let lot = undo(base, domaine, &self.writer())?;
        self.take_up(&declared(&lot));
        self.announce_batch(&lot);
        Ok(lot)
    }

    /// Follows these domains on this stream, until it closes. Gives back the
    /// number to forget it by.
    pub fn watch(&mut self, flux: UnixStream, domaines: Vec<String>) -> Result<u64, String> {
        if domaines.is_empty() {
            return Err("aucun domaine à suivre".into());
        }
        for domaine in &domaines {
            check_name(domaine)?;
        }
        self.dernier_veilleur += 1;
        let veilleur = Veilleur {
            flux,
            domaines: domaines.into_iter().collect(),
            reste: Vec::new(),
        };
        self.veilleurs.insert(self.dernier_veilleur, veilleur);
        self.push_to(self.dernier_veilleur, &Reponse::Fait);
        Ok(self.dernier_veilleur)
    }

    /// Tells who watches what this batch changed.
    pub fn announce_batch(&mut self, lot: &Lot) {
        let compositeur = (!lot.changements.is_empty()).then_some(COMPOSITEUR);
        let touches: BTreeSet<&str> = lot
            .domaines
            .keys()
            .map(String::as_str)
            .chain(compositeur)
            .collect();
        self.announce(&touches, || Reponse::Change(lot.clone()));
    }

    /// Tells who watches that this domain has another Lua.
    pub fn announce_lua(&mut self, domaine: &str) {
        self.announce(&BTreeSet::from([domaine]), || Reponse::LuaChange {
            domaine: domaine.to_owned(),
        });
    }

    fn announce(&mut self, touches: &BTreeSet<&str>, dire: impl FnOnce() -> Reponse) {
        let interesses: Vec<u64> = self
            .veilleurs
            .iter()
            .filter(|(_, veilleur)| touches.iter().any(|une| veilleur.domaines.contains(*une)))
            .map(|(&rang, _)| rang)
            .collect();
        if interesses.is_empty() {
            return;
        }
        let nouvelle = dire();
        for rang in interesses {
            self.push_to(rang, &nouvelle);
        }
    }

    /// Sends this to a watcher, without ever waiting for it.
    fn push_to(&mut self, rang: u64, nouvelle: &Reponse) {
        let (Some(veilleur), Ok(mut ligne)) =
            (self.veilleurs.get_mut(&rang), serde_json::to_vec(nouvelle))
        else {
            return;
        };
        ligne.push(b'\n');
        let en_attente = !veilleur.reste.is_empty();
        if en_attente && veilleur.reste.len() + ligne.len() > RETARD_MAX {
            // It would miss some: better that it knows, and reads again.
            return self.forget_watcher(rang);
        }
        veilleur.reste.append(&mut ligne);
        if en_attente {
            return;
        }
        if !push_bytes(&veilleur.flux, &mut veilleur.reste) {
            if !veilleur.reste.is_empty() {
                self.forget_watcher(rang);
            }
            return;
        }
        let suite = veilleur.flux.try_clone().map(|flux| {
            let source = Generic::new(flux, Interest::WRITE, Mode::Level);
            self.boucle.insert_source(source, move |_, _, kinesis| {
                let Some(veilleur) = kinesis.veilleurs.get_mut(&rang) else {
                    return Ok(PostAction::Remove);
                };
                if push_bytes(&veilleur.flux, &mut veilleur.reste) {
                    return Ok(PostAction::Continue);
                }
                if !veilleur.reste.is_empty() {
                    kinesis.forget_watcher(rang);
                }
                Ok(PostAction::Remove)
            })
        });
        if !matches!(suite, Ok(Ok(_))) {
            self.forget_watcher(rang);
        }
    }

    /// Parts with this watcher: closed, its stream tells it.
    pub fn forget_watcher(&mut self, rang: u64) {
        if let Some(veilleur) = self.veilleurs.remove(&rang) {
            let _ = veilleur.flux.shutdown(Shutdown::Both);
        }
    }
}

fn show(valeur: &impl Serialize) -> Result<()> {
    say(&serde_json::to_string_pretty(valeur)?);
    Ok(())
}

/// What is read: in this file, from the session, or in the database of this
/// account; the latter without writing in it when it is up to date.
fn look_up(
    fichier: Option<&str>,
    demande: &Demande,
    lire: impl Fn(&Base) -> kinesis_base::Resultat<Reponse>,
    absente: Reponse,
) -> Result<Reponse> {
    if let Some(fichier) = fichier {
        let lu = Base::look(Path::new(fichier), &lire).with_context(|| fichier.to_owned())?;
        return lu.with_context(|| {
            format!("{fichier} vient d'un Kinesis d'avant : l'ouvrir une fois avec celui-ci")
        });
    }
    // Next to a session that does not say its socket, this gets through.
    if std::env::var_os(kinesis_ipc::VARIABLE).is_none()
        && let Some(chemin) = configuration::database_file()
        && chemin.exists()
        && let Ok(Some(lu)) = Base::look(&chemin, &lire)
    {
        return Ok(lu);
    }
    Ok(match Acces::look()? {
        Acces::Session(socket) => declarations::ask(&socket, demande)?,
        Acces::Direct(base) => lire(&base)?,
        Acces::Absente => absente,
    })
}

fn show_read(
    fichier: Option<&str>,
    demande: &Demande,
    lire: impl Fn(&Base) -> kinesis_base::Resultat<Reponse>,
    absente: Reponse,
) -> Result<()> {
    match look_up(fichier, demande, lire, absente)? {
        Reponse::Domaine {
            version,
            lot,
            valeurs,
        } => show(&serde_json::json!({ "version": version, "batch": lot, "values": valeurs })),
        Reponse::Domaines(domaines) => show(&domaines),
        Reponse::Historique(lots) => show(&lots),
        Reponse::Lua(programme) => show(&programme),
        autre => bail!("réponse inattendue : {autre:?}"),
    }
}

/// `kinesis domain …`
pub fn run_command(arguments: &[String]) -> Result<()> {
    let mut mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let fichier = match mots.iter().position(|&mot| mot == "--database") {
        Some(rang) => {
            mots.remove(rang);
            anyhow::ensure!(rang < mots.len(), "{USAGE}");
            Some(mots.remove(rang))
        }
        None => None,
    };
    if let [_, domaine, ..] = mots[..]
        && mots[0] != "apply"
    {
        check_name(domaine).map_err(anyhow::Error::msg)?;
    }
    match mots[..] {
        ["list"] => show_read(
            fichier,
            &Demande::Domaines,
            |base| Ok(Reponse::Domaines(base.domains()?)),
            Reponse::Domaines(BTreeMap::new()),
        ),
        ["read", domaine] => show_read(
            fichier,
            &Demande::LireDomaine {
                domaine: domaine.into(),
            },
            |base| read(base, domaine),
            Reponse::Domaine {
                version: 0,
                lot: 0,
                valeurs: BTreeMap::new(),
            },
        ),
        ["lua", domaine] => show_read(
            fichier,
            &Demande::LireLua {
                domaine: domaine.into(),
            },
            |base| {
                let lua: Option<Programme> = base.injection(domaine, 0)?.map(from_injection);
                Ok(Reponse::Lua(lua))
            },
            Reponse::Lua(None),
        ),
        ["history", domaine] => show_history(fichier, domaine, 50),
        ["history", domaine, combien] => {
            let combien = combien.parse().with_context(|| USAGE)?;
            show_history(fichier, domaine, combien)
        }
        _ if fichier.is_some() => bail!("--database : cette base se lit seulement\n{USAGE}"),
        ["apply", fichier] => {
            let texte = std::fs::read_to_string(fichier)
                .with_context(|| format!("lecture de {fichier}"))?;
            let domaines = serde_json::from_str(&texte).with_context(|| {
                format!("{fichier} : {{\"NAME\": {{\"version\", \"values\"}}}} est attendu")
            })?;
            declarations::change(Configurer {
                motif: format!("apply {fichier}"),
                domaines,
                ..Configurer::default()
            })
        }
        ["undo", domaine] => {
            let lot = match Acces::look()? {
                Acces::Session(socket) => {
                    let demande = Demande::AnnulerDomaine {
                        domaine: domaine.into(),
                    };
                    match declarations::ask(&socket, &demande)? {
                        Reponse::Change(lot) => lot,
                        autre => bail!("réponse inattendue : {autre:?}"),
                    }
                }
                Acces::Direct(base) => {
                    undo(&base, domaine, &declarations::myself()).map_err(anyhow::Error::msg)?
                }
                Acces::Absente => bail!("rien à annuler"),
            };
            say_undone(&lot);
            Ok(())
        }
        ["watch", _, ..] => {
            let socket = std::env::var_os(kinesis_ipc::VARIABLE)
                .with_context(|| format!("{} absent : rien à suivre", kinesis_ipc::VARIABLE))?;
            let domaines = mots[1..].iter().map(|&mot| mot.to_owned()).collect();
            for nouvelle in kinesis_ipc::watch(Path::new(&socket), domaines)? {
                match nouvelle? {
                    Reponse::Erreur(erreur) => bail!(erreur),
                    // Whoever reads us knows that nothing escapes it from
                    // here on. It may have left.
                    nouvelle => {
                        let ligne = serde_json::to_string(&nouvelle)?;
                        if writeln!(std::io::stdout(), "{ligne}").is_err() {
                            return Ok(());
                        }
                    }
                }
            }
            bail!("Kinesis a fermé la connexion")
        }
        _ => bail!("{USAGE}"),
    }
}

fn show_history(fichier: Option<&str>, domaine: &str, combien: u32) -> Result<()> {
    show_read(
        fichier,
        &Demande::Historique {
            domaine: domaine.into(),
            combien,
            avant: None,
        },
        |base| history(base, domaine, None, combien),
        Reponse::Historique(Vec::new()),
    )
}

/// Tells what an undo put back.
fn say_undone(lot: &Lot) {
    for declaration in declared(lot) {
        say(&format!(
            "comme avant : {}",
            declarations::title(&declaration)
        ));
    }
    for (domaine, evolution) in &lot.domaines {
        if let Some(version) = evolution.version {
            say(&format!("comme avant : {domaine}, version {version}"));
        }
        for nom in evolution.valeurs.keys() {
            say(&format!("comme avant : {domaine} « {nom} »"));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn depot(version: u32, depuis: Option<u32>, valeurs: Json) -> Depot {
        serde_json::from_value(json!({ "version": version, "from": depuis, "values": valeurs }))
            .unwrap()
    }

    /// Each fault is said, under the name it is about.
    #[test]
    fn a_deposit_is_judged_by_its_version_and_its_names() {
        let dites = |domaine: &str, depot: &Depot, version| -> Vec<String> {
            let fautes = judge(domaine, depot, version);
            fautes.iter().map(Faute::to_string).collect()
        };
        let rien: [&str; 0] = [];
        assert_eq!(dites("desktop", &depot(3, None, json!({})), 3), rien);
        assert_eq!(dites("desktop", &depot(1, Some(0), json!({})), 0), rien);
        assert_eq!(dites("desktop", &depot(5, Some(3), json!({})), 3), rien);
        for (depot, version, attendue) in [
            (depot(3, None, json!({})), 4, "en est à la version 4, pas 3"),
            (
                depot(4, Some(3), json!({})),
                4,
                "en est à la version 4, pas 3",
            ),
            (depot(1, None, json!({})), 0, "jamais déclaré"),
            (
                depot(3, Some(3), json!({})),
                3,
                "la version 3 ne suit pas la 3",
            ),
            (depot(0, None, json!({})), 0, "commence à 1"),
        ] {
            let dites = dites("desktop", &depot, version);
            assert_eq!(dites.len(), 1, "{dites:?}");
            assert!(dites[0].contains(attendue), "{dites:?}");
        }
        for domaine in ["", "Bureau", "a b", "a/b", "kinesis"] {
            assert_eq!(judge(domaine, &depot(1, Some(0), json!({})), 0).len(), 1);
        }
        let gros = "x".repeat(VALEUR_MAX);
        let long = "n".repeat(NOM_MAX + 1);
        let mauvais = json!({ "": 1, "bon": 1, "gros": gros, &long: 1 });
        let fautes = judge("desktop", &depot(2, None, mauvais), 1);
        let noms: Vec<_> = fautes.iter().map(|faute| faute.nom.as_str()).collect();
        assert_eq!(noms, ["", "", "gros", &long]);
    }
}
