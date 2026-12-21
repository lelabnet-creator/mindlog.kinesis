//! Le clavier et la souris : les gestes de Kinesis, puis les clients.
//!
//! Imbriqué, Kinesis prend `Alt` : `Super` appartient à la session hôte.

use std::time::Instant;

use kinesis_core::{Plein, Sens};
use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, ModifiersState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use tracing::warn;

use crate::etat::{Glisse, Kinesis};

/// Le code evdev du bouton gauche.
pub const BOUTON_GAUCHE: u32 = 0x110;

/// Un geste de Kinesis au clavier.
enum Geste {
    /// Va à la fenêtre d'à côté, puis à l'écran voisin.
    Naviguer(Sens),
    Deplacer(Sens),
    Agrandir(Sens),
    /// Va à l'écran de ce numéro ; il est créé s'il manque.
    Ecran(u32),
    /// Y emmène la fenêtre active.
    Emmener(u32),
    Flotter,
    Couvrir(Plein),
    Epingler,
    Centrer,
    /// Un message au rangement, comme `hl.dsp.layout`.
    Ranger(&'static str),
    Terminal,
    Fermer,
    Console(u32),
}

/// Le geste d'un raccourci, s'il en est un. `code` est celui d'evdev : les
/// chiffres se lisent ainsi à la même place sur tous les claviers.
fn geste(modificateurs: &ModifiersState, touche: Keysym, code: u32) -> Option<Geste> {
    // XKB rend ces symboles pour Ctrl + Alt + F1 à F12.
    let console = touche.raw().wrapping_sub(Keysym::XF86_Switch_VT_1.raw());
    if console < 12 {
        return Some(Geste::Console(console + 1));
    }
    if !modificateurs.alt || modificateurs.logo {
        return None;
    }
    let sens = match touche {
        Keysym::Left => Some(Sens::Gauche),
        Keysym::Right => Some(Sens::Droite),
        Keysym::Up => Some(Sens::Haut),
        Keysym::Down => Some(Sens::Bas),
        _ => None,
    };
    let maj = modificateurs.shift;
    if let Some(sens) = sens {
        return match (modificateurs.ctrl, maj) {
            (false, false) => Some(Geste::Naviguer(sens)),
            (false, true) => Some(Geste::Deplacer(sens)),
            (true, false) => Some(Geste::Agrandir(sens)),
            (true, true) => None,
        };
    }
    if modificateurs.ctrl {
        return None;
    }
    // La rangée des chiffres : 1 a le code 2.
    if let numero @ 1..=9 = code.wrapping_sub(1) {
        return Some(if maj {
            Geste::Emmener(numero)
        } else {
            Geste::Ecran(numero)
        });
    }
    Some(match touche {
        Keysym::Home => Geste::Ecran(1),
        Keysym::Return => Geste::Terminal,
        Keysym::q => Geste::Fermer,
        Keysym::v => Geste::Flotter,
        Keysym::f => Geste::Couvrir(Plein::Entier),
        Keysym::m => Geste::Couvrir(Plein::Maximise),
        Keysym::p => Geste::Epingler,
        Keysym::c => Geste::Centrer,
        Keysym::j => Geste::Ranger("togglesplit"),
        _ => return None,
    })
}

impl Kinesis {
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

    /// Une touche bouge.
    pub fn frapper(&mut self, code: Keycode, etat: KeyState, temps: InputTime) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        let geste = clavier.input(
            self,
            code,
            etat,
            SERIAL_COUNTER.next_serial(),
            temps,
            |_, modificateurs, touche| match geste(
                modificateurs,
                touche.modified_sym(),
                touche.raw_code().raw().saturating_sub(8),
            ) {
                Some(geste) => {
                    FilterResult::Intercept((etat == KeyState::Pressed).then_some(geste))
                }
                None => FilterResult::Forward,
            },
        );
        let Some(geste) = geste.flatten() else {
            return;
        };
        match geste {
            Geste::Naviguer(sens) => self.monde.naviguer(sens),
            Geste::Deplacer(sens) => self.monde.deplacer(sens),
            Geste::Agrandir(sens) => self.agrandir(sens),
            Geste::Ecran(numero) => self.monde.aller(numero),
            Geste::Emmener(numero) => {
                if let Some(active) = self.monde.active() {
                    self.monde.envoyer(active, numero);
                }
                self.monde.aller(numero);
            }
            Geste::Flotter => self.flotter(),
            Geste::Couvrir(plein) => self.monde.remplir(plein),
            Geste::Epingler => self.monde.epingler(),
            Geste::Centrer => self.monde.centrer(),
            Geste::Ranger(message) => {
                // Sans tuile active, il n'y a rien à faire.
                let _ = self.monde.message(message);
            }
            Geste::Console(numero) => {
                if let Some(acces) = &self.acces {
                    acces.changer_de_console(numero);
                }
            }
            Geste::Terminal => {
                let terminal = std::env::var("KINESIS_TERMINAL").unwrap_or_else(|_| "kitty".into());
                let commande: Vec<String> =
                    terminal.split_whitespace().map(str::to_owned).collect();
                if let Err(erreur) = self.lancer(&commande) {
                    warn!("{erreur:#}");
                }
            }
            Geste::Fermer => {
                if let Some(surface) = self.active().and_then(|f| f.fenetre.toplevel()) {
                    surface.send_close();
                }
            }
        }
        self.arranger();
    }

    fn alt(&self) -> bool {
        self.siege
            .get_keyboard()
            .is_some_and(|clavier| clavier.modifier_state().alt)
    }

    /// Lâche toutes les touches : le clavier est parti ailleurs.
    pub fn lacher(&mut self) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        for touche in clavier.pressed_keys() {
            self.frapper(touche, KeyState::Released, InputTime::now());
        }
    }

    /// La souris va à cette position de la vue.
    pub fn souris(&mut self, sur_vue: Point<f64, Logical>, temps: InputTime) {
        self.souris = Some(sur_vue);
        if let Some(glisse) = &mut self.glisse {
            let maintenant = Instant::now();
            let dt = (maintenant - glisse.instant).as_secs_f64().max(0.001);
            let (dx, dy) = (glisse.souris.x - sur_vue.x, glisse.souris.y - sur_vue.y);
            // Une pause efface la vitesse d'avant : 25 ms suffisent à en perdre
            // les deux tiers.
            let reste = (-dt / 0.025).exp();
            let lisser = |avant: f64, delta: f64| avant * reste + delta / dt * (1.0 - reste);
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
        let dessous = self.dessous(position).and_then(|dessous| dessous.surface);
        let mouvement = MotionEvent {
            location: position,
            serial: SERIAL_COUNTER.next_serial(),
            time: temps,
        };
        pointeur.motion(self, dessous, &mouvement);
        pointeur.frame(self);
    }

    /// La scène a bougé sous une souris immobile : elle touche autre chose.
    pub fn recaler_la_souris(&mut self) {
        let (Some(pointeur), Some(souris)) = (self.siege.get_pointer(), self.souris) else {
            return;
        };
        if self.glisse.is_some() || pointeur.is_grabbed() {
            return;
        }
        let position = souris + self.vue().to_f64();
        let dessous = self
            .dessous(position)
            .and_then(|dessous| dessous.surface)
            .map(|(surface, _)| surface);
        if pointeur.current_location() != position || pointeur.current_focus() != dessous {
            self.souris(souris, InputTime::now());
        }
    }

    /// Un bouton de la souris bouge.
    pub fn bouton(&mut self, bouton: u32, etat: ButtonState, temps: InputTime) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        if bouton == BOUTON_GAUCHE {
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
        if etat == ButtonState::Pressed
            && !pointeur.is_grabbed()
            && let Some(dessous) = self.dessous(pointeur.current_location())
        {
            self.monde.activer(dessous.numero);
            self.arranger();
        }
        let clic = ButtonEvent {
            button: bouton,
            state: etat,
            serial: SERIAL_COUNTER.next_serial(),
            time: temps,
        };
        pointeur.button(self, &clic);
        pointeur.frame(self);
    }

    /// La molette ou le pavé tactile fait défiler.
    pub fn molette(&mut self, trame: AxisFrame) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        pointeur.axis(self, trame);
        pointeur.frame(self);
    }
}
