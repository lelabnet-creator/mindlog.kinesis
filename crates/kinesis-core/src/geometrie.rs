//! Points, rectangles, margins and directions.

use serde::{Deserialize, Serialize};

/// A point of the plan, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A rectangle: its top-left corner, its width and its height.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub l: f64,
    pub h: f64,
}

/// A direction of movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sens {
    Gauche,
    Droite,
    Haut,
    Bas,
}

impl Sens {
    /// True for up and down.
    #[must_use]
    pub fn vertical(self) -> bool {
        matches!(self, Self::Haut | Self::Bas)
    }

    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Gauche => Self::Droite,
            Self::Droite => Self::Gauche,
            Self::Haut => Self::Bas,
            Self::Bas => Self::Haut,
        }
    }

    /// True for left and up: toward the start of the axis.
    #[must_use]
    pub fn backward(self) -> bool {
        matches!(self, Self::Gauche | Self::Haut)
    }
}

/// A thickness per side.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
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

/// Two edges touch within less than two pixels.
pub(crate) fn touching(a: f64, b: f64) -> bool {
    (a - b).abs() < 2.0
}

impl Rect {
    #[must_use]
    pub const fn new(x: f64, y: f64, l: f64, h: f64) -> Self {
        Self { x, y, l, h }
    }

    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.l
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    #[must_use]
    pub fn center(&self) -> Point {
        Point {
            x: self.x + self.l / 2.0,
            y: self.y + self.h / 2.0,
        }
    }

    /// The rectangle snapped to the pixel: its edges are what get rounded,
    /// not its size, so that two neighbors always touch.
    #[must_use]
    pub fn pixel_snapped(&self) -> Self {
        let (x, y) = (self.x.round(), self.y.round());
        Self {
            x,
            y,
            l: self.right().round() - x,
            h: self.bottom().round() - y,
        }
    }

    /// The rectangle without its margins, never smaller than nothing.
    #[must_use]
    pub fn inset(&self, marges: Marges) -> Self {
        Self {
            x: self.x + marges.gauche,
            y: self.y + marges.haut,
            l: (self.l - marges.gauche - marges.droite).max(0.0),
            h: (self.h - marges.haut - marges.bas).max(0.0),
        }
    }

    #[must_use]
    pub fn translate(&self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }

    /// A rectangle of this size, resting on this center.
    #[must_use]
    pub fn around(milieu: Point, l: f64, h: f64) -> Self {
        Self::new(milieu.x - l / 2.0, milieu.y - h / 2.0, l, h)
    }

    /// The same one, brought back inside `cadre`. If it does not fit there,
    /// its top-left corner stays visible: that is where a dialog begins.
    #[must_use]
    pub fn clamped_to(&self, cadre: &Self) -> Self {
        Self {
            x: self.x.min(cadre.right() - self.l).max(cadre.x),
            y: self.y.min(cadre.bottom() - self.h).max(cadre.y),
            ..*self
        }
    }

    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    /// The square of the distance from a point to the rectangle, zero inside.
    #[must_use]
    pub fn distance_sq(&self, point: Point) -> f64 {
        let dx = (self.x - point.x).max(point.x - self.right()).max(0.0);
        let dy = (self.y - point.y).max(point.y - self.bottom()).max(0.0);
        dx * dx + dy * dy
    }

    /// The edges touching those of another: left, top, right, bottom.
    pub(crate) fn touching_edges(&self, autre: &Self) -> [bool; 4] {
        [
            touching(self.x, autre.x),
            touching(self.y, autre.y),
            touching(self.right(), autre.right()),
            touching(self.bottom(), autre.bottom()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_neighbors_still_touch_after_pixel_snapping() {
        for part in 1..200 {
            let l = 1280.0 * f64::from(part) / 200.0;
            let gauche = Rect::new(20.3, 0.0, l, 10.0);
            let droite = Rect::new(gauche.right(), 0.0, 1280.0 - l, 10.0);
            assert_eq!(gauche.pixel_snapped().right(), droite.pixel_snapped().x);
        }
    }

    #[test]
    fn margins_too_large_yield_nothing() {
        let petit = Rect::new(0.0, 0.0, 10.0, 10.0).inset(20.0.into());
        assert_eq!((petit.l, petit.h), (0.0, 0.0));
    }
}
