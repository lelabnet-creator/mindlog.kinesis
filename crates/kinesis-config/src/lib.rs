//! The configuration in Lua.
//!
//! [`Moteur`] runs a configuration and hands each `hl.*` or `kinesis.*` call
//! back to its host. [`Controle`] says what Hyprland would think of each one.

mod controle;
mod formes;
mod moteur;
pub mod options;
pub mod procedures;
mod valeur;

use std::path::PathBuf;

pub use controle::{
    Controle, Faute, events, flat_keys, is_known_key, normalize, read_setting, settings,
};
pub use formes::words;
pub use moteur::{Hote, Moteur, Pouvoir, RAPPEL};
pub use procedures::Procedure;
pub use valeur::{Appel, Valeur};

#[doc(hidden)]
pub const PRELUDE: &str = include_str!("prelude.lua");
/// The functions of Hyprland 0.57.2's `hl.*` API, one per line.
pub const NOMS: &str = include_str!("noms.txt");
/// The ones Kinesis adds. The zoom dispatchers are ours (A11Y-1): Hyprland
/// drives its magnifier by `cursor.zoom_factor` and a pinch gesture, and
/// knows no dispatcher for it — they stay out of `NOMS`, whose every name
/// the duel of the verdicts plays against the real Hyprland.
const PROPRES: &str = "kinesis.config\nkinesis.get_config\nkinesis.dsp.pan\nkinesis.dsp.zoom_in\nkinesis.dsp.zoom_out\nkinesis.dsp.scale\nkinesis.dsp.atlas\nkinesis.dsp.minimap\nkinesis.dsp.release_pointer\nkinesis.dsp.bookmark.save\nkinesis.dsp.bookmark.go\nkinesis.dsp.bookmark.forget\nkinesis.dsp.window.sleep\nkinesis.dsp.window.wake\nkinesis.dsp.window.anchor\nkinesis.dsp.workspace.beside\nkinesis.dsp.workspace.layout\nkinesis.dsp.workspace.set_here\nkinesis.get_islands\nkinesis.dsp.island.create\nkinesis.dsp.island.join\nkinesis.dsp.island.leave\nkinesis.dsp.island.rename\nkinesis.dsp.island.color\nkinesis.dsp.island.dissolve\nkinesis.dsp.island.move\nkinesis.dsp.island.resize\nkinesis.dsp.island.center\nkinesis.dsp.island.layout\nkinesis.dsp.island.focus\nkinesis.dsp.island.save\nkinesis.dsp.island.restore\nkinesis.dsp.island.forget\nkinesis.dsp.island.drag";

/// Is this one of the functions Kinesis adds?
pub fn is_own_call(nom: &str) -> bool {
    PROPRES.lines().any(|connu| connu == nom)
}

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("{}", .0.display())]
    Fichier(PathBuf, #[source] std::io::Error),
    /// With the place where it was cut short, when known: "file:line:".
    #[error("{0}la configuration tourne sans fin ou remplit la mémoire")]
    Interrompue(String),
    /// Lua's message, with the file and the line.
    #[error("{0}")]
    Lua(String),
}

/// What the API answers at startup, when there is not yet a window or a
/// monitor to describe.
pub fn at_rest(nom: &str) -> Valeur {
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
