//! The universe of a monitor: how many screens it has, and how they stand on
//! the plan.
//!
//! Each monitor counts its screens from 1. The plan has one numbering for all:
//! a monitor takes a block of a hundred numbers, and a band of rows of its own
//! where no other monitor puts a screen.

use serde::{Deserialize, Serialize};

use crate::{Case, Numero, Sens};

/// The numbers a monitor has for itself: 1 to 99 for the first one, 101 to
/// 199 for the second.
pub const BLOC: Numero = 100;

/// The most screens a monitor may have.
pub const AU_PLUS: u32 = BLOC - 1;

/// How many screens a universe has when nothing says so.
pub const D_ORIGINE: u32 = 4;

/// The rows between two bands: far enough for no hand to drag the view from
/// one to the other.
const BANDE: i32 = 1000;

/// How the screens stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Forme {
    /// Side by side, on one row.
    #[default]
    Ligne,
    Grille,
    /// No screens: one plane without an edge, where every window floats and
    /// the view stops where it likes. Its numbers are places on it.
    Libre,
    /// A grid whose edges meet: one goes around it.
    Globe,
}

impl Forme {
    pub const TOUTES: [Self; 4] = [Self::Ligne, Self::Grille, Self::Libre, Self::Globe];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Ligne => "row",
            Self::Grille => "grid",
            Self::Libre => "pan",
            Self::Globe => "globe",
        }
    }

    #[must_use]
    pub fn from_name(nom: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|forme| forme.name() == nom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Univers {
    pub forme: Forme,
    /// How many screens, from 1 to [`AU_PLUS`]; on the plane without an
    /// edge, how many places.
    pub nombre: u32,
    /// The columns asked for; none, those that suit the number.
    pub colonnes: Option<u32>,
}

impl Default for Univers {
    fn default() -> Self {
        Self {
            forme: Forme::default(),
            nombre: D_ORIGINE,
            colonnes: None,
        }
    }
}

/// The block of this number, and its rank there from 0. None for the numbers
/// no monitor counts with.
#[must_use]
pub fn split(numero: Numero) -> Option<(u32, u32)> {
    let rang = (numero % BLOC).checked_sub(1)?;
    Some((numero / BLOC, rang))
}

/// The number of the screen of this rank, from 0, in this block.
#[must_use]
pub fn join(bloc: u32, rang: u32) -> Numero {
    bloc * BLOC + rang + 1
}

/// True for a cell of the band of this block.
#[must_use]
pub fn in_band(bloc: u32, case: Case) -> bool {
    (case.ligne - signed(bloc) * BANDE).abs() < BANDE / 2
}

fn signed(nombre: u32) -> i32 {
    i32::try_from(nombre).unwrap_or(i32::MAX)
}

impl Univers {
    /// How many screens stand on the plan: the plane without an edge is a
    /// single one.
    #[must_use]
    pub fn count(&self) -> u32 {
        if self.forme == Forme::Libre {
            1
        } else {
            self.places()
        }
    }

    /// How many numbers one goes to: the screens, or the places of the plane
    /// without an edge.
    #[must_use]
    pub fn places(&self) -> u32 {
        self.nombre.clamp(1, AU_PLUS)
    }

    #[must_use]
    pub fn columns(&self) -> u32 {
        let nombre = self.places();
        if self.forme == Forme::Ligne {
            return nombre;
        }
        let siennes = self.colonnes.unwrap_or(match self.forme {
            // A belt around the globe, as long as it holds.
            Forme::Globe if nombre <= 6 => nombre,
            Forme::Globe => nombre.div_ceil(2 + nombre / 20).max(6),
            _ => (1..=nombre).find(|c| c * c >= nombre).unwrap_or(1),
        });
        siennes.clamp(1, nombre)
    }

    #[must_use]
    pub fn rows(&self) -> u32 {
        self.places().div_ceil(self.columns())
    }

    /// Where the screen of this rank stands, from the first one. A place of
    /// the plane without an edge is where the screen of a grid would be.
    #[must_use]
    pub fn cell(&self, rang: u32) -> Case {
        let colonnes = self.columns();
        Case {
            colonne: signed(rang % colonnes),
            ligne: signed(rang / colonnes),
        }
    }

    /// The same, in the band of this block.
    #[must_use]
    pub fn cell_in(&self, bloc: u32, rang: u32) -> Case {
        self.cell(rang).offset(0, signed(bloc) * BANDE)
    }

    /// The rank of the screen that stands there, if one does.
    #[must_use]
    pub fn rank_at(&self, case: Case) -> Option<u32> {
        let colonne = u32::try_from(case.colonne).ok()?;
        let ligne = u32::try_from(case.ligne).ok()?;
        let rang = ligne.checked_mul(self.columns())?.checked_add(colonne)?;
        (colonne < self.columns() && rang < self.places()).then_some(rang)
    }

    /// The screen beside this one, and how many cells further. None at an
    /// edge; the globe has none, and steps over the places nothing fills.
    #[must_use]
    pub fn beside(&self, rang: u32, sens: Sens) -> Option<(u32, i32)> {
        let ici = self.cell(rang);
        let (dc, dl) = step(sens);
        if self.forme != Forme::Globe {
            return self.rank_at(ici.offset(dc, dl)).map(|rang| (rang, 1));
        }
        let (colonnes, lignes) = (signed(self.columns()), signed(self.rows()));
        (1..colonnes.max(lignes)).find_map(|pas| {
            let vise = Case {
                colonne: (ici.colonne + dc * pas).rem_euclid(colonnes),
                ligne: (ici.ligne + dl * pas).rem_euclid(lignes),
            };
            Some((self.rank_at(vise).filter(|autre| *autre != rang)?, pas))
        })
    }

    /// The rank so many screens further: the globe goes around, the others
    /// stop at the ends.
    #[must_use]
    pub fn further(&self, rang: u32, ecart: i32) -> u32 {
        let (nombre, vise) = (signed(self.places()), signed(rang).saturating_add(ecart));
        let vise = if self.forme == Forme::Globe {
            vise.rem_euclid(nombre)
        } else {
            vise.clamp(0, nombre - 1)
        };
        u32::try_from(vise).unwrap_or(0)
    }

    /// On the globe, the rank of the screen this cell repeats, seen from the
    /// one that stands there. None if nothing fills that place.
    #[must_use]
    pub fn across(&self, depuis: u32, ici: Case, case: Case) -> Option<u32> {
        let la = self.cell(depuis);
        let (dc, dl) = (case.colonne - ici.colonne, case.ligne - ici.ligne);
        self.rank_at(Case {
            colonne: (la.colonne + dc).rem_euclid(signed(self.columns())),
            ligne: (la.ligne + dl).rem_euclid(signed(self.rows())),
        })
    }

    /// On the globe, the cell of this rank closest to where it is seen from:
    /// the screens repeat themselves all around.
    #[must_use]
    pub fn nearest(&self, rang: u32, depuis: u32, case: Case) -> Case {
        let (la, ici) = (self.cell(rang), self.cell(depuis));
        let court = |ecart: i32, tour: i32| {
            let ecart = ecart.rem_euclid(tour);
            if ecart * 2 > tour {
                ecart - tour
            } else {
                ecart
            }
        };
        case.offset(
            court(la.colonne - ici.colonne, signed(self.columns())),
            court(la.ligne - ici.ligne, signed(self.rows())),
        )
    }
}

/// The cells one step goes through in this direction.
#[must_use]
pub fn step(sens: Sens) -> (i32, i32) {
    match sens {
        Sens::Gauche => (-1, 0),
        Sens::Droite => (1, 0),
        Sens::Haut => (0, -1),
        Sens::Bas => (0, 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn univers(forme: Forme, nombre: u32, colonnes: Option<u32>) -> Univers {
        Univers {
            forme,
            nombre,
            colonnes,
        }
    }

    #[test]
    fn a_number_says_its_monitor_and_its_rank() {
        assert_eq!(split(1), Some((0, 0)));
        assert_eq!(split(99), Some((0, 98)));
        assert_eq!(split(203), Some((2, 2)));
        assert_eq!(split(100), None);
        assert_eq!(split(0), None);
        for numero in (1..500).filter(|n| n % BLOC != 0) {
            let (bloc, rang) = split(numero).unwrap();
            assert_eq!(join(bloc, rang), numero);
        }
    }

    #[test]
    fn every_screen_has_its_cell() {
        for forme in Forme::TOUTES {
            assert_eq!(Forme::from_name(forme.name()), Some(forme));
            for nombre in 1..=AU_PLUS {
                for colonnes in [None, Some(1), Some(3), Some(200)] {
                    let u = univers(forme, nombre, colonnes);
                    for rang in 0..nombre {
                        assert_eq!(u.rank_at(u.cell(rang)), Some(rang), "{u:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_row_stops_at_its_ends_and_a_grid_at_its_edges() {
        let ligne = univers(Forme::Ligne, 3, Some(2));
        assert_eq!(ligne.beside(0, Sens::Gauche), None);
        assert_eq!(ligne.beside(0, Sens::Droite), Some((1, 1)));
        assert_eq!(ligne.beside(2, Sens::Droite), None);
        assert_eq!(ligne.beside(1, Sens::Bas), None);
        assert_eq!(ligne.further(1, 9), 2);
        // 0 1 2
        // 3 4
        let grille = univers(Forme::Grille, 5, None);
        assert_eq!(grille.columns(), 3);
        assert_eq!(grille.beside(1, Sens::Bas), Some((4, 1)));
        assert_eq!(grille.beside(2, Sens::Bas), None);
        assert_eq!(grille.beside(2, Sens::Droite), None);
    }

    #[test]
    fn one_goes_around_the_globe() {
        // 0 1 2
        // 3 4
        let globe = univers(Forme::Globe, 5, Some(3));
        assert_eq!(globe.beside(2, Sens::Droite), Some((0, 1)));
        assert_eq!(globe.beside(0, Sens::Haut), Some((3, 1)));
        // Over the place nothing fills.
        assert_eq!(globe.beside(4, Sens::Droite), Some((3, 2)));
        assert_eq!(globe.beside(2, Sens::Bas), None);
        assert_eq!(globe.further(4, 1), 0);
        assert_eq!(globe.further(0, -1), 4);
        assert_eq!(univers(Forme::Globe, 1, None).beside(0, Sens::Bas), None);
        // As many steps as screens, and one is back.
        let ceinture = univers(Forme::Globe, 6, None);
        let mut ici = 0;
        for _ in 0..6 {
            ici = ceinture.beside(ici, Sens::Droite).unwrap().0;
        }
        assert_eq!(ici, 0);
    }

    #[test]
    fn the_globe_shows_each_screen_where_it_is_closest() {
        let globe = univers(Forme::Globe, 6, None);
        let ici = Case {
            colonne: 11,
            ligne: 0,
        };
        // Rank 5 at column 11: rank 0 follows it, rank 4 precedes it.
        assert_eq!(globe.nearest(0, 5, ici).colonne, 12);
        assert_eq!(globe.nearest(4, 5, ici).colonne, 10);
        assert_eq!(globe.nearest(5, 5, ici), ici);
    }
}
