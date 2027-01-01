//! `monocle`: one window at a time, as large as the tiles may be.
//!
//! Every window has the whole usable area; which one shows is the affair of
//! [`Ecran`](crate::Ecran), which knows the last one focused.

use serde::{Deserialize, Serialize};

use super::{Cadre, Disposition, Refus, Zone};
use crate::{Fenetre, Point, Rect};

/// The windows, in the order one goes through them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Monocle {
    fenetres: Vec<Fenetre>,
    place: Rect,
}

impl Monocle {
    /// Opens at the end, like Hyprland.
    pub fn open(&mut self, fenetre: Fenetre, zone: &Zone) {
        self.fenetres.push(fenetre);
        self.redistribute(zone);
    }

    pub fn close(&mut self, fenetre: Fenetre) {
        self.fenetres.retain(|f| *f != fenetre);
    }

    pub fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        if let Some(rang) = self.rank(ancienne) {
            self.fenetres[rang] = nouvelle;
        }
    }

    pub fn redistribute(&mut self, zone: &Zone) {
        self.place = zone.utile;
    }

    #[must_use]
    pub fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.fenetres.iter().map(|f| (*f, self.place)).collect()
    }

    pub fn swap(&mut self, a: Fenetre, b: Fenetre) {
        if let (Some(a), Some(b)) = (self.rank(a), self.rank(b)) {
            self.fenetres.swap(a, b);
        }
    }

    /// The window after this one, or before it, going around.
    #[must_use]
    pub fn next(&self, fenetre: Fenetre, avant: bool) -> Option<Fenetre> {
        let combien = self.fenetres.len();
        let rang = self.rank(fenetre)?;
        let pas = if avant { 1 } else { combien - 1 };
        Some(self.fenetres[(rang + pas) % combien]).filter(|suivante| *suivante != fenetre)
    }

    /// `cyclenext` and `cycleprev`, the only messages there are.
    pub fn handle_message(
        &self,
        active: Option<Fenetre>,
        mot: &str,
    ) -> Result<Option<Fenetre>, Refus> {
        let avant = match mot {
            "cyclenext" => true,
            "cycleprev" => false,
            _ => return Err(Refus::Argument("cyclenext ou cycleprev est attendu")),
        };
        // From a floating window, the first of the pile.
        Ok(match active.filter(|active| self.rank(*active).is_some()) {
            Some(active) => self.next(active, avant),
            None => self.fenetres.first().copied(),
        })
    }

    fn rank(&self, fenetre: Fenetre) -> Option<usize> {
        self.fenetres.iter().position(|f| *f == fenetre)
    }
}

impl Disposition for Monocle {
    fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tiles()
    }

    fn open(&mut self, fenetre: Fenetre, _sur: Option<Fenetre>, _souris: Point, cadre: Cadre) {
        self.open(fenetre, cadre.zone);
    }

    fn receive(
        &mut self,
        fenetre: Fenetre,
        _sur: Option<Fenetre>,
        _souris: Point,
        _vers: Option<Point>,
        cadre: Cadre,
    ) {
        self.open(fenetre, cadre.zone);
    }

    fn adopt(&mut self, fenetre: Fenetre, _sur: Option<Fenetre>, _boite: Rect, cadre: Cadre) {
        self.open(fenetre, cadre.zone);
    }

    fn close(&mut self, fenetre: Fenetre, _cadre: Cadre) {
        self.close(fenetre);
    }

    fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        self.replace(ancienne, nouvelle);
    }

    fn redistribute(&mut self, cadre: Cadre) {
        self.redistribute(cadre.zone);
    }

    fn swap(&mut self, a: Fenetre, b: Fenetre) {
        self.swap(a, b);
    }

    fn one_at_a_time(&self) -> bool {
        true
    }

    fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        _arguments: &[&str],
        _cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus> {
        Self::handle_message(self, active, mot)
    }
}
