//! `dwindle`: each window splits in two the tile it opens on.
//!
//! The splits form a tree. A closing gives its place back to the sister.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::minimums::{Besoins, hold_first};
use super::{Cadre, Coin, Disposition, Minimums, Refus, Zone, closest_tile};
use crate::{Fenetre, Point, Rect, Sens};

/// On which side of the split tile the new window goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Cote {
    /// On the side of the mouse.
    #[default]
    #[serde(rename = "mouse")]
    Souris,
    /// To the left or up.
    #[serde(rename = "before")]
    Avant,
    /// To the right or down.
    #[serde(rename = "after")]
    Apres,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReglesDwindle {
    #[serde(rename = "side")]
    pub cote: Cote,
    /// Keeps the direction of each split, even if its tile changes shape.
    #[serde(rename = "preserve_split")]
    pub garder_sens: bool,
    /// Splits according to the quarter of the tile where the mouse is.
    #[serde(rename = "smart_split")]
    pub partage_fin: bool,
    /// Dragging an edge moves only that edge.
    #[serde(rename = "smart_resizing")]
    pub redimension_fine: bool,
    /// A direction chosen in advance serves all the following openings.
    #[serde(rename = "permanent_direction")]
    pub direction_durable: bool,
    /// Splits side by side if the width exceeds the height times this number.
    #[serde(rename = "split_width_multiplier")]
    pub forme: f64,
    /// The share of the first half, from 0.1 to 1.9; 1 splits in two.
    #[serde(rename = "ratio")]
    pub part: f64,
    /// The share goes to the new window, wherever it is.
    #[serde(rename = "ratio_to_new")]
    pub part_a_la_nouvelle: bool,
    /// After `preselect`, shows where the next window will open.
    #[serde(rename = "split_preview", default = "shown")]
    pub apercu: bool,
}

fn shown() -> bool {
    true
}

impl Default for ReglesDwindle {
    fn default() -> Self {
        Self {
            cote: Cote::Souris,
            garder_sens: false,
            partage_fin: false,
            redimension_fine: true,
            direction_durable: false,
            forme: 1.0,
            part: 1.0,
            part_a_la_nouvelle: false,
            apercu: true,
        }
    }
}

/// An allowed share. It is kept in single precision, as in Hyprland: without
/// this, some half-pixels round to the other side.
fn clamp_share(part: f64) -> f32 {
    part.clamp(0.1, 1.9) as f32
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Noeud {
    Feuille(Fenetre),
    Partage(Box<Partage>),
}

/// Renames the leaf of this window, wherever it stands in the tree.
fn remplacer_feuille(noeud: &mut Noeud, ancienne: Fenetre, nouvelle: Fenetre) {
    match noeud {
        Noeud::Feuille(fenetre) if *fenetre == ancienne => *fenetre = nouvelle,
        Noeud::Partage(partage) => {
            for enfant in &mut partage.enfants {
                remplacer_feuille(enfant, ancienne, nouvelle);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Partage {
    /// One above the other, instead of side by side.
    empile: bool,
    part: f32,
    zone: Rect,
    enfants: [Noeud; 2],
    /// The least each half may have along the split, when one of the windows
    /// would come out too small; zero otherwise.
    #[serde(skip)]
    minimums: [f64; 2],
}

/// The path from the root to a node: 0 for the first child, 1 for the other.
type Chemin = Vec<usize>;

impl Partage {
    /// The first half as the share has it, out of this extent.
    fn wanted_half(&self, etendue: f64) -> f64 {
        f64::from((etendue / 2.0 * f64::from(self.part)).max(0.0) as f32)
    }

    /// Takes as its share the one that shows: an edge one drags leaves from
    /// where it is seen, and stops where it stops.
    fn keep_shown(&mut self) {
        let etendue = if self.empile {
            self.zone.h
        } else {
            self.zone.l
        };
        let voulue = self.wanted_half(etendue);
        let montree = hold_first(etendue, voulue, self.minimums);
        if (montree - voulue).abs() > 0.5 {
            self.part = clamp_share(montree * 2.0 / etendue);
        }
    }

    fn halves(&self) -> [Rect; 2] {
        let z = self.zone;
        let moitie = |etendue: f64| hold_first(etendue, self.wanted_half(etendue), self.minimums);
        if self.empile {
            let h = moitie(z.h);
            [
                Rect { h, ..z },
                Rect::new(z.x, z.y + h, z.l, (z.h - h).max(0.0)),
            ]
        } else {
            let l = moitie(z.l);
            [
                Rect { l, ..z },
                Rect::new(z.x + l, z.y, (z.l - l).max(0.0), z.h),
            ]
        }
    }
}

impl Noeud {
    fn path(&self, fenetre: Fenetre) -> Option<Chemin> {
        match self {
            Self::Feuille(f) => (*f == fenetre).then(Vec::new),
            Self::Partage(partage) => partage.enfants.iter().enumerate().find_map(|(i, enfant)| {
                let mut chemin = enfant.path(fenetre)?;
                chemin.insert(0, i);
                Some(chemin)
            }),
        }
    }

    fn at(&mut self, chemin: &[usize]) -> &mut Self {
        match (self, chemin) {
            (Self::Partage(partage), [premier, reste @ ..]) => partage.enfants[*premier].at(reste),
            (noeud, _) => noeud,
        }
    }

    fn split_at(&mut self, chemin: &[usize]) -> Option<&mut Partage> {
        match self.at(chemin) {
            Self::Partage(partage) => Some(partage),
            Self::Feuille(_) => None,
        }
    }

    /// Gives every window below the same area, and returns how many there are.
    fn balance(&mut self) -> usize {
        match self {
            Self::Feuille(_) => 1,
            Self::Partage(partage) => {
                let [a, b] = partage.enfants.each_mut().map(Self::balance);
                partage.part = clamp_share(2.0 * a as f64 / (a + b) as f64);
                a + b
            }
        }
    }

    /// Gives every split below this share.
    fn share_all(&mut self, part: f32) {
        if let Self::Partage(partage) = self {
            partage.part = part;
            for enfant in &mut partage.enfants {
                enfant.share_all(part);
            }
        }
    }

    /// Notes what each half needs, and returns what the whole does.
    fn constrain(&mut self, besoins: &Besoins) -> (f64, f64) {
        match self {
            Self::Feuille(fenetre) => besoins.of(*fenetre),
            Self::Partage(partage) => {
                let [a, b] = partage.enfants.each_mut().map(|e| e.constrain(besoins));
                if partage.empile {
                    partage.minimums = [a.1, b.1];
                    (a.0.max(b.0), a.1 + b.1)
                } else {
                    partage.minimums = [a.0, b.0];
                    (a.0 + b.0, a.1.max(b.1))
                }
            }
        }
    }

    /// Distributes the zone, and records the tile of each window. Without
    /// settings, the splits keep the direction and the minimums they have.
    fn redistribute(
        &mut self,
        zone: Rect,
        regles: Option<&ReglesDwindle>,
        tuiles: &mut [(Fenetre, Rect)],
    ) {
        match self {
            Self::Feuille(fenetre) => {
                if let Some(tuile) = tuiles.iter_mut().find(|(f, _)| f == fenetre) {
                    tuile.1 = zone;
                }
            }
            Self::Partage(partage) => {
                partage.zone = zone;
                if let Some(regles) = regles {
                    partage.minimums = [0.0; 2];
                    if !regles.garder_sens && !regles.partage_fin {
                        partage.empile = zone.h * regles.forme > zone.l;
                    }
                }
                let moities = partage.halves();
                for (enfant, moitie) in partage.enfants.iter_mut().zip(moities) {
                    enfant.redistribute(moitie, regles, tuiles);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Dwindle {
    racine: Option<Noeud>,
    /// The tiles, from the oldest to the most recent.
    tuiles: Vec<(Fenetre, Rect)>,
    /// The side chosen in advance for the next window.
    direction: Option<Sens>,
    /// What the windows need at least; the compositor tells it again.
    #[serde(skip)]
    minimums: Arc<Minimums>,
}

impl Dwindle {
    pub(super) fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tuiles.clone()
    }

    pub(super) fn redistribute(&mut self, zone: &Zone, regles: &ReglesDwindle) {
        if let Some(racine) = &mut self.racine {
            racine.redistribute(zone.utile, Some(regles), &mut self.tuiles);
            let besoins = Besoins::new(&self.minimums, zone);
            if !besoins.held_by(self.tuiles.iter().map(|(f, tuile)| (*f, tuile))) {
                besoins.settle(|besoins| {
                    let (l, h) = racine.constrain(besoins);
                    l <= zone.utile.l && h <= zone.utile.h
                });
                racine.redistribute(zone.utile, None, &mut self.tuiles);
            }
        }
    }

    pub(super) fn open(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let sur = sur
            .filter(|sur| self.tuiles.iter().any(|(f, _)| f == sur))
            .or_else(|| closest_tile(&self.tuiles, souris));
        self.insert(fenetre, sur, souris, regles.cote, zone, regles);
    }

    pub(super) fn open_toward(
        &mut self,
        fenetre: Fenetre,
        vers: Point,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let sur = closest_tile(&self.tuiles, vers);
        self.insert(fenetre, sur, vers, Cote::Souris, zone, regles);
    }

    fn insert(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        cote: Cote,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        if self.tuiles.iter().any(|(f, _)| *f == fenetre) {
            return;
        }
        let tuile = self.tuiles.iter().find(|(f, _)| Some(*f) == sur);
        let place = tuile.map_or(zone.utile, |(_, tuile)| *tuile);
        self.tuiles.push((fenetre, place));
        let nouvelle = Noeud::Feuille(fenetre);
        let (Some(racine), Some(sur)) = (&mut self.racine, sur) else {
            self.racine = Some(nouvelle);
            self.redistribute(zone, regles);
            return;
        };

        let milieu = place.center();
        let (dx, dy) = (souris.x - milieu.x, souris.y - milieu.y);
        let mut empile = place.l <= place.h * regles.forme;
        let avant = if let Some(sens) = self.direction {
            if !regles.direction_durable {
                self.direction = None;
            }
            empile = sens.vertical();
            sens.backward()
        } else if regles.partage_fin {
            // Mouse at the exact middle: the slope does not exist, we stack.
            let cote_a_cote = (dy / dx).abs() < place.h / place.l;
            empile = !cote_a_cote;
            if empile { dy <= 0.0 } else { dx <= 0.0 }
        } else {
            match cote {
                Cote::Souris if empile => dy < 0.0,
                Cote::Souris => dx < 0.0,
                Cote::Avant => true,
                Cote::Apres => false,
            }
        };
        let part = clamp_share(regles.part);
        let chemin = racine.path(sur).unwrap_or_default();
        let ici = racine.at(&chemin);
        let ancienne = std::mem::replace(ici, Noeud::Feuille(fenetre));
        *ici = Noeud::Partage(Box::new(Partage {
            empile,
            part: if regles.part_a_la_nouvelle && avant {
                2.0 - part
            } else {
                part
            },
            zone: place,
            enfants: if avant {
                [nouvelle, ancienne]
            } else {
                [ancienne, nouvelle]
            },
            minimums: [0.0; 2],
        }));
        self.redistribute(zone, regles);
    }

    /// Changes which window stands on this leaf, without moving anything.
    pub(super) fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        if let Some(racine) = &mut self.racine {
            remplacer_feuille(racine, ancienne, nouvelle);
        }
        for tuile in &mut self.tuiles {
            if tuile.0 == ancienne {
                tuile.0 = nouvelle;
            }
        }
    }

    pub(super) fn close(&mut self, fenetre: Fenetre, zone: &Zone, regles: &ReglesDwindle) {
        self.tuiles.retain(|(f, _)| *f != fenetre);
        let Some(racine) = &mut self.racine else {
            return;
        };
        let Some(chemin) = racine.path(fenetre) else {
            return;
        };
        let Some((rang, parent)) = chemin.split_last() else {
            self.racine = None;
            return;
        };
        let ici = racine.at(parent);
        if let Noeud::Partage(partage) = std::mem::replace(ici, Noeud::Feuille(fenetre)) {
            let [premier, second] = partage.enfants;
            *ici = if *rang == 0 { second } else { premier };
        }
        self.redistribute(zone, regles);
    }

    pub(super) fn swap(&mut self, a: Fenetre, b: Fenetre) {
        let Some(racine) = &mut self.racine else {
            return;
        };
        let (Some(ici), Some(la)) = (racine.path(a), racine.path(b)) else {
            return;
        };
        *racine.at(&ici) = Noeud::Feuille(b);
        *racine.at(&la) = Noeud::Feuille(a);
        for (fenetre, _) in &mut self.tuiles {
            if *fenetre == a {
                *fenetre = b;
            } else if *fenetre == b {
                *fenetre = a;
            }
        }
    }

    /// Removes the window and puts it back just on the other side of its
    /// edge.
    pub(super) fn move_window(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let Some((_, tuile)) = self.tuiles.iter().find(|(f, _)| *f == fenetre) else {
            return;
        };
        let boite = zone.extend_to_edge(tuile);
        let milieu = boite.center();
        let vers = match sens {
            Sens::Gauche => Point {
                x: boite.x - 1.0,
                ..milieu
            },
            Sens::Droite => Point {
                x: boite.right() + 1.0,
                ..milieu
            },
            Sens::Haut => Point {
                y: boite.y - 1.0,
                ..milieu
            },
            Sens::Bas => Point {
                y: boite.bottom() + 1.0,
                ..milieu
            },
        };
        // Facing a lone sister, going over to her other side: putting it back
        // closest to the edge would place it right where it is.
        let chemin = self.racine.as_ref().and_then(|r| r.path(fenetre));
        if let (Some(chemin), Some(racine)) = (chemin, &mut self.racine)
            && let Some((rang, parent)) = chemin.split_last()
            && let Some(partage) = racine.split_at(parent)
            && partage.empile == sens.vertical()
            && (*rang == 1) == sens.backward()
            && matches!(partage.enfants[1 - rang], Noeud::Feuille(_))
        {
            self.direction = Some(sens);
        }
        self.close(fenetre, zone, regles);
        self.open_toward(fenetre, vers, zone, regles);
    }

    pub(super) fn resize(
        &mut self,
        fenetre: Fenetre,
        (mut dx, mut dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let Some((_, tuile)) = self.tuiles.iter().find(|(f, _)| *f == fenetre) else {
            return;
        };
        let [gauche, haut, droite, bas] = tuile.touching_edges(&zone.libre);
        if gauche && droite {
            dx = 0.0;
        }
        if haut && bas {
            dy = 0.0;
        }
        let Some(chemin) = self.racine.as_ref().and_then(|r| r.path(fenetre)) else {
            return;
        };
        if regles.redimension_fine {
            // Both splits are chosen before moving one: the first can change
            // the direction of the second.
            let en_x = coin.map(|c| [c.gauche || droite, !c.gauche || gauche]);
            let en_y = coin.map(|c| [c.haut || bas, !c.haut || haut]);
            let en_x = self.dragged_edges(&chemin, false, en_x.unwrap_or([true; 2]));
            let en_y = self.dragged_edges(&chemin, true, en_y.unwrap_or([true; 2]));
            self.drag(&chemin, en_x, false, dx, zone, regles);
            self.drag(&chemin, en_y, true, dy, zone, regles);
            return;
        }
        let mut tires = Vec::new();
        for (empile, delta) in [(false, dx), (true, dy)] {
            let Some(racine) = &mut self.racine else {
                return;
            };
            // The closest split in this direction.
            for fin in (0..chemin.len()).rev() {
                if let Some(partage) = racine.split_at(&chemin[..fin])
                    && partage.empile == empile
                {
                    let etendue = if empile {
                        partage.zone.h
                    } else {
                        partage.zone.l
                    };
                    partage.keep_shown();
                    partage.part = clamp_share(f64::from(partage.part) + delta * 2.0 / etendue);
                    tires.push(fin);
                    break;
                }
            }
        }
        self.redistribute(zone, regles);
        self.keep_shown(&chemin, tires);
    }

    /// The splits at these depths take the share they show.
    fn keep_shown(&mut self, chemin: &[usize], tires: impl IntoIterator<Item = usize>) {
        for profondeur in tires {
            let racine = self.racine.as_mut();
            if let Some(partage) = racine.and_then(|r| r.split_at(&chemin[..profondeur])) {
                partage.keep_shown();
            }
        }
    }

    /// The split whose edge is dragged: the first that has the window on the
    /// right side. With it, if there is one, the closer split whose other
    /// half must keep its size. Each is given by its depth.
    fn dragged_edges(
        &mut self,
        chemin: &[usize],
        empile: bool,
        [avant, apres]: [bool; 2],
    ) -> Option<(usize, Option<usize>)> {
        let racine = self.racine.as_mut()?;
        let mut dedans = None;
        for profondeur in (0..chemin.len()).rev() {
            if racine.split_at(&chemin[..profondeur])?.empile != empile {
                continue;
            }
            if [apres, avant][chemin[profondeur]] {
                return Some((profondeur, dedans));
            }
            dedans = dedans.or(Some(profondeur));
        }
        None
    }

    fn drag(
        &mut self,
        chemin: &[usize],
        bords: Option<(usize, Option<usize>)>,
        vertical: bool,
        delta: f64,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let etendue = |rect: &Rect| if vertical { rect.h } else { rect.l };
        let (Some((dehors, dedans)), Some(racine)) = (bords, &mut self.racine) else {
            return;
        };
        let dedans = dedans.and_then(|profondeur| {
            let moities = racine.split_at(&chemin[..profondeur])?.halves();
            Some((profondeur, etendue(&moities[chemin[profondeur]])))
        });
        if let Some(partage) = racine.split_at(&chemin[..dehors]) {
            partage.keep_shown();
            partage.part =
                clamp_share(f64::from(partage.part) + delta * 2.0 / etendue(&partage.zone));
        }
        self.redistribute(zone, regles);
        let (Some((profondeur, taille)), Some(racine)) = (dedans, &mut self.racine) else {
            self.keep_shown(chemin, [dehors]);
            return;
        };
        if let Some(partage) = racine.split_at(&chemin[..profondeur]) {
            let etendue = etendue(&partage.zone);
            partage.part = clamp_share(if chemin[profondeur] == 1 {
                2.0 - (taille + delta) / etendue * 2.0
            } else {
                (taille - delta) / etendue * 2.0
            });
        }
        self.redistribute(zone, regles);
        self.keep_shown(chemin, [dehors, profondeur]);
    }

    pub(super) fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        zone: &Zone,
        regles: &ReglesDwindle,
    ) -> Result<(), Refus> {
        if mot == "preselect" {
            let direction = arguments.first().ok_or(Refus::Argument("sens absent"))?;
            self.direction = match direction.as_bytes().first() {
                Some(b'u' | b't') => Some(Sens::Haut),
                Some(b'd' | b'b') => Some(Sens::Bas),
                Some(b'l') => Some(Sens::Gauche),
                Some(b'r') => Some(Sens::Droite),
                _ => None,
            };
            return Ok(());
        }
        if let ("balance" | "resetratios", Some(racine)) = (mot, &mut self.racine) {
            if mot == "balance" {
                racine.balance();
            } else {
                racine.share_all(clamp_share(regles.part));
            }
            self.redistribute(zone, regles);
            return Ok(());
        }
        let connu = [
            "balance",
            "resetratios",
            "togglesplit",
            "swapsplit",
            "rotatesplit",
            "movetoroot",
            "splitratio",
        ];
        if !connu.contains(&mot) {
            return Err(Refus::Inconnu(mot.to_owned()));
        }
        let racine = self.racine.as_mut();
        let chemin = active.and_then(|f| racine.as_ref()?.path(f));
        let (Some(racine), Some(chemin)) = (racine, chemin) else {
            // Nothing active here: Hyprland says nothing, except for the
            // share.
            return match mot {
                "splitratio" | "movetoroot" => Err(Refus::Etat("aucune tuile active")),
                _ => Ok(()),
            };
        };
        let Some((_, parent)) = chemin.split_last() else {
            return match mot {
                "rotatesplit" => Ok(()),
                _ => Err(Refus::Etat("une seule tuile")),
            };
        };
        if mot == "movetoroot" {
            if chemin.len() < 2 {
                return Err(Refus::Etat("déjà à la racine"));
            }
            let stable = arguments.get(1) != Some(&"unstable");
            let autre = [1 - chemin[0]];
            let vide = || Noeud::Feuille(Fenetre(u64::MAX));
            let ici = std::mem::replace(racine.at(&chemin), vide());
            let la = std::mem::replace(racine.at(&autre), ici);
            *racine.at(&chemin) = la;
            if stable && let Some(partage) = racine.split_at(&[]) {
                partage.enfants.swap(0, 1);
            }
            self.redistribute(zone, regles);
            return Ok(());
        }
        let Some(partage) = racine.split_at(parent) else {
            return Ok(());
        };
        match mot {
            "togglesplit" => partage.empile = !partage.empile,
            "swapsplit" => partage.enfants.swap(0, 1),
            "rotatesplit" => {
                let angle = arguments.first().map_or(Ok(90), |a| a.parse::<i32>());
                let quarts = angle.map_err(|_| Refus::Argument("angle"))? / 90;
                let quarts = quarts.rem_euclid(4);
                if quarts == 2
                    || (quarts == 1 && partage.empile)
                    || (quarts == 3 && !partage.empile)
                {
                    partage.enfants.swap(0, 1);
                }
                if quarts % 2 == 1 {
                    partage.empile = !partage.empile;
                }
            }
            _ => {
                let valeur = arguments.first().ok_or(Refus::Argument("part absente"))?;
                let part: f64 = valeur.parse().map_err(|_| Refus::Argument("part"))?;
                let exacte = arguments.get(1).is_some_and(|a| a.starts_with("exact"));
                partage.part = clamp_share(if exacte {
                    part
                } else {
                    f64::from(partage.part) + part
                });
            }
        }
        self.redistribute(zone, regles);
        Ok(())
    }
}

impl Disposition for Dwindle {
    fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tiles()
    }

    fn open(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, souris: Point, cadre: Cadre) {
        self.open(fenetre, sur, souris, cadre.zone, &cadre.regles.dwindle);
    }

    fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        vers: Option<Point>,
        cadre: Cadre,
    ) {
        let regles = &cadre.regles.dwindle;
        match vers {
            Some(point) => self.open_toward(fenetre, point, cadre.zone, regles),
            None => self.open(fenetre, sur, souris, cadre.zone, regles),
        }
    }

    fn adopt(&mut self, fenetre: Fenetre, _sur: Option<Fenetre>, boite: Rect, cadre: Cadre) {
        // It splits the tile that stands where it showed.
        self.open_toward(fenetre, boite.center(), cadre.zone, &cadre.regles.dwindle);
    }

    fn close(&mut self, fenetre: Fenetre, cadre: Cadre) {
        self.close(fenetre, cadre.zone, &cadre.regles.dwindle);
    }

    fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        self.replace(ancienne, nouvelle);
    }

    fn redistribute(&mut self, cadre: Cadre) {
        self.redistribute(cadre.zone, &cadre.regles.dwindle);
    }

    fn constrain(&mut self, minimums: &Arc<Minimums>) {
        self.minimums = Arc::clone(minimums);
    }

    fn swap(&mut self, a: Fenetre, b: Fenetre) {
        self.swap(a, b);
    }

    fn move_window(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        _voisine: Option<Fenetre>,
        cadre: Cadre,
    ) {
        self.move_window(fenetre, sens, cadre.zone, &cadre.regles.dwindle);
    }

    fn resize(&mut self, fenetre: Fenetre, delta: (f64, f64), coin: Option<Coin>, cadre: Cadre) {
        self.resize(fenetre, delta, coin, cadre.zone, &cadre.regles.dwindle);
    }

    fn direction_chosen(&self) -> bool {
        self.direction.is_some()
    }

    fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus> {
        self.handle_message(active, mot, arguments, cadre.zone, &cadre.regles.dwindle)
            .map(|()| None)
    }
}
