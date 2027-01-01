//! The touchscreen: each finger goes to the surface it lands on, through
//! `wl_touch`, and stays on it until it leaves.
//!
//! The mouse does not move: a finger on one screen leaves the pointer of
//! another in place. What only the mouse knows how to do — the title band of
//! a window, the plane stepped back, a menu closed by a press outside it —
//! is played with the mouse, by the first finger.

use std::collections::{BTreeMap, BTreeSet};

use evdev::{AbsoluteAxisCode, Device};
use smithay::backend::input::{ButtonState, InputTime, TouchSlot};
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::entrees::BOUTON_GAUCHE;
use crate::etat::Kinesis;
use crate::fenetres::Viser;
use crate::peripheriques::Espece;
use crate::sortie::parse_transform;

/// What Hyprland says when the screen of the fingers is ours to find.
const AUTO: &str = "[[Auto]]";
/// The connectors of the panels built in a laptop or a tablet.
const INTEGRES: [&str; 3] = ["eDP", "DSI", "LVDS"];

/// Where a finger is on its panel, from 0 to 1 along each axis.
pub type Part = (f64, f64);

/// What a finger does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Doigt {
    Pose(Part),
    Bouge(Part),
    Leve,
}

/// Who hears a finger.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tenu {
    /// A client, that last heard the finger there on the plane.
    Client(Point<f64, Logical>),
    /// Kinesis itself, as if it were the left button of the mouse.
    Souris,
}

#[derive(Default)]
pub struct Tactile {
    doigts: BTreeMap<u32, Tenu>,
    /// The corner of the view when the first finger landed: a view that
    /// moves under a finger at rest is no move of the finger.
    origine: Point<f64, Logical>,
    /// A test touches the screen: it has no device.
    pub essai: bool,
}

impl Tactile {
    /// True while this finger is on the panel, and heard.
    pub fn holds(&self, doigt: u32) -> bool {
        self.doigts.contains_key(&doigt)
    }
}

/// The panel, as the kernel tells it: what changed since the last frame.
pub struct Dalle {
    /// The last place of each finger. The kernel keeps silent on what does
    /// not change: a finger that lands says only what moved since the last.
    places: BTreeMap<u32, [i32; 2]>,
    /// Where a finger the kernel has not placed yet is.
    depart: [i32; 2],
    bornes: [(i32, i32); 2],
    slot: u32,
    poses: BTreeMap<u32, i32>,
    neufs: BTreeSet<u32>,
    bouges: BTreeSet<u32>,
    leves: BTreeSet<u32>,
    /// Without slots, the one finger speaks through the plain axes.
    a_slots: bool,
}

impl Dalle {
    pub fn new(appareil: &Device) -> std::io::Result<Dalle> {
        let mut dalle = Dalle {
            places: BTreeMap::new(),
            depart: [0; 2],
            bornes: [(0, 1); 2],
            slot: 0,
            poses: BTreeMap::new(),
            neufs: BTreeSet::new(),
            bouges: BTreeSet::new(),
            leves: BTreeSet::new(),
            a_slots: false,
        };
        // The axes come in order: those of the fingers have the last word.
        for (axe, dit) in appareil.get_absinfo()? {
            let rang = match axe {
                AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_MT_POSITION_X => 0,
                AbsoluteAxisCode::ABS_Y | AbsoluteAxisCode::ABS_MT_POSITION_Y => 1,
                AbsoluteAxisCode::ABS_MT_SLOT => {
                    dalle.a_slots = true;
                    dalle.slot = u32::try_from(dit.value()).unwrap_or(0);
                    continue;
                }
                _ => continue,
            };
            dalle.bornes[rang] = (dit.minimum(), dit.maximum());
            if matches!(axe, AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_Y) {
                dalle.depart[rang] = dit.value();
            }
        }
        Ok(dalle)
    }

    pub fn absolute(&mut self, axe: AbsoluteAxisCode, valeur: i32) {
        match axe {
            AbsoluteAxisCode::ABS_MT_SLOT => self.slot = u32::try_from(valeur).unwrap_or(0),
            AbsoluteAxisCode::ABS_MT_TRACKING_ID => self.track(self.slot, valeur),
            AbsoluteAxisCode::ABS_MT_POSITION_X => self.place(self.slot, 0, valeur),
            AbsoluteAxisCode::ABS_MT_POSITION_Y => self.place(self.slot, 1, valeur),
            AbsoluteAxisCode::ABS_X if !self.a_slots => self.place(0, 0, valeur),
            AbsoluteAxisCode::ABS_Y if !self.a_slots => self.place(0, 1, valeur),
            _ => {}
        }
    }

    /// The panel is touched, or free: all a panel without slots says.
    pub fn touched(&mut self, touche: bool) {
        if !self.a_slots {
            self.track(0, if touche { 0 } else { -1 });
        }
    }

    /// The finger of this slot has this number now; below zero, it left.
    fn track(&mut self, slot: u32, numero: i32) {
        let avant = self.poses.remove(&slot);
        if numero >= 0 {
            self.poses.insert(slot, numero);
        }
        if avant == Some(numero) {
            return;
        }
        // Landed and gone within one frame: nobody heard of it.
        if avant.is_some() && !self.neufs.remove(&slot) {
            self.leves.insert(slot);
        }
        if numero >= 0 {
            self.neufs.insert(slot);
        }
    }

    fn place(&mut self, slot: u32, rang: usize, valeur: i32) {
        self.places.entry(slot).or_insert(self.depart)[rang] = valeur;
        self.bouges.insert(slot);
    }

    fn part(&self, slot: u32) -> Part {
        let place = self.places.get(&slot).unwrap_or(&self.depart);
        let part = |rang: usize| {
            let (debut, fin) = self.bornes[rang];
            let etendue = f64::from(fin.saturating_sub(debut).max(1));
            (f64::from(place[rang].saturating_sub(debut)) / etendue).clamp(0.0, 1.0)
        };
        (part(0), part(1))
    }

    /// What the fingers did in the frame that ends: those that leave first,
    /// a slot may serve the next one at once.
    pub fn frame(&mut self) -> Vec<(u32, Doigt)> {
        let (neufs, leves) = (
            std::mem::take(&mut self.neufs),
            std::mem::take(&mut self.leves),
        );
        let bouges = std::mem::take(&mut self.bouges);
        let bouges = bouges
            .iter()
            .filter(|slot| self.poses.contains_key(slot) && !neufs.contains(slot));
        let leves = leves.iter().map(|slot| (*slot, Doigt::Leve));
        let poses = neufs.iter().map(|s| (*s, Doigt::Pose(self.part(*s))));
        let bouges = bouges.map(|s| (*s, Doigt::Bouge(self.part(*s))));
        leves.chain(poses).chain(bouges).collect()
    }
}

impl Kinesis {
    /// The seat has a touchscreen as long as one is plugged, and wanted.
    pub fn serve_touch(&mut self) {
        let branche = self
            .peripheriques
            .iter()
            .any(|p| p.espece == Espece::Tactile);
        let voulu = self.tactile.essai || (branche && self.configuration.reglages.tactile.actif);
        if voulu == self.siege.get_touch().is_some() {
            return;
        }
        if voulu {
            self.siege.add_touch();
        } else {
            self.cancel_touch();
            self.siege.remove_touch();
        }
    }

    /// The fingers of a frame, together.
    pub fn fingers(&mut self, doigts: Vec<(u32, Doigt)>) {
        let Some(tactile) = self.siege.get_touch() else {
            return;
        };
        if doigts.is_empty() {
            return;
        }
        self.note_activity();
        let temps = InputTime::now();
        for (numero, doigt) in doigts {
            match doigt {
                Doigt::Pose(part) => self.finger_down(numero, part, temps),
                Doigt::Bouge(part) => self.finger_motion(numero, part, temps),
                Doigt::Leve => self.finger_up(numero, temps),
            }
        }
        tactile.frame(self);
    }

    /// The fingers on the panel are no longer heard: the screen locks, or
    /// the panel is gone.
    pub fn cancel_touch(&mut self) {
        let doigts = std::mem::take(&mut self.tactile.doigts);
        let Some(tactile) = self.siege.get_touch() else {
            return;
        };
        let temps = InputTime::now();
        let mut entendus = false;
        for (numero, tenu) in doigts {
            match tenu {
                Tenu::Souris => self.button(BOUTON_GAUCHE, ButtonState::Released, temps),
                Tenu::Client(location) => {
                    // Smithay cancels only what the clients have not been
                    // told: a finger at rest says its place once more.
                    let evenement = MotionEvent {
                        slot: TouchSlot::from(Some(numero)),
                        location,
                        time: temps,
                    };
                    tactile.motion(self, None, &evenement);
                    entendus = true;
                }
            }
        }
        if entendus {
            tactile.cancel(self);
        }
    }

    /// The screen under the panel, and the place of the finger on it.
    fn touched_place(&self, (x, y): Part) -> Option<(usize, Point<f64, Logical>)> {
        let reglages = &self.configuration.reglages.tactile;
        let mut allumees = self.sorties.iter().enumerate().filter(|(_, s)| !s.miroir);
        let (rang, sortie) = if reglages.sortie.is_empty() || reglages.sortie == AUTO {
            let integree = |nom: String| INTEGRES.iter().any(|debut| nom.starts_with(debut));
            let premiere = allumees.clone().next();
            allumees.find(|(_, s)| integree(s.nom())).or(premiere)?
        } else {
            // The panel of a screen that is off touches no other.
            allumees.find(|(_, s)| s.nom() == reglages.sortie)?
        };
        // The panel turns with its screen, unless the settings turn it.
        let tour = match reglages.rotation {
            0 => sortie.transform(),
            tour => parse_transform(tour),
        };
        let vue = sortie.vue().to_f64();
        let dalle = tour.invert().transform_size(vue);
        let point = Point::from((x * dalle.w, y * dalle.h));
        let point = tour.transform_point_in(point, &dalle);
        // The last pixel is on the screen, its edge is not.
        let dedans = |valeur: f64, bout: f64| valeur.clamp(0.0, (bout - 1.0).max(0.0));
        let point = (dedans(point.x, vue.w), dedans(point.y, vue.h));
        Some((rang, point.into()))
    }

    /// Asks this as if the mouse were on this output: what stands under a
    /// point is told for the output of the mouse.
    fn on_output<T>(&mut self, rang: usize, quoi: impl FnOnce(&Self) -> T) -> T {
        let avant = std::mem::replace(&mut self.souris_sur, self.sorties[rang].rang);
        let dit = quoi(self);
        self.souris_sur = avant;
        dit
    }

    /// What is under this point of the screen, and where it is on the plane.
    fn touch_aim(
        &mut self,
        rang: usize,
        sur_ecran: Point<f64, Logical>,
    ) -> (Option<Viser>, Point<f64, Logical>) {
        self.on_output(rang, |kinesis| {
            let sur_vue = kinesis.vue_sous(sur_ecran);
            let point = sur_vue + kinesis.mouse_view();
            let vise = if kinesis.verrouille {
                // While locked, the fingers touch the lock and nothing else.
                let dessous = kinesis.lock_beneath(sur_vue);
                dessous.map(|(surface, loc)| Viser::Couche(surface, loc))
            } else {
                kinesis.pick_at(point)
            };
            (vise, point)
        })
    }

    fn finger_down(&mut self, numero: u32, part: Part, temps: InputTime) {
        // The capture took the inputs (ENT-3).
        if self.inputs_captured() {
            return;
        }
        let Some((rang, sur_ecran)) = self.touched_place(part) else {
            return;
        };
        let (vise, point) = self.touch_aim(rang, sur_ecran);
        if self.tactile.doigts.is_empty() {
            self.tactile.origine = self.view_of(rang);
            if !self.verrouille {
                if self.mouse_must_play(rang, vise.as_ref()) {
                    self.tactile.doigts.insert(numero, Tenu::Souris);
                    self.pointer_to(rang, sur_ecran, temps);
                    self.button(BOUTON_GAUCHE, ButtonState::Pressed, temps);
                    return;
                }
                if let Some(vise) = &vise {
                    self.activate_aim(vise, true);
                }
            }
        } else if self.tactile.doigts.values().any(|t| *t == Tenu::Souris) {
            // The mouse has one finger.
            return;
        }
        let Some(tactile) = self.siege.get_touch() else {
            return;
        };
        self.tactile.doigts.insert(numero, Tenu::Client(point));
        let evenement = DownEvent {
            slot: TouchSlot::from(Some(numero)),
            location: point,
            serial: SERIAL_COUNTER.next_serial(),
            time: temps,
        };
        tactile.down(self, touched_surface(vise), &evenement);
    }

    fn finger_motion(&mut self, numero: u32, part: Part, temps: InputTime) {
        let Some(tenu) = self.tactile.doigts.get(&numero).copied() else {
            return;
        };
        let Some((rang, sur_ecran)) = self.touched_place(part) else {
            return;
        };
        if tenu == Tenu::Souris {
            self.pointer_to(rang, sur_ecran, temps);
            return;
        }
        let Some(tactile) = self.siege.get_touch() else {
            return;
        };
        // Who is under it only matters to what a finger carries.
        let (vise, point) = self.touch_aim(rang, sur_ecran);
        let location = point - self.view_of(rang) + self.tactile.origine;
        self.tactile.doigts.insert(numero, Tenu::Client(location));
        let evenement = MotionEvent {
            slot: TouchSlot::from(Some(numero)),
            location,
            time: temps,
        };
        tactile.motion(self, touched_surface(vise), &evenement);
    }

    fn finger_up(&mut self, numero: u32, temps: InputTime) {
        match self.tactile.doigts.remove(&numero) {
            Some(Tenu::Souris) => self.button(BOUTON_GAUCHE, ButtonState::Released, temps),
            Some(Tenu::Client(_)) => {
                let evenement = UpEvent {
                    slot: TouchSlot::from(Some(numero)),
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                };
                if let Some(tactile) = self.siege.get_touch() {
                    tactile.up(self, &evenement);
                }
            }
            None => {}
        }
    }

    /// True when what this finger asks is a gesture of the mouse.
    fn mouse_must_play(&self, rang: usize, vise: Option<&Viser>) -> bool {
        if self.plane_factor(rang) < 1.0 {
            return true;
        }
        match vise {
            Some(Viser::Carte) => return true,
            Some(Viser::Fenetre(dessous)) if dessous.bande => return true,
            _ => {}
        }
        // An open menu holds both the keyboard and the pointer: a press on
        // another client closes it.
        let (Some(clavier), Some(pointeur)) = (self.siege.get_keyboard(), self.siege.get_pointer())
        else {
            return false;
        };
        let surface = match vise {
            Some(Viser::Couche(surface, _) | Viser::Menu(surface, _)) => Some(surface),
            Some(Viser::Fenetre(dessous)) => dessous.surface.as_ref().map(|(s, _)| s),
            Some(Viser::Carte) | None => None,
        };
        clavier.is_grabbed()
            && pointeur.is_grabbed()
            && clavier
                .current_focus()
                .is_some_and(|menu| surface.is_none_or(|s| !menu.id().same_client_as(&s.id())))
    }

    /// The mouse goes where the finger is.
    fn pointer_to(&mut self, rang: usize, sur_ecran: Point<f64, Logical>, temps: InputTime) {
        let place = self.sorties[rang].place().to_f64();
        self.send_pointer(place + sur_ecran, temps);
    }
}

/// The surface a finger touches, and where it starts on the plane.
fn touched_surface(vise: Option<Viser>) -> Option<(WlSurface, Point<f64, Logical>)> {
    match vise? {
        Viser::Couche(surface, loc) | Viser::Menu(surface, loc) => Some((surface, loc)),
        Viser::Fenetre(dessous) => dessous.surface,
        Viser::Carte => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dalle() -> Dalle {
        Dalle {
            places: BTreeMap::new(),
            depart: [0; 2],
            bornes: [(0, 1000), (0, 500)],
            slot: 0,
            poses: BTreeMap::new(),
            neufs: BTreeSet::new(),
            bouges: BTreeSet::new(),
            leves: BTreeSet::new(),
            a_slots: true,
        }
    }

    #[test]
    fn a_finger_lands_moves_and_leaves() {
        let mut dalle = dalle();
        dalle.absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 7);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 500);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 125);
        assert_eq!(dalle.frame(), [(0, Doigt::Pose((0.5, 0.25)))]);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 1000);
        assert_eq!(dalle.frame(), [(0, Doigt::Bouge((1.0, 0.25)))]);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, -1);
        assert_eq!(dalle.frame(), [(0, Doigt::Leve)]);
        assert_eq!(dalle.frame(), []);
    }

    /// The kernel only says what changed: the next finger lands as high as
    /// the last one. And a slot may change finger without being free.
    #[test]
    fn a_slot_serves_again() {
        let mut dalle = dalle();
        dalle.absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 7);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 250);
        dalle.frame();
        dalle.absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 8);
        dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 100);
        let pose = (0, Doigt::Pose((0.1, 0.5)));
        assert_eq!(dalle.frame(), [(0, Doigt::Leve), pose]);
    }

    #[test]
    fn two_fingers_speak_in_one_frame() {
        let mut dalle = dalle();
        for (slot, x) in [(0, 100), (1, 900)] {
            dalle.absolute(AbsoluteAxisCode::ABS_MT_SLOT, slot);
            dalle.absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, slot);
            dalle.absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, x);
        }
        assert_eq!(
            dalle.frame(),
            [(0, Doigt::Pose((0.1, 0.0))), (1, Doigt::Pose((0.9, 0.0)))]
        );
    }

    #[test]
    fn a_panel_without_slots_has_one_finger() {
        let mut dalle = dalle();
        dalle.a_slots = false;
        dalle.absolute(AbsoluteAxisCode::ABS_X, 500);
        dalle.touched(true);
        assert_eq!(dalle.frame(), [(0, Doigt::Pose((0.5, 0.0)))]);
        dalle.touched(false);
        assert_eq!(dalle.frame(), [(0, Doigt::Leve)]);
    }
}
