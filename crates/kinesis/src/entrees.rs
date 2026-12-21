//! Le clavier et la souris : les raccourcis de Kinesis, puis les clients.

use std::time::{Duration, Instant};

use kinesis_core::Etat;
use kinesis_core::tuiles::Coin;
use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, Layout, XkbConfig};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::etat::{FenetrePrise, Glisse, Kinesis, Tenue};
use crate::hl::{Action, Cible, Prise};
use crate::raccourcis::{self, Cran, Frappe, Modificateurs, Touche};
use crate::reglages::Clavier;

/// Le code evdev du bouton gauche.
pub const BOUTON_GAUCHE: u32 = 0x110;

/// Sous ce délai, la molette ne rejoue pas de raccourci : celui d'Hyprland.
const ENTRE_DEUX_CRANS: Duration = Duration::from_millis(300);

/// La console que demande Ctrl + Alt + F1 à F12. Aucune configuration ne prend
/// ces touches : c'est la sortie de secours.
fn console(symbole: Keysym, modificateurs: Modificateurs) -> Option<u32> {
    let numero = symbole.raw().wrapping_sub(Keysym::F1.raw());
    (numero < 12 && modificateurs.menent_a_une_console()).then_some(numero + 1)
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
        self.activite();
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        self.cesser_de_repeter();
        // Avant cette touche : Super ne fait pas partie de ses propres
        // modificateurs quand on l'enfonce.
        let modificateurs = self.modificateurs();
        let symbole = clavier.with_xkb_state(self, |xkb| {
            let xkb = xkb.xkb().lock().ok()?;
            let symboles = xkb.raw_syms_for_key_in_layout(code, Layout(0));
            symboles.first().copied()
        });
        let symbole = symbole.unwrap_or_default();
        let enfoncee = etat == KeyState::Pressed;
        let avalee = if let Some(numero) = console(symbole, modificateurs) {
            if enfoncee && let Some(acces) = &self.acces {
                acces.changer_de_console(numero);
            }
            true
        } else {
            let touche = Touche::Clavier {
                code: code.raw(),
                symbole,
            };
            self.declencher(code.raw(), touche, enfoncee, modificateurs)
        };
        self.transmettre(code, etat, temps, avalee);
    }

    /// Le clavier suit cette touche ; le client aussi, si elle n'est pas
    /// avalée.
    fn transmettre(&mut self, code: Keycode, etat: KeyState, temps: InputTime, avalee: bool) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        let serie = SERIAL_COUNTER.next_serial();
        clavier.input::<(), _>(self, code, etat, serie, temps, |_, _, _| {
            if avalee {
                FilterResult::Intercept(())
            } else {
                FilterResult::Forward
            }
        });
    }

    /// Joue les raccourcis d'une touche ou d'un bouton, et dit s'il faut le
    /// cacher au client. `cle` l'identifie jusqu'à son relâchement.
    fn declencher(
        &mut self,
        cle: u32,
        touche: Touche,
        enfoncee: bool,
        modificateurs: Modificateurs,
    ) -> bool {
        let avant = self.tenues.remove(&cle);
        // Un relâchement se cherche comme on cherchait à l'appui.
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
            accompagnee: self.tenues.values().any(|t| t.touche.est_ordinaire()),
        };
        let raccourcis = &self.configuration.raccourcis;
        let (numeros, retenue) = raccourcis::repondre(raccourcis, &frappe);
        // Une touche fait souvent taire les raccourcis de celles déjà tenues :
        // lâcher Entrée après Super + Entrée + A ne joue rien de plus.
        let mut tenues: Vec<_> = self.tenues.values().map(|tenue| tenue.touche).collect();
        tenues.push(touche);
        let muettes = !enfoncee || retenue || raccourcis::fait_taire(raccourcis, &frappe, &tenues);
        if enfoncee {
            let tenue = Tenue {
                touche,
                modificateurs,
                sous_mode: sous_mode.clone(),
                avalee: retenue,
            };
            self.tenues.insert(cle, tenue);
        }
        self.jouer_les_raccourcis(&numeros, touche, enfoncee);
        // Un relâchement suit le sort de l'appui : le client voit les deux, ou
        // aucun.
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

    fn jouer_les_raccourcis(&mut self, numeros: &[u64], touche: Touche, enfoncee: bool) {
        let mut repetees = Vec::new();
        for numero in numeros {
            // Le précédent a pu retirer celui-ci, ou relire la configuration.
            let mut raccourcis = self.configuration.raccourcis.iter();
            let Some(raccourci) = raccourcis.find(|r| r.numero == *numero) else {
                continue;
            };
            let action = raccourci.action.clone();
            if raccourci.options.repete && enfoncee {
                repetees.push(action.clone());
            }
            // Certains sous-modes ne servent qu'une fois. Un raccourci qui vaut
            // partout n'en fait pas sortir si on n'y était pas.
            let sous_modes = &self.configuration.sous_modes;
            let retour = Some(&raccourci.sous_mode).filter(|nom| **nom == self.sous_mode);
            let retour = retour.and_then(|nom| sous_modes.get(nom)).cloned();
            let retour = retour.flatten();
            match (&action, touche) {
                (Action::Prendre(prise), Touche::Bouton(bouton)) if enfoncee => {
                    self.prendre(*prise, bouton);
                }
                _ => self.agir(&action),
            }
            if let Some(retour) = retour {
                // Défini en même temps que celui qu'on quitte.
                let _ = self.changer_de_sous_mode(&retour);
            }
        }
        self.repeter(repetees);
    }

    /// Recommence ces actions tant qu'aucune touche ne bouge.
    fn repeter(&mut self, actions: Vec<Action>) {
        let clavier = &self.configuration.reglages.clavier;
        if actions.is_empty() || clavier.cadence == 0 {
            return;
        }
        let attente = Duration::from_millis(clavier.delai.into());
        let periode = Duration::from_secs(1) / u32::from(clavier.cadence);
        let source = Timer::from_duration(attente);
        let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
            for action in &actions {
                kinesis.agir(action);
            }
            TimeoutAction::ToDuration(periode)
        });
        self.cesser_de_repeter();
        self.repetition = jeton.ok();
    }

    pub fn cesser_de_repeter(&mut self) {
        if let Some(jeton) = self.repetition.take() {
            self.boucle.remove(jeton);
        }
    }

    /// Donne au clavier la disposition des réglages. Si elle est fausse, il
    /// garde la sienne.
    pub fn regler_le_clavier(&mut self, avant: &Clavier) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        let voulu = self.configuration.reglages.clavier.clone();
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
        if disposition(&voulu) != disposition(avant) {
            let configuration = XkbConfig {
                rules: &voulu.regles,
                model: &voulu.modele,
                layout: &voulu.disposition,
                variant: &voulu.variante,
                options: (!voulu.options.is_empty()).then(|| voulu.options.clone()),
            };
            if clavier.set_xkb_config(self, configuration).is_err() {
                let nom = [voulu.disposition, voulu.variante].join(" ");
                self.annoncer(Some(format!("disposition de clavier inconnue : {nom}")));
            }
        }
        if voulu.verr_num && !avant.verr_num {
            let mut etat = clavier.modifier_state();
            etat.num_lock = true;
            clavier.set_modifier_state(etat);
        }
    }

    fn modificateurs(&self) -> Modificateurs {
        let clavier = self.siege.get_keyboard();
        clavier.map_or_else(Modificateurs::default, |clavier| {
            Modificateurs::from(&clavier.modifier_state())
        })
    }

    /// Lâche toutes les touches : le clavier est parti ailleurs.
    pub fn lacher(&mut self) {
        let Some(clavier) = self.siege.get_keyboard() else {
            return;
        };
        self.cesser_de_repeter();
        self.masquees.clear();
        let tenues = std::mem::take(&mut self.tenues);
        // Personne n'a relâché ces touches : aucun raccourci ne part.
        for touche in clavier.pressed_keys() {
            let avalee = tenues.get(&touche.raw()).is_some_and(|tenue| tenue.avalee);
            self.transmettre(touche, KeyState::Released, InputTime::now(), avalee);
        }
    }

    /// La souris va à cette position de la vue.
    pub fn souris(&mut self, sur_vue: Point<f64, Logical>, temps: InputTime) {
        let bougee = self.souris.replace(sur_vue) != Some(sur_vue);
        if bougee {
            self.activite();
        }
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
        if self.prise.is_some() {
            self.tirer(sur_vue);
            return;
        }
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let position = sur_vue + self.vue();
        let vise = self.viser(position);
        if self.configuration.reglages.souris.suivre
            && bougee
            && !pointeur.is_grabbed()
            && let Some(crate::fenetres::Viser::Fenetre(dessous)) = &vise
            && self.monde.active() != Some(dessous.numero)
            && self
                .par_numero(dessous.numero)
                .is_none_or(|f| !f.jugement.sans_survol && !f.jugement.sans_clavier)
        {
            self.monde.survoler(dessous.numero);
            self.arranger();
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

    /// La scène a bougé sous une souris immobile : elle touche autre chose.
    pub fn recaler_la_souris(&mut self) {
        let (Some(pointeur), Some(souris)) = (self.siege.get_pointer(), self.souris) else {
            return;
        };
        if self.glisse.is_some() || self.prise.is_some() || pointeur.is_grabbed() {
            return;
        }
        let position = souris + self.vue();
        let dessous = match self.viser(position) {
            Some(crate::fenetres::Viser::Couche(surface, _)) => Some(surface),
            Some(crate::fenetres::Viser::Fenetre(dessous)) => {
                dessous.surface.map(|(surface, _)| surface)
            }
            None => None,
        };
        if pointeur.current_location() != position || pointeur.current_focus() != dessous {
            self.souris(souris, InputTime::now());
        }
    }

    /// Un bouton de la souris bouge.
    pub fn bouton(&mut self, bouton: u32, etat: ButtonState, temps: InputTime) {
        self.activite();
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let enfonce = etat == ButtonState::Pressed;
        let modificateurs = self.modificateurs();
        if enfonce && self.a_tuer {
            // `hyprctl kill` : ce clic désigne un programme à arrêter. Hors
            // d'une fenêtre, il y renonce.
            self.a_tuer = false;
            if let Some(dessous) = self.dessous(pointeur.current_location()) {
                self.agir(&Action::Signaler(Cible::Numero(dessous.numero.0), 9));
            }
            return;
        }
        let avale = self.declencher(bouton, Touche::Bouton(bouton), enfonce, modificateurs);
        if !enfonce {
            self.lacher_la_prise(bouton);
        }
        if avale {
            return;
        }
        if enfonce
            && !pointeur.is_grabbed()
            && let Some(vise) = self.viser(pointeur.current_location())
        {
            match vise {
                crate::fenetres::Viser::Fenetre(dessous) => {
                    // Un clic sur une fenêtre est une activation délibérée :
                    // une couche qui tenait le clavier le rend.
                    self.clavier_de_couche = None;
                    self.monde.activer(dessous.numero);
                    self.arranger();
                }
                // Une couche interactive (panneau ouvert, assistant) prend le
                // clavier quand on la clique, et le garde : un réarrangement
                // ne doit pas le lui reprendre. Un fond muet ne l'a pas.
                crate::fenetres::Viser::Couche(surface, _) => {
                    if self.couche_veut_le_clavier(&surface)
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

    /// La molette ou le pavé tactile fait défiler.
    pub fn molette(&mut self, trame: AxisFrame) {
        self.activite();
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let cran = match trame.axis {
            (_, y) if y < 0.0 => Some(Cran::Haut),
            (_, y) if y > 0.0 => Some(Cran::Bas),
            (x, _) if x < 0.0 => Some(Cran::Gauche),
            (x, _) if x > 0.0 => Some(Cran::Droite),
            _ => None,
        };
        if let Some(cran) = cran {
            let modificateurs = self.modificateurs();
            let touche = Touche::Molette(cran);
            let frappe = Frappe {
                touche,
                enfoncee: true,
                modificateurs,
                sous_mode: &self.sous_mode,
                masquees: &[],
                accompagnee: false,
            };
            let (numeros, avalee) = raccourcis::repondre(&self.configuration.raccourcis, &frappe);
            let recente = self.molette.is_some_and(|m| m.elapsed() < ENTRE_DEUX_CRANS);
            if !numeros.is_empty() && !recente {
                self.molette = Some(Instant::now());
                self.jouer_les_raccourcis(&numeros, touche, false);
            }
            if avalee {
                return;
            }
        }
        pointeur.axis(self, trame);
        pointeur.frame(self);
    }

    /// Prend la vue, ou la fenêtre sous la souris.
    fn prendre(&mut self, sorte: Prise, bouton: u32) {
        let pointeur = self.siege.get_pointer();
        if pointeur.is_some_and(|pointeur| pointeur.is_grabbed()) {
            return;
        }
        let souris = self.souris_ou_milieu();
        if sorte == Prise::Vue {
            self.glisse = Some(Glisse {
                bouton,
                souris,
                instant: Instant::now(),
                vitesse: (0.0, 0.0),
            });
            return;
        }
        let point = souris + self.vue();
        let Some(dessous) = self.dessous(point) else {
            return;
        };
        self.monde.activer(dessous.numero);
        self.arranger();
        let Some(place) = self.active().and_then(|suivie| suivie.place) else {
            return;
        };
        if matches!(place.etat, Etat::Pleine(_)) {
            return;
        }
        let milieu = place.boite.to_f64().loc + place.boite.size.to_f64().downscale(2.0).to_point();
        self.imposer_la_taille();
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

    /// La souris a bougé, une fenêtre en main.
    fn tirer(&mut self, souris: Point<f64, Logical>) {
        let Some(mut prise) = self.prise.take() else {
            return;
        };
        // Fermée, ou laissée pour une autre : il n'y a plus rien à tirer.
        if self.monde.active() != Some(prise.numero) {
            return;
        }
        let delta = souris - prise.souris;
        if prise.sorte == Prise::Coin {
            self.monde
                .redimensionner((delta.x, delta.y), Some(prise.coin));
        } else {
            let place = self.active().and_then(|suivie| suivie.place);
            if place.is_some_and(|place| place.etat == Etat::Rangee) {
                self.detacher(prise.souris);
            }
            self.monde.pousser((delta.x, delta.y));
        }
        prise.souris = souris;
        self.prise = Some(prise);
        self.arranger();
    }

    /// Une tuile qu'on emporte se met à flotter, sous la souris.
    fn detacher(&mut self, souris: Point<f64, Logical>) {
        let boite = |kinesis: &Self| {
            let place = kinesis.active().and_then(|suivie| suivie.place)?;
            Some(place.boite.to_f64())
        };
        let Some(avant) = boite(self) else {
            return;
        };
        let point = souris + self.vue();
        self.monde
            .flotter((avant.size.w, avant.size.h), self.souris_dans_l_ecran());
        self.arranger();
        let Some(apres) = boite(self) else {
            return;
        };
        // La souris garde sa place dans la fenêtre, en proportion.
        let part = |p: f64, debut: f64, longueur: f64| (p - debut) / longueur.max(1.0);
        let x = point.x - part(point.x, avant.loc.x, avant.size.w) * apres.size.w;
        let y = point.y - part(point.y, avant.loc.y, avant.size.h) * apres.size.h;
        self.monde.pousser((x - apres.loc.x, y - apres.loc.y));
    }

    fn lacher_la_prise(&mut self, bouton: u32) {
        if let Some(glisse) = self.glisse.take_if(|glisse| glisse.bouton == bouton) {
            // Souris arrêtée avant de relâcher : plus d'élan à transmettre.
            let arretee = glisse.instant.elapsed().as_millis() > 80;
            self.relacher(if arretee { (0.0, 0.0) } else { glisse.vitesse });
        }
        if let Some(prise) = self.prise.take_if(|prise| prise.bouton == bouton) {
            let place = self.active().and_then(|suivie| suivie.place);
            let encore = self.monde.active() == Some(prise.numero);
            if encore && prise.rangee && place.is_some_and(|place| place.etat == Etat::Flottante) {
                let souris = self.souris_dans_l_ecran();
                self.monde.flotter((0.0, 0.0), souris);
            }
            self.arranger();
        }
    }
}
