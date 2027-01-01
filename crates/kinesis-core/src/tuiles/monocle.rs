//! `monocle`: one window at a time, as large as the tiles may be.
//!
//! Every window has the whole usable area; which one shows is the affair of
//! [`Ecran`](crate::Ecran), which knows the last one focused.

use serde::{Deserialize, Serialize};

use super::{Cadre, Disposition, Refus, Zone};
use crate::{Fenetre, Point, Rect};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReglesMonocle {
    /// After the last window comes the first.
    #[serde(rename = "wrap")]
    pub boucle: bool,
}

impl Default for ReglesMonocle {
    fn default() -> Self {
        Self { boucle: true }
    }
}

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

    /// The window after this one, or before it, going around if `boucle`.
    #[must_use]
    pub fn next(&self, fenetre: Fenetre, avant: bool, boucle: bool) -> Option<Fenetre> {
        let combien = self.fenetres.len();
        let rang = self.rank(fenetre)?;
        let au_bout = rang == if avant { combien - 1 } else { 0 };
        if au_bout && !boucle {
            return None;
        }
        let pas = if avant { 1 } else { combien - 1 };
        Some(self.fenetres[(rang + pas) % combien]).filter(|suivante| *suivante != fenetre)
    }

    /// `cyclenext` and `cycleprev`, as Hyprland, and `focus` with a number:
    /// 1 is the first window, -1 the last.
    pub fn handle_message(
        &self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        regles: &ReglesMonocle,
    ) -> Result<Option<Fenetre>, Refus> {
        let argument = arguments.first().copied().unwrap_or("");
        let avant = match mot {
            "cyclenext" => true,
            "cycleprev" => false,
            "focus" => {
                let nombre: isize = argument.parse().map_err(|_| Refus::Argument("numéro"))?;
                let rang = match nombre {
                    1.. => usize::try_from(nombre - 1).ok(),
                    _ => self.fenetres.len().checked_sub(nombre.unsigned_abs()),
                };
                let fenetre = rang.and_then(|rang| self.fenetres.get(rang)).copied();
                let fenetre = fenetre.filter(|_| nombre != 0);
                return fenetre
                    .map(Some)
                    .ok_or(Refus::Etat("aucune fenêtre à ce numéro"));
            }
            _ => {
                return Err(Refus::Argument("cyclenext, cycleprev ou focus est attendu"));
            }
        };
        let boucle = regles.boucle && argument != "noloop";
        // From a floating window, the first of the pile.
        Ok(match active.filter(|active| self.rank(*active).is_some()) {
            Some(active) => self.next(active, avant, boucle),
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
        arguments: &[&str],
        cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus> {
        Self::handle_message(self, active, mot, arguments, &cadre.regles.monocle)
    }
}
