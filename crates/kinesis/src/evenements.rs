//! The event socket of Hyprland: `.socket2.sock`, next to the one of the
//! requests. Each event leaves to everyone listening, in one line
//! `name>>data`. Hyprland 0.57.2 checks them in `tests/essais/evenements.rs`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{ErrorKind, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use anyhow::{Context, Result};
use kinesis_core::{Etat, Fenetre as Numero};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};

use crate::etat::Kinesis;

/// Beyond this, the client no longer follows: Hyprland cuts it too.
const FILE_MAX: usize = 64;

/// The event socket, and those listening to them.
pub struct Public {
    clients: Vec<Client>,
}

struct Client {
    flux: UnixStream,
    /// What remains to be written, one event per entry.
    file: VecDeque<Vec<u8>>,
    /// The write watcher, as long as its queue is not empty.
    jeton: Option<RegistrationToken>,
}

impl Client {
    /// Advances the writing. False: it is lost.
    fn serve(&mut self, boucle: &LoopHandle<'static, Kinesis>) -> bool {
        while let Some(ligne) = self.file.front().cloned() {
            match self.flux.write(&ligne) {
                Ok(0) => return false,
                Ok(ecrits) => {
                    let ligne = self.file.pop_front().unwrap();
                    if ecrits < ligne.len() {
                        self.file.push_front(ligne[ecrits..].to_vec());
                    }
                }
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return false,
            }
        }
        if self.file.is_empty() {
            if let Some(jeton) = self.jeton.take() {
                boucle.remove(jeton);
            }
        } else if self.jeton.is_none()
            && let Ok(flux) = self.flux.try_clone()
        {
            // It reads slower than we write: we will come back to it.
            let fd = self.flux.as_raw_fd();
            let source = Generic::new(flux, Interest::WRITE, Mode::Level);
            if let Ok(jeton) = boucle.insert_source(source, move |_, _, kinesis| {
                let boucle = kinesis.boucle.clone();
                let vivant = kinesis
                    .public
                    .as_mut()
                    .is_some_and(|public| public.resume(fd, &boucle));
                Ok(if vivant {
                    PostAction::Continue
                } else {
                    PostAction::Remove
                })
            }) {
                self.jeton = Some(jeton);
            }
        }
        true
    }
}

/// Opens the event socket in the directory of the instance.
pub fn listen_events(dossier: &Path, boucle: &LoopHandle<'static, Kinesis>) -> Result<Public> {
    let ecoute = UnixListener::bind(dossier.join(".socket2.sock"))
        .with_context(|| format!("socket dans {}", dossier.display()))?;
    ecoute.set_nonblocking(true)?;
    boucle
        .insert_source(
            Generic::new(ecoute, Interest::READ, Mode::Level),
            move |_, ecoute, kinesis| {
                while let Ok((flux, _)) = ecoute.accept() {
                    let _ = flux.set_nonblocking(true);
                    if let Some(public) = kinesis.public.as_mut() {
                        public.clients.push(Client {
                            flux,
                            file: VecDeque::new(),
                            jeton: None,
                        });
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(Public {
        clients: Vec::new(),
    })
}

impl Public {
    /// Writes an event to each, several times if it reads slowly.
    fn emit(&mut self, ligne: Vec<u8>, boucle: &LoopHandle<'static, Kinesis>) {
        let mut vivants = Vec::with_capacity(self.clients.len());
        for mut client in self.clients.drain(..) {
            // It does not read fast enough: it is dropped, the way Hyprland
            // does.
            if client.file.len() < FILE_MAX {
                client.file.push_back(ligne.clone());
                if client.serve(boucle) {
                    vivants.push(client);
                }
            }
        }
        self.clients = vivants;
    }

    /// Writing to this client is possible again. False: it left.
    fn resume(&mut self, fd: RawFd, boucle: &LoopHandle<'static, Kinesis>) -> bool {
        let rang = self
            .clients
            .iter()
            .position(|client| client.flux.as_raw_fd() == fd);
        rang.is_some_and(|rang| self.clients[rang].serve(boucle))
    }
}

/// `name>>data`, on one line: the data fits in 1024 bytes and holds no line
/// feed.
fn to_line(nom: &str, donnees: &str) -> Vec<u8> {
    let mut ligne = Vec::with_capacity(nom.len() + donnees.len().min(1024) + 2);
    ligne.extend_from_slice(nom.as_bytes());
    ligne.extend_from_slice(b">>");
    ligne.extend_from_slice(donnees.as_bytes().get(..1024).unwrap_or(donnees.as_bytes()));
    for octet in &mut ligne[nom.len() + 2..] {
        if *octet == b'\n' {
            *octet = b' ';
        }
    }
    ligne.push(b'\n');
    ligne
}

/// What was just said, so as to only say again what changes.
#[derive(Default)]
pub(crate) struct Instantane {
    actif: u32,
    active: Option<Numero>,
    /// The screen of each placed window; a pinned one has none.
    ecrans: BTreeMap<u64, u32>,
    flottantes: BTreeSet<u64>,
    epinglees: BTreeSet<u64>,
    /// The screens counted: not empty, or active, or persistent.
    comptes: BTreeSet<String>,
    /// True if a window covers its screen.
    couvre: bool,
}

impl Kinesis {
    /// Tells an event to those listening to the socket of Hyprland.
    pub fn emit_event(&mut self, nom: &str, donnees: &str) {
        let Some(public) = &mut self.public else {
            return;
        };
        if public.clients.is_empty() {
            return;
        }
        public.emit(to_line(nom, donnees), &self.boucle);
    }

    /// What can be seen now, without anything that changes once out of twice.
    pub(crate) fn snapshot(&self) -> Instantane {
        let mut un = Instantane {
            actif: self.monde.active_screen(),
            active: self.monde.active(),
            ..Default::default()
        };
        un.comptes = self
            .describe_screens()
            .map(|fiche| fiche.address())
            .collect();
        for suivie in &self.fenetres {
            let Some(place) = suivie.place else {
                continue;
            };
            let numero = suivie.numero.0;
            match place.etat {
                Etat::Flottante => {
                    un.flottantes.insert(numero);
                }
                Etat::Pleine(_) => un.couvre = true,
                Etat::Rangee => {}
            }
            if place.epinglee {
                un.epinglees.insert(numero);
            } else if let Some(ecran) = self.monde.screen_of(suivie.numero) {
                un.ecrans.insert(numero, ecran);
            }
        }
        un
    }

    /// Tells what changed since the last time, in Hyprland's order: the
    /// created screens, the moved windows, the focus, the screen left, the
    /// destroyed screens, the pinned, the floating, the full screen.
    pub(crate) fn report_changes(&mut self) {
        let maintenant = self.snapshot();
        let avant = std::mem::take(&mut self.dernier_instantane);
        for numero in &maintenant.comptes - &avant.comptes {
            self.emit_event("createworkspace", &numero);
            self.emit_event("createworkspacev2", &format!("{numero},{numero}"));
        }
        for (fenetre, ecran) in &maintenant.ecrans {
            // A window that settles does not "move": it opens.
            if avant.ecrans.get(fenetre).is_none_or(|avant| avant == ecran) {
                continue;
            }
            let adresse = self.address_of(Numero(*fenetre));
            let nom = self.describe_screen(*ecran).address();
            self.emit_event("movewindow", &format!("{adresse},{nom}"));
            self.emit_event("movewindowv2", &format!("{adresse},{nom},{nom}"));
        }
        let changee = maintenant.active != avant.active;
        let bouge = maintenant.actif != avant.actif;
        // The focus given back to a moved window: told before the screen
        // change, the way Hyprland does when it refocuses it while placing it.
        let refocus = self.refocus.take().is_some();
        if changee || bouge || refocus {
            let (classe, titre) = maintenant
                .active
                .and_then(|active| self.names_of(active))
                .unwrap_or_default();
            let adresse = maintenant
                .active
                .map(|active| self.address_of(active))
                .unwrap_or_default();
            if changee || refocus {
                self.emit_active_window(&classe, &titre, &adresse);
            }
            if bouge {
                let nom = self.describe_screen(maintenant.actif).address();
                self.emit_event("workspace", &nom);
                self.emit_event("workspacev2", &format!("{nom},{nom}"));
            }
            if bouge && !changee {
                // The screen refocuses its own on arrival.
                self.emit_active_window(&classe, &titre, &adresse);
            }
        }
        for numero in &avant.comptes - &maintenant.comptes {
            self.emit_event("destroyworkspace", &numero);
            self.emit_event("destroyworkspacev2", &format!("{numero},{numero}"));
        }
        let epingles = &maintenant.epinglees ^ &avant.epinglees;
        for fenetre in epingles {
            let posee = maintenant.epinglees.contains(&fenetre);
            let adresse = self.address_of(Numero(fenetre));
            self.emit_event("pin", &format!("{adresse},{}", u8::from(posee)));
        }
        let flottes = &maintenant.flottantes ^ &avant.flottantes;
        for fenetre in flottes {
            let flotte = maintenant.flottantes.contains(&fenetre);
            let adresse = self.address_of(Numero(fenetre));
            self.emit_event(
                "changefloatingmode",
                &format!("{adresse},{}", u8::from(flotte)),
            );
        }
        if maintenant.couvre != avant.couvre {
            self.emit_event("fullscreen", &u8::from(maintenant.couvre).to_string());
        }
        // A screen born or gone is also told to the spaces of ext-workspace.
        let compte = self
            .describe_screens()
            .filter_map(|fiche| fiche.numero)
            .collect();
        let actif = self.monde.active_screen();
        self.espaces_wlr.reannounce(&compte, actif);
        self.dernier_instantane = maintenant;
    }

    fn emit_active_window(&mut self, classe: &str, titre: &str, adresse: &str) {
        self.emit_event("activewindow", &format!("{classe},{titre}"));
        self.emit_event("activewindowv2", adresse);
    }

    /// What designates this window, in hexadecimal.
    fn address_of(&self, numero: Numero) -> String {
        self.fenetres
            .iter()
            .find(|suivie| suivie.numero == numero)
            .map_or_default(crate::fenetres::Suivie::identity)
    }

    /// The class and the title of this window.
    fn names_of(&self, numero: Numero) -> Option<(String, String)> {
        Some(self.fenetres.iter().find(|f| f.numero == numero)?.names())
    }
}
