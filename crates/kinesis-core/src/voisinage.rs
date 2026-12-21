//! Quelle fenêtre est de ce côté-ci : les règles d'Hyprland, en une fonction.

use std::f64::consts::PI;

use crate::geometrie::colle;
use crate::{Fenetre, Rect, Sens};

/// Une fenêtre vers laquelle on peut aller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub fenetre: Fenetre,
    /// Sa boîte, étendue jusqu'au bord de l'écran si elle touche la zone utile.
    pub boite: Rect,
    pub flottante: bool,
    /// Son rang dans l'ordre des dernières actives : le plus grand est le plus
    /// récent.
    pub recence: usize,
}

/// La fenêtre atteinte en quittant `depart` dans ce sens. Entre plusieurs
/// voisines, la dernière active l'emporte : revenir sur ses pas ramène là d'où
/// l'on vient. `candidates` ne contient pas la fenêtre de départ.
#[must_use]
pub fn voisine(
    depart: &Rect,
    flottante: bool,
    sens: Sens,
    candidates: &[Candidate],
) -> Option<Fenetre> {
    if flottante {
        return par_angle(depart, sens, candidates);
    }
    let parmi = |flottantes: bool| {
        candidates
            .iter()
            .filter(|c| c.flottante == flottantes && partage_un_bord(depart, &c.boite, sens))
            .max_by_key(|c| c.recence)
            .map(|c| c.fenetre)
    };
    parmi(false).or_else(|| parmi(true))
}

/// Vrai si `b` est contre `a`, de ce côté, sur plus d'un pixel.
fn partage_un_bord(a: &Rect, b: &Rect, sens: Sens) -> bool {
    let ((a1, a2), (b1, b2), (c1, c2), (d1, d2)) = if sens.vertical() {
        (
            (a.y, a.bas()),
            (b.y, b.bas()),
            (a.x, a.droite()),
            (b.x, b.droite()),
        )
    } else {
        (
            (a.x, a.droite()),
            (b.x, b.droite()),
            (a.y, a.bas()),
            (b.y, b.bas()),
        )
    };
    let contre = if sens.recule() {
        suit((a1, a2), (b1, b2))
    } else {
        suit((b1, b2), (a1, a2))
    };
    contre && c2.min(d2) - c1.max(d1) > 1.0
}

/// Vrai si l'intervalle `a` commence là où `b` finit, ou le recouvre d'au plus
/// la moitié du plus petit des deux.
fn suit((a1, a2): (f64, f64), (b1, b2): (f64, f64)) -> bool {
    if colle(a1, b2) {
        return true;
    }
    let recouvrement = b2 - a1;
    let inclus = (b1 <= a1 && b2 >= a2) || (a1 <= b1 && a2 >= b2);
    recouvrement > 0.0 && !inclus && recouvrement <= (a2 - a1).min(b2 - b1) * 0.5
}

/// Entre flottantes, rien n'est contre rien : on va vers la plus proche dans
/// un cône, ou à défaut vers la moins de travers.
fn par_angle(depart: &Rect, sens: Sens, candidates: &[Candidate]) -> Option<Fenetre> {
    const CONE: f64 = 0.3 * PI;
    let ici = depart.milieu();
    let mut choix: Option<(Fenetre, f64, f64)> = None;
    for candidate in candidates.iter().filter(|c| c.flottante) {
        let la = candidate.boite.milieu();
        let (dx, dy) = (la.x - ici.x, la.y - ici.y);
        let distance = dx.hypot(dy);
        let avance = match sens {
            Sens::Gauche => -dx,
            Sens::Droite => dx,
            Sens::Haut => -dy,
            Sens::Bas => dy,
        };
        let angle = (avance / distance).acos();
        // Deux milieux confondus n'ont pas d'angle.
        if angle.is_nan() || angle > PI / 2.0 {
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
