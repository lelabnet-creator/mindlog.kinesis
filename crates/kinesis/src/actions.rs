//! Les gestes du compositeur, qu'ils viennent d'un raccourci, d'une minuterie
//! ou d'une fonction de la configuration.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use kinesis_core::{Etat, Fenetre as Numero, Plein};
use rustix::process::{Pid, Signal, getpid, kill_process};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie, plein};
use crate::hl::{Action, Bascule, Cible, Lieu};
use crate::regles::{self, Motif, NOMMES};

impl Kinesis {
    /// Fait ce geste. Un geste impossible se dit au journal, sans plus : une
    /// touche pressée pour rien n'est pas une panne.
    pub fn agir(&mut self, action: &Action) {
        if let Err(erreur) = self.tenter(action) {
            warn!("{erreur:#}");
        }
    }

    /// Fait ce geste, ou dit pourquoi il est impossible.
    pub fn tenter(&mut self, action: &Action) -> Result<()> {
        match action {
            Action::Rien | Action::Prendre(_) => return Ok(()),
            Action::Fonction(numero) => {
                self.rappeler(*numero, &[]);
                return Ok(());
            }
            Action::Lancer(commande, regles) => {
                let commande = ["/bin/sh", "-c", commande].map(str::to_owned);
                return self.lancer(&commande, regles.clone());
            }
            Action::SousMode(nom) => return self.changer_de_sous_mode(nom),
            Action::Sur(cible, action) => {
                let visee = self.visee(cible)?;
                let active = self.monde.active();
                let Some(visee) = visee.filter(|v| Some(*v) != active) else {
                    return self.tenter(action);
                };
                let Some(jeton) = self.monde.viser(visee) else {
                    return Ok(());
                };
                // Rien ne bouge à l'écran avant que tout soit remis.
                self.en_visee = true;
                let fait = self.tenter(action);
                self.en_visee = false;
                self.monde.revenir(jeton);
                self.arranger();
                return fait;
            }
            Action::Revenir => {
                let active = self.monde.active();
                let avant = self.recentes.iter().find(|n| Some(**n) != active);
                let avant = *avant.context("aucune fenêtre avant celle-ci")?;
                self.monde.activer(avant);
            }
            Action::Nommer(lieu, nom) => {
                let numero = self.ecran_present(lieu)?;
                if nom.is_empty() && numero < NOMMES {
                    self.noms.remove(&numero);
                } else if !nom.is_empty() {
                    self.noms.insert(numero, nom.clone());
                }
            }
            Action::Renumeroter(lieu, voulu) => {
                let numero = self.ecran_present(lieu)?;
                if !self.monde.renumeroter(numero, *voulu) {
                    bail!("l'écran {voulu} existe déjà");
                }
                for vu in [&mut self.precedent, &mut self.dernier] {
                    if *vu == numero {
                        *vu = *voulu;
                    }
                }
                self.connus.remove(&numero);
                self.connus.insert(*voulu);
                let nom = self.noms.remove(&numero);
                self.noms.extend(nom.map(|nom| (*voulu, nom)));
            }
            // Pas maintenant : ce geste vient peut-être de la configuration
            // qu'il va remplacer.
            Action::Recharger => {
                self.boucle.insert_idle(Self::recharger);
                return Ok(());
            }
            Action::Quitter => {
                self.arret.stop();
                return Ok(());
            }
            Action::Naviguer(sens) => self.monde.naviguer(*sens),
            Action::Aller(lieu) => {
                let numero = self.numero_de(lieu);
                self.monde.aller(numero);
            }
            Action::Activer(cible) => {
                if let Some(fenetre) = self.visee(cible)? {
                    self.monde.activer(fenetre);
                }
            }
            Action::Deplacer(sens) => self.monde.deplacer(*sens),
            Action::Echanger(sens) => self.monde.echanger(*sens),
            Action::EchangerLaSuivante(avant) => {
                if let Some(active) = self.monde.active() {
                    let rangees = Some(!self.flotte(active));
                    if let Some(autre) = self.suivante(*avant, rangees) {
                        self.monde.echanger_avec(autre);
                    }
                }
            }
            Action::EchangerAvec(cible) => {
                if let Some(autre) = self.visee(cible)? {
                    self.monde.echanger_avec(autre);
                }
            }
            Action::Cycler { avant, rangees } => {
                if let Some(autre) = self.suivante(*avant, *rangees) {
                    self.monde.activer(autre);
                }
            }
            Action::Signaler(cible, signal) => {
                return self.signaler(cible, *signal);
            }
            Action::Etiqueter(cible, mot) => {
                let visee = self.visee(cible)?;
                if let Some(suivie) = visee.and_then(|numero| self.par_numero(numero)) {
                    match mot {
                        Some(mot) => regles::etiqueter(&mut suivie.etiquettes, mot),
                        None => suivie.etiquettes.clear(),
                    }
                }
            }
            Action::Regler(cible, nom, effet) => {
                let visee = self.visee(cible)?;
                if let Some(suivie) = visee.and_then(|numero| self.par_numero(numero)) {
                    suivie.propres.retain(|(autre, _)| autre != nom);
                    let effet = effet.clone().map(|effet| (nom.clone(), effet));
                    suivie.propres.extend(effet);
                }
            }
            Action::Pseudo(bascule) => {
                let active = self.monde.active();
                if let Some(suivie) = active.and_then(|numero| self.par_numero(numero))
                    && bascule.change(suivie.pseudo.is_some())
                {
                    // La taille se choisit d'après celle de sa tuile.
                    suivie.pseudo = suivie.pseudo.is_none().then(Default::default);
                }
            }
            Action::EtatPlein(montre, dit, bascule) => {
                let voulu = match montre {
                    0 => None,
                    1 => Some(Plein::Maximise),
                    _ => Some(Plein::Entier),
                };
                let Some((numero, etat)) =
                    self.active().and_then(|f| Some((f.numero, f.place?.etat)))
                else {
                    return Ok(());
                };
                let deja = plein(etat) == voulu.map_or(0, |v| plein(Etat::Pleine(v)))
                    && self.active().is_some_and(|f| f.dit(etat) == *dit);
                let inverser = *bascule == Bascule::Inverser && deja;
                let voulu = voulu.filter(|_| !inverser);
                self.monde.couvrir(numero, voulu);
                let flotte = self.flotte(numero);
                let etat = match voulu {
                    Some(voulu) => Etat::Pleine(voulu),
                    None if flotte => Etat::Flottante,
                    None => Etat::Rangee,
                };
                if let Some(suivie) = self.par_numero(numero) {
                    suivie.feint = (!inverser).then_some((etat, *dit));
                }
            }
            Action::Lever => {
                if let Some(active) = self.monde.active() {
                    self.monde.activer(active);
                }
            }
            Action::Envoyer {
                cible,
                lieu,
                suivre,
            } => {
                let numero = self.numero_de(lieu);
                if let Some(fenetre) = self.visee(cible)? {
                    self.monde.envoyer(fenetre, numero);
                    if *suivre {
                        self.monde.activer(fenetre);
                        // Le focus la suit : Hyprland le redit à part, entre le
                        // déplacement et le changement d'écran.
                        self.refocus = Some(fenetre);
                    }
                }
            }
            Action::Placer { x, y, relatif } => {
                let Some(ici) = self.boite_active().filter(|p| p.etat == Etat::Flottante) else {
                    return Ok(());
                };
                let coin = self.vue_posee();
                let delta = if *relatif {
                    (*x, *y)
                } else {
                    let (dx, dy) = (ici.boite.loc.x - coin.x, ici.boite.loc.y - coin.y);
                    (x - f64::from(dx), y - f64::from(dy))
                };
                self.monde.pousser(delta);
            }
            Action::Redimensionner { x, y, relatif } => {
                let Some(ici) = self.boite_active() else {
                    return Ok(());
                };
                let taille = ici.boite.size;
                let delta = if *relatif {
                    (*x, *y)
                } else {
                    (x - f64::from(taille.w), y - f64::from(taille.h))
                };
                if ici.etat == Etat::Rangee
                    && let Some(suivie) = self.monde.active().and_then(|n| self.par_numero(n))
                    && let Some((l, h)) = &mut suivie.pseudo
                {
                    // C'est elle qui change, pas sa tuile.
                    (*l, *h) = ((*l + delta.0).max(20.0), (*h + delta.1).max(20.0));
                    self.arranger();
                    return Ok(());
                }
                self.imposer_la_taille();
                self.monde.redimensionner(delta, None);
            }
            Action::Fermer(cible) => {
                let visee = self.visee(cible)?;
                let suivie = self.fenetres.iter().find(|f| Some(f.numero) == visee);
                // Une règle la protège juste après son ouverture.
                let suivie = suivie.filter(|f| {
                    f.ouverte
                        .is_none_or(|quand| quand.elapsed() >= f.jugement.garde)
                });
                if let Some(surface) = suivie.and_then(|f| f.fenetre.toplevel()) {
                    surface.send_close();
                }
                return Ok(());
            }
            Action::Flotter(bascule) => {
                let flotte = self
                    .boite_active()
                    .is_some_and(|place| place.etat == Etat::Flottante);
                if bascule.change(flotte) {
                    self.flotter();
                }
            }
            Action::Couvrir(plein, bascule) => {
                let couvre = self
                    .boite_active()
                    .is_some_and(|place| place.etat == Etat::Pleine(*plein));
                if bascule.change(couvre) {
                    self.monde.remplir(*plein);
                }
            }
            Action::Epingler(bascule) => {
                let epinglee = self.monde.active().is_some_and(|f| self.monde.epinglee(f));
                if bascule.change(epinglee) {
                    self.monde.epingler();
                }
            }
            Action::Centrer => self.monde.centrer(),
            Action::Ranger(message) => {
                if let Err(refus) = self.monde.message(message) {
                    info!("{message} : {refus}");
                }
            }
        }
        self.arranger();
        Ok(())
    }

    fn boite_active(&self) -> Option<Place> {
        self.active()?.place
    }

    /// La fenêtre désignée. L'active peut manquer ; une autre, c'est une faute.
    fn visee(&self, cible: &Cible) -> Result<Option<Numero>> {
        if *cible == Cible::Active {
            return Ok(self.monde.active());
        }
        let trouvee = self.trouver_une_fenetre(cible);
        // Les mots d'Hyprland : des programmes les attendent.
        Ok(Some(trouvee.context("window not found")?.numero))
    }

    /// La première fenêtre affichée qui répond à cette description.
    pub fn trouver_une_fenetre(&self, cible: &Cible) -> Option<&Suivie> {
        let texte = match cible {
            Cible::Active => return self.active(),
            Cible::Numero(numero) => {
                let mut fenetres = self.fenetres.iter();
                return fenetres.find(|f| f.numero.0 == *numero && f.place.is_some());
            }
            Cible::Choisie(texte) => texte.as_str(),
        };
        let mut fenetres = self.fenetres.iter().filter(|f| f.place.is_some());
        if let "floating" | "tiled" = texte {
            let ici = self.monde.actif();
            return fenetres.find(|f| {
                self.flotte(f.numero) == (texte == "floating")
                    && self.monde.ou(f.numero).is_none_or(|ou| ou == ici)
            });
        }
        let (quoi, voulu) = match texte.split_once(':') {
            Some((quoi, voulu)) => (quoi, voulu),
            None => ("class", texte),
        };
        if quoi == "pid" {
            return fenetres.find(|f| self.pid(f).to_string() == voulu);
        }
        if quoi == "stableid" {
            return fenetres.find(|f| f.identite() == voulu);
        }
        let motif = |texte| Motif::lire(texte);
        match quoi {
            "class" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.convient(&f.noms().0))
            }
            "title" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.convient(&f.noms().1))
            }
            "initialclass" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.convient(&f.initiale.0))
            }
            "initialtitle" => {
                let motif = motif(voulu);
                fenetres.find(|f| motif.convient(&f.initiale.1))
            }
            "tag" => {
                let motif = motif(voulu);
                fenetres.find(|f| {
                    let mut toutes = f.etiquettes.union(&f.jugement.etiquettes);
                    toutes.any(|mot| motif.convient(mot))
                })
            }
            // Un nom d'application peut contenir « : ».
            _ => {
                let motif = motif(texte);
                fenetres.find(|f| motif.convient(&f.noms().0))
            }
        }
    }

    /// La fenêtre de l'écran actif qui suit ou précède l'active, dans l'ordre
    /// d'ouverture, parmi celles qui sont ou ne sont pas rangées.
    fn suivante(&self, avant: bool, rangees: Option<bool>) -> Option<Numero> {
        let active = self.monde.active();
        let ici = self.monde.actif();
        let numeros: Vec<_> = self
            .fenetres
            .iter()
            .filter(|f| f.place.is_some() && !f.jugement.sans_clavier)
            // Une épinglée est de tous les écrans.
            .filter(|f| self.monde.ou(f.numero).is_none_or(|ou| ou == ici))
            .map(|f| f.numero)
            .filter(|n| Some(*n) == active || rangees.is_none_or(|r| self.flotte(*n) != r))
            .collect();
        let rang = numeros.iter().position(|n| Some(*n) == active);
        let nombre = numeros.len();
        let rang = match (rang, avant) {
            _ if nombre == 0 => return None,
            (None, _) => 0,
            (Some(rang), true) => (rang + 1) % nombre,
            (Some(rang), false) => (rang + nombre - 1) % nombre,
        };
        Some(numeros[rang]).filter(|n| Some(*n) != active)
    }

    /// Envoie un signal au programme d'une fenêtre.
    fn signaler(&self, cible: &Cible, signal: i32) -> Result<()> {
        let visee = self.visee(cible)?;
        let suivie = self.fenetres.iter().find(|f| Some(f.numero) == visee);
        let Some(client) = suivie.and_then(|f| f.surface()?.client()) else {
            return Ok(());
        };
        let pid = Pid::from_raw(client.get_credentials(&self.affichage)?.pid);
        let pid = pid
            .filter(|pid| *pid != getpid())
            .context("programme inconnu")?;
        let signal = Signal::from_named_raw(signal).context("signal inconnu")?;
        kill_process(pid, signal).context("signal refusé")
    }

    /// Le numéro de l'écran désigné. Un nom nouveau en reçoit un.
    pub fn numero_de(&mut self, lieu: &Lieu) -> u32 {
        if let Some(numero) = self.trouver_un_ecran(lieu) {
            return numero;
        }
        let libre = |numero: &u32| !self.noms.contains_key(numero);
        let numero = (NOMMES..).find(libre).unwrap_or(NOMMES);
        if let Lieu::Nomme(nom) = lieu {
            self.noms.insert(numero, nom.clone());
        }
        numero
    }

    fn ecran_present(&self, lieu: &Lieu) -> Result<u32> {
        let numero = self.trouver_un_ecran(lieu);
        let numero = numero.filter(|numero| self.monde.ecran(*numero).is_some());
        numero.context("workspace not found")
    }

    /// Le nom d'un écran, s'il en a un autre que son numéro.
    pub fn nom_d_ecran(&self, numero: u32) -> Option<&str> {
        let donne = self.noms.get(&numero).map(String::as_str);
        donne.or_else(|| self.configuration.regles.nom(numero))
    }

    /// Le numéro de l'écran désigné, même s'il n'existe pas encore. Rien, si
    /// aucun ne porte ce nom. Rien ne passe sous 1.
    pub fn trouver_un_ecran(&self, lieu: &Lieu) -> Option<u32> {
        let actif = self.monde.actif();
        let relatif = |ecart: i32| actif.saturating_add_signed(ecart).clamp(1, NOMMES - 1);
        Some(match lieu {
            Lieu::Nomme(nom) => {
                let donnes = self.noms.iter().find(|(_, donne)| *donne == nom);
                let regle = || self.configuration.regles.nomme(nom);
                return donnes.map(|(numero, _)| *numero).or_else(regle);
            }
            Lieu::Numero(numero) => *numero,
            // Un nom n'a pas de suivant : ses voisins en tiennent lieu.
            Lieu::Relatif(ecart) if actif >= NOMMES => {
                return self.trouver_un_ecran(&Lieu::Occupe(*ecart));
            }
            Lieu::Relatif(ecart) => relatif(*ecart),
            Lieu::Occupe(ecart) => {
                let ecrans = self.monde.ecrans();
                let occupes: Vec<_> = ecrans
                    .filter(|(numero, _, ecran)| *numero == actif || !ecran.vide())
                    .map(|(numero, ..)| numero)
                    .collect();
                let ici = occupes.iter().position(|n| *n == actif).unwrap_or(0);
                let rang = i64::try_from(ici).unwrap_or(0) + i64::from(*ecart);
                let rang = rang.rem_euclid(i64::try_from(occupes.len()).unwrap_or(1));
                occupes[usize::try_from(rang).unwrap_or(0)]
            }
            Lieu::Precedent => self.precedent,
            Lieu::Vide => (1..)
                .find(|numero| self.monde.ecran(*numero).is_none_or(|ecran| ecran.vide()))
                .unwrap_or(actif),
        })
    }

    pub fn changer_de_sous_mode(&mut self, nom: &str) -> Result<()> {
        if !nom.is_empty() && !self.configuration.sous_modes.contains_key(nom) {
            bail!("sous-mode inconnu : {nom}");
        }
        if nom != self.sous_mode {
            nom.clone_into(&mut self.sous_mode);
            self.annoncer_evenement("keybinds.submap", &[nom.into()]);
            let dit = self.sous_mode.clone();
            self.evenement("submap", &dit);
        }
        Ok(())
    }

    /// Met en marche les minuteries qui ne le sont pas encore.
    pub fn armer_les_minuteries(&mut self) {
        for minuterie in &mut self.configuration.minuteries {
            if minuterie.jeton.is_some() {
                continue;
            }
            let (numero, delai) = (minuterie.numero, minuterie.delai);
            let source = Timer::from_duration(delai);
            let jeton = self.boucle.insert_source(source, move |_, (), kinesis| {
                kinesis
                    .sonner(numero)
                    .map_or(TimeoutAction::Drop, TimeoutAction::ToDuration)
            });
            minuterie.jeton = jeton.ok();
        }
    }

    /// Une minuterie arrive à son terme. Rend le temps jusqu'à la prochaine
    /// fois.
    fn sonner(&mut self, numero: u64) -> Option<Duration> {
        let minuteries = &self.configuration.minuteries;
        let rang = minuteries.iter().position(|m| m.numero == numero)?;
        let minuterie = &minuteries[rang];
        let (fonction, active, repete) = (minuterie.fonction, minuterie.active, minuterie.repete);
        if !repete {
            self.configuration.minuteries.remove(rang);
        }
        if active {
            self.rappeler(fonction, &[]);
        }
        if !repete {
            let encore = self.configuration.minuteries.iter();
            if !encore.clone().any(|m| m.fonction == fonction)
                && let Some(moteur) = &mut self.moteur
            {
                moteur.oublier(fonction);
            }
        }
        let minuteries = &self.configuration.minuteries;
        let minuterie = minuteries.iter().find(|m| m.numero == numero)?;
        Some(minuterie.delai)
    }
}
