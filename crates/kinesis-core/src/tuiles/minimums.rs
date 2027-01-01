//! The smallest size each window announces, and how a layout holds it.
//!
//! A layout first shares as if nobody had announced anything: what it does
//! then is what Hyprland does. Only if a tile comes out too small does it
//! share again, holding to what each window needs. The shares somebody chose
//! stay as they are underneath: they come back once there is room.

use std::collections::BTreeMap;

use super::Zone;
use crate::{Fenetre, Rect};

/// What the windows announce, without gaps nor border; a window that
/// announces nothing is not there.
pub type Minimums = BTreeMap<Fenetre, (f64, f64)>;

/// What is left to every window, those that announce nothing included, when
/// one is held to its minimum: the first of these for which all of them fit
/// together, else the last.
const PLANCHERS: [f64; 3] = [200.0, 120.0, 48.0];

/// What the tiles of a screen need, gaps and border included.
#[derive(Clone, Copy)]
pub(super) struct Besoins<'a> {
    minimums: &'a Minimums,
    parure: (f64, f64),
    plancher: f64,
}

impl<'a> Besoins<'a> {
    pub fn new(minimums: &'a Minimums, zone: &Zone) -> Self {
        let parure = zone.parure;
        let [.., plancher] = PLANCHERS;
        Self {
            minimums,
            parure,
            plancher,
        }
    }

    /// Shares with the most comfortable floor that fits. `partager` says
    /// whether everyone had what it needs.
    pub fn settle(mut self, mut partager: impl FnMut(&Self) -> bool) {
        for plancher in PLANCHERS {
            self.plancher = plancher;
            if partager(&self) {
                return;
            }
        }
    }

    /// What this window announced, as a tile.
    pub fn announced(&self, fenetre: Fenetre) -> Option<(f64, f64)> {
        let (l, h) = self.minimums.get(&fenetre)?;
        Some((l + self.parure.0, h + self.parure.1))
    }

    /// The least this window may be given.
    pub fn of(&self, fenetre: Fenetre) -> (f64, f64) {
        let (l, h) = self.minimums.get(&fenetre).copied().unwrap_or_default();
        (
            l.max(self.plancher) + self.parure.0,
            h.max(self.plancher) + self.parure.1,
        )
    }

    /// True if every tile is large enough for its window.
    pub fn held_by<'t>(&self, tuiles: impl IntoIterator<Item = (Fenetre, &'t Rect)>) -> bool {
        self.minimums.is_empty()
            || tuiles.into_iter().all(|(fenetre, tuile)| {
                self.announced(fenetre)
                    .is_none_or(|(l, h)| tuile.l >= l - 0.5 && tuile.h >= h - 0.5)
            })
    }
}

/// Brings these sizes, that share `longueur`, above these minimums.
///
/// Those that are too small take what they miss from the others, each giving
/// in proportion of what it has to spare. When the minimums do not fit
/// together, everyone gets less than it needs, in proportion of it: false.
pub(super) fn hold(longueur: f64, tailles: &mut [f64], minimums: &[f64]) -> bool {
    if tailles.iter().zip(minimums).all(|(t, mini)| t >= mini) {
        return true;
    }
    let somme: f64 = minimums.iter().sum();
    if somme >= longueur {
        for (taille, mini) in tailles.iter_mut().zip(minimums) {
            *taille = longueur * mini / somme;
        }
        return somme == longueur;
    }
    let de_reste: f64 = tailles
        .iter()
        .zip(minimums)
        .map(|(taille, mini)| (taille - mini).max(0.0))
        .sum();
    let part = (longueur - somme) / de_reste;
    for (taille, mini) in tailles.iter_mut().zip(minimums) {
        *taille = mini + (*taille - mini).max(0.0) * part;
    }
    true
}

/// The same between two: the size of the first one.
pub(super) fn hold_first(longueur: f64, premiere: f64, minimums: [f64; 2]) -> f64 {
    let mut tailles = [premiere, longueur - premiere];
    hold(longueur, &mut tailles, &minimums);
    tailles[0]
}

#[cfg(test)]
mod tests {
    use super::{hold, hold_first};

    fn held(longueur: f64, mut tailles: Vec<f64>, minimums: &[f64]) -> Vec<f64> {
        hold(longueur, &mut tailles, minimums);
        tailles
    }

    #[test]
    fn what_is_large_enough_does_not_move() {
        assert_eq!(held(100.0, vec![30.0, 70.0], &[30.0, 0.0]), [30.0, 70.0]);
    }

    #[test]
    fn the_others_give_by_what_they_can_spare() {
        let tailles = held(300.0, vec![50.0, 100.0, 150.0], &[100.0, 50.0, 50.0]);
        assert_eq!(tailles[0], 100.0);
        assert!((tailles.iter().sum::<f64>() - 300.0).abs() < 1e-9);
        assert!((tailles[1] - 83.333).abs() < 0.01 && tailles[2] > tailles[1]);
    }

    #[test]
    fn minimums_that_do_not_fit_are_shared_in_proportion() {
        assert_eq!(held(300.0, vec![150.0; 2], &[400.0, 200.0]), [200.0, 100.0]);
        assert_eq!(hold_first(300.0, 150.0, [400.0, 200.0]), 200.0);
    }
}
