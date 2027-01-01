//! The tiles change together (DISP-4).
//!
//! A new split gives several windows a new size, and each client draws it in
//! its own time. Until the last one is ready, every window stays where it is
//! seen, and the images already drawn at the new size are held: then all of
//! it shows in the same image. A client that does not answer in time holds
//! nobody: the others go without it, and it is not waited for again until it
//! answers. Nothing here ever waits: a commit, or a timer, ends it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::Serial;
use smithay::wayland::compositor::{
    Barrier, CompositorHandler, add_blocker, add_pre_commit_hook, with_states,
};
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use tracing::debug;

use crate::etat::Kinesis;
use kinesis_core::Fenetre as Numero;

/// A change of several windows on its way.
pub struct Transaction {
    rang: u64,
    depuis: Instant,
    /// The configure each one still has to draw.
    attendues: BTreeMap<Numero, Serial>,
    /// What holds the images already drawn.
    barriere: Barrier,
    retenus: Vec<Client>,
}

/// Watches a surface from its birth: see [`Kinesis::holds_for_the_others`].
pub(crate) fn surveille(surface: &WlSurface) {
    add_pre_commit_hook::<Kinesis, _>(surface, |kinesis, _, surface| {
        kinesis.holds_for_the_others(surface);
    });
}

impl Kinesis {
    /// These windows were told a new size, by these configures: the change
    /// shows once they have all drawn it. One already on its way takes them
    /// in, and keeps its deadline.
    pub(crate) fn await_windows(&mut self, dites: Vec<(Numero, Serial)>) {
        let patience = self.configuration.reglages.fenetres.patience;
        if dites.is_empty() || patience == 0 {
            return;
        }
        if let Some(transaction) = &mut self.transaction {
            transaction.attendues.extend(dites);
            return;
        }
        self.transactions += 1;
        let rang = self.transactions;
        self.transaction = Some(Transaction {
            rang,
            depuis: Instant::now(),
            attendues: dites.into_iter().collect(),
            barriere: Barrier::new(false),
            retenus: Vec::new(),
        });
        let echeance = Timer::from_duration(Duration::from_millis(patience.into()));
        let posee = self
            .boucle
            .insert_source(echeance, move |_, (), kinesis: &mut Kinesis| {
                kinesis.end_late_transaction(rang);
                TimeoutAction::Drop
            });
        if posee.is_err() {
            // Without a deadline, a mute client would hold the others.
            self.transaction = None;
        }
    }

    /// Forgets the windows that are gone: nobody waits for them.
    pub(crate) fn drop_awaited(&mut self) {
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        let fenetres = &self.fenetres;
        transaction.attendues.retain(|numero, _| {
            let suivie = fenetres.iter().find(|f| f.numero == *numero);
            suivie.is_some_and(|f| f.place.is_some_and(|p| !p.cachee && !p.masquee))
        });
        let (rang, prete) = (transaction.rang, transaction.attendues.is_empty());
        if prete {
            self.end_soon(rang);
        }
    }

    fn end_soon(&self, rang: u64) {
        self.boucle.insert_idle(move |kinesis| {
            let prete = kinesis.transaction.as_ref();
            if prete.is_some_and(|t| t.rang == rang && t.attendues.is_empty()) {
                kinesis.end_transaction();
            }
        });
    }

    /// Holds the image of a window that drew its new size, as long as another
    /// one of the same change has not.
    fn holds_for_the_others(&mut self, surface: &WlSurface) {
        let prise = with_states(surface, |etats| {
            let role = etats.data_map.get::<XdgToplevelSurfaceData>()?;
            let role = role.lock().unwrap();
            role.last_acked.as_ref().map(|configure| configure.serial)
        });
        let Some(prise) = prise else { return };
        let suivie = self.fenetres.iter_mut().find(|f| {
            let sienne = f.surface();
            sienne.is_some_and(|s| s.as_ref() == surface)
        });
        let Some(suivie) = suivie else { return };
        let numero = suivie.numero;
        if suivie
            .muette_depuis
            .is_some_and(|dite| prise.is_no_older_than(&dite))
        {
            suivie.muette_depuis = None;
        }
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        let attendue = transaction.attendues.get(&numero);
        if !attendue.is_some_and(|attendue| prise.is_no_older_than(attendue)) {
            return;
        }
        transaction.attendues.remove(&numero);
        add_blocker(surface, transaction.barriere.clone());
        transaction.retenus.extend(surface.client());
        let (rang, prete) = (transaction.rang, transaction.attendues.is_empty());
        if prete {
            self.end_soon(rang);
        }
    }

    /// Time is up: the change shows with those that are ready.
    fn end_late_transaction(&mut self, rang: u64) {
        let Some(transaction) = self.transaction.as_ref().filter(|t| t.rang == rang) else {
            return;
        };
        let muettes = transaction.attendues.clone();
        for suivie in &mut self.fenetres {
            if let Some(dite) = muettes.get(&suivie.numero) {
                debug!(
                    fenetre = suivie.numero.0,
                    "taille sans réponse : on ne l'attend plus"
                );
                suivie.muette_depuis = Some(*dite);
            }
        }
        self.end_transaction();
    }

    fn end_transaction(&mut self) {
        let Some(transaction) = self.transaction.take() else {
            return;
        };
        debug!(duree = ?transaction.depuis.elapsed(), "les tuiles changent ensemble");
        transaction.barriere.signal();
        let affichage = self.affichage.clone();
        for client in transaction.retenus {
            let etat = self.client_compositor_state(&client);
            etat.blocker_cleared(self, &affichage);
        }
        self.place();
        self.redraw();
    }
}
