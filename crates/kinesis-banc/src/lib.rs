//! Le banc d'essai de Kinesis.
//!
//! Hyprland y sert d'oracle : on lui joue un scénario, on note ce qu'il fait,
//! et Kinesis devra faire de même.

mod fenetre;
mod isolement;
mod oracle;
mod scenario;
mod trace;

pub use fenetre::{Fenetre, Taille};
pub use isolement::{SESSION, enfermer};
pub use oracle::Oracle;
pub use scenario::{Action, Scenario};
pub use trace::{Adresses, Etape, Trace};
