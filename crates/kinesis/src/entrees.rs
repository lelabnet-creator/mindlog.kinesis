//! The keyboard and the mouse: the shortcuts of Kinesis, then the clients.

use std::time::{Duration, Instant};

use kinesis_core::Etat;
use kinesis_core::GesteIlot;
use kinesis_core::Plein;
use kinesis_core::tuiles::Coin;
use smithay::backend::input::{AxisSource, ButtonState, InputTime, KeyState};
use smithay::input::SeatHandler;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, KeysymHandle, Layout, XkbConfig};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, RelativeMotionEvent,
};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Scale, Serial};
use smithay::wayland::input_method::InputMethodSeat;
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::text_input::TextInputSeat;

use crate::doigts::Allure;
use crate::etat::{FenetrePrise, Glisse, Kinesis};
use crate::fenetres::Bords;
use crate::hl::{Action, Bascule, Cible, Prise};
use crate::raccourcis::{Cran, Frappe, Modificateurs, Touche};
use crate::reglages::Clavier;
use crate::saisie::Ecrit;

/// The evdev code of the left button.
pub const BOUTON_GAUCHE: u32 = 0x110;
/// The evdev code of the middle button.
pub const BOUTON_MILIEU: u32 = 0x112;

/// A move the mouse says itself: with its curve, and as its sensor read it.
#[derive(Debug, Clone, Copy)]
pub struct Pousse {
    pub ecart: Point<f64, Logical>,
    pub brut: Point<f64, Logical>,
}

/// What a pointer constraint leaves of a mouse move: everything, nothing,
/// or the axes that stay inside.
#[derive(Default, PartialEq, Debug)]
enum Garde {
    #[default]
    Libre,
    Immobilise,
    Confine {
        x: bool,
        y: bool,
    },
}

/// True when this axis of the move may go through: it did not move, or its
/// end stays inside the box, from this start and over this width.
fn axe_libre(debut: f64, largeur: f64, vise: f64, tenu: f64) -> bool {
    vise == tenu || (vise >= debut && vise < debut + largeur)
}

/// The corner of a window closest to this point: the one a resize moves.
pub(crate) fn nearest_corner(boite: Rectangle<i32, Logical>, point: Point<f64, Logical>) -> Coin {
    let milieu = boite.to_f64().loc + boite.size.to_f64().downscale(2.0).to_point();
    Coin {
        gauche: point.x < milieu.x,
        haut: point.y < milieu.y,
    }
}

/// Below this delay, the wheel does not replay a shortcut: Hyprland's rule.
const ENTRE_DEUX_CRANS: Duration = Duration::from_millis(300);

/// Two presses of the title band closer than this are a double click, the
/// delay hyprbars keeps for its own (`/* Arbitrary delay I found suitable */`).
const DOUBLE_CLIC: Duration = Duration::from_millis(400);

/// The console asked for by Ctrl + Alt + F1 to F12. No configuration takes
/// these keys: it is the emergency exit.
fn console_number(symbole: Keysym, modificateurs: Modificateurs) -> Option<u32> {
    let numero = symbole.raw().wrapping_sub(Keysym::F1.raw());
    (numero < 12 && modificateurs.lead_to_console()).then_some(numero + 1)
}

/// A modifier that lasts as long as its key is down. The locks are left out:
/// the host says them apart.
fn holds_while_down(symbole: Keysym) -> bool {
    matches!(
        symbole,
        Keysym::Shift_L
            | Keysym::Shift_R
            | Keysym::Control_L
            | Keysym::Control_R
            | Keysym::Alt_L
            | Keysym::Alt_R
            | Keysym::Meta_L
            | Keysym::Meta_R
            | Keysym::Super_L
            | Keysym::Super_R
            | Keysym::Hyper_L
            | Keysym::Hyper_R
            | Keysym::ISO_Level3_Shift
            | Keysym::ISO_Level5_Shift
    )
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
        // The capture of the inputs does not stop the shortcuts (Hyprland
        // runs its binds before the capture): it stops the keys from
        // reaching a client — they would go to the capture client over
        // EIS (ENT-3).
        let capture = self.inputs_captured();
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
        self.forward_key(code, etat, temps, avalee || capture);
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
        // A key that moves ends the repeat and the long press under way.
        self.stop_repeat();
        let position = self.souris.unwrap_or_default();
        let position = (position.x, position.y);
        if enfoncee {
            if let Some(avalee) = self.frappes.swallowed(cle) {
                return avalee;
            }
            let sous_mode = self.sous_mode.clone();
            let frappe = Frappe {
                touche,
                enfoncee,
                modificateurs,
                sous_mode: &sous_mode,
            };
            self.frappes.press(cle, &frappe, position);
            let raccourcis = &self.configuration.raccourcis;
            let reponse = self.frappes.respond(raccourcis, &frappe, Some(cle), false);
            let (retenue, repetees) = self.run_shortcuts(&reponse.joues, touche, enfoncee);
            let avalee = reponse.retenue || retenue;
            self.start_repeat(repetees);
            if !reponse.longs.is_empty() {
                self.wait_long_press(cle, touche, reponse.longs);
            }
            let raccourcis = &self.configuration.raccourcis;
            self.frappes.settle(cle, avalee, raccourcis, modificateurs);
            return avalee;
        }
        let Some(avalee) = self.frappes.swallowed(cle) else {
            // Its press was not ours: the release may still play.
            let sous_mode = self.sous_mode.clone();
            let frappe = Frappe {
                touche,
                enfoncee,
                modificateurs,
                sous_mode: &sous_mode,
            };
            let raccourcis = &self.configuration.raccourcis;
            let reponse = self.frappes.respond(raccourcis, &frappe, None, false);
            let (retenue, _) = self.run_shortcuts(&reponse.joues, touche, enfoncee);
            return reponse.retenue || retenue;
        };
        // The shortcuts a longer one could have replaced, first.
        let long = Duration::from_millis(self.configuration.reglages.clavier.delai.into());
        let raccourcis = &self.configuration.raccourcis;
        let differes = self.frappes.take_deferred(cle, raccourcis, long);
        self.run_shortcuts(&differes, touche, true);
        // A release is looked up the way the press was.
        if let Some((du_debut, sous_mode)) = self.frappes.pressed_with(cle) {
            let frappe = Frappe {
                touche,
                enfoncee,
                modificateurs: du_debut,
                sous_mode: &sous_mode,
            };
            let loin = self.went_away(cle, position);
            let raccourcis = &self.configuration.raccourcis;
            let reponse = self.frappes.respond(raccourcis, &frappe, Some(cle), loin);
            self.run_shortcuts(&reponse.joues, touche, enfoncee);
        }
        let raccourcis = &self.configuration.raccourcis;
        self.frappes.release(cle, raccourcis, modificateurs);
        // A release follows the fate of the press: the client sees both, or
        // none.
        avalee
    }

    /// The pointer left the place where this button went down: it is a drag,
    /// not a click. A window or the view in hand says so too.
    fn went_away(&self, cle: u32, position: (f64, f64)) -> bool {
        let seuil = f64::from(self.configuration.reglages.souris.seuil_de_glisse);
        let en_main = self.glisse.as_ref().is_some_and(|glisse| glisse.partie)
            || self.prise.as_ref().is_some_and(|prise| prise.partie);
        en_main || self.frappes.distance(cle, position) > seuil
    }

    /// Plays these shortcuts once the key was held as long as a repeat
    /// waits. Any other key gives it up.
    fn wait_long_press(&mut self, cle: u32, touche: Touche, numeros: Vec<u64>) {
        let attente = Duration::from_millis(self.configuration.reglages.clavier.delai.into());
        let source = Timer::from_duration(attente);
        let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
            kinesis.appui_long = None;
            if kinesis.frappes.swallowed(cle).is_some() {
                let raccourcis = kinesis.configuration.raccourcis.iter();
                let permis: Vec<_> = raccourcis
                    .filter(|r| numeros.contains(&r.numero) && kinesis.frappes.may_play(r))
                    .map(|r| r.numero)
                    .collect();
                kinesis.run_shortcuts(&permis, touche, true);
            }
            TimeoutAction::Drop
        });
        self.appui_long = jeton.ok();
    }

    /// Plays these shortcuts. True if one of them keeps the key from the
    /// client; and the actions to repeat.
    fn run_shortcuts(
        &mut self,
        numeros: &[u64],
        touche: Touche,
        enfoncee: bool,
    ) -> (bool, Vec<Action>) {
        let mut repetees = Vec::new();
        let mut retenue = false;
        for numero in numeros {
            // The previous one may have removed this one, or re-read the
            // configuration.
            let mut raccourcis = self.configuration.raccourcis.iter();
            let Some(raccourci) = raccourcis.find(|r| r.numero == *numero) else {
                continue;
            };
            let action = raccourci.action.clone();
            let options = raccourci.options;
            if options.repete && enfoncee {
                repetees.push(action.clone());
            }
            // Some sub-modes serve only once. A shortcut that holds everywhere
            // does not leave one if we were not in it.
            let sous_modes = &self.configuration.sous_modes;
            let retour = Some(&raccourci.sous_mode).filter(|nom| **nom == self.sous_mode);
            let retour = retour.and_then(|nom| sous_modes.get(nom)).cloned();
            let retour = retour.flatten();
            let reussie = match (&action, touche) {
                (Action::Prendre(prise), Touche::Bouton(bouton)) if enfoncee => {
                    self.grab(*prise, bouton);
                    true
                }
                _ => self
                    .localize(&action)
                    .is_some_and(|action| self.perform(&action)),
            };
            retenue |= !options.transmet && (reussie || !options.avale_si_reussi);
            if let Some(retour) = retour {
                // Defined at the same time as the one being left.
                let _ = self.switch_submode(&retour);
            }
        }
        (retenue, repetees)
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
                if let Some(action) = kinesis.localize(action) {
                    kinesis.perform(&action);
                }
            }
            TimeoutAction::ToDuration(periode)
        });
        self.repetition = jeton.ok();
    }

    /// Gives up the repeat and the long press under way.
    pub fn stop_repeat(&mut self) {
        let jetons = [self.repetition.take(), self.appui_long.take()];
        for jeton in jetons.into_iter().flatten() {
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

    pub(crate) fn read_modifiers(&self) -> Modificateurs {
        let clavier = self.siege.get_keyboard();
        clavier.map_or_else(Modificateurs::default, |clavier| {
            Modificateurs::from(&clavier.modifier_state())
        })
    }

    /// The keyboard of the host arrives, with these keys held and these
    /// locks. The modifiers among the keys count from now on, for the
    /// shortcuts, the drags and the client: one may hold ALT, then reach
    /// Kinesis. They were pressed for another window, and play nothing.
    /// Returns the ones taken up.
    pub fn take_up_keyboard(
        &mut self,
        tenues: Vec<Keycode>,
        verrous: u32,
        groupe: u32,
    ) -> Vec<Keycode> {
        let Some(clavier) = self.siege.get_keyboard() else {
            return Vec::new();
        };
        let modificateurs: Vec<_> = clavier.with_xkb_state(self, |xkb| {
            let Ok(xkb) = xkb.xkb().lock() else {
                return Vec::new();
            };
            let tient = |code: &Keycode| {
                let symboles = xkb.raw_syms_for_key_in_layout(*code, Layout(0));
                symboles
                    .first()
                    .is_some_and(|symbole| holds_while_down(*symbole))
            };
            tenues.iter().copied().filter(tient).collect()
        });
        for code in &modificateurs {
            self.forward_key(*code, KeyState::Pressed, InputTime::now(), true);
        }
        let enfonces = clavier.modifier_state().serialized.depressed;
        clavier.with_xkb_state(self, |mut etat| {
            // Through nothing first: the client hears of the modifiers only
            // when the mask changes.
            etat.set_modifier_mask(0, 0, verrous, groupe);
            etat.set_modifier_mask(enfonces, 0, verrous, groupe);
        });
        modificateurs
    }

    /// Releases a modifier [`Self::take_up_keyboard`] took up: the client
    /// follows, no shortcut plays.
    pub fn let_go_modifier(&mut self, code: Keycode, temps: InputTime) {
        self.note_activity();
        self.stop_repeat();
        self.forward_key(code, KeyState::Released, temps, false);
    }

    /// Releases every key: the keyboard went elsewhere.
    pub fn release_all(&mut self) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        self.stop_repeat();
        let tenues = std::mem::take(&mut self.frappes);
        // Nobody released these keys: no shortcut leaves.
        for touche in clavier.pressed_keys() {
            let avalee = tenues.swallowed(touche.raw()).unwrap_or(false);
            self.forward_key(touche, KeyState::Released, InputTime::now(), avalee);
        }
    }

    /// The mouse moves by this much. The place stops at the edges of the
    /// view, the move told to the clients does not: a game that holds the
    /// pointer turns without end.
    pub fn push_pointer(&mut self, pousse: Pousse, temps: InputTime) {
        let depart = self.curseur.as_ref().map(|curseur| curseur.position);
        let depart = depart.unwrap_or_else(|| self.on_glass(self.mouse_or_center()));
        let avant = self.souris_sur;
        let but = self.end_of_push(depart, pousse.ecart);
        if but != depart || self.souris_sur != avant {
            let quittee = self.sorties.iter().position(|une| une.rang == avant);
            if let Some(curseur) = &mut self.curseur {
                curseur.position = but;
            }
            self.redraw_on(1 << self.mouse_output() | quittee.map_or(0, |rang| 1 << rang));
        }
        let active = self.monde.active();
        self.pousse = Some(pousse);
        self.move_pointer(but, temps);
        self.pousse = None;
        if self.monde.active() != active {
            self.redraw();
        }
    }

    /// The mouse goes to this place of the layout, on another output if it
    /// is there.
    pub fn send_pointer(&mut self, lieu: Point<f64, Logical>, temps: InputTime) {
        let but = self.enter_layout(lieu);
        if let Some(curseur) = &mut self.curseur {
            curseur.position = but;
        }
        self.redraw();
        self.move_pointer(but, temps);
    }

    /// The mouse goes to this position of the screen. The lens of the
    /// magnifier stands (A11Y-1): the move addresses the view through it —
    /// what one sees under the pointer is what one reaches — then the move
    /// goes on in the coordinates of the view, as without it.
    pub fn move_pointer(&mut self, sur_ecran: Point<f64, Logical>, temps: InputTime) {
        let sur_vue = self.vue_sous(sur_ecran);
        self.move_pointer_vu(sur_vue, temps);
        if self.plane_factor(self.mouse_output()) > 1.0 {
            // Closer than the screen can show, the view follows the mouse.
            self.redraw();
        }
        self.watch_edges(sur_ecran);
    }

    /// The move itself, at this point of the view — the lens already gone
    /// through. The internal path (`refresh_pointer_focus`, the warps) calls
    /// it directly: their points already speak the view.
    fn move_pointer_vu(&mut self, sur_vue: Point<f64, Logical>, temps: InputTime) {
        let ancien = self.souris.replace(sur_vue);
        // The drawn cursor follows the move: magnified with the frame, it
        // must show where the pointer stands — the center of the screen,
        // where the lens holds it.
        if self.zoom.actif()
            && let Some(curseur) = &mut self.curseur
        {
            curseur.position = sur_vue;
        }
        let bougee = ancien != Some(sur_vue);
        if bougee {
            self.cursor_changed();
            self.note_activity();
        }
        if self.verrouille {
            // While locked, the mouse touches the lock and nothing else: no
            // window follows it, no other client sees it.
            let dessous = self.lock_beneath(sur_vue);
            if let Some(pointeur) = self.siege.get_pointer() {
                let position = sur_vue + self.mouse_view();
                let mouvement = MotionEvent {
                    location: position,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                };
                let dessous = self.pointed_at(dessous);
                pointeur.motion(self, dessous, &mouvement);
                pointeur.frame(self);
            }
            return;
        }
        // The capture of the inputs watches the move first (ENT-3): the
        // segment this move drew, from the old global place to the new one,
        // may cross a barrier of an enabled session. The session then takes
        // the inputs, the pointer included, and the move stops here.
        let place = self.sorties[self.mouse_output()].place().to_f64();
        let nouveau = sur_vue + place;
        let avant_global = ancien.map_or(nouveau, |avant| avant + place);
        if self.capture_entrees_motion(avant_global, nouveau) {
            return;
        }
        self.move_pointer_suite(sur_vue, ancien, temps);
    }

    /// The pointer jumps to this point of the view — already through the
    /// lens of the magnifier, like `move_pointer_vu` — without the capture
    /// watching: the warp of a `release` of the capture lands here, so
    /// that a release that falls across a barrier does not wake it back,
    /// the way Hyprland's warpTo bypasses its own motion handling.
    pub(crate) fn move_pointer_point(&mut self, sur_vue: Point<f64, Logical>, temps: InputTime) {
        let ancien = self.souris.replace(sur_vue);
        self.move_pointer_suite(sur_vue, ancien, temps);
    }

    /// The move itself, once the capture let it through.
    fn move_pointer_suite(
        &mut self,
        sur_vue: Point<f64, Logical>,
        ancien: Option<Point<f64, Logical>>,
        temps: InputTime,
    ) {
        let sur_plan = sur_vue + self.mouse_view();
        if self.lead_on_map(sur_vue) || self.carry_island(sur_plan) || self.carry_on_plane(sur_plan)
        {
            return;
        }
        let bougee = ancien != Some(sur_vue);
        // A drag starts beyond the threshold the settings give it.
        let seuil = f64::from(self.configuration.reglages.souris.seuil_de_glisse);
        let parti = |depuis: Point<f64, Logical>, ici: Point<f64, Logical>, seuil: f64| {
            (depuis.x - ici.x).hypot(depuis.y - ici.y) > seuil
        };
        if let Some(depuis) = self.glisse.as_ref().filter(|g| !g.partie).map(|g| g.souris) {
            let partie = if self.recul.may_click() {
                // From afar, a hand that shakes a little still clicks: the
                // glass says how far it went, not the plane behind.
                parti(
                    self.on_glass(depuis),
                    self.on_glass(sur_vue),
                    seuil.max(4.0),
                )
            } else {
                parti(depuis, sur_vue, seuil)
            };
            if !partie {
                return;
            }
            let avant = self.souris;
            self.lead_from_afar();
            let landed = self.souris != avant;
            let ici = self.mouse_or_center();
            if let Some(glisse) = &mut self.glisse {
                glisse.partie = true;
                if landed {
                    // The same place of the glass is another one of the view.
                    glisse.souris = ici;
                    return;
                }
            }
        }
        if let Some(prise) = self.prise.as_mut().filter(|p| !p.partie) {
            prise.partie = parti(prise.souris, sur_vue, seuil);
            if !prise.partie {
                return;
            }
        }
        let rang = self.mouse_output();
        let tourne = self.turns_of(rang);
        if let Some(glisse) = &mut self.glisse {
            let (dx, dy) = (glisse.souris.x - sur_vue.x, glisse.souris.y - sur_vue.y);
            let (dx, dy) = (dx * tourne.0, dy * tourne.1);
            glisse.allure.follow((dx, dy));
            glisse.souris = sur_vue;
            if self.monde.is_boundless(self.screen_on(rang)) {
                self.shift_view(rang, (dx, dy));
                return;
            }
            let [x, y] = &mut self.sorties[rang].camera;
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
        let position = sur_vue + self.mouse_view();
        let avant = ancien.map_or(position, |avant| avant + self.mouse_view());
        // What a constraint of the surface the pointer rests on leaves of
        // the move (PRO-3): a lock freezes the pointer in place, a
        // confinement keeps every axis that would leave inside. The target
        // of the move may lie outside the surface — that is the whole point
        // of a confinement — so the constraint is asked where the pointer
        // is, not where the mouse wants to go. A constraint is asleep while
        // the pointer rests outside the region it watches.
        let mut garde = Garde::Libre;
        let mut tenue: Option<(WlSurface, Point<f64, Logical>)> = None;
        if let Some(surface) = pointeur.current_focus().map(|vise| vise.surface)
            && let Some(etendue) = self.surface_extent(&surface)
        {
            let loc = etendue.loc;
            // The box of a confinement without region is the surface itself,
            // computed before the lock of the constraint: this closure holds
            // the states of the surface, and reading the geometry of the
            // surface takes the same lock.
            let boite_surface = Rectangle::new(loc, etendue.size);
            with_pointer_constraint(&surface, &pointeur, |constraint| {
                let Some(constraint) = constraint else {
                    return;
                };
                if !constraint.is_active() {
                    return;
                }
                // The constraint holds when the pointer already rests where
                // it watches: outside, it sleeps and the move goes free.
                let local = (avant - loc).to_i32_round();
                if constraint
                    .region()
                    .is_some_and(|region| !region.contains(local))
                {
                    return;
                }
                garde = match &*constraint {
                    PointerConstraint::Locked(_) => Garde::Immobilise,
                    PointerConstraint::Confined(_) => {
                        // One axis at a time: the axis that would leave the
                        // region — or, without one, the surface — keeps
                        // still.
                        let boite = match constraint.region() {
                            Some(region) if !region.rects.is_empty() => {
                                let ajoutes = region
                                    .rects
                                    .iter()
                                    .fold(None::<Rectangle<i32, Logical>>, |union, (_, rect)| {
                                        Some(match union {
                                            Some(union) => union.merge(*rect),
                                            None => *rect,
                                        })
                                    })
                                    .expect("au moins un rectangle");
                                Rectangle::new(loc + ajoutes.loc.to_f64(), ajoutes.size.to_f64())
                            }
                            _ => boite_surface,
                        };
                        Garde::Confine {
                            x: axe_libre(boite.loc.x, boite.size.w, position.x, avant.x),
                            y: axe_libre(boite.loc.y, boite.size.h, position.y, avant.y),
                        }
                    }
                };
            });
            if garde != Garde::Libre {
                tenue = Some((surface, loc));
            }
        }
        let cible = match garde {
            Garde::Libre => position,
            Garde::Immobilise => avant,
            Garde::Confine { x, y } => Point::new(
                if x { position.x } else { avant.x },
                if y { position.y } else { avant.y },
            ),
        };
        // The relative move the clients read, told before the move itself
        // (PRO-3): the one of the mouse, or the difference with the last
        // place when only places are told. The first move has no place of
        // before, and says nothing. A held pointer reads the move on its own
        // surface — a lock freezes the pointer, not the reading of the mouse.
        let ecart = ancien.map_or_else(|| Point::from((0.0, 0.0)), |avant| sur_vue - avant);
        let Pousse { ecart, brut } = self.pousse.unwrap_or(Pousse { ecart, brut: ecart });
        // A held pointer stays where it is for the next move too: without
        // it, it would slip to the edge behind the back of its holder.
        if garde != Garde::Libre && self.pousse.is_some() {
            let tenu = cible - self.mouse_view();
            self.souris = Some(tenu);
            let tenu = self.on_glass(tenu);
            if let Some(curseur) = &mut self.curseur {
                curseur.position = tenu;
            }
        }
        if garde != Garde::Libre && cible == avant {
            if ecart != Point::from((0.0, 0.0)) {
                let vise = self.pointed_at(tenue.clone());
                pointeur.relative_motion(
                    self,
                    vise,
                    &RelativeMotionEvent {
                        delta: ecart,
                        delta_unaccel: brut,
                        time: temps,
                    },
                );
            }
            pointeur.frame(self);
            return;
        }
        // An edge one can pull belongs to nobody else: neither the window
        // below nor the desktop hears of the mouse there.
        let bord = (garde == Garde::Libre && !pointeur.is_grabbed())
            .then(|| self.edge_beneath(cible))
            .flatten()
            .map(|(_, bords)| bords);
        let vise = match bord {
            Some(_) => None,
            None => self.pick_at(cible),
        };
        // Stepped back, the mouse flies over screens nobody asked to go to.
        let de_pres = self.plane_factor(self.mouse_output()) >= 1.0;
        if self.configuration.reglages.souris.suivre
            && de_pres
            && bougee
            && !pointeur.is_grabbed()
            && let Some(crate::fenetres::Viser::Fenetre(dessous)) = &vise
            && self.monde.active() != Some(dessous.numero)
            && self
                .by_number(dessous.numero)
                .is_none_or(|f| !f.jugement.sans_survol && !f.jugement.sans_clavier)
        {
            self.monde.focus_hovered(dessous.numero);
            self.de_la_main = true;
            self.arrange();
        }
        let dessous = match vise {
            Some(
                crate::fenetres::Viser::Couche(surface, loc)
                | crate::fenetres::Viser::Menu(surface, loc),
            ) => Some((surface, loc)),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => dessous.surface,
            Some(crate::fenetres::Viser::Carte) | None => None,
        };
        let focus_relatif = if garde == Garde::Libre {
            dessous.clone()
        } else {
            tenue.clone()
        };
        if ecart != Point::from((0.0, 0.0)) {
            let vise = self.pointed_at(focus_relatif);
            pointeur.relative_motion(
                self,
                vise,
                &RelativeMotionEvent {
                    delta: ecart,
                    delta_unaccel: brut,
                    time: temps,
                },
            );
        }
        // What the clients see of the focus: the true aim when free; the
        // surface that holds the pointer when it does — the clamp keeps the
        // pointer inside it, so it never left.
        let focus = if garde == Garde::Libre {
            dessous
        } else {
            tenue
        };
        let mouvement = MotionEvent {
            location: cible,
            serial: SERIAL_COUNTER.next_serial(),
            time: temps,
        };
        let vise = self.pointed_at(focus.clone());
        // Before the move: the surface it enters lays its own cursor.
        if bord.is_none() && std::mem::take(&mut self.sur_un_bord) {
            let siege = self.siege.clone();
            self.cursor_image(&siege, CursorImageStatus::default_named());
        }
        pointeur.motion(self, vise, &mouvement);
        // After it: the surface it left gave the cursor back.
        if let Some(bords) = bord
            && self.configuration.reglages.fenetres.curseur_des_bords
        {
            self.sur_un_bord = true;
            let siege = self.siege.clone();
            self.cursor_image(&siege, CursorImageStatus::Named(bords.cursor()));
        }
        pointeur.frame(self);
        // A constraint whose region now holds the pointer wakes up: it was
        // waiting for the pointer to come to it.
        if let Some((surface, loc)) = &focus {
            let point = (cible - *loc).to_i32_round();
            self.wake_constraint(surface, &pointeur, point);
        }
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
        let position = souris + self.mouse_view();
        let vise = match self.edge_beneath(position) {
            Some(_) => None,
            None => self.pick_at(position),
        };
        let dessous = match vise {
            Some(
                crate::fenetres::Viser::Couche(surface, _)
                | crate::fenetres::Viser::Menu(surface, _),
            ) => Some(surface),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => {
                dessous.surface.map(|(surface, _)| surface)
            }
            Some(crate::fenetres::Viser::Carte) | None => None,
        };
        if pointeur.current_location() != position
            || pointeur.current_focus().map(|vise| vise.surface) != dessous
        {
            // Already a point of the view: no lens to go through again.
            self.move_pointer_vu(souris, InputTime::now());
        }
    }

    /// A button of the mouse moves.
    pub fn button(&mut self, bouton: u32, etat: ButtonState, temps: InputTime) {
        self.note_activity();
        let capture = self.inputs_captured();
        if self.verrouille {
            // While locked, a click goes to the lock under the mouse, or
            // nowhere: no shortcut, no activation.
            self.refresh_locked_pointer();
            self.recul.forget_press();
            self.forget_map();
            self.ilot_tenu = None;
            if let Some(pointeur) = self.siege.get_pointer() {
                let clic = ButtonEvent {
                    button: bouton,
                    state: etat,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: temps,
                };
                pointeur.button(self, &clic);
                pointeur.frame(self);
            }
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
        // The map of the plane takes its presses whole, binds included: what
        // it covers does not hear of them.
        if enfonce
            && !capture
            && !pointeur.is_grabbed()
            && self.press_on_map(bouton, self.mouse_or_center())
        {
            return;
        }
        if !enfonce && self.release_map(bouton) {
            return;
        }
        let avale = self.trigger(bouton, Touche::Bouton(bouton), enfonce, modificateurs);
        if !enfonce {
            // The gestures of the session end whatever the capture holds:
            // a grab kept past the capture would hold the pointer forever.
            self.release_grab(bouton);
            if self.release_island(bouton) || self.release_on_plane(bouton) {
                return;
            }
            // The release of a press the title band took (REN-2): ours,
            // both sides — the client never hears either, the way hyprbars
            // cancels the down it took.
            if let Some(suivie) = self
                .fenetres
                .iter_mut()
                .find(|f| f.barre_tenue == Some(bouton))
            {
                suivie.barre_tenue = None;
                let onglet = suivie.onglet_au_milieu.take();
                if let Some((membre, depuis)) = onglet.filter(|_| bouton == BOUTON_MILIEU)
                    && depuis == self.mouse_or_center()
                    && let Some(membre) = self.by_number(membre)
                {
                    membre.ask_close();
                }
                return;
            }
        }
        if capture {
            // The capture holds the buttons too (ENT-3): they would reach
            // the capture client over EIS, the clicks of the session stop
            // there.
            return;
        }
        if avale {
            return;
        }
        if enfonce && !pointeur.is_grabbed() && self.press_on_island(bouton) {
            return;
        }
        if enfonce
            && bouton == BOUTON_GAUCHE
            && !pointeur.is_grabbed()
            && self.pull_edge(pointeur.current_location(), bouton)
        {
            return;
        }
        if enfonce
            && !pointeur.is_grabbed()
            && self.bar_beneath(pointeur.current_location()).is_none()
            && self.press_on_plane(bouton, pointeur.current_location())
        {
            return;
        }
        if enfonce
            && !pointeur.is_grabbed()
            && let Some(vise) = self.pick_at(pointeur.current_location())
        {
            self.activate_aim(&vise, bouton == BOUTON_GAUCHE);
            // A click in the title band (REN-2) is ours: it closes, it
            // covers, or it takes the window — and stays ours.
            if let crate::fenetres::Viser::Fenetre(dessous) = &vise
                && dessous.bande
                && self.geste_barre(dessous.numero, bouton)
            {
                if let Some(suivie) = self.by_number(dessous.numero) {
                    suivie.barre_tenue = Some(bouton);
                }
                return;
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
        if enfonce {
            self.hand_pointer_back();
        }
    }

    /// A press on this, by the mouse or a finger, gives it the keyboard.
    pub(crate) fn activate_aim(&mut self, vise: &crate::fenetres::Viser, reveiller: bool) {
        match vise {
            crate::fenetres::Viser::Fenetre(dessous) => {
                // A click on a window is a deliberate activation: a layer
                // that held the keyboard gives it back.
                self.clavier_de_couche = None;
                self.monde.focus(dessous.numero);
                self.de_la_main = true;
                self.arrange();
                // On the image of a sleeping window (DRI-5), the click
                // starts its program again.
                if reveiller && self.veilleuses.iter().any(|v| v.numero == dessous.numero) {
                    self.perform(&Action::Reveiller(Cible::Numero(dessous.numero.0)));
                }
            }
            // The menu of an X11 program is its own business.
            crate::fenetres::Viser::Menu(..) | crate::fenetres::Viser::Carte => {}
            // An interactive layer (open panel, assistant) takes the
            // keyboard when clicked, and keeps it: a rearrangement must
            // not take it back from it. A mute background does not have it.
            crate::fenetres::Viser::Couche(surface, _) => {
                if self.layer_wants_keyboard(surface)
                    && let Some(clavier) = self.siege.get_keyboard()
                    && !clavier.is_grabbed()
                {
                    self.clavier_de_couche = Some((surface.clone(), self.monde.active()));
                    let surface = Some(surface.clone());
                    clavier.set_focus(self, surface, SERIAL_COUNTER.next_serial());
                }
            }
        }
    }

    /// A press in the title band of this window (REN-2), the way hyprbars
    /// takes its own (handleDownEvent): on a button, the gesture of the
    /// button; on a second press within the double click, the window is
    /// covered maximized, or brought back; elsewhere the press arms the
    /// drag of the window, which the moves of the mouse carry. The press
    /// never reaches the client. True when the band took it.
    fn geste_barre(&mut self, numero: kinesis_core::Fenetre, bouton: u32) -> bool {
        let (place, onglets) = {
            let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero) else {
                return false;
            };
            let Some(place) = suivie.place else {
                return false;
            };
            (place, suivie.onglets.clone())
        };
        let echelle = self.sorties[self.mouse_output()].echelle();
        let point = (self.mouse_or_center() + self.mouse_view())
            .to_physical_precise_round(Scale::from(echelle));
        // The strip of tabs of a group (REN-2 bis): a press on the cell of a
        // member shows it, the way the bar of Hyprland switches to the tab
        // it took (onMouseButton) — the keyboard goes with it, the cycle
        // commands do the same (FEN-3). The visible one does not move. The
        // press stays ours: no click of it reaches a client.
        if !onglets.membres.is_empty()
            && let Some(bande) = crate::decor::bande_onglets_de(&place, &onglets, echelle)
            && bande.place.contains(point)
        {
            if bouton == BOUTON_MILIEU {
                // It closes the window of the tab, if it is let go there.
                let membre = crate::decor::onglet_sous(&bande, point)
                    .and_then(|rang| onglets.membres.get(rang).copied())
                    .filter(|_| onglets.bande.fermer_au_milieu);
                let souris = self.mouse_or_center();
                if let Some(suivie) = self.by_number(numero) {
                    suivie.onglet_au_milieu = membre.map(|membre| (membre, souris));
                }
                return true;
            }
            if let Some(rang) = crate::decor::onglet_sous(&bande, point)
                && let Some(membre) = onglets.membres.get(rang)
                && *membre != numero
            {
                // The rank of the tab, counted from one, the way
                // `set_group_active` asks it.
                self.monde.set_group_active(numero, rang + 1);
                self.arrange();
            }
            return true;
        }
        let Some(bande) =
            crate::decor::bande_de(&place, &self.configuration.reglages.decor.barre, echelle)
        else {
            return false;
        };
        if !bande.place.contains(point) {
            return false;
        }
        // On a button: its gesture, on the window it stands on — the one
        // the click just activated.
        if let Some(bouton_barre) = crate::decor::bouton_sous(&bande, point) {
            match bouton_barre {
                crate::reglages::BoutonBarre::Fermer => {
                    self.perform(&Action::Fermer(Cible::Numero(numero.0)));
                }
                crate::reglages::BoutonBarre::Maximiser => {
                    self.couvre_barre(numero, Plein::Maximise);
                }
                crate::reglages::BoutonBarre::PleinEcran => {
                    self.couvre_barre(numero, Plein::Entier);
                }
                crate::reglages::BoutonBarre::Reduire => {
                    // It speaks of the active window: the click just made
                    // this one so.
                    let commande = self
                        .configuration
                        .reglages
                        .decor
                        .barre
                        .commande_reduire
                        .clone();
                    self.perform(&Action::Lancer(commande, Vec::new()));
                }
            }
            return true;
        }
        // A second press in the band within the double click: maximized, or
        // back — the command hyprbars' own example puts behind its double
        // click (`fullscreen 1`).
        let maintenant = Instant::now();
        let deja = self
            .fenetres
            .iter()
            .find(|f| f.numero == numero)
            .and_then(|f| f.barre_clic)
            .is_some_and(|dernier| maintenant.duration_since(dernier) < DOUBLE_CLIC);
        if deja {
            if let Some(suivie) = self.by_number(numero) {
                suivie.barre_clic = None;
            }
            self.couvre_barre(numero, Plein::Maximise);
            return true;
        }
        if let Some(suivie) = self.by_number(numero) {
            suivie.barre_clic = Some(maintenant);
        }
        // Elsewhere in the band: the window goes with the mouse, the same
        // gesture a drag bind holds (hyprbars begins its own at the first
        // move; the prise does the same, the first move carrying it).
        self.grab(Prise::Fenetre, bouton);
        true
    }

    /// Covers the screen with this window, or uncovers it, when it is the
    /// active one — the double click and the buttons of the band.
    fn couvre_barre(&mut self, numero: kinesis_core::Fenetre, plein: Plein) {
        if self.monde.active() == Some(numero) {
            self.perform(&Action::Couvrir(plein, Bascule::Inverser));
        }
    }

    /// The wheel or the touchpad scrolls.
    pub fn wheel(&mut self, trame: AxisFrame) {
        self.note_activity();
        let capture = self.inputs_captured();
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        if self.verrouille {
            // While locked, scrolling goes where a click does.
            self.refresh_locked_pointer();
            pointeur.axis(self, trame);
            pointeur.frame(self);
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
            let sous_mode = self.sous_mode.clone();
            let frappe = Frappe {
                touche,
                enfoncee: true,
                modificateurs,
                sous_mode: &sous_mode,
            };
            let raccourcis = &self.configuration.raccourcis;
            let reponse = self.frappes.respond(raccourcis, &frappe, None, false);
            let garde = |numero: &u64| {
                let raccourci = raccourcis.iter().find(|r| r.numero == *numero);
                raccourci.is_some_and(|r| !r.options.transmet)
            };
            let avalee = reponse.retenue || reponse.joues.iter().any(garde);
            let recente = self.molette.is_some_and(|m| m.elapsed() < ENTRE_DEUX_CRANS);
            if !reponse.joues.is_empty() && !recente {
                self.molette = Some(Instant::now());
                self.stop_repeat();
                self.run_shortcuts(&reponse.joues, touche, false);
                if trame.source == Some(AxisSource::Finger) {
                    // Fingers send many small moves: nothing they play is
                    // played at each.
                    self.molette = Some(Instant::now());
                }
            }
            if avalee {
                return;
            }
        }
        if capture {
            // The capture holds the wheel too (ENT-3).
            return;
        }
        if self.wheel_on_tabs(&trame) {
            return;
        }
        pointeur.axis(self, trame);
        pointeur.frame(self);
    }

    /// The strip of tabs under the mouse: the visible window of its group,
    /// the strip, and the point, in pixels of the screen.
    fn tabs_beneath(
        &self,
        sauf: Option<kinesis_core::Fenetre>,
    ) -> Option<(
        kinesis_core::Fenetre,
        crate::decor::BandeOnglets,
        Point<i32, Physical>,
    )> {
        let point = self.mouse_or_center() + self.mouse_view();
        let (dessous, _) = self.window_beneath_but(point, sauf)?;
        let suivie = self.fenetres.iter().find(|f| f.numero == dessous.numero)?;
        let echelle = self.scale();
        let bande = crate::decor::bande_onglets_de(&suivie.place?, &suivie.onglets, echelle)
            .filter(|_| dessous.bande)?;
        let point = point.to_physical_precise_round(Scale::from(echelle));
        Some((dessous.numero, bande, point))
    }

    /// The wheel over a strip of tabs shows the next or the previous one.
    /// False, the turn is for somebody else.
    fn wheel_on_tabs(&mut self, trame: &AxisFrame) -> bool {
        let (x, y) = trame.axis;
        let sens = if y == 0.0 { x } else { y };
        if sens == 0.0 || !self.configuration.reglages.groupes.bande.molette {
            return false;
        }
        let point = self.mouse_or_center() + self.mouse_view();
        if !matches!(self.pick_at(point), Some(crate::fenetres::Viser::Fenetre(d)) if d.bande) {
            return false;
        }
        let Some((numero, ..)) = self.tabs_beneath(None) else {
            return false;
        };
        // The fingers send many small moves where the wheel sends one.
        let doigts = trame.source == Some(AxisSource::Finger);
        if doigts && self.molette.is_some_and(|m| m.elapsed() < ENTRE_DEUX_CRANS) {
            return true;
        }
        self.molette = Some(Instant::now());
        self.monde.cycle_group(numero, sens > 0.0);
        self.arrange();
        true
    }

    /// A window let go over a group enters it, the way the settings of the
    /// groups allow. False, it stays where it was let go.
    fn drop_into_group(&mut self, prise: &FenetrePrise) -> bool {
        let reglage = self.configuration.reglages.groupes.clone();
        let numero = prise.numero;
        let groupe = !self.monde.group_of_anywhere(numero).is_empty();
        let refusee = self
            .fenetres
            .iter()
            .find(|f| f.numero == numero)
            .is_none_or(|f| {
                f.jugement
                    .groupe
                    .contains(&crate::regles::GroupeRegle::Refusee)
            });
        if reglage.glisser == 0 || refusee || (groupe && !reglage.fondre) {
            return false;
        }
        let bande = self.tabs_beneath(Some(numero));
        let cible = match &bande {
            Some((cible, ..)) => *cible,
            None => {
                let point = self.mouse_or_center() + self.mouse_view();
                match self.window_beneath_but(point, Some(numero)) {
                    Some((dessous, _)) => dessous.numero,
                    None => return false,
                }
            }
        };
        // Only a window that was a tile enters a tiled group.
        let flottante_en_rangee = !prise.rangee && !self.is_floating(cible);
        let rang = match bande {
            Some((_, bande, point)) => {
                if (groupe && !reglage.fondre_sur_la_bande)
                    || (flottante_en_rangee && !reglage.flottante_sur_la_bande)
                {
                    return false;
                }
                let empilee = reglage.bande.empilee;
                Some(crate::decor::rang_lache(&bande, point, empilee))
            }
            None if reglage.glisser != 1 || flottante_en_rangee => return false,
            None => None,
        };
        self.monde.merge_into(numero, cible, rang)
    }

    /// The hand leads the view, as long as it holds this button.
    pub fn take_view(&mut self, bouton: u32, partie: bool) {
        let rang = self.mouse_output();
        if self.monde.is_boundless(self.screen_on(rang)) {
            self.free_plane(rang);
        }
        self.glisse = Some(Glisse {
            bouton,
            souris: self.mouse_or_center(),
            allure: Allure::new(),
            partie,
        });
    }

    /// Takes the view, or the window under the mouse. On the plane without an
    /// edge, what holds no window holds the view.
    fn grab(&mut self, sorte: Prise, bouton: u32) {
        let pointeur = self.siege.get_pointer();
        if pointeur.is_some_and(|pointeur| pointeur.is_grabbed()) {
            return;
        }
        let souris = self.mouse_or_center();
        let seuil = self.configuration.reglages.souris.seuil_de_glisse;
        if sorte == Prise::Vue {
            self.take_view(bouton, seuil == 0);
            return;
        }
        let point = souris + self.mouse_view();
        let Some(mut dessous) = self.beneath(point) else {
            let sans_bord = self.monde.is_boundless(self.screen_on(self.mouse_output()));
            if sorte == Prise::Fenetre && sans_bord && self.only_plane_at(point) {
                self.take_view(bouton, seuil == 0);
            }
            return;
        };
        self.monde.focus(dessous.numero);
        self.de_la_main = true;
        self.arrange();
        // Taken by its tab, a window leaves its group.
        if sorte == Prise::Fenetre
            && let Some((numero, bande, point)) = self.tabs_beneath(None)
            && let Some(rang) = crate::decor::onglet_sous(&bande, point)
        {
            let membres = self.monde.group_of_anywhere(numero);
            if let Some(membre) = membres.get(rang).copied().filter(|_| membres.len() > 1) {
                self.note_group_sizes(numero);
                let place = self.mouse_on_screen();
                self.monde.move_out_of_group(membre, None, place);
                self.monde.focus(membre);
                self.de_la_main = true;
                self.arrange();
                dessous.numero = membre;
            }
        }
        let Some(place) = self.active_window().and_then(|suivie| suivie.place) else {
            return;
        };
        let seule = sorte == Prise::Ilot && self.monde.island_of(dessous.numero).is_none();
        if matches!(place.etat, Etat::Pleine(_)) || seule {
            return;
        }
        self.impose_size();
        self.prise = Some(FenetrePrise {
            numero: dessous.numero,
            bouton,
            sorte,
            souris,
            coin: nearest_corner(place.boite, point),
            axes: (1.0, 1.0),
            rangee: place.etat == Etat::Rangee,
            retenue: (0.0, 0.0),
            partie: seuil == 0,
            depuis: None,
        });
    }

    /// A program has its window carried (`xdg_toplevel.move`): it draws its
    /// own title bar. Or resized by these edges (`xdg_toplevel.resize`): it
    /// draws its own frame. Like Hyprland, only by the button held in it.
    pub fn carry_for_client(&mut self, surface: &WlSurface, serie: Serial, bords: Option<Bords>) {
        let pointeur = self.siege.get_pointer().filter(|p| p.has_grab(serie));
        let Some(depart) = pointeur.and_then(|p| p.grab_start_data()) else {
            return;
        };
        let chez_lui = depart
            .focus
            .is_some_and(|(vise, _)| vise.surface.id().same_client_as(&surface.id()));
        let numero = self.by_surface(surface).map(|suivie| suivie.numero);
        let Some(numero) = numero.filter(|_| chez_lui) else {
            return;
        };
        if self.glisse.is_some() || self.prise.is_some() {
            return;
        }
        self.monde.focus(numero);
        self.de_la_main = true;
        self.arrange();
        let place = self.active_window().and_then(|suivie| suivie.place);
        let Some(place) = place.filter(|place| !matches!(place.etat, Etat::Pleine(_))) else {
            return;
        };
        let souris = self.mouse_or_center();
        let (sorte, (coin, axes)) = match bords {
            Some(bords) => (Prise::Coin, bords.pull()),
            None => {
                let coin = nearest_corner(place.boite, souris + self.mouse_view());
                (Prise::Fenetre, (coin, (1.0, 1.0)))
            }
        };
        self.impose_size();
        self.prise = Some(FenetrePrise {
            numero,
            bouton: depart.button,
            sorte,
            souris,
            coin,
            axes,
            rangee: place.etat == Etat::Rangee,
            retenue: (0.0, 0.0),
            // The client waited for its own threshold.
            partie: true,
            depuis: None,
        });
    }

    /// The left button takes a window by its edge. True when it did: the
    /// press is ours, no client hears of it.
    fn pull_edge(&mut self, point: Point<f64, Logical>, bouton: u32) -> bool {
        let Some((numero, bords)) = self.edge_beneath(point) else {
            return false;
        };
        self.clavier_de_couche = None;
        self.monde.focus(numero);
        self.de_la_main = true;
        self.arrange();
        let Some(place) = self.active_window().and_then(|suivie| suivie.place) else {
            return false;
        };
        let (coin, axes) = bords.pull();
        self.impose_size();
        self.prise = Some(FenetrePrise {
            numero,
            bouton,
            sorte: Prise::Coin,
            souris: self.mouse_or_center(),
            coin,
            axes,
            rangee: place.etat == Etat::Rangee,
            retenue: (0.0, 0.0),
            // An edge has no click to tell from a drag.
            partie: true,
            depuis: None,
        });
        if let Some(suivie) = self.by_number(numero) {
            suivie.barre_tenue = Some(bouton);
        }
        true
    }

    /// The window the mouse carries, once it left its place.
    pub fn carried(&self) -> Option<kinesis_core::Fenetre> {
        let prise = self.prise.as_ref()?;
        (prise.sorte == Prise::Fenetre
            && prise.partie
            && self.monde.active() == Some(prise.numero)
            && self.is_floating(prise.numero))
        .then_some(prise.numero)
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
            let (x, y) = prise.axes;
            self.monde
                .resize((delta.x * x, delta.y * y), Some(prise.coin));
        } else if prise.sorte == Prise::Ilot {
            self.drag_island(&mut prise, (delta.x, delta.y));
        } else {
            let place = self.active_window().and_then(|suivie| suivie.place);
            if place.is_some_and(|place| place.etat == Etat::Rangee) {
                self.detach_tile(prise.souris);
            }
            if self.magnet_silenced() {
                let (dx, dy) = std::mem::take(&mut prise.retenue);
                self.monde.push((delta.x - dx, delta.y - dy));
            } else {
                let vue = self.seen_of_screen();
                prise.retenue = self.monde.drag((delta.x, delta.y), prise.retenue, &vue);
            }
        }
        prise.souris = souris;
        self.prise = Some(prise);
        self.arrange();
        self.watch_carried();
    }

    /// The mouse moved by so much, a whole island in hand.
    fn drag_island(&mut self, prise: &mut FenetrePrise, (dx, dy): (f64, f64)) {
        let Some((nom, _)) = self.monde.island_of(prise.numero) else {
            return;
        };
        let muet = self.magnet_silenced();
        let (rx, ry) = prise.retenue;
        prise.retenue = if muet {
            let pas = (dx - rx, dy - ry);
            let _ = self.monde.island(&GesteIlot::Deplacer(Some(nom), pas));
            (0.0, 0.0)
        } else {
            let vue = self.seen_of_screen();
            self.monde.drag_island(&nom, (dx, dy), prise.retenue, &vue)
        };
    }

    /// True while the modifiers that silence the magnet of the free plan are
    /// held.
    pub(crate) fn magnet_silenced(&self) -> bool {
        let voulus = Modificateurs::from_text(&self.configuration.reglages.libre.sans_aimant);
        self.read_modifiers().include(voulus)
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
        let point = souris + self.mouse_view();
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
        if let Some(glisse) = self.glisse.take_if(|glisse| glisse.bouton == bouton)
            && !self.recul.may_click()
        {
            self.release_view(self.mouse_output(), glisse.allure.released());
        }
        if let Some(prise) = self.prise.take_if(|prise| prise.bouton == bouton) {
            let place = self.active_window().and_then(|suivie| suivie.place);
            let encore = self.monde.active() == Some(prise.numero);
            let lachee = prise.sorte == Prise::Fenetre
                && prise.partie
                && place.is_some_and(|place| place.etat == Etat::Flottante);
            let venue = encore && lachee && self.comes_from_elsewhere(&prise);
            if prise.rangee {
                // Let go over a free plan, it floats there like the others.
                self.monde.set_matter_of_course(prise.numero, true);
            }
            // Its island came along: it was not that window one brought.
            let menait = self.monde.island_of(prise.numero);
            let menait = menait.is_some_and(|(_, range)| range);
            if encore && lachee && !menait && self.drop_into_group(&prise) {
                // The group gave it a place.
            } else if venue {
                self.settle_beside(prise.numero);
            } else if encore
                && prise.rangee
                && place.is_some_and(|place| place.etat == Etat::Flottante)
            {
                let souris = self.mouse_on_screen();
                self.monde.toggle_float((0.0, 0.0), souris);
            }
            self.arrange();
        }
    }
}
