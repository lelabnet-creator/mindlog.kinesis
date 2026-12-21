//! Le plan de Kinesis, sans rien savoir de Wayland.
//!
//! Le plan est sans limites et découpé en cases de même taille. Un écran
//! virtuel occupe une case et range ses fenêtres ; la vue est une caméra posée
//! sur le plan, dont la position est le coin haut gauche de ce qu'elle montre.

#![forbid(unsafe_code)]

mod cases;
mod ecran;
mod geometrie;
mod monde;
pub mod tuiles;
mod voisinage;

pub use cases::{Case, Plan};
pub use ecran::{Ecran, Etat, Plein, Pose};
pub use geometrie::{Marges, Point, Rect, Sens};
pub use monde::{Monde, Numero, Posee, Visee};
pub use voisinage::{Candidate, voisine};

/// Une fenêtre, désignée par un numéro que le compositeur lui donne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fenetre(pub u64);
