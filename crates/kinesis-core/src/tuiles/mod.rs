//! Tiling: `dwindle`, `master`, `scrolling` and `monocle`, with Hyprland's
//! rules.
//!
//! They share the usable area between the windows. Tiles touch: gaps and
//! borders are removed afterwards, by [`Tuiles::content`].

mod disposition;
mod dwindle;
mod maitre;
mod minimums;
mod monocle;
mod scrolling;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

pub use disposition::{Cadre, Disposition};
pub use dwindle::{Cote, Dwindle, ReglesDwindle};
pub use maitre::{Maitre, Orientation, ReglesMaitre, StatutNouvelle, VoisinageNouvelle};
pub use minimums::Minimums;
pub use monocle::{Monocle, ReglesMonocle};
pub use scrolling::{Ajustement, Defilant, Largeur, ReglesDefilant, SensBande};

use crate::{Fenetre, Marges, Point, Rect, Sens};

/// Which layout a screen uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Rangement {
    #[default]
    Dwindle,
    Maitre,
    Defilant,
    /// One window at a time, the others behind it.
    Monocle,
    /// The free plan (DRI-1): no tile, no cell — every window keeps an
    /// absolute box of its own, and nothing moves it but a gesture. The
    /// screen stands only for the frame of the view.
    Libre,
}

impl Rangement {
    /// In the order one goes through them.
    pub const TOUS: [Self; 5] = [
        Self::Dwindle,
        Self::Maitre,
        Self::Defilant,
        Self::Monocle,
        Self::Libre,
    ];

    /// Its name in the configuration, and for the programs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Dwindle => "dwindle",
            Self::Maitre => "master",
            Self::Defilant => "scrolling",
            Self::Monocle => "monocle",
            Self::Libre => "free",
        }
    }

    #[must_use]
    pub fn from_name(nom: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|un| un.name() == nom)
    }

    /// The one after it, or before it, going around.
    #[must_use]
    pub fn beside(self, apres: bool) -> Self {
        let combien = Self::TOUS.len();
        let ici = Self::TOUS.iter().position(|un| *un == self);
        let pas = if apres { 1 } else { combien - 1 };
        Self::TOUS[(ici.unwrap_or_default() + pas) % combien]
    }
}

/// The tiling settings, with Hyprland's defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Regles {
    pub rangement: Rangement,
    pub bordure: f64,
    /// Between two tiles, and between the tiles and the edge of the screen.
    pub entre: Marges,
    pub autour: Marges,
    /// How close the edge of a dragged window must come to another's for
    /// the free plan to snap them together (DRI-3). Zero, the free plan
    /// carries no magnetism; the tiled layouts never look at it.
    pub aimant: f64,
    pub dwindle: ReglesDwindle,
    pub maitre: ReglesMaitre,
    pub defilant: ReglesDefilant,
    #[serde(default)]
    pub monocle: ReglesMonocle,
    #[serde(default)]
    pub libre: crate::ReglesLibre,
    #[serde(default)]
    pub groupes: ReglesGroupes,
}

/// What the tabbed groups do by themselves, with Hyprland's defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReglesGroupes {
    /// A new window opens into the group of the active one.
    pub automatique: bool,
    /// The newcomer stands after the visible tab, and not at the end.
    pub apres_courante: bool,
    /// The keyboard follows the window that leaves a group.
    pub suivre_la_sortie: bool,
    /// A window sent to a screen enters the group that stands there alone.
    pub a_l_envoi: bool,
}

impl Default for ReglesGroupes {
    fn default() -> Self {
        Self {
            automatique: true,
            apres_courante: true,
            suivre_la_sortie: true,
            a_l_envoi: false,
        }
    }
}

impl Default for Regles {
    fn default() -> Self {
        Self {
            rangement: Rangement::default(),
            bordure: 1.0,
            entre: 5.0.into(),
            autour: 20.0.into(),
            aimant: 8.0,
            dwindle: ReglesDwindle::default(),
            maitre: ReglesMaitre::default(),
            defilant: ReglesDefilant::default(),
            monocle: ReglesMonocle::default(),
            libre: crate::ReglesLibre::default(),
            groupes: ReglesGroupes::default(),
        }
    }
}

impl Regles {
    /// What a window occupies of its tile: without the border, and without
    /// the gap on the side where it has a neighbor.
    #[must_use]
    pub fn content(&self, tuile: &Rect, zone: &Zone) -> Rect {
        let [gauche, haut, droite, bas] = tuile.touching_edges(&zone.utile);
        let ecart = |au_bord: bool, ecart: f64| if au_bord { 0.0 } else { ecart };
        tuile
            .pixel_snapped()
            .inset(Marges {
                gauche: ecart(gauche, self.entre.gauche),
                haut: ecart(haut, self.entre.haut),
                droite: ecart(droite, self.entre.droite),
                bas: ecart(bas, self.entre.bas),
            })
            .inset(self.bordure.into())
            .pixel_snapped()
    }
}

/// The room a screen has.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Zone {
    /// The whole screen.
    pub ecran: Rect,
    /// Without what the bars reserve.
    pub libre: Rect,
    /// Without, in addition, the gap around the tiles.
    pub utile: Rect,
    /// The most the gaps and the border take of a tile, in width and height.
    #[serde(default)]
    pub parure: (f64, f64),
}

impl Zone {
    #[must_use]
    pub fn new(ecran: Rect, reserve: Marges, regles: &Regles) -> Self {
        let libre = ecran.inset(reserve);
        Self {
            ecran,
            libre,
            utile: libre.inset(regles.autour),
            parure: (
                (regles.entre.gauche + regles.entre.droite + 2.0 * regles.bordure).ceil(),
                (regles.entre.haut + regles.entre.bas + 2.0 * regles.bordure).ceil(),
            ),
        }
    }

    /// A tile, extended to the edge of the screen where it touches the usable
    /// area: it thus touches what lies on the other side.
    #[must_use]
    pub fn extend_to_edge(&self, tuile: &Rect) -> Rect {
        let proche = |a: f64, b: f64| (a - b).abs() < 1.0;
        let bord = |a: f64, utile: f64, ecran: f64| if proche(a, utile) { ecran } else { a };
        let (u, e) = (&self.utile, &self.ecran);
        let x = bord(tuile.x, u.x, e.x).trunc();
        let y = bord(tuile.y, u.y, e.y).trunc();
        let droite = bord(tuile.right(), u.right(), e.right());
        let bas = bord(tuile.bottom(), u.bottom(), e.bottom());
        Rect::new(x, y, (droite - x).trunc(), (bas - y).trunc())
    }
}

/// The corner by which one drags a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coin {
    pub gauche: bool,
    pub haut: bool,
}

/// Why a message did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    Inconnu(String),
    Argument(&'static str),
    /// Nothing to do in the current state.
    Etat(&'static str),
}

impl fmt::Display for Refus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inconnu(message) => write!(f, "message inconnu : {message}"),
            Self::Argument(quoi) => write!(f, "argument refusé : {quoi}"),
            Self::Etat(quoi) => write!(f, "sans effet : {quoi}"),
        }
    }
}

impl std::error::Error for Refus {}

/// The tiled windows of a screen.
///
/// The free plan ([`Rangement::Libre`]) holds nothing here: its windows
/// float at a box of their own, kept by [`Ecran`](crate::Ecran) with the
/// other floating ones — they are floating ones, in the model's sense. The
/// variant exists so that a screen always says which layout it serves.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Tuiles {
    Dwindle(Dwindle),
    Maitre(Maitre),
    Defilant(Defilant),
    Monocle(Monocle),
    Libre,
}

impl Default for Tuiles {
    fn default() -> Self {
        Self::new(Rangement::default())
    }
}

impl Tuiles {
    #[must_use]
    pub fn new(rangement: Rangement) -> Self {
        match rangement {
            Rangement::Dwindle => Self::Dwindle(Dwindle::default()),
            Rangement::Maitre => Self::Maitre(Maitre::default()),
            Rangement::Defilant => Self::Defilant(Defilant::default()),
            Rangement::Monocle => Self::Monocle(Monocle::default()),
            Rangement::Libre => Self::Libre,
        }
    }

    #[must_use]
    pub fn layout_kind(&self) -> Rangement {
        match self {
            Self::Dwindle(_) => Rangement::Dwindle,
            Self::Maitre(_) => Rangement::Maitre,
            Self::Defilant(_) => Rangement::Defilant,
            Self::Monocle(_) => Rangement::Monocle,
            Self::Libre => Rangement::Libre,
        }
    }

    /// The layout itself; none on the free plan, which tiles nothing.
    fn layout(&self) -> Option<&dyn Disposition> {
        match self {
            Self::Dwindle(d) => Some(d),
            Self::Maitre(m) => Some(m),
            Self::Defilant(d) => Some(d),
            Self::Monocle(m) => Some(m),
            Self::Libre => None,
        }
    }

    fn layout_mut(&mut self) -> Option<&mut dyn Disposition> {
        match self {
            Self::Dwindle(d) => Some(d),
            Self::Maitre(m) => Some(m),
            Self::Defilant(d) => Some(d),
            Self::Monocle(m) => Some(m),
            Self::Libre => None,
        }
    }

    /// Tells what each window needs at least. It counts from the next split.
    pub(crate) fn constrain(&mut self, minimums: &Arc<Minimums>) {
        if let Some(layout) = self.layout_mut() {
            layout.constrain(minimums);
        }
    }

    /// Takes in, in this order, the windows of another tiled layout: what
    /// Hyprland does of a change of layout.
    pub(crate) fn take_over(
        &mut self,
        fenetres: impl Iterator<Item = Fenetre>,
        zone: &Zone,
        regles: &Regles,
    ) {
        let mut precedente = None;
        for fenetre in fenetres {
            self.open(fenetre, precedente, zone.utile.center(), zone, regles);
            precedente = Some(fenetre);
        }
    }

    /// Tiles a window that was already there under another layout, where it
    /// showed if the layout allows it.
    pub(crate) fn adopt(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        boite: Rect,
        zone: &Zone,
        regles: &Regles,
    ) {
        if let Some(layout) = self.layout_mut() {
            layout.adopt(fenetre, sur, boite, Cadre { zone, regles });
        }
    }

    /// Tiles a new window, next to `sur` if it is tiled here.
    pub fn open(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        zone: &Zone,
        regles: &Regles,
    ) {
        if let Some(layout) = self.layout_mut() {
            layout.open(fenetre, sur, souris, Cadre { zone, regles });
        }
    }

    /// Tiles a window that floated or comes from another screen, closest to
    /// `vers` if given.
    pub fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        vers: Option<Point>,
        zone: &Zone,
        regles: &Regles,
    ) {
        if let Some(layout) = self.layout_mut() {
            layout.receive(fenetre, sur, souris, vers, Cadre { zone, regles });
        }
    }

    pub fn close(&mut self, fenetre: Fenetre, zone: &Zone, regles: &Regles) {
        if let Some(layout) = self.layout_mut() {
            layout.close(fenetre, Cadre { zone, regles });
        }
    }

    /// Changes which window carries this tile, without moving anything: the
    /// first window of a group replaced by the next one.
    pub fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        if let Some(layout) = self.layout_mut() {
            layout.replace(ancienne, nouvelle);
        }
    }

    /// Like [`Self::replace`], in a layout put away: the new carrier may have
    /// had a tile of its own there. The two then trade places, so that no
    /// window stands twice.
    pub(crate) fn pass_place(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        let connue = self.tiles().iter().any(|(f, _)| *f == nouvelle);
        if let Some(layout) = self.layout_mut() {
            if connue {
                layout.swap(ancienne, nouvelle);
            } else {
                layout.replace(ancienne, nouvelle);
            }
        }
    }

    /// Redoes the split, after a change of zone or settings.
    pub fn redistribute(&mut self, zone: &Zone, regles: &Regles) {
        if let Some(layout) = self.layout_mut() {
            layout.redistribute(Cadre { zone, regles });
        }
    }

    /// The tiles, in layout order.
    #[must_use]
    pub fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.layout().map(Disposition::tiles).unwrap_or_default()
    }

    #[must_use]
    pub fn tile_of(&self, fenetre: Fenetre) -> Option<Rect> {
        self.tiles()
            .into_iter()
            .find_map(|(f, tuile)| (f == fenetre).then_some(tuile))
    }

    /// What a window occupies of its tile. The free plan has none: whoever
    /// calls it holds a box already, and it passes as it is.
    #[must_use]
    pub fn content(&self, regles: &Regles, fenetre: Fenetre, tuile: &Rect, zone: &Zone) -> Rect {
        self.layout().map_or(*tuile, |layout| {
            layout.content(fenetre, tuile, Cadre { zone, regles })
        })
    }

    /// The window whose tile is the closest to this point.
    #[must_use]
    pub fn closest(&self, point: Point) -> Option<Fenetre> {
        closest_tile(&self.tiles(), point)
    }

    /// Who takes the keyboard after the closing of a window that was there.
    #[must_use]
    pub fn next_focus(&self, etait: &Rect, regles: &Regles) -> Option<Fenetre> {
        self.layout()?.next_focus(etait, regles)
    }

    /// True when a single tile shows, the last one that had the keyboard.
    #[must_use]
    pub fn one_at_a_time(&self) -> bool {
        self.layout().is_some_and(Disposition::one_at_a_time)
    }

    /// True when one chose in advance on which side the next window opens.
    #[must_use]
    pub fn direction_chosen(&self) -> bool {
        self.layout().is_some_and(Disposition::direction_chosen)
    }

    /// Swaps the places of two windows.
    pub fn swap(&mut self, a: Fenetre, b: Fenetre, zone: &Zone, regles: &Regles) {
        if let Some(layout) = self.layout_mut() {
            layout.swap(a, b);
            layout.redistribute(Cadre { zone, regles });
        }
    }

    /// Moves a window in this direction. `voisine` is the one on this side.
    pub fn move_window(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        voisine: Option<Fenetre>,
        zone: &Zone,
        regles: &Regles,
    ) {
        if let Some(layout) = self.layout_mut() {
            layout.move_window(fenetre, sens, voisine, Cadre { zone, regles });
        }
    }

    /// Grows a window by `dx` and `dy` pixels, pulling this corner.
    pub fn resize(
        &mut self,
        fenetre: Fenetre,
        delta: (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &Regles,
    ) {
        if let Some(layout) = self.layout_mut() {
            layout.resize(fenetre, delta, coin, Cadre { zone, regles });
        }
    }

    /// A window took the keyboard, and why: the scrolling tape follows the
    /// focus according to the reason.
    pub fn focus(&mut self, fenetre: Option<Fenetre>, raison: RaisonFocus, zone: &Zone) {
        if let Some(layout) = self.layout_mut() {
            layout.focus(fenetre, raison, zone);
        }
    }

    /// A `hl.dsp.layout` message. Returns the window to focus, if it changes.
    pub fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        message: &str,
        zone: &Zone,
        regles: &Regles,
    ) -> Result<Option<Fenetre>, Refus> {
        let mots: Vec<&str> = message.split_whitespace().collect();
        let (mot, arguments) = mots.split_first().ok_or(Refus::Argument("message vide"))?;
        // The messages of the layouts speak of tiles and columns: there are
        // none on the free plan.
        let layout = self
            .layout_mut()
            .ok_or(Refus::Etat("pas de tuile en plan libre"))?;
        layout.handle_message(active, mot, arguments, Cadre { zone, regles })
    }
}

/// Why a window took the keyboard: the focus reasons of Hyprland, in three
/// classes that matter to the scrolling tape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaisonFocus {
    /// The window is new, or replaces one that closed, or the tiling itself
    /// chose it: the tape comes, whatever `follow_focus` says.
    Forte,
    /// A dispatch or a keybind moved the keyboard: the tape comes if
    /// `scrolling:follow_focus` allows it.
    Dispatch,
    /// The mouse hovered, or a state changed: the tape comes if the window
    /// is visible enough.
    Douce,
}

/// At equal distance, the first wins.
fn closest_tile(tuiles: &[(Fenetre, Rect)], point: Point) -> Option<Fenetre> {
    let mut choix: Option<(Fenetre, f64)> = None;
    for (fenetre, tuile) in tuiles {
        let distance = tuile.distance_sq(point);
        if choix.is_none_or(|(_, d)| distance < d) {
            choix = Some((*fenetre, distance));
        }
    }
    choix.map(|(fenetre, _)| fenetre)
}
