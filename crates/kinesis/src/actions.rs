//! Les gestes du compositeur, qu'ils viennent d'un raccourci, d'une minuterie
//! ou d'une fonction de la configuration.

use std::time::Duration;

use kinesis_config::{Appel, Valeur};
use kinesis_core::{Etat, Fenetre as Numero, Plein};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie};
use crate::hl::{Action, Cible, Lieu};

impl Kinesis {
    /// Fait ce geste. Un geste impossible se dit au journal, sans plus : une
    /// touche pressée pour rien n'est pas une panne.
    pub fn agir(&mut self, action: &Action) {
        match action {
            Action::Rien | Action::Prendre(_) => return,
            Action::Fonction(numero) => return self.rappeler(*numero, &[]),
            Action::Lancer(commande) => {
                let commande = ["/bin/sh", "-c", commande].map(str::to_owned);
                if let Err(erreur) = self.lancer(&commande) {
                    warn!("{erreur:#}");
                }
                return;
            }
            Action::SousMode(nom) => return self.changer_de_sous_mode(nom),
            // Pas maintenant : ce geste vient peut-être de la configuration
            // qu'il va remplacer.
            Action::Recharger => {
                self.boucle.insert_idle(Self::recharger);
                return;
            }
            Action::Quitter => return self.arret.stop(),
            Action::Naviguer(sens) => self.monde.naviguer(*sens),
            Action::Aller(lieu) => {
                let numero = self.numero_de(*lieu);
                self.monde.aller(numero);
            }
            Action::Activer(cible) => {
                if let Some(fenetre) = self.visee(*cible) {
                    self.monde.activer(fenetre);
                }
            }
            Action::Deplacer(sens) => self.monde.deplacer(*sens),
            Action::Echanger(sens) => self.monde.echanger(*sens),
            Action::Envoyer {
                cible,
                lieu,
                suivre,
            } => {
                let numero = self.numero_de(*lieu);
                if let Some(fenetre) = self.visee(*cible) {
                    self.monde.envoyer(fenetre, numero);
                    if *suivre {
                        self.monde.activer(fenetre);
                    }
                }
            }
            Action::Placer { x, y, relatif } => {
                let Some(ici) = self.boite_active().filter(|p| p.etat == Etat::Flottante) else {
                    return;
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
                    return;
                };
                let taille = ici.boite.size;
                let delta = if *relatif {
                    (*x, *y)
                } else {
                    (x - f64::from(taille.w), y - f64::from(taille.h))
                };
                self.imposer_la_taille();
                self.monde.redimensionner(delta, None);
            }
            Action::Fermer(cible) => {
                let visee = self.visee(*cible);
                let suivie = self.fenetres.iter().find(|f| Some(f.numero) == visee);
                if let Some(surface) = suivie.and_then(|f| f.fenetre.toplevel()) {
                    surface.send_close();
                }
                return;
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
    }

    fn boite_active(&self) -> Option<Place> {
        self.active()?.place
    }

    fn visee(&self, cible: Cible) -> Option<Numero> {
        match cible {
            Cible::Active => self.monde.active(),
            Cible::Numero(numero) => {
                let trouvee = self.fenetres.iter().find(|f| f.numero.0 == numero)?;
                trouvee.place.map(|_| trouvee.numero)
            }
        }
    }

    /// Le numéro de l'écran désigné. Rien ne passe sous 1.
    fn numero_de(&self, lieu: Lieu) -> u32 {
        let actif = self.monde.actif();
        match lieu {
            Lieu::Numero(numero) => numero,
            Lieu::Relatif(ecart) => actif.saturating_add_signed(ecart).max(1),
            Lieu::Occupe(ecart) => {
                let ecrans = self.monde.ecrans();
                let occupes: Vec<_> = ecrans
                    .filter(|(numero, _, ecran)| *numero == actif || !ecran.vide())
                    .map(|(numero, ..)| numero)
                    .collect();
                let ici = occupes.iter().position(|n| *n == actif).unwrap_or(0);
                let rang = i64::try_from(ici).unwrap_or(0) + i64::from(ecart);
                let rang = rang.rem_euclid(i64::try_from(occupes.len()).unwrap_or(1));
                occupes[usize::try_from(rang).unwrap_or(0)]
            }
            Lieu::Precedent => self.precedent,
            Lieu::Vide => (1..)
                .find(|numero| self.monde.ecran(*numero).is_none_or(|ecran| ecran.vide()))
                .unwrap_or(actif),
        }
    }

    pub fn changer_de_sous_mode(&mut self, nom: &str) {
        if !nom.is_empty() && !self.configuration.sous_modes.contains_key(nom) {
            warn!("sous-mode inconnu : {nom}");
            return;
        }
        if nom != self.sous_mode {
            nom.clone_into(&mut self.sous_mode);
            self.annoncer_evenement("keybinds.submap", &[nom.into()]);
        }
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

    /// Répond à une question de la configuration sur l'état présent.
    pub fn interroger(&self, appel: &Appel) -> Option<Valeur> {
        Some(match appel.nom.as_str() {
            "hl.get_active_window" => {
                let active = self.active();
                active.map_or(Valeur::Rien, |suivie| self.decrire(suivie))
            }
            "hl.get_windows" if appel.arguments.is_empty() => {
                let fenetres = self.fenetres.iter().filter(|f| f.place.is_some());
                Valeur::suite(fenetres.map(|suivie| self.decrire(suivie)))
            }
            "hl.get_active_workspace" if appel.arguments.is_empty() => {
                self.decrire_un_ecran(self.monde.actif())
            }
            "hl.get_workspaces" => {
                let ecrans = self.monde.ecrans().map(|(numero, ..)| numero);
                Valeur::suite(ecrans.map(|numero| self.decrire_un_ecran(numero)))
            }
            "hl.get_active_monitor" | "hl.get_monitor_at_cursor" => self.decrire_le_moniteur(),
            "hl.get_monitors" => Valeur::suite([self.decrire_le_moniteur()]),
            "hl.get_cursor_pos" => {
                let souris = self.souris_ou_milieu();
                point(souris.x, souris.y)
            }
            "hl.get_current_submap" => self.sous_mode.clone().into(),
            _ => return None,
        })
    }

    fn decrire(&self, suivie: &Suivie) -> Valeur {
        let Some(place) = suivie.place else {
            return Valeur::Rien;
        };
        let (application, titre) = suivie
            .surface()
            .and_then(|surface| {
                with_states(surface, |etats| {
                    let donnees = etats.data_map.get::<XdgToplevelSurfaceData>()?;
                    let donnees = donnees.lock().ok()?;
                    Some((donnees.app_id.clone(), donnees.title.clone()))
                })
            })
            .unwrap_or_default();
        // Comme pour Hyprland, une place est relative à l'écran.
        let origine = self.vue_posee();
        let ecran = self.monde.ou(suivie.numero);
        let (x, y) = (place.boite.loc.x - origine.x, place.boite.loc.y - origine.y);
        Valeur::champs([
            ("address", Cible::adresse(suivie.numero.0).into()),
            ("class", application.unwrap_or_default().into()),
            ("title", titre.unwrap_or_default().into()),
            ("at", point(x.into(), y.into())),
            (
                "size",
                point(place.boite.size.w.into(), place.boite.size.h.into()),
            ),
            (
                "active",
                (self.monde.active() == Some(suivie.numero)).into(),
            ),
            ("floating", (place.etat == Etat::Flottante).into()),
            ("pinned", place.epinglee.into()),
            (
                "fullscreen",
                match place.etat {
                    Etat::Pleine(Plein::Maximise) => 1.into(),
                    Etat::Pleine(Plein::Entier) => 2.into(),
                    _ => 0.into(),
                },
            ),
            ("mapped", true.into()),
            ("hidden", false.into()),
            ("visible", (!place.cachee).into()),
            ("xwayland", false.into()),
            (
                "workspace",
                self.decrire_un_ecran(ecran.unwrap_or(self.monde.actif())),
            ),
            ("monitor", self.decrire_le_moniteur()),
        ])
    }

    fn decrire_un_ecran(&self, numero: u32) -> Valeur {
        let fenetres = self.fenetres.iter();
        let siennes = fenetres.filter(|f| self.monde.ou(f.numero) == Some(numero));
        let nombre = i64::try_from(siennes.count()).unwrap_or(0);
        let pleine = self.monde.ecran(numero).and_then(|ecran| ecran.pleine());
        let actif = numero == self.monde.actif();
        Valeur::champs([
            ("id", i64::from(numero).into()),
            ("name", numero.to_string().into()),
            ("active", actif.into()),
            ("visible", actif.into()),
            ("special", false.into()),
            ("windows", nombre.into()),
            ("is_empty", (nombre == 0).into()),
            ("has_fullscreen", pleine.is_some().into()),
        ])
    }

    fn decrire_le_moniteur(&self) -> Valeur {
        let mode = self.sortie.current_mode();
        let (l, h) = mode.map_or((0, 0), |mode| (mode.size.w, mode.size.h));
        let cadence = mode.map_or(0.0, |mode| f64::from(mode.refresh) / 1000.0);
        Valeur::champs([
            ("id", 0.into()),
            ("name", self.sortie.name().into()),
            ("x", 0.into()),
            ("y", 0.into()),
            ("width", i64::from(l).into()),
            ("height", i64::from(h).into()),
            ("scale", self.echelle().into()),
            ("refresh_rate", cadence.into()),
            ("focused", true.into()),
            ("enabled", true.into()),
        ])
    }
}

fn point(x: f64, y: f64) -> Valeur {
    // Un entier reste un entier : « 800 », pas « 800.0 ».
    #[allow(clippy::cast_possible_truncation)]
    let nombre = |n: f64| {
        if n.fract() == 0.0 {
            Valeur::Entier(n as i64)
        } else {
            n.into()
        }
    };
    Valeur::champs([("x", nombre(x)), ("y", nombre(y))])
}
