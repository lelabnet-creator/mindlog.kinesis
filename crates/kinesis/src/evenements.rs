//! Le socket des événements d'Hyprland : `.socket2.sock`, à côté de celui des
//! requêtes. Chaque événement part à tous ceux qui écoutent, en une ligne
//! `nom>>données`. Hyprland 0.57.2 les vérifie dans `tests/essais/evenements.rs`.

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

/// Au-delà, ce client ne suit plus : Hyprland le coupe aussi.
const FILE_MAX: usize = 64;

/// Le socket des événements, et ceux qui les écoutent.
pub struct Public {
    clients: Vec<Client>,
}

struct Client {
    flux: UnixStream,
    /// Ce qui reste à écrire, un événement par entrée.
    file: VecDeque<Vec<u8>>,
    /// Le suivi d'écriture, tant que sa file n'est pas vide.
    jeton: Option<RegistrationToken>,
}

impl Client {
    /// Avance l'écriture. Faux : il est perdu.
    fn sert(&mut self, boucle: &LoopHandle<'static, Kinesis>) -> bool {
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
            // Il lit plus lentement qu'on n'écrit : on y reviendra.
            let fd = self.flux.as_raw_fd();
            let source = Generic::new(flux, Interest::WRITE, Mode::Level);
            if let Ok(jeton) = boucle.insert_source(source, move |_, _, kinesis| {
                let boucle = kinesis.boucle.clone();
                let vivant = kinesis
                    .public
                    .as_mut()
                    .is_some_and(|public| public.reprendre(fd, &boucle));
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

/// Ouvre le socket des événements dans le dossier de l'instance.
pub fn ouvrir(dossier: &Path, boucle: &LoopHandle<'static, Kinesis>) -> Result<Public> {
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
    /// Écrit un événement à chacun, en plusieurs fois s'il lit lentement.
    fn emettre(&mut self, ligne: Vec<u8>, boucle: &LoopHandle<'static, Kinesis>) {
        let mut vivants = Vec::with_capacity(self.clients.len());
        for mut client in self.clients.drain(..) {
            // Il ne lit pas assez vite : il est largué, comme chez Hyprland.
            if client.file.len() < FILE_MAX {
                client.file.push_back(ligne.clone());
                if client.sert(boucle) {
                    vivants.push(client);
                }
            }
        }
        self.clients = vivants;
    }

    /// L'écriture de ce client est de nouveau possible. Faux : il est parti.
    fn reprendre(&mut self, fd: RawFd, boucle: &LoopHandle<'static, Kinesis>) -> bool {
        let rang = self
            .clients
            .iter()
            .position(|client| client.flux.as_raw_fd() == fd);
        rang.is_some_and(|rang| self.clients[rang].sert(boucle))
    }
}

/// `nom>>données`, sur une ligne : les données tiennent en 1024 octets et n'y
/// contiennent pas de retour à la ligne.
fn en_ligne(nom: &str, donnees: &str) -> Vec<u8> {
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

/// Ce qu'on vient de dire, pour ne redire que ce qui change.
#[derive(Default)]
pub(crate) struct Instantane {
    actif: u32,
    active: Option<Numero>,
    /// L'écran de chaque fenêtre posée ; une épinglée n'en a pas.
    ecrans: BTreeMap<u64, u32>,
    flottantes: BTreeSet<u64>,
    epinglees: BTreeSet<u64>,
    /// Les écrans comptés : non vides, ou actifs, ou permanents.
    comptes: BTreeSet<String>,
    /// Vrai si une fenêtre couvre son écran.
    couvre: bool,
}

impl Kinesis {
    /// Dit un événement à ceux qui écoutent le socket d'Hyprland.
    pub fn evenement(&mut self, nom: &str, donnees: &str) {
        let Some(public) = &mut self.public else {
            return;
        };
        if public.clients.is_empty() {
            return;
        }
        public.emettre(en_ligne(nom, donnees), &self.boucle);
    }

    /// Ce qui se voit maintenant, sans rien qui change d'une fois sur l'autre.
    pub(crate) fn instantane(&self) -> Instantane {
        let mut un = Instantane {
            actif: self.monde.actif(),
            active: self.monde.active(),
            ..Default::default()
        };
        un.comptes = self
            .ficher_les_ecrans()
            .map(|fiche| fiche.adresse())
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
            } else if let Some(ecran) = self.monde.ou(suivie.numero) {
                un.ecrans.insert(numero, ecran);
            }
        }
        un
    }

    /// Dit ce qui a changé depuis la dernière fois, dans l'ordre d'Hyprland :
    /// les écrans créés, les fenêtres déplacées, le focus, l'écran quitté, les
    /// écrans détruits, les épinglées, les flottantes, le plein écran.
    pub(crate) fn raconter(&mut self) {
        let maintenant = self.instantane();
        let avant = std::mem::take(&mut self.dernier_instantane);
        for numero in &maintenant.comptes - &avant.comptes {
            self.evenement("createworkspace", &numero);
            self.evenement("createworkspacev2", &format!("{numero},{numero}"));
        }
        for (fenetre, ecran) in &maintenant.ecrans {
            // Une fenêtre qui se pose ne « se déplace » pas : elle s'ouvre.
            if avant.ecrans.get(fenetre).is_none_or(|avant| avant == ecran) {
                continue;
            }
            let adresse = self.adresse_de(Numero(*fenetre));
            let nom = self.ficher_un_ecran(*ecran).adresse();
            self.evenement("movewindow", &format!("{adresse},{nom}"));
            self.evenement("movewindowv2", &format!("{adresse},{nom},{nom}"));
        }
        let changee = maintenant.active != avant.active;
        let bouge = maintenant.actif != avant.actif;
        // Le focus redonné à une fenêtre déplacée : dit avant le changement
        // d'écran, comme le fait Hyprland qui la refocalise en la posant.
        let refocus = self.refocus.take().is_some();
        if changee || bouge || refocus {
            let (classe, titre) = maintenant
                .active
                .and_then(|active| self.noms_de(active))
                .unwrap_or_default();
            let adresse = maintenant
                .active
                .map(|active| self.adresse_de(active))
                .unwrap_or_default();
            if changee || refocus {
                self.dire_active(&classe, &titre, &adresse);
            }
            if bouge {
                let nom = self.ficher_un_ecran(maintenant.actif).adresse();
                self.evenement("workspace", &nom);
                self.evenement("workspacev2", &format!("{nom},{nom}"));
            }
            if bouge && !changee {
                // L'écran refocalise la sienne en arrivant.
                self.dire_active(&classe, &titre, &adresse);
            }
        }
        for numero in &avant.comptes - &maintenant.comptes {
            self.evenement("destroyworkspace", &numero);
            self.evenement("destroyworkspacev2", &format!("{numero},{numero}"));
        }
        let epingles = &maintenant.epinglees ^ &avant.epinglees;
        for fenetre in epingles {
            let posee = maintenant.epinglees.contains(&fenetre);
            let adresse = self.adresse_de(Numero(fenetre));
            self.evenement("pin", &format!("{adresse},{}", u8::from(posee)));
        }
        let flottes = &maintenant.flottantes ^ &avant.flottantes;
        for fenetre in flottes {
            let flotte = maintenant.flottantes.contains(&fenetre);
            let adresse = self.adresse_de(Numero(fenetre));
            self.evenement(
                "changefloatingmode",
                &format!("{adresse},{}", u8::from(flotte)),
            );
        }
        if maintenant.couvre != avant.couvre {
            self.evenement("fullscreen", &u8::from(maintenant.couvre).to_string());
        }
        // Un écran né ou parti se dit aussi aux espaces d'ext-workspace.
        let compte = self
            .ficher_les_ecrans()
            .filter_map(|fiche| fiche.numero)
            .collect();
        let actif = self.monde.actif();
        self.espaces_wlr.redire(&compte, actif);
        self.dernier_instantane = maintenant;
    }

    fn dire_active(&mut self, classe: &str, titre: &str, adresse: &str) {
        self.evenement("activewindow", &format!("{classe},{titre}"));
        self.evenement("activewindowv2", adresse);
    }

    /// Ce qui désigne cette fenêtre, en hexadécimal.
    fn adresse_de(&self, numero: Numero) -> String {
        self.fenetres
            .iter()
            .find(|suivie| suivie.numero == numero)
            .map_or_default(crate::fenetres::Suivie::identite)
    }

    /// La classe et le titre de cette fenêtre.
    fn noms_de(&self, numero: Numero) -> Option<(String, String)> {
        Some(self.fenetres.iter().find(|f| f.numero == numero)?.noms())
    }
}
