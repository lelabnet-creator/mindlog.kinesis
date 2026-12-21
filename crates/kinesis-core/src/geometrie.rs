//! Points, rectangles, marges et sens.

/// Un point du plan, en pixels logiques.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Un rectangle : son coin haut gauche, sa largeur et sa hauteur.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub l: f64,
    pub h: f64,
}

/// Un sens de déplacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sens {
    Gauche,
    Droite,
    Haut,
    Bas,
}

impl Sens {
    /// Vrai pour haut et bas.
    #[must_use]
    pub fn vertical(self) -> bool {
        matches!(self, Self::Haut | Self::Bas)
    }

    #[must_use]
    pub fn oppose(self) -> Self {
        match self {
            Self::Gauche => Self::Droite,
            Self::Droite => Self::Gauche,
            Self::Haut => Self::Bas,
            Self::Bas => Self::Haut,
        }
    }

    /// Vrai pour gauche et haut : vers le début de l'axe.
    #[must_use]
    pub fn recule(self) -> bool {
        matches!(self, Self::Gauche | Self::Haut)
    }
}

/// Une épaisseur par côté.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Marges {
    pub haut: f64,
    pub droite: f64,
    pub bas: f64,
    pub gauche: f64,
}

impl From<f64> for Marges {
    fn from(epaisseur: f64) -> Self {
        Self {
            haut: epaisseur,
            droite: epaisseur,
            bas: epaisseur,
            gauche: epaisseur,
        }
    }
}

/// Deux bords se touchent à moins de deux pixels.
pub(crate) fn colle(a: f64, b: f64) -> bool {
    (a - b).abs() < 2.0
}

impl Rect {
    #[must_use]
    pub const fn new(x: f64, y: f64, l: f64, h: f64) -> Self {
        Self { x, y, l, h }
    }

    #[must_use]
    pub fn droite(&self) -> f64 {
        self.x + self.l
    }

    #[must_use]
    pub fn bas(&self) -> f64 {
        self.y + self.h
    }

    #[must_use]
    pub fn milieu(&self) -> Point {
        Point {
            x: self.x + self.l / 2.0,
            y: self.y + self.h / 2.0,
        }
    }

    /// Le rectangle au pixel : ce sont ses bords qu'on arrondit, pas sa
    /// taille, pour que deux voisins se touchent toujours.
    #[must_use]
    pub fn au_pixel(&self) -> Self {
        let (x, y) = (self.x.round(), self.y.round());
        Self {
            x,
            y,
            l: self.droite().round() - x,
            h: self.bas().round() - y,
        }
    }

    /// Le rectangle sans ses marges, jamais plus petit que rien.
    #[must_use]
    pub fn sans(&self, marges: Marges) -> Self {
        Self {
            x: self.x + marges.gauche,
            y: self.y + marges.haut,
            l: (self.l - marges.gauche - marges.droite).max(0.0),
            h: (self.h - marges.haut - marges.bas).max(0.0),
        }
    }

    #[must_use]
    pub fn decale(&self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }

    /// Un rectangle de cette taille, posé sur ce milieu.
    #[must_use]
    pub fn autour(milieu: Point, l: f64, h: f64) -> Self {
        Self::new(milieu.x - l / 2.0, milieu.y - h / 2.0, l, h)
    }

    /// Le même, ramené dans `cadre`. S'il n'y tient pas, son coin haut gauche
    /// reste visible : c'est là qu'est le début d'un dialogue.
    #[must_use]
    pub fn dans(&self, cadre: &Self) -> Self {
        Self {
            x: self.x.min(cadre.droite() - self.l).max(cadre.x),
            y: self.y.min(cadre.bas() - self.h).max(cadre.y),
            ..*self
        }
    }

    #[must_use]
    pub fn contient(&self, point: Point) -> bool {
        point.x >= self.x && point.x < self.droite() && point.y >= self.y && point.y < self.bas()
    }

    /// Le carré de la distance d'un point au rectangle, nulle dedans.
    #[must_use]
    pub fn distance2(&self, point: Point) -> f64 {
        let dx = (self.x - point.x).max(point.x - self.droite()).max(0.0);
        let dy = (self.y - point.y).max(point.y - self.bas()).max(0.0);
        dx * dx + dy * dy
    }

    /// Les bords collés à ceux d'un autre : gauche, haut, droite, bas.
    pub(crate) fn bords_colles(&self, autre: &Self) -> [bool; 4] {
        [
            colle(self.x, autre.x),
            colle(self.y, autre.y),
            colle(self.droite(), autre.droite()),
            colle(self.bas(), autre.bas()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deux_voisins_se_touchent_encore_au_pixel() {
        for part in 1..200 {
            let l = 1280.0 * f64::from(part) / 200.0;
            let gauche = Rect::new(20.3, 0.0, l, 10.0);
            let droite = Rect::new(gauche.droite(), 0.0, 1280.0 - l, 10.0);
            assert_eq!(gauche.au_pixel().droite(), droite.au_pixel().x);
        }
    }

    #[test]
    fn des_marges_trop_larges_ne_donnent_rien() {
        let petit = Rect::new(0.0, 0.0, 10.0, 10.0).sans(20.0.into());
        assert_eq!((petit.l, petit.h), (0.0, 0.0));
    }
}
