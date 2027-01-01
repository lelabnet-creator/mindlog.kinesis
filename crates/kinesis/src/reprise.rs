//! The session comes back (DRI-6): after a restart, a crash or a power cut,
//! the windows stand where they stood and the view is where it was.
//!
//! What the plan holds — screens, tiles, boxes, groups, pinned windows — is
//! written to the database of settings a moment after each change, with the
//! way each program was started. At the next start the plan is taken back
//! as it was, every window as a sleeping one (DRI-5), and its program is
//! started again: its window takes its place back, whatever the order they
//! come in. The ones that were asleep stay so, without their image.
//!
//! The programs start afresh: what they held is theirs to keep. A window
//! that nothing tells how to start again leaves its place to the others.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use kinesis_base::Base;
use kinesis_core::{Fenetre as Numero, Monde};
use serde::{Deserialize, Serialize};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use tracing::{info, warn};

use crate::etat::{Kinesis, lineage};
use crate::reglages::Rangement;
use crate::veille::{Relance, Veilleuse, command_of};

/// How long after a change it is written: a drag makes a hundred of them.
const DELAI: Duration = Duration::from_millis(400);
/// Past that time, the windows that came back did not bring Kinesis down.
const EPREUVE: Duration = Duration::from_secs(10);
/// The rows of the database.
const ETAT: &str = "etat";
const REPRISE: &str = "reprise";

/// What is kept of a session.
#[derive(Serialize, Deserialize)]
struct Gardee {
    monde: Monde,
    zoom: f64,
    /// The names of the screens.
    noms: BTreeMap<u32, String>,
    /// The layout chosen at run time, against the configuration.
    rangement: Option<Rangement>,
    /// The layout chosen for one screen.
    #[serde(default)]
    rangements: BTreeMap<u32, kinesis_core::tuiles::Rangement>,
    fenetres: Vec<Gardienne>,
    /// Where the last window of each program stood on the free plan.
    #[serde(default)]
    dernieres: BTreeMap<String, (f64, f64)>,
    /// The islands put aside under their name.
    #[serde(default)]
    ilots: crate::ilots::Gardes,
}

/// A window, and how to have it back.
#[derive(Serialize, Deserialize)]
struct Gardienne {
    numero: u64,
    classe: String,
    titre: String,
    commande: Vec<String>,
    dossier: Option<PathBuf>,
    endormie: bool,
    /// The process that held it: several windows may share one.
    pid: Option<u32>,
}

/// Writes the session, apart: the display never waits for the disk.
#[derive(Default)]
pub struct Memoire {
    ecrivain: Option<(Sender<String>, JoinHandle<()>)>,
    /// A write is on its way.
    prevue: bool,
    /// What was last written.
    ecrite: String,
    /// The programs the start launches by itself: they come back alone.
    du_demarrage: Vec<u32>,
}

impl Memoire {
    fn open(base: &Base) -> Result<Self> {
        let base = base.access()?;
        let (envoi, attente) = channel::<String>();
        let fil = std::thread::Builder::new()
            .name("session".into())
            .spawn(move || {
                while let Ok(mut texte) = attente.recv() {
                    // Only the last one matters.
                    while let Ok(suivant) = attente.try_recv() {
                        texte = suivant;
                    }
                    if let Err(erreur) = base.write_session(ETAT, &texte) {
                        warn!("session non écrite : {erreur}");
                    }
                }
            })?;
        Ok(Self {
            ecrivain: Some((envoi, fil)),
            ..Self::default()
        })
    }
}

impl Kinesis {
    /// Takes the last session back, then keeps this one. The programs already
    /// started are those of the configuration.
    pub fn restore_session(&mut self) {
        if !self.configuration.reglages.session.reprendre {
            return;
        }
        let Some(base) = &self.base else {
            return;
        };
        match Memoire::open(base) {
            Ok(memoire) => self.memoire = memoire,
            Err(erreur) => {
                warn!("la session ne sera pas gardée : {erreur:#}");
                return;
            }
        }
        self.memoire.du_demarrage = self
            .programmes
            .iter()
            .map(std::process::Child::id)
            .collect();
        if let Err(erreur) = self.take_session_back() {
            warn!("session précédente non reprise : {erreur:#}");
        }
    }

    fn take_session_back(&mut self) -> Result<()> {
        let base = self.base.as_ref().context("pas de base")?;
        let Some(texte) = base.read_session(ETAT)? else {
            return Ok(());
        };
        // The last start took a session back and died of it, or right after:
        // this one starts empty, or it would never end.
        if base.read_session(REPRISE)?.is_some() {
            base.forget_session()?;
            warn!("la dernière reprise a mal fini : session neuve");
            return Ok(());
        }
        let gardee: Gardee = serde_json::from_str(&texte)?;
        base.write_session(REPRISE, "en cours")?;
        let source = Timer::from_duration(EPREUVE);
        self.boucle
            .insert_source(source, |_, (), kinesis| {
                kinesis.end_of_trial();
                TimeoutAction::Drop
            })
            .map_err(|erreur| anyhow::anyhow!("{erreur}"))?;
        self.replay(gardee);
        Ok(())
    }

    /// The session taken back holds: the next start may trust it.
    fn end_of_trial(&self) {
        if let Some(base) = &self.base
            && let Err(erreur) = base.forget_session_key(REPRISE)
        {
            warn!("{erreur}");
        }
    }

    fn replay(&mut self, gardee: Gardee) {
        if let Some(rangement) = gardee.rangement {
            self.rangement_choisi = Some(rangement);
            self.configuration.reglages.fenetres.rangement = rangement;
        }
        self.rangements_choisis = gardee.rangements;
        let mut monde = gardee.monde;
        // The screen, the bars and the settings are those of today.
        let regles = self.configuration.reglages.rules();
        monde.configure(self.monde.plan(), self.reserve, regles);
        if self.configuration.regles.is_empty() {
            let ecrans: Vec<_> = monde.screens().map(|(numero, ..)| numero).collect();
            for numero in ecrans {
                monde.customize(numero, None);
            }
        }
        for sortie in &self.sorties {
            monde.prepare(sortie.numero);
        }
        let connues: Vec<_> = gardee.fenetres.iter().map(|f| Numero(f.numero)).collect();
        for numero in monde.every_window() {
            self.prochain = self.prochain.max(numero.0);
            if !connues.contains(&numero) {
                monde.close(numero);
            }
        }
        self.monde = monde;
        self.dernier = self.monde.active_screen();
        self.noms.extend(gardee.noms);
        self.dernieres = gardee.dernieres;
        self.ilots_gardes = gardee.ilots;
        // One start for all the windows of a process.
        let mut meneuses: BTreeMap<u32, Numero> = BTreeMap::new();
        let mut a_lancer = Vec::new();
        let mut suiveuses = Vec::new();
        for f in gardee.fenetres {
            let numero = Numero(f.numero);
            let relance = Relance {
                commande: f.commande,
                dossier: f.dossier.filter(|dossier| dossier.is_dir()),
            };
            let noms = (f.classe, f.titre);
            self.veilleuses
                .push(Veilleuse::new(numero, noms, relance, None));
            if f.endormie {
                continue;
            }
            match f.pid.and_then(|pid| meneuses.get(&pid).copied()) {
                Some(meneuse) => suiveuses.push((numero, meneuse)),
                None => {
                    if let Some(pid) = f.pid {
                        meneuses.insert(pid, numero);
                    }
                    a_lancer.push(numero);
                }
            }
        }
        info!("session reprise : {} fenêtres", self.veilleuses.len());
        self.arrange();
        // The view is there at once: nothing glides at a start.
        self.aim_cameras(true);
        self.arrange();
        self.set_zoom(gardee.zoom);
        for numero in a_lancer {
            let cible = crate::hl::Cible::Numero(numero.0);
            if let Err(erreur) = self.wake_up(&cible) {
                // Its image stays, to try again.
                warn!("fenêtre non relancée : {erreur:#}");
            }
        }
        for (suiveuse, meneuse) in suiveuses {
            self.wake_with(suiveuse, meneuse);
        }
    }

    /// Something moved: the session will be written in a moment.
    pub fn remember_session(&mut self) {
        if self.memoire.ecrivain.is_none() || self.memoire.prevue {
            return;
        }
        let source = Timer::from_duration(DELAI);
        let posee = self.boucle.insert_source(source, |_, (), kinesis| {
            kinesis.memoire.prevue = false;
            kinesis.write_session();
            TimeoutAction::Drop
        });
        self.memoire.prevue = posee.is_ok();
    }

    fn write_session(&mut self) {
        let texte = match serde_json::to_value(self.session()) {
            // Through a value: its keys are in order, a same session gives
            // the same text.
            Ok(valeur) => valeur.to_string(),
            Err(erreur) => {
                warn!("session illisible : {erreur}");
                return;
            }
        };
        if texte == self.memoire.ecrite {
            return;
        }
        if let Some((envoi, _)) = &self.memoire.ecrivain {
            let _ = envoi.send(texte.clone());
        }
        self.memoire.ecrite = texte;
    }

    /// Kinesis stops: the last word goes to the disk.
    pub fn close_session(&mut self) {
        if self.memoire.ecrivain.is_none() {
            return;
        }
        self.write_session();
        self.end_of_trial();
        if let Some((envoi, fil)) = self.memoire.ecrivain.take() {
            drop(envoi);
            let _ = fil.join();
        }
    }

    fn session(&self) -> Gardee {
        // What started Kinesis cannot be started from it.
        let ancetres: Vec<_> = lineage(std::process::id()).collect();
        let ouvertes = self.fenetres.iter().filter(|suivie| {
            suivie.ouverte.is_some() && !suivie.is_dialog() && suivie.coucher.is_none()
        });
        let vives = ouvertes.filter_map(|suivie| {
            let pid = self.owner_of(suivie)?;
            if ancetres.contains(&pid) || self.starts_alone(pid) {
                return None;
            }
            let relance = command_of(pid)?;
            let (classe, titre) = suivie.names();
            Some(Gardienne {
                numero: suivie.numero.0,
                classe,
                titre,
                commande: relance.commande,
                dossier: relance.dossier,
                endormie: false,
                pid: Some(pid),
            })
        });
        let endormies = self.veilleuses.iter().map(|v| Gardienne {
            numero: v.numero.0,
            classe: v.classe.clone(),
            titre: v.titre.clone(),
            commande: v.relance.commande.clone(),
            dossier: v.relance.dossier.clone(),
            // One that is starting was awake.
            endormie: !v.wakes_up(),
            pid: None,
        });
        Gardee {
            zoom: self.zoom.facteur,
            noms: self.noms.clone().into_iter().collect(),
            // A setting written since then has the last word.
            rangement: self
                .rangement_choisi
                .filter(|choisi| *choisi == self.configuration.reglages.fenetres.rangement),
            rangements: self.rangements_choisis.clone(),
            dernieres: self.dernieres.clone(),
            ilots: self.ilots_gardes.clone(),
            fenetres: vives.chain(endormies).collect(),
            monde: self.monde.clone(),
        }
    }

    /// True for a program the start launches: itself, or through a shell.
    fn starts_alone(&self, pid: u32) -> bool {
        let lances = &self.memoire.du_demarrage;
        lances.contains(&pid)
            || lineage(pid).nth(1).is_some_and(|parent| {
                lances.contains(&parent)
                    && command_of(parent).is_some_and(|relance| {
                        let nom = relance.commande[0].rsplit('/').next();
                        matches!(nom, Some("sh" | "bash" | "dash" | "zsh"))
                    })
            })
    }

    /// The programs of the command line are part of the start.
    pub fn launch_at_start(&mut self, commande: &[String]) -> Result<()> {
        let pid = self.launch_in(commande, Vec::new(), None)?;
        self.memoire.du_demarrage.push(pid);
        Ok(())
    }

    /// This window comes back with the start of that one.
    fn wake_with(&mut self, suiveuse: Numero, meneuse: Numero) {
        let mut veilleuses = self.veilleuses.iter();
        let lance = veilleuses.find(|v| v.numero == meneuse);
        let Some((pid, _)) = lance.and_then(|v| v.reveil) else {
            return;
        };
        if let Some(v) = self.veilleuses.iter_mut().find(|v| v.numero == suiveuse) {
            v.reveil = Some((pid, Instant::now()));
        }
    }
}
