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

/// Where an event of a group or of a special workspace goes: Hyprland says
/// them at their own place in the sequence, not with the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Siege {
    /// After the windows that moved, before whoever takes the keyboard.
    ApresFenetres,
    /// After the keyboard and the workspace change.
    ApresFocus,
}

/// What was just said, so as to only say again what changes.
#[derive(Default)]
pub(crate) struct Instantane {
    pub(crate) actif: u32,
    /// The rank of the output that has the focus.
    sortie: usize,
    pub(crate) active: Option<Numero>,
    /// The workspace of each placed window; a pinned one has none.
    ecrans: BTreeMap<u64, String>,
    flottantes: BTreeSet<u64>,
    /// The windows of a group of several, and those behind its shown tab.
    groupees: BTreeSet<u64>,
    derriere: BTreeSet<u64>,
    epinglees: BTreeSet<u64>,
    /// The screens counted: not empty, or active, or persistent.
    comptes: BTreeSet<String>,
    /// The special workspace each screen shows, if any.
    montrees: BTreeMap<u32, String>,
    /// True if a window covers its screen.
    couvre: bool,
}

impl Kinesis {
    /// Says the events waiting for this place of the sequence.
    fn vider(&mut self, siege: Siege) {
        for (son, nom, donnees) in std::mem::take(&mut self.a_dire) {
            if son == siege {
                self.emit_event(&nom, &donnees);
            } else {
                self.a_dire.push((son, nom, donnees));
            }
        }
    }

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
            actif: self.active_number(),
            sortie: self.focused_output(),
            active: self.monde.active(),
            ..Default::default()
        };
        un.comptes = self
            .describe_screens()
            .map(|fiche| fiche.address())
            .collect();
        for numero in self.monde.screens().map(|(numero, ..)| numero) {
            if let Some(montree) = self.monde.shown_special(numero) {
                un.montrees.insert(numero, montree.to_owned());
            }
        }
        // The windows of a screen all say its name: told once.
        let mut noms = BTreeMap::new();
        for suivie in &self.fenetres {
            let Some(place) = suivie.place else {
                continue;
            };
            let numero = suivie.numero.0;
            if suivie.onglets.membres.len() > 1 {
                un.groupees.insert(numero);
                if self.monde.is_grouped_behind(suivie.numero) {
                    un.derriere.insert(numero);
                }
            }
            match place.etat {
                Etat::Flottante => {
                    un.flottantes.insert(numero);
                }
                Etat::Pleine(_) => un.couvre = true,
                Etat::Rangee => {}
            }
            if self.monde.is_pinned(suivie.numero) {
                un.epinglees.insert(numero);
            } else if let Some(workspace) = self.monde.workspace_of(suivie.numero) {
                let place = self.monde.number_of(suivie.numero);
                let nom = match workspace.map(|numero| place.unwrap_or(numero)) {
                    Ok(numero) => {
                        let nom = noms.entry(numero);
                        nom.or_insert_with(|| self.describe_screen(numero).address())
                            .clone()
                    }
                    Err(nom) => nom,
                };
                un.ecrans.insert(numero, nom);
            }
        }
        un
    }

    /// The events of a group or of a special workspace, at their place: they
    /// come out of the diff, not out of it.
    pub(crate) fn dire(&mut self, siege: Siege, nom: &str, donnees: &str) {
        self.a_dire
            .push((siege, nom.to_owned(), donnees.to_owned()));
    }

    pub(crate) fn dit_apres_fenetres(&mut self, nom: &str, donnees: &str) {
        self.dire(Siege::ApresFenetres, nom, donnees);
    }

    pub(crate) fn dit_apres_focus(&mut self, nom: &str, donnees: &str) {
        self.dire(Siege::ApresFocus, nom, donnees);
    }

    /// The active window that just lost the keyboard: the tab shown until
    /// now, when another takes its place.
    pub(crate) fn dire_active_partie(&mut self) {
        self.emit_active_window("", "", "");
    }

    /// The address that designates this window, in hexadecimal.
    pub(crate) fn adresse_de(&self, numero: Numero) -> String {
        self.address_of(numero)
    }

    /// The class and the title of this window.
    pub(crate) fn noms_de(&self, numero: Numero) -> Option<(String, String)> {
        self.names_of(numero)
    }

    /// Shows this named special workspace on the active screen, and says it
    /// where Hyprland does. True when it had to be created.
    pub(crate) fn montre_special(&mut self, nom: &str, siege: Siege) -> bool {
        let ici = self.monde.active_screen();
        let (creee, _) = self.monde.show_special(ici, nom);
        let moniteur = self.monitor_name_of(self.monde.active_screen());
        let nom_special = self.describe_screen(ici).nom;
        let _ = nom_special;
        let nom = format!("special:{nom}");
        self.dire(siege, "activespecial", &format!("{nom},{moniteur}"));
        self.dire(siege, "activespecialv2", &format!("{nom},{nom},{moniteur}"));
        creee
    }

    /// Hides the special workspace shown here, and says it: whoever hid it
    /// had to do it before the keyboard goes anywhere else.
    pub(crate) fn cache_special_dit(&mut self) -> bool {
        let ici = self.monde.active_screen();
        if self.monde.hide_special(ici).is_none() {
            return false;
        }
        let moniteur = self.monitor_name_of(self.monde.active_screen());
        self.emit_event("activespecial", &format!(",{moniteur}"));
        self.emit_event("activespecialv2", &format!(",,{moniteur}"));
        true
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
            let nom = ecran.clone();
            self.emit_event("movewindow", &format!("{adresse},{nom}"));
            self.emit_event("movewindowv2", &format!("{adresse},{nom},{nom}"));
        }
        self.vider(Siege::ApresFenetres);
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
                // The announcement of the focus, to the clients of the
                // foreign list as well (A11Y-1): the window that takes the
                // keyboard says activated, the one that loses it says so —
                // until now, only a title change told them anything.
                if let Some(avant) = avant.active
                    && Some(avant) != maintenant.active
                {
                    self.sync_foreign_window(avant);
                }
                if let Some(active) = maintenant.active {
                    self.sync_foreign_window(active);
                }
            }
            if bouge {
                let nom = self.describe_screen(maintenant.actif).address();
                if maintenant.sortie == avant.sortie {
                    self.emit_event("workspace", &nom);
                    self.emit_event("workspacev2", &format!("{nom},{nom}"));
                } else {
                    // Another monitor took the focus: its screen was shown
                    // already, Hyprland names the monitor and not a change.
                    let moniteur = self.sorties[maintenant.sortie].nom();
                    self.emit_event("focusedmon", &format!("{moniteur},{nom}"));
                    self.emit_event("focusedmonv2", &format!("{moniteur},{nom}"));
                }
            }
            if bouge && !changee {
                // The screen refocuses its own on arrival.
                self.emit_active_window(&classe, &titre, &adresse);
            }
        }
        // A shown special that emptied itself says it here: its own close
        // already took care of the keyboard.
        if self.monde.special_emptied() {
            for numero in avant.montrees.keys() {
                if !maintenant.montrees.contains_key(numero) {
                    let moniteur = self.monitor_name_of(*numero);
                    self.dire(Siege::ApresFocus, "activespecial", &format!(",{moniteur}"));
                    self.dire(
                        Siege::ApresFocus,
                        "activespecialv2",
                        &format!(",,{moniteur}"),
                    );
                }
            }
        }
        self.vider(Siege::ApresFocus);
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
            // A window that left with the change tells nothing: closed, it
            // has no more mode to change.
            let reste =
                maintenant.ecrans.contains_key(&fenetre) || maintenant.epinglees.contains(&fenetre);
            // Hyprland tells a group by its shown tab, and nothing of a
            // window that takes the mode of the group it enters.
            let groupee = maintenant.groupees.contains(&fenetre);
            let muette = maintenant.derriere.contains(&fenetre)
                || (groupee && !avant.groupees.contains(&fenetre));
            if (!flotte && !reste) || muette {
                continue;
            }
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
        let actif = self.active_number();
        self.espaces_wlr.reannounce(&compte, actif);
        self.dernier_instantane = maintenant;
        self.monde.clear_special_emptied();
    }

    pub(crate) fn emit_active_window(&mut self, classe: &str, titre: &str, adresse: &str) {
        self.emit_event("activewindow", &format!("{classe},{titre}"));
        self.emit_event("activewindowv2", adresse);
    }

    /// What designates this window, in hexadecimal.
    pub(crate) fn address_of(&self, numero: Numero) -> String {
        self.fenetres
            .iter()
            .find(|suivie| suivie.numero == numero)
            .map_or_default(crate::fenetres::Suivie::event_address)
    }

    /// The class and the title of this window.
    pub(crate) fn names_of(&self, numero: Numero) -> Option<(String, String)> {
        Some(self.fenetres.iter().find(|f| f.numero == numero)?.names())
    }
}
