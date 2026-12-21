//! La configuration en Lua.
//!
//! [`Moteur`] exécute une configuration et remet chaque appel `hl.*` ou
//! `kinesis.*` à son hôte. [`charger`] en rend seulement la liste, sans rien
//! appliquer ni toucher à la machine.

mod moteur;
mod valeur;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub use moteur::{Hote, Moteur, Pouvoir};
pub use valeur::{Appel, Valeur};

#[doc(hidden)]
pub const PRELUDE: &str = include_str!("prelude.lua");
/// Les fonctions de l'API `hl.*` d'Hyprland 0.57.2, une par ligne.
pub const NOMS: &str = include_str!("noms.txt");
/// Celles que Kinesis ajoute.
const PROPRES: &str = "kinesis.config\nkinesis.get_config\nkinesis.dsp.pan";
/// Les réglages que `hl.config` accepte, dans Hyprland 0.57.2.
pub const CLES: &str = include_str!("cles.txt");
/// Les événements que `hl.on` accepte.
pub const EVENEMENTS: &str = include_str!("evenements.txt");

/// Vrai si `hl.config` accepte ce réglage.
pub fn cle_connue(cle: &str) -> bool {
    CLES.lines().any(|connue| connue == cle)
}

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("{}", .0.display())]
    Fichier(PathBuf, #[source] std::io::Error),
    /// Avec le lieu où elle a été coupée, s'il est connu : « fichier:ligne: ».
    #[error("{0}la configuration tourne sans fin ou remplit la mémoire")]
    Interrompue(String),
    /// Le message de Lua, avec le fichier et la ligne.
    #[error("{0}")]
    Lua(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Configuration {
    pub appels: Vec<Appel>,
    /// Les rappels qui ont échoué, joués hors de toute session.
    pub erreurs: Vec<String>,
}

/// Un appel que Kinesis n'applique pas encore.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manque {
    pub nom: String,
    /// Les champs utilisés, ou les réglages pour `hl.config`.
    pub champs: BTreeSet<String>,
    pub lieux: Vec<(PathBuf, u32)>,
}

impl Configuration {
    /// Les appels absents de `geres`, regroupés par nom.
    pub fn non_geres(&self, geres: &[&str]) -> Vec<Manque> {
        let mut manques = BTreeMap::<&str, Manque>::new();
        for appel in &self.appels {
            if geres.contains(&appel.nom.as_str()) {
                continue;
            }
            let manque = manques.entry(&appel.nom).or_default();
            manque.nom.clone_from(&appel.nom);
            manque.lieux.push((appel.fichier.clone(), appel.ligne));
            for argument in &appel.arguments {
                champs(argument, "", appel.nom == "hl.config", &mut manque.champs);
            }
        }
        manques.into_values().collect()
    }
}

/// Les champs nommés d'une table ; avec `profond`, le chemin de chaque feuille.
fn champs(valeur: &Valeur, prefixe: &str, profond: bool, trouves: &mut BTreeSet<String>) {
    let Valeur::Table(paires) = valeur else {
        return;
    };
    for (cle, contenu) in paires {
        let Valeur::Texte(cle) = cle else { continue };
        let chemin = format!("{prefixe}{cle}");
        if matches!(contenu, Valeur::Table(paires) if paires.is_empty()) {
            continue;
        }
        let nommee = matches!(contenu, Valeur::Table(paires)
            if paires.iter().any(|(cle, _)| matches!(cle, Valeur::Texte(_))));
        if profond && nommee {
            champs(contenu, &format!("{chemin}."), true, trouves);
        } else {
            trouves.insert(chemin);
        }
    }
}

/// Exécute une configuration Hyprland et rend ses appels, sans rien appliquer.
pub fn charger(fichier: &Path) -> Result<Configuration, Erreur> {
    let mut moteur = Moteur::new(Pouvoir::Aucun)?;
    let mut releve = Releve::default();
    moteur.charger(fichier, &mut releve)?;
    let mut configuration = Configuration::default();
    // Les rappels en déclarent parfois d'autres, qu'on ne joue pas.
    for fonction in std::mem::take(&mut releve.fonctions) {
        match moteur.rappeler(fonction, &[], &mut releve) {
            Ok(_) => {}
            Err(Erreur::Lua(erreur)) => configuration.erreurs.push(erreur),
            Err(erreur) => return Err(erreur),
        }
    }
    configuration.appels = releve.appels;
    Ok(configuration)
}

/// L'hôte de la vérification : il note et répond comme au démarrage.
#[derive(Default)]
struct Releve {
    appels: Vec<Appel>,
    fonctions: Vec<u64>,
}

impl Hote for Releve {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        for argument in &appel.arguments {
            fonctions(argument, &mut self.fonctions);
        }
        self.appels.push(appel.clone());
        Ok(au_repos(&appel.nom))
    }
}

fn fonctions(valeur: &Valeur, trouvees: &mut Vec<u64>) {
    match valeur {
        Valeur::Fonction(numero) if !trouvees.contains(numero) => trouvees.push(*numero),
        Valeur::Table(paires) => {
            for (_, contenu) in paires {
                fonctions(contenu, trouvees);
            }
        }
        _ => {}
    }
}

/// Ce que répond l'API au démarrage, quand il n'y a encore ni fenêtre ni écran
/// à décrire.
pub fn au_repos(nom: &str) -> Valeur {
    let liste =
        matches!(
            nom,
            "hl.get_workspace_windows" | "hl.get_loaded_plugins" | "hl.notification.get"
        ) || (nom.starts_with("hl.get_") && nom.ends_with('s') && nom != "hl.get_cursor_pos");
    match nom {
        "hl.version" => "0.57.2".into(),
        _ if liste => Valeur::Table(Vec::new()),
        _ => Valeur::Rien,
    }
}
