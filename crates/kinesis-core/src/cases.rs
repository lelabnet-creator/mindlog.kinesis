//! The cells of the plan, and the view that snaps onto them.

use crate::Point;
use serde::{Deserialize, Serialize};

/// A cell of the plan. Holes are allowed: nothing forces a neighboring cell
/// to be occupied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Case {
    pub colonne: i32,
    pub ligne: i32,
}

impl Case {
    /// The cell reached by shifting `dc` columns and `dl` rows.
    #[must_use]
    pub fn offset(self, dc: i32, dl: i32) -> Self {
        Self {
            colonne: self.colonne.saturating_add(dc),
            ligne: self.ligne.saturating_add(dl),
        }
    }
}

/// The geometry of the cells: their size and the gap between them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub largeur: f64,
    pub hauteur: f64,
    pub ecart: f64,
}

impl Plan {
    /// The top-left corner of this cell.
    #[must_use]
    pub fn origin(&self, case: Case) -> Point {
        Point {
            x: f64::from(case.colonne) * (self.largeur + self.ecart),
            y: f64::from(case.ligne) * (self.hauteur + self.ecart),
        }
    }

    /// What separates the corner of a cell from that of a view of this size
    /// centered on it: negative if the view is larger.
    #[must_use]
    pub fn margin(&self, (largeur, hauteur): (f64, f64)) -> Point {
        Point {
            x: (self.largeur - largeur) / 2.0,
            y: (self.hauteur - hauteur) / 2.0,
        }
    }

    /// The camera position that centers this cell in such a view.
    #[must_use]
    pub fn frame_of(&self, case: Case, vue: (f64, f64)) -> Point {
        let (coin, marge) = (self.origin(case), self.margin(vue));
        Point {
            x: coin.x + marge.x,
            y: coin.y + marge.y,
        }
    }

    /// The cell whose corner is closest to this point: the one the view
    /// snaps onto.
    #[must_use]
    pub fn closest(&self, camera: Point) -> Case {
        let indice = |position: f64, pas: f64| {
            if pas > 0.0 {
                (position / pas).round() as i32
            } else {
                0
            }
        };
        Case {
            colonne: indice(camera.x, self.largeur + self.ecart),
            ligne: indice(camera.y, self.hauteur + self.ecart),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: Plan = Plan {
        largeur: 1280.0,
        hauteur: 800.0,
        ecart: 120.0,
    };

    #[test]
    fn a_framed_cell_is_the_closest() {
        for colonne in -5..5 {
            for ligne in -5..5 {
                let case = Case { colonne, ligne };
                assert_eq!(PLAN.closest(PLAN.origin(case)), case);
            }
        }
    }

    #[test]
    fn the_view_switches_halfway() {
        let pas = PLAN.largeur + PLAN.ecart;
        let vers = |x| PLAN.closest(Point { x, y: 0.0 }).colonne;
        assert_eq!(vers(pas * 0.49), 0);
        assert_eq!(vers(pas * 0.51), 1);
        assert_eq!(vers(-pas * 0.51), -1);
    }

    #[test]
    fn an_empty_plan_does_not_divide_by_zero() {
        let vide = Plan {
            largeur: 0.0,
            hauteur: 0.0,
            ecart: 0.0,
        };
        assert_eq!(vide.closest(Point { x: 10.0, y: 10.0 }), Case::default());
    }
}
