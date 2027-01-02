//! The spatial groups of the free plan (DISP-10), islands for short: some
//! windows that go together, under a name.
//!
//! An island is not a group of tabs, which is one window for the plan, nor a
//! cluster, which the magnet makes and undoes as windows touch. One makes it,
//! and it stays: its windows may stand far apart, it moves and stretches as
//! one, and it comes back with the session.
//!
//! It may also have a layout of its own. Its windows then share its frame as
//! the tiles of a screen do. For the rest of the plan they are still floating
//! windows, whose boxes the island decides.

use serde::{Deserialize, Serialize};

use super::{Ecran, magnet, sort_for_reading};
use crate::grappes::{self, Vue};
use crate::tuiles::{Coin, RaisonFocus, Rangement, Refus, Regles, Tuiles, Zone};
use crate::{Fenetre, Marges, Rect, Sens};

/// The smallest side a frame or a window is stretched to.
const PETIT: f64 = 60.0;

/// The color an island goes by: red, green, blue.
pub type Teinte = [u8; 3];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Ilot {
    nom: String,
    /// A session kept before the colors has none.
    #[serde(default)]
    couleur: Option<Teinte>,
    /// A group of tabs is there by the member that carries it.
    membres: Vec<Fenetre>,
    local: Option<Local>,
}

impl Ilot {
    /// This window holds from now on the place of that one.
    fn rename(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        let mut noms: Vec<&mut Fenetre> = self.membres.iter_mut().collect();
        if let Some(local) = &mut self.local {
            noms.extend(local.avant.iter_mut().map(|(f, _)| f));
            local.tuiles.replace(ancienne, nouvelle);
        }
        for nom in noms.into_iter().filter(|nom| **nom == ancienne) {
            *nom = nouvelle;
        }
    }

    fn forget(&mut self, fenetre: Fenetre) {
        self.membres.retain(|membre| *membre != fenetre);
        if let Some(local) = &mut self.local {
            local.avant.retain(|(membre, _)| *membre != fenetre);
            let zone = local.zone();
            local.tuiles.close(fenetre, &zone, &local.regles);
        }
    }
}

/// An island put aside, to have it again later as it is now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IlotGarde {
    ilot: Ilot,
    boites: Vec<(Fenetre, Rect)>,
}

impl IlotGarde {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.ilot.nom
    }

    #[must_use]
    pub fn windows(&self) -> &[Fenetre] {
        &self.ilot.membres
    }
}

/// The layout of an island.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Local {
    tuiles: Tuiles,
    cadre: Rect,
    /// The boxes before it, counted from the corner of the frame.
    avant: Vec<(Fenetre, Rect)>,
    /// Those of the screen, for this layout: told again at each `relayout`.
    #[serde(skip)]
    regles: Regles,
}

impl Local {
    fn zone(&self) -> Zone {
        Zone::new(self.cadre, Marges::default(), &self.regles)
    }

    /// The box each tile gives its window.
    fn boxes(&self) -> Vec<(Fenetre, Rect)> {
        let zone = self.zone();
        let tuiles = self.tuiles.tiles().into_iter();
        tuiles
            .map(|(f, tuile)| (f, self.tuiles.content(&self.regles, f, &tuile, &zone)))
            .collect()
    }

    fn redistribute(&mut self) {
        let zone = self.zone();
        self.tuiles.redistribute(&zone, &self.regles);
    }
}

/// The rules of a screen, for an island of it: its frame has no gap around.
fn within(regles: &Regles, rangement: Rangement) -> Regles {
    Regles {
        rangement,
        autour: Marges::default(),
        ..regles.clone()
    }
}

/// An island, as one sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IlotVu {
    pub nom: String,
    pub couleur: Option<Teinte>,
    /// What it covers, borders included.
    pub cadre: Rect,
    pub membres: Vec<Fenetre>,
    /// The layout of its own, if it has one.
    pub rangement: Option<Rangement>,
    /// It holds the active window.
    pub actif: bool,
}

/// Which windows an island starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choix {
    Active,
    /// The active one and those the magnet glued to it.
    Collees,
    /// All those one sees some of, in this view.
    Vues(Rect),
}

/// What one asks of an island: of the one named, or of the one of the active
/// window.
#[derive(Debug, Clone, PartialEq)]
pub enum GesteIlot {
    Creer(String, Choix),
    /// The active window joins it.
    Ajouter(String),
    /// The active window leaves its own.
    Retirer,
    Renommer(Option<String>, String),
    Colorer(Option<String>, Teinte),
    /// Its windows stay where they are.
    Dissoudre(Option<String>),
    Deplacer(Option<String>, (f64, f64)),
    Agrandir(Option<String>, (f64, f64)),
    /// In the middle of this view.
    Centrer(Option<String>, Rect),
    /// None gives its windows back the boxes they had.
    Ranger(Option<String>, Option<Rangement>),
}

/// What a drag or a push meets: a window, or an island that moves whole.
struct Corps {
    boites: Vec<(Fenetre, Rect)>,
    /// The island each one stands for.
    ilots: Vec<Option<usize>>,
}

impl Ecran {
    fn islands_live(&self) -> bool {
        matches!(self.tuiles, Tuiles::Libre)
    }

    fn island_at(&self, fenetre: Fenetre) -> Option<usize> {
        if self.ilots.is_empty() {
            return None;
        }
        let porte = self.occupant(fenetre);
        let tient = |ilot: &Ilot| ilot.membres.contains(&porte);
        self.ilots.iter().position(tient)
    }

    /// The island that tiles this window.
    pub(super) fn island_tiling(&self, fenetre: Fenetre) -> Option<usize> {
        let ilot = self.island_at(fenetre).filter(|_| self.islands_live())?;
        self.ilots[ilot].local.is_some().then_some(ilot)
    }

    /// True when an island decides of the box of this window.
    #[must_use]
    pub fn is_tiled_in_island(&self, fenetre: Fenetre) -> bool {
        self.island_tiling(fenetre).is_some()
    }

    /// The island of this window.
    #[must_use]
    pub fn island_of(&self, fenetre: Fenetre) -> Option<&str> {
        let ilot = self.island_at(fenetre).filter(|_| self.islands_live())?;
        Some(&self.ilots[ilot].nom)
    }

    /// The islands one sees, in the order they were made.
    #[must_use]
    pub fn islands(&self, regles: &Regles) -> Vec<IlotVu> {
        if !self.islands_live() {
            return Vec::new();
        }
        let actif = self.active().and_then(|active| self.island_at(active));
        let ilots = self.ilots.iter().enumerate();
        ilots
            .filter_map(|(rang, ilot)| {
                let autour = Marges::from(-regles.bordure);
                let cadre = match &ilot.local {
                    Some(local) => local.cadre,
                    None => self.bounds(rang)?.inset(autour),
                };
                Some(IlotVu {
                    nom: ilot.nom.clone(),
                    couleur: ilot.couleur,
                    cadre,
                    membres: ilot.membres.clone(),
                    rangement: ilot.local.as_ref().map(|local| local.tuiles.layout_kind()),
                    actif: actif == Some(rang),
                })
            })
            .collect()
    }

    /// What the windows of this island cover together.
    fn bounds(&self, ilot: usize) -> Option<Rect> {
        let membres = &self.ilots[ilot].membres;
        let boites = self.flottantes.iter().filter(|(f, _)| membres.contains(f));
        boites.map(|(_, boite)| *boite).reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            let (droite, bas) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
            Rect::new(x, y, droite - x, bas - y)
        })
    }

    /// Does what one asks of an island.
    pub fn island(&mut self, geste: &GesteIlot, regles: &Regles) -> Result<(), Refus> {
        if !self.islands_live() {
            return Err(Refus::Etat("les îlots sont du plan libre"));
        }
        let seule = Refus::Etat("aucune fenêtre active");
        let active = self.active().map(|active| self.occupant(active));
        match geste {
            GesteIlot::Creer(nom, choix) => {
                if nom.trim().is_empty() {
                    return Err(Refus::Argument("un îlot a un nom"));
                }
                if self.ilots.iter().any(|ilot| ilot.nom == *nom) {
                    return Err(Refus::Etat("un îlot porte déjà ce nom"));
                }
                let active = active.ok_or(seule)?;
                let membres = match choix {
                    Choix::Active => vec![active],
                    Choix::Collees => {
                        grappes::cluster(&self.flottantes, active, &magnet(regles, None))
                    }
                    Choix::Vues(vue) => self.seen_in(*vue),
                };
                if membres.is_empty() {
                    return Err(Refus::Etat("aucune fenêtre en vue"));
                }
                for membre in &membres {
                    self.leave_island(*membre);
                }
                self.ilots.push(Ilot {
                    nom: nom.clone(),
                    couleur: None,
                    membres,
                    local: None,
                });
            }
            GesteIlot::Ajouter(nom) => {
                let active = active.ok_or(seule)?;
                self.named(Some(nom))?;
                self.join_island(nom, active);
            }
            GesteIlot::Retirer => {
                let active = active.ok_or(seule)?;
                self.named(None)?;
                self.leave_island(active);
            }
            GesteIlot::Renommer(nom, vers) => {
                let ilot = self.named(nom.as_deref())?;
                if vers.trim().is_empty() {
                    return Err(Refus::Argument("un îlot a un nom"));
                }
                let pris = |(rang, autre): (usize, &Ilot)| rang != ilot && autre.nom == *vers;
                if self.ilots.iter().enumerate().any(pris) {
                    return Err(Refus::Etat("un îlot porte déjà ce nom"));
                }
                self.ilots[ilot].nom.clone_from(vers);
            }
            GesteIlot::Colorer(nom, couleur) => {
                let ilot = self.named(nom.as_deref())?;
                self.ilots[ilot].couleur = Some(*couleur);
            }
            GesteIlot::Dissoudre(nom) => {
                let ilot = self.named(nom.as_deref())?;
                self.ilots.remove(ilot);
            }
            GesteIlot::Deplacer(nom, pas) => {
                let ilot = self.named(nom.as_deref())?;
                self.carry_island(ilot, *pas);
            }
            GesteIlot::Agrandir(nom, de) => {
                let ilot = self.named(nom.as_deref())?;
                self.stretch_island(ilot, *de);
            }
            GesteIlot::Centrer(nom, vue) => {
                let ilot = self.named(nom.as_deref())?;
                let local = self.ilots[ilot].local.as_ref();
                let cadre = local.map(|local| local.cadre).or_else(|| self.bounds(ilot));
                let (ici, la) = (cadre.unwrap_or_default().center(), vue.center());
                let pas = ((la.x - ici.x).round(), (la.y - ici.y).round());
                self.carry_island(ilot, pas);
            }
            GesteIlot::Ranger(nom, rangement) => {
                let ilot = self.named(nom.as_deref())?;
                match rangement.filter(|voulu| *voulu != Rangement::Libre) {
                    Some(voulu) => self.tile_island(ilot, voulu, regles),
                    None => self.untile_island(ilot),
                }
            }
        }
        Ok(())
    }

    /// The island of this name, or the one of the active window.
    fn named(&self, nom: Option<&str>) -> Result<usize, Refus> {
        match nom {
            Some(nom) => {
                let ilot = self.ilots.iter().position(|ilot| ilot.nom == nom);
                ilot.ok_or(Refus::Etat("aucun îlot de ce nom"))
            }
            None => {
                let ilot = self.active().and_then(|active| self.island_at(active));
                ilot.ok_or(Refus::Etat("la fenêtre active n'est d'aucun îlot"))
            }
        }
    }

    fn seen_in(&self, vue: Rect) -> Vec<Fenetre> {
        let vues = self.flottantes.iter().filter(|(_, boite)| {
            let l = boite.right().min(vue.right()) - boite.x.max(vue.x);
            let h = boite.bottom().min(vue.bottom()) - boite.y.max(vue.y);
            l > 0.0 && h > 0.0
        });
        vues.map(|(fenetre, _)| *fenetre).collect()
    }

    /// This window goes with those of this island from now on, next to the
    /// active one if the island tiles them.
    pub fn join_island(&mut self, nom: &str, fenetre: Fenetre) {
        let porte = self.occupant(fenetre);
        let Some(boite) = self.floating_box(porte) else {
            return;
        };
        if self.island_of(porte) == Some(nom) {
            return;
        }
        self.leave_island(porte);
        let Some(rang) = self.ilots.iter().position(|ilot| ilot.nom == nom) else {
            return;
        };
        let recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
        let sur = { recentes }.find(|f| self.ilots[rang].membres.contains(f));
        let ilot = &mut self.ilots[rang];
        ilot.membres.push(porte);
        if let Some(local) = &mut ilot.local {
            let (zone, coin) = (local.zone(), local.cadre);
            local.avant.push((porte, boite.translate(-coin.x, -coin.y)));
            let Local { tuiles, regles, .. } = local;
            tuiles.adopt(porte, sur, boite, &zone, regles);
            tuiles.focus(Some(porte), RaisonFocus::Forte, &zone);
        }
        self.pose_island(rang);
    }

    /// This window goes its own way. Without any left, its island is gone.
    pub(super) fn leave_island(&mut self, fenetre: Fenetre) {
        let tient = |ilot: &Ilot| ilot.membres.contains(&fenetre);
        let Some(rang) = self.ilots.iter().position(tient) else {
            return;
        };
        let ilot = &mut self.ilots[rang];
        ilot.forget(fenetre);
        if ilot.membres.is_empty() {
            self.ilots.remove(rang);
            return;
        }
        self.pose_island(rang);
    }

    /// The member that carries a group of tabs is another one.
    pub(super) fn rename_in_islands(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        for ilot in &mut self.ilots {
            ilot.rename(ancienne, nouvelle);
        }
    }

    /// This island as it is now, to have it again later.
    pub fn saved_island(&self, nom: Option<&str>) -> Result<IlotGarde, Refus> {
        if !self.islands_live() {
            return Err(Refus::Etat("les îlots sont du plan libre"));
        }
        let ilot = self.ilots[self.named(nom)?].clone();
        let mut boites = self.flottantes.clone();
        boites.retain(|(f, _)| ilot.membres.contains(f));
        Ok(IlotGarde { ilot, boites })
    }

    /// Makes this island again, in place of the one of this name: for each
    /// window it had, `qui` says which one stands for it now. The others are
    /// left out of it.
    pub fn restore_island(
        &mut self,
        garde: &IlotGarde,
        qui: &[(Fenetre, Fenetre)],
        regles: &Regles,
    ) -> Result<(), Refus> {
        if !self.islands_live() {
            return Err(Refus::Etat("les îlots sont du plan libre"));
        }
        let mut pris: Vec<(Fenetre, Fenetre)> = Vec::new();
        for (ancienne, nouvelle) in qui {
            let porte = self.occupant(*nouvelle);
            let connue = garde.ilot.membres.contains(ancienne);
            let deja = pris.iter().any(|(a, n)| a == ancienne || *n == porte);
            if connue && !deja && self.floating_box(porte).is_some() {
                pris.push((*ancienne, porte));
            }
        }
        if pris.is_empty() {
            return Err(Refus::Etat("aucune fenêtre de cet îlot n'est là"));
        }
        let mut ilot = garde.ilot.clone();
        if let Some(local) = &mut ilot.local {
            local.regles = within(regles, local.tuiles.layout_kind());
            local.tuiles.constrain(&self.minimums);
        }
        // Two of them may have traded their numbers.
        let passage = |rang: usize| Fenetre(u64::MAX - rang as u64);
        for (rang, ancienne) in garde.ilot.membres.iter().enumerate() {
            ilot.rename(*ancienne, passage(rang));
        }
        for (rang, ancienne) in garde.ilot.membres.iter().enumerate() {
            match pris.iter().find(|(a, _)| a == ancienne) {
                Some((_, nouvelle)) => ilot.rename(passage(rang), *nouvelle),
                None => ilot.forget(passage(rang)),
            }
        }
        for (ancienne, nouvelle) in &pris {
            self.leave_island(*nouvelle);
            if let Some((_, boite)) = garde.boites.iter().find(|(f, _)| f == ancienne) {
                self.put(*nouvelle, *boite);
            }
        }
        self.ilots.retain(|autre| autre.nom != ilot.nom);
        if let Some(local) = &mut ilot.local {
            local.redistribute();
        }
        self.ilots.push(ilot);
        self.pose_island(self.ilots.len() - 1);
        Ok(())
    }

    fn tile_island(&mut self, rang: usize, rangement: Rangement, regles: &Regles) {
        let active = self.active().map(|active| self.occupant(active));
        let Some(bornes) = self.bounds(rang) else {
            return;
        };
        let membres = &self.ilots[rang].membres;
        let mut fenetres = self.flottantes.clone();
        fenetres.retain(|(f, _)| membres.contains(f));
        sort_for_reading(&mut fenetres);
        let deja = self.ilots[rang].local.take();
        let (cadre, avant) = match deja {
            // From a layout to another, the frame and the boxes from before
            // both stay.
            Some(local) => {
                let ordre: Vec<_> = local.tuiles.tiles().into_iter().map(|(f, _)| f).collect();
                fenetres.sort_by_key(|(f, _)| ordre.iter().position(|autre| autre == f));
                (local.cadre, local.avant)
            }
            None => {
                let cadre = bornes.inset((-regles.bordure).into());
                let coin = |(f, boite): &(Fenetre, Rect)| (*f, boite.translate(-cadre.x, -cadre.y));
                (cadre, fenetres.iter().map(coin).collect())
            }
        };
        let mut local = Local {
            tuiles: Tuiles::new(rangement),
            cadre,
            avant,
            regles: within(regles, rangement),
        };
        let zone = local.zone();
        local.tuiles.constrain(&self.minimums);
        let mut sur = None;
        for (fenetre, boite) in &fenetres {
            local
                .tuiles
                .adopt(*fenetre, sur, *boite, &zone, &local.regles);
            sur = Some(*fenetre);
        }
        if active.is_some_and(|active| self.ilots[rang].membres.contains(&active)) {
            local.tuiles.focus(active, RaisonFocus::Forte, &zone);
        }
        self.ilots[rang].local = Some(local);
        self.pose_island(rang);
    }

    fn untile_island(&mut self, rang: usize) {
        let Some(local) = self.ilots[rang].local.take() else {
            return;
        };
        for (fenetre, boite) in local.avant {
            let boite = boite.translate(local.cadre.x, local.cadre.y);
            self.put(fenetre, boite);
        }
    }

    fn put(&mut self, fenetre: Fenetre, boite: Rect) {
        if let Some((_, place)) = self.flottantes.iter_mut().find(|(f, _)| *f == fenetre) {
            *place = boite;
        }
    }

    /// Gives the windows of this island the boxes of its tiles.
    fn pose_island(&mut self, rang: usize) {
        if !self.islands_live() {
            return;
        }
        let local = self.ilots.get(rang).and_then(|ilot| ilot.local.as_ref());
        for (fenetre, boite) in local.map(Local::boxes).unwrap_or_default() {
            self.put(fenetre, boite);
        }
    }

    /// The screen was measured again, or its rules changed.
    pub(super) fn relayout_islands(&mut self, regles: &Regles) {
        for rang in 0..self.ilots.len() {
            if let Some(local) = &mut self.ilots[rang].local {
                local.regles = within(regles, local.tuiles.layout_kind());
                local.tuiles.constrain(&self.minimums);
                local.redistribute();
            }
            self.pose_island(rang);
        }
    }

    /// The plan moved by so much under its windows.
    pub(super) fn shift_islands(&mut self, pas: (f64, f64)) {
        for local in self.ilots.iter_mut().filter_map(|i| i.local.as_mut()) {
            local.cadre = local.cadre.translate(pas.0, pas.1);
            local.redistribute();
        }
    }

    /// Moves an island with all its windows.
    pub(super) fn carry_island(&mut self, rang: usize, (dx, dy): (f64, f64)) {
        if let Some(local) = &mut self.ilots[rang].local {
            local.cadre = local.cadre.translate(dx, dy);
            local.redistribute();
            self.pose_island(rang);
            return;
        }
        let membres = &self.ilots[rang].membres;
        for (fenetre, boite) in &mut self.flottantes {
            if membres.contains(fenetre) {
                *boite = boite.translate(dx, dy);
            }
        }
    }

    /// Stretches an island from its corner: the frame its windows share, or
    /// else each of them, in proportion.
    fn stretch_island(&mut self, rang: usize, (dl, dh): (f64, f64)) {
        if let Some(local) = &mut self.ilots[rang].local {
            local.cadre.l = (local.cadre.l + dl).max(PETIT);
            local.cadre.h = (local.cadre.h + dh).max(PETIT);
            local.redistribute();
            self.pose_island(rang);
            return;
        }
        let Some(bornes) = self.bounds(rang) else {
            return;
        };
        let fois = |long: f64, de: f64| ((long + de).max(PETIT)) / long.max(1.0);
        let (fx, fy) = (fois(bornes.l, dl), fois(bornes.h, dh));
        let membres = &self.ilots[rang].membres;
        for (fenetre, boite) in &mut self.flottantes {
            if membres.contains(fenetre) {
                let x = bornes.x + (boite.x - bornes.x) * fx;
                let y = bornes.y + (boite.y - bornes.y) * fy;
                let (l, h) = ((boite.l * fx).max(PETIT), (boite.h * fy).max(PETIT));
                *boite = Rect::new(x, y, l, h).pixel_snapped();
            }
        }
    }

    /// The window its island shows alone, like `monocle` does.
    fn shown_alone(&self, rang: usize) -> Option<Fenetre> {
        let local = self.ilots[rang].local.as_ref()?;
        if !local.tuiles.one_at_a_time() {
            return None;
        }
        let mut recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
        recentes.find(|f| self.ilots[rang].membres.contains(f))
    }

    /// True for a window its island does not show: behind the one it shows
    /// alone, or on the part of a scrolling tape that is out of the frame.
    pub(super) fn hidden_by_island(&self, porte: Fenetre, seul_derriere: bool) -> bool {
        let Some(rang) = self.island_tiling(porte) else {
            return false;
        };
        if let Some(montree) = self.shown_alone(rang) {
            return montree != porte;
        }
        let active = self.active().map(|active| self.occupant(active));
        let dehors = |local: &Local| {
            if local.tuiles.layout_kind() != Rangement::Defilant || active == Some(porte) {
                return false;
            }
            let cadre = local.cadre.inset((-1.0).into());
            let boite = self.floating_box(porte).unwrap_or_default();
            boite.clamped_to(&cadre) != boite
        };
        !seul_derriere && self.ilots[rang].local.as_ref().is_some_and(dehors)
    }

    /// A window took the keyboard: the tape of its island follows it.
    pub(super) fn focus_in_island(&mut self, porte: Fenetre, raison: RaisonFocus) {
        if let Some(rang) = self.island_tiling(porte)
            && let Some(local) = &mut self.ilots[rang].local
        {
            let zone = local.zone();
            local.tuiles.focus(Some(porte), raison, &zone);
            self.pose_island(rang);
        }
    }

    /// Does this to the layout of the island that tiles this window. None if
    /// none does.
    fn in_island<R>(
        &mut self,
        porte: Fenetre,
        fait: impl FnOnce(&mut Tuiles, &Zone, &Regles) -> R,
    ) -> Option<R> {
        let rang = self.island_tiling(porte)?;
        let local = self.ilots[rang].local.as_mut()?;
        let zone = local.zone();
        let rendu = fait(&mut local.tuiles, &zone, &local.regles);
        self.pose_island(rang);
        Some(rendu)
    }

    /// Pulls a corner of this window, if an island tiles it.
    pub(super) fn resize_in_island(
        &mut self,
        porte: Fenetre,
        de: (f64, f64),
        coin: Option<Coin>,
    ) -> bool {
        let fait = self.in_island(porte, |tuiles, zone, regles| {
            tuiles.resize(porte, de, coin, zone, regles);
        });
        fait.is_some()
    }

    /// Moves this window among the tiles of its island. True if one tiles
    /// it: it never leaves it this way.
    pub(super) fn move_in_island(&mut self, porte: Fenetre, sens: Sens) -> bool {
        let Some(rang) = self.island_tiling(porte) else {
            return false;
        };
        let voisine = self.neighbor(sens).map(|voisine| self.occupant(voisine));
        let voisine = voisine.filter(|voisine| self.ilots[rang].membres.contains(voisine));
        self.in_island(porte, |tuiles, zone, regles| {
            tuiles.move_window(porte, sens, voisine, zone, regles);
        });
        true
    }

    /// Swaps two windows one of which an island tiles. True if it could: both
    /// must be of the same one. None if no island has a say.
    pub(super) fn swap_in_island(&mut self, a: Fenetre, b: Fenetre) -> Option<bool> {
        let (chez_a, chez_b) = (self.island_tiling(a), self.island_tiling(b));
        chez_a.or(chez_b)?;
        if chez_a != chez_b {
            return Some(false);
        }
        self.in_island(a, |tuiles, zone, regles| tuiles.swap(a, b, zone, regles));
        Some(true)
    }

    /// A message of the layouts, for the island that tiles the active window.
    /// None if none does.
    pub(super) fn message_to_island(
        &mut self,
        active: Fenetre,
        message: &str,
    ) -> Option<Result<Option<Fenetre>, Refus>> {
        let rang = self.island_tiling(active)?;
        if self.shown_alone(rang).is_some() && message.trim() == "focus last" {
            let membres = &self.ilots[rang].membres;
            let mut recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
            return Some(Ok(recentes.find(|f| *f != active && membres.contains(f))));
        }
        self.in_island(active, |tuiles, zone, regles| {
            tuiles.handle_message(Some(active), message, zone, regles)
        })
    }

    /// What a dragged window meets: each window, but one body for an island
    /// that tiles its own, and for the one that moves whole.
    fn bodies(&self, entier: Option<usize>, bordure: f64) -> Corps {
        let mut corps = Corps {
            boites: Vec::new(),
            ilots: Vec::new(),
        };
        for (fenetre, boite) in &self.flottantes {
            let ilot = self.island_at(*fenetre).filter(|_| self.islands_live());
            let local = ilot.and_then(|ilot| self.ilots[ilot].local.as_ref());
            let ilot = ilot.filter(|ilot| local.is_some() || entier == Some(*ilot));
            if ilot.is_some() && corps.ilots.contains(&ilot) {
                continue;
            }
            let boite = match (ilot, local) {
                (_, Some(local)) => local.cadre.inset(bordure.into()),
                (Some(ilot), None) => self.bounds(ilot).unwrap_or(*boite),
                (None, None) => *boite,
            };
            corps.boites.push((*fenetre, boite));
            corps.ilots.push(ilot);
        }
        corps
    }

    /// The body this window is part of.
    fn body_of(&self, corps: &Corps, porte: Fenetre) -> Option<usize> {
        let ilot = self.island_at(porte);
        let sien = |(rang, (fenetre, _)): (usize, &(Fenetre, Rect))| match corps.ilots[rang] {
            Some(autre) => ilot == Some(autre),
            None => *fenetre == porte,
        };
        corps.boites.iter().enumerate().position(sien)
    }

    /// Does this to the bodies, this window being in hand, and puts each
    /// window where its body went. `entier`, its whole island is in hand.
    pub(super) fn with_bodies<R>(
        &mut self,
        porte: Fenetre,
        entier: bool,
        bordure: f64,
        fait: impl FnOnce(&mut Vec<(Fenetre, Rect)>, usize) -> R,
    ) -> Option<R> {
        let ilot = self.island_at(porte).filter(|_| entier);
        let mut corps = self.bodies(ilot, bordure);
        let rang = self.body_of(&corps, porte)?;
        let avant = corps.boites.clone();
        let rendu = fait(&mut corps.boites, rang);
        for (rang, ((_, avant), (fenetre, apres))) in avant.iter().zip(&corps.boites).enumerate() {
            if avant == apres {
                continue;
            }
            match corps.ilots[rang] {
                Some(ilot) => self.carry_island(ilot, (apres.x - avant.x, apres.y - avant.y)),
                None => self.put(*fenetre, *apres),
            }
        }
        Some(rendu)
    }

    /// The bodies as they stand, and the one of this window among them.
    pub(super) fn bodies_around(
        &self,
        porte: Fenetre,
        entier: bool,
        bordure: f64,
    ) -> (Vec<(Fenetre, Rect)>, Option<usize>) {
        let ilot = self.island_at(porte).filter(|_| entier);
        let corps = self.bodies(ilot, bordure);
        let rang = self.body_of(&corps, porte);
        (corps.boites, rang)
    }

    /// Carries the island of this name by its frame, as [`Ecran::drag`] does
    /// of a window.
    pub fn drag_island(
        &mut self,
        nom: &str,
        pas: (f64, f64),
        retenue: (f64, f64),
        vue: Option<&Vue>,
        regles: &Regles,
    ) -> (f64, f64) {
        let ilot = self.ilots.iter().find(|ilot| ilot.nom == nom);
        let Some(premiere) = ilot.and_then(|ilot| ilot.membres.first().copied()) else {
            return (0.0, 0.0);
        };
        self.drag_body(premiere, true, pas, retenue, vue, regles)
    }

    pub(super) fn drag_body(
        &mut self,
        porte: Fenetre,
        entier: bool,
        pas: (f64, f64),
        retenue: (f64, f64),
        vue: Option<&Vue>,
        regles: &Regles,
    ) -> (f64, f64) {
        let aimant = magnet(regles, vue);
        let rendue = self.with_bodies(porte, entier, regles.bordure, |corps, rang| {
            let menee = corps[rang].0;
            grappes::drag(corps, menee, pas, retenue, &aimant)
        });
        rendue.unwrap_or_default()
    }
}
