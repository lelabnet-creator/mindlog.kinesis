//! A virtual screen: its windows, tiled, floating or fullscreen, some
//! tabbed together in a group.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::grappes::{self, Aimant};
use crate::tuiles::{Coin, RaisonFocus, Rangement, Refus, Regles, Tuiles, Zone};
use crate::voisinage::{Candidate, ahead, neighbor};
use crate::{Fenetre, Marges, Point, Rect, Sens};

/// A floating window being dragged does not vanish: this is Hyprland's
/// minimum.
const MINIMUM: f64 = 20.0;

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

/// The magnetism these settings give to the free plan.
fn magnet(regles: &Regles) -> Aimant {
    Aimant {
        seuil: regles.aimant,
        ecart_x: regles.entre.gauche + regles.entre.droite,
        ecart_y: regles.entre.haut + regles.entre.bas,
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
    /// The free plan (DRI-1) is a mode of its own, and the passage to or
    /// from it loses nothing: going to it, every tiled window keeps the box
    /// it shows this very instant and becomes a floating one; coming back,
    /// every floating window tiles again in the new layout. Whatever lies
    /// between two tiled layouts retiles the old way.
    pub fn relayout(&mut self, ecran: Rect, reserve: Marges, regles: &Regles) {
        // The view moves in the cell with the size of the monitor: a
        // floating window keeps its place around the middle of it.
        let avant = self.zone.ecran;
        if avant.l > 0.0 {
            let glisse = |ici: f64, long: f64, la: f64, avant: f64| ici - la + (long - avant) / 2.0;
            for (_, boite) in &mut self.flottantes {
                boite.x += glisse(ecran.x, ecran.l, avant.x, avant.l).round();
                boite.y += glisse(ecran.y, ecran.h, avant.y, avant.h).round();
            }
        }
        self.zone = Zone::new(ecran, reserve, regles);
        let ancien = self.tuiles.layout_kind();
        match regles.rangement {
            Rangement::Libre if ancien != Rangement::Libre => self.float_everything(regles),
            Rangement::Libre => {}
            _ if ancien == Rangement::Libre => self.tile_everything(regles),
            _ => self.tuiles.rearrange(&self.zone, regles),
        }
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

    /// Gives every tiled window to the free plan: it keeps the box it shows
    /// now, gaps and border taken off, and floats — nothing moves on the
    /// plan, since a floating box holds the very pixels it showed as a tile.
    /// The tabbed groups survive whole: the visible member carries the box,
    /// the others stay behind it.
    fn float_everything(&mut self, regles: &Regles) {
        let anciens = self.tuiles.tiles();
        let mut boites = Vec::with_capacity(anciens.len());
        for (fenetre, tuile) in anciens {
            let boite = self.tuiles.content(regles, fenetre, &tuile, &self.zone);
            boites.push((fenetre, boite));
        }
        self.tuiles = Tuiles::new(Rangement::Libre);
        for (fenetre, boite) in boites {
            if !self.is_floating(fenetre) {
                self.flottantes.push((fenetre, boite));
                self.set_matter_of_course(fenetre, true);
            }
        }
    }

    /// Takes every floating window back into the new layout, at the place it
    /// floats at as much as the layout allows. The head of a group alone
    /// carries a tile: its members come back behind it, where they were.
    fn tile_everything(&mut self, regles: &Regles) {
        let flottees = std::mem::take(&mut self.flottantes);
        self.d_office.clear();
        self.tuiles = Tuiles::new(regles.rangement);
        for (fenetre, boite) in flottees {
            let milieu = boite.center();
            self.tuiles
                .receive(fenetre, None, milieu, Some(milieu), &self.zone, regles);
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
            self.tuiles
                .focus(Some(self.occupant(fenetre)), raison, &self.zone);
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
    /// compositor's rules of placement, and the tests.
    pub fn set_floating_box(&mut self, fenetre: Fenetre, boite: Rect) {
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
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == porte) {
            let voulue = resized(&self.flottantes[rang].1, (dx, dy), coin);
            if regles.rangement == Rangement::Libre {
                grappes::resize(&mut self.flottantes, rang, voulue, &magnet(regles));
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
            && let Some(boite) = self.floating_mut(active)
        {
            *boite = boite.translate(dx, dy);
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
    pub fn drag(&mut self, delta: (f64, f64), retenue: (f64, f64), regles: &Regles) -> (f64, f64) {
        if regles.rangement != Rangement::Libre {
            self.push(delta);
            return (0.0, 0.0);
        }
        let Some(active) = self.active() else {
            return (0.0, 0.0);
        };
        let porte = self.occupant(active);
        grappes::drag(&mut self.flottantes, porte, delta, retenue, &magnet(regles))
    }

    /// Where this box covers no floating window, as close to it as possible.
    /// The window itself does not count.
    pub(crate) fn free_spot(&self, boite: Rect, fenetre: Fenetre, regles: &Regles) -> Rect {
        let porte = self.occupant(fenetre);
        let mut autres = self.flottantes.clone();
        autres.retain(|(autre, _)| *autre != porte);
        grappes::free_spot(&autres, boite, &magnet(regles))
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
        if self.grouped_behind(fenetre) {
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
            && let Some(boite) = self.floating_mut(active)
        {
            *boite = Rect::around(milieu, boite.l, boite.h);
        }
    }

    /// A `hl.dsp.layout` message.
    pub fn handle_message(&mut self, message: &str, regles: &Regles) -> Result<(), Refus> {
        // The layouts know a group by the member that carries its tile.
        let active = self.active().map(|active| self.occupant(active));
        let a_activer = self
            .tuiles
            .handle_message(active, message, &self.zone, regles)?;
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
        let Tuiles::Monocle(_) = &self.tuiles else {
            return None;
        };
        let mut recentes = self.recentes.iter().rev().map(|f| self.occupant(*f));
        recentes.find(|f| self.tuiles.tile_of(*f).is_some())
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
            let cachee = self.pleine.is_some() && !self.dessus.contains(fenetre);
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
