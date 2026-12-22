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
    /// The machine is about to sleep (`true`), or has just woken up.
    Sommeil(bool),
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
    /// True while the screen was put to sleep by the machine's suspension
    /// (and not by another console): on waking up, only then does the
    /// session take the screen back.
    pub(crate) suspendu: bool,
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
        let session = Proxy::new(
            &bus,
            LOGIND,
            chemin.clone(),
            "org.freedesktop.login1.Session",
        )?;
        // Kept for the fall-back: the session path, of the session itself.
        let chemin_de_seance = chemin.clone();
        let (siege, chemin): (String, OwnedObjectPath) = session.get_property("Seat")?;
        if siege.is_empty() {
            bail!("cette session n'a pas d'écran");
        }
        let siege = Proxy::new(&bus, LOGIND, chemin, "org.freedesktop.login1.Seat")?;

        // Listen before asking, so as not to miss any notice.
        let (envoi, reception) = channel::channel();
        let relai = envoi.clone();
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
        // The manager, not the session, tells of the machine's sleep: a
        // suspension goes through its `PrepareForSleep`.
        let sommeils = gestion.receive_signal("PrepareForSleep")?;
        std::thread::spawn(move || {
            for message in sommeils {
                let annonce = message.body().deserialize::<bool>().map(Annonce::Sommeil);
                match annonce {
                    Ok(annonce) => {
                        if relai.send(annonce).is_err() {
                            return;
                        }
                    }
                    Err(erreur) => warn!("annonce de sommeil illisible : {erreur}"),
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
        // From here on, a crash may give the session back to `logind`: the
        // fall-back will ask it through this very connection, the only one
        // `logind` accepts for it.
        crate::plantage::noter_seance(bus.clone(), chemin_de_seance);
        info!(siege = siege.path().as_str(), "session accordée par logind");
        Ok(Self {
            session,
            siege,
            pretes: HashMap::new(),
            suspendu: false,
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
        // The fall-back will release it if the compositor dies.
        crate::plantage::noter_appareil(numero);
        Ok(acces.into())
    }
}

impl Drop for Logind {
    fn drop(&mut self) {
        // logind puts the console back in order.
        let _ = self.session.call::<_, _, ()>("ReleaseControl", &());
        // The clean give back: the fall-back ledger has nothing to release.
        crate::plantage::oublier_appareils();
        crate::plantage::oublier_seance();
    }
}

impl Kinesis {
    fn handle_logind_notice(&mut self, annonce: Annonce) {
        if let Annonce::Sommeil(dort) = annonce {
            self.handle_machine_sleep(dort);
            return;
        }
        let Some(Acces::Logind(logind)) = &self.acces else {
            return;
        };
        let (a, b) = match &annonce {
            Annonce::Reprise(a, b, _) | Annonce::Rendu(a, b, _) => (*a, *b),
            Annonce::Sommeil(_) => unreachable!("sommeil traité plus haut"),
        };
        let numero = (a, b);
        let Some(chemin) = logind.pretes.get(&numero).cloned() else {
            return;
        };
        let est_ecran = chemin.starts_with("/dev/dri");
        match annonce {
            Annonce::Sommeil(_) => unreachable!(),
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
                    let resultat = crate::peripheriques::attach_device(
                        &self.boucle,
                        acces,
                        &chemin,
                        &self.configuration.reglages,
                    );
                    resultat.map(|branche| {
                        if let Some(branche) = branche {
                            crate::peripheriques::add_device(&mut self.peripheriques, branche);
                            // Its final name is known: its rule applies.
                            self.apply_device_settings();
                        }
                    })
                };
                if let Err(erreur) = resultat {
                    warn!("{} : {erreur:#}", chemin.display());
                }
                // The keyboard goes back to the window that had it: the
                // active window may have slipped out of the plan's memory
                // while the frames stopped.
                if let Some(&recente) = self.recentes.first() {
                    self.monde.focus(recente);
                }
                self.grant_keyboard();
                self.restart_image();
            }
        }
    }

    /// The machine is about to sleep (`true`), or has just woken up. The
    /// screen goes dark with it, and comes back whole: the kernel resets
    /// the card while the machine sleeps. If another console already holds
    /// the screen, both the darkening and the taking back stay its.
    pub(crate) fn handle_machine_sleep(&mut self, dort: bool) {
        let Some(Acces::Logind(logind)) = &mut self.acces else {
            return;
        };
        if dort {
            // A console switch already has the screen: it keeps it, and the
            // waking up will not take it back from it either.
            let deja_endormi = self.surface.screen().is_some_and(|ecran| ecran.is_asleep());
            logind.suspendu = !deja_endormi;
            if deja_endormi {
                return;
            }
            info!("veille : l'écran s'éteint");
            if let Some(ecran) = self.surface.screen() {
                ecran.sleep();
            }
            // Held keys will not tell us they are being released.
            self.release_all();
            return;
        }
        if !logind.suspendu {
            return;
        }
        logind.suspendu = false;
        info!("réveil : l'écran revient");
        let resultat = self
            .surface
            .screen()
            .map_or(Ok(()), crate::ecran::Ecran::wake);
        if let Err(erreur) = resultat {
            warn!("réveil : {erreur:#}");
        }
        self.restart_image();
    }
}
