//! All the virtual screens, placed on the plan.
//!
//! Each screen has a number and a cell. Nothing automatic makes it change
//! cell: neither a window opening, nor a screen emptying. Things are always
//! found where one left them.

use std::collections::{BTreeMap, BTreeSet};

use crate::tuiles::{Coin, Refus, Regles};
use crate::{Case, Ecran, Etat, Fenetre, Marges, Plan, Plein, Point, Pose, Rect, Sens};

/// The number of a virtual screen, the workspace number for Hyprland.
pub type Numero = u32;

/// A window at its place on the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posee {
    /// Its screen; none if it is pinned, for it follows the view.
    pub ecran: Option<Numero>,
    pub pose: Pose,
}

#[derive(Debug, Clone)]
struct Lieu {
    case: Case,
    ecran: Ecran,
    /// Its own settings, if any beyond those of all.
    regles: Option<Regles>,
}

/// What must be put back after a gesture on a window that is not the active
/// one.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Visee {
    fenetre: Fenetre,
    actif: Numero,
    epinglee: Option<Fenetre>,
    /// The screen of the aimed-at window, and the one it had as active.
    dans: Option<(Numero, Option<Fenetre>)>,
}

#[derive(Debug, Clone)]
pub struct Monde {
    plan: Plan,
    reserve: Marges,
    regles: Regles,
    lieux: BTreeMap<Numero, Lieu>,
    actif: Numero,
    /// The floating windows pinned to the view, in its coordinates.
    epinglees: Vec<(Fenetre, Rect)>,
    /// The pinned ones that never have the keyboard.
    muettes: BTreeSet<Fenetre>,
    /// The one among the pinned that has the keyboard, if it is not on the
    /// active screen.
    epinglee_active: Option<Fenetre>,
}

impl Monde {
    /// A plan carrying a single screen, number 1, in the origin cell.
    #[must_use]
    pub fn new(plan: Plan, regles: Regles) -> Self {
        let mut monde = Self {
            plan,
            reserve: Marges::default(),
            regles,
            lieux: BTreeMap::new(),
            actif: 1,
            epinglees: Vec::new(),
            muettes: BTreeSet::new(),
            epinglee_active: None,
        };
        monde.place_screen(1, Case::default());
        monde
    }

    fn place_screen(&mut self, numero: Numero, case: Case) {
        let ecran = Ecran::new(self.screen_rect(), self.reserve, &self.regles);
        let lieu = Lieu {
            case,
            ecran,
            regles: None,
        };
        self.lieux.insert(numero, lieu);
    }

    /// A screen, in its own coordinates.
    fn screen_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.plan.largeur, self.plan.hauteur)
    }

    #[must_use]
    pub fn plan(&self) -> Plan {
        self.plan
    }

    #[must_use]
    pub fn rules(&self) -> &Regles {
        &self.regles
    }

    /// The settings of this screen.
    #[must_use]
    pub fn rules_for(&self, numero: Numero) -> &Regles {
        let siens = self.lieux.get(&numero).and_then(|l| l.regles.as_ref());
        siens.unwrap_or(&self.regles)
    }

    /// Gives a screen its own settings; none, it takes back those of all.
    pub fn customize(&mut self, numero: Numero, regles: Option<Regles>) {
        let (cadre, reserve) = (self.screen_rect(), self.reserve);
        if let Some(lieu) = self.lieux.get_mut(&numero)
            && lieu.regles != regles
        {
            lieu.regles = regles;
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.relayout(cadre, reserve, regles);
        }
    }

    /// Changes the size of the cells, the place of the bars or the settings.
    /// Screens keep their cell.
    pub fn configure(&mut self, plan: Plan, reserve: Marges, regles: Regles) {
        (self.plan, self.reserve, self.regles) = (plan, reserve, regles);
        let cadre = self.screen_rect();
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.relayout(cadre, reserve, regles);
        }
    }

    /// The number of the active screen.
    #[must_use]
    pub fn active_screen(&self) -> Numero {
        self.actif
    }

    #[must_use]
    pub fn screen(&self, numero: Numero) -> Option<&Ecran> {
        self.lieux.get(&numero).map(|lieu| &lieu.ecran)
    }

    /// The screens and their cell, by number.
    pub fn screens(&self) -> impl Iterator<Item = (Numero, Case, &Ecran)> {
        self.lieux
            .iter()
            .map(|(numero, lieu)| (*numero, lieu.case, &lieu.ecran))
    }

    #[must_use]
    pub fn cell_of(&self, numero: Numero) -> Option<Case> {
        self.lieux.get(&numero).map(|lieu| lieu.case)
    }

    #[must_use]
    pub fn screen_at(&self, case: Case) -> Option<Numero> {
        self.screens().find(|e| e.1 == case).map(|e| e.0)
    }

    /// The screen where a window is, unless it is pinned.
    #[must_use]
    pub fn screen_of(&self, fenetre: Fenetre) -> Option<Numero> {
        self.screens().find(|e| e.2.contains(fenetre)).map(|e| e.0)
    }

    /// The window that has the keyboard.
    #[must_use]
    pub fn active(&self) -> Option<Fenetre> {
        self.epinglee_active
            .or_else(|| self.screen(self.actif)?.active())
    }

    fn current(&mut self) -> (&mut Ecran, &Regles) {
        // The active screen always exists: no removal targets it.
        let lieu = self.lieux.entry(self.actif).or_insert_with(|| Lieu {
            case: Case::default(),
            ecran: Ecran::default(),
            regles: None,
        });
        (
            &mut lieu.ecran,
            lieu.regles.as_ref().unwrap_or(&self.regles),
        )
    }

    /// Goes to a screen, creating it if it does not exist: to the right of
    /// the active one, in the first free cell.
    pub fn goto(&mut self, numero: Numero) {
        self.prepare(numero);
        self.actif = numero;
        let avant = self.epinglee_active.take();
        if self.active().is_none() {
            // In an empty screen only they remain: the one that had it keeps
            // the keyboard.
            let mut epinglees = self.epinglees.iter().rev().map(|(f, _)| *f);
            let autre = || epinglees.find(|f| !self.muettes.contains(f));
            self.epinglee_active = avant.or_else(autre);
        }
    }

    /// Creates this screen if it does not exist, without going there.
    pub fn prepare(&mut self, numero: Numero) {
        if !self.lieux.contains_key(&numero) {
            let mut case = self.cell_of(self.actif).unwrap_or_default();
            while self.screen_at(case).is_some() {
                case = case.offset(1, 0);
            }
            self.place_screen(numero, case);
        }
    }

    /// Performs these gestures in another screen, without going there.
    pub fn on_screen(&mut self, numero: Numero, gestes: impl FnOnce(&mut Self)) {
        self.prepare(numero);
        let ici = (self.actif, self.epinglee_active.take());
        self.actif = numero;
        let avant = self.current().0.active();
        gestes(self);
        // What opens there silently does not take the keyboard there either.
        if let Some(avant) = avant {
            self.current().0.focus(avant);
        }
        (self.actif, self.epinglee_active) = ici;
    }

    /// Acts as if this window were the active one, for the duration of a few
    /// gestures. Nothing, if it is nowhere.
    pub fn aim_at(&mut self, fenetre: Fenetre) -> Option<Visee> {
        let mut visee = Visee {
            fenetre,
            actif: self.actif,
            epinglee: self.epinglee_active,
            dans: None,
        };
        if self.is_pinned(fenetre) {
            self.epinglee_active = Some(fenetre);
        } else {
            let numero = self.screen_of(fenetre)?;
            self.epinglee_active = None;
            self.actif = numero;
            let ecran = self.current().0;
            visee.dans = Some((numero, ecran.active()));
            ecran.focus(fenetre);
        }
        Some(visee)
    }

    /// Puts the keyboard back where it was before [`Self::aim_at`].
    pub fn restore(&mut self, visee: Visee) {
        if let Some((numero, Some(avant))) = visee.dans
            && avant != visee.fenetre
            && let Some(lieu) = self.lieux.get_mut(&numero)
        {
            lieu.ecran.focus(avant);
        }
        self.actif = visee.actif;
        self.epinglee_active = visee.epinglee.filter(|f| self.is_pinned(*f));
    }

    /// Gives another number to a screen, if none bears it.
    pub fn renumber(&mut self, numero: Numero, voulu: Numero) -> bool {
        if voulu == 0 || self.lieux.contains_key(&voulu) {
            return false;
        }
        let Some(lieu) = self.lieux.remove(&numero) else {
            return false;
        };
        self.lieux.insert(voulu, lieu);
        if self.actif == numero {
            self.actif = voulu;
        }
        true
    }

    /// Deprives a window of the keyboard, forever or until it is focused;
    /// nothing, it is entitled to it.
    pub fn silence(&mut self, fenetre: Fenetre, a_jamais: Option<bool>) {
        if a_jamais.is_some() {
            self.epinglee_active.take_if(|f| *f == fenetre);
        }
        if a_jamais == Some(true) {
            self.muettes.insert(fenetre);
        } else {
            self.muettes.remove(&fenetre);
        }
        if let Some(lieu) = self.lieux.values_mut().find(|l| l.ecran.contains(fenetre)) {
            lieu.ecran.silence(fenetre, a_jamais);
        }
    }

    /// Gives a floating window its box, in the coordinates of its screen.
    pub fn set_floating_box(&mut self, fenetre: Fenetre, boite: Rect) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.set_floating_box(fenetre, boite);
        }
    }

    /// The box of a floating window, in the coordinates of its screen.
    #[must_use]
    pub fn floating_box(&self, fenetre: Fenetre) -> Option<Rect> {
        self.screens()
            .find_map(|(.., ecran)| ecran.floating_box(fenetre))
    }

    /// The middle of what the bars leave.
    #[must_use]
    pub fn center(&self) -> Point {
        self.screen_rect().inset(self.reserve).center()
    }

    /// Swaps the places of the active one and this window, if both are tiled
    /// or float on the active screen.
    pub fn swap_with(&mut self, autre: Fenetre) {
        let (ecran, regles) = self.current();
        ecran.swap_with(autre, regles);
    }

    /// Creates a screen in a free cell, without going there.
    pub fn create(&mut self, case: Case) -> Option<Numero> {
        if self.screen_at(case).is_some() {
            return None;
        }
        let numero = (1..).find(|numero| !self.lieux.contains_key(numero))?;
        self.place_screen(numero, case);
        Some(numero)
    }

    /// Goes to the screen of this cell, and creates it if the cell is free.
    pub fn visit(&mut self, case: Case) {
        if let Some(numero) = self.screen_at(case).or_else(|| self.create(case)) {
            self.goto(numero);
        }
    }

    /// Moves a screen to another cell, at the user's request. If the cell is
    /// taken, the two screens swap theirs.
    pub fn move_screen(&mut self, numero: Numero, vers: Case) {
        let Some(depuis) = self.cell_of(numero) else {
            return;
        };
        if let Some(autre) = self.screen_at(vers).and_then(|n| self.lieux.get_mut(&n)) {
            autre.case = depuis;
        }
        if let Some(lieu) = self.lieux.get_mut(&numero) {
            lieu.case = vers;
        }
    }

    /// Removes an empty, inactive screen, at the user's request.
    pub fn remove_screen(&mut self, numero: Numero) -> bool {
        let vide = self.screen(numero).is_some_and(Ecran::is_empty);
        vide && numero != self.actif && self.lieux.remove(&numero).is_some()
    }

    /// The windows this screen holds, without order.
    #[must_use]
    pub fn windows_of(&self, numero: Numero) -> Vec<Fenetre> {
        self.screen(numero)
            .map(|ecran| ecran.windows().to_vec())
            .unwrap_or_default()
    }

    /// Moves every window of this screen into another one, at their place as
    /// much as the destination allows: the screen, once empty, can be
    /// removed. Nothing is lost: tiled, floating and full-screen windows all
    /// cross.
    pub fn evacuate_screen(&mut self, numero: Numero, vers: Numero) {
        let fenetres = self.windows_of(numero);
        for fenetre in fenetres {
            self.carry(fenetre, vers, None);
        }
    }

    /// The neighboring screen in this direction: the closest on the same row
    /// or column, or failing that the least off-course. Holes and empty
    /// screens are skipped: an empty screen keeps its cell, one goes there by
    /// its number.
    #[must_use]
    pub fn neighbor_screen(&self, sens: Sens) -> Option<Numero> {
        let ici = self.cell_of(self.actif)?;
        let mesurer = |case: Case| {
            let dc = i64::from(case.colonne) - i64::from(ici.colonne);
            let dl = i64::from(case.ligne) - i64::from(ici.ligne);
            let (avance, travers) = match sens {
                Sens::Gauche => (-dc, dl),
                Sens::Droite => (dc, dl),
                Sens::Haut => (-dl, dc),
                Sens::Bas => (dl, dc),
            };
            (avance > 0).then_some((travers.abs(), avance, travers))
        };
        self.screens()
            .filter(|e| !e.2.is_empty())
            .filter_map(|(numero, case, _)| Some((mesurer(case)?, numero)))
            .min()
            .map(|(_, numero)| numero)
    }

    /// Opens a window in the active screen. `souris` is relative to the view.
    pub fn open(&mut self, fenetre: Fenetre, souris: Point) {
        self.epinglee_active = None;
        let (ecran, regles) = self.current();
        ecran.open(fenetre, souris, regles);
    }

    pub fn open_floating(&mut self, fenetre: Fenetre, taille: (f64, f64)) {
        self.epinglee_active = None;
        let (ecran, regles) = self.current();
        ecran.open_floating(fenetre, taille, regles);
    }

    /// Opens a dialog at the middle of its parent, in that parent's screen:
    /// the view does not move if one looks elsewhere.
    pub fn open_dialog(&mut self, fenetre: Fenetre, parent: Fenetre, taille: (f64, f64)) {
        match self.screen_of(parent).and_then(|n| self.lieux.get_mut(&n)) {
            Some(lieu) => {
                self.epinglee_active = None;
                let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
                lieu.ecran.open_dialog(fenetre, parent, taille, regles);
            }
            None => self.open_floating(fenetre, taille),
        }
    }

    pub fn close(&mut self, fenetre: Fenetre) {
        self.epinglees.retain(|(f, _)| *f != fenetre);
        self.epinglee_active.take_if(|f| *f == fenetre);
        self.muettes.remove(&fenetre);
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.close(fenetre, regles);
        }
    }

    /// Gives the keyboard to a window, and goes to its screen.
    pub fn focus(&mut self, fenetre: Fenetre) {
        let parle = self.is_pinned(fenetre) && !self.muettes.contains(&fenetre);
        self.epinglee_active = parle.then_some(fenetre);
        if let Some(numero) = self.screen_of(fenetre) {
            self.actif = numero;
            let ecran = self.current().0;
            ecran.focus(fenetre);
            ecran.reveal(fenetre);
            ecran.raise(fenetre);
        }
    }

    /// Gives the keyboard to the window the mouse hovers over, without moving
    /// anything: neither the view, nor the order of the windows.
    pub fn focus_hovered(&mut self, fenetre: Fenetre) {
        if self.is_pinned(fenetre) {
            self.epinglee_active = Some(fenetre);
        } else if self.screen_of(fenetre) == Some(self.actif) {
            self.epinglee_active = None;
            self.current().0.focus(fenetre);
        }
    }

    /// Goes in this direction: to the next window, else to the neighboring
    /// screen, else to the opposite edge. Everything is thus within reach of
    /// four keys.
    pub fn navigate(&mut self, sens: Sens) {
        self.epinglee_active = None;
        let ecran = self.current().0;
        if let Some(voisine) = ecran.neighbor(sens) {
            ecran.focus(voisine);
        } else if let Some(voisin) = self.neighbor_screen(sens) {
            self.actif = voisin;
            let ecran = self.current().0;
            if let Some(premiere) = ecran.entry_window(sens) {
                ecran.focus(premiere);
            }
        } else {
            let ecran = self.current().0;
            if let Some(opposee) = ecran.from_opposite_edge(sens) {
                ecran.focus(opposee);
            }
        }
    }

    /// Moves the active one in this direction, and into the neighboring
    /// screen if it is already at the edge.
    pub fn move_active(&mut self, sens: Sens) {
        let voisin = self.neighbor_screen(sens);
        let (ecran, regles) = self.current();
        let Some(active) = ecran.active() else {
            return;
        };
        let au_bord = ecran.at_edge(sens, regles);
        match voisin {
            Some(voisin) if au_bord && ecran.fullscreen().is_none() => {
                let seuil = ecran.entry_point(sens);
                let flotte = ecran.is_floating(active);
                self.carry(active, voisin, Some(seuil));
                self.actif = voisin;
                if flotte {
                    // It enters by the edge it just crossed.
                    let (ecran, regles) = self.current();
                    ecran.move_active(sens.opposite(), regles);
                }
            }
            _ => {
                ecran.move_active(sens, regles);
            }
        }
    }

    /// Sends a window to another screen, created if needed, without going
    /// there.
    pub fn send_to(&mut self, fenetre: Fenetre, numero: Numero) {
        self.prepare(numero);
        self.epinglee_active = None;
        self.carry(fenetre, numero, None);
    }

    fn carry(&mut self, fenetre: Fenetre, vers: Numero, point: Option<Point>) {
        let point = point.unwrap_or(self.screen_rect().center());
        let depuis = self.screen_of(fenetre);
        if depuis == Some(vers) || !self.lieux.contains_key(&vers) {
            return;
        }
        let Some(lieu) = depuis.and_then(|numero| self.lieux.get_mut(&numero)) else {
            return;
        };
        let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
        let boite = lieu.ecran.detach(fenetre, regles);
        if let Some(lieu) = self.lieux.get_mut(&vers) {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.receive(fenetre, boite, point, regles);
        }
    }

    /// Pins the active one to the view if it floats; if it is already pinned,
    /// gives it back to the active screen, where one sees it.
    pub fn toggle_pin(&mut self) {
        if let Some(epinglee) = self.epinglee_active.take() {
            if let Some(rang) = self.epinglees.iter().position(|(f, _)| *f == epinglee) {
                let (_, boite) = self.epinglees.remove(rang);
                let (ecran, regles) = self.current();
                ecran.receive(epinglee, Some(boite), boite.center(), regles);
            }
            return;
        }
        let (ecran, regles) = self.current();
        let active = ecran.active().filter(|active| ecran.is_floating(*active));
        if let Some(active) = active
            && let Some(boite) = ecran.detach(active, regles)
        {
            self.epinglees.push((active, boite));
            self.epinglee_active = Some(active);
        }
    }

    /// True if there are windows to carry along when the view moves.
    #[must_use]
    pub fn has_pinned(&self) -> bool {
        !self.epinglees.is_empty()
    }

    #[must_use]
    pub fn is_pinned(&self, fenetre: Fenetre) -> bool {
        self.epinglees.iter().any(|(f, _)| *f == fenetre)
    }

    /// Swaps the active one with its neighbor on this side.
    pub fn swap(&mut self, sens: Sens) {
        let (ecran, regles) = self.current();
        ecran.swap(sens, regles);
    }

    pub fn resize(&mut self, delta: (f64, f64), coin: Option<Coin>) {
        let (ecran, regles) = self.current();
        ecran.resize(delta, coin, regles);
    }

    /// Pushes the active one, if it floats or if it is pinned.
    pub fn push(&mut self, delta: (f64, f64)) {
        let active = self.epinglee_active;
        match self.epinglees.iter_mut().find(|(f, _)| Some(*f) == active) {
            Some((_, boite)) => *boite = boite.translate(delta.0, delta.1),
            None => self.current().0.push(delta),
        }
    }

    pub fn toggle_float(&mut self, voulue: (f64, f64), souris: Point) {
        let (ecran, regles) = self.current();
        ecran.toggle_float(voulue, souris, regles);
    }

    pub fn toggle_fullscreen(&mut self, plein: Plein) {
        // A pinned one is already above everything: it covers nothing, but
        // ends what covers.
        let epinglee = self.epinglee_active.is_some();
        let ecran = self.current().0;
        match ecran.fullscreen() {
            Some((pleine, _)) if epinglee => ecran.cover(pleine, None),
            None if epinglee => {}
            _ => ecran.toggle_fullscreen(plein),
        }
    }

    /// Covers its screen with this window, or stops if `plein` is absent.
    pub fn cover(&mut self, fenetre: Fenetre, plein: Option<Plein>) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.cover(fenetre, plein);
        }
    }

    /// Follows the size a floating window gave itself.
    pub fn set_size(&mut self, fenetre: Fenetre, (l, h): (f64, f64)) {
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.set_size(fenetre, (l, h), regles);
        }
        if let Some((_, boite)) = self.epinglees.iter_mut().find(|(f, _)| *f == fenetre) {
            *boite = Rect::around(boite.center(), l, h);
        }
    }

    /// What this window would share in this screen, and its share: both are
    /// whole, gaps and border included.
    #[must_use]
    pub fn preview_share(
        &self,
        numero: Numero,
        regles: &Regles,
        fenetre: Fenetre,
        souris: Point,
    ) -> (Rect, Rect) {
        let mut essai = self.screen(numero).cloned().unwrap_or_default();
        essai.relayout(self.screen_rect(), self.reserve, regles);
        essai.preview_share(fenetre, souris, regles)
    }

    /// The place this window would have if it opened now in this screen,
    /// under these settings.
    #[must_use]
    pub fn preview_open(
        &self,
        numero: Numero,
        regles: &Regles,
        fenetre: Fenetre,
        souris: Point,
    ) -> Option<Rect> {
        let mut essai = self.screen(numero).cloned().unwrap_or_default();
        essai.relayout(self.screen_rect(), self.reserve, regles);
        essai.open(fenetre, souris, regles);
        let poses = essai.placements(regles);
        let pose = poses.iter().find(|pose| pose.fenetre == fenetre)?;
        Some(pose.boite)
    }

    pub fn recenter(&mut self) {
        self.current().0.recenter();
    }

    /// A `hl.dsp.layout` message for the active screen.
    pub fn handle_message(&mut self, message: &str) -> Result<(), Refus> {
        let (ecran, regles) = self.current();
        ecran.handle_message(message, regles)
    }

    /// All the windows at their place on the plan, from the lowest to the
    /// highest. `vue` is the top-left corner of what one looks at.
    #[must_use]
    pub fn placements(&self, vue: Point) -> Vec<Posee> {
        let mut poses = Vec::new();
        for (numero, case, ecran) in self.screens() {
            let origine = self.plan.origin(case);
            poses.extend(
                ecran
                    .placements(self.rules_for(numero))
                    .into_iter()
                    .map(|mut pose| {
                        pose.boite = pose.boite.translate(origine.x, origine.y);
                        Posee {
                            ecran: Some(numero),
                            pose,
                        }
                    }),
            );
        }
        poses.extend(self.epinglees.iter().map(|(fenetre, boite)| Posee {
            ecran: None,
            pose: Pose {
                fenetre: *fenetre,
                boite: boite.translate(vue.x, vue.y).pixel_snapped(),
                etat: Etat::Flottante,
                cachee: false,
            },
        }));
        poses
    }
}
