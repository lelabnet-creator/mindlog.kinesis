//! The plan of Kinesis, knowing nothing about Wayland.
//!
//! The plan is boundless and divided into cells of equal size. A virtual
//! screen occupies a cell and keeps its windows in order; the view is a
//! camera resting on the plan, whose position is the top-left corner of
//! what it shows.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub mod acceleration;
mod cases;
mod ecran;
mod geometrie;
mod grappes;
mod monde;
pub mod tuiles;
pub mod univers;
mod voisinage;

pub use cases::{Case, Plan};
pub use ecran::{Choix, Ecran, Etat, GesteIlot, IlotGarde, IlotVu, Plein, Pose, Teinte};
pub use geometrie::{Marges, Point, Rect, Sens};
pub use grappes::{Guide, ReglesLibre, Vue};
pub use monde::{Ancre, Favori, Monde, Numero, Posee, Venue, Visee};
pub use voisinage::{Candidate, neighbor};

/// A window, designated by a number the compositor gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Fenetre(pub u64);
