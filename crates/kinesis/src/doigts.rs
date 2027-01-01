//! The fingers on the plane without an edge (MLG-852): three of them lead the
//! view anywhere, with the momentum they had, and a pinch steps back from the
//! plane around the mouse. The idea comes from driftwm.
//!
//! A gesture of the configuration passes first; those are what the fingers do
//! when it says nothing of them.

use std::time::{Duration, Instant};

use kinesis_core::Point as PointDuPlan;

use crate::etat::Kinesis;
use crate::raccourcis::Modificateurs;
use crate::recul::{CENT, Pas, TITRES};

/// Past this rest, the hand stopped before it let go.
const ARRET: Duration = Duration::from_millis(80);
/// This close to one hundred, in percents, a pinch meant one hundred.
const CALAGE: f64 = 4.0;

/// The speed of a view led by the hand, smoothed, in pixels per second.
#[derive(Debug, Clone, Copy)]
pub struct Allure {
    instant: Instant,
    vitesse: (f64, f64),
}

impl Allure {
    pub fn new() -> Self {
        Self {
            instant: Instant::now(),
            vitesse: (0.0, 0.0),
        }
    }

    /// The view went this far since the last time.
    pub fn follow(&mut self, pas: (f64, f64)) {
        let maintenant = Instant::now();
        let dt = (maintenant - self.instant).as_secs_f64().max(0.001);
        // A pause erases the speed of before: 25 ms are enough to lose two
        // thirds of it.
        let reste = (-dt / 0.025).exp();
        let lisser = |avant: f64, delta: f64| avant * reste + delta / dt * (1.0 - reste);
        self.vitesse = (lisser(self.vitesse.0, pas.0), lisser(self.vitesse.1, pas.1));
        self.instant = maintenant;
    }

    /// The speed the view keeps once let go: none, if it was at rest.
    pub fn released(&self) -> (f64, f64) {
        if self.instant.elapsed() > ARRET {
            (0.0, 0.0)
        } else {
            self.vitesse
        }
    }
}

/// A pinch that steps back from the plane, or comes closer.
#[derive(Debug)]
pub struct Pincee {
    /// The `rang` of the output.
    sortie: u32,
    /// The spread of the fingers at the last step.
    ecart: Option<f64>,
    /// The closest it may come, in percents.
    plafond: f64,
}

/// A view the fingers lead.
#[derive(Debug)]
pub struct Traine {
    /// The `rang` of the output.
    sortie: u32,
    allure: Allure,
}

impl Kinesis {
    /// True when these fingers are for the plane, unless the configuration
    /// says otherwise: three of them anywhere, two that pinch over no window.
    pub fn fingers_lead_plane(&self, pincement: bool, doigts: u32) -> bool {
        let rang = self.mouse_output();
        let pris = self.verrouille
            || self.glisse.is_some()
            || self.prise.is_some()
            || self.pointer_held()
            || self.siege.get_pointer().is_some_and(|p| p.is_grabbed());
        if pris
            || !self.monde.is_boundless(self.screen_on(rang))
            || self.read_modifiers() != Modificateurs::default()
        {
            return false;
        }
        match (doigts, pincement) {
            (3, true) => true,
            (3, false) => self.configuration.reglages.gestes.vitesse_du_plan > 0.0,
            // From afar, a window is no longer used: it is a place.
            (2, true) => {
                self.plane_factor(rang) < TITRES
                    || self.only_plane_at(self.mouse_or_center() + self.mouse_view())
            }
            _ => false,
        }
    }

    /// The plane the fingers lead: the one under the mouse, or the one that
    /// has the keyboard. None where there are screens.
    fn plane_to_lead(&self) -> Option<usize> {
        let rangs = [self.mouse_output(), self.focused_output()];
        let sans_bord = |rang: &usize| self.monde.is_boundless(self.screen_on(*rang));
        rangs.into_iter().find(sans_bord)
    }

    /// This output, if it is still there and still shows a plane.
    fn led_output(&self, sortie: u32) -> Option<usize> {
        let rang = self.sorties.iter().position(|une| une.rang == sortie)?;
        self.monde
            .is_boundless(self.screen_on(rang))
            .then_some(rang)
    }

    /// The fingers take the view. None where there is no plane.
    pub fn take_plane(&mut self) -> Option<Traine> {
        let rang = self.plane_to_lead()?;
        self.free_plane(rang);
        Some(Traine {
            sortie: self.sorties[rang].rang,
            allure: Allure::new(),
        })
    }

    /// What holds the view of this output lets go: the window that covers
    /// it, and the atlas, left where it looks.
    pub fn free_plane(&mut self, rang: usize) {
        self.uncover(self.screen_on(rang));
        self.arrange();
        self.land_atlas(rang);
    }

    /// The fingers went this far: the plane stays under them, however small
    /// it is drawn.
    pub fn lead_plane(&mut self, traine: &mut Traine, (dx, dy): (f64, f64)) {
        let Some(rang) = self.led_output(traine.sortie) else {
            return;
        };
        let gestes = &self.configuration.reglages.gestes;
        let sens = if gestes.inverser { -1.0 } else { 1.0 };
        let part = sens * gestes.vitesse_du_plan.max(0.0) / self.plane_factor(rang);
        let pas = (dx * part, dy * part);
        self.shift_view(rang, pas);
        traine.allure.follow(pas);
    }

    /// The fingers left: the view goes on, and stops where that leads it.
    pub fn let_plane_go(&mut self, traine: &Traine, annule: bool) {
        if let Some(rang) = self.led_output(traine.sortie) {
            let vitesse = traine.allure.released();
            self.release_view(rang, if annule { (0.0, 0.0) } else { vitesse });
        }
    }

    /// Two fingers or three start to pinch. None where there is no plane.
    pub fn start_pinch(&mut self) -> Option<Pincee> {
        let rang = self.mouse_output();
        if !self.monde.is_boundless(self.screen_on(rang)) {
            return None;
        }
        self.free_plane(rang);
        let niveau = self.take_level(rang);
        let etapes = &self.configuration.reglages.zoom.plan;
        let bout = etapes.iter().map(|e| f64::from(*e)).fold(CENT, f64::max);
        Some(Pincee {
            sortie: self.sorties[rang].rang,
            ecart: None,
            // One hundred is a stop on the way: the next pinch goes on.
            plafond: if niveau < CENT - 1.0 { CENT } else { bout },
        })
    }

    /// The fingers are this far apart: what is under the mouse stays there.
    pub fn pinch_plane(&mut self, pincee: &mut Pincee, ecart: f64) {
        let rapport = ecart / pincee.ecart.replace(ecart).unwrap_or(ecart);
        let Some(rang) = self.led_output(pincee.sortie) else {
            return;
        };
        if rapport.is_finite() && rang == self.mouse_output() {
            self.scale_plane(rang, rapport, pincee.plafond);
        }
    }

    /// The fingers left: the level stays, or falls on one hundred.
    pub fn end_pinch(&mut self, pincee: &Pincee) {
        let Some(rang) = self.led_output(pincee.sortie) else {
            return;
        };
        if (self.plane_factor(rang) * CENT - CENT).abs() < CALAGE {
            self.plane_zoom(Pas::A(CENT));
        }
        self.release_view(rang, (0.0, 0.0));
    }

    /// Draws the plane under the mouse that many times larger, and stops at
    /// one hundred on the way. False where there are screens.
    pub fn zoom_plane_by(&mut self, fois: f64) -> bool {
        let Some(mut pincee) = self.start_pinch() else {
            return false;
        };
        self.pinch_plane(&mut pincee, 1.0);
        self.pinch_plane(&mut pincee, fois);
        // Each step of a wheel counts, however close to the one before.
        self.molette = None;
        self.derniere_image = None;
        self.redraw();
        true
    }

    /// Moves the view of this output by so much on its plane, at once.
    pub fn shift_view(&mut self, rang: usize, (dx, dy): (f64, f64)) {
        let numero = self.screen_on(rang);
        let milieu = self.middle_of(rang, numero);
        let une = &mut self.sorties[rang];
        let [x, y] = &mut une.camera;
        x.poser(x.position + dx, 0.0);
        y.poser(y.position + dy, 0.0);
        // Whatever places the windows meanwhile leaves the view there.
        let la = PointDuPlan {
            x: x.position - milieu.x,
            y: y.position - milieu.y,
        };
        une.derive = Some((numero, la));
        self.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_at_rest_throws_nothing() {
        let mut allure = Allure::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(4));
            allure.follow((8.0, -4.0));
        }
        let (x, y) = allure.released();
        assert!(x > 500.0 && y < -250.0, "{x} {y}");
        std::thread::sleep(ARRET + Duration::from_millis(5));
        assert_eq!(allure.released(), (0.0, 0.0));
    }
}
