//! The keyboard and the mouse: the shortcuts of Kinesis, then the clients.

use std::time::{Duration, Instant};

use kinesis_core::Etat;
use kinesis_core::tuiles::Coin;
use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, KeysymHandle, Layout, XkbConfig};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::input_method::InputMethodSeat;
use smithay::wayland::text_input::TextInputSeat;

use crate::etat::{FenetrePrise, Glisse, Kinesis, Tenue};
use crate::hl::{Action, Cible, Prise};
use crate::raccourcis::{self, Cran, Frappe, Modificateurs, Touche};
use crate::reglages::Clavier;
use crate::saisie::Ecrit;

/// The evdev code of the left button.
pub const BOUTON_GAUCHE: u32 = 0x110;

/// Below this delay, the wheel does not replay a shortcut: Hyprland's rule.
const ENTRE_DEUX_CRANS: Duration = Duration::from_millis(300);

/// The console asked for by Ctrl + Alt + F1 to F12. No configuration takes
/// these keys: it is the emergency exit.
fn console_number(symbole: Keysym, modificateurs: Modificateurs) -> Option<u32> {
    let numero = symbole.raw().wrapping_sub(Keysym::F1.raw());
    (numero < 12 && modificateurs.lead_to_console()).then_some(numero + 1)
}

impl Kinesis {
    /// Plays a shortcut as if it came from the keyboard.
    pub fn play_keys(&mut self, touches: &[u32]) {
        let temps = InputTime::now();
        // XKB numbers keys from 8 up.
        let code = |touche: &u32| Keycode::new(touche.saturating_add(8));
        for touche in touches {
            self.press_key(code(touche), KeyState::Pressed, temps, true);
        }
        for touche in touches.iter().rev() {
            self.press_key(code(touche), KeyState::Released, temps, true);
        }
    }

    /// A key moves. It plays the shortcuts of Kinesis only when its device
    /// allows it.
    pub fn press_key(&mut self, code: Keycode, etat: KeyState, temps: InputTime, raccourcis: bool) {
        self.note_activity();
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        self.stop_repeat();
        // Before this key: Super is not part of its own modifiers when it is
        // pressed.
        let modificateurs = self.read_modifiers();
        let symbole = clavier.with_xkb_state(self, |xkb| {
            let xkb = xkb.xkb().lock().ok()?;
            let symboles = xkb.raw_syms_for_key_in_layout(code, Layout(0));
            symboles.first().copied()
        });
        let symbole = symbole.unwrap_or_default();
        let enfoncee = etat == KeyState::Pressed;
        let avalee = if let Some(numero) = console_number(symbole, modificateurs) {
            // The console stays reachable: the emergency exit of a frozen
            // session.
            if enfoncee && let Some(acces) = &self.acces {
                acces.switch_console(numero);
            }
            true
        } else if self.verrouille {
            // While locked, the keys go to the lock client alone (its
            // surface, when it lives): no shortcut of Kinesis may act,
            // whatever the state of the lock's client.
            false
        } else if !raccourcis {
            // This device plays no shortcut: its keys reach the client
            // alone.
            false
        } else {
            let touche = Touche::Clavier {
                code: code.raw(),
                symbole,
            };
            self.trigger(code.raw(), touche, enfoncee, modificateurs)
        };
        self.forward_key(code, etat, temps, avalee);
    }

    /// The keyboard follows this key; the client too, if it is not swallowed
    /// and if the text entry does not write in its place.
    fn forward_key(&mut self, code: Keycode, etat: KeyState, temps: InputTime, avalee: bool) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        let serie = SERIAL_COUNTER.next_serial();
        clavier.input::<(), _>(self, code, etat, serie, temps, |kinesis, _, touche| {
            if avalee {
                return FilterResult::Intercept(());
            }
            if etat == KeyState::Pressed {
                kinesis.entry_press(&touche, code.raw())
            } else {
                kinesis.entry_release(code.raw())
            }
        });
    }

    /// A key meets the text entry: while the focused surface holds an enabled
    /// field and no input method is connected, Kinesis writes the dead keys
    /// and the accented characters itself, and keeps the key from the client.
    fn entry_press(&mut self, touche: &KeysymHandle, code: u32) -> FilterResult<()> {
        // A connected input method is the master: its grab carries the keys,
        // and it writes through the field itself.
        if self.siege.input_method().has_instance() {
            return FilterResult::Forward;
        }
        let mut actif = false;
        self.siege
            .text_input()
            .with_active_text_input(|_, _| actif = true);
        match self.saisie.press(touche.modified_sym(), code, actif) {
            Ecrit::Passe => FilterResult::Forward,
            Ecrit::Ecrit { preedit, commit } => {
                self.write_field(preedit.as_deref(), commit.as_deref());
                FilterResult::Intercept(())
            }
        }
    }

    /// The release of a key the entry ate: eaten in its turn.
    fn entry_release(&mut self, code: u32) -> FilterResult<()> {
        if self.saisie.release(code) {
            FilterResult::Intercept(())
        } else {
            FilterResult::Forward
        }
    }

    /// Writes into the enabled field of the focused surface: the preedit and
    /// the commit, then the `done` that applies them.
    fn write_field(&self, preedit: Option<&str>, commit: Option<&str>) {
        let entree = self.siege.text_input();
        let mut envoye = false;
        entree.with_active_text_input(|texte, _| {
            envoye = true;
            if let Some(preedit) = preedit {
                let curseur = i32::try_from(preedit.len()).unwrap_or(i32::MAX);
                texte.preedit_string(Some(preedit.to_owned()), curseur, curseur);
            }
            if let Some(commit) = commit {
                texte.commit_string(Some(commit.to_owned()));
            }
        });
        if envoye {
            entree.done(false);
        }
    }

    /// Plays the shortcuts of a key or a button, and says whether to hide it
    /// from the client. `cle` identifies it until its release.
    fn trigger(
        &mut self,
        cle: u32,
        touche: Touche,
        enfoncee: bool,
        modificateurs: Modificateurs,
    ) -> bool {
        let avant = self.tenues.remove(&cle);
        // A release is looked up the way the press was.
        let (modificateurs, sous_mode) = match &avant {
            Some(tenue) if !enfoncee => (tenue.modificateurs, tenue.sous_mode.clone()),
            _ => (modificateurs, self.sous_mode.clone()),
        };
        let frappe = Frappe {
            touche,
            enfoncee,
            modificateurs,
            sous_mode: &sous_mode,
            masquees: &self.masquees,
            accompagnee: self.tenues.values().any(|t| t.touche.is_ordinary()),
        };
        let raccourcis = &self.configuration.raccourcis;
        let (numeros, retenue) = raccourcis::respond(raccourcis, &frappe);
        // A key often silences the shortcuts of those already held: releasing
        // Enter after Super + Enter + A plays nothing more.
        let mut tenues: Vec<_> = self.tenues.values().map(|tenue| tenue.touche).collect();
        tenues.push(touche);
        let muettes =
            !enfoncee || retenue || raccourcis::mutes_held_keys(raccourcis, &frappe, &tenues);
        if enfoncee {
            let tenue = Tenue {
                touche,
                modificateurs,
                sous_mode: sous_mode.clone(),
                avalee: retenue,
            };
            self.tenues.insert(cle, tenue);
        }
        self.run_shortcuts(&numeros, touche, enfoncee);
        // A release follows the fate of the press: the client sees both, or
        // none.
        let avalee = match avant {
            Some(tenue) if !enfoncee => tenue.avalee,
            _ => retenue,
        };
        if muettes {
            let tenues = self.tenues.values().map(|tenue| tenue.touche);
            self.masquees = tenues
                .filter(|tenue| !enfoncee || *tenue != touche)
                .collect();
        }
        avalee
    }

    fn run_shortcuts(&mut self, numeros: &[u64], touche: Touche, enfoncee: bool) {
        let mut repetees = Vec::new();
        for numero in numeros {
            // The previous one may have removed this one, or re-read the
            // configuration.
            let mut raccourcis = self.configuration.raccourcis.iter();
            let Some(raccourci) = raccourcis.find(|r| r.numero == *numero) else {
                continue;
            };
            let action = raccourci.action.clone();
            if raccourci.options.repete && enfoncee {
                repetees.push(action.clone());
            }
            // Some sub-modes serve only once. A shortcut that holds everywhere
            // does not leave one if we were not in it.
            let sous_modes = &self.configuration.sous_modes;
            let retour = Some(&raccourci.sous_mode).filter(|nom| **nom == self.sous_mode);
            let retour = retour.and_then(|nom| sous_modes.get(nom)).cloned();
            let retour = retour.flatten();
            match (&action, touche) {
                (Action::Prendre(prise), Touche::Bouton(bouton)) if enfoncee => {
                    self.grab(*prise, bouton);
                }
                _ => self.perform(&action),
            }
            if let Some(retour) = retour {
                // Defined at the same time as the one being left.
                let _ = self.switch_submode(&retour);
            }
        }
        self.start_repeat(repetees);
    }

    /// Repeats these actions as long as no key moves.
    fn start_repeat(&mut self, actions: Vec<Action>) {
        let clavier = &self.configuration.reglages.clavier;
        if actions.is_empty() || clavier.cadence == 0 {
            return;
        }
        let attente = Duration::from_millis(clavier.delai.into());
        let periode = Duration::from_secs(1) / u32::from(clavier.cadence);
        let source = Timer::from_duration(attente);
        let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
            for action in &actions {
                kinesis.perform(action);
            }
            TimeoutAction::ToDuration(periode)
        });
        self.stop_repeat();
        self.repetition = jeton.ok();
    }

    pub fn stop_repeat(&mut self) {
        if let Some(jeton) = self.repetition.take() {
            self.boucle.remove(jeton);
        }
    }

    /// A device with a keymap of its own speaks: the seat follows it, so
    /// the keys say the same to the clients as to the shortcuts. None, the
    /// keymap of the settings comes back.
    pub fn use_keyboard(&mut self, clavier: &Option<Clavier>) {
        let global = self.configuration.reglages.clavier.clone();
        let voulu = clavier.clone().unwrap_or(global);
        if voulu != self.clavier_en_place {
            self.poser_clavier(&voulu);
        }
    }

    /// Gives the keyboard the keymap of the settings. If it is wrong, it keeps
    /// its own.
    pub fn set_keyboard(&mut self) {
        let voulu = self.configuration.reglages.clavier.clone();
        self.poser_clavier(&voulu);
    }

    /// Puts this keymap on the seat, if it is not the one in place. A
    /// wrong one is announced, and the seat keeps the keymap it had.
    fn poser_clavier(&mut self, voulu: &Clavier) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        clavier.change_repeat_info(voulu.cadence.into(), voulu.delai.into());
        let disposition = |c: &Clavier| {
            let Clavier {
                disposition,
                variante,
                modele,
                options,
                regles,
                ..
            } = c.clone();
            [disposition, variante, modele, options, regles]
        };
        if disposition(voulu) != disposition(&self.clavier_en_place) {
            let configuration = XkbConfig {
                rules: &voulu.regles,
                model: &voulu.modele,
                layout: &voulu.disposition,
                variant: &voulu.variante,
                options: (!voulu.options.is_empty()).then(|| voulu.options.clone()),
            };
            if clavier.set_xkb_config(self, configuration).is_err() {
                let nom = [voulu.disposition.clone(), voulu.variante.clone()].join(" ");
                self.announce_fault(Some(format!("disposition de clavier inconnue : {nom}")));
            }
        }
        if voulu.verr_num && !self.clavier_en_place.verr_num {
            let mut etat = clavier.modifier_state();
            etat.num_lock = true;
            clavier.set_modifier_state(etat);
        }
        self.clavier_en_place = voulu.clone();
    }

    fn read_modifiers(&self) -> Modificateurs {
        let clavier = self.siege.get_keyboard();
        clavier.map_or_else(Modificateurs::default, |clavier| {
            Modificateurs::from(&clavier.modifier_state())
        })
    }

    /// Releases every key: the keyboard went elsewhere.
    pub fn release_all(&mut self) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        self.stop_repeat();
        self.masquees.clear();
        let tenues = std::mem::take(&mut self.tenues);
        // Nobody released these keys: no shortcut leaves.
        for touche in clavier.pressed_keys() {
            let avalee = tenues.get(&touche.raw()).is_some_and(|tenue| tenue.avalee);
            self.forward_key(touche, KeyState::Released, InputTime::now(), avalee);
        }
    }

    /// The mouse goes to this position of the view.
    pub fn move_pointer(&mut self, sur_vue: Point<f64, Logical>, temps: InputTime) {
        let bougee = self.souris.replace(sur_vue) != Some(sur_vue);
        if bougee {
            self.note_activity();
        }
        if self.verrouille {
            // While locked, the mouse only moves the cursor over the black:
            // no window follows it, no client sees it.
            if let Some(pointeur) = self.siege.get_pointer() {
                let position = sur_vue + self.view();
                let mouvement = MotionEvent {
                    location: position,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                };
                pointeur.motion(self, None, &mouvement);
                pointeur.frame(self);
            }
            return;
        }
        if let Some(glisse) = &mut self.glisse {
            let maintenant = Instant::now();
            let dt = (maintenant - glisse.instant).as_secs_f64().max(0.001);
            let (dx, dy) = (glisse.souris.x - sur_vue.x, glisse.souris.y - sur_vue.y);
            // A pause erases the speed of before: 25 ms are enough to lose two
            // thirds of it.
            let reste = (-dt / 0.025).exp();
            let lisser = |avant: f64, delta: f64| avant * reste + delta / dt * (1.0 - reste);
            glisse.vitesse = (lisser(glisse.vitesse.0, dx), lisser(glisse.vitesse.1, dy));
            glisse.souris = sur_vue;
            glisse.instant = maintenant;
            let [x, y] = &mut self.camera;
            x.poser(x.position + dx, 0.0);
            y.poser(y.position + dy, 0.0);
            self.redraw();
            return;
        }
        if self.prise.is_some() {
            self.drag(sur_vue);
            return;
        }
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let position = sur_vue + self.view();
        let vise = self.pick_at(position);
        if self.configuration.reglages.souris.suivre
            && bougee
            && !pointeur.is_grabbed()
            && let Some(crate::fenetres::Viser::Fenetre(dessous)) = &vise
            && self.monde.active() != Some(dessous.numero)
            && self
                .by_number(dessous.numero)
                .is_none_or(|f| !f.jugement.sans_survol && !f.jugement.sans_clavier)
        {
            self.monde.focus_hovered(dessous.numero);
            self.arrange();
        }
        let dessous = match vise {
            Some(crate::fenetres::Viser::Couche(surface, loc)) => Some((surface, loc)),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => dessous.surface,
            None => None,
        };
        let mouvement = MotionEvent {
            location: position,
            serial: SERIAL_COUNTER.next_serial(),
            time: temps,
        };
        pointeur.motion(self, dessous, &mouvement);
        pointeur.frame(self);
    }

    /// The scene moved under a still mouse: it touches something else.
    pub fn refresh_pointer_focus(&mut self) {
        // While locked, the pointer touches no client: nothing to refresh.
        if self.verrouille {
            return;
        }
        let (Some(pointeur), Some(souris)) = (self.siege.get_pointer(), self.souris) else {
            return;
        };
        if self.glisse.is_some() || self.prise.is_some() || pointeur.is_grabbed() {
            return;
        }
        let position = souris + self.view();
        let dessous = match self.pick_at(position) {
            Some(crate::fenetres::Viser::Couche(surface, _)) => Some(surface),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => {
                dessous.surface.map(|(surface, _)| surface)
            }
            None => None,
        };
        if pointeur.current_location() != position || pointeur.current_focus() != dessous {
            self.move_pointer(souris, InputTime::now());
        }
    }

    /// A button of the mouse moves.
    pub fn button(&mut self, bouton: u32, etat: ButtonState, temps: InputTime) {
        self.note_activity();
        if self.verrouille {
            // While locked, a click is swallowed: no shortcut, no
            // activation, nothing reaches a client.
            return;
        }
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let enfonce = etat == ButtonState::Pressed;
        let modificateurs = self.read_modifiers();
        if enfonce && self.a_tuer {
            // `hyprctl kill`: this click designates a program to stop.
            // Outside a window, it gives up.
            self.a_tuer = false;
            if let Some(dessous) = self.beneath(pointeur.current_location()) {
                self.perform(&Action::Signaler(Cible::Numero(dessous.numero.0), 9));
            }
            return;
        }
        let avale = self.trigger(bouton, Touche::Bouton(bouton), enfonce, modificateurs);
        if !enfonce {
            self.release_grab(bouton);
        }
        if avale {
            return;
        }
        if enfonce
            && !pointeur.is_grabbed()
            && let Some(vise) = self.pick_at(pointeur.current_location())
        {
            match vise {
                crate::fenetres::Viser::Fenetre(dessous) => {
                    // A click on a window is a deliberate activation: a layer
                    // that held the keyboard gives it back.
                    self.clavier_de_couche = None;
                    self.monde.focus(dessous.numero);
                    self.arrange();
                }
                // An interactive layer (open panel, assistant) takes the
                // keyboard when clicked, and keeps it: a rearrangement must
                // not take it back from it. A mute background does not have it.
                crate::fenetres::Viser::Couche(surface, _) => {
                    if self.layer_wants_keyboard(&surface)
                        && let Some(clavier) = self.siege.get_keyboard()
                        && !clavier.is_grabbed()
                    {
                        self.clavier_de_couche = Some((surface.clone(), self.monde.active()));
                        clavier.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial());
                    }
                }
            }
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

    /// The wheel or the touchpad scrolls.
    pub fn wheel(&mut self, trame: AxisFrame) {
        self.note_activity();
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        if self.verrouille {
            // While locked, scrolling is swallowed like a click.
            return;
        }
        let cran = match trame.axis {
            (_, y) if y < 0.0 => Some(Cran::Haut),
            (_, y) if y > 0.0 => Some(Cran::Bas),
            (x, _) if x < 0.0 => Some(Cran::Gauche),
            (x, _) if x > 0.0 => Some(Cran::Droite),
            _ => None,
        };
        if let Some(cran) = cran {
            let modificateurs = self.read_modifiers();
            let touche = Touche::Molette(cran);
            let frappe = Frappe {
                touche,
                enfoncee: true,
                modificateurs,
                sous_mode: &self.sous_mode,
                masquees: &[],
                accompagnee: false,
            };
            let (numeros, avalee) = raccourcis::respond(&self.configuration.raccourcis, &frappe);
            let recente = self.molette.is_some_and(|m| m.elapsed() < ENTRE_DEUX_CRANS);
            if !numeros.is_empty() && !recente {
                self.molette = Some(Instant::now());
                self.run_shortcuts(&numeros, touche, false);
            }
            if avalee {
                return;
            }
        }
        pointeur.axis(self, trame);
        pointeur.frame(self);
    }

    /// Takes the view, or the window under the mouse.
    fn grab(&mut self, sorte: Prise, bouton: u32) {
        let pointeur = self.siege.get_pointer();
        if pointeur.is_some_and(|pointeur| pointeur.is_grabbed()) {
            return;
        }
        let souris = self.mouse_or_center();
        if sorte == Prise::Vue {
            self.glisse = Some(Glisse {
                bouton,
                souris,
                instant: Instant::now(),
                vitesse: (0.0, 0.0),
            });
            return;
        }
        let point = souris + self.view();
        let Some(dessous) = self.beneath(point) else {
            return;
        };
        self.monde.focus(dessous.numero);
        self.arrange();
        let Some(place) = self.active_window().and_then(|suivie| suivie.place) else {
            return;
        };
        if matches!(place.etat, Etat::Pleine(_)) {
            return;
        }
        let milieu = place.boite.to_f64().loc + place.boite.size.to_f64().downscale(2.0).to_point();
        self.impose_size();
        self.prise = Some(FenetrePrise {
            numero: dessous.numero,
            bouton,
            sorte,
            souris,
            coin: Coin {
                gauche: point.x < milieu.x,
                haut: point.y < milieu.y,
            },
            rangee: place.etat == Etat::Rangee,
        });
    }

    /// The mouse moved, a window in hand.
    fn drag(&mut self, souris: Point<f64, Logical>) {
        let Some(mut prise) = self.prise.take() else {
            return;
        };
        // Closed, or left for another: there is nothing left to drag.
        if self.monde.active() != Some(prise.numero) {
            return;
        }
        let delta = souris - prise.souris;
        if prise.sorte == Prise::Coin {
            self.monde.resize((delta.x, delta.y), Some(prise.coin));
        } else {
            let place = self.active_window().and_then(|suivie| suivie.place);
            if place.is_some_and(|place| place.etat == Etat::Rangee) {
                self.detach_tile(prise.souris);
            }
            self.monde.push((delta.x, delta.y));
        }
        prise.souris = souris;
        self.prise = Some(prise);
        self.arrange();
    }

    /// A tile carried away starts floating, under the mouse.
    fn detach_tile(&mut self, souris: Point<f64, Logical>) {
        let boite = |kinesis: &Self| {
            let place = kinesis.active_window().and_then(|suivie| suivie.place)?;
            Some(place.boite.to_f64())
        };
        let Some(avant) = boite(self) else {
            return;
        };
        let point = souris + self.view();
        self.monde
            .toggle_float((avant.size.w, avant.size.h), self.mouse_on_screen());
        self.arrange();
        let Some(apres) = boite(self) else {
            return;
        };
        // The mouse keeps its place in the window, in proportion.
        let part = |p: f64, debut: f64, longueur: f64| (p - debut) / longueur.max(1.0);
        let x = point.x - part(point.x, avant.loc.x, avant.size.w) * apres.size.w;
        let y = point.y - part(point.y, avant.loc.y, avant.size.h) * apres.size.h;
        self.monde.push((x - apres.loc.x, y - apres.loc.y));
    }

    fn release_grab(&mut self, bouton: u32) {
        if let Some(glisse) = self.glisse.take_if(|glisse| glisse.bouton == bouton) {
            // Mouse stopped before releasing: no momentum to hand over.
            let arretee = glisse.instant.elapsed().as_millis() > 80;
            self.release_view(if arretee { (0.0, 0.0) } else { glisse.vitesse });
        }
        if let Some(prise) = self.prise.take_if(|prise| prise.bouton == bouton) {
            let place = self.active_window().and_then(|suivie| suivie.place);
            let encore = self.monde.active() == Some(prise.numero);
            if encore && prise.rangee && place.is_some_and(|place| place.etat == Etat::Flottante) {
                let souris = self.mouse_on_screen();
                self.monde.toggle_float((0.0, 0.0), souris);
            }
            self.arrange();
        }
    }
}
