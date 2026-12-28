//! `kinesis.db`, the one place of the configuration (QUO-24): Turso Database.
//! It holds the Lua of the user, what the tools declare without Lua
//! ([`crate::declarations`]), and what a client changes at run time through
//! `hl.config`, written as soon as its "ok" answer leaves. For a setting,
//! the last one to speak wins: what an injected Lua lays down anew takes the
//! place of what a tool had changed, and the rest stays.

use std::collections::BTreeSet;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use kinesis_base::Base;
use kinesis_ipc::{Declaration, Espece};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::reglages::Reglages;
use crate::{configuration, declarations, domaines};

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
            kinesis.load_declarations();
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
    // No one holds it but us: who had to confirm these is gone, or Kinesis
    // fell while they waited.
    for lot in base.awaiting()? {
        warn!("changement jamais confirmé, repris : lot {lot}");
        base.revert(lot, &declarations::myself())?;
    }
    Ok(base)
}

/// The settings that do not say the same thing in the two: those the new Lua
/// lays down, or no longer lays down.
pub fn changed_settings(avant: &Reglages, apres: &Reglages) -> Vec<String> {
    let (avant, apres) = (avant.leaves(), apres.leaves());
    let toutes: BTreeSet<_> = avant.keys().chain(apres.keys()).collect();
    toutes
        .into_iter()
        .filter(|cle| avant.get(*cle) != apres.get(*cle))
        .cloned()
        .collect()
}

/// What a run-time `hl.config` has just changed: written to the database
/// before the answer leaves.
pub fn persist(kinesis: &mut Kinesis, avant: &Reglages) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let (avant, apres) = (avant.leaves(), kinesis.configuration.reglages.leaves());
    let changes: Vec<_> = apres
        .into_iter()
        .filter(|(cle, valeur)| avant.get(cle) != Some(valeur))
        .map(|(nom, valeur)| Declaration {
            espece: Espece::Reglage,
            nom,
            // A setting left to its default choice has nothing to keep.
            valeur: Some(valeur).filter(|valeur| !valeur.is_null()),
        })
        .collect();
    if changes.is_empty() {
        return;
    }
    let changes = declarations::to_base(&changes);
    match base.amend(&kinesis.writer(), "", &changes) {
        Ok(lot) => kinesis.announce_batch(&domaines::tell(lot)),
        Err(erreur) => warn!("réglages non écrits dans la base : {erreur}"),
    }
}

/// Lays the settings of the database over those of the Lua.
pub fn reapply(kinesis: &mut Kinesis) {
    let Some(base) = &kinesis.base else {
        return;
    };
    let declarees = match base.declarations() {
        Ok(lignes) => declarations::from_base(lignes),
        Err(erreur) => {
            warn!("la base est illisible : {erreur}");
            return;
        }
    };
    let avant = kinesis.configuration.reglages.clone();
    let mut nombre = 0;
    for declaree in declarees {
        let (Espece::Reglage, Some(valeur)) = (declaree.espece, declaree.valeur) else {
            continue;
        };
        nombre += 1;
        let reglages = &mut kinesis.configuration.reglages;
        if let Err(erreur) = reglages.lay(&declaree.nom, valeur) {
            warn!("la base règle {}, laissé de côté : {erreur}", declaree.nom);
        }
    }
    for avis in kinesis.sync_configuration(&avant) {
        warn!("{avis}");
    }
    info!("réglages des outils repris : {nombre}");
}
