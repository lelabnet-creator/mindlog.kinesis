//! What a tiled layout answers, whatever its way of sharing the screen.
//!
//! [`Tuiles`](super::Tuiles) speaks to every layout through this trait. A new
//! one is a file of its own, a variant there, and a name in
//! [`Rangement`](super::Rangement): nothing else knows how it shares.

use std::sync::Arc;

use super::{Coin, Minimums, RaisonFocus, Refus, Regles, Zone, closest_tile};
use crate::{Fenetre, Point, Rect, Sens};

/// What a layout works with: the room it has, and the settings of the day.
#[derive(Clone, Copy)]
pub struct Cadre<'a> {
    pub zone: &'a Zone,
    pub regles: &'a Regles,
}

/// A way to share the usable area between the windows.
///
/// It knows nothing of the keyboard, of what floats, nor of Wayland: that is
/// for [`Ecran`](crate::Ecran) and the compositor. Its state is a value one
/// clones and writes as it is: that is how a layout one leaves is kept.
pub trait Disposition {
    /// The tiles, in layout order.
    fn tiles(&self) -> Vec<(Fenetre, Rect)>;

    /// Tiles a new window, next to `sur` if it is tiled here.
    fn open(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, souris: Point, cadre: Cadre);

    /// Tiles a window that floated or comes from another screen, closest to
    /// `vers` if given.
    fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        vers: Option<Point>,
        cadre: Cadre,
    );

    /// Tiles a window that was already there under another layout, and that
    /// this one does not know. `boite` is where it showed, `sur` the one
    /// that came in before it: the mouse has no say.
    fn adopt(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, boite: Rect, cadre: Cadre);

    fn close(&mut self, fenetre: Fenetre, cadre: Cadre);

    /// Changes which window carries this tile, without moving anything.
    fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre);

    /// Redoes the split, after a change of zone or settings.
    fn redistribute(&mut self, cadre: Cadre);

    /// What each window needs at least, for the splits to come. A layout that
    /// gives everyone the whole room has nothing to do of it.
    fn constrain(&mut self, _minimums: &Arc<Minimums>) {}

    /// Swaps the places of two windows. The split is redone afterwards.
    fn swap(&mut self, a: Fenetre, b: Fenetre);

    /// Moves a window in this direction. `voisine` is the one on this side.
    fn move_window(
        &mut self,
        _fenetre: Fenetre,
        _sens: Sens,
        _voisine: Option<Fenetre>,
        _cadre: Cadre,
    ) {
    }

    /// Grows a window by `dx` and `dy` pixels, pulling this corner.
    fn resize(
        &mut self,
        _fenetre: Fenetre,
        _delta: (f64, f64),
        _coin: Option<Coin>,
        _cadre: Cadre,
    ) {
    }

    /// A window took the keyboard, and why.
    fn focus(&mut self, _fenetre: Option<Fenetre>, _raison: RaisonFocus, _zone: &Zone) {}

    /// What a window occupies of its tile: the layout decides of the gaps,
    /// and the border comes after.
    fn content(&self, _fenetre: Fenetre, tuile: &Rect, cadre: Cadre) -> Rect {
        cadre.regles.content(tuile, cadre.zone)
    }

    /// Who takes the keyboard after the closing of a window that was there.
    fn next_focus(&self, etait: &Rect, _regles: &Regles) -> Option<Fenetre> {
        closest_tile(&self.tiles(), etait.center())
    }

    /// True when a single tile shows, the last one that had the keyboard.
    fn one_at_a_time(&self) -> bool {
        false
    }

    /// True when one chose in advance on which side the next window opens.
    fn direction_chosen(&self) -> bool {
        false
    }

    /// A `hl.dsp.layout` message. Returns the window to focus, if it changes.
    fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus>;
}
