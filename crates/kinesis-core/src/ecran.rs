//! A virtual screen: its windows, tiled, floating or fullscreen, some
//! tabbed together in a group.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::grappes::{self, Aimant, Guide, Vue};
use crate::tuiles::{Coin, Minimums, RaisonFocus, Rangement, Refus, Regles, Tuiles, Zone};
use crate::voisinage::{Candidate, ahead, neighbor};
use crate::{Fenetre, Marges, Point, Rect, Sens};

mod ilots;

use ilots::Ilot;
pub use ilots::{Choix, GesteIlot, IlotGarde, IlotVu, Teinte};

/// A floating window being dragged does not vanish: this is Hyprland's
/// minimum.
const MINIMUM: f64 = 20.0;
/// How far aside a window goes of one that has its very place.
const MARCHE: f64 = 32.0;

/// This floating box, grown by `dx` and `dy` pixels, pulling this corner.
pub(crate) fn resized(boite: &Rect, (dx, dy): (f64, f64), coin: Option<Coin>) -> Rect {
    let Some(coin) = coin else {
        return Rect::around(boite.center(), boite.l + dx, boite.h + dy);
    };
    // The opposite corner does not move.
    let tirer = |debut: f64, longueur: f64, d: f64, au_debut: bool| {
        let voulue = (longueur + if au_debut { -d } else { d }).max(MINIMUM);
        let debut = if au_debut {
            debut + longueur - voulue
        } else {
            debut
        };
        (debut, voulue)
    };
    let (x, l) = tirer(boite.x, boite.l, dx, coin.gauche);
    let (y, h) = tirer(boite.y, boite.h, dy, coin.haut);
    Rect::new(x, y, l, h)
}

/// Puts these boxes in the order one reads them in: by rows, each from the
/// left. A box is of the row whose first one reaches past its middle.
fn sort_for_reading(boites: &mut [(Fenetre, Rect)]) {
    boites.sort_by(|(_, a), (_, b)| a.y.total_cmp(&b.y));
    let mut reste = boites;
    while let Some((_, premiere)) = reste.first() {
        let bas = premiere.bottom();
        // The first one is of its own row, even without a height.
        let fin = reste[1..]
            .iter()
            .position(|(_, boite)| boite.center().y >= bas)
            .map_or(reste.len(), |rang| rang + 1);
        let (rangee, suite) = reste.split_at_mut(fin);
        rangee.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
        reste = suite;
    }
}

/// How far from the edge of the screen the box of a tile stands.
fn framed(regles: &Regles) -> Marges {
    let (autour, bordure) = (regles.autour, regles.bordure);
    Marges {
        haut: autour.haut + bordure,
        droite: autour.droite + bordure,
        bas: autour.bas + bordure,
        gauche: autour.gauche + bordure,
    }
}

/// The magnetism these settings give to the free plan, seen from there.
fn magnet(regles: &Regles, vue: Option<&Vue>) -> Aimant {
    let pixel = vue.map_or(1.0, |vue| vue.pixel);
    Aimant {
        seuil: regles.aimant * pixel,
        decrochage: regles.libre.decrochage * pixel,
        centres: regles.libre.centres,
        grille: regles.libre.grille,
        vu: vue.map(|vue| vue.cadre),
        bords: regles.libre.vue.then(|| framed(regles)),
        bordure: regles.bordure,
        ecart_x: regles.entre.gauche + regles.entre.droite + 2.0 * regles.bordure,
        ecart_y: regles.entre.haut + regles.entre.bas + 2.0 * regles.bordure,
    }
}

/// How a window covers its screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Plein {
    /// The whole screen, without border.
    Entier,
    /// What the bars leave, with its border; and the gap around tiles if it
    /// is one.
    Maximise,
}

/// The state of a window on its screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Rangee,
    Flottante,
    Pleine(Plein),
}

/// A window and its place, without the border.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub fenetre: Fenetre,
    pub boite: Rect,
    pub etat: Etat,
    /// Hidden by a fullscreen window, or behind the visible one of its group.
    pub cachee: bool,
    /// Hidden because a special workspace covers its screen. The client is
    /// still told visible: only the render keeps it out.
    pub masquee: bool,
}

/// A tabbed group: one tile, one window visible, the others behind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Groupe {
    /// The windows, in tab order.
    membres: Vec<Fenetre>,
    /// The index of the visible one.
    actif: usize,
    /// Locked: no window joins it by itself.
    verrou: bool,
    /// Denied: no window is moved into it.
    refuse: bool,
    /// What it measured the last time it floated.
    #[serde(default)]
    mesure: Option<(f64, f64)>,
}

/// How a window left its group.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sortie {
    /// It was in none.
    Aucune,
    /// It was the last one: it keeps the place of the group for itself.
    Seule,
    /// The others stay, where they were.
    Reste,
}

/// What leaves a screen for another: a window, or its whole group.
#[derive(Debug, Clone)]
pub(crate) struct Colis {
    membres: Vec<Fenetre>,
    groupe: Option<Groupe>,
    /// Its box, if it floated.
    pub(crate) boite: Option<Rect>,
    /// It only floated because everything did, where it was.
    d_office: bool,
}

impl Groupe {
    /// The visible one.
    fn courant(&self) -> Fenetre {
        self.membres[self.actif]
    }

    /// A group around this window alone.
    fn autour(fenetre: Fenetre) -> Self {
        Self {
            membres: vec![fenetre],
            actif: 0,
            verrou: false,
            refuse: false,
            mesure: None,
        }
    }

    /// The windows, in tab order.
    #[must_use]
    pub fn membres(&self) -> &[Fenetre] {
        &self.membres
    }

    /// The visible one, told from the outside.
    #[must_use]
    pub fn actif(&self) -> Fenetre {
        self.courant()
    }

    #[must_use]
    pub fn verrou(&self) -> bool {
        self.verrou
    }
}

/// What a screen keeps of a layout it left, to find it again as it was.
///
/// Nobody tells it what closes or opens meanwhile: it is brought up to date
/// when the layout comes back. Only the names of the carriers are followed.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Garde {
    /// The tree, the shares, the columns, the order.
    Tuiles(Tuiles),
    /// The boxes of the free plan, from the lowest to the highest.
    Boites(Vec<(Fenetre, Rect)>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Ecran {
    zone: Zone,
    tuiles: Tuiles,
    /// From the lowest to the highest.
    flottantes: Vec<(Fenetre, Rect)>,
    pleine: Option<(Fenetre, Plein)>,
    /// The floating windows opened on top of the fullscreen one: they stay
    /// visible. A group is there by the member that carries it.
    dessus: Vec<Fenetre>,
    /// From the oldest active one to the one that is.
    recentes: Vec<Fenetre>,
    /// Those without the keyboard: forever, or until it is given to them.
    muettes: HashMap<Fenetre, bool>,
    /// What a window measured the last time it floated.
    mesures: HashMap<Fenetre, (f64, f64)>,
    /// The tabbed groups, by the member that carries their tile, or their
    /// box when they float.
    groupes: BTreeMap<Fenetre, Groupe>,
    /// Every group of every screen is locked: none takes a window in.
    groupes_verrouilles: bool,
    /// Those that float because the free plan floats everything: where there
    /// are tiles, they take one.
    #[serde(default)]
    d_office: BTreeSet<Fenetre>,
    /// The layouts this screen had, each as it was left.
    #[serde(default)]
    gardes: BTreeMap<Rangement, Garde>,
    /// The spatial groups of the free plan.
    #[serde(default)]
    ilots: Vec<Ilot>,
    /// What the windows need at least: a group counts for its largest member.
    #[serde(skip)]
    minimums: Arc<Minimums>,
}

impl Ecran {
    #[must_use]
    pub fn new(ecran: Rect, reserve: Marges, regles: &Regles) -> Self {
        Self {
            zone: Zone::new(ecran, reserve, regles),
            tuiles: Tuiles::new(regles.rangement),
            ..Self::default()
        }
    }

    /// Redoes the layout, after a change of screen, bars or settings.
    ///
    /// A change of layout loses nothing: see [`Self::change_layout`].
    pub fn relayout(&mut self, ecran: Rect, reserve: Marges, regles: &Regles) {
        // The view moves in the cell with the size of the monitor: a
        // floating window keeps its place around the middle of it.
        let avant = self.zone.ecran;
        if avant.l > 0.0 {
            let glisse = |ici: f64, long: f64, la: f64, avant: f64| ici - la + (long - avant) / 2.0;
            let dx = |boite: &Rect| glisse(ecran.x, ecran.l, avant.x, avant.l).round() + boite.x;
            let dy = |boite: &Rect| glisse(ecran.y, ecran.h, avant.y, avant.h).round() + boite.y;
            let gardees = match self.gardes.get_mut(&Rangement::Libre) {
                Some(Garde::Boites(boites)) => boites.as_mut_slice(),
                _ => &mut [],
            };
            for (_, boite) in self.flottantes.iter_mut().chain(gardees) {
                (boite.x, boite.y) = (dx(boite), dy(boite));
            }
            let origine = Rect::default();
            let pas = (dx(&origine), dy(&origine));
            if pas != (0.0, 0.0) {
                self.shift_islands(pas);
            }
        }
        self.zone = Zone::new(ecran, reserve, regles);
        if self.tuiles.layout_kind() == regles.rangement {
            self.tuiles.redistribute(&self.zone, regles);
        } else {
            self.change_layout(regles);
        }
        self.relayout_islands(regles);
    }

    /// Tells what each window needs at least, without gaps nor border. The
    /// tiles are shared again only if it changes something.
    pub fn set_minimums(&mut self, minimums: &Arc<Minimums>, regles: &Regles) {
        let mut siens = Arc::clone(minimums);
        for (tete, groupe) in &self.groupes {
            let membres = groupe.membres.iter().filter_map(|m| minimums.get(m));
            let grand = membres.copied().reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
            if let Some(grand) = grand.filter(|grand| minimums.get(tete) != Some(grand)) {
                Arc::make_mut(&mut siens).insert(*tete, grand);
            }
        }
        if Arc::ptr_eq(&siens, &self.minimums) || siens == self.minimums {
            return;
        }
        self.minimums = siens;
        self.tuiles.constrain(&self.minimums);
        self.tuiles.redistribute(&self.zone, regles);
        self.relayout_islands(regles);
    }

    /// Leaves a layout for another, and keeps the one it leaves.
    ///
    /// A layout this screen already had comes back as it was: the windows
    /// that left since are taken out, those that came enter it, and the
    /// keyboard does not move. One it never had is made from what shows: the
    /// free plan takes each window at the very box of its tile, a tiled
    /// layout takes them in their order — from the free plan, the order the
    /// eye reads them in.
    ///
    /// A window that floats by itself, and not because the free plan floats
    /// everything, has no part in it.
    fn change_layout(&mut self, regles: &Regles) {
        let quitte = self.tuiles.layout_kind();
        let garde = self.gardes.remove(&regles.rangement);
        let mut fenetres = if quitte == Rangement::Libre {
            let (rendues, restent) = std::mem::take(&mut self.flottantes)
                .into_iter()
                .partition(|(f, _)| self.d_office.contains(f));
            self.flottantes = restent;
            self.d_office.clear();
            rendues
        } else {
            self.shown_tiles(regles)
        };
        let laissee = std::mem::replace(&mut self.tuiles, Tuiles::new(regles.rangement));
        self.tuiles.constrain(&self.minimums);
        self.gardes.insert(
            quitte,
            match laissee {
                Tuiles::Libre => Garde::Boites(fenetres.clone()),
                tuiles => Garde::Tuiles(tuiles),
            },
        );
        match garde {
            Some(Garde::Boites(boites)) => self.float_again(boites, fenetres, regles),
            Some(Garde::Tuiles(tuiles)) => self.tile_again(tuiles, &fenetres, regles),
            None if regles.rangement == Rangement::Libre => {
                self.float_again(Vec::new(), fenetres, regles);
            }
            None if quitte == Rangement::Libre => {
                sort_for_reading(&mut fenetres);
                let tuiles = Tuiles::new(regles.rangement);
                self.tile_again(tuiles, &fenetres, regles);
            }
            None => {
                let fenetres = fenetres.into_iter().map(|(f, _)| f);
                self.tuiles.take_over(fenetres, &self.zone, regles);
            }
        }
        if let Some(active) = self.active().map(|active| self.occupant(active)) {
            // The tape shows the window that has the keyboard.
            self.tuiles
                .focus(Some(active), RaisonFocus::Forte, &self.zone);
        }
    }

    /// The tiled windows, each at the box it shows, gaps and border off.
    fn shown_tiles(&self, regles: &Regles) -> Vec<(Fenetre, Rect)> {
        let mut tuiles = self.tuiles.tiles();
        for (fenetre, tuile) in &mut tuiles {
            *tuile = self.tuiles.content(regles, *fenetre, tuile, &self.zone);
        }
        tuiles
    }

    /// This screen, as it was remembered, brought up to date (DRI-4): the
    /// windows `vivantes` no longer holds have left it, and those of
    /// `present` it did not know come in, at the box they float at, or
    /// tiled where there is room. The keyboard goes back where it was.
    pub(crate) fn recalled(
        &self,
        present: &Self,
        vivantes: &[Fenetre],
        (cadre, reserve): (Rect, Marges),
        regles: &Regles,
    ) -> Self {
        let mut ecran = self.clone();
        for fenetre in &self.recentes {
            if !vivantes.contains(fenetre) {
                ecran.close(*fenetre, regles);
            }
        }
        ecran.relayout(cadre, reserve, regles);
        ecran.groupes_verrouilles = present.groupes_verrouilles;
        let (active, pleine) = (ecran.active(), ecran.pleine);
        let milieu = cadre.center();
        for fenetre in &present.recentes {
            if ecran.contains(*fenetre) {
                continue;
            }
            // A group made since then comes in whole; one whose other
            // members have a place of their own here comes apart.
            let membres = present.group_of_members(*fenetre);
            let ensemble = membres.len() > 1 && membres.iter().all(|m| !self.contains(*m));
            let tete = if ensemble { membres[0] } else { *fenetre };
            ecran.receive(tete, present.floating_box(tete), milieu, regles);
            if ensemble && let Some((_, groupe)) = present.group_of(tete) {
                ecran.add_group(tete, groupe.clone());
            }
            if let Some(a_jamais) = present.muettes.get(fenetre) {
                ecran.muettes.insert(*fenetre, *a_jamais);
            }
        }
        if let Some(active) = active {
            ecran.focus(active);
        }
        if let Some((fenetre, plein)) = pleine {
            ecran.cover(fenetre, Some(plein));
        }
        ecran
    }

    /// Gives these windows to the free plan: each goes back to the box it had
    /// there, in the same pile. One that had none keeps the box it shows,
    /// beside what it would cover of the others. The tabbed groups survive
    /// whole: the member that carried the tile carries the box.
    fn float_again(
        &mut self,
        boites: Vec<(Fenetre, Rect)>,
        fenetres: Vec<(Fenetre, Rect)>,
        regles: &Regles,
    ) {
        let (connues, neuves): (Vec<_>, Vec<_>) = fenetres
            .into_iter()
            .partition(|(f, _)| boites.iter().any(|(connue, _)| connue == f));
        let mut posees = boites;
        posees.retain(|(f, _)| connues.iter().any(|(connue, _)| connue == f));
        let premiere_fois = posees.is_empty();
        for (fenetre, boite) in neuves {
            let boite = if premiere_fois {
                boite
            } else {
                let libre = grappes::free_spot(&posees, boite, &magnet(regles, None));
                // Better one over another than one nobody sees.
                let vue = self.zone.ecran.contains(libre.center());
                if vue { libre } else { boite }
            };
            posees.push((fenetre, boite));
        }
        for (fenetre, boite) in posees {
            self.flottantes.push((fenetre, boite));
            self.set_matter_of_course(fenetre, true);
        }
    }

    /// Gives these windows to a tiled layout that was left, or is empty:
    /// those it no longer holds leave it, those it does not know enter it.
    fn tile_again(&mut self, tuiles: Tuiles, fenetres: &[(Fenetre, Rect)], regles: &Regles) {
        self.tuiles = tuiles;
        self.tuiles.constrain(&self.minimums);
        self.tuiles.redistribute(&self.zone, regles);
        let connues: BTreeSet<_> = self.tuiles.tiles().into_iter().map(|(f, _)| f).collect();
        let presentes: BTreeSet<_> = fenetres.iter().map(|(f, _)| *f).collect();
        for partie in connues.difference(&presentes) {
            self.tuiles.close(*partie, &self.zone, regles);
        }
        let mut sur = self.tuiles.tiles().last().map(|(f, _)| *f);
        for (fenetre, boite) in fenetres.iter().filter(|(f, _)| !connues.contains(f)) {
            self.tuiles.adopt(*fenetre, sur, *boite, &self.zone, regles);
            sur = Some(*fenetre);
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.recentes.is_empty()
    }

    /// Every window it holds, tiled, floating or full screen, without order.
    #[must_use]
    pub fn windows(&self) -> &[Fenetre] {
        &self.recentes
    }

    /// How many windows are tiled, and how many float; all of them, or those
    /// a fullscreen window does not hide.
    #[must_use]
    pub fn counts(&self, visibles: bool) -> (usize, usize) {
        let Some((pleine, _)) = self.pleine.filter(|_| visibles) else {
            return (self.tuiles.tiles().len(), self.flottantes.len());
        };
        let flotte = usize::from(self.is_floating(pleine));
        (1 - flotte, self.dessus.len() + flotte)
    }

    /// The tile a new window would share: the active one's, or the whole
    /// place.
    fn tile_to_share(&self) -> Option<Rect> {
        self.tuiles.tile_of(self.occupant(self.active()?))
    }

    #[must_use]
    pub fn contains(&self, fenetre: Fenetre) -> bool {
        self.recentes.contains(&fenetre)
    }

    /// The window that has the keyboard when the screen has it.
    #[must_use]
    pub fn active(&self) -> Option<Fenetre> {
        let parlantes = self.recentes.iter().rev();
        parlantes.copied().find(|f| !self.muettes.contains_key(f))
    }

    /// The group of this window, and the window that carries its tile.
    #[must_use]
    pub fn group_of(&self, fenetre: Fenetre) -> Option<(Fenetre, &Groupe)> {
        let (tete, groupe) = self
            .groupes
            .iter()
            .find(|(_, g)| g.membres.contains(&fenetre))?;
        Some((*tete, groupe))
    }

    /// The tab order of this window's group, without it if it has none.
    #[must_use]
    pub fn group_of_members(&self, fenetre: Fenetre) -> &[Fenetre] {
        self.group_of(fenetre)
            .map(|(_, groupe)| groupe.membres())
            .unwrap_or(&[])
    }

    /// Every group of the screen: (its first window, its tab order, its
    /// visible one, whether it is locked).
    #[must_use]
    pub fn groups(&self) -> Vec<(Fenetre, Vec<Fenetre>, Fenetre, bool)> {
        self.groupes
            .iter()
            .map(|(tete, groupe)| {
                (
                    *tete,
                    groupe.membres().to_vec(),
                    groupe.actif(),
                    groupe.verrou(),
                )
            })
            .collect()
    }

    /// True if this window is in a group and is not its visible one.
    #[must_use]
    pub fn grouped_behind(&self, fenetre: Fenetre) -> bool {
        self.group_of(fenetre)
            .is_some_and(|(_, g)| g.courant() != fenetre)
    }

    /// The member that carries the place of this window's group, or the
    /// window itself.
    fn occupant(&self, fenetre: Fenetre) -> Fenetre {
        self.group_of(fenetre).map_or(fenetre, |(tete, _)| tete)
    }

    /// Its tile, or its box if it floats; those of its group in a group.
    fn window_box(&self, fenetre: Fenetre) -> Option<Rect> {
        self.floating_box(fenetre)
            .or_else(|| self.tuiles.tile_of(self.occupant(fenetre)))
    }

    /// The box of a floating window, or of its floating group.
    fn floating_mut(&mut self, fenetre: Fenetre) -> Option<&mut Rect> {
        let porte = self.occupant(fenetre);
        let mut flottantes = self.flottantes.iter_mut();
        flottantes
            .find(|(f, _)| *f == porte)
            .map(|(_, boite)| boite)
    }

    /// Remembers the size a window asks for, for when it floats, unless it
    /// already floated.
    pub fn note_size(&mut self, fenetre: Fenetre, taille: (f64, f64)) {
        if self.contains(fenetre) {
            self.mesures.entry(fenetre).or_insert(taille);
        }
    }

    /// Makes `nouvelle` carry the place `ancienne` carried.
    fn rename_carrier(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        self.tuiles.replace(ancienne, nouvelle);
        self.rename_in_islands(ancienne, nouvelle);
        for garde in self.gardes.values_mut() {
            match garde {
                Garde::Tuiles(tuiles) => tuiles.pass_place(ancienne, nouvelle),
                Garde::Boites(boites) => {
                    for (fenetre, _) in boites {
                        if *fenetre == ancienne {
                            *fenetre = nouvelle;
                        } else if *fenetre == nouvelle {
                            *fenetre = ancienne;
                        }
                    }
                }
            }
        }
        if self.d_office.contains(&ancienne) {
            self.d_office.insert(nouvelle);
        }
        let flottantes = self.flottantes.iter_mut().map(|(f, _)| f);
        for fenetre in flottantes.chain(self.dessus.iter_mut()) {
            if *fenetre == ancienne {
                *fenetre = nouvelle;
            }
        }
    }

    /// Takes this window out of its group, without giving it a place. The
    /// visible one moves the way Hyprland's `CGroup::remove` does.
    fn leave_group(&mut self, fenetre: Fenetre) -> Sortie {
        let Some((tete, groupe)) = self.group_of(fenetre) else {
            return Sortie::Aucune;
        };
        let mut groupe = groupe.clone();
        self.groupes.remove(&tete);
        if groupe.membres.len() == 1 {
            return Sortie::Seule;
        }
        let rang = groupe.membres.iter().position(|m| *m == fenetre);
        let rang = rang.unwrap_or_default();
        if (groupe.actif >= rang && rang != 0)
            || (groupe.actif >= groupe.membres.len() - 1 && groupe.actif > 0)
        {
            groupe.actif -= 1;
        }
        groupe.membres.remove(rang);
        let porte = if fenetre == tete {
            self.rename_carrier(tete, groupe.membres[0]);
            groupe.membres[0]
        } else {
            tete
        };
        self.groupes.insert(porte, groupe);
        Sortie::Reste
    }

    /// Puts this window, which has no place, into this group, and shows it.
    fn join_group(&mut self, tete: Fenetre, fenetre: Fenetre, regles: &Regles) {
        self.join_group_at(tete, fenetre, None, regles);
    }

    fn join_group_at(
        &mut self,
        tete: Fenetre,
        fenetre: Fenetre,
        rang: Option<usize>,
        regles: &Regles,
    ) {
        let Some(groupe) = self.groupes.get_mut(&tete) else {
            return;
        };
        let rang = match rang {
            Some(rang) => rang.min(groupe.membres.len()),
            None if regles.groupes.apres_courante => groupe.actif + 1,
            None => groupe.membres.len(),
        };
        let avant = groupe.courant();
        groupe.membres.insert(rang, fenetre);
        groupe.actif = rang;
        self.pass_fullscreen(avant, fenetre);
    }

    /// The full screen of a group goes to the tab it shows.
    fn pass_fullscreen(&mut self, avant: Fenetre, apres: Fenetre) {
        if let Some((pleine, _)) = &mut self.pleine
            && *pleine == avant
        {
            *pleine = apres;
        }
    }

    /// Gives up the tile or the box of this window, and remembers what it
    /// measured if it floated.
    fn give_place_up(&mut self, fenetre: Fenetre, regles: &Regles) {
        self.leave_island(fenetre);
        self.dessus.retain(|f| *f != fenetre);
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == fenetre) {
            let (_, boite) = self.flottantes.remove(rang);
            self.mesures.insert(fenetre, (boite.l, boite.h));
        } else {
            self.tuiles.close(fenetre, &self.zone, regles);
        }
    }

    /// Deprives a window of the keyboard, forever or until it is focused.
    pub(crate) fn silence(&mut self, fenetre: Fenetre, a_jamais: Option<bool>) {
        match a_jamais {
            Some(a_jamais) => {
                self.muettes.insert(fenetre, a_jamais);
            }
            None => {
                self.muettes.remove(&fenetre);
            }
        }
    }

    #[must_use]
    pub fn is_floating(&self, fenetre: Fenetre) -> bool {
        self.floating_box(fenetre).is_some()
    }

    #[must_use]
    pub fn fullscreen(&self) -> Option<(Fenetre, Plein)> {
        self.pleine
    }

    pub fn focus(&mut self, fenetre: Fenetre) {
        self.take_focus(fenetre, RaisonFocus::Douce);
    }

    /// Focuses a window for what Hyprland calls a dispatch or a keybind:
    /// the scrolling tape follows it if `follow_focus` lets it.
    pub fn focus_dispatch(&mut self, fenetre: Fenetre) {
        self.take_focus(fenetre, RaisonFocus::Dispatch);
    }

    /// Focuses a window for a hard reason: a new window, one that replaced
    /// a closed one, a choice of the tiling. The scrolling tape follows it,
    /// whatever `follow_focus` says.
    pub(crate) fn focus_fort(&mut self, fenetre: Fenetre) {
        self.take_focus(fenetre, RaisonFocus::Forte);
    }

    fn take_focus(&mut self, fenetre: Fenetre, raison: RaisonFocus) {
        if !self.contains(fenetre) || self.muettes.get(&fenetre) == Some(&true) {
            return;
        }
        // Hyprland tells a focus event only when the keyboard changes hands:
        // the scrolling tape does not move for the window that had it.
        let deja_la = self.active() == Some(fenetre);
        self.muettes.remove(&fenetre);
        // The focused one becomes the visible one of its group.
        let tete = self.group_of(fenetre).map(|(tete, _)| tete);
        if let Some(tete) = tete
            && let Some(groupe) = self.groupes.get_mut(&tete)
            && let Some(rang) = groupe.membres.iter().position(|m| *m == fenetre)
        {
            let avant = groupe.courant();
            groupe.actif = rang;
            self.pass_fullscreen(avant, fenetre);
        }
        self.recentes.retain(|f| *f != fenetre);
        self.recentes.push(fenetre);
        // The layout may want to bring the window into view.
        if !deja_la {
            let porte = self.occupant(fenetre);
            self.tuiles.focus(Some(porte), raison, &self.zone);
            self.focus_in_island(porte, raison);
        }
    }

    /// The box of a floating window, or of its floating group.
    #[must_use]
    pub fn floating_box(&self, fenetre: Fenetre) -> Option<Rect> {
        let porte = self.occupant(fenetre);
        let trouvee = self.flottantes.iter().find(|(f, _)| *f == porte);
        trouvee.map(|(_, boite)| *boite)
    }

    /// Lays a floating window at this box, over the plan's own choice: the
    /// compositor's rules of placement, and the tests. One its island tiles
    /// takes the island there.
    pub fn set_floating_box(&mut self, fenetre: Fenetre, boite: Rect) {
        if let Some(ilot) = self.island_tiling(fenetre) {
            let ici = self.floating_box(fenetre).unwrap_or(boite);
            self.carry_island(ilot, (boite.x - ici.x, boite.y - ici.y));
            return;
        }
        if let Some(place) = self.floating_mut(fenetre) {
            *place = boite;
        }
    }

    /// Makes visible a window a fullscreen one hides: a floating one goes
    /// above, a tile ends it.
    pub(crate) fn reveal(&mut self, fenetre: Fenetre) {
        let Some((pleine, _)) = self.pleine.filter(|_| self.contains(fenetre)) else {
            return;
        };
        if pleine == fenetre {
            // Nothing hides it.
        } else if !self.is_floating(fenetre) {
            self.pleine = None;
        } else if let porte = self.occupant(fenetre)
            && !self.dessus.contains(&porte)
        {
            self.dessus.push(porte);
        }
    }

    /// Raises a floating window above the others.
    pub fn raise(&mut self, fenetre: Fenetre) {
        let fenetre = self.occupant(fenetre);
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == fenetre) {
            let flottante = self.flottantes.remove(rang);
            self.flottantes.push(flottante);
        }
        // The tiles of an island come along, under it.
        if let Some(ilot) = self.island_tiling(fenetre) {
            let avec = |(f, _): &(Fenetre, Rect)| self.island_tiling(*f) == Some(ilot);
            let (siennes, mut pile): (Vec<_>, Vec<_>) =
                self.flottantes.iter().copied().partition(avec);
            pile.extend(siennes);
            self.flottantes = pile;
        }
    }

    /// Opens a tiled window. `souris` chooses its side. It joins the active
    /// one's group when there is one and it may, as Hyprland's `auto_group`
    /// does; `entre` refuses it for a window a rule bars from groups.
    pub fn open(&mut self, fenetre: Fenetre, souris: Point, regles: &Regles, entre: bool) {
        if self.contains(fenetre) {
            return;
        }
        if regles.rangement == Rangement::Libre {
            // The free plan floats the newcomer where it lands, at half the
            // screen: the compositor usually opens it floating itself, with
            // the size its client asked for.
            let taille = (self.zone.utile.l / 2.0, self.zone.utile.h / 2.0);
            self.pose_flottante(fenetre, souris, taille, regles);
            self.recentes.push(fenetre);
            self.set_matter_of_course(fenetre, true);
            return;
        }
        if entre && self.join_active_group(fenetre, regles) {
            return;
        }
        let sur = self.active().filter(|active| !self.is_floating(*active));
        self.pleine = None;
        self.tuiles.open(fenetre, sur, souris, &self.zone, regles);
        self.recentes.push(fenetre);
        // As above: the focus of a new window is a hard reason.
        self.tuiles
            .focus(Some(self.occupant(fenetre)), RaisonFocus::Forte, &self.zone);
    }

    /// Opens this window into the group of the active one, floating or tiled,
    /// if there is one that takes it. True when it did.
    pub fn join_active_group(&mut self, fenetre: Fenetre, regles: &Regles) -> bool {
        let groupe = self.active().and_then(|active| self.group_of(active));
        let Some((tete, groupe)) = groupe.filter(|_| regles.groupes.automatique) else {
            return false;
        };
        if groupe.verrou || groupe.refuse || self.contains(fenetre) {
            return false;
        }
        self.join_group(tete, fenetre, regles);
        self.recentes.push(fenetre);
        // Hyprland gives the keyboard to the new window for a hard reason:
        // the scrolling tape welcomes its column.
        self.tuiles
            .focus(Some(tete), RaisonFocus::Forte, &self.zone);
        true
    }

    /// What a new window would share, then the share it would get, gaps and
    /// border included.
    pub(crate) fn preview_share(
        &self,
        fenetre: Fenetre,
        souris: Point,
        regles: &Regles,
    ) -> (Rect, Rect) {
        let mut essai = self.clone();
        essai.open(fenetre, souris, regles, true);
        if let Some((tete, _)) = essai.group_of(fenetre) {
            // It takes the place of the group, tile or floating box.
            let place = essai.window_box(tete).unwrap_or(self.zone.utile);
            return (place, place);
        }
        let Some(avant) = self.tile_to_share() else {
            return (self.zone.utile, self.zone.utile);
        };
        (avant, essai.tuiles.tile_of(fenetre).unwrap_or(avant))
    }

    /// Opens a floating window, at the middle of the screen.
    pub fn open_floating(&mut self, fenetre: Fenetre, taille: (f64, f64), regles: &Regles) {
        self.open_around(fenetre, taille, self.zone.libre.center(), regles);
    }

    /// Opens a dialog, at the middle of its parent.
    pub fn open_dialog(
        &mut self,
        fenetre: Fenetre,
        parent: Fenetre,
        taille: (f64, f64),
        regles: &Regles,
    ) {
        let poses = self.placements(regles);
        let parent = poses.iter().find(|pose| pose.fenetre == parent);
        let milieu = parent.map_or(self.zone.libre, |pose| pose.boite).center();
        self.open_around(fenetre, taille, milieu, regles);
    }

    fn open_around(
        &mut self,
        fenetre: Fenetre,
        (l, h): (f64, f64),
        milieu: Point,
        regles: &Regles,
    ) {
        if self.contains(fenetre) {
            return;
        }
        self.pose_flottante(fenetre, milieu, (l, h), regles);
        self.recentes.push(fenetre);
    }

    /// Lays a floating window here, brought back inside the screen: without
    /// the knowledge of `open_around`, for a window the screen already knows.
    fn pose_flottante(
        &mut self,
        fenetre: Fenetre,
        milieu: Point,
        (l, h): (f64, f64),
        regles: &Regles,
    ) {
        let boite =
            Rect::around(milieu, l, h).clamped_to(&self.zone.libre.inset(regles.bordure.into()));
        self.flottantes.push((fenetre, boite));
        if self.pleine.is_some() {
            self.dessus.push(fenetre);
        }
    }

    /// Closes a window. If it was active, another becomes so. A member of a
    /// group leaves it: the group keeps the tile, and the visible one moves
    /// the way Hyprland's `CGroup::remove` does.
    pub fn close(&mut self, fenetre: Fenetre, regles: &Regles) {
        if !self.contains(fenetre) {
            return;
        }
        let etait_active = self.active() == Some(fenetre);
        let compagne = self.group_of(fenetre).map(|(_, groupe)| groupe.membres());
        let compagne = compagne.and_then(|m| m.iter().copied().find(|m| *m != fenetre));
        self.recentes.retain(|f| *f != fenetre);
        self.mesures.remove(&fenetre);
        self.muettes.remove(&fenetre);
        self.d_office.remove(&fenetre);
        if self.pleine.is_some_and(|(f, _)| f == fenetre) {
            self.pleine = None;
        }
        if self.leave_group(fenetre) == Sortie::Reste {
            // The others keep the place; the one they show takes the
            // keyboard.
            let groupe = compagne.and_then(|compagne| self.group_of(compagne));
            if let Some(courant) = groupe.map(|(_, g)| g.courant()).filter(|_| etait_active) {
                self.focus_fort(courant);
            }
            return;
        }
        self.dessus.retain(|f| *f != fenetre);
        self.leave_island(fenetre);
        if self.is_floating(fenetre) {
            self.flottantes.retain(|(f, _)| *f != fenetre);
            return;
        }
        let tuile = self.tuiles.tile_of(fenetre).unwrap_or_default();
        self.tuiles.close(fenetre, &self.zone, regles);
        // In `monocle` all the tiles are as close: the one seen before shows
        // again.
        let suivante = self.monocle_shown();
        let suivante = suivante.or_else(|| self.tuiles.next_focus(&tuile, regles));
        if etait_active && let Some(suivante) = suivante {
            self.focus_fort(suivante);
        }
    }

    /// Removes a window leaving for elsewhere, with its whole group: that is
    /// how Hyprland moves them.
    pub(crate) fn detach(&mut self, fenetre: Fenetre, regles: &Regles) -> Colis {
        let groupe = self.group_of(fenetre).map(|(_, groupe)| groupe.clone());
        let colis = Colis {
            membres: groupe
                .as_ref()
                .map_or_else(|| vec![fenetre], |g| g.membres.clone()),
            groupe,
            boite: self.floating_box(fenetre),
            d_office: self.is_matter_of_course(fenetre),
        };
        // The one that leaves hands the keyboard over last.
        let mut partantes = colis.membres.clone();
        partantes.retain(|membre| *membre != fenetre);
        for membre in partantes.into_iter().chain([fenetre]) {
            self.close(membre, regles);
        }
        colis
    }

    /// Receives what `detach` took elsewhere: into the only group of the
    /// screen if the rules ask for it, at its place otherwise.
    pub(crate) fn deliver(&mut self, mut colis: Colis, mut vers: Point, regles: &Regles) {
        if colis.d_office
            && regles.rangement != Rangement::Libre
            && let Some(boite) = colis.boite.take()
        {
            vers = boite.center();
        }
        let mut tuiles = self.tuiles.tiles().into_iter().map(|(f, _)| f);
        let seule = tuiles.next().filter(|_| tuiles.next().is_none());
        let accueil = seule
            .filter(|_| regles.groupes.a_l_envoi)
            .filter(|_| colis.groupe.as_ref().is_none_or(|g| !g.verrou))
            .filter(|seule| {
                let groupe = self.groupes.get(seule);
                groupe.is_some_and(|g| !g.verrou && !g.refuse)
            });
        if let Some(tete) = accueil {
            self.pleine = None;
            for membre in colis.membres {
                self.join_group(tete, membre, regles);
                self.recentes.push(membre);
            }
            return;
        }
        let porte = colis.membres[0];
        self.receive(porte, colis.boite, vers, regles);
        if let Some(groupe) = colis.groupe {
            self.add_group(porte, groupe);
        }
        if self.is_floating(porte) && (colis.d_office || colis.boite.is_none()) {
            self.set_matter_of_course(porte, true);
        }
    }

    /// True when this window, or its group, only floats because the free plan
    /// floats everything.
    #[must_use]
    pub(crate) fn is_matter_of_course(&self, fenetre: Fenetre) -> bool {
        self.d_office.contains(&self.occupant(fenetre))
    }

    /// Says whether this window, with its group, floats because of the plan.
    pub(crate) fn set_matter_of_course(&mut self, fenetre: Fenetre, d_office: bool) {
        let mut membres = self.group_of_members(fenetre).to_vec();
        membres.push(fenetre);
        for membre in membres {
            if d_office {
                self.d_office.insert(membre);
            } else {
                self.d_office.remove(&membre);
            }
        }
    }

    /// Receives a window coming from elsewhere, into its box if it floated,
    /// closest to `vers` otherwise. It becomes the active one. On the free
    /// plan, one that has no box of its own floats where it arrives.
    pub(crate) fn receive(
        &mut self,
        fenetre: Fenetre,
        boite: Option<Rect>,
        vers: Point,
        regles: &Regles,
    ) {
        self.pleine = None;
        self.recentes.push(fenetre);
        match boite {
            Some(boite) => self.flottantes.push((fenetre, boite)),
            None if regles.rangement == Rangement::Libre => {
                let taille = (self.zone.utile.l / 2.0, self.zone.utile.h / 2.0);
                self.pose_flottante(fenetre, vers, taille, regles);
            }
            None => {
                self.tuiles
                    .receive(fenetre, None, vers, Some(vers), &self.zone, regles);
            }
        }
    }

    /// Opens a group around this window, or closes the one it is in: every
    /// member takes a place next to the last one, which keeps the group's.
    /// `souris` chooses their side. True when a group was created, false when
    /// one was destroyed or nothing happened.
    pub fn toggle_group(&mut self, fenetre: Fenetre, souris: Point, regles: &Regles) -> bool {
        if let Some((_, groupe)) = self.group_of(fenetre) {
            let membres = groupe.membres.clone();
            // Alone, it keeps the place of the group, full screen or not.
            self.pleine
                .take_if(|(f, _)| membres.len() > 1 && membres.contains(f));
            for membre in membres {
                let boite = self.floating_box(membre);
                if self.leave_group(membre) == Sortie::Reste {
                    self.settle_beside(membre, boite, None, souris, regles);
                }
            }
            return false;
        }
        if self.window_box(fenetre).is_none() {
            return false;
        }
        let mut groupe = Groupe::autour(fenetre);
        groupe.verrou = self.groupes_verrouilles;
        self.groupes.insert(fenetre, groupe);
        // A full screen does not survive a group: Hyprland undoes it
        // before opening one.
        self.pleine.take_if(|(pleine, _)| *pleine == fenetre);
        true
    }

    /// Gives a place to a window that just left a group: floating at the
    /// corner of its `boite` if the group floated, tiled closest to `vers`,
    /// or to the mouse, otherwise.
    fn settle_beside(
        &mut self,
        fenetre: Fenetre,
        boite: Option<Rect>,
        vers: Option<Point>,
        souris: Point,
        regles: &Regles,
    ) {
        if let Some(boite) = boite {
            let (l, h) = self
                .mesures
                .get(&fenetre)
                .copied()
                .unwrap_or((boite.l, boite.h));
            self.flottantes
                .push((fenetre, Rect::new(boite.x, boite.y, l, h)));
            if self.pleine.is_some() {
                self.dessus.push(fenetre);
            }
            return;
        }
        let point = vers.unwrap_or(souris);
        // Next to the active one, which may have stayed in the group; when
        // it is this one, it has no tile: it comes back like a window that
        // floated. Dwindle, itself, only looks under the point.
        let active = self
            .active()
            .filter(|_| regles.rangement != Rangement::Dwindle);
        let sur = self.occupant(active.unwrap_or(fenetre));
        self.tuiles
            .receive(fenetre, Some(sur), point, vers, &self.zone, regles);
    }

    /// Shows the next or the previous tab of this window's group. Returns
    /// the newly visible one, if the group moved.
    pub fn cycle_group(&mut self, fenetre: Fenetre, avant: bool) -> Option<Fenetre> {
        let (tete, groupe) = self.group_of(fenetre)?;
        if groupe.membres.len() < 2 {
            return None;
        }
        let courant = groupe.actif;
        let actif = if avant {
            (courant + 1) % groupe.membres.len()
        } else if courant == 0 {
            groupe.membres.len() - 1
        } else {
            courant - 1
        };
        Some(self.show_tab(tete, actif))
    }

    /// Shows the tab at this rank, counted from 1; none, the last one.
    pub fn set_group_active(&mut self, fenetre: Fenetre, index: usize) -> Option<Fenetre> {
        let (tete, groupe) = self.group_of(fenetre)?;
        if groupe.membres.len() < 2 || index > groupe.membres.len() {
            return None;
        }
        let rang = if index == 0 {
            groupe.membres.len() - 1
        } else {
            index - 1
        };
        Some(self.show_tab(tete, rang))
    }

    /// Shows this tab of the group `tete` carries, and focuses it.
    fn show_tab(&mut self, tete: Fenetre, rang: usize) -> Fenetre {
        let groupe = self
            .groupes
            .get_mut(&tete)
            .unwrap_or_else(|| unreachable!());
        let avant = groupe.courant();
        groupe.actif = rang;
        let suivante = groupe.courant();
        self.pass_fullscreen(avant, suivante);
        self.focus_dispatch(suivante);
        suivante
    }

    /// Locks or unlocks this window's group: locked, it refuses new windows.
    pub fn lock_group(&mut self, fenetre: Fenetre, verrou: bool) {
        let tete = self.group_of(fenetre).map(|(tete, _)| tete);
        if let Some(tete) = tete
            && let Some(groupe) = self.groupes.get_mut(&tete)
        {
            groupe.verrou = verrou;
        }
    }

    /// Denies this window's group: no window is moved into it.
    pub fn deny_group(&mut self, fenetre: Fenetre) {
        let tete = self.group_of(fenetre).map(|(tete, _)| tete);
        if let Some(tete) = tete
            && let Some(groupe) = self.groupes.get_mut(&tete)
        {
            groupe.refuse = true;
        }
    }

    /// Swaps the visible tab with the next or the previous one: the tab
    /// order changes, the visible one follows the swap.
    pub fn swap_group_tab(&mut self, fenetre: Fenetre, avant: bool) {
        let Some((tete, groupe)) = self.group_of(fenetre) else {
            return;
        };
        if groupe.membres.len() < 2 {
            return;
        }
        let nombre = groupe.membres.len();
        let courant = groupe.actif;
        let vers = if avant {
            if courant + 1 >= nombre {
                0
            } else {
                courant + 1
            }
        } else if courant == 0 {
            nombre - 1
        } else {
            courant - 1
        };
        let groupe = self
            .groupes
            .get_mut(&tete)
            .unwrap_or_else(|| unreachable!());
        groupe.membres.swap(courant, vers);
        groupe.actif = vers;
        // The keyboard stays with the visible tab, which changed.
        if self.muettes.get(&groupe.membres[vers]) != Some(&true) {
            let visible = groupe.membres[vers];
            self.recentes.retain(|f| *f != visible);
            self.recentes.push(visible);
        }
    }

    /// The window one meets from this one in this direction: the same
    /// answer `neighbor` gives for the active one.
    #[must_use]
    pub fn neighbor_of(&self, fenetre: Fenetre, sens: Sens) -> Option<Fenetre> {
        if self.active() == Some(fenetre) {
            return self.neighbor(sens);
        }
        let depart = self.nav_box(fenetre)?;
        let active = self.active()?;
        neighbor(
            &depart,
            self.is_floating(fenetre),
            sens,
            &self.candidates(Some(active)),
        )
    }

    /// Restores a group that crossed over to this screen, around the member
    /// that carries its place. Every member becomes known to the screen, the
    /// visible one last.
    fn add_group(&mut self, porte: Fenetre, groupe: Groupe) {
        let visible = groupe.courant();
        for membre in groupe.membres.iter().filter(|m| **m != visible) {
            if !self.contains(*membre) {
                self.recentes.push(*membre);
            }
        }
        self.recentes.retain(|f| *f != visible);
        self.recentes.push(visible);
        self.groupes.insert(porte, groupe);
    }

    /// Locks every group of the screen, and the ones to come.
    pub fn lock_all_groups(&mut self, verrou: bool) {
        self.groupes_verrouilles = verrou;
        for groupe in self.groupes.values_mut() {
            groupe.verrou = verrou;
        }
    }

    #[must_use]
    pub fn groups_locked(&self) -> bool {
        self.groupes_verrouilles
    }

    /// Moves this window into the group standing in this direction, if
    /// there is one and the locks allow it. True when it moved.
    pub fn move_into_group(&mut self, fenetre: Fenetre, sens: Sens, regles: &Regles) -> bool {
        let cible = self.neighbor_of(fenetre, sens);
        let Some((cible, _)) = cible
            .and_then(|voisine| self.group_of(voisine))
            .filter(|(_, groupe)| !groupe.refuse && !groupe.verrou && !self.groupes_verrouilles)
        else {
            return false;
        };
        let sienne = self.group_of(fenetre);
        if sienne.is_some_and(|(_, sienne)| sienne.verrou) {
            return false;
        }
        self.pleine.take_if(|(f, _)| *f == fenetre);
        // It leaves its own place, or the group it was in.
        if self.leave_group(fenetre) != Sortie::Reste {
            self.give_place_up(fenetre, regles);
        }
        self.join_group(cible, fenetre, regles);
        self.focus_dispatch(fenetre);
        true
    }

    /// Puts this window, or its whole group, into the group of `cible`: at
    /// this rank, or where a newcomer goes. True when it moved.
    pub fn merge_into(
        &mut self,
        fenetre: Fenetre,
        cible: Fenetre,
        rang: Option<usize>,
        regles: &Regles,
    ) -> bool {
        let Some((tete, groupe)) = self.group_of(cible) else {
            return false;
        };
        let sienne = self.group_of(fenetre);
        if groupe.verrou
            || groupe.refuse
            || self.groupes_verrouilles
            || sienne.is_some_and(|(autre, sienne)| autre == tete || sienne.verrou)
            || !self.contains(fenetre)
        {
            return false;
        }
        let membres = match self.group_of_members(fenetre) {
            [] => vec![fenetre],
            membres => membres.to_vec(),
        };
        for (i, membre) in membres.into_iter().enumerate() {
            self.pleine.take_if(|(f, _)| *f == membre);
            if self.leave_group(membre) != Sortie::Reste {
                self.give_place_up(membre, regles);
            }
            self.join_group_at(tete, membre, rang.map(|rang| rang + i), regles);
            self.focus_dispatch(membre);
        }
        true
    }

    /// Takes this window out of its group, and gives it a place next to it,
    /// on this side, or on the side of the mouse. True when it moved.
    pub fn move_out_of_group(
        &mut self,
        fenetre: Fenetre,
        sens: Option<Sens>,
        souris: Point,
        regles: &Regles,
    ) -> bool {
        let Some((_, groupe)) = self.group_of(fenetre) else {
            return false;
        };
        let compagne = groupe.membres.iter().copied().find(|m| *m != fenetre);
        self.pleine
            .take_if(|(f, _)| *f == fenetre && compagne.is_some());
        let flottante = self.floating_box(fenetre);
        let tuile = self.window_box(fenetre).unwrap_or_default();
        if self.leave_group(fenetre) == Sortie::Reste {
            let bord = sens.map(|sens| {
                let milieu = tuile.center();
                match sens {
                    Sens::Gauche => Point {
                        x: tuile.x,
                        ..milieu
                    },
                    Sens::Droite => Point {
                        x: tuile.right(),
                        ..milieu
                    },
                    Sens::Haut => Point {
                        y: tuile.y,
                        ..milieu
                    },
                    Sens::Bas => Point {
                        y: tuile.bottom(),
                        ..milieu
                    },
                }
            });
            self.settle_beside(fenetre, flottante, bord, souris, regles);
        }
        let reste = compagne.and_then(|compagne| self.group_of(compagne));
        let reste = reste.map(|(_, groupe)| groupe.courant());
        let clavier = reste.filter(|_| !regles.groupes.suivre_la_sortie);
        self.focus_dispatch(clavier.unwrap_or(fenetre));
        true
    }

    /// The window one meets when entering the screen through this edge, or
    /// the last active one.
    pub(crate) fn entry_window(&self, sens: Sens) -> Option<Fenetre> {
        let bord = self.entry_edge(sens);
        let candidates = self.candidates(None);
        neighbor(&bord, false, sens, &candidates).or(self.active())
    }

    /// The middle of the edge one enters by.
    pub(crate) fn entry_point(&self, sens: Sens) -> Point {
        self.entry_edge(sens).center()
    }

    /// The box of a window, for whoever seeks its neighbor.
    fn nav_box(&self, fenetre: Fenetre) -> Option<Rect> {
        if self.pleine.is_some_and(|(f, _)| f == fenetre) {
            return Some(self.zone.ecran);
        }
        Some(self.zone.extend_to_edge(&self.window_box(fenetre)?))
    }

    /// The window reached from the active one in this direction, without
    /// leaving the screen.
    #[must_use]
    pub fn neighbor(&self, sens: Sens) -> Option<Fenetre> {
        self.neighbor_from(&self.nav_box(self.active()?)?, sens)
    }

    /// The closest window ahead in this direction, over a plane without an
    /// edge.
    pub(crate) fn ahead(&self, sens: Sens) -> Option<Fenetre> {
        let active = self.active()?;
        ahead(
            &self.window_box(active)?,
            sens,
            &self.candidates(Some(active)),
        )
    }

    /// The window of the opposite edge: the one one arrives at by going
    /// around. None if the active one already spans from edge to edge.
    #[must_use]
    pub fn from_opposite_edge(&self, sens: Sens) -> Option<Fenetre> {
        let active = self.window_box(self.active()?)?;
        let [gauche, haut, droite, bas] = active.touching_edges(&self.zone.ecran);
        let traverse = if sens.vertical() {
            haut && bas
        } else {
            gauche && droite
        };
        if traverse {
            return None;
        }
        self.neighbor_from(&self.entry_edge(sens), sens)
    }

    /// The edge through which one enters the screen when going in this
    /// direction.
    fn entry_edge(&self, sens: Sens) -> Rect {
        let e = self.zone.ecran;
        match sens {
            Sens::Gauche => Rect::new(e.right(), e.y, 1.0, e.h),
            Sens::Droite => Rect::new(e.x - 1.0, e.y, 1.0, e.h),
            Sens::Haut => Rect::new(e.x, e.bottom(), e.l, 1.0),
            Sens::Bas => Rect::new(e.x, e.y - 1.0, e.l, 1.0),
        }
    }

    fn neighbor_from(&self, depart: &Rect, sens: Sens) -> Option<Fenetre> {
        let active = self.active()?;
        if self.pleine.is_some() {
            return None;
        }
        neighbor(
            depart,
            self.is_floating(active),
            sens,
            &self.candidates(Some(active)),
        )
    }

    fn candidates(&self, sauf: Option<Fenetre>) -> Vec<Candidate> {
        let seule = self.monocle_shown();
        self.recentes
            .iter()
            .enumerate()
            .filter(|(_, fenetre)| Some(**fenetre) != sauf)
            .filter(|(_, fenetre)| self.muettes.get(fenetre) != Some(&true))
            // Only the visible one of a group answers: the others are alpha
            // zero, like at Hyprland's.
            .filter(|(_, fenetre)| !self.grouped_behind(**fenetre))
            // Nor does a tile hidden by the one `monocle` shows.
            .filter(|(_, fenetre)| {
                let tuile = self.occupant(**fenetre);
                seule.is_none_or(|seule| seule == tuile || self.is_floating(tuile))
                    && !self.hidden_by_island(tuile, true)
            })
            .filter_map(|(recence, fenetre)| {
                Some(Candidate {
                    fenetre: *fenetre,
                    boite: self.nav_box(*fenetre)?,
                    flottante: self.is_floating(*fenetre),
                    recence,
                })
            })
            .collect()
    }

    /// Moves the active one in this direction: a tile changes place, a
    /// floating one goes against the edge. False if a fullscreen window
    /// forbids it.
    pub fn move_active(&mut self, sens: Sens, regles: &Regles) -> bool {
        let Some(active) = self.active() else {
            return false;
        };
        if self.pleine.is_some_and(|(f, _)| f == active) {
            return false;
        }
        if self.move_in_island(self.occupant(active), sens) {
            return true;
        }
        let libre = self.zone.libre.inset(regles.bordure.into());
        if let Some(boite) = self.floating_mut(active) {
            match sens {
                Sens::Gauche => boite.x = libre.x,
                Sens::Droite => boite.x = libre.right() - boite.l,
                Sens::Haut => boite.y = libre.y,
                Sens::Bas => boite.y = libre.bottom() - boite.h,
            }
            return true;
        }
        let voisine = self.neighbor(sens);
        let porte = self.occupant(active);
        self.tuiles.move_window(
            porte,
            sens,
            voisine.map(|v| self.occupant(v)),
            &self.zone,
            regles,
        );
        true
    }

    /// True if the active one cannot go any further in this direction.
    pub(crate) fn at_edge(&self, sens: Sens, regles: &Regles) -> bool {
        let Some(active) = self.active() else {
            return false;
        };
        if !self.is_floating(active) {
            return self.neighbor(sens).is_none();
        }
        let libre = self.zone.libre.inset(regles.bordure.into());
        self.window_box(active).is_some_and(|boite| match sens {
            Sens::Gauche => boite.x <= libre.x,
            Sens::Droite => boite.right() >= libre.right(),
            Sens::Haut => boite.y <= libre.y,
            Sens::Bas => boite.bottom() >= libre.bottom(),
        })
    }

    /// Swaps the active one with its neighbor on this side.
    pub fn swap(&mut self, sens: Sens, regles: &Regles) -> bool {
        match self.neighbor(sens) {
            Some(autre) => self.swap_with(autre, regles),
            None => false,
        }
    }

    /// Swaps the active one and this window.
    pub(crate) fn swap_with(&mut self, autre: Fenetre, regles: &Regles) -> bool {
        let Some(active) = self
            .active()
            .filter(|a| *a != autre && self.contains(autre))
        else {
            return false;
        };
        if self.is_floating(active) != self.is_floating(autre) {
            return false;
        }
        let (porte, autre_porte) = (self.occupant(active), self.occupant(autre));
        if let Some(fait) = self.swap_in_island(porte, autre_porte) {
            return fait;
        }
        let rang = |f| {
            let porte = self.occupant(f);
            self.flottantes.iter().position(|(g, _)| *g == porte)
        };
        if let (Some(ici), Some(la)) = (rang(active), rang(autre)) {
            let boite = self.flottantes[ici].1;
            self.flottantes[ici].1 = self.flottantes[la].1;
            self.flottantes[la].1 = boite;
        } else {
            let porte = self.occupant(active);
            self.tuiles
                .swap(porte, self.occupant(autre), &self.zone, regles);
            // Hyprland recalculates the space after a swap: the view comes
            // back to the column of the window that keeps the keyboard.
            self.tuiles
                .focus(Some(porte), RaisonFocus::Forte, &self.zone);
        }
        true
    }

    /// Grows the active one by `dx` and `dy` pixels, pulling this corner.
    pub fn resize(&mut self, (dx, dy): (f64, f64), coin: Option<Coin>, regles: &Regles) {
        let Some(active) = self.active() else {
            return;
        };
        if self.pleine.is_some_and(|(f, _)| f == active) {
            return;
        }
        let porte = self.occupant(active);
        if self.resize_in_island(porte, (dx, dy), coin) {
            return;
        }
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == porte) {
            let voulue = resized(&self.flottantes[rang].1, (dx, dy), coin);
            if regles.rangement == Rangement::Libre {
                let aimant = magnet(regles, None);
                self.with_bodies(porte, false, regles.bordure, |corps, rang| {
                    grappes::resize(corps, rang, voulue, &aimant);
                });
            } else {
                self.flottantes[rang].1 = voulue;
            }
            return;
        }
        self.tuiles
            .resize(porte, (dx, dy), coin, &self.zone, regles);
    }

    /// Pushes the active one by `dx` and `dy` pixels, if it floats: exactly
    /// that, whatever the layout.
    pub fn push(&mut self, (dx, dy): (f64, f64)) {
        if let Some(active) = self.active()
            && let Some(boite) = self.floating_box(active)
        {
            self.set_floating_box(active, boite.translate(dx, dy));
        }
    }

    /// Drags the active one with the mouse, if it floats. On the free plan
    /// the drag is a gesture of its own (DRI-3): the cluster the active one
    /// is glued to comes along — pushed ahead, carried sideways, torn off
    /// when the pull stretches the glue too far — and it snaps onto the
    /// neighbors it passes near.
    ///
    /// `retenue` is what the magnet added at the previous move of the same
    /// gesture, zero at first; the one to hand to the next is returned.
    /// `vue` is what one sees of this screen: what is out of it attracts
    /// nothing.
    pub fn drag(
        &mut self,
        delta: (f64, f64),
        retenue: (f64, f64),
        vue: Option<&Vue>,
        regles: &Regles,
    ) -> (f64, f64) {
        if regles.rangement != Rangement::Libre {
            self.push(delta);
            return (0.0, 0.0);
        }
        let Some(active) = self.active() else {
            return (0.0, 0.0);
        };
        let porte = self.occupant(active);
        self.drag_body(porte, false, delta, retenue, vue, regles)
    }

    /// The lines the active window, or its whole island, shares with what
    /// one sees of the free plan.
    #[must_use]
    pub fn guides(&self, vue: &Vue, entier: bool, regles: &Regles) -> Vec<Guide> {
        let active = self.active().filter(|_| regles.aimant > 0.0);
        let active = active.filter(|_| regles.rangement == Rangement::Libre);
        active.map_or_else(Vec::new, |active| {
            let aimant = magnet(regles, Some(vue));
            let porte = self.occupant(active);
            let (corps, rang) = self.bodies_around(porte, entier, regles.bordure);
            rang.map_or_else(Vec::new, |rang| {
                grappes::guides(&corps, corps[rang].0, &aimant)
            })
        })
    }

    /// What a window one places must not cover.
    fn others_than(&self, porte: Fenetre, regles: &Regles) -> Vec<(Fenetre, Rect)> {
        let (mut autres, rang) = self.bodies_around(porte, false, regles.bordure);
        if let Some(rang) = rang {
            autres.remove(rang);
        }
        autres
    }

    /// The first free place for this window in what one sees of this screen,
    /// at the size of this box.
    pub(crate) fn first_free(
        &self,
        boite: Rect,
        fenetre: Fenetre,
        vue: Rect,
        regles: &Regles,
    ) -> Option<Rect> {
        let porte = self.occupant(fenetre);
        let autres = self.others_than(porte, regles);
        let dedans = vue.inset(framed(regles));
        grappes::first_free(&autres, (boite.l, boite.h), dedans, &magnet(regles, None))
    }

    /// Where this box covers no floating window, as close to it as possible.
    /// The window itself does not count. Rather where this view shows it.
    pub(crate) fn free_spot(
        &self,
        boite: Rect,
        fenetre: Fenetre,
        vue: Option<Rect>,
        regles: &Regles,
    ) -> Rect {
        let porte = self.occupant(fenetre);
        let autres = self.others_than(porte, regles);
        let vue = vue.map(|cadre| Vue { cadre, pixel: 1.0 });
        grappes::free_spot(&autres, boite, &magnet(regles, vue.as_ref()))
    }

    /// This box whole in `dedans`, its corner on no other window's: one that
    /// opened at the same place would hide it exactly.
    pub(crate) fn cascaded(&self, boite: Rect, fenetre: Fenetre, dedans: Rect) -> Rect {
        let porte = self.occupant(fenetre);
        let mut ici = boite.clamped_to(&dedans);
        let prise = |ici: &Rect| {
            self.flottantes.iter().any(|(f, autre)| {
                *f != porte
                    && (autre.x - ici.x).abs() < MARCHE / 2.0
                    && (autre.y - ici.y).abs() < MARCHE / 2.0
            })
        };
        // As many steps as windows: one of them is free, or there is no room.
        for _ in 0..self.flottantes.len() {
            if !prise(&ici) {
                break;
            }
            let pas = ici.translate(MARCHE, MARCHE);
            // Past an edge, it starts again at the other one.
            ici.x = if pas.right() > dedans.right() {
                dedans.x
            } else {
                pas.x
            };
            ici.y = if pas.bottom() > dedans.bottom() {
                dedans.y
            } else {
                pas.y
            };
        }
        ici
    }

    /// Brings back into `dedans` what stands for the most part out of it: on
    /// a screen among others, one would only see it from its neighbor.
    pub(crate) fn gather_strays(&mut self, dedans: Rect, regles: &Regles) {
        let loin = |boite: &Rect| !dedans.contains(boite.center());
        for ilot in self.islands(regles) {
            if ilot.rangement.is_some() && loin(&ilot.cadre) {
                let la = ilot.cadre.clamped_to(&dedans);
                let pas = (la.x - ilot.cadre.x, la.y - ilot.cadre.y);
                let _ = self.island(&GesteIlot::Deplacer(Some(ilot.nom), pas), regles);
            }
        }
        let egarees = self.flottantes.iter().filter(|(_, boite)| loin(boite));
        let egarees: Vec<_> = egarees.copied().collect();
        for (fenetre, boite) in egarees {
            if self.island_tiling(fenetre).is_none() {
                let la = self.cascaded(boite, fenetre, dedans);
                self.set_floating_box(fenetre, la);
            }
        }
    }

    /// Makes the active one float, or tiles it. `voulue` is the size it asks
    /// for, if it has never floated. On the free plan every window floats
    /// already: nothing to trade.
    pub fn toggle_float(&mut self, voulue: (f64, f64), souris: Point, regles: &Regles) {
        if regles.rangement == Rangement::Libre {
            return;
        }
        let Some(active) = self.active() else {
            return;
        };
        let pleine = self.pleine.take_if(|(f, _)| *f == active);
        // A group floats, or tiles, as a whole, and has a size of its own.
        let porte = self.occupant(active);
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == porte) {
            let (_, boite) = self.flottantes.remove(rang);
            match self.groupes.get_mut(&porte) {
                Some(groupe) => groupe.mesure = Some((boite.l, boite.h)),
                None => {
                    self.mesures.insert(active, (boite.l, boite.h));
                }
            }
            self.tuiles
                .receive(porte, Some(porte), souris, None, &self.zone, regles);
        } else if let Some(tuile) = self.tuiles.tile_of(porte) {
            self.tuiles.close(porte, &self.zone, regles);
            let mesure = match self.groupes.get(&porte) {
                Some(groupe) => groupe.mesure,
                None => self.mesures.get(&active).copied(),
            };
            let (mut l, mut h) = mesure.unwrap_or(voulue);
            // Otherwise the change would not show.
            if (l - tuile.l).abs() < 5.0 && (h - tuile.h).abs() < 5.0 {
                (l, h) = (l + 10.0, h + 10.0);
            }
            self.flottantes
                .push((porte, Rect::around(tuile.center(), l, h)));
        }
        self.pleine = self.pleine.or(pleine);
    }

    /// Puts the active one fullscreen, or takes it out if it already is so.
    pub fn toggle_fullscreen(&mut self, plein: Plein) {
        if let Some(active) = self.active() {
            let deja = self.pleine == Some((active, plein));
            self.pleine = (!deja).then_some((active, plein));
            self.dessus.clear();
        }
    }

    /// Covers the screen with a window, or stops if `plein` is absent.
    pub(crate) fn cover(&mut self, fenetre: Fenetre, plein: Option<Plein>) {
        match plein {
            Some(plein) if self.contains(fenetre) => {
                self.pleine = Some((fenetre, plein));
                self.dessus.clear();
            }
            _ => {
                self.pleine.take_if(|(f, _)| *f == fenetre);
            }
        }
    }

    /// Follows the size a floating window gave itself, without moving its
    /// center nor pushing it off the screen.
    pub(crate) fn set_size(&mut self, fenetre: Fenetre, (l, h): (f64, f64), regles: &Regles) {
        let cadre = self.zone.libre.inset(regles.bordure.into());
        if self.grouped_behind(fenetre) || self.is_tiled_in_island(fenetre) {
            return;
        }
        if let Some(boite) = self.floating_mut(fenetre) {
            let entiere = *boite == boite.clamped_to(&cadre);
            *boite = Rect::around(boite.center(), l, h);
            if entiere {
                *boite = boite.clamped_to(&cadre);
            }
        }
    }

    /// Puts a floating window back at the middle of the screen.
    pub fn recenter(&mut self) {
        let milieu = self.zone.libre.center();
        if let Some(active) = self.active()
            && let Some(boite) = self.floating_box(active)
        {
            self.set_floating_box(active, Rect::around(milieu, boite.l, boite.h));
        }
    }

    /// True when one chose in advance on which side the next window opens.
    #[must_use]
    pub fn direction_chosen(&self) -> bool {
        self.tuiles.direction_chosen()
    }

    /// A `hl.dsp.layout` message.
    pub fn handle_message(&mut self, message: &str, regles: &Regles) -> Result<(), Refus> {
        // The layouts know a group by the member that carries its tile.
        let active = self.active().map(|active| self.occupant(active));
        let a_activer = if self.tuiles.one_at_a_time() && message.trim() == "focus last" {
            // Which one was seen before is the affair of the screen.
            self.monocle_before()
        } else if let Some(rendu) = active.and_then(|a| self.message_to_island(a, message)) {
            rendu?
        } else {
            self.tuiles
                .handle_message(active, message, &self.zone, regles)?
        };
        if let Some(fenetre) = a_activer {
            // Hyprland focuses it for a hard reason: the scrolling tape
            // welcomes the column again.
            let visible = self.group_of(fenetre).map(|(_, g)| g.courant());
            self.focus_fort(visible.unwrap_or(fenetre));
        }
        Ok(())
    }

    /// The raw tiles of the layout, without gaps nor border: for the tests.
    #[must_use]
    pub fn brut_tuiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tuiles.tiles()
    }

    /// In `monocle`, the only tile that shows: the last one that had the
    /// keyboard.
    fn monocle_shown(&self) -> Option<Fenetre> {
        if !self.tuiles.one_at_a_time() {
            return None;
        }
        let mut recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
        recentes.find(|f| self.tuiles.tile_of(*f).is_some())
    }

    /// In `monocle`, the tile seen before the one that shows; or the one
    /// that shows, if something that floats has the keyboard.
    fn monocle_before(&self) -> Option<Fenetre> {
        let active = self.active().map(|active| self.occupant(active));
        let mut recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
        recentes.find(|f| Some(*f) != active && self.tuiles.tile_of(*f).is_some())
    }

    /// In `monocle`, the window that shows, its rank from 1, how many there
    /// are, and the room they share.
    #[must_use]
    pub fn monocle_position(&self) -> Option<(Fenetre, usize, usize, Rect)> {
        let montree = self.monocle_shown()?;
        let tuiles = self.tuiles.tiles();
        let rang = tuiles.iter().position(|(f, _)| *f == montree)? + 1;
        let visible = self.group_of(montree).map(|(_, groupe)| groupe.courant());
        let visible = visible.unwrap_or(montree);
        Some((visible, rang, tuiles.len(), self.zone.libre))
    }

    /// The windows and their place, from the lowest to the highest.
    #[must_use]
    pub fn placements(&self, regles: &Regles) -> Vec<Pose> {
        let mut poses: Vec<Pose> = Vec::new();
        let seule = self.monocle_shown();
        for (fenetre, tuile) in self.tuiles.tiles() {
            let derriere_une_autre = seule.is_some_and(|seule| seule != fenetre);
            let boite = self.tuiles.content(regles, fenetre, &tuile, &self.zone);
            let membres = self.group_of_members(fenetre);
            if membres.is_empty() {
                poses.push(Pose {
                    fenetre,
                    boite,
                    etat: Etat::Rangee,
                    cachee: derriere_une_autre
                        || (self.pleine.is_some() && !self.dessus.contains(&fenetre)),
                    masquee: false,
                });
            } else {
                // One tile, one window visible: the others stand behind it,
                // at the same place, out of the render and of the keyboard.
                let courant = self.groupes[&fenetre].courant();
                for membre in membres.iter() {
                    let derriere = *membre != courant;
                    poses.push(Pose {
                        fenetre: *membre,
                        boite,
                        etat: Etat::Rangee,
                        cachee: derriere
                            || derriere_une_autre
                            || (self.pleine.is_some() && !self.dessus.contains(&fenetre)),
                        masquee: false,
                    });
                }
            }
        }
        for (fenetre, boite) in &self.flottantes {
            let boite = boite.pixel_snapped();
            let cachee = (self.pleine.is_some() && !self.dessus.contains(fenetre))
                || self.hidden_by_island(*fenetre, false);
            // A group that floats (the free plan keeps it whole): one box,
            // the visible member on top, the others behind it, out of the
            // render and of the keyboard.
            let membres = self.group_of_members(*fenetre);
            if membres.is_empty() {
                poses.push(Pose {
                    fenetre: *fenetre,
                    boite,
                    etat: Etat::Flottante,
                    cachee,
                    masquee: false,
                });
            } else {
                let (_, groupe) = self
                    .group_of(*fenetre)
                    .unwrap_or_else(|| unreachable!("grouped without a group"));
                let courant = groupe.courant();
                for membre in membres {
                    poses.push(Pose {
                        fenetre: *membre,
                        boite,
                        etat: Etat::Flottante,
                        cachee: cachee || *membre != courant,
                        masquee: false,
                    });
                }
            }
        }
        if let Some((pleine, plein)) = self.pleine
            && let Some(rang) = poses.iter().position(|pose| pose.fenetre == pleine)
        {
            let mut pose = poses.remove(rang);
            pose.etat = Etat::Pleine(plein);
            pose.cachee = false;
            pose.boite = match plein {
                Plein::Entier => self.zone.ecran,
                Plein::Maximise if self.is_floating(pleine) => {
                    self.zone.libre.inset(regles.bordure.into())
                }
                Plein::Maximise => self.zone.utile.inset(regles.bordure.into()),
            };
            // Below those opened on top, above all the others.
            let rang = poses.iter().position(|pose| !pose.cachee);
            poses.insert(rang.unwrap_or(poses.len()), pose);
            poses.sort_by_key(|pose| !pose.cachee);
        }
        poses
    }

    /// How many windows this screen holds as the layout counts them: a
    /// group of five is one.
    #[must_use]
    pub fn occupants(&self) -> usize {
        self.tuiles.tiles().len() + self.flottantes.len()
    }
}
