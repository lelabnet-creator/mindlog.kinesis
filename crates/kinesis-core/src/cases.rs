//! Les cases du plan, et la vue qui s'y aimante.

use crate::Point;

/// Une case du plan. Les trous sont permis : rien n'oblige une case voisine
/// à être occupée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Case {
    pub colonne: i32,
    pub ligne: i32,
}

impl Case {
    /// La case atteinte en se décalant de `dc` colonnes et `dl` lignes.
    #[must_use]
    pub fn voisine(self, dc: i32, dl: i32) -> Self {
        Self {
            colonne: self.colonne.saturating_add(dc),
            ligne: self.ligne.saturating_add(dl),
        }
    }
}

/// La géométrie des cases : leur taille et l'écart qui les sépare.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub largeur: f64,
    pub hauteur: f64,
    pub ecart: f64,
}

impl Plan {
    /// Le coin haut gauche de cette case.
    #[must_use]
    pub fn origine(&self, case: Case) -> Point {
        Point {
            x: f64::from(case.colonne) * (self.largeur + self.ecart),
            y: f64::from(case.ligne) * (self.hauteur + self.ecart),
        }
    }

    /// Ce qui sépare le coin d'une case de celui d'une vue de cette taille
    /// centrée dessus : négatif si la vue est plus grande.
    #[must_use]
    pub fn marge(&self, (largeur, hauteur): (f64, f64)) -> Point {
        Point {
            x: (self.largeur - largeur) / 2.0,
            y: (self.hauteur - hauteur) / 2.0,
        }
    }

    /// Position de la caméra qui centre cette case dans une telle vue.
    #[must_use]
    pub fn cadrer(&self, case: Case, vue: (f64, f64)) -> Point {
        let (coin, marge) = (self.origine(case), self.marge(vue));
        Point {
            x: coin.x + marge.x,
            y: coin.y + marge.y,
        }
    }

    /// La case dont le coin est le plus proche de ce point : celle sur
    /// laquelle la vue s'aimante.
    #[must_use]
    pub fn plus_proche(&self, camera: Point) -> Case {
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
    fn une_case_cadree_est_la_plus_proche() {
        for colonne in -5..5 {
            for ligne in -5..5 {
                let case = Case { colonne, ligne };
                assert_eq!(PLAN.plus_proche(PLAN.origine(case)), case);
            }
        }
    }

    #[test]
    fn la_vue_bascule_a_mi_chemin() {
        let pas = PLAN.largeur + PLAN.ecart;
        let vers = |x| PLAN.plus_proche(Point { x, y: 0.0 }).colonne;
        assert_eq!(vers(pas * 0.49), 0);
        assert_eq!(vers(pas * 0.51), 1);
        assert_eq!(vers(-pas * 0.51), -1);
    }

    #[test]
    fn un_plan_vide_ne_divise_pas_par_zero() {
        let vide = Plan {
            largeur: 0.0,
            hauteur: 0.0,
            ecart: 0.0,
        };
        assert_eq!(
            vide.plus_proche(Point { x: 10.0, y: 10.0 }),
            Case::default()
        );
    }
}
