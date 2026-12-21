//! La configuration en Lua.
//!
//! [`Moteur`] exécute une configuration et remet chaque appel `hl.*` ou
//! `kinesis.*` à son hôte. [`Controle`] dit de chacun ce qu'en dirait Hyprland.

mod controle;
mod formes;
mod moteur;
pub mod options;
mod valeur;

use std::path::PathBuf;

pub use controle::{
    Controle, Faute, cle_connue, cles, evenements, lire_un_reglage, normaliser, reglages,
};
pub use formes::mots;
pub use moteur::{Hote, Moteur, Pouvoir};
pub use valeur::{Appel, Valeur};

#[doc(hidden)]
pub const PRELUDE: &str = include_str!("prelude.lua");
/// Les fonctions de l'API `hl.*` d'Hyprland 0.57.2, une par ligne.
pub const NOMS: &str = include_str!("noms.txt");
/// Celles que Kinesis ajoute.
const PROPRES: &str = "kinesis.config\nkinesis.get_config\nkinesis.dsp.pan";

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
