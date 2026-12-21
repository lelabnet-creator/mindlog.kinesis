//! La configuration Lua de Kinesis : son chargement, et ce qu'elle demande.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use kinesis_config::{Appel, Erreur, Hote, Moteur, Pouvoir, Valeur, au_repos};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::reglages::Reglages;

/// Variable d'environnement qui nomme la configuration.
pub const VARIABLE: &str = "KINESIS_CONFIG";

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

/// Ce qu'une configuration construit. Rien n'est appliqué avant la fin : une
/// faute laisse l'ancienne en place.
#[derive(Default)]
struct Chargement {
    reglages: Reglages,
}

impl Hote for Chargement {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        match appel.nom.as_str() {
            "kinesis.config" => {
                self.reglages.appliquer(premier)?;
                Ok(Valeur::Rien)
            }
            "kinesis.get_config" => {
                let chemin = premier.texte().ok_or("le nom d'un réglage est attendu")?;
                self.reglages.lire(chemin)
            }
            "print" => {
                info!("{} : {:?}", appel.fichier.display(), appel.arguments);
                Ok(Valeur::Rien)
            }
            // Une action ne fait rien tant qu'on ne la lance pas.
            nom if nom.starts_with("hl.dsp.") => Ok(Valeur::Rien),
            nom => {
                let (fichier, ligne) = (appel.fichier.display(), appel.ligne);
                warn!("{fichier}:{ligne}: {nom} n'est pas encore appliqué");
                Ok(au_repos(nom))
            }
        }
    }
}

/// Surveille la configuration : lue au départ, puis à chaque changement de l'un
/// de ses fichiers.
pub fn surveiller(boucle: &EventLoop<'static, Kinesis>) -> Result<()> {
    let Some(fichier) = fichier() else {
        return Ok(());
    };
    let mut lus = vec![fichier.clone()];
    let mut vus = None;
    boucle
        .handle()
        .insert_source(Timer::immediate(), move |_, (), kinesis| {
            let dates = dates(&lus);
            if vus.as_ref() != Some(&dates) && fichier.exists() {
                lus = kinesis.configurer_avec(&fichier);
                vus = Some(self::dates(&lus));
            }
            TimeoutAction::ToDuration(Duration::from_millis(200))
        })
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

fn dates(fichiers: &[PathBuf]) -> Vec<Option<SystemTime>> {
    let date = |fichier: &PathBuf| std::fs::metadata(fichier).ok()?.modified().ok();
    fichiers.iter().map(date).collect()
}

impl Kinesis {
    /// Charge une configuration et l'applique, si elle est sans faute. Rend les
    /// fichiers dont elle dépend.
    fn configurer_avec(&mut self, fichier: &Path) -> Vec<PathBuf> {
        let mut lus = vec![fichier.to_owned()];
        let mut chargement = Chargement::default();
        let charge = Moteur::new(Pouvoir::Entier).and_then(|mut moteur| {
            let charge = moteur.charger(fichier, &mut chargement);
            lus.extend(moteur.fichiers());
            charge.map(|()| moteur)
        });
        match charge {
            Ok(moteur) => {
                self.moteur = Some(moteur);
                info!("configuration appliquée");
                if chargement.reglages != self.reglages {
                    self.regler(chargement.reglages);
                }
            }
            Err(erreur) => {
                // Les derniers réglages valides restent.
                let cause = match &erreur {
                    Erreur::Fichier(_, cause) => format!(" : {cause}"),
                    _ => String::new(),
                };
                warn!("configuration ignorée : {erreur}{cause}");
            }
        }
        lus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La configuration livrée dit les réglages d'origine, tous.
    #[test]
    fn la_configuration_livree_reprend_les_reglages_d_origine() {
        struct Livree(Valeur);
        impl Hote for Livree {
            fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
                assert_eq!(appel.nom, "kinesis.config");
                self.0 = appel.arguments[0].clone();
                Ok(Valeur::Rien)
            }
        }
        let fichier = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kinesis.lua");
        let mut livree = Livree(Valeur::Rien);
        let mut moteur = Moteur::new(Pouvoir::Entier).unwrap();
        moteur.charger(&fichier, &mut livree).unwrap();

        let mut reglages = Reglages::default();
        reglages.appliquer(&livree.0).unwrap();
        assert_eq!(reglages, Reglages::default());
        let origine = serde_json::to_value(&reglages).unwrap();
        for (groupe, contenu) in origine.as_object().unwrap() {
            for (nom, valeur) in contenu.as_object().unwrap() {
                let dite = livree.0.champ(groupe).and_then(|g| g.champ(nom));
                assert!(dite.is_some() || valeur.is_null(), "{groupe}.{nom} manque");
            }
        }
    }
}
