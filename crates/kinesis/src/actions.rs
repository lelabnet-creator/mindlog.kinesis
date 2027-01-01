//! The gestures of the compositor, whether they come from a shortcut, a timer
//! or a function of the configuration.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use kinesis_core::univers::{AU_PLUS, join};
use kinesis_core::{Ancre, Etat, Fenetre as Numero, Plein, Rect, Sens};
use rustix::process::{Pid, Signal, getpid, kill_process};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Rectangle};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::evenements::Siege;
use crate::fenetres::{Place, Suivie, fullscreen_level};
use crate::hl::{Action, Bascule, Choix, Cible, Lieu, Moniteur};
use crate::regles::{self, Motif, NOMMES};

impl Kinesis {
    /// Does this gesture. An impossible gesture is told to the journal, and
    /// that is all: a key pressed for nothing is not a breakdown.
    /// Says whether it was done.
    pub fn perform(&mut self, action: &Action) -> bool {
        let rendu = self.try_perform(action);
        if let Err(erreur) = &rendu {
            warn!("{erreur:#}");
        }
        rendu.is_ok()
    }

    /// Does this gesture, or says why it is impossible.
    pub fn try_perform(&mut self, action: &Action) -> Result<()> {
        let depuis = self.focused_output();
        match action {
            Action::Rien | Action::Prendre(_) => return Ok(()),
            Action::Fonction(numero) => {
                self.replay_function(*numero, &[]);
                return Ok(());
            }
            Action::Procedure(nom, arguments) => {
                self.play_procedure(nom, arguments);
                return Ok(());
            }
            Action::Lancer(commande, regles) => {
                let commande = ["/bin/sh", "-c", commande].map(str::to_owned);
                return self.launch(&commande, regles.clone());
            }
            // The custom event of Hyprland: `custom>>…` on the event socket,
            // the channel the portals of hyprdesk watch (ENT-3).
            Action::Evenement(donnees) => {
                self.emit_event("custom", donnees);
                return Ok(());
            }
            // The inputs go back to the session: every activation of the
            // capture ends (ENT-3).
            Action::RelacherCaptures => {
                self.force_release_input_capture();
                return Ok(());
            }
            // The screen magnifier of the accessibility, one step up or down
            // (A11Y-1). The notice says the level: a user of the lens has to
            // know where it stands.
            Action::Zoom(avant) => {
                self.zoom_step(*avant);
                return Ok(());
            }
            Action::Reculer(pas) => {
                self.plane_zoom(*pas);
                return Ok(());
            }
            Action::Atlas => {
                self.toggle_atlas();
                return Ok(());
            }
            Action::Carte(bascule) => {
                self.toggle_map(*bascule);
                return Ok(());
            }
            Action::LibererSouris => {
                self.release_pointer();
                return Ok(());
            }
            Action::SousMode(nom) => return self.switch_submode(nom),
            Action::Sur(cible, action) => {
                let visee = self.target_window(cible)?;
                let active = self.monde.active();
                let Some(visee) = visee.filter(|v| Some(*v) != active) else {
                    return self.try_perform(action);
                };
                let Some(jeton) = self.monde.aim_at(visee) else {
                    return Ok(());
                };
                // Nothing moves on screen before everything is put back.
                self.en_visee = true;
                let fait = self.try_perform(action);
                self.en_visee = false;
                self.monde.restore(jeton);
                self.arrange();
                return fait;
            }
            Action::AllerUrgente if self.urgent_window().is_some() => {
                if let Some(numero) = self.urgent_window().map(|suivie| suivie.numero) {
                    self.monde.focus(numero);
                }
            }
            Action::Revenir | Action::AllerUrgente => {
                let active = self.monde.active();
                let avant = self.recentes.iter().find(|n| Some(**n) != active);
                let avant = *avant.context("aucune fenêtre avant celle-ci")?;
                self.monde.focus(avant);
            }
            Action::Nommer(lieu, nom) => {
                let numero = self.existing_screen(lieu)?;
                if nom.is_empty() && numero < NOMMES {
                    self.noms.remove(&numero);
                } else if !nom.is_empty() {
                    self.noms.insert(numero, nom.clone());
                }
                self.rename_favorite(numero, nom);
            }
            Action::Renumeroter(lieu, voulu) => {
                let numero = self.existing_screen(lieu)?;
                if !self.renumber_screen(numero, *voulu) {
                    bail!("l'écran {voulu} existe déjà");
                }
            }
            // Not now: this gesture may come from the configuration it is
            // about to replace.
            Action::Recharger => {
                self.boucle.insert_idle(Self::reload);
                return Ok(());
            }
            Action::Allumer(voulu, moniteur) => {
                let vise = moniteur.as_ref().map(|un| self.output_of_monitor(un));
                self.set_power(*voulu, vise.transpose()?);
                return Ok(());
            }
            Action::Quitter => {
                self.arret.stop();
                return Ok(());
            }
            Action::Naviguer(sens) => {
                self.monde.navigate(*sens);
                self.bring_active();
            }
            Action::Favori(geste, nom) => self.play_favorite(*geste, nom)?,
            Action::Ilot(ordre) => self.order_island(ordre)?,
            Action::Aller(Lieu::Special(nom)) => {
                // The special workspace of the active screen: shown if it was
                // not, and left alone if it was, like `changeWorkspace`.
                if self.monde.shown_special(self.monde.active_screen()) != Some(nom.as_str()) {
                    self.montre_special(nom, Siege::ApresFocus);
                }
            }
            Action::Aller(lieu) => {
                // A change of workspace hides the special first: its own
                // windows make room behind the one one goes to.
                self.cache_special_dit();
                let numero = self.screen_number(lieu);
                match self.carried() {
                    // The hand does not let go of its window (QUO-12).
                    Some(tenue) => self.go_with(tenue, numero),
                    None => self.go_to(numero),
                }
            }
            Action::AllerACote { sens, emporter } => {
                self.cache_special_dit();
                if !self.pan_beside(*sens, *emporter) && !self.monde.go_beside(*sens, *emporter) {
                    bail!("rien de ce côté");
                }
            }
            Action::Reperer { lieu, voulu } => {
                let numero = self.existing_screen(lieu)?;
                if !self.set_landmark_here(numero, *voulu != Bascule::Oter) {
                    bail!("ce numéro n'est pas un lieu d'un plan sans bords qu'on regarde");
                }
            }
            Action::AllerMoniteur(moniteur) => {
                let rang = self.output_of_monitor(moniteur)?;
                if rang != self.focused_output() {
                    let numero = self.sorties[rang].numero;
                    self.monde.goto(numero);
                }
            }
            Action::DeplacerEcran { lieu, moniteur } => {
                let numero = match lieu {
                    Some(lieu) => self.existing_screen(lieu)?,
                    None => self.active_number(),
                };
                let rang = self.output_of_monitor(moniteur)?;
                if !self.hand_over(numero, rang) {
                    self.move_screen_to_output(numero, rang);
                }
            }
            Action::EchangerMoniteurs(un, autre) => {
                let (un, autre) = (self.output_of_monitor(un)?, self.output_of_monitor(autre)?);
                let (a, b) = (self.sorties[un].numero, self.sorties[autre].numero);
                let siens = [a, b].map(|n| self.monde.universe_of(n).is_some());
                if siens.contains(&true) {
                    // Each keeps its numbers: what they hold changes hands.
                    self.monde.exchange(a, b);
                } else {
                    self.swap_outputs(un, autre);
                }
            }
            Action::Activer(cible) => {
                if let Some(fenetre) = self.target_window(cible)? {
                    self.monde.focus(fenetre);
                    self.bring_active();
                }
            }
            Action::Deplacer(sens) => {
                if !self.move_on_plane(*sens) {
                    self.monde.move_active(*sens);
                }
            }
            Action::Echanger(sens) => self.monde.swap(*sens),
            Action::EchangerLaSuivante(avant) => {
                if let Some(active) = self.monde.active() {
                    let rangees = Some(!self.is_floating(active));
                    if let Some(autre) = self.next_window(*avant, rangees) {
                        self.monde.swap_with(autre);
                    }
                }
            }
            Action::EchangerAvec(cible) => {
                if let Some(autre) = self.target_window(cible)? {
                    self.monde.swap_with(autre);
                }
            }
            Action::Cycler { avant, rangees } => {
                if let Some(autre) = self.next_window(*avant, *rangees) {
                    self.monde.focus(autre);
                    self.bring_active();
                }
            }
            Action::Signaler(cible, signal) => {
                return self.send_signal(cible, *signal);
            }
            Action::Etiqueter(cible, mot) => {
                let visee = self.target_window(cible)?;
                if let Some(suivie) = visee.and_then(|numero| self.by_number(numero)) {
                    match mot {
                        Some(mot) => regles::apply_tag(&mut suivie.etiquettes, mot),
                        None => suivie.etiquettes.clear(),
                    }
                }
            }
            Action::Regler(cible, nom, effet) => {
                let visee = self.target_window(cible)?;
                if let Some(suivie) = visee.and_then(|numero| self.by_number(numero)) {
                    suivie.propres.retain(|(autre, _)| autre != nom);
                    let effet = effet.clone().map(|effet| (nom.clone(), effet));
                    suivie.propres.extend(effet);
                }
            }
            Action::Pseudo(bascule) => {
                let active = self.monde.active();
                if let Some(suivie) = active.and_then(|numero| self.by_number(numero))
                    && bascule.should_change(suivie.pseudo.is_some())
                {
                    // The size is chosen from the one of its tile.
                    suivie.pseudo = suivie.pseudo.is_none().then(Default::default);
                }
            }
            Action::EtatPlein(montre, dit, bascule) => {
                let voulu = match montre {
                    0 => None,
                    1 => Some(Plein::Maximise),
                    _ => Some(Plein::Entier),
                };
                let Some((numero, etat)) = self
                    .active_window()
                    .and_then(|f| Some((f.numero, f.place?.etat)))
                else {
                    return Ok(());
                };
                let deja = fullscreen_level(etat)
                    == voulu.map_or(0, |v| fullscreen_level(Etat::Pleine(v)))
                    && self
                        .active_window()
                        .is_some_and(|f| f.reported(etat) == *dit);
                let inverser = *bascule == Bascule::Inverser && deja;
                let voulu = voulu.filter(|_| !inverser);
                self.monde.cover(numero, voulu);
                let flotte = self.is_floating(numero);
                let etat = match voulu {
                    Some(voulu) => Etat::Pleine(voulu),
                    None if flotte => Etat::Flottante,
                    None => Etat::Rangee,
                };
                if let Some(suivie) = self.by_number(numero) {
                    suivie.feint = (!inverser).then_some((etat, *dit));
                }
            }
            Action::Lever => {
                if let Some(active) = self.monde.active() {
                    self.monde.focus(active);
                }
            }
            Action::Envoyer {
                cible,
                lieu,
                suivre,
            } => {
                if let Some(fenetre) = self.target_window(cible)? {
                    match lieu {
                        Lieu::Special(nom) => {
                            // It opens the special it moves the window into,
                            // unless one already looks at it.
                            let montree = self.monde.shown_special(self.monde.active_screen())
                                == Some(nom.as_str());
                            self.monde.send_to_special(fenetre, nom);
                            if *suivre {
                                if !montree {
                                    self.montre_special(nom, Siege::ApresFenetres);
                                }
                                self.monde.focus(fenetre);
                                // The focus follows it: said apart, after the
                                // special it opened.
                                let adresse = self.adresse_de(fenetre);
                                let (classe, titre) = self.noms_de(fenetre).unwrap_or_default();
                                self.dit_apres_fenetres(
                                    "activewindow",
                                    &format!("{classe},{titre}"),
                                );
                                self.dit_apres_fenetres("activewindowv2", &adresse);
                            }
                        }
                        _ => {
                            // Leaving a shown special hides it, the way
                            // Hyprland does when its target empties it.
                            let montree = self.monde.special_of(fenetre).is_some_and(|special| {
                                self.monde.shown_special(self.monde.active_screen())
                                    == Some(special)
                            });
                            let numero = self.screen_number(lieu);
                            self.send_to_number(fenetre, numero);
                            if montree {
                                let moniteur = self.monitor_name_of(self.monde.active_screen());
                                self.dit_apres_fenetres("activespecial", &format!(",{moniteur}"));
                                self.dit_apres_fenetres(
                                    "activespecialv2",
                                    &format!(",,{moniteur}"),
                                );
                            }
                            if *suivre {
                                if self.monde.is_boundless(numero) {
                                    self.go_to(numero);
                                }
                                self.monde.focus(fenetre);
                                // The focus follows it: Hyprland says it again
                                // apart, between the move and the screen change.
                                self.refocus = Some(fenetre);
                            }
                        }
                    }
                }
            }
            Action::EnvoyerMoniteur {
                cible,
                moniteur,
                suivre,
            } => {
                let Some(fenetre) = self.target_window(cible)? else {
                    return Ok(());
                };
                // The screen of the plan the monitor shows receives the
                // window (AFF-2): a monitor absent says so, the way Hyprland
                // refuses an unknown one.
                let numero = self.screen_of_monitor(moniteur)?;
                // Leaving a shown special hides it, the way Hyprland does
                // when its target empties it.
                let montree = self.monde.special_of(fenetre).is_some_and(|special| {
                    self.monde.shown_special(self.monde.active_screen()) == Some(special)
                });
                self.send_to_number(fenetre, numero);
                if montree {
                    let moniteur = self.monitor_name_of(self.monde.active_screen());
                    self.dit_apres_fenetres("activespecial", &format!(",{moniteur}"));
                    self.dit_apres_fenetres("activespecialv2", &format!(",,{moniteur}"));
                }
                if *suivre {
                    self.monde.focus(fenetre);
                    // The focus follows it: Hyprland says it again apart,
                    // between the move and the screen change.
                    self.refocus = Some(fenetre);
                }
            }
            Action::Placer { x, y, relatif } => {
                let Some(ici) = self.active_place().filter(|p| p.etat == Etat::Flottante) else {
                    return Ok(());
                };
                // The place is told in the layout of the monitors. A pinned
                // one lives there: the monitor that has the focus says nothing
                // of it.
                let active = self.monde.active();
                if let Some(epinglee) = active.and_then(|f| self.pinned_in_layout(f)) {
                    self.monde.push(if *relatif {
                        (*x, *y)
                    } else {
                        (x - epinglee.x, y - epinglee.y)
                    });
                    self.arrange();
                    return Ok(());
                }
                let moniteur = self.sorties[self.focused_output()].place();
                let coin = self.view_origin() - moniteur;
                let delta = if *relatif {
                    (*x, *y)
                } else {
                    let (dx, dy) = (ici.boite.loc.x - coin.x, ici.boite.loc.y - coin.y);
                    (x - f64::from(dx), y - f64::from(dy))
                };
                self.monde.push(delta);
            }
            Action::Redimensionner { x, y, relatif } => {
                let Some(ici) = self.active_place() else {
                    return Ok(());
                };
                let taille = ici.boite.size;
                let delta = if *relatif {
                    (*x, *y)
                } else {
                    (x - f64::from(taille.w), y - f64::from(taille.h))
                };
                if ici.etat == Etat::Rangee
                    && let Some(suivie) = self.monde.active().and_then(|n| self.by_number(n))
                    && let Some((l, h)) = &mut suivie.pseudo
                {
                    // It is the one that changes, not its tile.
                    (*l, *h) = ((*l + delta.0).max(20.0), (*h + delta.1).max(20.0));
                    self.arrange();
                    return Ok(());
                }
                self.impose_size();
                self.monde.resize(delta, None);
            }
            Action::Endormir(cible) => return self.put_to_sleep(cible),
            Action::Reveiller(cible) => return self.wake_up(cible),
            Action::Fermer(cible) => {
                // A sleeping window has no program left: its image goes.
                if self.find_window(cible).is_none() && self.dismiss_sleeper(cible) {
                    return Ok(());
                }
                let visee = self.target_window(cible)?;
                let suivie = self.fenetres.iter().find(|f| Some(f.numero) == visee);
                // A rule protects it just after its opening.
                let suivie = suivie.filter(|f| {
                    f.ouverte
                        .is_none_or(|quand| quand.elapsed() >= f.jugement.garde)
                });
                if let Some(suivie) = suivie {
                    suivie.ask_close();
                }
                return Ok(());
            }
            Action::Flotter(bascule) => {
                let flotte = self
                    .active_place()
                    .is_some_and(|place| place.etat == Etat::Flottante);
                if bascule.should_change(flotte) {
                    self.toggle_float();
                }
            }
            Action::Couvrir(plein, bascule) => {
                let couvre = self
                    .active_place()
                    .is_some_and(|place| place.etat == Etat::Pleine(*plein));
                if bascule.should_change(couvre) {
                    self.monde.toggle_fullscreen(*plein);
                }
            }
            Action::Epingler(bascule) => {
                let epinglee = self.monde.active().is_some_and(|f| self.monde.is_pinned(f));
                if bascule.should_change(epinglee) {
                    self.anchor_active((!epinglee).then_some(Ancre::Vue));
                }
            }
            Action::Ancrer(ancre) => {
                // A tile leaves its cell where it stands.
                if ancre.is_some()
                    && let Some(active) = self.monde.active()
                    && !self.is_floating(active)
                    && let Some(place) = self.active_place()
                    && let Some(ecran) = self.monde.screen_of(active)
                    && let Some(case) = self.monde.cell_of(ecran)
                {
                    let coin = self.monde.plan().origin(case);
                    let (lieu, taille) = (place.boite.loc.to_f64(), place.boite.size.to_f64());
                    let boite = Rect::new(lieu.x - coin.x, lieu.y - coin.y, taille.w, taille.h);
                    self.monde
                        .toggle_float((taille.w, taille.h), boite.center());
                    self.monde.set_floating_box(active, boite);
                }
                self.anchor_active(*ancre);
            }
            // A plane without an edge has no middle: the view goes to the
            // window, and what is around it stays around it.
            Action::Centrer => {
                if !self.center_view() {
                    self.monde.recenter();
                }
            }
            Action::Grouper => {
                let Some(active) = self.monde.active() else {
                    return Ok(());
                };
                self.note_group_sizes(active);
                let souris = self.mouse_on_screen();
                let creee = self.monde.toggle_group(active, souris);
                let adresse = self.adresse_de(active);
                self.emit_event("togglegroup", &format!("{},{}", u8::from(creee), adresse));
            }
            Action::OngletGroupe(avant) => {
                let Some(active) = self.monde.active() else {
                    return Ok(());
                };
                if self.monde.cycle_group(active, *avant).is_some()
                    && self.dernier_instantane.active == Some(active)
                {
                    // The tab shown until now leaves the keyboard before the
                    // next one takes it: Hyprland says both apart.
                    self.dire_active_partie();
                }
            }
            Action::RangGroupe(rang) => {
                if let Some(active) = self.monde.active() {
                    self.monde.set_group_active(active, *rang);
                }
            }
            Action::OrdreGroupe(avant) => {
                if let Some(active) = self.monde.active() {
                    let eclair = self.dernier_instantane.active == Some(active);
                    self.monde.swap_group_tab(active, *avant);
                    // The visible tab keeps the keyboard, and Hyprland says
                    // the focus again, changed tab or not.
                    if eclair {
                        let adresse = self.adresse_de(active);
                        let (classe, titre) = self.noms_de(active).unwrap_or_default();
                        self.emit_event("activewindow", &format!("{classe},{titre}"));
                        self.emit_event("activewindowv2", &adresse);
                    }
                }
            }
            Action::VerrouillerGroupe { tous, voulu } => {
                let voulu = *voulu;
                if *tous {
                    let verrou = match voulu {
                        Bascule::Inverser => !self.groupes_verrouilles,
                        Bascule::Mettre => true,
                        Bascule::Oter => false,
                    };
                    self.groupes_verrouilles = verrou;
                    self.monde.lock_all_groups(verrou);
                    // Hyprland says it every time, changed or not.
                    self.emit_event("lockgroups", &u8::from(verrou).to_string());
                } else if let Some(active) = self.monde.active() {
                    let ici = self.monde.active_screen();
                    let actuel = self
                        .monde
                        .groups_of(ici)
                        .iter()
                        .find(|(_, membres, ..)| membres.contains(&active))
                        .is_some_and(|(.., verrou)| *verrou);
                    if voulu.should_change(actuel) {
                        self.monde.lock_group(active, !actuel);
                    }
                }
            }
            Action::RefuserGroupe => {
                if let Some(active) = self.monde.active() {
                    self.monde.deny_group(active);
                }
            }
            Action::DansGroupe { sens, creer } => {
                let Some(active) = self.monde.active() else {
                    return Ok(());
                };
                if self.monde.move_into_group(active, *sens) {
                    self.dit_en_groupe(active, "moveintogroup");
                } else if *creer {
                    // No group this way: one opens around the window there,
                    // then the active one joins it.
                    let Some(voisine) = self.monde.neighbor_of(active, *sens) else {
                        return Ok(());
                    };
                    let souris = self.mouse_on_screen();
                    if !self.monde.toggle_group(voisine, souris) {
                        return Ok(());
                    }
                    let adresse = self.adresse_de(voisine);
                    self.emit_event("togglegroup", &format!("1,{adresse}"));
                    if !self.monde.move_into_group(active, *sens) {
                        return Ok(());
                    }
                    self.dit_en_groupe(active, "moveintogroup");
                }
            }
            Action::HorsGroupe(sens) => {
                let Some(active) = self.monde.active() else {
                    return Ok(());
                };
                self.note_group_sizes(active);
                let souris = self.mouse_on_screen();
                if self.monde.move_out_of_group(active, *sens, souris) {
                    self.dit_en_groupe(active, "moveoutofgroup");
                }
            }
            Action::Special(nom) => {
                let ici = self.monde.active_screen();
                if self.monde.shown_special(ici) == Some(nom.as_str()) {
                    // Open here: it closes, and the screen refocuses its own.
                    self.cache_special_dit();
                } else {
                    self.montre_special(nom, Siege::ApresFocus);
                }
            }
            Action::Ranger(message) => {
                if let Err(refus) = self.monde.handle_message(message) {
                    info!("{message} : {refus}");
                }
            }
            Action::RangerCetEcran(lieu, choix) => {
                let numero = match lieu {
                    Some(lieu) => self.existing_screen(lieu)?,
                    None => self.active_number(),
                };
                if self.monde.is_boundless(numero) {
                    bail!("le plan sans bords n'a pas de tuiles : rien à changer");
                }
                let voulu = match choix {
                    Choix::Un(rangement) => Some(*rangement),
                    Choix::Suivant(apres) => {
                        Some(self.monde.rules_for(numero).rangement.beside(*apres))
                    }
                    Choix::Defaut => None,
                };
                match voulu {
                    Some(rangement) => self.rangements_choisis.insert(numero, rangement),
                    None => self.rangements_choisis.remove(&numero),
                };
                // Here and not only in `arrange`: without a rule, it has
                // nothing to say once the last choice is gone.
                self.apply_screen_rules();
            }
            Action::RangerEcran(rangement) => {
                // Like `hl.config({ general = { layout = nom } })`: Hyprland
                // changes layouts through its settings, and no window is
                // lost. A screen a workspace rule gives a layout to keeps it.
                if self.configuration.reglages.fenetres.rangement != *rangement {
                    self.configuration.reglages.fenetres.rangement = *rangement;
                    self.rangement_choisi = Some(*rangement);
                    self.remeasure();
                }
            }
        }
        self.arrange();
        if self.focused_output() != depuis {
            self.bring_mouse();
        }
        Ok(())
    }

    /// Gives a screen another number, everywhere it is told by it. False: a
    /// screen has it already.
    pub fn renumber_screen(&mut self, numero: u32, voulu: u32) -> bool {
        if !self.monde.renumber(numero, voulu) {
            return false;
        }
        for vu in [&mut self.precedent, &mut self.dernier] {
            if *vu == numero {
                *vu = voulu;
            }
        }
        for une in &mut self.sorties {
            if une.numero == numero {
                une.numero = voulu;
            }
        }
        let foyer = self.foyers.remove(&numero);
        self.foyers.extend(foyer.map(|foyer| (voulu, foyer)));
        self.connus.remove(&numero);
        self.connus.insert(voulu);
        let choisi = self.rangements_choisis.remove(&numero);
        self.rangements_choisis
            .extend(choisi.map(|choisi| (voulu, choisi)));
        let nom = self.noms.remove(&numero);
        self.noms.extend(nom.map(|nom| (voulu, nom)));
        self.renumber_favorite(numero, voulu);
        true
    }

    /// Between monitors that count their own screens, a screen does not move:
    /// its windows do, to the first empty one there. False when neither does.
    fn hand_over(&mut self, numero: u32, vers: usize) -> bool {
        let montre = self.sorties[vers].numero;
        let la_bas = self.monde.universe_of(montre);
        let hote = self.monde.host(numero);
        if la_bas.is_none() && self.monde.universe_of(hote).is_none() {
            return false;
        }
        if self.output_for(hote) == vers {
            return true;
        }
        let vide = |n: &u32| self.occupants_at(*n) == 0;
        let siens = la_bas
            .into_iter()
            .flat_map(|(bloc, _, univers)| (0..univers.places()).map(move |rang| join(bloc, rang)));
        let montre = match self.monde.is_boundless(montre) {
            true => self.shown_number(vers),
            false => montre,
        };
        let accueil = std::iter::once(montre).chain(siens).find(vide);
        let accueil = accueil.unwrap_or(montre);
        let suivre = self.active_number() == numero;
        if self.monde.is_boundless(numero) || self.monde.is_boundless(accueil) {
            // From a plane, only what is around this place.
            for fenetre in self.monde.windows_of(hote) {
                if self.monde.number_of(fenetre) == Some(numero) {
                    self.send_to_number(fenetre, accueil);
                }
            }
        } else {
            self.monde.evacuate_screen(numero, accueil);
        }
        if suivre {
            self.go_to(accueil);
        }
        true
    }

    fn active_place(&self) -> Option<Place> {
        self.active_window()?.place
    }

    /// The designated window. The active one may be missing; another one
    /// missing is a fault.
    fn target_window(&self, cible: &Cible) -> Result<Option<Numero>> {
        if *cible == Cible::Active {
            return Ok(self.monde.active());
        }
        let trouvee = self.find_window(cible);
        // The words of Hyprland: programs wait for them.
        Ok(Some(trouvee.context("window not found")?.numero))
    }

    /// The first shown window that answers this description.
    pub fn find_window(&self, cible: &Cible) -> Option<&Suivie> {
        let texte = match cible {
            Cible::Active => return self.active_window(),
            Cible::Numero(numero) => {
                let mut fenetres = self.fenetres.iter();
                return fenetres.find(|f| f.numero.0 == *numero && f.place.is_some());
            }
            Cible::Choisie(texte) => texte.as_str(),
        };
        let mut fenetres = self.fenetres.iter().filter(|f| f.place.is_some());
        if let "floating" | "tiled" = texte {
            let ici = self.monde.active_screen();
            return fenetres.find(|f| {
                self.is_floating(f.numero) == (texte == "floating")
                    && self.monde.screen_of(f.numero).is_none_or(|ou| ou == ici)
            });
        }
        let (quoi, voulu) = match texte.split_once(':') {
            Some((quoi, voulu)) => (quoi, voulu),
            None => ("class", texte),
        };
        if quoi == "pid" {
            return fenetres.find(|f| self.pid(f).to_string() == voulu);
        }
        if quoi == "stableid" {
            return fenetres.find(|f| f.identity() == voulu);
        }
        let motif = |texte| Motif::parse(texte);
        match quoi {
            "class" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.matches(&f.names().0))
            }
            "title" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.matches(&f.names().1))
            }
            "initialclass" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.matches(&f.initiale.0))
            }
            "initialtitle" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.matches(&f.initiale.1))
            }
            "tag" => {
                let motif = motif(voulu);
                fenetres.find(|f| {
                    let mut toutes = f.etiquettes.union(&f.jugement.etiquettes);
                    toutes.any(|mot| motif.matches(mot))
                })
            }
            // An application name may contain « : ».
            _ => {
                let motif = motif(texte);
                fenetres.find(|f| motif.matches(&f.names().0))
            }
        }
    }

    /// The shown window of the active screen that follows or precedes the
    /// active one, in opening order, among those that are or are not tiled.
    fn next_window(&self, avant: bool, rangees: Option<bool>) -> Option<Numero> {
        let active = self.monde.active();
        let ici = self.monde.active_screen();
        let numeros: Vec<_> = self
            .fenetres
            .iter()
            .filter(|f| f.place.is_some() && !f.jugement.sans_clavier)
            // A pinned one belongs to every screen.
            .filter(|f| self.monde.screen_of(f.numero).is_none_or(|ou| ou == ici))
            .map(|f| f.numero)
            .filter(|n| Some(*n) == active || rangees.is_none_or(|r| self.is_floating(*n) != r))
            .collect();
        let rang = numeros.iter().position(|n| Some(*n) == active);
        let nombre = numeros.len();
        let rang = match (rang, avant) {
            _ if nombre == 0 => return None,
            (None, _) => 0,
            (Some(rang), true) => (rang + 1) % nombre,
            (Some(rang), false) => (rang + nombre - 1) % nombre,
        };
        Some(numeros[rang]).filter(|n| Some(*n) != active)
    }

    /// Sends a signal to the program of a window.
    fn send_signal(&self, cible: &Cible, signal: i32) -> Result<()> {
        let visee = self.target_window(cible)?;
        let suivie = self.fenetres.iter().find(|f| Some(f.numero) == visee);
        let Some(client) = suivie.and_then(|f| f.surface()?.client()) else {
            return Ok(());
        };
        let pid = Pid::from_raw(client.get_credentials(&self.affichage)?.pid);
        let pid = pid
            .filter(|pid| *pid != getpid())
            .context("programme inconnu")?;
        let signal = Signal::from_named_raw(signal).context("signal inconnu")?;
        kill_process(pid, signal).context("signal refusé")
    }

    /// The number of the designated screen. A new name gets one.
    pub fn screen_number(&mut self, lieu: &Lieu) -> u32 {
        if let Some(numero) = self.find_screen(lieu) {
            return numero;
        }
        let libre = |numero: &u32| !self.noms.contains_key(numero);
        let numero = (NOMMES..).find(libre).unwrap_or(NOMMES);
        if let Lieu::Nomme(nom) = lieu {
            self.noms.insert(numero, nom.clone());
        }
        numero
    }

    fn existing_screen(&self, lieu: &Lieu) -> Result<u32> {
        let numero = self.find_screen(lieu);
        let numero = numero.filter(|numero| self.number_exists(*numero));
        numero.context("workspace not found")
    }

    /// The screen of the plan the designated monitor shows (AFF-2).
    fn screen_of_monitor(&self, moniteur: &Moniteur) -> Result<u32> {
        match moniteur {
            Moniteur::Actuel => Ok(self.active_number()),
            _ => Ok(self.shown_number(self.output_of_monitor(moniteur)?)),
        }
    }

    /// The rank in `sorties` of the designated monitor: by its name, its
    /// number the way `hyprctl monitors` says it, `current`, a side, or so
    /// many monitors further.
    fn output_of_monitor(&self, moniteur: &Moniteur) -> Result<usize> {
        let ici = self.focused_output();
        let trouve = match moniteur {
            Moniteur::Actuel => Some(ici),
            Moniteur::Cote(sens) => self.output_beside(ici, *sens),
            Moniteur::Relatif(ecart) => {
                let compte = i64::try_from(self.sorties.len()).unwrap_or(1);
                let rang = i64::from(*ecart) + i64::try_from(ici).unwrap_or(0);
                usize::try_from(rang.rem_euclid(compte)).ok()
            }
            Moniteur::Numero(numero) => usize::try_from(*numero)
                .ok()
                .filter(|rang| *rang < self.sorties.len()),
            Moniteur::Nomme(nom) => self.sorties.iter().position(|une| une.nom() == *nom),
        };
        trouve.context("Invalid monitor / monitor doesn't exist")
    }

    /// The output that touches this one on this side, the one that shares
    /// the longest edge with it, like `directionLookup`.
    pub fn output_beside(&self, ici: usize, sens: Sens) -> Option<usize> {
        let boite = |une: &crate::sortie::Sortie| Rectangle::new(une.place(), une.vue());
        let depart: Rectangle<i32, Logical> = boite(&self.sorties[ici]);
        let (coin, bout) = (depart.loc, depart.loc + depart.size);
        let mut trouve: Option<(usize, i32)> = None;
        for (rang, une) in self.sorties.iter().enumerate() {
            let (a, b) = (boite(une).loc, boite(une).loc + boite(une).size);
            let ecart = match sens {
                Sens::Gauche => coin.x - b.x,
                Sens::Droite => a.x - bout.x,
                Sens::Haut => coin.y - b.y,
                Sens::Bas => a.y - bout.y,
            };
            let commun = if sens.vertical() {
                bout.x.min(b.x) - coin.x.max(a.x)
            } else {
                bout.y.min(b.y) - coin.y.max(a.y)
            };
            if rang != ici
                && ecart.abs() < 2
                && trouve.is_none_or(|(_, avant)| commun.max(0) > avant)
            {
                trouve = Some((rang, commun.max(0)));
            }
        }
        Some(trouve?.0)
    }

    /// The name of a screen, if it has one other than its number.
    pub fn screen_name(&self, numero: u32) -> Option<&str> {
        let donne = self.noms.get(&numero).map(String::as_str);
        donne.or_else(|| self.configuration.regles.screen_name(numero))
    }

    /// The number of the designated screen, even if it does not exist yet.
    /// Nothing, if none carries this name. Nothing goes under 1.
    pub fn find_screen(&self, lieu: &Lieu) -> Option<u32> {
        let actif = self.active_number();
        let relatif = |ecart: i32| actif.saturating_add_signed(ecart).clamp(1, NOMMES - 1);
        Some(match lieu {
            Lieu::Nomme(nom) => {
                let donnes = self.noms.iter().find(|(_, donne)| *donne == nom);
                let regle = || self.configuration.regles.number_of(nom);
                return donnes.map(|(numero, _)| *numero).or_else(regle);
            }
            Lieu::Numero(numero) => *numero,
            Lieu::Sur(moniteur, rang) => {
                let bloc = self.monde.known_block(moniteur);
                let univers = bloc.and_then(|bloc| self.monde.universe(bloc));
                match (bloc, univers) {
                    // Past the last one, the last one: a rule keeps its window
                    // on the monitor it names.
                    (Some(bloc), Some(univers)) => join(bloc, (*rang).min(univers.places()) - 1),
                    _ => *rang,
                }
            }
            Lieu::Local(rang) => self.local_screen(*rang).unwrap_or(*rang),
            // A name has no next: its neighbors stand in for it.
            Lieu::Relatif(ecart) if actif >= NOMMES => {
                return self.find_screen(&Lieu::Occupe(*ecart));
            }
            Lieu::Relatif(ecart) => self
                .further_screen(*ecart)
                .unwrap_or_else(|| relatif(*ecart)),
            Lieu::Occupe(ecart) => {
                // The places of a plane count as the screens do.
                let numeros = self.monde.screens().flat_map(|(numero, ..)| {
                    let places = self.monde.places_of(numero).map(Vec::from_iter);
                    places.unwrap_or_else(|| vec![numero])
                });
                // A monitor that counts its own screens stays among them, and
                // those it keeps for a monitor that left.
                let chez = |numero: u32| self.output_for(self.monde.host(numero));
                let sien = self.rank_of(actif).map(|_| chez(actif));
                let occupe = |numero: &u32| match self.monde.is_boundless(*numero) {
                    true => self.occupants_at(*numero) > 0,
                    false => self.monde.screen(*numero).is_some_and(|e| !e.is_empty()),
                };
                let occupes: Vec<_> = numeros
                    .filter(|numero| *numero == actif || occupe(numero))
                    .filter(|numero| sien.is_none_or(|sien| chez(*numero) == sien))
                    .collect();
                let ici = occupes.iter().position(|n| *n == actif).unwrap_or(0);
                let rang = i64::try_from(ici).unwrap_or(0) + i64::from(*ecart);
                let rang = rang.rem_euclid(i64::try_from(occupes.len()).unwrap_or(1));
                occupes[usize::try_from(rang).unwrap_or(0)]
            }
            Lieu::Precedent => self.precedent,
            Lieu::Vide if self.rank_of(actif).is_some() => {
                let siens = (1..=AU_PLUS).map_while(|rang| self.local_screen(rang));
                let vide = |n: &u32| match self.monde.is_boundless(*n) {
                    true => self.occupants_at(*n) == 0,
                    false => self.monde.screen(*n).is_none_or(|e| e.is_empty()),
                };
                siens.into_iter().find(vide).unwrap_or(actif)
            }
            Lieu::Vide => (1..)
                .find(|numero| {
                    self.monde
                        .screen(*numero)
                        .is_none_or(|ecran| ecran.is_empty())
                })
                .unwrap_or(actif),
            Lieu::Special(nom) => {
                let montree = self.monde.shown_special(self.monde.active_screen());
                if montree == Some(nom.as_str()) {
                    actif
                } else {
                    self.monde.active_screen()
                }
            }
        })
    }

    pub fn switch_submode(&mut self, nom: &str) -> Result<()> {
        if !nom.is_empty() && !self.configuration.sous_modes.contains_key(nom) {
            bail!("sous-mode inconnu : {nom}");
        }
        if nom != self.sous_mode {
            nom.clone_into(&mut self.sous_mode);
            self.announce_event("keybinds.submap", &[nom.into()]);
            let dit = self.sous_mode.clone();
            self.emit_event("submap", &dit);
        }
        Ok(())
    }

    /// Arms the timers that are not armed yet.
    pub fn arm_timers(&mut self) {
        for minuterie in &mut self.configuration.minuteries {
            if minuterie.jeton.is_some() {
                continue;
            }
            let (numero, delai) = (minuterie.numero, minuterie.delai);
            let source = Timer::from_duration(delai);
            let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
                kinesis
                    .fire_timer(numero)
                    .map_or(TimeoutAction::Drop, TimeoutAction::ToDuration)
            });
            minuterie.jeton = jeton.ok();
        }
    }

    /// The window went into, or out of, its group: it keeps the keyboard,
    /// and Hyprland says the group change apart, after the focus.
    fn dit_en_groupe(&mut self, fenetre: kinesis_core::Fenetre, nom: &str) {
        let adresse = self.adresse_de(fenetre);
        if self.dernier_instantane.active == Some(fenetre) {
            let (classe, titre) = self.noms_de(fenetre).unwrap_or_default();
            self.emit_event("activewindow", &format!("{classe},{titre}"));
            self.emit_event("activewindowv2", &adresse);
        }
        self.dit_apres_focus(nom, &adresse);
    }

    /// A timer comes to its end. Returns the time until the next time.
    fn fire_timer(&mut self, numero: u64) -> Option<Duration> {
        let minuteries = &self.configuration.minuteries;
        let rang = minuteries.iter().position(|m| m.numero == numero)?;
        let minuterie = &minuteries[rang];
        let (fonction, active, repete) = (minuterie.fonction, minuterie.active, minuterie.repete);
        if !repete {
            self.configuration.minuteries.remove(rang);
        }
        if active {
            self.replay_function(fonction, &[]);
        }
        if !repete {
            let encore = self.configuration.minuteries.iter();
            if !encore.clone().any(|m| m.fonction == fonction)
                && let Some(moteur) = &mut self.moteur
            {
                moteur.forget(fonction);
            }
        }
        let minuteries = &self.configuration.minuteries;
        let minuterie = minuteries.iter().find(|m| m.numero == numero)?;
        Some(minuterie.delai)
    }
}
