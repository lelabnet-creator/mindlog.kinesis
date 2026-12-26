//! Tiling: `dwindle`, `master` and `scrolling`, with Hyprland's rules.
//!
//! They share the usable area between the windows. Tiles touch: gaps and
//! borders are removed afterwards, by [`Tuiles::content`].

mod dwindle;
mod maitre;
mod scrolling;

use std::fmt;

pub use dwindle::{Cote, Dwindle, ReglesDwindle};
pub use maitre::{Maitre, Orientation, ReglesMaitre, StatutNouvelle, VoisinageNouvelle};
pub use scrolling::{Ajustement, Defilant, ReglesDefilant, SensBande};

use crate::{Fenetre, Marges, Point, Rect, Sens};

/// Which layout a screen uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rangement {
    #[default]
    Dwindle,
    Maitre,
    Defilant,
}

/// The tiling settings, with Hyprland's defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Regles {
    pub rangement: Rangement,
    pub bordure: f64,
    /// Between two tiles, and between the tiles and the edge of the screen.
    pub entre: Marges,
    pub autour: Marges,
    pub dwindle: ReglesDwindle,
    pub maitre: ReglesMaitre,
    pub defilant: ReglesDefilant,
}

impl Default for Regles {
    fn default() -> Self {
        Self {
            rangement: Rangement::default(),
            bordure: 1.0,
            entre: 5.0.into(),
            autour: 20.0.into(),
            dwindle: ReglesDwindle::default(),
            maitre: ReglesMaitre::default(),
            defilant: ReglesDefilant::default(),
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
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Zone {
    /// The whole screen.
    pub ecran: Rect,
    /// Without what the bars reserve.
    pub libre: Rect,
    /// Without, in addition, the gap around the tiles.
    pub utile: Rect,
}

impl Zone {
    #[must_use]
    pub fn new(ecran: Rect, reserve: Marges, regles: &Regles) -> Self {
        let libre = ecran.inset(reserve);
        Self {
            ecran,
            libre,
            utile: libre.inset(regles.autour),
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
#[derive(Debug, Clone)]
pub enum Tuiles {
    Dwindle(Dwindle),
    Maitre(Maitre),
    Defilant(Defilant),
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
        }
    }

    #[must_use]
    pub fn layout_kind(&self) -> Rangement {
        match self {
            Self::Dwindle(_) => Rangement::Dwindle,
            Self::Maitre(_) => Rangement::Maitre,
            Self::Defilant(_) => Rangement::Defilant,
        }
    }

    /// Changes layout without losing a window.
    pub fn rearrange(&mut self, zone: &Zone, regles: &Regles) {
        if self.layout_kind() != regles.rangement {
            let fenetres: Vec<_> = self.tiles().into_iter().map(|(f, _)| f).collect();
            *self = Self::new(regles.rangement);
            let mut precedente = None;
            for fenetre in fenetres {
                self.open(fenetre, precedente, zone.utile.center(), zone, regles);
                precedente = Some(fenetre);
            }
        }
        self.redistribute(zone, regles);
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
        match self {
            Self::Dwindle(d) => d.open(fenetre, sur, souris, zone, &regles.dwindle),
            Self::Maitre(m) => m.open(fenetre, sur, true, zone, &regles.maitre),
            Self::Defilant(d) => d.open(
                fenetre,
                sur,
                souris,
                zone,
                &regles.defilant,
                (regles.entre, regles.bordure),
            ),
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
        match self {
            Self::Dwindle(d) => match vers {
                Some(point) => d.open_toward(fenetre, point, zone, &regles.dwindle),
                None => d.open(fenetre, sur, souris, zone, &regles.dwindle),
            },
            Self::Maitre(m) => m.open(fenetre, sur, false, zone, &regles.maitre),
            Self::Defilant(d) => d.receive(
                fenetre,
                sur,
                souris,
                vers,
                zone,
                (&regles.defilant, (regles.entre, regles.bordure)),
            ),
        }
    }

    pub fn close(&mut self, fenetre: Fenetre, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.close(fenetre, zone, &regles.dwindle),
            Self::Maitre(m) => m.close(fenetre, zone, &regles.maitre),
            Self::Defilant(d) => d.close(fenetre, zone, &regles.defilant),
        }
    }

    /// Changes which window carries this tile, without moving anything: the
    /// first window of a group replaced by the next one.
    pub fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        match self {
            Self::Dwindle(d) => d.replace(ancienne, nouvelle),
            Self::Maitre(m) => m.replace(ancienne, nouvelle),
            Self::Defilant(d) => d.replace(ancienne, nouvelle),
        }
    }

    /// Redoes the split, after a change of zone or settings.
    pub fn redistribute(&mut self, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.redistribute(zone, &regles.dwindle),
            Self::Maitre(m) => m.redistribute(zone, &regles.maitre),
            Self::Defilant(d) => d.redistribute(zone, &regles.defilant),
        }
    }

    /// The tiles, in layout order.
    #[must_use]
    pub fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        match self {
            Self::Dwindle(d) => d.tiles(),
            Self::Maitre(m) => m.tiles(),
            Self::Defilant(d) => d.tiles(),
        }
    }

    #[must_use]
    pub fn tile_of(&self, fenetre: Fenetre) -> Option<Rect> {
        self.tiles()
            .into_iter()
            .find_map(|(f, tuile)| (f == fenetre).then_some(tuile))
    }

    /// What a window occupies of its tile: the layout decides of the gaps,
    /// and the border comes after. For the tape, the gap stays on both sides
    /// of the primary axis, whatever the position of the column.
    #[must_use]
    pub fn content(&self, regles: &Regles, fenetre: Fenetre, tuile: &Rect, zone: &Zone) -> Rect {
        match self {
            Self::Defilant(d) => d.content(regles.entre, regles.bordure, fenetre, tuile),
            _ => regles.content(tuile, zone),
        }
    }

    /// The window whose tile is the closest to this point.
    #[must_use]
    pub fn closest(&self, point: Point) -> Option<Fenetre> {
        closest_tile(&self.tiles(), point)
    }

    /// Who takes the keyboard after the closing of a window that was there.
    #[must_use]
    pub fn next_focus(&self, etait: &Rect, regles: &Regles) -> Option<Fenetre> {
        match self {
            Self::Maitre(m) if regles.maitre.activer_maitre => m.master(),
            _ => self.closest(etait.center()),
        }
    }

    /// Swaps the places of two windows.
    pub fn swap(&mut self, a: Fenetre, b: Fenetre, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.swap(a, b),
            Self::Maitre(m) => m.swap(a, b),
            Self::Defilant(d) => d.swap(a, b),
        }
        self.redistribute(zone, regles);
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
        match self {
            Self::Dwindle(d) => d.move_window(fenetre, sens, zone, &regles.dwindle),
            Self::Maitre(_) => {
                if let Some(voisine) = voisine {
                    self.swap(fenetre, voisine, zone, regles);
                }
            }
            Self::Defilant(d) => d.move_window(fenetre, sens, voisine, zone, &regles.defilant),
        }
    }

    /// Grows a window by `dx` and `dy` pixels, pulling this corner.
    pub fn resize(
        &mut self,
        fenetre: Fenetre,
        (dx, dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &Regles,
    ) {
        match self {
            Self::Dwindle(d) => d.resize(fenetre, (dx, dy), coin, zone, &regles.dwindle),
            Self::Maitre(m) => m.resize(fenetre, (dx, dy), coin, zone, &regles.maitre),
            Self::Defilant(d) => d.resize(fenetre, (dx, dy), coin, zone, &regles.defilant),
        }
    }

    /// A window took the keyboard, and why: the scrolling tape follows the
    /// focus according to the reason.
    pub fn focus(&mut self, fenetre: Option<Fenetre>, raison: RaisonFocus, zone: &Zone) {
        if let Self::Defilant(d) = self {
            d.focus(fenetre, raison, zone);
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
        match self {
            Self::Dwindle(d) => d
                .handle_message(active, mot, arguments, zone, &regles.dwindle)
                .map(|()| None),
            Self::Maitre(m) => m.handle_message(active, mot, arguments, zone, &regles.maitre),
            Self::Defilant(d) => d.handle_message(active, mot, arguments, zone, &regles.defilant),
        }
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
