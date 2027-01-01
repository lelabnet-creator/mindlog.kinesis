//! The islands of the free plan (DISP-10), on the side of the compositor:
//! what the configuration asks of them, those put aside under their name, and
//! the frame that shows them.
//!
//! What an island is, and how it tiles its windows, is in
//! `kinesis_core::ecran::ilots`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use kinesis_config::Valeur;
use kinesis_core::tuiles::Rangement;
use kinesis_core::{Fenetre as Numero, GesteIlot, IlotGarde, IlotVu};
use serde::{Deserialize, Serialize};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::etat::Kinesis;
use crate::hl::{Choix, Cible, Lu, Prise, fault, number};
use crate::monocle::Pastille;
use crate::reglages::CadreIlot;
use crate::traces::Trace;

/// How long a frame shows after one touched its island.
const MOMENT: Duration = Duration::from_millis(1500);
/// How far from its windows a frame stands.
const MARGE: f64 = 6.0;

/// Which windows an island starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depuis {
    Active,
    Collees,
    Vues,
}

/// What `kinesis.dsp.island` asks: of the island named, or of the one of the
/// active window.
#[derive(Debug, Clone, PartialEq)]
pub enum Ordre {
    /// Without a name, it gets the first free one.
    Creer(Option<String>, Depuis),
    Ajouter(String),
    Retirer,
    Renommer(Option<String>, String),
    Dissoudre(Option<String>),
    Deplacer(Option<String>, (f64, f64), bool),
    Agrandir(Option<String>, (f64, f64), bool),
    Centrer(Option<String>),
    Ranger(Option<String>, Choix),
    Aller(String),
    Garder(Option<String>),
    Rappeler(String),
    Oublier(String),
}

impl Ordre {
    pub fn parse(geste: &str, premier: &Valeur) -> Lu<Option<Self>> {
        let champ = |cle: &str| premier.field(cle).and_then(Valeur::as_text);
        let lequel = premier.as_text().or_else(|| champ("name"));
        let lequel = lequel.map(str::to_owned);
        let nom = || match &lequel {
            Some(nom) if !nom.trim().is_empty() => Ok(nom.clone()),
            _ => fault(format!("island.{geste} : le nom d'un îlot est attendu")),
        };
        let deux = || match number(premier.field("x")).zip(number(premier.field("y"))) {
            Some(deux) => Ok(deux),
            None => fault(format!("island.{geste} : x et y sont attendus")),
        };
        let relatif = premier.field("relative") == Some(&Valeur::Logique(true));
        Ok(Some(match geste {
            "create" => {
                let depuis = match champ("from") {
                    None | Some("active") => Depuis::Active,
                    Some("snapped") => Depuis::Collees,
                    Some("visible") => Depuis::Vues,
                    Some(autre) => {
                        return fault(format!(
                            "from : active, snapped ou visible est attendu ({autre})"
                        ));
                    }
                };
                Self::Creer(lequel.filter(|nom| !nom.trim().is_empty()), depuis)
            }
            "join" => Self::Ajouter(nom()?),
            "leave" => Self::Retirer,
            "rename" => match champ("to") {
                Some(vers) => Self::Renommer(lequel, vers.to_owned()),
                None => return fault("island.rename : to, le nouveau nom, est attendu"),
            },
            "dissolve" => Self::Dissoudre(lequel),
            "move" => Self::Deplacer(lequel, deux()?, relatif),
            "resize" => Self::Agrandir(lequel, deux()?, relatif),
            "center" => Self::Centrer(lequel),
            "layout" => {
                let voulu = champ("layout").unwrap_or_default();
                let choix = match voulu {
                    "next" => Choix::Suivant(true),
                    "prev" => Choix::Suivant(false),
                    _ => match Rangement::from_name(voulu) {
                        Some(rangement) => Choix::Un(rangement),
                        None => {
                            return fault(format!(
                                "layout : dwindle, master, scrolling, monocle, free, next ou prev est attendu ({voulu})"
                            ));
                        }
                    },
                };
                Self::Ranger(lequel, choix)
            }
            "focus" => Self::Aller(nom()?),
            "save" => Self::Garder(lequel),
            "restore" => Self::Rappeler(nom()?),
            "forget" => Self::Oublier(nom()?),
            _ => return Ok(None),
        }))
    }

    /// The window it is about, when it names one.
    pub fn target(&self, premier: &Valeur) -> Lu<Cible> {
        match (self, premier.field("window")) {
            (Self::Ajouter(_) | Self::Retirer | Self::Creer(..), Some(_)) => Cible::parse(premier),
            _ => Ok(Cible::Active),
        }
    }

    fn name(&self) -> Option<&str> {
        match self {
            Self::Retirer => None,
            Self::Renommer(_, vers) => Some(vers),
            Self::Ajouter(nom) | Self::Aller(nom) | Self::Rappeler(nom) | Self::Oublier(nom) => {
                Some(nom)
            }
            Self::Creer(nom, _)
            | Self::Dissoudre(nom)
            | Self::Deplacer(nom, ..)
            | Self::Agrandir(nom, ..)
            | Self::Centrer(nom)
            | Self::Ranger(nom, _)
            | Self::Garder(nom) => nom.as_deref(),
        }
    }
}

/// An island put aside, and the program of each of its windows: by it one
/// finds them again once they are others.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Garde {
    ilot: IlotGarde,
    classes: Vec<(Numero, String)>,
}

pub(crate) type Gardes = BTreeMap<String, Garde>;

/// The island whose frame shows for a moment.
#[derive(Debug, Default)]
pub(crate) struct Montre {
    nom: Option<(String, Instant)>,
    minuterie: Option<RegistrationToken>,
}

impl Kinesis {
    /// Does what one asks of an island, and shows it.
    pub(crate) fn order_island(&mut self, ordre: &Ordre) -> Result<()> {
        let fait = |rendu: Result<(), kinesis_core::tuiles::Refus>| match rendu {
            Ok(()) => Ok(()),
            Err(refus) => bail!("îlot : {refus}"),
        };
        let vue = self.seen_of_screen().cadre;
        let geste = match ordre {
            Ordre::Creer(nom, depuis) => {
                let choix = match depuis {
                    Depuis::Active => kinesis_core::Choix::Active,
                    Depuis::Collees => kinesis_core::Choix::Collees,
                    Depuis::Vues => kinesis_core::Choix::Vues(vue),
                };
                let nom = nom.clone().unwrap_or_else(|| self.free_name());
                GesteIlot::Creer(nom, choix)
            }
            Ordre::Ajouter(nom) => GesteIlot::Ajouter(nom.clone()),
            Ordre::Retirer => GesteIlot::Retirer,
            Ordre::Renommer(nom, vers) => GesteIlot::Renommer(nom.clone(), vers.clone()),
            Ordre::Dissoudre(nom) => GesteIlot::Dissoudre(nom.clone()),
            Ordre::Deplacer(nom, (x, y), relatif) => {
                let pas = if *relatif {
                    (*x, *y)
                } else {
                    // Told in the layout of the monitors, like a window.
                    let cadre = self.island_named(nom.as_deref())?.cadre;
                    let moniteur = self.sorties[self.focused_output()].place();
                    let coin = self.view_origin() - moniteur;
                    let ici = (cadre.x - f64::from(coin.x), cadre.y - f64::from(coin.y));
                    (x - ici.0, y - ici.1)
                };
                GesteIlot::Deplacer(nom.clone(), pas)
            }
            Ordre::Agrandir(nom, (l, h), relatif) => {
                let de = if *relatif {
                    (*l, *h)
                } else {
                    let cadre = self.island_named(nom.as_deref())?.cadre;
                    (l - cadre.l, h - cadre.h)
                };
                let membres = self.island_named(nom.as_deref())?.membres;
                self.impose_sizes(&membres);
                GesteIlot::Agrandir(nom.clone(), de)
            }
            Ordre::Centrer(nom) => GesteIlot::Centrer(nom.clone(), vue),
            Ordre::Ranger(nom, choix) => {
                let voulu = match choix {
                    Choix::Un(rangement) => *rangement,
                    Choix::Suivant(apres) => {
                        let ici = self.island_named(nom.as_deref())?.rangement;
                        ici.unwrap_or(Rangement::Libre).beside(*apres)
                    }
                    Choix::Defaut => Rangement::Libre,
                };
                GesteIlot::Ranger(nom.clone(), Some(voulu))
            }
            Ordre::Aller(nom) => {
                let ilot = self.island_named(Some(nom))?;
                let recente = self.recentes.iter().find(|f| ilot.membres.contains(f));
                let vers = recente.or(ilot.membres.first()).copied();
                self.monde.focus(vers.context("îlot vide")?);
                self.show_island(nom.clone());
                self.bring_active();
                return Ok(());
            }
            Ordre::Garder(nom) => {
                let ilot = self.monde.saved_island(nom.as_deref());
                let ilot = ilot.map_err(|refus| anyhow::anyhow!("îlot : {refus}"))?;
                let classe = |numero: &Numero| Some((*numero, self.names_of(*numero)?.0));
                let classes = ilot.windows().iter().filter_map(classe).collect();
                let nom = ilot.name().to_owned();
                self.ilots_gardes
                    .insert(nom.clone(), Garde { ilot, classes });
                self.show_island(nom);
                return Ok(());
            }
            Ordre::Rappeler(nom) => {
                let garde = self.ilots_gardes.get(nom).cloned();
                let garde = garde.with_context(|| format!("aucun îlot gardé sous « {nom} »"))?;
                let qui = self.stand_ins(&garde);
                fait(self.monde.restore_island(&garde.ilot, &qui))?;
                let venues: Vec<Numero> = qui.iter().map(|(_, numero)| *numero).collect();
                self.impose_sizes(&venues);
                self.show_island(nom.clone());
                return Ok(());
            }
            Ordre::Oublier(nom) => {
                let oublie = self.ilots_gardes.remove(nom);
                oublie.with_context(|| format!("aucun îlot gardé sous « {nom} »"))?;
                return Ok(());
            }
        };
        fait(self.monde.island(&geste))?;
        let active = self.monde.active();
        let sien = active.and_then(|active| self.monde.island_of(active));
        let nom = ordre.name().map(str::to_owned);
        if let Some(nom) = nom.or(sien.map(|(nom, _)| nom)) {
            self.show_island(nom);
        }
        Ok(())
    }

    fn island_named(&self, nom: Option<&str>) -> Result<IlotVu> {
        let sien = |ilot: &IlotVu| nom.map_or(ilot.actif, |nom| ilot.nom == nom);
        let trouve = self.monde.islands().into_iter().find(sien);
        trouve.with_context(|| match nom {
            Some(nom) => format!("îlot : aucun de ce nom, « {nom} »"),
            None => "îlot : la fenêtre active n'est d'aucun".to_owned(),
        })
    }

    /// Who stands for each window of an island put aside: itself if it is
    /// still on this screen, else another one of its program.
    fn stand_ins(&self, garde: &Garde) -> Vec<(Numero, Numero)> {
        let ici = self.monde.active_screen();
        let mut la: Vec<(Numero, String)> = Vec::new();
        for suivie in &self.fenetres {
            if self.monde.screen_of(suivie.numero) == Some(ici) {
                la.push((suivie.numero, suivie.names().0));
            }
        }
        let mut qui = Vec::new();
        let restees = garde.classes.iter().filter(|une| la.contains(une));
        qui.extend(restees.map(|(numero, _)| (*numero, *numero)));
        la.retain(|(numero, _)| qui.iter().all(|(_, pris)| pris != numero));
        for (ancienne, classe) in &garde.classes {
            if qui.iter().any(|(faite, _)| faite == ancienne) {
                continue;
            }
            if let Some(rang) = la.iter().position(|(_, autre)| autre == classe) {
                qui.push((*ancienne, la.remove(rang).0));
            }
        }
        qui
    }

    /// The frame of this island shows for a moment.
    fn show_island(&mut self, nom: String) {
        if let Some(jeton) = self.ilot_montre.minuterie.take() {
            self.boucle.remove(jeton);
        }
        self.ilot_montre.nom = Some((nom, Instant::now() + MOMENT));
        let posee = self
            .boucle
            .insert_source(Timer::from_duration(MOMENT), |_, (), kinesis| {
                kinesis.ilot_montre = Montre::default();
                kinesis.redraw();
                TimeoutAction::Drop
            });
        self.ilot_montre.minuterie = posee.ok();
    }

    /// The island the hand carries by its frame.
    pub(crate) fn island_in_hand(&self) -> Option<String> {
        let prise = self.prise.as_ref()?;
        (prise.sorte == Prise::Ilot && prise.partie)
            .then(|| self.monde.island_of(prise.numero))
            .flatten()
            .map(|(nom, _)| nom)
    }

    /// The frames to draw now, each with its name. Nothing most of the time.
    pub(crate) fn island_frames(&self) -> (Vec<Trace>, Vec<Pastille>) {
        let voulu = self.configuration.reglages.libre.cadre_ilot;
        let mut montres: Vec<String> = Vec::new();
        if voulu == CadreIlot::Jamais {
            return Default::default();
        }
        if voulu == CadreIlot::Touche {
            let tenue = self.carried();
            let tenu = tenue.and_then(|f| self.monde.island_of(f));
            montres.extend(self.island_in_hand().or(tenu.map(|(nom, _)| nom)));
            let maintenant = Instant::now();
            let touche = self.ilot_montre.nom.as_ref();
            let touche = touche.filter(|(_, fin)| *fin > maintenant);
            montres.extend(touche.map(|(nom, _)| nom.clone()));
            if montres.is_empty() {
                return Default::default();
            }
        }
        let couleur = self.configuration.reglages.decor.reperes.couleur;
        let ilots = self.monde.islands().into_iter();
        ilots
            .filter(|ilot| match voulu {
                CadreIlot::Toujours => true,
                CadreIlot::Actif => ilot.actif,
                CadreIlot::Touche | CadreIlot::Jamais => montres.contains(&ilot.nom),
            })
            .enumerate()
            .map(|(rang, ilot)| {
                let cadre = ilot.cadre.inset((-MARGE).into());
                let texte = match ilot.rangement {
                    Some(rangement) => format!("{} — {}", ilot.nom, rangement.name()),
                    None => ilot.nom,
                };
                (
                    Trace::outline(rang, cadre, couleur),
                    Pastille::above(rang, cadre, texte),
                )
            })
            .unzip()
    }

    /// The islands of the active screen, for the native IPC.
    pub(crate) fn describe_islands(&self) -> Vec<kinesis_ipc::Ilot> {
        let entier = |valeur: f64| valeur.round() as i32;
        let ilots = self.monde.islands().into_iter();
        let ilots = ilots.map(|ilot| kinesis_ipc::Ilot {
            position: (entier(ilot.cadre.x), entier(ilot.cadre.y)),
            taille: (entier(ilot.cadre.l), entier(ilot.cadre.h)),
            rangement: ilot.rangement.unwrap_or(Rangement::Libre).name().to_owned(),
            fenetres: ilot.membres.len(),
            active: ilot.actif,
            nom: ilot.nom,
        });
        ilots.collect()
    }

    /// The first name nobody has here, for an island that was given none.
    fn free_name(&self) -> String {
        let pris: Vec<String> = self.monde.islands().into_iter().map(|i| i.nom).collect();
        let noms = (1..).map(|rang| format!("îlot {rang}"));
        { noms }
            .find(|nom| !pris.contains(nom))
            .expect("il y a toujours un nombre de plus")
    }

    /// `kinesis.get_islands()`: those of the active screen.
    pub(crate) fn islands_value(&self) -> Valeur {
        let ilots = self.monde.islands().into_iter();
        Valeur::list(ilots.map(|ilot| {
            let fenetres = ilot.membres.iter().map(|f| Cible::address(f.0).into());
            let rangement = ilot.rangement.unwrap_or(Rangement::Libre);
            let cadre = ilot.cadre;
            Valeur::from_fields([
                ("name", ilot.nom.into()),
                ("layout", rangement.name().into()),
                ("active", Valeur::Logique(ilot.actif)),
                ("windows", Valeur::list(fenetres)),
                ("x", Valeur::Nombre(cadre.x)),
                ("y", Valeur::Nombre(cadre.y)),
                ("width", Valeur::Nombre(cadre.l)),
                ("height", Valeur::Nombre(cadre.h)),
            ])
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hl::Refus;

    #[test]
    fn an_order_says_what_it_lacks() {
        let nomme = Valeur::from_fields([("name", "a".into())]);
        let lu = |geste: &str, premier: &Valeur| Ordre::parse(geste, premier);
        assert_eq!(
            lu("create", &"a".into()),
            Ok(Some(Ordre::Creer(Some("a".into()), Depuis::Active)))
        );
        assert_eq!(lu("join", &nomme), Ok(Some(Ordre::Ajouter("a".into()))));
        assert_eq!(
            lu("dissolve", &Valeur::Rien),
            Ok(Some(Ordre::Dissoudre(None)))
        );
        // It is named later, by the first free name.
        assert_eq!(
            lu("create", &Valeur::Rien),
            Ok(Some(Ordre::Creer(None, Depuis::Active)))
        );
        for geste in ["join", "move", "rename", "layout", "restore"] {
            assert!(
                matches!(lu(geste, &Valeur::Rien), Err(Refus::Faute(_))),
                "{geste}"
            );
        }
        assert_eq!(lu("explode", &nomme), Ok(None));
    }
}
