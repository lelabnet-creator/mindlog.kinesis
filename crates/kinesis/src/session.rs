//! Who gives the screen and the keyboards to Kinesis.
//!
//! Usually it is `logind`: it lends them to the user sitting at the machine,
//! and takes them back when the console changes. Failing that, root opens
//! them itself.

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

/// What `logind` announces.
#[derive(Debug)]
enum Annonce {
    /// A device is taken back: `true` if it waits to have been released.
    Reprise(u32, u32, bool),
    /// A device is given back.
    Rendu(u32, u32, OwnedFd),
}

/// The access to the devices of the machine.
pub enum Acces {
    Direct,
    Logind(Logind),
}

pub struct Logind {
    session: Proxy<'static>,
    siege: Proxy<'static>,
    /// The path of each lent device, by its number.
    pretes: HashMap<(u32, u32), PathBuf>,
}

impl Acces {
    pub fn open_session(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        match Logind::connect(boucle) {
            Ok(logind) => Ok(Self::Logind(logind)),
            Err(erreur) if geteuid().is_root() => {
                info!("sans logind ({erreur:#}) : périphériques ouverts directement");
                Ok(Self::Direct)
            }
            Err(erreur) => Err(erreur.context("logind refuse la session")),
        }
    }

    /// Opens a device.
    pub fn open(&mut self, chemin: &Path) -> Result<OwnedFd> {
        match self {
            Self::Direct => Ok(File::options().read(true).write(true).open(chemin)?.into()),
            Self::Logind(logind) => logind.open(chemin),
        }
    }

    /// Switches to the virtual console `numero`.
    pub fn switch_console(&self, numero: u32) {
        if let Self::Logind(logind) = self
            && let Err(erreur) = logind.siege.call::<_, _, ()>("SwitchTo", &(numero,))
        {
            warn!("console {numero} : {erreur}");
        }
    }
}

impl Logind {
    fn connect(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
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

        // Listen before asking, so as not to miss any notice.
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
                    kinesis.handle_logind_notice(annonce);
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

    fn open(&mut self, chemin: &Path) -> Result<OwnedFd> {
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
        // logind puts the console back in order.
        let _ = self.session.call::<_, _, ()>("ReleaseControl", &());
    }
}

impl Kinesis {
    fn handle_logind_notice(&mut self, annonce: Annonce) {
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
                    if let Some(ecran) = self.surface.screen() {
                        ecran.sleep();
                    }
                }
                // Held keys will not tell us they are being released.
                self.release_all();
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
                    let ecran = self.surface.screen();
                    ecran.map_or(Ok(()), crate::ecran::Ecran::wake)
                } else {
                    // The kernel cut the old access: this one replaces it.
                    crate::peripheriques::attach_device(&self.boucle, acces).map(|branche| {
                        if let Some(branche) = branche {
                            crate::peripheriques::add_device(&mut self.peripheriques, branche);
                        }
                    })
                };
                if let Err(erreur) = resultat {
                    warn!("{} : {erreur:#}", chemin.display());
                }
                self.sorties[0].degats =
                    smithay::backend::renderer::damage::OutputDamageTracker::from_output(
                        self.sortie(),
                    );
                self.redraw();
                // An image asked during the sleep is still waiting: no scan
                // will come to wake it anymore.
                self.render_if_ready();
            }
        }
    }
}
