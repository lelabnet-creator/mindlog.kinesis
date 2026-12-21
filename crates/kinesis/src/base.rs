//! La base des réglages que les outils écrivent : Turso Database, à côté de la
//! configuration. Ce qu'un client change à l'exécution par `hl.config` y est
//! écrit dès sa réponse « ok », et repris au démarrage suivant. La
//! configuration en Lua reste la source de ce qu'elle écrit : un rechargement
//! l'emporte, la base reprendra au démarrage d'après ce qu'elle retient.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kinesis_base::Base;
use serde_json::Value as Json;
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::reglages::Reglages;

/// Ouvre la base, à côté du fichier de configuration.
pub fn ouvrir(kinesis: &mut Kinesis) {
    let Some(fichier) = crate::configuration::fichier() else {
        info!("pas de configuration nommée : pas de base de réglages");
        return;
    };
    let chemin: PathBuf = fichier.parent().unwrap_or(&fichier).join("reglages.db");
    match Base::ouvrir(&chemin) {
        Ok(base) => {
            info!("base de réglages ouverte : {}", chemin.display());
            kinesis.base = Some(base);
        }
        Err(erreur) => warn!("base de réglages ignorée : {erreur}"),
    }
}

/// Ce qu'un `hl.config` d'exécution vient de changer : écrit dans la base
/// avant que la réponse ne parte. Les valeurs sont gardées en littéraux Lua,
/// tels que `hl.config` les reprendra.
pub fn persister(kinesis: &mut Kinesis, avant: &Reglages) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let apres = serde_json::to_value(&kinesis.configuration.reglages).unwrap_or(Json::Null);
    let avant: BTreeMap<String, Json> =
        feuilles(&serde_json::to_value(avant).unwrap_or(Json::Null), "")
            .into_iter()
            .collect();
    let mut ecrits = Vec::new();
    for (cle, apres) in feuilles(&apres, "") {
        // Ce qui n'a pas changé ne se réécrit pas.
        if avant.get(&cle) == Some(&apres) {
            continue;
        }
        let Some(nouvelle) = en_lua(&apres) else {
            continue;
        };
        let ancienne = avant.get(&cle).and_then(en_lua);
        ecrits.push((cle, ancienne, nouvelle));
    }
    if ecrits.is_empty() {
        return;
    }
    let references: Vec<_> = ecrits
        .iter()
        .map(|(cle, _, nouvelle)| (cle.as_str(), nouvelle.as_str()))
        .collect();
    if let Err(erreur) = base.ecrire(&references) {
        warn!("réglages non écrits dans la base : {erreur}");
        return;
    }
    // L'historique suit : qui, quand, ancienne et nouvelle valeur. Une
    // annulation ne se raconte pas, elle remet ce qui l'a mérité.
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
    if let Err(erreur) = base.ecrire_historique(qui, &entrees) {
        warn!("historique non écrit : {erreur}");
    }
}

/// Annule le dernier lot d'écritures : les anciennes valeurs reprennent leur
/// place, dans l'ordre inverse. Dit ce qui a été annulé, ou pourquoi rien ne
/// s'annule.
pub fn annuler(kinesis: &mut Kinesis) -> anyhow::Result<String> {
    // Tout se lit d'abord : la base est rendue avant que le rejeu ne l'ôte.
    let lot_et_lignes = {
        let Some(base) = kinesis.base.as_ref() else {
            anyhow::bail!("pas de base ouverte");
        };
        let Some(lot) = base.dernier_lot()? else {
            anyhow::bail!("rien à annuler");
        };
        let lignes = base.lignes_du_lot(lot)?;
        (lot, lignes)
    };
    let (lot, lignes) = lot_et_lignes;
    let mut dits = Vec::new();
    kinesis.annule = true;
    for (cle, ancienne, _) in lignes.iter().rev() {
        let Some(lua) = en_config(cle, ancienne.as_deref().unwrap_or("nil")) else {
            continue;
        };
        let evaluation = kinesis.evaluer(&lua);
        if !evaluation.fautes.is_empty() {
            kinesis.annule = false;
            anyhow::bail!("{} : {}", cle, evaluation.fautes[0]);
        }
        dits.push(cle.clone());
    }
    kinesis.annule = false;
    if let Some(base) = &kinesis.base {
        base.oublier_lot(lot)?;
    }
    Ok(dits.join(", "))
}

/// Écrit toute la base en texte dans ce fichier.
pub fn exporter(kinesis: &mut Kinesis, fichier: &std::path::Path) -> anyhow::Result<()> {
    let Some(base) = kinesis.base.as_ref() else {
        anyhow::bail!("pas de base ouverte");
    };
    let texte = base.en_texte()?;
    std::fs::write(fichier, texte)?;
    Ok(())
}

/// Reprend une base texte : écrite, puis rejouée dans la session.
pub fn importer(kinesis: &mut Kinesis, fichier: &std::path::Path) -> anyhow::Result<()> {
    let Some(base) = kinesis.base.as_ref() else {
        anyhow::bail!("pas de base ouverte");
    };
    let texte = std::fs::read_to_string(fichier)?;
    base.de_texte(&texte)?;
    for ligne in texte.lines() {
        let Some((cle, litteral)) = ligne.split_once('=') else {
            continue;
        };
        let Some(lua) = en_config(cle.trim(), litteral.trim()) else {
            continue;
        };
        let evaluation = kinesis.evaluer(&lua);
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

/// Rejoue ce que la base retient, clé à clé.
pub fn reappliquer(kinesis: &mut Kinesis) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let lignes = match base.lignes() {
        Ok(lignes) => lignes,
        Err(erreur) => {
            warn!("base de réglages illisible : {erreur}");
            return;
        }
    };
    let nombre = lignes.len();
    for (cle, litteral) in lignes {
        let Some(lua) = en_config(&cle, &litteral) else {
            warn!("clé ignorée dans la base : {cle}");
            continue;
        };
        let evaluation = kinesis.evaluer(&lua);
        if !evaluation.fautes.is_empty() {
            warn!(
                "réglage repris mais refusé : {cle} : {}",
                evaluation.fautes[0]
            );
        }
    }
    info!("réglages des outils repris : {nombre}");
}

/// Les feuilles d'un JSON, par chemin en pointés.
fn feuilles(valeur: &Json, chemin: &str) -> Vec<(String, Json)> {
    match valeur {
        Json::Object(champs) => {
            let mut toutes = Vec::new();
            for (nom, champ) in champs {
                let chemin = if chemin.is_empty() {
                    nom.clone()
                } else {
                    format!("{chemin}.{nom}")
                };
                toutes.extend(feuilles(champ, &chemin));
            }
            toutes
        }
        autre => vec![(chemin.to_owned(), autre.clone())],
    }
}

/// Un JSON en littéral Lua : nombres et booléens nus, textes entre guillemets,
/// tables en accolades.
fn en_lua(valeur: &Json) -> Option<String> {
    Some(match valeur {
        Json::Null => return None,
        Json::Bool(vrai) => vrai.to_string(),
        Json::Number(nombre) => nombre.to_string(),
        Json::String(texte) => texte_lua(texte),
        Json::Array(valeurs) => {
            let mut morceaux = Vec::new();
            for valeur in valeurs {
                morceaux.push(en_lua(valeur)?);
            }
            format!("{{ {} }}", morceaux.join(", "))
        }
        Json::Object(champs) => {
            let mut morceaux = Vec::new();
            for (nom, champ) in champs {
                morceaux.push(format!("[{}] = {}", texte_lua(nom), en_lua(champ)?));
            }
            format!("{{ {} }}", morceaux.join(", "))
        }
    })
}

/// Un texte en littéral Lua, guillemets et échappements compris.
fn texte_lua(texte: &str) -> String {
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

/// `fenetres.bordure` et `11` en `kinesis.config({ ["fenetres"] = { ["bordure"] = 11 } })` :
/// la base retient les clés de Kinesis, le rejeu passe par le même dialecte.
fn en_config(cle: &str, litteral: &str) -> Option<String> {
    let mut lua = litteral.to_owned();
    for segment in cle.rsplit('.') {
        lua = format!("[{}] = {}", texte_lua(segment), lua);
        lua = format!("{{ {lua} }}");
    }
    Some(format!("kinesis.config({lua})"))
}
