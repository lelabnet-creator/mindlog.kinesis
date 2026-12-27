//! `kinesis.db`, the one place of the configuration (QUO-24): Turso Database.
//! It holds the Lua of the user, and what a client changes at run time through
//! `hl.config`, written as soon as its "ok" answer leaves. Between the two,
//! the last one to speak wins: what an injected Lua lays down anew takes the
//! place of what a tool had changed, and the rest stays.

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use kinesis_base::Base;
use serde_json::Value as Json;
use tracing::{info, warn};

use crate::configuration;
use crate::etat::Kinesis;
use crate::reglages::Reglages;

/// Opens the database. Without it, nothing of this session will be kept.
pub fn open(kinesis: &mut Kinesis) {
    let Some(chemin) = configuration::database_file() else {
        info!("ni HOME ni XDG_CONFIG_HOME : pas de base");
        return;
    };
    match open_at(&chemin) {
        Ok(base) => {
            info!("base ouverte : {}", chemin.display());
            kinesis.base = Some(base);
        }
        Err(erreur) => warn!("base ignorée, {} : {erreur:#}", chemin.display()),
    }
}

/// Opens this database, and creates its folder as needed.
pub fn open_at(chemin: &Path) -> anyhow::Result<Base> {
    if let Some(dossier) = chemin.parent() {
        std::fs::create_dir_all(dossier)?;
    }
    let base = Base::open(chemin)?;
    // A configuration can hold what is no one else's business. What was just
    // written is still in the journal of the database, beside it.
    let mut journal = chemin.as_os_str().to_owned();
    journal.push("-wal");
    for fichier in [chemin, Path::new(&journal)] {
        if fichier.exists() {
            std::fs::set_permissions(fichier, Permissions::from_mode(0o600))?;
        }
    }
    Ok(base)
}

/// The settings that do not say the same thing in the two: those the new Lua
/// lays down, or no longer lays down.
pub fn changed_settings(avant: &Reglages, apres: &Reglages) -> Vec<String> {
    let feuilles = |reglages: &Reglages| -> BTreeMap<String, Json> {
        leaves(&serde_json::to_value(reglages).unwrap_or(Json::Null), "")
            .into_iter()
            .collect()
    };
    let (avant, apres) = (feuilles(avant), feuilles(apres));
    let toutes: std::collections::BTreeSet<_> = avant.keys().chain(apres.keys()).collect();
    toutes
        .into_iter()
        .filter(|cle| avant.get(*cle) != apres.get(*cle))
        .cloned()
        .collect()
}

/// What a run-time `hl.config` has just changed: written to the database
/// before the answer leaves. Values are kept as Lua literals, the way
/// `hl.config` will read them back.
pub fn persist(kinesis: &mut Kinesis, avant: &Reglages) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let apres = serde_json::to_value(&kinesis.configuration.reglages).unwrap_or(Json::Null);
    let avant: BTreeMap<String, Json> =
        leaves(&serde_json::to_value(avant).unwrap_or(Json::Null), "")
            .into_iter()
            .collect();
    let mut ecrits = Vec::new();
    for (cle, apres) in leaves(&apres, "") {
        // What did not change is not written again.
        if avant.get(&cle) == Some(&apres) {
            continue;
        }
        let Some(nouvelle) = to_lua_literal(&apres) else {
            continue;
        };
        let ancienne = avant.get(&cle).and_then(to_lua_literal);
        ecrits.push((cle, ancienne, nouvelle));
    }
    if ecrits.is_empty() {
        return;
    }
    let references: Vec<_> = ecrits
        .iter()
        .map(|(cle, _, nouvelle)| (cle.as_str(), nouvelle.as_str()))
        .collect();
    if let Err(erreur) = base.write(&references) {
        warn!("réglages non écrits dans la base : {erreur}");
        return;
    }
    // The history follows: who, when, old and new value. An undo is not told,
    // it puts back what deserved it.
    if kinesis.annule {
        return;
    }
    let entrees: Vec<_> = ecrits
        .iter()
        .map(|(cle, ancienne, nouvelle)| (cle.clone(), ancienne.clone(), nouvelle.clone()))
        .collect();
    let qui = kinesis
        .qui_ecrit
        .unwrap_or_else(|| i64::from(rustix::process::getpid().as_raw_pid()));
    if let Err(erreur) = base.write_history(qui, &entrees) {
        warn!("historique non écrit : {erreur}");
    }
}

/// Undoes the last batch of writes: the old values take their place back, in
/// reverse order. Says what was undone, or why nothing undoes itself.
pub fn undo(kinesis: &mut Kinesis) -> anyhow::Result<String> {
    // Everything is read first: the database is rendered before the replay
    // takes it away.
    let lot_et_lignes = {
        let Some(base) = kinesis.base.as_ref() else {
            anyhow::bail!("pas de base ouverte");
        };
        let Some(lot) = base.latest_batch()? else {
            anyhow::bail!("rien à annuler");
        };
        let lignes = base.batch_rows(lot)?;
        (lot, lignes)
    };
    let (lot, lignes) = lot_et_lignes;
    let mut dits = Vec::new();
    kinesis.annule = true;
    for (cle, ancienne, _) in lignes.iter().rev() {
        let Some(lua) = to_config_call(cle, ancienne.as_deref().unwrap_or("nil")) else {
            continue;
        };
        let evaluation = kinesis.evaluate(&lua);
        if !evaluation.fautes.is_empty() {
            kinesis.annule = false;
            anyhow::bail!("{} : {}", cle, evaluation.fautes[0]);
        }
        dits.push(cle.clone());
    }
    kinesis.annule = false;
    if let Some(base) = &kinesis.base {
        base.forget_batch(lot)?;
    }
    Ok(dits.join(", "))
}

/// Writes the whole database as text into this file.
pub fn export(kinesis: &mut Kinesis, fichier: &std::path::Path) -> anyhow::Result<()> {
    let Some(base) = kinesis.base.as_ref() else {
        anyhow::bail!("pas de base ouverte");
    };
    let texte = base.to_text()?;
    std::fs::write(fichier, texte)?;
    Ok(())
}

/// Takes up a text database: written, then replayed into the session.
pub fn import(kinesis: &mut Kinesis, fichier: &std::path::Path) -> anyhow::Result<()> {
    let Some(base) = kinesis.base.as_ref() else {
        anyhow::bail!("pas de base ouverte");
    };
    let texte = std::fs::read_to_string(fichier)?;
    base.from_text(&texte)?;
    for ligne in texte.lines() {
        let Some((cle, litteral)) = ligne.split_once('=') else {
            continue;
        };
        let Some(lua) = to_config_call(cle.trim(), litteral.trim()) else {
            continue;
        };
        let evaluation = kinesis.evaluate(&lua);
        if !evaluation.fautes.is_empty() {
            warn!(
                "réglage importé mais refusé : {} : {}",
                cle.trim(),
                evaluation.fautes[0]
            );
        }
    }
    Ok(())
}

/// Replays what the database keeps, key by key.
pub fn reapply(kinesis: &mut Kinesis) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let lignes = match base.rows() {
        Ok(lignes) => lignes,
        Err(erreur) => {
            warn!("base de réglages illisible : {erreur}");
            return;
        }
    };
    let nombre = lignes.len();
    for (cle, litteral) in lignes {
        let Some(lua) = to_config_call(&cle, &litteral) else {
            warn!("clé ignorée dans la base : {cle}");
            continue;
        };
        let evaluation = kinesis.evaluate(&lua);
        if !evaluation.fautes.is_empty() {
            warn!(
                "réglage repris mais refusé : {cle} : {}",
                evaluation.fautes[0]
            );
        }
    }
    info!("réglages des outils repris : {nombre}");
}

/// The leaves of a JSON, by dotted path.
fn leaves(valeur: &Json, chemin: &str) -> Vec<(String, Json)> {
    match valeur {
        Json::Object(champs) => {
            let mut toutes = Vec::new();
            for (nom, champ) in champs {
                let chemin = if chemin.is_empty() {
                    nom.clone()
                } else {
                    format!("{chemin}.{nom}")
                };
                toutes.extend(leaves(champ, &chemin));
            }
            toutes
        }
        autre => vec![(chemin.to_owned(), autre.clone())],
    }
}

/// A JSON as a Lua literal: bare numbers and booleans, texts between quotes,
/// tables in braces.
fn to_lua_literal(valeur: &Json) -> Option<String> {
    Some(match valeur {
        Json::Null => return None,
        Json::Bool(vrai) => vrai.to_string(),
        Json::Number(nombre) => nombre.to_string(),
        Json::String(texte) => lua_string(texte),
        Json::Array(valeurs) => {
            let mut morceaux = Vec::new();
            for valeur in valeurs {
                morceaux.push(to_lua_literal(valeur)?);
            }
            format!("{{ {} }}", morceaux.join(", "))
        }
        Json::Object(champs) => {
            let mut morceaux = Vec::new();
            for (nom, champ) in champs {
                morceaux.push(format!(
                    "[{}] = {}",
                    lua_string(nom),
                    to_lua_literal(champ)?
                ));
            }
            format!("{{ {} }}", morceaux.join(", "))
        }
    })
}

/// A text as a Lua literal, quotes and escapes included.
fn lua_string(texte: &str) -> String {
    let mut litt = String::with_capacity(texte.len() + 2);
    litt.push('"');
    for lettre in texte.chars() {
        match lettre {
            '"' => litt.push_str("\\\""),
            '\\' => litt.push_str("\\\\"),
            '\n' => litt.push_str("\\n"),
            '\r' => litt.push_str("\\r"),
            '\t' => litt.push_str("\\t"),
            autre => litt.push(autre),
        }
    }
    litt.push('"');
    litt
}

/// `fenetres.bordure` and `11` as `kinesis.config({ ["fenetres"] = { ["bordure"] = 11 } })`:
/// the database keeps Kinesis keys, the replay goes through the same dialect.
fn to_config_call(cle: &str, litteral: &str) -> Option<String> {
    let mut lua = litteral.to_owned();
    for segment in cle.rsplit('.') {
        lua = format!("[{}] = {}", lua_string(segment), lua);
        lua = format!("{{ {lua} }}");
    }
    Some(format!("kinesis.config({lua})"))
}
