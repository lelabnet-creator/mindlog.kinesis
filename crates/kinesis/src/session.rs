//! Qui donne l'écran et les claviers à Kinesis.
//!
//! D'ordinaire c'est `logind` : il les prête à l'utilisateur assis devant la
//! machine, et les reprend quand on change de console. À défaut, root les
//! ouvre lui-même.

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::channel::{self, Event};
use smithay::reexports::rustix::fs::{major, minor};
use smithay::reexports::rustix::process::geteuid;
use tracing::{info, warn};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedFd as FdRecu, OwnedObjectPath};

use crate::etat::Kinesis;

const LOGIND: &str = "org.freedesktop.login1";

/// Ce que `logind` annonce.
#[derive(Debug)]
enum Annonce {
    /// Un périphérique est repris : `true` s'il attend qu'on l'ait lâché.
    Reprise(u32, u32, bool),
    /// Un périphérique est rendu.
    Rendu(u32, u32, OwnedFd),
}

/// L'accès aux périphériques de la machine.
pub enum Acces {
    Direct,
    Logind(Logind),
}

pub struct Logind {
    session: Proxy<'static>,
    siege: Proxy<'static>,
    /// Le chemin de chaque périphérique prêté, par son numéro.
    pretes: HashMap<(u32, u32), PathBuf>,
}

impl Acces {
    pub fn ouvrir_session(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        match Logind::prendre(boucle) {
            Ok(logind) => Ok(Self::Logind(logind)),
            Err(erreur) if geteuid().is_root() => {
                info!("sans logind ({erreur:#}) : périphériques ouverts directement");
                Ok(Self::Direct)
            }
            Err(erreur) => Err(erreur.context("logind refuse la session")),
        }
    }

    /// Ouvre un périphérique.
    pub fn ouvrir(&mut self, chemin: &Path) -> Result<OwnedFd> {
        match self {
            Self::Direct => Ok(File::options().read(true).write(true).open(chemin)?.into()),
            Self::Logind(logind) => logind.ouvrir(chemin),
        }
    }

    /// Passe à la console virtuelle `numero`.
    pub fn changer_de_console(&self, numero: u32) {
        if let Self::Logind(logind) = self
            && let Err(erreur) = logind.siege.call::<_, _, ()>("SwitchTo", &(numero,))
        {
            warn!("console {numero} : {erreur}");
        }
    }
}

impl Logind {
    fn prendre(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        let bus = Connection::system().context("bus système")?;
        let gestion = Proxy::new(
            &bus,
            LOGIND,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )?;
        let numero = std::env::var("XDG_SESSION_ID").context("XDG_SESSION_ID absent")?;
        let chemin: OwnedObjectPath = gestion.call("GetSession", &(numero,))?;
        let session = Proxy::new(&bus, LOGIND, chemin, "org.freedesktop.login1.Session")?;
        let (siege, chemin): (String, OwnedObjectPath) = session.get_property("Seat")?;
        if siege.is_empty() {
            bail!("cette session n'a pas d'écran");
        }
        let siege = Proxy::new(&bus, LOGIND, chemin, "org.freedesktop.login1.Seat")?;

        // Écouter avant de demander, pour ne manquer aucune annonce.
        let (envoi, reception) = channel::channel();
        let annonces = session.receive_all_signals()?;
        std::thread::spawn(move || {
            for message in annonces {
                let nom = message.header().member().map(ToString::to_string);
                let corps = message.body();
                let annonce = match nom.as_deref() {
                    Some("PauseDevice") => corps
                        .deserialize::<(u32, u32, String)>()
                        .map(|(a, b, genre)| Annonce::Reprise(a, b, genre == "pause")),
                    Some("ResumeDevice") => corps
                        .deserialize::<(u32, u32, FdRecu)>()
                        .map(|(a, b, acces)| Annonce::Rendu(a, b, acces.into())),
                    _ => continue,
                };
                match annonce {
                    Ok(annonce) => {
                        if envoi.send(annonce).is_err() {
                            return;
                        }
                    }
                    Err(erreur) => warn!("annonce de logind illisible : {erreur}"),
                }
            }
        });
        boucle
            .handle()
            .insert_source(reception, |evenement, (), kinesis| {
                if let Event::Msg(annonce) = evenement {
                    kinesis.annonce(annonce);
                }
            })
            .map_err(|erreur| erreur.error)?;

        session
            .call::<_, _, ()>("TakeControl", &(false,))
            .context("un autre compositeur tient déjà la session")?;
        info!(siege = siege.path().as_str(), "session accordée par logind");
        Ok(Self {
            session,
            siege,
            pretes: HashMap::new(),
        })
    }

    fn ouvrir(&mut self, chemin: &Path) -> Result<OwnedFd> {
        let numero = chemin.metadata()?.rdev();
        let numero = (major(numero), minor(numero));
        let (acces, inactif): (FdRecu, bool) = self.session.call("TakeDevice", &numero)?;
        if inactif {
            warn!("{} est prêté endormi", chemin.display());
        }
        self.pretes.insert(numero, chemin.to_owned());
        Ok(acces.into())
    }
}

impl Drop for Logind {
    fn drop(&mut self) {
        // logind remet la console en état.
        let _ = self.session.call::<_, _, ()>("ReleaseControl", &());
    }
}

impl Kinesis {
    fn annonce(&mut self, annonce: Annonce) {
        let Some(Acces::Logind(logind)) = &self.acces else {
            return;
        };
        let (Annonce::Reprise(a, b, _) | Annonce::Rendu(a, b, _)) = &annonce;
        let numero = (*a, *b);
        let Some(chemin) = logind.pretes.get(&numero).cloned() else {
            return;
        };
        let est_ecran = chemin.starts_with("/dev/dri");
        match annonce {
            Annonce::Reprise(_, _, attendu) => {
                if est_ecran {
                    info!("écran repris : une autre console est affichée");
                    if let Some(ecran) = self.surface.ecran() {
                        ecran.endormir();
                    }
                }
                // Les touches tenues ne nous diront pas qu'on les relâche.
                self.lacher();
                if attendu
                    && let Some(Acces::Logind(logind)) = &self.acces
                    && let Err(erreur) = logind
                        .session
                        .call::<_, _, ()>("PauseDeviceComplete", &numero)
                {
                    warn!("{} : {erreur}", chemin.display());
                }
            }
            Annonce::Rendu(_, _, acces) => {
                let resultat = if est_ecran {
                    info!("écran rendu");
                    let ecran = self.surface.ecran();
                    ecran.map_or(Ok(()), crate::ecran::Ecran::reveiller)
                } else {
                    // Le noyau a coupé l'ancien accès : celui-ci le remplace.
                    crate::peripheriques::brancher(&self.boucle, acces).map(|branche| {
                        if let Some(branche) = branche {
                            crate::peripheriques::ajouter(&mut self.peripheriques, branche);
                        }
                    })
                };
                if let Err(erreur) = resultat {
                    warn!("{} : {erreur:#}", chemin.display());
                }
                self.degats = smithay::backend::renderer::damage::OutputDamageTracker::from_output(
                    &self.sortie,
                );
                self.redessiner();
                // Une image demandée pendant le sommeil attend toujours : plus
                // aucun balayage ne viendra la réveiller.
                self.image_voulue();
            }
        }
    }
}
