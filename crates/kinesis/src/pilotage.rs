//! Le socket de pilotage : une demande par ligne, une réponse par ligne.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use anyhow::{Context, Result};
use kinesis_core::{Case, Plein};
use kinesis_ipc::{Demande, Etat, EtatFenetre, Fenetre, Reponse};
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::desktop::PopupManager;
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction, generic::Generic,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use tracing::warn;

use crate::entrees::BOUTON_GAUCHE;
use crate::etat::Kinesis;

/// Au-delà, la ligne n'est pas une demande : on coupe.
const LIGNE_MAX: usize = 64 * 1024;

/// Ouvre le socket et sert les demandes sans jamais bloquer la boucle.
pub fn ecouter(boucle: &EventLoop<'static, Kinesis>, socket: &Path) -> Result<()> {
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
                    if let Err(erreur) = suivre(&poignee, flux) {
                        warn!("pilotage : {erreur:#}");
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// Lit une demande à mesure qu'elle arrive, puis y répond.
fn suivre(poignee: &LoopHandle<'static, Kinesis>, flux: UnixStream) -> Result<()> {
    flux.set_nonblocking(true)?;
    let mut recu = Vec::new();
    poignee
        .insert_source(
            Generic::new(flux, Interest::READ, Mode::Level),
            move |_, flux, kinesis| {
                let mut morceau = [0; 4096];
                // SAFETY: on lit et on écrit dans le flux sans le remplacer.
                #[allow(unsafe_code)]
                let flux = unsafe { flux.get_mut() };
                match flux.read(&mut morceau) {
                    Ok(0) => return Ok(PostAction::Remove),
                    Ok(lus) => recu.extend_from_slice(&morceau[..lus]),
                    Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => {
                        return Ok(PostAction::Continue);
                    }
                    Err(_) => return Ok(PostAction::Remove),
                }
                let Some(fin) = recu.iter().position(|&octet| octet == b'\n') else {
                    return Ok(if recu.len() > LIGNE_MAX {
                        PostAction::Remove
                    } else {
                        PostAction::Continue
                    });
                };
                let reponse = match serde_json::from_slice(&recu[..fin]) {
                    Ok(demande) => kinesis.repondre(demande),
                    Err(erreur) => Reponse::Erreur(format!("demande illisible : {erreur}")),
                };
                if let Ok(mut ligne) = serde_json::to_vec(&reponse) {
                    ligne.push(b'\n');
                    // Le demandeur peut être parti : ce n'est pas notre affaire.
                    let _ = flux.write_all(&ligne);
                }
                Ok(PostAction::Remove)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

impl Kinesis {
    fn repondre(&mut self, demande: Demande) -> Reponse {
        let fait = |resultat: Result<()>| match resultat {
            Ok(()) => Reponse::Fait,
            Err(erreur) => Reponse::Erreur(format!("{erreur:#}")),
        };
        match demande {
            Demande::Etat => Reponse::Etat(self.etat()),
            Demande::Lancer(commande) => fait(self.lancer(&commande, Vec::new())),
            Demande::Ecran { colonne, ligne } => {
                self.visiter(Case { colonne, ligne });
                Reponse::Fait
            }
            Demande::Touche { code, enfoncee } => {
                let etat = if enfoncee {
                    KeyState::Pressed
                } else {
                    KeyState::Released
                };
                // XKB numérote les touches à partir de 8.
                self.frapper(Keycode::new(code.saturating_add(8)), etat, InputTime::now());
                Reponse::Fait
            }
            Demande::Souris { x, y, bouton } => {
                let temps = InputTime::now();
                self.souris((x, y).into(), temps);
                if let Some(enfonce) = bouton {
                    let etat = if enfonce {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    };
                    self.bouton(BOUTON_GAUCHE, etat, temps);
                }
                Reponse::Fait
            }
            Demande::Bouton { code, enfonce } => {
                let etat = if enfonce {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                self.bouton(code, etat, InputTime::now());
                Reponse::Fait
            }
            Demande::Molette(crans) => {
                let trame = AxisFrame::new(InputTime::now()).source(AxisSource::Wheel);
                let trame = trame.value(Axis::Vertical, f64::from(crans) * 15.0);
                self.molette(trame.v120(Axis::Vertical, crans * 120));
                Reponse::Fait
            }
            Demande::Touches(touches) => {
                self.jouer(&touches);
                Reponse::Fait
            }
            Demande::Capture(fichier) => fait(self.capturer(&fichier)),
            Demande::Annuler => match crate::base::annuler(self) {
                Ok(dits) => Reponse::Erreur(format!("annulé : {dits}")),
                Err(erreur) => Reponse::Erreur(format!("{erreur:#}")),
            },
            Demande::Exporter(fichier) => {
                fait(crate::base::exporter(self, &fichier))
            }
            Demande::Importer(fichier) => {
                fait(crate::base::importer(self, &fichier))
            }
            Demande::Quitter => {
                self.arret.stop();
                Reponse::Fait
            }
        }
    }

    fn etat(&self) -> Etat {
        let clavier = self
            .siege
            .get_keyboard()
            .and_then(|clavier| clavier.current_focus());
        let fenetres = self
            .fenetres
            .iter()
            .filter_map(|suivie| {
                let place = suivie.place?;
                let surface = suivie.surface()?.clone();
                let (application, titre) = with_states(&surface, |etats| {
                    let donnees = etats
                        .data_map
                        .get::<XdgToplevelSurfaceData>()?
                        .lock()
                        .ok()?;
                    Some((donnees.app_id.clone(), donnees.title.clone()))
                })?;
                let menus: Vec<_> = PopupManager::popups_for_surface(&surface).collect();
                Some(Fenetre {
                    application: application.unwrap_or_default(),
                    titre: titre.unwrap_or_default(),
                    position: place.boite.loc.into(),
                    taille: place.boite.size.into(),
                    ecran: self.monde.ou(suivie.numero),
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
            camera: (self.camera[0].position, self.camera[1].position),
            ecran: (self.case().colonne, self.case().ligne),
            numero: self.monde.actif(),
            sous_mode: self.sous_mode.clone(),
            en_mouvement: self.en_mouvement(),
            images: self.images,
            erreur: self.annonce.as_ref().map(|a| a.texte().to_owned()),
            fenetres,
        }
    }
}
