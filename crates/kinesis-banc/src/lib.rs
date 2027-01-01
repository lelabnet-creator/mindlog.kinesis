//! Kinesis's test bench.
//!
//! Hyprland serves as the oracle there: we play a scenario for it, take note
//! of what it does, and Kinesis will have to do the same.

mod fenetre;
mod isolement;
mod oracle;
mod scenario;
mod trace;

pub use fenetre::{Fenetre, Format, Humeur, Motif, Taille};
pub use isolement::{SESSION, confine};
pub use oracle::Oracle;
pub use scenario::{Action, Scenario};
pub use trace::{Adresses, Etape, Trace};
