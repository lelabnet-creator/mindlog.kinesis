//! The control socket: one request per line, one answer per line.

use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use anyhow::{Context, Result};
use kinesis_core::{Case, Plein};
use kinesis_ipc::{Appareil, Demande, Etat, EtatFenetre, Fenetre, Geste, Rendus, Reponse};
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::desktop::PopupManager;
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction, generic::Generic,
};
use tracing::warn;

use crate::declarations;
use crate::entrees::{BOUTON_GAUCHE, Pousse};
use crate::etat::Kinesis;
use crate::gestes::Mouvement;
use crate::tactile::Doigt;

/// Beyond this, the line is not a request: we cut. A whole configuration in
/// Lua holds in one.
pub const LIGNE_MAX: usize = 8 << 20;

/// Opens the socket and serves the requests without ever blocking the loop.
pub fn listen_ipc(boucle: &EventLoop<'static, Kinesis>, socket: &Path) -> Result<()> {
    let _ = std::fs::remove_file(socket);
    let ecoute =
        UnixListener::bind(socket).with_context(|| format!("socket {}", socket.display()))?;
    ecoute.set_nonblocking(true)?;
    let poignee = boucle.handle();
    boucle
        .handle()
        .insert_source(
            Generic::new(ecoute, Interest::READ, Mode::Level),
            move |_, ecoute, _| {
                while let Ok((flux, _)) = ecoute.accept() {
                    if let Err(erreur) = read_requests(&poignee, flux) {
                        warn!("pilotage : {erreur:#}");
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// Reads a request as it arrives, then answers it.
fn read_requests(poignee: &LoopHandle<'static, Kinesis>, flux: UnixStream) -> Result<()> {
    // The system says who speaks: the history will name it.
    let qui = rustix::net::sockopt::socket_peercred(&flux).ok();
    let qui = qui.map(|cred| i64::from(cred.pid.as_raw_pid()));
    flux.set_nonblocking(true)?;
    let mut recu = Vec::new();
    // Once it watches, it has nothing left to ask.
    let mut suivi: Option<u64> = None;
    poignee
        .insert_source(
            Generic::new(flux, Interest::READ, Mode::Level),
            move |_, flux, kinesis| {
                let mut morceau = [0; 4096];
                // SAFETY: we read and write in the stream without replacing it.
                #[allow(unsafe_code)]
                let flux = unsafe { flux.get_mut() };
                // We empty the stream until it is dry: a read can stop in the
                // middle of a line, and the remainder hanging would not wake
                // the source for sure.
                loop {
                    match flux.read(&mut morceau) {
                        Ok(lus) if lus > 0 => recu.extend_from_slice(&morceau[..lus]),
                        Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => break,
                        _ => {
                            if let Some(rang) = suivi {
                                kinesis.forget_watcher(rang);
                            }
                            return Ok(PostAction::Remove);
                        }
                    }
                }
                if suivi.is_some() {
                    recu.clear();
                    return Ok(PostAction::Continue);
                }
                let Some(fin) = recu.iter().position(|&octet| octet == b'\n') else {
                    return Ok(if recu.len() > LIGNE_MAX {
                        PostAction::Remove
                    } else {
                        PostAction::Continue
                    });
                };
                let demande = serde_json::from_slice::<Demande>(&recu[..fin]);
                if let Ok(Demande::Abonner) = demande {
                    // The connection stays open: the state leaves there at each
                    // change of the view. Whoever leaves is removed at that
                    // moment.
                    let qui = i64::from(flux.as_raw_fd());
                    if let Ok(mut ligne) = serde_json::to_vec(&Reponse::Fait) {
                        ligne.push(b'\n');
                        let _ = flux.write_all(&ligne);
                    }
                    let mut etat = kinesis.state();
                    etat.fenetres.clear();
                    if let Ok(mut ligne) = serde_json::to_vec(&Reponse::Etat(etat)) {
                        ligne.push(b'\n');
                        let _ = flux.write_all(&ligne);
                    }
                    kinesis.souscriptions.insert(qui, flux.try_clone()?);
                    return Ok(PostAction::Continue);
                }
                if let Ok(Demande::Suivre { domaines }) = demande {
                    match kinesis.watch(flux.try_clone()?, domaines) {
                        Ok(rang) => {
                            suivi = Some(rang);
                            recu.clear();
                            return Ok(PostAction::Continue);
                        }
                        Err(erreur) => {
                            let reponse = Reponse::Erreur(erreur);
                            send_answer(&kinesis.boucle, flux.try_clone()?, &reponse);
                            return Ok(PostAction::Remove);
                        }
                    }
                }
                // The answer of these ones comes once the Lua is in place.
                let demande = match demande {
                    Ok(Demande::Injecter {
                        domaine,
                        motif,
                        programme,
                        perimes,
                    }) => {
                        let rendre = answer_later(kinesis, flux.try_clone()?);
                        kinesis.inject_lua(&domaine, motif, programme, perimes, rendre);
                        return Ok(PostAction::Remove);
                    }
                    Ok(Demande::AnnulerLua { domaine }) => {
                        let rendre = answer_later(kinesis, flux.try_clone()?);
                        kinesis.undo_lua(&domaine, rendre);
                        return Ok(PostAction::Remove);
                    }
                    autre => autre,
                };
                let reponse = match demande {
                    Ok(demande) => {
                        kinesis.qui_ecrit = qui;
                        let reponse = kinesis.handle_request(demande);
                        kinesis.qui_ecrit = None;
                        reponse
                    }
                    Err(erreur) => Reponse::Erreur(format!("demande illisible : {erreur}")),
                };
                send_answer(&kinesis.boucle, flux.try_clone()?, &reponse);
                Ok(PostAction::Remove)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// What answers this stream, when the time comes.
pub type Rendre = Box<dyn FnOnce(&Reponse)>;

fn answer_later(kinesis: &Kinesis, flux: UnixStream) -> Rendre {
    let boucle = kinesis.boucle.clone();
    Box::new(move |reponse| send_answer(&boucle, flux, reponse))
}

/// Sends an answer without ever blocking the loop: what the stream does not
/// take at once leaves as it empties. The requester may be gone: it is not our
/// business.
fn send_answer(poignee: &LoopHandle<'static, Kinesis>, flux: UnixStream, reponse: &Reponse) {
    let Ok(mut reste) = serde_json::to_vec(reponse) else {
        return;
    };
    reste.push(b'\n');
    if !push_bytes(&flux, &mut reste) {
        return;
    }
    let source = Generic::new(flux, Interest::WRITE, Mode::Level);
    let suite = poignee.insert_source(source, move |_, flux, _| {
        Ok(if push_bytes(flux, &mut reste) {
            PostAction::Continue
        } else {
            PostAction::Remove
        })
    });
    if let Err(erreur) = suite {
        warn!("pilotage : {}", erreur.error);
    }
}

/// Writes what the stream takes. Says whether it will take the rest later.
pub fn push_bytes(mut flux: &UnixStream, reste: &mut Vec<u8>) -> bool {
    while !reste.is_empty() {
        match flux.write(reste) {
            Ok(0) => return false,
            Ok(ecrits) => drop(reste.drain(..ecrits)),
            Err(erreur) => return erreur.kind() == ErrorKind::WouldBlock,
        }
    }
    false
}

impl Kinesis {
    /// Pushes the state of the view to the subscribers, if it changed since
    /// the last time. A client that does not read is removed: it will read
    /// when it wants, the full state is asked for.
    pub fn publish_view(&mut self) {
        if self.souscriptions.is_empty() {
            return;
        }
        let vue = self.view();
        let vue = (vue.x.round() as i32, vue.y.round() as i32);
        let numero = self.active_number();
        let en_mouvement = self.is_moving();
        // The lens moves the state as a change of view does (A11Y-1): the
        // subscribers learn of it at once.
        let zoom = [self.zoom.facteur, self.plane_factor(0)];
        // The end of the movement is pushed too: the subscriber must see the
        // settling. And the layout: a menu shows which one is chosen.
        let rangement = self.layout_name();
        let poussee = Some((vue, numero, en_mouvement, zoom, rangement));
        if self.derniere_vue_poussee == poussee {
            return;
        }
        self.derniere_vue_poussee = poussee;
        let mut etat = self.state();
        etat.fenetres.clear();
        let Ok(mut ligne) = serde_json::to_vec(&Reponse::Etat(etat)) else {
            return;
        };
        ligne.push(b'\n');
        self.souscriptions.retain(|_, flux| {
            let lu = flux.write_all(&ligne).and_then(|_| flux.flush()).is_ok();
            if !lu {
                // Closed, it knows it has to come back.
                let _ = flux.shutdown(Shutdown::Both);
            }
            lu
        });
    }

    fn handle_request(&mut self, demande: Demande) -> Reponse {
        let fait = |resultat: Result<()>| match resultat {
            Ok(()) => Reponse::Fait,
            Err(erreur) => Reponse::Erreur(format!("{erreur:#}")),
        };
        match demande {
            // Served apart: their connection stays open.
            Demande::Abonner | Demande::Suivre { .. } => Reponse::Fait,
            Demande::Etat => Reponse::Etat(self.state()),
            Demande::Lancer(commande) => fait(self.launch(&commande, Vec::new())),
            Demande::Ecran { colonne, ligne } => {
                self.visit_cell(Case { colonne, ligne });
                Reponse::Fait
            }
            Demande::Touche { code, enfoncee } => {
                let etat = if enfoncee {
                    KeyState::Pressed
                } else {
                    KeyState::Released
                };
                // XKB numbers keys from 8 up.
                self.press_key(
                    Keycode::new(code.saturating_add(8)),
                    etat,
                    InputTime::now(),
                    true,
                );
                Reponse::Fait
            }
            Demande::Souris { x, y, bouton } => {
                let temps = InputTime::now();
                self.move_on_layout((x, y).into(), temps);
                if let Some(enfonce) = bouton {
                    let etat = if enfonce {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    };
                    self.button(BOUTON_GAUCHE, etat, temps);
                }
                Reponse::Fait
            }
            Demande::Pousser { dx, dy } => {
                let pousse = Pousse {
                    ecart: (dx, dy).into(),
                    brut: (dx, dy).into(),
                };
                self.push_pointer(pousse, InputTime::now());
                Reponse::Fait
            }
            Demande::Bouton { code, enfonce } => {
                let etat = if enfonce {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                self.button(code, etat, InputTime::now());
                Reponse::Fait
            }
            Demande::Tablette {
                x,
                y,
                appuyer,
                sortir,
            } => {
                // Reserved for tests: walks the pen of the virtual tablet
                // (ENT-3). Out first, when asked; then to the point.
                if sortir {
                    self.tablette_sort();
                }
                self.tablette_vers(x, y, appuyer);
                Reponse::Fait
            }
            Demande::Toucher { doigt, place } => {
                self.tactile.essai = true;
                self.serve_touch();
                let geste = match place {
                    None => Doigt::Leve,
                    Some(place) if self.tactile.holds(doigt) => Doigt::Bouge(place),
                    Some(place) => Doigt::Pose(place),
                };
                self.fingers(vec![(doigt, geste)]);
                Reponse::Fait
            }
            Demande::Molette(crans) => {
                let trame = AxisFrame::new(InputTime::now()).source(AxisSource::Wheel);
                let trame = trame.value(Axis::Vertical, f64::from(crans) * 15.0);
                self.wheel(trame.v120(Axis::Vertical, crans * 120));
                Reponse::Fait
            }
            Demande::Geste(geste) => {
                self.finger_gesture(match geste {
                    Geste::Debut { doigts, pincement } => Mouvement::Debut { pincement, doigts },
                    Geste::Suite { x, y, echelle } => Mouvement::Suite {
                        delta: (x, y),
                        echelle,
                        rotation: 0.0,
                    },
                    Geste::Fin { annule } => Mouvement::Fin { annule },
                });
                Reponse::Fait
            }
            Demande::Touches(touches) => {
                self.play_keys(&touches);
                Reponse::Fait
            }
            Demande::Capture(fichier) => fait(self.capture(&fichier)),
            Demande::EcranAjouter => fait(self.connect_output().map(|_| ())),
            Demande::EcranRetirer { ecran } => fait(self.disconnect_output(ecran)),
            Demande::EcranMiroir { ecran } => fait(self.mirror_output(ecran).map(|_| ())),
            Demande::EcranRegler {
                ecran,
                echelle,
                transform,
            } => fait(self.regler_ecran(ecran, echelle, transform)),
            Demande::CaptureEcran { ecran, fichier } => {
                match self
                    .sorties
                    .iter()
                    .position(|une| une.rang == ecran)
                    .context("écran inconnu")
                {
                    Ok(rang) => fait(self.capture_of(rang, &fichier)),
                    Err(erreur) => Reponse::Erreur(format!("{erreur:#}")),
                }
            }
            Demande::Veille { allumee } => {
                // Reserved for tests: plays what a client of the
                // `output-power` protocol asks.
                self.play_output_power(allumee);
                Reponse::Fait
            }
            Demande::Sommeil { dort } => {
                // Reserved for tests: plays logind's PrepareForSleep, the
                // signal of a machine about to sleep or just woken up.
                self.handle_machine_sleep(dort);
                Reponse::Fait
            }
            Demande::Recharger => {
                // Reserved for tests: the very reading a save of the file
                // drives.
                self.reload_config();
                Reponse::Fait
            }
            Demande::Plante => {
                // Reserved for tests: a crash provoked at a safe point, once
                // the session runs, to exercise the fall-back (SÛR-1). The
                // panic hook does the rest: the report, the give back of the
                // session, and the dying that asks for a restart. No answer
                // leaves there: the requester is left with a closed socket.
                panic!("plantage provoqué pour l'essai du secours");
            }
            Demande::Appareils => Reponse::Appareils(
                self.peripheriques
                    .iter()
                    .map(|branche| {
                        let reglages = branche.reglages.lock().expect("verrouillé");
                        Appareil {
                            nom: branche.nom.clone(),
                            espece: match branche.espece {
                                crate::peripheriques::Espece::Clavier => "keyboard".into(),
                                crate::peripheriques::Espece::Souris => "mouse".into(),
                                crate::peripheriques::Espece::Pave => "touchpad".into(),
                                crate::peripheriques::Espece::Tactile => "touchscreen".into(),
                            },
                            disposition: reglages
                                .clavier
                                .as_ref()
                                .map(|clavier| clavier.disposition.clone()),
                        }
                    })
                    .collect(),
            ),
            Demande::LireLua { domaine } => self.read_lua(&domaine),
            // Served apart: their answer waits.
            Demande::Injecter { .. } | Demande::AnnulerLua { .. } => Reponse::Fait,
            Demande::Annuler => self.undo_change(),
            Demande::Configurer(voulu) => self.configure(&voulu),
            Demande::LireDomaine { domaine } => self.read_domain(&domaine),
            Demande::Domaines => self.list_domains(),
            Demande::Historique {
                domaine,
                combien,
                avant,
            } => self.read_history(&domaine, avant, combien),
            Demande::AnnulerDomaine { domaine } => match self.undo_domain(&domaine) {
                Ok(lot) => Reponse::Change(lot),
                Err(erreur) => Reponse::Erreur(erreur),
            },
            Demande::Confirmer { lot } => self.confirm_batch(lot),
            Demande::Reprendre { lot } => match self.revert_batch(lot) {
                Ok(Some(lot)) => Reponse::Change(lot),
                Ok(None) => Reponse::Erreur(declarations::nothing_awaits(Some(lot))),
                Err(erreur) => Reponse::Erreur(erreur),
            },
            Demande::LireConfiguration { espece } => self.read_configuration(espece),
            Demande::Quitter => {
                self.arret.stop();
                Reponse::Fait
            }
        }
    }

    /// How the active screen lays its windows out.
    fn layout_name(&self) -> &'static str {
        let ecran = self.monde.active_screen();
        self.monde.rules_for(ecran).rangement.name()
    }

    fn state(&self) -> Etat {
        let clavier = self
            .siege
            .get_keyboard()
            .and_then(|clavier| clavier.current_focus());
        let fenetres = self
            .fenetres
            .iter()
            .filter_map(|suivie| {
                let place = suivie.place?;
                let surface = suivie.surface()?.into_owned();
                let (application, titre) = suivie.names();
                let menus: Vec<_> = PopupManager::popups_for_surface(&surface).collect();
                Some(Fenetre {
                    application,
                    titre,
                    position: place.boite.loc.into(),
                    taille: place.boite.size.into(),
                    ecran: self.monde.screen_of(suivie.numero),
                    etat: match place.etat {
                        kinesis_core::Etat::Rangee => EtatFenetre::Rangee,
                        kinesis_core::Etat::Flottante => EtatFenetre::Flottante,
                        kinesis_core::Etat::Pleine(Plein::Entier) => EtatFenetre::PleinEcran,
                        kinesis_core::Etat::Pleine(Plein::Maximise) => EtatFenetre::Maximisee,
                    },
                    active: clavier.as_ref() == Some(&surface)
                        || menus
                            .iter()
                            .any(|(menu, _)| clavier.as_ref() == Some(menu.wl_surface())),
                    menus: menus
                        .iter()
                        .map(|(menu, position)| {
                            let position = place.boite.loc + *position;
                            (position.into(), menu.geometry().size.into())
                        })
                        .collect(),
                })
            })
            .collect();
        Etat {
            camera: (
                self.sorties[0].camera[0].position,
                self.sorties[0].camera[1].position,
            ),
            ecran: (self.active_cell().colonne, self.active_cell().ligne),
            numero: self.active_number(),
            sous_mode: self.sous_mode.clone(),
            en_mouvement: self.is_moving(),
            en_attente: self.transaction.is_some(),
            zoom: self.zoom.facteur,
            recul: self.plane_factor(self.mouse_output()),
            rangement: self.layout_name().to_owned(),
            ilots: self.describe_islands(),
            carte: self.is_map_shown(),
            images: self.images,
            erreur: self.annonce.as_ref().map(|a| a.message().to_owned()),
            rendus: self
                .sorties
                .iter()
                .zip(&self.rendus)
                .enumerate()
                .map(|(position, (sortie, rendus))| Rendus {
                    rang: sortie.rang,
                    composees: rendus.composees,
                    directs: rendus.directs,
                    en_direct: self.surface.en_direct(position),
                    eligible: rendus.candidat,
                    dechirure: rendus.dechirure,
                    vrr_voulu: rendus.vrr_voulu,
                    vrr_arme: rendus.vrr_arme,
                    hdr_voulu: rendus.hdr_voulu,
                    hdr_arme: rendus.hdr_arme,
                    dix_bits_voulu: rendus.dix_bits_voulu,
                    profondeur: rendus.profondeur,
                    table: match rendus.teinte {
                        Some(_) => Some(kinesis_ipc::Table::Dessin),
                        None => rendus.table_carte.then_some(kinesis_ipc::Table::Carte),
                    },
                })
                .collect(),
            fenetres,
            veilleuses: self
                .veilleuses
                .iter()
                .filter_map(|v| {
                    let boite = v.place?.boite;
                    Some(kinesis_ipc::Veilleuse {
                        application: v.classe.clone(),
                        titre: v.titre.clone(),
                        position: boite.loc.into(),
                        taille: boite.size.into(),
                        en_route: v.wakes_up(),
                    })
                })
                .collect(),
        }
    }
}
