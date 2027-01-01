//! The edges of the screen under a resting mouse (DRI-8): an edge moves the
//! view to the screen beyond, a corner to the place the settings give it.
//! Both are off until the settings turn them on.

use std::time::Duration;

use kinesis_config::Valeur;
use kinesis_core::{Etat, Plein, Sens};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Size};
use tracing::warn;

use crate::etat::Kinesis;
use crate::hl::{Action, Lieu};

/// How close to an edge the mouse touches it, and to both edges of a corner:
/// a thrown mouse stops on the last pixel.
const BORD: f64 = 1.0;
const COIN: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zone {
    Bord(Sens),
    /// At the bottom, then on the right.
    Coin(bool, bool),
}

/// The zone the mouse rests in, and the timer that will move the view.
pub struct Repos {
    zone: Zone,
    jeton: Option<RegistrationToken>,
}

fn zone(souris: Point<f64, Logical>, vue: Size<i32, Logical>) -> Option<Zone> {
    let (l, h) = (f64::from(vue.w), f64::from(vue.h));
    let touche = |marge: f64| {
        (
            souris.x < marge,
            souris.x >= l - marge,
            souris.y < marge,
            souris.y >= h - marge,
        )
    };
    let (gauche, droite, haut, bas) = touche(COIN);
    if (gauche || droite) && (haut || bas) {
        return Some(Zone::Coin(bas, droite));
    }
    match touche(BORD) {
        (true, ..) => Some(Zone::Bord(Sens::Gauche)),
        (_, true, ..) => Some(Zone::Bord(Sens::Droite)),
        (_, _, true, _) => Some(Zone::Bord(Sens::Haut)),
        (.., true) => Some(Zone::Bord(Sens::Bas)),
        _ => None,
    }
}

impl Kinesis {
    /// The mouse moved to this point of the screen: it enters an edge, stays
    /// there, or leaves it.
    pub fn watch_edges(&mut self, sur_ecran: Point<f64, Logical>) {
        let zone = zone(sur_ecran, self.mouse_view_size()).filter(|zone| self.edge_serves(*zone));
        if zone == self.repos_au_bord.as_ref().map(|repos| repos.zone) {
            return;
        }
        self.leave_edges();
        let Some(zone) = zone else {
            return;
        };
        let delai = Duration::from_millis(self.configuration.reglages.bords.delai.into());
        let source = Timer::from_duration(delai);
        let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
            kinesis.cross_edge(zone);
            match zone {
                // The mouse stays: the view goes on to the next screen.
                Zone::Bord(_) => TimeoutAction::ToDuration(delai),
                // Once per visit of the corner.
                Zone::Coin(..) => {
                    if let Some(repos) = &mut kinesis.repos_au_bord {
                        repos.jeton = None;
                    }
                    TimeoutAction::Drop
                }
            }
        });
        self.repos_au_bord = Some(Repos {
            zone,
            jeton: jeton.ok(),
        });
    }

    /// The mouse is at no edge anymore.
    pub fn leave_edges(&mut self) {
        if let Some(jeton) = self.repos_au_bord.take().and_then(|repos| repos.jeton) {
            self.boucle.remove(jeton);
        }
    }

    /// Where a corner leads; empty, nowhere.
    fn corner_place(&self, bas: bool, droite: bool) -> &str {
        let coins = &self.configuration.reglages.bords.coins;
        match (bas, droite) {
            (false, false) => &coins.haut_gauche,
            (false, true) => &coins.haut_droite,
            (true, false) => &coins.bas_gauche,
            (true, true) => &coins.bas_droite,
        }
    }

    /// True if the settings give this zone something to do.
    fn edge_serves(&self, zone: Zone) -> bool {
        match zone {
            Zone::Bord(_) => self.configuration.reglages.bords.defiler,
            Zone::Coin(bas, droite) => !self.corner_place(bas, droite).is_empty(),
        }
    }

    fn cross_edge(&mut self, zone: Zone) {
        // Neither under the lock, nor in the middle of a gesture, nor over a
        // full screen: a game throws its mouse at the edges. A window in hand
        // goes along (QUO-12), by an edge alone: a corner is its place too.
        let portee = self.carried().is_some() && matches!(zone, Zone::Bord(_));
        let tenue = self.glisse.is_some()
            || (self.prise.is_some() && !portee)
            || self.siege.get_pointer().is_some_and(|p| p.is_grabbed());
        let plein = self
            .active_window()
            .and_then(|active| active.place.as_ref())
            .is_some_and(|place| place.etat == Etat::Pleine(Plein::Entier));
        if self.verrouille || tenue || plein || !self.edge_serves(zone) {
            return;
        }
        let lieu = match zone {
            // One view further, and the window in hand with it.
            Zone::Bord(sens) if self.monde.is_boundless(self.monde.active_screen()) => {
                self.perform(&Action::AllerACote {
                    sens,
                    emporter: false,
                });
                None
            }
            Zone::Bord(sens) => self.monde.neighbor_screen(sens).map(Lieu::Numero),
            Zone::Coin(bas, droite) => {
                let texte = self.corner_place(bas, droite).to_owned();
                match Lieu::parse(&Valeur::Texte(texte)) {
                    Ok(lieu) => Some(lieu),
                    Err(refus) => {
                        warn!(?refus, "coin actif sans destination");
                        None
                    }
                }
            }
        };
        if let Some(lieu) = lieu {
            self.perform(&Action::Aller(lieu));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_is_an_edge_or_a_corner() {
        let zone = |x: f64, y: f64| zone((x, y).into(), (1280, 800).into());
        assert_eq!(zone(640.0, 400.0), None);
        assert_eq!(zone(2.0, 400.0), None);
        assert_eq!(zone(0.0, 400.0), Some(Zone::Bord(Sens::Gauche)));
        assert_eq!(zone(1279.0, 400.0), Some(Zone::Bord(Sens::Droite)));
        assert_eq!(zone(640.0, 0.5), Some(Zone::Bord(Sens::Haut)));
        assert_eq!(zone(640.0, 799.9), Some(Zone::Bord(Sens::Bas)));
        assert_eq!(zone(3.0, 0.0), Some(Zone::Coin(false, false)));
        assert_eq!(zone(1279.0, 798.0), Some(Zone::Coin(true, true)));
    }
}
