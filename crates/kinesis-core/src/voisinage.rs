//! Which window lies in this direction: the rules of Hyprland, in one
//! function.

use std::f64::consts::PI;

use crate::geometrie::touching;
use crate::{Fenetre, Rect, Sens};

/// A window one can move to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub fenetre: Fenetre,
    /// Its box, extended to the edge of the screen if it touches the usable
    /// area.
    pub boite: Rect,
    pub flottante: bool,
    /// Its rank in the order of the most recently active: the larger, the
    /// more recent.
    pub recence: usize,
}

/// The window reached when leaving `depart` in this direction. Among several
/// neighbors, the most recently active wins: backtracking returns to where
/// one came from. `candidates` does not contain the starting window.
#[must_use]
pub fn neighbor(
    depart: &Rect,
    flottante: bool,
    sens: Sens,
    candidates: &[Candidate],
) -> Option<Fenetre> {
    if flottante {
        return by_angle(depart, sens, candidates);
    }
    let parmi = |flottantes: bool| {
        candidates
            .iter()
            .filter(|c| c.flottante == flottantes && shares_an_edge(depart, &c.boite, sens))
            .max_by_key(|c| c.recence)
            .map(|c| c.fenetre)
    };
    parmi(false).or_else(|| parmi(true))
}

/// True if `b` is against `a`, on this side, over more than one pixel.
fn shares_an_edge(a: &Rect, b: &Rect, sens: Sens) -> bool {
    let ((a1, a2), (b1, b2), (c1, c2), (d1, d2)) = if sens.vertical() {
        (
            (a.y, a.bottom()),
            (b.y, b.bottom()),
            (a.x, a.right()),
            (b.x, b.right()),
        )
    } else {
        (
            (a.x, a.right()),
            (b.x, b.right()),
            (a.y, a.bottom()),
            (b.y, b.bottom()),
        )
    };
    let contre = if sens.backward() {
        follows((a1, a2), (b1, b2))
    } else {
        follows((b1, b2), (a1, a2))
    };
    contre && c2.min(d2) - c1.max(d1) > 1.0
}

/// True if interval `a` starts where `b` ends, or overlaps it by at most half
/// of the smaller of the two.
fn follows((a1, a2): (f64, f64), (b1, b2): (f64, f64)) -> bool {
    if touching(a1, b2) {
        return true;
    }
    let recouvrement = b2 - a1;
    let inclus = (b1 <= a1 && b2 >= a2) || (a1 <= b1 && a2 >= b2);
    recouvrement > 0.0 && !inclus && recouvrement <= (a2 - a1).min(b2 - b1) * 0.5
}

/// The closest window in the quarter of the plane this direction faces, those
/// straight ahead before those aside, as driftwm does. The four quarters
/// cover the plane: every window is ahead of one direction, and none is
/// reached by the opposite of where it stands.
pub(crate) fn ahead(depart: &Rect, sens: Sens, candidates: &[Candidate]) -> Option<Fenetre> {
    let ici = depart.center();
    let detour = |candidate: &Candidate| {
        let la = candidate.boite.center();
        let (dx, dy) = (la.x - ici.x, la.y - ici.y);
        let (avance, travers) = match sens {
            Sens::Gauche => (-dx, dy),
            Sens::Droite => (dx, dy),
            Sens::Haut => (-dy, dx),
            Sens::Bas => (dy, dx),
        };
        let devant = avance > 0.0 && avance >= travers.abs();
        devant.then_some((avance * avance + travers * travers) / avance)
    };
    candidates
        .iter()
        .filter_map(|candidate| Some((candidate.fenetre, detour(candidate)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(fenetre, _)| fenetre)
}

/// Between floating windows, nothing is against anything: one goes toward the
/// closest within a cone, or failing that toward the least off-course.
fn by_angle(depart: &Rect, sens: Sens, candidates: &[Candidate]) -> Option<Fenetre> {
    const CONE: f64 = 0.3 * PI;
    let ici = depart.center();
    let mut choix: Option<(Fenetre, f64, f64)> = None;
    for candidate in candidates.iter().filter(|c| c.flottante) {
        let la = candidate.boite.center();
        let (dx, dy) = (la.x - ici.x, la.y - ici.y);
        let distance = dx.hypot(dy);
        let avance = match sens {
            Sens::Gauche => -dx,
            Sens::Droite => dx,
            Sens::Haut => -dy,
            Sens::Bas => dy,
        };
        let angle = (avance / distance).acos();
        // Two coinciding centers have no angle: met first, such a window is
        // kept whatever comes next, on every side, like at Hyprland's.
        if angle > PI / 2.0 {
            continue;
        }
        let mieux = choix.is_none_or(|(_, d, a)| {
            (a < CONE && angle < CONE && distance < d) || (a > CONE && angle < a)
        });
        if mieux {
            choix = Some((candidate.fenetre, distance, angle));
        }
    }
    choix.map(|(fenetre, ..)| fenetre)
}
