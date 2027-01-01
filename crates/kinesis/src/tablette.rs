//! The tablet (ENT-3): the seat's global is Smithay's
//! (`zwp_tablet_manager_v2`, the tablet-v2 family). No tablet hardware is
//! read at the bench yet (ENT-1 does not read the tablets of evdev), so
//! the path of proof runs through a virtual device: `Demande::Tablette`
//! walks a pen over the view, and the clients see what a real tablet
//! would send — `tablet_added`, `tool_added`, `proximity_in`, `motion`,
//! `pressure`, `down`, `up`, `proximity_out`.
//!
//! The honest gap: the pads. Smithay serves no tablet pad, and the bench
//! has no hardware; a client asking for pads receives none.

use smithay::backend::input::{
    InputTime, TabletToolCapabilities, TabletToolDescriptor, TabletToolType,
};
use smithay::input::tablet::tool::TabletToolHandle;
use smithay::input::tablet::tool::{
    AxisFrame, DownEvent, MotionEvent, ProximityInEvent, ProximityOutEvent, UpEvent,
};
use smithay::input::tablet::{TabletDescriptor, TabletSeatTrait};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::etat::Kinesis;

/// The virtual tablet of the bench: one device, one pen.
#[derive(Default)]
pub struct Tablette {
    /// The tablet, once known by the seat.
    posee: bool,
    /// The handle of the pen, once added to the seat.
    poignee: Option<TabletToolHandle<Kinesis>>,
    /// True while the pen hovers over the tablet.
    proche: bool,
}

impl Tablette {
    /// The description of the virtual tablet: a plain pad, named after its
    /// business.
    fn machine() -> TabletDescriptor {
        TabletDescriptor {
            name: "kinesis-tablette-essai".into(),
            usb_id: None,
            syspath: None,
        }
    }

    /// The description of its pen, with pressure and tilt, the way a
    /// Wacom pen tells them.
    fn stylo() -> TabletToolDescriptor {
        TabletToolDescriptor {
            tool_type: TabletToolType::Pen,
            hardware_serial: 0x004B_494E,
            hardware_id_wacom: 0,
            capabilities: TabletToolCapabilities::PRESSURE | TabletToolCapabilities::TILT,
        }
    }
}

impl Kinesis {
    /// The pen of the bench tablet comes to this point of the view. The
    /// first call adds the tablet and the pen to the seat: the bound
    /// clients see `tablet_added` and `tool_added`. Then the pen enters
    /// proximity (or glides, already in it), and `appuyer` puts the tip
    /// down and back up at the point.
    pub fn tablette_vers(&mut self, x: f64, y: f64, appuyer: bool) {
        let tablette = self.siege.clone().tablet_seat();
        if !self.tablette.posee {
            let affichage = self.affichage.clone();
            tablette.add_wp_tablet(&affichage, &Tablette::machine());
            self.tablette.posee = true;
        }
        let poignee = match self.tablette.poignee.clone() {
            Some(poignee) => poignee,
            None => {
                let affichage = self.affichage.clone();
                let poignee = tablette.add_wp_tool(self, &affichage, &Tablette::stylo());
                self.tablette.poignee = Some(poignee.clone());
                poignee
            }
        };
        // What the tool touches: the surface under the point, and where it
        // stands on the view — the same aim the pointer reads.
        let global = Point::<f64, Logical>::from((x, y)) + self.mouse_view();
        let focus = match self.pick_at(global) {
            Some(
                crate::fenetres::Viser::Couche(surface, loc)
                | crate::fenetres::Viser::Menu(surface, loc),
            ) => Some((surface, loc)),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => dessous.surface,
            Some(crate::fenetres::Viser::Carte) | None => None,
        };
        let temps = InputTime::now();
        let location = Point::<f64, Logical>::from((x, y));
        if !self.tablette.proche {
            let tablette_connue = tablette
                .get_tablet(&Tablette::machine())
                .expect("la tablette vient d'être posée");
            poignee.proximity_in(
                self,
                focus,
                tablette_connue,
                &ProximityInEvent {
                    location,
                    axis: None,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                },
            );
            self.tablette.proche = true;
        } else {
            poignee.motion(
                self,
                focus,
                &MotionEvent {
                    location,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                },
            );
        }
        if appuyer {
            poignee.axis(self, AxisFrame::new().pressure(0.5));
            poignee.down(
                self,
                &DownEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                },
            );
            poignee.up(
                self,
                &UpEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                },
            );
        }
        poignee.frame(self, temps);
    }

    /// The pen leaves the tablet: `proximity_out` to the clients, and the
    /// next `tablette_vers` enters again.
    pub fn tablette_sort(&mut self) {
        let Some(poignee) = self.tablette.poignee.clone() else {
            return;
        };
        if !self.tablette.proche {
            return;
        }
        poignee.proximity_out(
            self,
            &ProximityOutEvent {
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
        self.tablette.proche = false;
    }
}
