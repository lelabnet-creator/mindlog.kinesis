//! What the pointer rests on. A surface, and the X11 window behind it when
//! there is one: the pointer speaks to both the same way, a drag does not
//! (QUO-6) — X11 wants XDND, not the offers of Wayland.

use std::borrow::Cow;
use std::sync::Arc;

use smithay::backend::input::InputTime;
use smithay::input::Seat;
use smithay::input::dnd::{DndFocus, OfferData, Source};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, MotionEvent, PointerTarget, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, Serial};
use smithay::wayland::seat::WaylandFocus;
use smithay::xwayland::X11Surface;

use crate::etat::Kinesis;
use crate::glisse::Patiente;

#[derive(Debug, Clone)]
pub struct Pointe {
    pub surface: WlSurface,
    x11: Option<X11Surface>,
}

/// The offer a drag makes to what it is over.
type Offre<F, S> = <F as DndFocus<Kinesis>>::OfferData<S>;

pub enum Offres<S: Source> {
    /// Seen through what makes an X11 drag wait for its place (QUO-22).
    Wayland(Offre<WlSurface, Patiente<S>>),
    X11(Offre<X11Surface, S>),
}

impl Kinesis {
    /// What the pointer meets there, with its X11 window.
    pub fn pointed_at<P>(&self, dessous: Option<(WlSurface, P)>) -> Option<(Pointe, P)> {
        dessous.map(|(surface, place)| {
            let suivie = self.by_surface(&surface);
            let x11 = suivie.and_then(|suivie| suivie.fenetre.x11_surface().cloned());
            (Pointe { surface, x11 }, place)
        })
    }
}

/// What Smithay hands over itself is a menu: a surface of Wayland.
impl From<WlSurface> for Pointe {
    fn from(surface: WlSurface) -> Self {
        Self { surface, x11: None }
    }
}

impl PartialEq for Pointe {
    fn eq(&self, autre: &Self) -> bool {
        self.surface == autre.surface
    }
}

impl IsAlive for Pointe {
    fn alive(&self) -> bool {
        self.surface.alive()
    }
}

impl WaylandFocus for Pointe {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        Some(Cow::Borrowed(&self.surface))
    }
}

impl PointerTarget<Kinesis> for Pointe {
    fn enter(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis, evenement: &MotionEvent) {
        PointerTarget::enter(&self.surface, siege, kinesis, evenement);
    }

    fn motion(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis, evenement: &MotionEvent) {
        PointerTarget::motion(&self.surface, siege, kinesis, evenement);
    }

    fn relative_motion(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &RelativeMotionEvent,
    ) {
        PointerTarget::relative_motion(&self.surface, siege, kinesis, evenement);
    }

    fn button(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis, evenement: &ButtonEvent) {
        PointerTarget::button(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_swipe_begin(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GestureSwipeBeginEvent,
    ) {
        PointerTarget::gesture_swipe_begin(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_swipe_update(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GestureSwipeUpdateEvent,
    ) {
        PointerTarget::gesture_swipe_update(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_swipe_end(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GestureSwipeEndEvent,
    ) {
        PointerTarget::gesture_swipe_end(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_pinch_begin(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GesturePinchBeginEvent,
    ) {
        PointerTarget::gesture_pinch_begin(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_pinch_update(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GesturePinchUpdateEvent,
    ) {
        PointerTarget::gesture_pinch_update(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_pinch_end(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GesturePinchEndEvent,
    ) {
        PointerTarget::gesture_pinch_end(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_hold_begin(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GestureHoldBeginEvent,
    ) {
        PointerTarget::gesture_hold_begin(&self.surface, siege, kinesis, evenement);
    }

    fn gesture_hold_end(
        &self,
        siege: &Seat<Kinesis>,
        kinesis: &mut Kinesis,
        evenement: &GestureHoldEndEvent,
    ) {
        PointerTarget::gesture_hold_end(&self.surface, siege, kinesis, evenement);
    }

    fn axis(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis, trame: AxisFrame) {
        PointerTarget::axis(&self.surface, siege, kinesis, trame);
    }

    fn frame(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis) {
        PointerTarget::frame(&self.surface, siege, kinesis);
    }

    fn leave(&self, siege: &Seat<Kinesis>, kinesis: &mut Kinesis, serie: Serial, temps: InputTime) {
        PointerTarget::leave(&self.surface, siege, kinesis, serie, temps);
    }
}

impl<S: Source> OfferData for Offres<S> {
    fn disable(&self) {
        match self {
            Self::Wayland(offre) => offre.disable(),
            Self::X11(offre) => offre.disable(),
        }
    }

    fn drop(&self) {
        match self {
            Self::Wayland(offre) => offre.drop(),
            Self::X11(offre) => offre.drop(),
        }
    }

    fn validated(&self) -> bool {
        match self {
            Self::Wayland(offre) => offre.validated(),
            Self::X11(offre) => offre.validated(),
        }
    }
}

impl<S: Source> Offres<S> {
    fn wayland(&mut self) -> Option<&mut Offre<WlSurface, Patiente<S>>> {
        match self {
            Self::Wayland(offre) => Some(offre),
            Self::X11(_) => None,
        }
    }

    fn x11(&mut self) -> Option<&mut Offre<X11Surface, S>> {
        match self {
            Self::X11(offre) => Some(offre),
            Self::Wayland(_) => None,
        }
    }
}

impl DndFocus<Kinesis> for Pointe {
    type OfferData<S: Source> = Offres<S>;

    fn enter<S: Source>(
        &self,
        kinesis: &mut Kinesis,
        affichage: &DisplayHandle,
        source: Arc<S>,
        siege: &Seat<Kinesis>,
        place: Point<f64, Logical>,
        serie: &Serial,
    ) -> Option<Offres<S>> {
        match &self.x11 {
            Some(x11) => DndFocus::enter(x11, kinesis, affichage, source, siege, place, serie)
                .map(Offres::X11),
            None => {
                let surface = &self.surface;
                let xwm = kinesis.x11.as_ref().map(|x11| x11.wm.id());
                let source = Arc::new(Patiente::new(source, xwm));
                DndFocus::enter(surface, kinesis, affichage, source, siege, place, serie)
                    .map(Offres::Wayland)
            }
        }
    }

    fn motion<S: Source>(
        &self,
        kinesis: &mut Kinesis,
        offre: Option<&mut Offres<S>>,
        siege: &Seat<Kinesis>,
        place: Point<f64, Logical>,
        temps: InputTime,
    ) {
        match &self.x11 {
            Some(x11) => {
                let offre = offre.and_then(Offres::x11);
                DndFocus::motion(x11, kinesis, offre, siege, place, temps);
            }
            None => {
                let offre = offre.and_then(Offres::wayland);
                DndFocus::motion(&self.surface, kinesis, offre, siege, place, temps);
            }
        }
    }

    fn leave<S: Source>(
        &self,
        kinesis: &mut Kinesis,
        offre: Option<&mut Offres<S>>,
        siege: &Seat<Kinesis>,
    ) {
        match &self.x11 {
            Some(x11) => DndFocus::leave(x11, kinesis, offre.and_then(Offres::x11), siege),
            None => {
                let offre = offre.and_then(Offres::wayland);
                DndFocus::leave(&self.surface, kinesis, offre, siege);
            }
        }
    }

    fn drop<S: Source>(
        &self,
        kinesis: &mut Kinesis,
        offre: Option<&mut Offres<S>>,
        siege: &Seat<Kinesis>,
    ) {
        match &self.x11 {
            Some(x11) => DndFocus::drop(x11, kinesis, offre.and_then(Offres::x11), siege),
            None => {
                let offre = offre.and_then(Offres::wayland);
                DndFocus::drop(&self.surface, kinesis, offre, siege);
            }
        }
    }
}
