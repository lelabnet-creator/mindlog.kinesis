//! Le clavier et la souris : les gestes de Kinesis, puis les clients.
//!
//! Imbriqué, Kinesis prend `Alt` : `Super` appartient à la session hôte.

use std::time::Instant;

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    InputTime, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, ModifiersState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use tracing::warn;

use crate::etat::{Glisse, Kinesis};

const BOUTON_GAUCHE: u32 = 0x110;

/// Un geste de Kinesis au clavier.
enum Geste {
    Voisin(i32, i32),
    Accueil,
    Terminal,
    Fermer,
}

/// Le geste d'un raccourci, s'il en est un.
fn geste(modificateurs: &ModifiersState, touche: Keysym) -> Option<Geste> {
    if !modificateurs.alt || modificateurs.ctrl || modificateurs.logo {
        return None;
    }
    Some(match touche {
        Keysym::Left => Geste::Voisin(-1, 0),
        Keysym::Right => Geste::Voisin(1, 0),
        Keysym::Up => Geste::Voisin(0, -1),
        Keysym::Down => Geste::Voisin(0, 1),
        Keysym::Home => Geste::Accueil,
        Keysym::Return => Geste::Terminal,
        Keysym::q => Geste::Fermer,
        _ => return None,
    })
}

impl Kinesis {
    pub fn entree<B: InputBackend>(&mut self, evenement: InputEvent<B>) {
        match evenement {
            InputEvent::Keyboard { event } => self.touche::<B>(&event),
            InputEvent::PointerMotionAbsolute { event } => self.souris::<B>(&event),
            InputEvent::PointerButton { event } => self.bouton::<B>(&event),
            InputEvent::PointerAxis { event } => self.molette::<B>(&event),
            _ => {}
        }
    }

    fn touche<B: InputBackend>(&mut self, evenement: &B::KeyboardKeyEvent) {
        self.frapper(evenement.key_code(), evenement.state(), evenement.time());
    }

    /// Joue un raccourci comme s'il venait du clavier.
    pub fn jouer(&mut self, touches: &[u32]) {
        let temps = InputTime::now();
        // XKB numérote les touches à partir de 8.
        let code = |touche: &u32| Keycode::new(touche.saturating_add(8));
        for touche in touches {
            self.frapper(code(touche), KeyState::Pressed, temps);
        }
        for touche in touches.iter().rev() {
            self.frapper(code(touche), KeyState::Released, temps);
        }
    }

    fn frapper(&mut self, code: Keycode, etat: KeyState, temps: InputTime) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        let geste = clavier.input(
            self,
            code,
            etat,
            SERIAL_COUNTER.next_serial(),
            temps,
            |_, modificateurs, touche| match geste(modificateurs, touche.modified_sym()) {
                Some(geste) => {
                    FilterResult::Intercept((etat == KeyState::Pressed).then_some(geste))
                }
                None => FilterResult::Forward,
            },
        );
        match geste.flatten() {
            Some(Geste::Voisin(dc, dl)) => self.aller(self.case.voisine(dc, dl)),
            Some(Geste::Accueil) => self.aller(kinesis_core::Case::default()),
            Some(Geste::Terminal) => {
                let terminal = std::env::var("KINESIS_TERMINAL").unwrap_or_else(|_| "kitty".into());
                let commande: Vec<String> =
                    terminal.split_whitespace().map(str::to_owned).collect();
                if let Err(erreur) = self.lancer(&commande) {
                    warn!("{erreur:#}");
                }
            }
            Some(Geste::Fermer) => {
                let active = self
                    .espace
                    .elements()
                    .next_back()
                    .and_then(|fenetre| fenetre.toplevel());
                if let Some(surface) = active {
                    surface.send_close();
                }
            }
            None => {}
        }
    }

    fn alt(&self) -> bool {
        self.siege
            .get_keyboard()
            .is_some_and(|clavier| clavier.modifier_state().alt)
    }

    fn souris<B: InputBackend>(&mut self, evenement: &B::PointerMotionAbsoluteEvent) {
        let sur_vue: Point<f64, Logical> = evenement.position_transformed(self.taille_vue());
        if let Some(glisse) = &mut self.glisse {
            let maintenant = Instant::now();
            let dt = (maintenant - glisse.instant).as_secs_f64().max(0.001);
            let (dx, dy) = (glisse.souris.x - sur_vue.x, glisse.souris.y - sur_vue.y);
            let lisser = |avant: f64, delta: f64| avant * 0.7 + delta / dt * 0.3;
            glisse.vitesse = (lisser(glisse.vitesse.0, dx), lisser(glisse.vitesse.1, dy));
            glisse.souris = sur_vue;
            glisse.instant = maintenant;
            let [x, y] = &mut self.camera;
            x.poser(x.position + dx, 0.0);
            y.poser(y.position + dy, 0.0);
            self.redessiner();
            return;
        }
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let position = sur_vue + self.vue().to_f64();
        let dessous = self.surface_sous(position);
        let mouvement = MotionEvent {
            location: position,
            serial: SERIAL_COUNTER.next_serial(),
            time: evenement.time(),
        };
        pointeur.motion(self, dessous, &mouvement);
        pointeur.frame(self);
    }

    fn bouton<B: InputBackend>(&mut self, evenement: &B::PointerButtonEvent) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let etat = evenement.state();
        if evenement.button_code() == BOUTON_GAUCHE {
            if etat == ButtonState::Pressed && self.alt() && !pointeur.is_grabbed() {
                let souris = pointeur.current_location() - self.vue().to_f64();
                self.glisse = Some(Glisse {
                    souris,
                    instant: Instant::now(),
                    vitesse: (0.0, 0.0),
                });
                return;
            }
            if etat == ButtonState::Released
                && let Some(glisse) = self.glisse.take()
            {
                // Souris arrêtée avant de relâcher : plus d'élan à transmettre.
                let arretee = glisse.instant.elapsed().as_millis() > 80;
                self.relacher(if arretee { (0.0, 0.0) } else { glisse.vitesse });
                return;
            }
        }
        if etat == ButtonState::Pressed && !pointeur.is_grabbed() {
            let dessous = self
                .espace
                .element_under(pointeur.current_location())
                .map(|(f, _)| f.clone());
            self.activer(dessous.as_ref());
        }
        let clic = ButtonEvent {
            button: evenement.button_code(),
            state: etat,
            serial: SERIAL_COUNTER.next_serial(),
            time: evenement.time(),
        };
        pointeur.button(self, &clic);
        pointeur.frame(self);
    }

    fn molette<B: InputBackend>(&mut self, evenement: &B::PointerAxisEvent) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let source = evenement.source();
        let mut trame = AxisFrame::new(evenement.time()).source(source);
        for axe in [Axis::Horizontal, Axis::Vertical] {
            let crans = evenement.amount_v120(axe);
            let quantite = evenement
                .amount(axe)
                .unwrap_or_else(|| crans.unwrap_or(0.0) * 15.0 / 120.0);
            if quantite != 0.0 {
                trame = trame.value(axe, quantite);
                if let Some(crans) = crans {
                    trame = trame.v120(axe, crans as i32);
                }
            } else if source == AxisSource::Finger && evenement.amount(axe) == Some(0.0) {
                trame = trame.stop(axe);
            }
        }
        pointeur.axis(self, trame);
        pointeur.frame(self);
    }
}
