//! All the virtual screens, placed on the plan.
//!
//! Each screen has a number and a cell. Nothing automatic makes it change
//! cell: neither a window opening, nor a screen emptying. Things are always
//! found where one left them.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::ecran::{Colis, Groupe, resized};
use crate::tuiles::{Coin, Minimums, Rangement, Refus, Regles};
use crate::univers::{self, Forme, Univers};
use crate::{
    Case, Ecran, Etat, Fenetre, GesteIlot, Guide, IlotGarde, IlotVu, Marges, Plan, Plein, Point,
    Pose, Rect, Sens, Vue,
};

/// The number of a virtual screen, the workspace number for Hyprland.
pub type Numero = u32;

/// What a pinned window holds on to (DRI-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ancre {
    /// The view: it stays where it is on the screen, wherever one goes.
    Vue,
    /// The plan: it stays at its point of it, and scrolls along.
    Plan,
}

/// A window at its place on the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posee {
    /// Its screen; none if it is pinned, for it follows the view.
    pub ecran: Option<Numero>,
    pub pose: Pose,
}

/// A special workspace of one screen: hidden until shown, it takes the
/// place of the screen when it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Special {
    /// The screen it belongs to, and borrows its place and settings from.
    pub moniteur: Numero,
    /// Its own layout, like any screen's.
    pub ecran: Ecran,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Lieu {
    case: Case,
    ecran: Ecran,
    /// Its own settings, if any beyond those of all.
    regles: Option<Regles>,
}

/// What came to life, in the order Hyprland tells its workspaces: a screen,
/// or a special workspace by its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Venue {
    Ecran(Numero),
    Special(String),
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

/// A place one wants to find again (DRI-4): a screen, its cell, and what it
/// looked like.
#[derive(Debug, Clone)]
pub struct Favori {
    pub numero: Numero,
    pub case: Case,
    /// The screen as it was. Absent for a place read from the disk: its
    /// windows died with the session.
    memoire: Option<Ecran>,
}

impl Favori {
    /// A place without a memory of its windows.
    #[must_use]
    pub fn bare(numero: Numero, case: Case) -> Self {
        Self {
            numero,
            case,
            memoire: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Monde {
    plan: Plan,
    reserve: Marges,
    regles: Regles,
    lieux: BTreeMap<Numero, Lieu>,
    actif: Numero,
    /// The special workspaces, by their name: `magic` for `special:magic`.
    speciaux: BTreeMap<String, Special>,
    /// The special workspace each screen shows, if any.
    montrees: BTreeMap<Numero, String>,
    /// What exists, in the order it was born: the order of `workspaces`.
    venues: Vec<Venue>,
    /// A shown special emptied itself: the compositor will say so.
    videe: bool,
    /// The floating windows pinned to the view, in its coordinates, or to the
    /// plan, in those of the plan.
    epinglees: Vec<(Fenetre, Rect)>,
    /// Those pinned to the plan (DRI-7).
    #[serde(default)]
    fixees: BTreeSet<Fenetre>,
    /// The pinned ones that never have the keyboard.
    muettes: BTreeSet<Fenetre>,
    /// The one among the pinned that has the keyboard, if it is not on the
    /// active screen.
    epinglee_active: Option<Fenetre>,
    /// What the monitor of a screen shows of its cell, and what its bars
    /// take, when it is not the whole cell and the bars of all (QUO-23).
    #[serde(skip)]
    cadres: BTreeMap<Numero, (Rect, Marges)>,
    /// The block of numbers each monitor has, by its name: it finds its
    /// screens again when it comes back.
    #[serde(default)]
    blocs: BTreeMap<String, u32>,
    /// The universe of each block that has one.
    #[serde(default)]
    univers: BTreeMap<u32, Univers>,
    /// The places of a plane without an edge somebody chose, counted from the
    /// first cell of the plane. The others stand where a grid has them.
    #[serde(default)]
    reperes: BTreeMap<Numero, Point>,
    /// What the windows need at least; told again as they open and change.
    #[serde(skip)]
    minimums: Arc<Minimums>,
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
            speciaux: BTreeMap::new(),
            montrees: BTreeMap::new(),
            venues: Vec::new(),
            videe: false,
            epinglees: Vec::new(),
            fixees: BTreeSet::new(),
            muettes: BTreeSet::new(),
            epinglee_active: None,
            cadres: BTreeMap::new(),
            blocs: BTreeMap::new(),
            univers: BTreeMap::new(),
            reperes: BTreeMap::new(),
            minimums: Arc::default(),
        };
        monde.place_screen(1, Case::default());
        monde
    }

    fn place_screen(&mut self, numero: Numero, case: Case) {
        let (cadre, reserve) = self.frame(numero);
        let ecran = Ecran::new(cadre, reserve, &self.regles);
        let lieu = Lieu {
            case,
            ecran,
            regles: None,
        };
        self.venues.push(Venue::Ecran(numero));
        self.lieux.insert(numero, lieu);
    }

    /// A screen, in its own coordinates.
    fn screen_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.plan.largeur, self.plan.hauteur)
    }

    /// Where the windows of this screen spread, in its own coordinates, and
    /// what the bars take of it.
    fn frame(&self, numero: Numero) -> (Rect, Marges) {
        let sien = self.cadres.get(&numero).copied();
        sien.unwrap_or_else(|| (self.screen_rect(), self.reserve))
    }

    /// Fits the screens to the monitors that show them; one that is not
    /// named takes its whole cell and the bars of all.
    pub fn fit_screens(&mut self, cadres: BTreeMap<Numero, (Rect, Marges)>) {
        if cadres == self.cadres {
            return;
        }
        self.cadres = cadres;
        self.relayout_all();
    }

    /// Tells what each window needs at least, title band included, and
    /// neither gaps nor border. Only those that announce something are there.
    pub fn set_minimums(&mut self, minimums: Minimums) {
        if *self.minimums != minimums {
            self.minimums = Arc::new(minimums);
        }
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.set_minimums(&self.minimums, regles);
        }
        for special in self.speciaux.values_mut() {
            let lieu = self.lieux.get(&special.moniteur);
            let regles = lieu.and_then(|lieu| lieu.regles.as_ref());
            let regles = regles.unwrap_or(&self.regles);
            special.ecran.set_minimums(&self.minimums, regles);
        }
    }

    /// What this window was last said to need at least.
    #[must_use]
    pub fn minimum_of(&self, fenetre: Fenetre) -> Option<(f64, f64)> {
        self.minimums.get(&fenetre).copied()
    }

    fn relayout_all(&mut self) {
        let numeros: Vec<_> = self.lieux.keys().copied().collect();
        for numero in numeros {
            let (cadre, reserve) = self.frame(numero);
            let regles = self.rules_for(numero).clone();
            if let Some(lieu) = self.lieux.get_mut(&numero) {
                lieu.ecran.relayout(cadre, reserve, &regles);
            }
            for special in self.speciaux.values_mut().filter(|s| s.moniteur == numero) {
                special.ecran.relayout(cadre, reserve, &regles);
            }
        }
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
        let (cadre, reserve) = self.frame(numero);
        // The plane without an edge has nothing to tile.
        let regles = match self.plane_of(numero) {
            Some(_) => Some(Regles {
                rangement: Rangement::Libre,
                ..regles.unwrap_or_else(|| self.regles.clone())
            }),
            None => regles,
        };
        if let Some(lieu) = self.lieux.get_mut(&numero)
            && lieu.regles != regles
        {
            lieu.regles = regles;
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.relayout(cadre, reserve, regles);
        }
        let siennes = self.rules_for(numero).clone();
        for special in self.speciaux.values_mut().filter(|s| s.moniteur == numero) {
            special.ecran.relayout(cadre, reserve, &siennes);
        }
    }

    /// Changes the size of the cells, the place of the bars or the settings.
    /// Screens keep their cell, their special workspaces their own layout.
    pub fn configure(&mut self, plan: Plan, reserve: Marges, regles: Regles) {
        (self.plan, self.reserve, self.regles) = (plan, reserve, regles);
        self.relayout_all();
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

    /// The screen where a window is, unless it is pinned. A window of a
    /// special workspace answers with the screen that special belongs to.
    #[must_use]
    pub fn screen_of(&self, fenetre: Fenetre) -> Option<Numero> {
        if let Some(numero) = self.screens().find(|e| e.2.contains(fenetre)).map(|e| e.0) {
            return Some(numero);
        }
        self.speciaux
            .values()
            .find(|special| special.ecran.contains(fenetre))
            .map(|special| special.moniteur)
    }

    /// The screen that holds this window itself: not the one that carries
    /// its special workspace, unlike [`Self::screen_of`].
    fn holder_of(&self, fenetre: Fenetre) -> Option<Numero> {
        self.screens().find(|e| e.2.contains(fenetre)).map(|e| e.0)
    }

    /// What designates the workspace a window is on: a screen number, or
    /// the address of its special workspace, `special:magic`.
    #[must_use]
    pub fn workspace_of(&self, fenetre: Fenetre) -> Option<Result<Numero, String>> {
        if let Some(numero) = self.screens().find(|e| e.2.contains(fenetre)).map(|e| e.0) {
            return Some(Ok(numero));
        }
        self.speciaux
            .iter()
            .find(|(_, special)| special.ecran.contains(fenetre))
            .map(|(nom, _)| Err(format!("special:{nom}")))
    }

    /// The name of the special workspace this screen shows, if any.
    #[must_use]
    pub fn shown_special(&self, numero: Numero) -> Option<&str> {
        self.montrees.get(&numero).map(String::as_str)
    }

    /// The special workspaces and their screen, by name.
    pub fn specials(&self) -> impl Iterator<Item = (&str, Numero, &Ecran)> {
        self.speciaux
            .iter()
            .map(|(nom, special)| (nom.as_str(), special.moniteur, &special.ecran))
    }

    /// Shows this named special workspace on this screen: it leaves the
    /// screen that showed it, and the screen's own special hides. True when
    /// the special had to be created; the screen that lost it, if any.
    pub fn show_special(&mut self, numero: Numero, nom: &str) -> (bool, Option<Numero>) {
        self.prepare(numero);
        let cree = !self.speciaux.contains_key(nom);
        if cree {
            self.venues.push(Venue::Special(nom.to_owned()));
            let (cadre, reserve) = self.frame(numero);
            let ecran = Ecran::new(cadre, reserve, self.rules_for(numero));
            self.speciaux.insert(
                nom.to_owned(),
                Special {
                    moniteur: numero,
                    ecran,
                },
            );
        }
        // It cannot show on two screens at once, nor share its screen with
        // another one.
        let mut ailleurs = None;
        self.montrees.retain(|ecran, montre| {
            if montre == nom && *ecran != numero {
                ailleurs = Some(*ecran);
            }
            montre != nom
        });
        self.montrees.insert(numero, nom.to_owned());
        let regles = self.rules_for(numero).clone();
        let (cadre, reserve) = self.frame(numero);
        if let Some(special) = self.speciaux.get_mut(nom) {
            special.moniteur = numero;
            special.ecran.relayout(cadre, reserve, &regles);
        }
        (cree, ailleurs)
    }

    /// Hides the special workspace this screen shows, if any. Its name. An
    /// empty one survives, like at Hyprland's: only the closing of its last
    /// window ends it.
    pub fn hide_special(&mut self, numero: Numero) -> Option<String> {
        let montree = self.montrees.remove(&numero)?;
        Some(montree)
    }

    /// A special workspace, by its bare name.
    #[must_use]
    pub fn special(&self, nom: &str) -> Option<&Ecran> {
        self.speciaux.get(nom).map(|special| &special.ecran)
    }

    /// The screen this special workspace belongs to.
    #[must_use]
    pub fn special_screen(&self, nom: &str) -> Option<Numero> {
        self.speciaux.get(nom).map(|special| special.moniteur)
    }

    /// How many windows this screen holds as the layout counts them: a
    /// group of five is one, its specials included.
    #[must_use]
    pub fn occupants_of(&self, numero: Numero) -> usize {
        self.screen(numero).map_or(0, Ecran::occupants)
            + self
                .speciaux
                .values()
                .filter(|special| special.moniteur == numero)
                .map(|special| special.ecran.occupants())
                .sum::<usize>()
    }

    /// True if the last close emptied a shown special workspace; the flag
    /// waits for whoever reads it.
    #[must_use]
    pub fn special_emptied(&self) -> bool {
        self.videe
    }

    /// The flag has been read: nothing more to say about it.
    pub fn clear_special_emptied(&mut self) {
        self.videe = false;
    }

    /// What exists, in the order it was born.
    #[must_use]
    pub fn venues(&self) -> &[Venue] {
        &self.venues
    }

    /// The special workspace this window belongs to, if any.
    #[must_use]
    pub fn special_of(&self, fenetre: Fenetre) -> Option<&str> {
        self.speciaux
            .iter()
            .find(|(_, special)| special.ecran.contains(fenetre))
            .map(|(nom, _)| nom.as_str())
    }

    /// The window that has the keyboard. A shown special owns it: empty, it
    /// holds it for itself, and no window of the screen behind has it, the
    /// way Hyprland's `refocus` leaves it.
    #[must_use]
    pub fn active(&self) -> Option<Fenetre> {
        if let Some(nom) = self.montrees.get(&self.actif)
            && self.speciaux.contains_key(nom)
        {
            return self.speciaux[nom].ecran.active();
        }
        self.epinglee_active
            .or_else(|| self.screen(self.actif)?.active())
    }

    fn current(&mut self) -> (&mut Ecran, Regles) {
        // The active screen always exists: no removal targets it.
        let lieu = self.lieux.entry(self.actif).or_insert_with(|| Lieu {
            case: Case::default(),
            ecran: Ecran::default(),
            regles: None,
        });
        let regles = lieu.regles.clone().unwrap_or_else(|| self.regles.clone());
        (&mut lieu.ecran, regles)
    }

    /// The screen one sees and acts on: what the active screen shows, its
    /// special workspace if one is shown, else its own windows.
    fn visible(&mut self) -> (&mut Ecran, Regles) {
        let nom = self.montrees.get(&self.actif).cloned();
        if self
            .speciaux
            .contains_key(nom.as_deref().unwrap_or_default())
        {
            let nom = nom.unwrap_or_default();
            let regles = self.rules_for(self.actif).clone();
            let ecran = &mut self
                .speciaux
                .get_mut(&nom)
                .unwrap_or_else(|| unreachable!())
                .ecran;
            return (ecran, regles);
        }
        self.current()
    }

    /// Goes to a screen, creating it if it does not exist: to the right of
    /// the active one, in the first free cell.
    pub fn goto(&mut self, numero: Numero) {
        let numero = self.host(numero);
        self.prepare(numero);
        self.approach(numero, None);
        self.actif = numero;
        let avant = self.epinglee_active.take();
        if self.active().is_none() {
            // In an empty screen only they remain: the one that had it keeps
            // the keyboard.
            // Those of the plan are left behind.
            let suit = |f: &Fenetre| !self.fixees.contains(f);
            let mut epinglees = self.epinglees.iter().rev().map(|(f, _)| *f);
            let autre = || epinglees.find(|f| suit(f) && !self.muettes.contains(f));
            self.epinglee_active = avant.filter(suit).or_else(autre);
        }
    }

    /// Creates this screen if it does not exist, without going there. A
    /// place of the plane without an edge is on a screen already.
    pub fn prepare(&mut self, numero: Numero) {
        self.raise_screen(self.host(numero));
    }

    fn raise_screen(&mut self, numero: Numero) {
        if !self.lieux.contains_key(&numero) {
            self.place_screen(numero, self.cell_for(numero));
        }
    }

    /// The cell of this screen, or the one it would take if it opened now.
    #[must_use]
    pub fn cell_for(&self, numero: Numero) -> Case {
        self.cell_of(numero).unwrap_or_else(|| {
            // In a universe, its place is known; taken, it goes beside.
            let sienne = self.universe_of(numero).map(|(bloc, rang, univers)| {
                let ici = univers::split(self.actif).filter(|(autre, _)| *autre == bloc);
                match (univers.forme, ici, self.cell_of(self.actif)) {
                    (Forme::Globe, Some((_, depuis)), Some(case)) => {
                        univers.nearest(rang, depuis, case)
                    }
                    _ => univers.cell_in(bloc, rang),
                }
            });
            let mut case = sienne.or(self.cell_of(self.actif)).unwrap_or_default();
            while self.screen_at(case).is_some() {
                case = case.offset(1, 0);
            }
            case
        })
    }

    /// The block of numbers of this monitor: its own, or the first free one.
    pub fn block_of(&mut self, moniteur: &str) -> u32 {
        if let Some(bloc) = self.blocs.get(moniteur) {
            return *bloc;
        }
        let pris: BTreeSet<_> = self.blocs.values().copied().collect();
        let bloc = (0..).find(|bloc| !pris.contains(bloc)).unwrap_or_default();
        self.blocs.insert(moniteur.to_owned(), bloc);
        bloc
    }

    /// The block this monitor already has.
    #[must_use]
    pub fn known_block(&self, moniteur: &str) -> Option<u32> {
        self.blocs.get(moniteur).copied()
    }

    /// The monitor this screen is counted by, there or not.
    #[must_use]
    pub fn monitor_of(&self, numero: Numero) -> Option<&str> {
        let (bloc, ..) = self.universe_of(numero)?;
        let mut blocs = self.blocs.iter();
        blocs
            .find(|(_, le_sien)| **le_sien == bloc)
            .map(|(nom, _)| nom.as_str())
    }

    /// The universe this screen is in, the block of it and its rank there.
    #[must_use]
    pub fn universe_of(&self, numero: Numero) -> Option<(u32, u32, Univers)> {
        let (bloc, rang) = univers::split(numero)?;
        let univers = self.univers.get(&bloc)?;
        (rang < univers.count()).then_some((bloc, rang, *univers))
    }

    /// The plane without an edge this number belongs to, and its block.
    fn plane_of(&self, numero: Numero) -> Option<(u32, Univers)> {
        let (bloc, _) = univers::split(numero)?;
        let univers = self.univers.get(&bloc)?;
        (univers.forme == Forme::Libre).then_some((bloc, *univers))
    }

    /// True for the numbers of a plane without an edge.
    #[must_use]
    pub fn is_boundless(&self, numero: Numero) -> bool {
        self.plane_of(numero).is_some()
    }

    /// The screen that holds this number: the single one of the plane, for
    /// one of its places; itself, anywhere else.
    #[must_use]
    pub fn host(&self, numero: Numero) -> Numero {
        self.plane_of(numero)
            .map_or(numero, |(bloc, _)| univers::join(bloc, 0))
    }

    /// The numbers of the plane this screen is, in order. None for an
    /// ordinary screen.
    #[must_use]
    pub fn places_of(&self, numero: Numero) -> Option<impl Iterator<Item = Numero> + use<>> {
        let (bloc, univers) = self.plane_of(numero)?;
        Some((0..univers.places()).map(move |rang| univers::join(bloc, rang)))
    }

    /// How far this place is from the first cell of its plane: where somebody
    /// put it, or where a grid would have it.
    #[must_use]
    pub fn place(&self, numero: Numero) -> Option<Point> {
        let (_, univers) = self.plane_of(numero)?;
        let (_, rang) = univers::split(numero)?;
        let choisie = self.landmark(numero);
        (rang < univers.places())
            .then(|| choisie.unwrap_or_else(|| self.plan.origin(univers.cell(rang))))
    }

    /// Where somebody put this place, if they did.
    #[must_use]
    pub fn landmark(&self, numero: Numero) -> Option<Point> {
        self.reperes.get(&numero).copied()
    }

    /// Puts this place there on its plane, or back where a grid would have
    /// it. No window moves: some may be closest to another place from now on.
    pub fn set_landmark(&mut self, numero: Numero, la: Option<Point>) {
        match la {
            Some(la) => self.reperes.insert(numero, la),
            None => self.reperes.remove(&numero),
        };
    }

    /// The place of this plane closest to this point, counted from the first
    /// place. An ordinary screen is its own.
    #[must_use]
    pub fn place_near(&self, numero: Numero, la: Point) -> Numero {
        let Some(places) = self.places_of(numero) else {
            return numero;
        };
        let ecart = |place: &Numero| {
            let ici = self.place(*place).unwrap_or_default();
            (ici.x - la.x).hypot(ici.y - la.y)
        };
        places
            .min_by(|a, b| ecart(a).total_cmp(&ecart(b)))
            .unwrap_or(numero)
    }

    /// The number one finds this window at: its screen, or the closest place
    /// of its plane. None if it is pinned.
    #[must_use]
    pub fn number_of(&self, fenetre: Fenetre) -> Option<Numero> {
        let numero = self.screen_of(fenetre)?;
        if !self.is_boundless(numero) || self.holder_of(fenetre).is_none() {
            return Some(numero);
        }
        let milieu = self.floating_box(fenetre)?.center();
        let centre = self.frame(numero).0.center();
        Some(self.place_near(
            numero,
            Point {
                x: milieu.x - centre.x,
                y: milieu.y - centre.y,
            },
        ))
    }

    /// Moves a floating window, or its group, whoever has the keyboard.
    pub fn shift(&mut self, fenetre: Fenetre, (dx, dy): (f64, f64)) {
        if let Some(boite) = self.floating_box(fenetre) {
            self.set_floating_box(fenetre, boite.translate(dx, dy));
        }
    }

    /// The closest place to this box where the window covers no other one of
    /// this screen: there if it is free, else against one of them, like a
    /// tile, rather where this view shows all of it.
    #[must_use]
    pub fn free_spot(
        &self,
        numero: Numero,
        boite: Rect,
        fenetre: Fenetre,
        vue: Option<Rect>,
    ) -> Rect {
        self.screen(numero).map_or(boite, |ecran| {
            ecran.free_spot(boite, fenetre, vue, self.rules_for(numero))
        })
    }

    /// True where the free plan goes past the edges of the screen: on the
    /// plane without an edge, and where no universe counts the screens. In a
    /// row, a grid or a globe, a neighbor begins there.
    #[must_use]
    pub fn goes_past_edges(&self, numero: Numero) -> bool {
        self.universe_of(numero)
            .is_none_or(|(.., univers)| univers.forme == Forme::Libre)
    }

    /// This box whole in what the bars leave of this screen, its corner on no
    /// other window's.
    #[must_use]
    pub fn cascaded(&self, numero: Numero, boite: Rect, fenetre: Fenetre) -> Rect {
        let (cadre, reserve) = self.frame(numero);
        self.screen(numero).map_or(boite, |ecran| {
            ecran.cascaded(boite, fenetre, cadre.inset(reserve))
        })
    }

    /// Brings back the windows of the free plan that stand out of a screen
    /// that has neighbors.
    pub fn gather_strays(&mut self) {
        let numeros: Vec<_> = self.lieux.keys().copied().collect();
        for numero in numeros {
            let regles = self.rules_for(numero);
            if regles.rangement != Rangement::Libre || self.goes_past_edges(numero) {
                continue;
            }
            let (regles, (cadre, reserve)) = (regles.clone(), self.frame(numero));
            if let Some(lieu) = self.lieux.get_mut(&numero) {
                lieu.ecran.gather_strays(cadre.inset(reserve), &regles);
            }
        }
    }

    /// The first place free for this window in what one sees of this screen,
    /// at the size of this box, in the order one reads.
    #[must_use]
    pub fn first_free(
        &self,
        numero: Numero,
        boite: Rect,
        fenetre: Fenetre,
        vue: Rect,
    ) -> Option<Rect> {
        let ecran = self.screen(numero)?;
        ecran.first_free(boite, fenetre, vue, self.rules_for(numero))
    }

    /// The universe of this block.
    #[must_use]
    pub fn universe(&self, bloc: u32) -> Option<Univers> {
        self.univers.get(&bloc).copied()
    }

    /// Gives a block its universe, or takes it away. Its screens all exist
    /// from then on, each in its cell; those over the count are left to
    /// [`Self::surplus`]. True when something changed.
    pub fn set_universe(&mut self, bloc: u32, univers: Option<Univers>) -> bool {
        let premier = univers::join(bloc, 0);
        let Some(mut univers) = univers else {
            let avant = self.univers.remove(&bloc);
            if avant.is_some_and(|avant| avant.forme == Forme::Libre) {
                self.customize(premier, None);
            }
            return avant.is_some();
        };
        univers.nombre = univers.places();
        // One more place on a plane does not move the others: the windows
        // around them would change number.
        if let Some(avant) = self.plane_of(premier).map(|(_, avant)| avant)
            && univers.forme == Forme::Libre
            && univers.colonnes.is_none()
        {
            univers.colonnes = avant.colonnes.or(Some(avant.columns()));
        }
        // Leaving the plane without an edge, each window goes to the screen
        // that stands where its place was.
        let semees = self.sown(premier, univers);
        let avant = self.univers.insert(bloc, univers);
        let siens = (0..).zip((0..univers.count()).map(|rang| univers::join(bloc, rang)));
        // Rows and grids stand where they are told. A free universe is the
        // work of its user, and a globe is unrolled around the view: their
        // cells only change with the shape, or for a screen come from
        // elsewhere.
        let bouge = match (univers.forme, avant) {
            (_, None) | (Forme::Ligne | Forme::Grille, _) => true,
            (Forme::Libre, Some(_)) => false,
            (Forme::Globe, Some(avant)) => {
                avant.forme != Forme::Globe
                    || (avant.columns(), avant.rows()) != (univers.columns(), univers.rows())
            }
        };
        let mut change = avant != Some(univers);
        let mut manquants = Vec::new();
        for (rang, numero) in siens {
            let Some(lieu) = self.lieux.get_mut(&numero) else {
                manquants.push(numero);
                continue;
            };
            let case = univers.cell_in(bloc, rang);
            if (bouge || !univers::in_band(bloc, lieu.case)) && lieu.case != case {
                lieu.case = case;
                change = true;
            }
        }
        change |= !manquants.is_empty();
        for numero in manquants {
            self.raise_screen(numero);
        }
        for (fenetre, vers, pas) in semees {
            self.shift(fenetre, (pas.x, pas.y));
            self.carry(fenetre, vers, None);
        }
        let avant = avant.map(|avant| avant.forme);
        if univers.forme == Forme::Libre {
            // All of them, those it no longer counts too: what was tiled
            // floats where it stood, before it is gathered.
            let fin = univers::join(bloc + 1, 0);
            let tous: Vec<_> = self.lieux.range(premier..fin).map(|(n, _)| *n).collect();
            for numero in tous {
                let Some(lieu) = self.lieux.get_mut(&numero) else {
                    continue;
                };
                // Each one stands where its place is, so that its windows
                // keep their number. Those of a plane already drawn stay.
                let case = univers::split(numero).map(|(_, rang)| univers.cell_in(bloc, rang));
                if let Some(case) = case
                    && (avant != Some(Forme::Libre) || !univers::in_band(bloc, lieu.case))
                {
                    lieu.case = case;
                }
                let siennes = lieu.regles.clone();
                self.customize(numero, siennes);
            }
        } else if avant == Some(Forme::Libre) {
            self.customize(premier, None);
        }
        change
    }

    /// Where the windows of this plane go when it becomes screens, and how
    /// far each one moves to keep its place there. Nothing for what is a
    /// screen already, or stays a plane.
    fn sown(&self, premier: Numero, univers: Univers) -> Vec<(Fenetre, Numero, Point)> {
        if !self.is_boundless(premier) || univers.forme == Forme::Libre {
            return Vec::new();
        }
        let Some((bloc, _)) = univers::split(premier) else {
            return Vec::new();
        };
        let siennes = self.screen(premier).map(Ecran::windows).unwrap_or_default();
        let vers = siennes.iter().filter_map(|fenetre| {
            let place = self.number_of(*fenetre)?;
            let (_, rang) = univers::split(place)?;
            let la = self.place(place)?;
            let vers = univers::join(bloc, rang.min(univers.count() - 1));
            let pas = Point { x: -la.x, y: -la.y };
            (vers != premier).then_some((*fenetre, vers, pas))
        });
        // A group is carried whole, by the first of its members.
        let mut tetes = BTreeSet::new();
        vers.filter(|(fenetre, ..)| {
            let groupe = self.group_of_anywhere(*fenetre);
            tetes.insert(groupe.first().copied().unwrap_or(*fenetre))
        })
        .collect()
    }

    /// The screens of this block over the count of its universe.
    #[must_use]
    pub fn surplus(&self, bloc: u32) -> Vec<Numero> {
        let Some(univers) = self.univers.get(&bloc) else {
            return Vec::new();
        };
        let dernier = univers::join(bloc, univers.count() - 1);
        let siens = self.lieux.range(dernier + 1..univers::join(bloc + 1, 0));
        siens.map(|(numero, _)| *numero).collect()
    }

    /// On the globe, brings a screen to the side one goes to it by, or to the
    /// closest one: the view never crosses the whole plan to come around.
    pub fn approach(&mut self, numero: Numero, sens: Option<Sens>) {
        let Some((bloc, rang, univers)) = self.universe_of(numero) else {
            return;
        };
        let ici = univers::split(self.actif).filter(|(autre, _)| *autre == bloc);
        let (Some((_, depuis)), Some(case)) = (ici, self.cell_of(self.actif)) else {
            return;
        };
        if univers.forme != Forme::Globe || rang == depuis {
            return;
        }
        let par_la = sens.and_then(|sens| {
            let (autre, pas) = univers.beside(depuis, sens)?;
            let (dc, dl) = univers::step(sens);
            (autre == rang).then(|| case.offset(dc * pas, dl * pas))
        });
        let case = par_la.unwrap_or_else(|| univers.nearest(rang, depuis, case));
        if let Some(lieu) = self.lieux.get_mut(&numero) {
            lieu.case = case;
        }
    }

    /// Unrolls every globe around the screen one is on there: each other one
    /// stands on its closest side. `montres` are the screens the monitors
    /// show. True when one of them changed sides.
    pub fn unroll(&mut self, montres: &[Numero]) -> bool {
        let mut change = false;
        for montre in montres {
            let Some((bloc, depuis, univers)) = self.universe_of(*montre) else {
                continue;
            };
            let Some(case) = self
                .cell_of(*montre)
                .filter(|_| univers.forme == Forme::Globe)
            else {
                continue;
            };
            for rang in (0..univers.count()).filter(|rang| *rang != depuis) {
                if let Some(lieu) = self.lieux.get_mut(&univers::join(bloc, rang)) {
                    let la = univers.nearest(rang, depuis, case);
                    change |= std::mem::replace(&mut lieu.case, la) != la;
                }
            }
        }
        change
    }

    /// The screen beside the active one, empty or not. Where the screens
    /// stand anywhere, the closest in this direction.
    #[must_use]
    pub fn beside(&self, sens: Sens) -> Option<Numero> {
        match self.universe_of(self.actif) {
            Some((bloc, rang, univers)) if univers.forme != Forme::Libre => univers
                .beside(rang, sens)
                .map(|(rang, _)| univers::join(bloc, rang)),
            _ => self.closest(sens, true),
        }
    }

    /// Goes to the screen beside, with the active window or without it.
    /// False: there is nowhere to go. The plane without an edge has a single
    /// screen: there, it is for the view to move.
    pub fn go_beside(&mut self, sens: Sens, emporter: bool) -> bool {
        let Some(vers) = self.beside(sens) else {
            return false;
        };
        let tenue = self.active().filter(|f| emporter && !self.is_pinned(*f));
        if emporter && tenue.is_none() {
            return false;
        }
        self.approach(vers, Some(sens));
        if let Some(fenetre) = tenue {
            self.carry(fenetre, vers, None);
            self.actif = vers;
            self.focus(fenetre);
        } else {
            let case = self.cell_of(vers);
            self.goto(vers);
            // It came by this side, even when the other is as close.
            if let (Some(case), Some(lieu)) = (case, self.lieux.get_mut(&vers)) {
                lieu.case = case;
            }
        }
        true
    }

    /// Exchanges what two screens hold: each keeps its number and its cell.
    pub fn exchange(&mut self, un: Numero, autre: Numero) {
        self.raise_screen(un);
        self.raise_screen(autre);
        if un == autre {
            return;
        }
        let (Some(mut a), Some(mut b)) = (self.lieux.remove(&un), self.lieux.remove(&autre)) else {
            return;
        };
        std::mem::swap(&mut a.ecran, &mut b.ecran);
        self.lieux.insert(un, a);
        self.lieux.insert(autre, b);
        for special in self.speciaux.values_mut() {
            if special.moniteur == un {
                special.moniteur = autre;
            } else if special.moniteur == autre {
                special.moniteur = un;
            }
        }
        self.relayout_all();
    }

    /// The active screen, to be found again as it is.
    #[must_use]
    pub fn bookmark(&self) -> Favori {
        Favori {
            numero: self.actif,
            case: self.cell_of(self.actif).unwrap_or_default(),
            memoire: self.screen(self.actif).cloned(),
        }
    }

    /// Creates the screen of a favorite if it is gone: in its cell if it is
    /// free, else like any new screen.
    pub fn prepare_favorite(&mut self, favori: &Favori) {
        if !self.lieux.contains_key(&favori.numero) && self.screen_at(favori.case).is_none() {
            self.place_screen(favori.numero, favori.case);
        }
        self.prepare(favori.numero);
    }

    /// Goes back to a favorite, and gives it back its look: the windows it
    /// held come back from wherever they went, each in its place. Those that
    /// closed are forgotten, those that came since stay. The pinned ones
    /// belong to no screen: they stay pinned.
    pub fn recall(&mut self, favori: &Favori) {
        self.prepare_favorite(favori);
        let numero = favori.numero;
        if let Some(memoire) = &favori.memoire {
            let mut vivantes = memoire.windows().to_vec();
            vivantes.retain(|f| !self.is_pinned(*f) && self.screen_of(*f).is_some());
            for fenetre in &vivantes {
                let ici = self.screen(numero).is_some_and(|e| e.contains(*fenetre));
                if !ici {
                    // A closing without a death: it leaves its group, and an
                    // emptied special workspace dies.
                    let muette = self.muettes.contains(fenetre);
                    self.close(*fenetre);
                    if muette {
                        self.muettes.insert(*fenetre);
                    }
                }
            }
            let place = self.frame(numero);
            let regles = self.rules_for(numero).clone();
            if let Some(lieu) = self.lieux.get_mut(&numero) {
                lieu.ecran = memoire.recalled(&lieu.ecran, &vivantes, place, &regles);
            }
        }
        self.goto(numero);
    }

    /// Every window the plan holds, wherever it is.
    #[must_use]
    pub fn every_window(&self) -> Vec<Fenetre> {
        let lieux = self.lieux.values().map(|lieu| &lieu.ecran);
        let ecrans = lieux.chain(self.speciaux.values().map(|special| &special.ecran));
        let mut toutes: Vec<_> = ecrans.flat_map(|e| e.windows().to_vec()).collect();
        toutes.extend(self.epinglees.iter().map(|(fenetre, _)| *fenetre));
        toutes
    }

    /// Performs these gestures in another screen, without going there.
    pub fn on_screen(&mut self, numero: Numero, gestes: impl FnOnce(&mut Self)) {
        let numero = self.host(numero);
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
        for venue in &mut self.venues {
            if *venue == Venue::Ecran(numero) {
                *venue = Venue::Ecran(voulu);
            }
        }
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
        if let Some(special) = self
            .speciaux
            .values_mut()
            .find(|special| special.ecran.contains(fenetre))
        {
            special.ecran.silence(fenetre, a_jamais);
        }
    }

    /// Gives a floating window its box, in the coordinates of its screen.
    pub fn set_floating_box(&mut self, fenetre: Fenetre, boite: Rect) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.set_floating_box(fenetre, boite);
        }
        for special in self.speciaux.values_mut() {
            special.ecran.set_floating_box(fenetre, boite);
        }
    }

    /// The box of a floating window, in the coordinates of its screen.
    #[must_use]
    pub fn floating_box(&self, fenetre: Fenetre) -> Option<Rect> {
        self.screens()
            .find_map(|(.., ecran)| ecran.floating_box(fenetre))
            .or_else(|| {
                self.speciaux
                    .values()
                    .find_map(|special| special.ecran.floating_box(fenetre))
            })
    }

    /// True when this window only floats because everything does where it is:
    /// on a screen with tiles, it takes one.
    #[must_use]
    pub fn is_matter_of_course(&self, fenetre: Fenetre) -> bool {
        let holder = self.holder_of(fenetre).and_then(|n| self.screen(n));
        holder.is_some_and(|ecran| ecran.is_matter_of_course(fenetre))
    }

    /// Says whether a window of a free plan floats because of it, or by
    /// itself.
    pub fn set_matter_of_course(&mut self, fenetre: Fenetre, d_office: bool) {
        let Some(numero) = self.holder_of(fenetre) else {
            return;
        };
        let libre = self.rules_for(numero).rangement == Rangement::Libre;
        if let Some(lieu) = self.lieux.get_mut(&numero) {
            lieu.ecran.set_matter_of_course(fenetre, d_office && libre);
        }
    }

    /// The middle of what the bars leave.
    #[must_use]
    pub fn center(&self) -> Point {
        let (cadre, reserve) = self.frame(self.actif);
        cadre.inset(reserve).center()
    }

    /// Swaps the places of the active one and this window, if both are tiled
    /// or float on the active screen.
    pub fn swap_with(&mut self, autre: Fenetre) {
        let (ecran, regles) = self.visible();
        ecran.swap_with(autre, &regles);
    }

    /// Creates a screen in a free cell, without going there. None where a
    /// universe counts the screens.
    pub fn create(&mut self, case: Case) -> Option<Numero> {
        if self.screen_at(case).is_some() {
            return None;
        }
        // A universe has as many as asked.
        if self.universe_of(self.actif).is_some() {
            return None;
        }
        let numero = (1..).find(|numero| !self.lieux.contains_key(numero))?;
        self.place_screen(numero, case);
        Some(numero)
    }

    /// Goes to the screen of this cell, and creates it if the cell is free.
    /// In a universe, goes to the closest one.
    pub fn visit(&mut self, case: Case) {
        if let Some((bloc, depuis, univers)) = self.universe_of(self.actif)
            && self.screen_at(case).is_none()
        {
            // Past the edge of a globe is the other side of it.
            let ici = self.cell_of(self.actif).unwrap_or_default();
            if univers.forme == Forme::Globe
                && let Some(rang) = univers.across(depuis, ici, case)
            {
                self.goto(univers::join(bloc, rang));
                if let Some(lieu) = self.lieux.get_mut(&self.actif) {
                    lieu.case = case;
                }
                return;
            }
            let ecart = |autre: Case| {
                let (dc, dl) = (autre.colonne - case.colonne, autre.ligne - case.ligne);
                i64::from(dc).pow(2) + i64::from(dl).pow(2)
            };
            let siens = self.screens().filter(|(n, ..)| {
                self.universe_of(*n)
                    .is_some_and(|(autre, ..)| autre == bloc)
            });
            let proche = siens.min_by_key(|(_, autre, _)| ecart(*autre));
            if let Some(numero) = proche.map(|(numero, ..)| numero) {
                self.goto(numero);
            }
            return;
        }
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
        let parti = vide && numero != self.actif && self.lieux.remove(&numero).is_some();
        if parti {
            self.venues.retain(|venue| *venue != Venue::Ecran(numero));
        }
        parti
    }

    /// The windows this screen holds, without order.
    #[must_use]
    pub fn windows_of(&self, numero: Numero) -> Vec<Fenetre> {
        let siennes = self
            .screen(numero)
            .map(|ecran| ecran.windows().to_vec())
            .unwrap_or_default();
        let speciaux = self
            .speciaux
            .values()
            .filter(|special| special.moniteur == numero)
            .flat_map(|special| special.ecran.windows().to_vec())
            .collect::<Vec<_>>();
        siennes.into_iter().chain(speciaux).collect()
    }

    /// Moves every window of this screen into another one, at their place as
    /// much as the destination allows: the screen, once empty, can be
    /// removed. Nothing is lost: tiled, floating and full-screen windows all
    /// cross.
    pub fn evacuate_screen(&mut self, numero: Numero, vers: Numero) {
        let vers = self.host(vers);
        if numero == vers {
            return;
        }
        // Gathered on the plane without an edge, they do not move: the cell
        // they leave is a piece of it.
        let pas = match (self.cell_of(numero), self.cell_of(vers)) {
            (Some(ici), Some(la)) if self.host(numero) == vers => {
                let (ici, la) = (self.plan.origin(ici), self.plan.origin(la));
                Some((ici.x - la.x, ici.y - la.y))
            }
            _ => None,
        };
        if pas.is_some() {
            for special in self.speciaux.values_mut() {
                if special.moniteur == numero {
                    special.moniteur = vers;
                }
            }
            if let Some(nom) = self.montrees.remove(&numero) {
                self.montrees.entry(vers).or_insert(nom);
            }
        }
        for fenetre in self.windows_of(numero) {
            // The rest of a group came with its first one.
            if let Some(pas) = pas
                && self.holder_of(fenetre) == Some(numero)
            {
                self.shift(fenetre, pas);
            }
            self.carry(fenetre, vers, None);
        }
    }

    /// The neighboring screen in this direction: the closest on the same row
    /// or column, or failing that the least off-course. Holes and empty
    /// screens are skipped: an empty screen keeps its cell, one goes there by
    /// its number.
    #[must_use]
    pub fn neighbor_screen(&self, sens: Sens) -> Option<Numero> {
        let Some((bloc, rang, univers)) = self.universe_of(self.actif) else {
            return self.closest(sens, false);
        };
        if univers.forme != Forme::Globe {
            return self.closest(sens, false);
        }
        let (mut ici, mut vus) = (rang, 0);
        while vus < univers.count() {
            ici = univers.beside(ici, sens)?.0;
            vus += 1;
            let numero = univers::join(bloc, ici);
            if ici == rang {
                return None;
            }
            if self.screen(numero).is_some_and(|ecran| !ecran.is_empty()) {
                return Some(numero);
            }
        }
        None
    }

    /// The closest screen in this direction, among those of the same monitor
    /// when it has a universe.
    fn closest(&self, sens: Sens, vides: bool) -> Option<Numero> {
        let ici = self.cell_of(self.actif)?;
        let bloc = self.universe_of(self.actif).map(|(bloc, ..)| bloc);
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
            .filter(|e| vides || !e.2.is_empty())
            .filter(|e| self.universe_of(e.0).map(|(autre, ..)| autre) == bloc)
            .filter_map(|(numero, case, _)| Some((mesurer(case)?, numero)))
            .min()
            .map(|(_, numero)| numero)
    }

    /// Opens a window in the active screen. `souris` is relative to the view.
    pub fn open(&mut self, fenetre: Fenetre, souris: Point, entre: bool) {
        self.epinglee_active = None;
        let (ecran, regles) = self.visible();
        ecran.open(fenetre, souris, &regles, entre);
    }

    pub fn open_floating(&mut self, fenetre: Fenetre, taille: (f64, f64)) {
        self.epinglee_active = None;
        let (ecran, regles) = self.visible();
        ecran.open_floating(fenetre, taille, &regles);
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
        self.fixees.remove(&fenetre);
        self.epinglee_active.take_if(|f| *f == fenetre);
        self.muettes.remove(&fenetre);
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.close(fenetre, regles);
        }
        let noms = self.speciaux.keys().cloned().collect::<Vec<_>>();
        for nom in noms {
            let Some(special) = self.speciaux.get(&nom) else {
                continue;
            };
            let moniteur = special.moniteur;
            let regles = self.rules_for(moniteur).clone();
            let Some(special) = self.speciaux.get_mut(&nom) else {
                continue;
            };
            let dedans = special.ecran.contains(fenetre);
            special.ecran.close(fenetre, &regles);
            if dedans {
                // If it was shown, whoever listens will hear about it.
                self.videe |= self.bury_if_empty(&nom);
            }
        }
    }

    /// A special workspace whose last window is gone dies, like at
    /// Hyprland's. True if it was shown.
    fn bury_if_empty(&mut self, nom: &str) -> bool {
        if self.special(nom).is_none_or(|ecran| !ecran.is_empty()) {
            return false;
        }
        let montree = self.montrees.values().any(|montre| montre == nom);
        self.montrees.retain(|_, montre| montre != nom);
        self.speciaux.remove(nom);
        self.venues
            .retain(|venue| !matches!(venue, Venue::Special(autre) if autre == nom));
        montree
    }

    /// Gives the keyboard to a window, and goes to its screen. A window of a
    /// hidden special workspace shows that special, like at Hyprland's.
    pub fn focus(&mut self, fenetre: Fenetre) {
        let parle = self.is_pinned(fenetre) && !self.muettes.contains(&fenetre);
        self.epinglee_active = parle.then_some(fenetre);
        self.go_near(fenetre);
        if let Some(nom) = self.special_of(fenetre).map(str::to_owned) {
            let numero = self.speciaux[&nom].moniteur;
            if self.montrees.get(&numero).map(String::as_str) != Some(nom.as_str()) {
                self.show_special(numero, &nom);
            }
            self.actif = numero;
            let ecran = &mut self
                .speciaux
                .get_mut(&nom)
                .unwrap_or_else(|| unreachable!())
                .ecran;
            ecran.focus_dispatch(fenetre);
            ecran.reveal(fenetre);
            ecran.raise(fenetre);
            return;
        }
        if let Some(numero) = self.screen_of(fenetre) {
            self.approach(numero, None);
            self.actif = numero;
            let ecran = self.current().0;
            ecran.focus_dispatch(fenetre);
            ecran.reveal(fenetre);
            ecran.raise(fenetre);
        }
    }

    /// Goes to the screen a window of the plan stands on, unless it is seen
    /// from here.
    fn go_near(&mut self, fenetre: Fenetre) {
        let mut epinglees = self.epinglees.iter();
        let Some((_, boite)) = epinglees.find(|(f, _)| *f == fenetre && self.fixees.contains(f))
        else {
            return;
        };
        let touche = |case: Case| {
            let coin = self.plan.origin(case);
            let cadre = self.screen_rect().translate(coin.x, coin.y);
            boite.x < cadre.right()
                && cadre.x < boite.right()
                && boite.y < cadre.bottom()
                && cadre.y < boite.bottom()
        };
        let ici = self.cell_of(self.actif);
        if ici.is_some_and(touche) {
            return;
        }
        let la = self.screens().find(|(_, case, _)| touche(*case));
        if let Some(numero) = la.map(|(numero, ..)| numero) {
            self.actif = numero;
        }
    }

    /// Gives the keyboard to the window the mouse hovers over, without moving
    /// anything: neither the view, nor the order of the windows.
    pub fn focus_hovered(&mut self, fenetre: Fenetre) {
        if self.is_pinned(fenetre) {
            self.epinglee_active = Some(fenetre);
        } else if self.screen_of(fenetre) == Some(self.actif) {
            self.epinglee_active = None;
            self.visible().0.focus(fenetre);
        }
    }

    /// Goes in this direction: to the next window, else to the neighboring
    /// screen, else to the opposite edge. Everything is thus within reach of
    /// four keys. The plane without an edge has no opposite one: past the
    /// last window, one stays.
    pub fn navigate(&mut self, sens: Sens) {
        self.epinglee_active = None;
        let sans_bord = self.is_boundless(self.actif);
        let ecran = self.visible().0;
        let voisine = if sans_bord {
            ecran.ahead(sens)
        } else {
            ecran.neighbor(sens)
        };
        if let Some(voisine) = voisine {
            ecran.focus_dispatch(voisine);
        } else if let Some(voisin) = self.neighbor_screen(sens) {
            self.approach(voisin, Some(sens));
            self.actif = voisin;
            let ecran = self.current().0;
            if let Some(premiere) = ecran.entry_window(sens) {
                ecran.focus_dispatch(premiere);
            }
        } else if !sans_bord {
            let ecran = self.current().0;
            if let Some(opposee) = ecran.from_opposite_edge(sens) {
                ecran.focus_dispatch(opposee);
            }
        }
    }

    /// Moves the active one in this direction, and into the neighboring
    /// screen if it is already at the edge.
    pub fn move_active(&mut self, sens: Sens) {
        let voisin = self.neighbor_screen(sens);
        let (ecran, regles) = self.visible();
        let Some(active) = ecran.active() else {
            return;
        };
        let au_bord = ecran.at_edge(sens, &regles);
        match voisin {
            Some(voisin) if au_bord && ecran.fullscreen().is_none() => {
                let seuil = ecran.entry_point(sens);
                let flotte = ecran.is_floating(active);
                self.carry(active, voisin, Some(seuil));
                self.approach(voisin, Some(sens));
                self.actif = voisin;
                if flotte {
                    // It enters by the edge it just crossed.
                    let (ecran, regles) = self.current();
                    ecran.move_active(sens.opposite(), &regles);
                }
            }
            _ => {
                ecran.move_active(sens, &regles);
            }
        }
    }

    /// Sends a window to another screen, created if needed, without going
    /// there.
    pub fn send_to(&mut self, fenetre: Fenetre, numero: Numero) {
        let numero = self.host(numero);
        self.prepare(numero);
        self.epinglee_active = None;
        self.carry(fenetre, numero, None);
    }

    /// Sends a window to this named special workspace, created if needed on
    /// the active screen, without going there.
    pub fn send_to_special(&mut self, fenetre: Fenetre, nom: &str) {
        // A pinned one belongs to the view: it stays there, as when it is
        // sent to a screen. And one that is there already has no way to go.
        let depuis = self.special_of(fenetre).map(str::to_owned);
        if self.is_pinned(fenetre) || depuis.as_deref() == Some(nom) {
            return;
        }
        if !self.speciaux.contains_key(nom) {
            self.venues.push(Venue::Special(nom.to_owned()));
            let (cadre, reserve) = self.frame(self.actif);
            let ecran = Ecran::new(cadre, reserve, self.rules_for(self.actif));
            self.speciaux.insert(
                nom.to_owned(),
                Special {
                    moniteur: self.actif,
                    ecran,
                },
            );
        }
        self.epinglee_active = None;
        // It no longer stands on the plane without an edge, but in front of
        // it: only where it was around its place remains.
        if let Some(la) = self.holder_of(fenetre).and(self.number_of(fenetre))
            && let Some(la) = self.place(la)
        {
            self.shift(fenetre, (-la.x, -la.y));
        }
        let centre = self.frame(self.actif).0.center();
        let Some(colis) = self.detach_from_anywhere(fenetre) else {
            return;
        };
        let regles = self.rules_for(self.actif).clone();
        let ecran = &mut self
            .speciaux
            .get_mut(nom)
            .unwrap_or_else(|| unreachable!())
            .ecran;
        ecran.deliver(colis, centre, &regles);
        if let Some(depuis) = depuis {
            self.videe |= self.bury_if_empty(&depuis);
        }
    }

    /// True for a tab of a group that another one hides.
    #[must_use]
    pub fn is_grouped_behind(&self, fenetre: Fenetre) -> bool {
        if let Some(special) = self.special_of(fenetre).and_then(|n| self.speciaux.get(n)) {
            return special.ecran.grouped_behind(fenetre);
        }
        self.screen_of(fenetre)
            .and_then(|numero| self.screen(numero))
            .is_some_and(|ecran| ecran.grouped_behind(fenetre))
    }

    /// The tab order of this window's group, wherever its screen is;
    /// without it if it has none.
    #[must_use]
    pub fn group_of_anywhere(&self, fenetre: Fenetre) -> Vec<Fenetre> {
        self.group_around(fenetre)
            .map(|groupe| groupe.membres().to_vec())
            .unwrap_or_default()
    }

    /// The group that holds this window, on a screen or a special workspace.
    fn group_around(&self, fenetre: Fenetre) -> Option<&Groupe> {
        let speciaux = self.speciaux.values().map(|special| &special.ecran);
        { speciaux.chain(self.screens().map(|(.., ecran)| ecran)) }
            .find_map(|ecran| ecran.group_of(fenetre))
            .map(|(_, groupe)| groupe)
    }

    /// True when this window's group is locked, wherever its screen is:
    /// the strip of tabs takes the locked colors of the indicator for it
    /// (REN-2 bis). False without a group.
    #[must_use]
    pub fn group_lock_anywhere(&self, fenetre: Fenetre) -> bool {
        self.group_around(fenetre).is_some_and(Groupe::verrou)
    }

    /// Removes a window from wherever it is, with its group, without giving
    /// its place to another.
    fn detach_from_anywhere(&mut self, fenetre: Fenetre) -> Option<Colis> {
        if let Some(numero) = self.holder_of(fenetre)
            && let Some(lieu) = self.lieux.get_mut(&numero)
        {
            let regles = lieu.regles.clone().unwrap_or_else(|| self.regles.clone());
            return Some(lieu.ecran.detach(fenetre, &regles));
        }
        let montree = self.special_of(fenetre).map(str::to_owned);
        if let Some(nom) = montree {
            let moniteur = self.speciaux.get(&nom)?.moniteur;
            let regles = self.rules_for(moniteur).clone();
            let ecran = &mut self
                .speciaux
                .get_mut(&nom)
                .unwrap_or_else(|| unreachable!())
                .ecran;
            return Some(ecran.detach(fenetre, &regles));
        }
        None
    }

    fn carry(&mut self, fenetre: Fenetre, vers: Numero, point: Option<Point>) {
        let point = point.unwrap_or(self.frame(vers).0.center());
        let ici = self.holder_of(fenetre);
        let special = self.special_of(fenetre).map(str::to_owned);
        let nulle_part = ici.is_none() && special.is_none();
        if nulle_part || ici == Some(vers) || !self.lieux.contains_key(&vers) {
            return;
        }
        // It leaves the plane without an edge for a screen: what it keeps is
        // where it stood around its place.
        if let Some(ici) = ici
            && self.is_boundless(ici)
            && self.host(ici) != vers
            && let Some(la) = self.number_of(fenetre).and_then(|n| self.place(n))
        {
            self.shift(fenetre, (-la.x, -la.y));
        }
        if let Some(colis) = self.detach_from_anywhere(fenetre)
            && let Some(lieu) = self.lieux.get_mut(&vers)
        {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.deliver(colis, point, regles);
        }
        if let Some(special) = special {
            // The gesture that empties it says itself that it is gone.
            self.bury_if_empty(&special);
        }
    }

    /// Pins the active one to the view if it floats; if it is already pinned,
    /// gives it back to the active screen, where one sees it.
    pub fn toggle_pin(&mut self) {
        if let Some(epinglee) = self.epinglee_active.take() {
            if let Some(rang) = self.epinglees.iter().position(|(f, _)| *f == epinglee) {
                let (_, mut boite) = self.epinglees.remove(rang);
                if self.fixees.remove(&epinglee) {
                    let case = self.cell_of(self.actif).unwrap_or_default();
                    let coin = self.plan.origin(case);
                    boite = boite.translate(-coin.x, -coin.y);
                }
                let (ecran, regles) = self.visible();
                ecran.receive(epinglee, Some(boite), boite.center(), &regles);
            }
            return;
        }
        let (ecran, regles) = self.visible();
        // The view holds windows, not groups: a grouped one stays.
        let active = ecran
            .active()
            .filter(|active| ecran.is_floating(*active) && ecran.group_of(*active).is_none());
        if let Some(active) = active
            && let Some(boite) = ecran.detach(active, &regles).boite
        {
            self.epinglees.push((active, boite));
            self.epinglee_active = Some(active);
        }
    }

    /// The box of a window pinned to the view, in the coordinates of the view.
    #[must_use]
    pub fn pinned_box(&self, fenetre: Fenetre) -> Option<Rect> {
        let boite = self.epinglees.iter().find(|(f, _)| *f == fenetre);
        boite
            .filter(|_| !self.fixees.contains(&fenetre))
            .map(|(_, boite)| *boite)
    }

    /// Moves a pinned window, whoever has the keyboard.
    pub fn shift_pinned(&mut self, fenetre: Fenetre, delta: Point) {
        for (_, boite) in self.epinglees.iter_mut().filter(|(f, _)| *f == fenetre) {
            *boite = boite.translate(delta.x, delta.y);
        }
    }

    /// Gives the active pinned one back to this screen, and goes there.
    pub fn unpin_on(&mut self, numero: Numero) {
        self.prepare(numero);
        self.actif = numero;
        self.toggle_pin();
    }

    /// Pins the active one to this, where one sees it, if it floats; `vue` is
    /// the top-left corner of what one looks at. Nothing, it goes back to the
    /// active screen.
    pub fn anchor(&mut self, ancre: Option<Ancre>, vue: Point) {
        let avant = self.epinglee_active.and_then(|f| self.anchor_of(f));
        if avant == ancre {
            return;
        }
        if avant.is_none() || ancre.is_none() {
            self.toggle_pin();
        }
        let Some(fenetre) = self.epinglee_active else {
            return;
        };
        let voulue = ancre == Some(Ancre::Plan);
        if self.fixees.contains(&fenetre) == voulue {
            return;
        }
        // On its screen, a window has no view: its cell tells where it is.
        let coin = match avant {
            None => self
                .plan
                .origin(self.cell_of(self.actif).unwrap_or_default()),
            Some(_) => vue,
        };
        let sens = if voulue { 1.0 } else { -1.0 };
        for (_, boite) in self.epinglees.iter_mut().filter(|(f, _)| *f == fenetre) {
            *boite = boite.translate(sens * coin.x, sens * coin.y);
        }
        if voulue {
            self.fixees.insert(fenetre);
        } else {
            self.fixees.remove(&fenetre);
        }
    }

    /// What a pinned window holds on to.
    #[must_use]
    pub fn anchor_of(&self, fenetre: Fenetre) -> Option<Ancre> {
        self.is_pinned(fenetre)
            .then_some(if self.fixees.contains(&fenetre) {
                Ancre::Plan
            } else {
                Ancre::Vue
            })
    }

    /// True if there are windows to carry along when the view moves.
    #[must_use]
    pub fn has_pinned(&self) -> bool {
        self.epinglees.len() > self.fixees.len()
    }

    #[must_use]
    pub fn is_pinned(&self, fenetre: Fenetre) -> bool {
        self.epinglees.iter().any(|(f, _)| *f == fenetre)
    }

    /// Swaps the active one with its neighbor on this side.
    pub fn swap(&mut self, sens: Sens) {
        let (ecran, regles) = self.visible();
        ecran.swap(sens, &regles);
    }

    pub fn resize(&mut self, delta: (f64, f64), coin: Option<Coin>) {
        let active = self.epinglee_active;
        if let Some((_, boite)) = self.epinglees.iter_mut().find(|(f, _)| Some(*f) == active) {
            *boite = resized(boite, delta, coin);
            return;
        }
        let (ecran, regles) = self.visible();
        ecran.resize(delta, coin, &regles);
    }

    /// Pushes the active one, if it floats or if it is pinned.
    pub fn push(&mut self, delta: (f64, f64)) {
        let active = self.epinglee_active;
        match self.epinglees.iter_mut().find(|(f, _)| Some(*f) == active) {
            Some((_, boite)) => *boite = boite.translate(delta.0, delta.1),
            None => self.visible().0.push(delta),
        }
    }

    /// Drags the active one with the mouse: see [`Ecran::drag`]. A pinned
    /// one belongs to no plan, nothing attracts it.
    pub fn drag(&mut self, delta: (f64, f64), retenue: (f64, f64), vue: &Vue) -> (f64, f64) {
        if self.epinglee_active.is_some() {
            self.push(delta);
            return (0.0, 0.0);
        }
        let (ecran, regles) = self.visible();
        ecran.drag(delta, retenue, Some(vue), &regles)
    }

    /// Does what one asks of an island of the active screen.
    pub fn island(&mut self, geste: &GesteIlot) -> Result<(), Refus> {
        let (ecran, regles) = self.visible();
        ecran.island(geste, &regles)
    }

    /// An island of the active screen, to have it again later.
    pub fn saved_island(&self, nom: Option<&str>) -> Result<IlotGarde, Refus> {
        let (ecran, _) = self.shown().ok_or(Refus::Etat("aucun écran"))?;
        ecran.saved_island(nom)
    }

    /// Makes this island again on the active screen: see
    /// [`Ecran::restore_island`].
    pub fn restore_island(
        &mut self,
        garde: &IlotGarde,
        qui: &[(Fenetre, Fenetre)],
    ) -> Result<(), Refus> {
        let (ecran, regles) = self.visible();
        ecran.restore_island(garde, qui, &regles)
    }

    /// The islands of the active screen, each where it is on the plane.
    #[must_use]
    pub fn islands(&self) -> Vec<IlotVu> {
        self.shown()
            .map(|(ecran, _)| self.on_plane(self.actif, ecran))
            .unwrap_or_default()
    }

    /// The same, of this screen.
    #[must_use]
    pub fn islands_on(&self, numero: Numero) -> Vec<IlotVu> {
        self.screen(numero)
            .map(|ecran| self.on_plane(numero, ecran))
            .unwrap_or_default()
    }

    fn on_plane(&self, numero: Numero, ecran: &Ecran) -> Vec<IlotVu> {
        let case = self.cell_of(numero).unwrap_or_default();
        let origine = self.plan.origin(case);
        let mut ilots = ecran.islands(self.rules_for(numero));
        for ilot in &mut ilots {
            ilot.cadre = ilot.cadre.translate(origine.x, origine.y);
        }
        ilots
    }

    /// The island of this window, and whether it tiles it.
    #[must_use]
    pub fn island_of(&self, fenetre: Fenetre) -> Option<(String, bool)> {
        let ecrans = self.screens().map(|(.., ecran)| ecran);
        let ecrans = ecrans.chain(self.speciaux.values().map(|special| &special.ecran));
        { ecrans }.find_map(|ecran| {
            let nom = ecran.island_of(fenetre)?;
            Some((nom.to_owned(), ecran.is_tiled_in_island(fenetre)))
        })
    }

    /// This window joins this island of its screen.
    pub fn join_island(&mut self, nom: &str, fenetre: Fenetre) {
        let ecrans = self.lieux.values_mut().map(|lieu| &mut lieu.ecran);
        let ecrans = ecrans.chain(self.speciaux.values_mut().map(|s| &mut s.ecran));
        for ecran in ecrans.filter(|ecran| ecran.contains(fenetre)) {
            ecran.join_island(nom, fenetre);
        }
    }

    /// Carries an island by its frame: see [`Self::drag`].
    pub fn drag_island(
        &mut self,
        nom: &str,
        delta: (f64, f64),
        retenue: (f64, f64),
        vue: &Vue,
    ) -> (f64, f64) {
        let (ecran, regles) = self.visible();
        ecran.drag_island(nom, delta, retenue, Some(vue), &regles)
    }

    /// The lines the active window, or its whole island, shares with what
    /// one sees of the active screen, on the plane.
    #[must_use]
    pub fn guides(&self, vue: &Vue, entier: bool) -> Vec<Guide> {
        let Some((ecran, _)) = self.shown().filter(|_| self.epinglee_active.is_none()) else {
            return Vec::new();
        };
        let regles = self.rules_for(self.actif);
        let case = self.cell_of(self.actif).unwrap_or_default();
        let origine = self.plan.origin(case);
        let mut guides = ecran.guides(vue, entier, regles);
        for guide in &mut guides {
            let (place, long) = match guide.vertical {
                true => (origine.x, origine.y),
                false => (origine.y, origine.x),
            };
            guide.place += place;
            guide.debut += long;
            guide.fin += long;
        }
        guides
    }

    pub fn toggle_float(&mut self, voulue: (f64, f64), souris: Point) {
        let (ecran, regles) = self.visible();
        ecran.toggle_float(voulue, souris, &regles);
    }

    pub fn toggle_fullscreen(&mut self, plein: Plein) {
        // A pinned one is already above everything: it covers nothing, but
        // ends what covers.
        let epinglee = self.epinglee_active.is_some();
        let ecran = self.visible().0;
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
        for special in self.speciaux.values_mut() {
            special.ecran.cover(fenetre, plein);
        }
    }

    /// Follows the size a floating window gave itself.
    pub fn set_size(&mut self, fenetre: Fenetre, (l, h): (f64, f64)) {
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.set_size(fenetre, (l, h), regles);
        }
        for special in self.speciaux.values_mut() {
            let regles = self.regles.clone();
            special.ecran.set_size(fenetre, (l, h), &regles);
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
        let (cadre, reserve) = self.frame(numero);
        essai.relayout(cadre, reserve, regles);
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
        let (cadre, reserve) = self.frame(numero);
        essai.relayout(cadre, reserve, regles);
        essai.open(fenetre, souris, regles, true);
        let poses = essai.placements(regles);
        let pose = poses.iter().find(|pose| pose.fenetre == fenetre)?;
        Some(pose.boite)
    }

    /// What the active screen shows: a special workspace, or its own.
    fn shown(&self) -> Option<(&Ecran, bool)> {
        let special = self.montrees.get(&self.actif);
        let special = special.and_then(|nom| self.speciaux.get(nom));
        match special {
            Some(special) => Some((&special.ecran, true)),
            None => Some((self.screen(self.actif)?, false)),
        }
    }

    /// What `monocle` shows on the active screen ([`Ecran::monocle_position`]),
    /// its room counted on the plan.
    #[must_use]
    pub fn monocle_position(&self) -> Option<(Fenetre, usize, usize, Rect)> {
        let (fenetre, rang, total, libre) = self.shown()?.0.monocle_position()?;
        let origine = self.plan.origin(self.cell_of(self.actif)?);
        Some((fenetre, rang, total, libre.translate(origine.x, origine.y)))
    }

    /// True when one chose in advance on which side of the active window the
    /// next one opens.
    #[must_use]
    pub fn direction_chosen(&self) -> bool {
        self.shown()
            .is_some_and(|(ecran, _)| ecran.direction_chosen())
    }

    /// The place on the plan of the next window of the active screen, under
    /// these settings.
    #[must_use]
    pub fn preview_next(&self, regles: &Regles, souris: Point) -> Option<Rect> {
        let prochaine = Fenetre(u64::MAX);
        let (ecran, special) = self.shown()?;
        let boite = if special {
            let mut essai = ecran.clone();
            essai.open(prochaine, souris, regles, true);
            let poses = essai.placements(regles);
            poses.iter().find(|pose| pose.fenetre == prochaine)?.boite
        } else {
            self.preview_open(self.actif, regles, prochaine, souris)?
        };
        let origine = self.plan.origin(self.cell_of(self.actif)?);
        Some(boite.translate(origine.x, origine.y))
    }

    pub fn recenter(&mut self) {
        self.visible().0.recenter();
    }

    /// A `hl.dsp.layout` message for the active screen.
    pub fn handle_message(&mut self, message: &str) -> Result<(), Refus> {
        let (ecran, regles) = self.visible();
        ecran.handle_message(message, &regles)
    }

    /// All the windows at their place on the plan, from the lowest to the
    /// highest. `vue` is the top-left corner of what one looks at.
    #[must_use]
    pub fn placements(&self, vue: Point) -> Vec<Posee> {
        let mut poses = Vec::new();
        for (numero, case, ecran) in self.screens() {
            let origine = self.plan.origin(case);
            let montree = self.montrees.get(&numero).cloned();
            let siennes = ecran
                .placements(self.rules_for(numero))
                .into_iter()
                .map(|mut pose| {
                    pose.boite = pose.boite.translate(origine.x, origine.y);
                    // A shown special covers its screen: its own windows take
                    // its place, the screen's make room behind it.
                    pose.masquee |= montree.is_some();
                    Posee {
                        ecran: Some(numero),
                        pose,
                    }
                });
            poses.extend(siennes);
            if let Some(special) = montree.as_deref().and_then(|nom| self.speciaux.get(nom)) {
                poses.extend(
                    special
                        .ecran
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
        }
        // A special that no one sees keeps its windows at their place: they
        // are told, but stay out of the render.
        for (nom, special) in &self.speciaux {
            if self.montrees.values().any(|montre| montre == nom) {
                continue;
            }
            let origine = self
                .cell_of(special.moniteur)
                .map(|case| self.plan.origin(case))
                .unwrap_or_default();
            poses.extend(
                special
                    .ecran
                    .placements(self.rules_for(special.moniteur))
                    .into_iter()
                    .map(|mut pose| {
                        pose.boite = pose.boite.translate(origine.x, origine.y);
                        pose.masquee = true;
                        Posee {
                            ecran: Some(special.moniteur),
                            pose,
                        }
                    }),
            );
        }
        poses.extend(self.epinglees.iter().map(|(fenetre, boite)| Posee {
            ecran: None,
            pose: Pose {
                fenetre: *fenetre,
                boite: if self.fixees.contains(fenetre) {
                    boite.pixel_snapped()
                } else {
                    boite.translate(vue.x, vue.y).pixel_snapped()
                },
                etat: Etat::Flottante,
                cachee: false,
                masquee: false,
            },
        }));
        poses
    }

    /// The tabbed groups of this screen, its specials included: each one as
    /// (its first window, its tab order, its visible one, its lock).
    #[must_use]
    pub fn groups_of(&self, numero: Numero) -> Vec<(Fenetre, Vec<Fenetre>, Fenetre, bool)> {
        let siens: Vec<(Fenetre, Vec<Fenetre>, Fenetre, bool)> =
            self.screen(numero).map(Ecran::groups).unwrap_or_default();
        let speciaux: Vec<(Fenetre, Vec<Fenetre>, Fenetre, bool)> = self
            .speciaux
            .values()
            .filter(|special| special.moniteur == numero)
            .flat_map(|special| special.ecran.groups())
            .collect();
        siens.into_iter().chain(speciaux).collect()
    }

    /// Opens or closes the group of this window, wherever it stands. True
    /// when a group was created.
    pub fn toggle_group(&mut self, fenetre: Fenetre, souris: Point) -> bool {
        let (ecran, regles) = self.ecran_of(fenetre);
        ecran.toggle_group(fenetre, souris, &regles)
    }

    /// Opens this window into the group of the active one, if it takes it:
    /// a floating newcomer enters only a floating group.
    pub fn join_active_group(&mut self, fenetre: Fenetre) -> bool {
        let (ecran, regles) = self.visible();
        let flotte = ecran.active().is_some_and(|a| ecran.is_floating(a));
        flotte && ecran.join_active_group(fenetre, &regles)
    }

    /// Remembers the size this window asks for, for when it floats, unless
    /// it already floated.
    pub fn note_size(&mut self, fenetre: Fenetre, taille: (f64, f64)) {
        self.ecran_of(fenetre).0.note_size(fenetre, taille);
    }

    /// Shows the next or the previous tab of this window's group. The newly
    /// visible one.
    pub fn cycle_group(&mut self, fenetre: Fenetre, avant: bool) -> Option<Fenetre> {
        let (ecran, _) = self.ecran_of(fenetre);
        ecran.cycle_group(fenetre, avant)
    }

    /// Shows the tab at this rank, counted from 1.
    pub fn set_group_active(&mut self, fenetre: Fenetre, index: usize) -> Option<Fenetre> {
        let (ecran, _) = self.ecran_of(fenetre);
        ecran.set_group_active(fenetre, index)
    }

    /// Locks or unlocks this window's group.
    pub fn lock_group(&mut self, fenetre: Fenetre, verrou: bool) {
        let (ecran, _) = self.ecran_of(fenetre);
        ecran.lock_group(fenetre, verrou);
    }

    /// Denies this window's group: no window moves into it.
    pub fn deny_group(&mut self, fenetre: Fenetre) {
        let (ecran, _) = self.ecran_of(fenetre);
        ecran.deny_group(fenetre);
    }

    /// Locks every group of every screen, and the ones to come.
    pub fn lock_all_groups(&mut self, verrou: bool) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.lock_all_groups(verrou);
        }
        for special in self.speciaux.values_mut() {
            special.ecran.lock_all_groups(verrou);
        }
    }

    #[must_use]
    pub fn groups_locked(&self) -> bool {
        self.screen(self.actif).is_some_and(Ecran::groups_locked)
    }

    /// Moves this window into the group standing in this direction, on its
    /// own screen. True when it moved.
    pub fn move_into_group(&mut self, fenetre: Fenetre, sens: Sens) -> bool {
        let (ecran, regles) = self.ecran_of(fenetre);
        ecran.move_into_group(fenetre, sens, &regles)
    }

    /// Puts this window, or its whole group, into the group of `cible`, if
    /// they are on the same screen. True when it moved.
    pub fn merge_into(&mut self, fenetre: Fenetre, cible: Fenetre, rang: Option<usize>) -> bool {
        let (ecran, regles) = self.ecran_of(cible);
        ecran.merge_into(fenetre, cible, rang, &regles)
    }

    /// Takes this window out of its group, and places it next to it, on this
    /// side or on the one of the mouse.
    pub fn move_out_of_group(
        &mut self,
        fenetre: Fenetre,
        sens: Option<Sens>,
        souris: Point,
    ) -> bool {
        let (ecran, regles) = self.ecran_of(fenetre);
        ecran.move_out_of_group(fenetre, sens, souris, &regles)
    }

    /// Swaps the visible tab of this window's group with the next or the
    /// previous one. The keyboard follows the visible tab.
    pub fn swap_group_tab(&mut self, fenetre: Fenetre, avant: bool) {
        let (ecran, _) = self.ecran_of(fenetre);
        ecran.swap_group_tab(fenetre, avant);
    }

    /// The window one meets from this one in this direction, on its own
    /// screen.
    #[must_use]
    pub fn neighbor_of(&self, fenetre: Fenetre, sens: Sens) -> Option<Fenetre> {
        let ici = self.screen_of(fenetre)?;
        if self.special_of(fenetre).is_some() {
            return self
                .speciaux
                .values()
                .find(|special| special.moniteur == ici)
                .filter(|special| special.ecran.contains(fenetre))
                .and_then(|special| special.ecran.neighbor_of(fenetre, sens));
        }
        self.screen(ici)?.neighbor_of(fenetre, sens)
    }

    /// The screen that holds this window, with its settings: the one that
    /// shows it, else the one where it stands.
    fn ecran_of(&mut self, fenetre: Fenetre) -> (&mut Ecran, Regles) {
        let nom = self.special_of(fenetre).map(str::to_owned);
        if self
            .speciaux
            .contains_key(nom.as_deref().unwrap_or_default())
        {
            let nom = nom.unwrap_or_default();
            let numero = self.speciaux[&nom].moniteur;
            let regles = self.rules_for(numero).clone();
            let ecran = &mut self
                .speciaux
                .get_mut(&nom)
                .unwrap_or_else(|| unreachable!())
                .ecran;
            return (ecran, regles);
        }
        match self
            .screen_of(fenetre)
            .filter(|numero| self.lieux.contains_key(numero))
        {
            Some(numero) => {
                let lieu = self
                    .lieux
                    .get_mut(&numero)
                    .unwrap_or_else(|| unreachable!());
                let regles = lieu.regles.clone().unwrap_or_else(|| self.regles.clone());
                (&mut lieu.ecran, regles)
            }
            None => self.visible(),
        }
    }
}
