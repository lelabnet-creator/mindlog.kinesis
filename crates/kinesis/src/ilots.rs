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
use kinesis_core::{Fenetre as Numero, GesteIlot, IlotGarde, IlotVu, Rect, Teinte};
use serde::{Deserialize, Serialize};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Physical, Point};

use crate::etat::Kinesis;
use crate::hl::{Choix, Cible, Lu, Prise, fault, number};
use crate::monocle::Pastille;
use crate::recul::{Pas, VueReculee};
use crate::reglages::{CadreIlot, Couleur};
use crate::traces::Trace;

/// How long a frame shows after one touched its island.
const MOMENT: Duration = Duration::from_millis(1500);
/// How far from its windows a frame stands.
const MARGE: f64 = 6.0;
/// How far the hand goes before a press on a name is no click any more.
const CLIC: f64 = 4.0;
/// How much of the view an island one goes to may take.
const PLACE: f64 = 0.9;
/// The colors an island is given when nobody says one, in this order.
const TEINTES: [Teinte; 8] = [
    [0x4f, 0x8f, 0xf7],
    [0x2f, 0xb6, 0x7c],
    [0xf2, 0xa3, 0x3a],
    [0xe5, 0x56, 0x6d],
    [0x9b, 0x6c, 0xf2],
    [0x22, 0xb8, 0xcf],
    [0xd6, 0x5d, 0xb1],
    [0xa3, 0xb1, 0x3b],
];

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
    /// Without a name, it gets the first free one; without a color, the first
    /// no other one has.
    Creer(Option<String>, Depuis, Option<Teinte>),
    Ajouter(String),
    Retirer,
    Renommer(Option<String>, String),
    /// Without a color, the next one of the palette.
    Colorer(Option<String>, Option<Teinte>),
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
        let teinte = |geste: &str| match champ("color") {
            None => Ok(None),
            Some(texte) => match Couleur::try_from(texte.to_owned()) {
                Ok(Couleur(rvb)) => Ok(Some(rvb.map(|c| (c * 255.0).round() as u8))),
                Err(erreur) => fault(format!("island.{geste} : {erreur}")),
            },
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
                let nom = lequel.filter(|nom| !nom.trim().is_empty());
                Self::Creer(nom, depuis, teinte("create")?)
            }
            "join" => Self::Ajouter(nom()?),
            "leave" => Self::Retirer,
            "rename" => match champ("to") {
                Some(vers) => Self::Renommer(lequel, vers.to_owned()),
                None => return fault("island.rename : to, le nouveau nom, est attendu"),
            },
            "color" => match champ("color") {
                None | Some("next") => Self::Colorer(lequel, None),
                Some(_) => Self::Colorer(lequel, teinte("color")?),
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
            Self::Creer(nom, ..)
            | Self::Colorer(nom, _)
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

/// The island the hand holds by its name.
#[derive(Debug)]
pub(crate) struct Tenu {
    ecran: u32,
    nom: String,
    bouton: u32,
    /// The point of the plane the hand was last at.
    ici: Point<f64, Logical>,
    /// How far it went since the press, on the glass.
    chemin: f64,
}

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
        let mut teinte = None;
        let geste = match ordre {
            Ordre::Creer(nom, depuis, couleur) => {
                let choix = match depuis {
                    Depuis::Active => kinesis_core::Choix::Active,
                    Depuis::Collees => kinesis_core::Choix::Collees,
                    Depuis::Vues => kinesis_core::Choix::Vues(vue),
                };
                let nom = nom.clone().unwrap_or_else(|| self.free_name());
                let couleur = couleur.unwrap_or_else(|| self.free_color());
                teinte = Some(GesteIlot::Colorer(Some(nom.clone()), couleur));
                GesteIlot::Creer(nom, choix)
            }
            Ordre::Ajouter(nom) => GesteIlot::Ajouter(nom.clone()),
            Ordre::Retirer => GesteIlot::Retirer,
            Ordre::Renommer(nom, vers) => GesteIlot::Renommer(nom.clone(), vers.clone()),
            Ordre::Colorer(nom, couleur) => {
                let ici = self.island_named(nom.as_deref())?;
                let suivante = || {
                    let rang = TEINTES.iter().position(|t| Some(*t) == ici.couleur);
                    TEINTES[rang.map_or(0, |rang| (rang + 1) % TEINTES.len())]
                };
                GesteIlot::Colorer(nom.clone(), couleur.unwrap_or_else(suivante))
            }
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
                self.go_to_island(self.monde.active_screen(), &ilot);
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
        if let Some(teinte) = teinte {
            fait(self.monde.island(&teinte))?;
        }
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

    /// The frames to draw now on this output, each with its name. Nothing
    /// most of the time.
    pub(crate) fn island_frames(
        &self,
        rang: usize,
        recul: Option<&VueReculee>,
    ) -> (Vec<Trace>, Vec<Pastille>) {
        let montres = self.shown_islands(rang, recul).into_iter().enumerate();
        let barres = self.reserves.get(rang).copied().unwrap_or_default();
        let habille = |(rang, (_, cadre, ilot)): (usize, (u32, Rect, IlotVu))| {
            let couleur = Couleur(shade(&ilot, rang));
            let pastille = Pastille::above(rang, cadre, title(&ilot), couleur.0, barres);
            (Trace::outline(rang, cadre, couleur), pastille)
        };
        montres.map(habille).unzip()
    }

    /// The islands whose frame shows on this output: the screen of each, and
    /// that frame on the plane.
    fn shown_islands(&self, rang: usize, recul: Option<&VueReculee>) -> Vec<(u32, Rect, IlotVu)> {
        let voulu = self.configuration.reglages.libre.cadre_ilot;
        if voulu == CadreIlot::Jamais {
            return Vec::new();
        }
        let (vue, echelle) = self.drawn_from(rang, recul);
        let pixels = self.sorties[rang].vue_pixels().to_f64();
        let vue = vue.to_f64();
        let vu = Rect::new(
            vue.x / echelle,
            vue.y / echelle,
            pixels.w / echelle,
            pixels.h / echelle,
        );
        let active = self.monde.active_screen();
        let touche = self.touched_islands();
        let mut montres = Vec::new();
        for (numero, _, ecran) in self.monde.screens() {
            // What covers a screen covers its frames too.
            if ecran.fullscreen().is_some() {
                continue;
            }
            for ilot in self.monde.islands_on(numero) {
                let montre = match voulu {
                    CadreIlot::Toujours => true,
                    CadreIlot::Actif => ilot.actif && numero == active,
                    CadreIlot::Touche => numero == active && touche.contains(&ilot.nom),
                    CadreIlot::Jamais => false,
                };
                let cadre = ilot.cadre.inset((-MARGE).into());
                let en_vue = cadre.x < vu.right()
                    && cadre.right() > vu.x
                    && cadre.y < vu.bottom()
                    && cadre.bottom() > vu.y;
                if montre && en_vue {
                    montres.push((numero, cadre, ilot));
                }
            }
        }
        montres
    }

    /// The islands the hand holds, or that one just asked something of.
    fn touched_islands(&self) -> Vec<String> {
        let tenue = self.carried();
        let tenu = tenue.and_then(|f| self.monde.island_of(f));
        let maintenant = Instant::now();
        let touche = self.ilot_montre.nom.as_ref();
        let touche = touche.filter(|(_, fin)| *fin > maintenant);
        let en_main = self.island_in_hand().or(tenu.map(|(nom, _)| nom));
        let nomme = self.ilot_tenu.as_ref().map(|tenu| tenu.nom.clone());
        let touche = touche.map(|(nom, _)| nom.clone());
        en_main.into_iter().chain(nomme).chain(touche).collect()
    }

    /// The pixel of the plane in the corner of this output, and how many of
    /// its pixels one of the plane takes.
    fn drawn_from(&self, rang: usize, recul: Option<&VueReculee>) -> (Point<i32, Physical>, f64) {
        recul.map_or_else(
            || (self.camera_of(rang), self.sorties[rang].echelle()),
            |recul| (recul.vue, recul.echelle),
        )
    }

    /// The island whose name is under the mouse, and its screen.
    fn island_by_name(&self) -> Option<(u32, IlotVu)> {
        let rang = self.mouse_output();
        // A ball shows its names bent: there, the windows alone are taken.
        if self.globe_of(rang).is_some() {
            return None;
        }
        let recul = self.stepped_back(rang);
        let (vue, echelle) = self.drawn_from(rang, recul.as_ref());
        let textes = self.sorties[rang].echelle();
        let souris = self.on_glass(self.mouse_or_center());
        let souris: Point<i32, Physical> = souris.to_physical(textes).to_i32_round();
        let montres = self.shown_islands(rang, recul.as_ref()).into_iter();
        let barres = self.reserves.get(rang).copied().unwrap_or_default();
        { montres.enumerate() }
            .find(|(rang, (_, cadre, ilot))| {
                let pastille = Pastille::above(*rang, *cadre, title(ilot), [0.0; 3], barres);
                pastille.plate(vue, echelle, textes).contains(souris)
            })
            .map(|(_, (ecran, _, ilot))| (ecran, ilot))
    }

    /// A press on the name of an island holds it whole; with the right
    /// button, it asks the desktop to name it. True when it took it.
    pub(crate) fn press_on_island(&mut self, bouton: u32) -> bool {
        let point = self.mouse_or_center() + self.mouse_view();
        let gauche = bouton == crate::entrees::BOUTON_GAUCHE;
        if !gauche && bouton != crate::peripheriques::BOUTON_DROIT
            || self.bar_beneath(point).is_some()
            || self.menu_beneath(point).is_some()
        {
            return false;
        }
        let Some((ecran, ilot)) = self.island_by_name() else {
            return false;
        };
        if gauche {
            self.ilot_tenu = Some(Tenu {
                ecran,
                nom: ilot.nom,
                bouton,
                ici: point,
                chemin: 0.0,
            });
        } else {
            self.focus_island(ecran, &ilot);
            self.arrange();
            self.emit_event("island", &format!("edit,{}", ilot.nom));
        }
        true
    }

    /// The hand that holds an island by its name moves. True when it holds
    /// one.
    pub(crate) fn carry_island(&mut self, point: Point<f64, Logical>) -> bool {
        let facteur = self.plane_factor(self.mouse_output());
        let Some(tenu) = &mut self.ilot_tenu else {
            return false;
        };
        let pas = point - tenu.ici;
        tenu.chemin += pas.x.hypot(pas.y) * facteur.min(1.0);
        if tenu.chemin <= CLIC {
            return true;
        }
        // Whole pixels; what is left of them goes with the next step.
        let entier = (pas.x.round(), pas.y.round());
        tenu.ici += Point::from(entier);
        let (ecran, geste) = (
            tenu.ecran,
            GesteIlot::Deplacer(Some(tenu.nom.clone()), entier),
        );
        let mut parti = false;
        self.monde
            .on_screen(ecran, |monde| parti = monde.island(&geste).is_ok());
        if parti {
            self.place();
            self.redraw();
        } else {
            // Undone under the hand.
            self.ilot_tenu = None;
        }
        true
    }

    /// The button that held an island by its name is released: a click goes
    /// to it. True when it held one.
    pub(crate) fn release_island(&mut self, bouton: u32) -> bool {
        let Some(tenu) = self.ilot_tenu.take_if(|tenu| tenu.bouton == bouton) else {
            return false;
        };
        if tenu.chemin > CLIC {
            self.arrange();
            return true;
        }
        let ilots = self.monde.islands_on(tenu.ecran).into_iter();
        if let Some(ilot) = { ilots }.find(|ilot| ilot.nom == tenu.nom) {
            self.go_to_island(tenu.ecran, &ilot);
        }
        true
    }

    /// The keyboard goes to the window of this island that had it last.
    fn focus_island(&mut self, ecran: u32, ilot: &IlotVu) {
        self.monde.goto(ecran);
        let recente = self.recentes.iter().find(|f| ilot.membres.contains(f));
        if let Some(vers) = recente.or(ilot.membres.first()).copied() {
            self.monde.focus(vers);
        }
        self.show_island(ilot.nom.clone());
    }

    /// Goes to this island. On the plane without an edge, one sees it whole,
    /// from as far as it takes.
    fn go_to_island(&mut self, ecran: u32, ilot: &IlotVu) {
        self.focus_island(ecran, ilot);
        if !self.monde.is_boundless(ecran) {
            self.arrange();
            self.lead_to_active(false);
            self.plane_zoom(Pas::A(100.0));
            return;
        }
        let milieu = ilot.cadre.center();
        self.look_over((milieu.x, milieu.y).into());
        let vue = self.sorties[self.focused_output()].vue().to_f64();
        let part = (vue.w / ilot.cadre.l).min(vue.h / ilot.cadre.h) * PLACE;
        self.plane_zoom(Pas::A((part * 100.0).min(100.0)));
    }

    /// The islands of the active screen, for the native IPC.
    pub(crate) fn describe_islands(&self) -> Vec<kinesis_ipc::Ilot> {
        let entier = |valeur: f64| valeur.round() as i32;
        let ilots = self.monde.islands().into_iter().enumerate();
        let ilots = ilots.map(|(rang, ilot)| kinesis_ipc::Ilot {
            position: (entier(ilot.cadre.x), entier(ilot.cadre.y)),
            taille: (entier(ilot.cadre.l), entier(ilot.cadre.h)),
            rangement: ilot.rangement.unwrap_or(Rangement::Libre).name().to_owned(),
            fenetres: ilot.membres.len(),
            active: ilot.actif,
            couleur: written(shade(&ilot, rang)),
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

    /// The first color no island has here, for one that was given none.
    fn free_color(&self) -> Teinte {
        let prises: Vec<Teinte> = self
            .monde
            .islands()
            .iter()
            .filter_map(|ilot| ilot.couleur)
            .collect();
        let libre = TEINTES.iter().find(|teinte| !prises.contains(teinte));
        *libre.unwrap_or(&TEINTES[prises.len() % TEINTES.len()])
    }

    /// `hyprctl islands`, always as JSON: those of the active screen, and the
    /// addresses of their windows as `hyprctl clients` writes them.
    pub(crate) fn islands_json(&self) -> String {
        let ilots = self.monde.islands().into_iter().enumerate();
        let ilots = ilots.map(|(rang, ilot)| {
            let fenetres = ilot.membres.iter().map(|f| Cible::address(f.0));
            serde_json::json!({
                "name": ilot.nom,
                "color": written(shade(&ilot, rang)),
                "layout": ilot.rangement.unwrap_or(Rangement::Libre).name(),
                "active": ilot.actif,
                "windows": fenetres.collect::<Vec<_>>(),
            })
        });
        serde_json::Value::from_iter(ilots).to_string()
    }

    /// `kinesis.get_islands()`: those of the active screen.
    pub(crate) fn islands_value(&self) -> Valeur {
        let ilots = self.monde.islands().into_iter().enumerate();
        Valeur::list(ilots.map(|(rang, ilot)| {
            let couleur = written(shade(&ilot, rang));
            let fenetres = ilot.membres.iter().map(|f| Cible::address(f.0).into());
            let rangement = ilot.rangement.unwrap_or(Rangement::Libre);
            let cadre = ilot.cadre;
            Valeur::from_fields([
                ("name", ilot.nom.into()),
                ("color", couleur.into()),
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

/// Its color, or the one its rank gives it if it was made without.
pub(crate) fn shade(ilot: &IlotVu, rang: usize) -> [f32; 3] {
    let teinte = ilot.couleur.unwrap_or(TEINTES[rang % TEINTES.len()]);
    teinte.map(|c| f32::from(c) / 255.0)
}

fn written(couleur: [f32; 3]) -> String {
    Couleur(couleur).into()
}

/// What its name says over its frame.
fn title(ilot: &IlotVu) -> String {
    match ilot.rangement {
        Some(rangement) => format!("{} — {}", ilot.nom, rangement.name()),
        None => ilot.nom.clone(),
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
            Ok(Some(Ordre::Creer(Some("a".into()), Depuis::Active, None)))
        );
        assert_eq!(lu("join", &nomme), Ok(Some(Ordre::Ajouter("a".into()))));
        assert_eq!(
            lu("dissolve", &Valeur::Rien),
            Ok(Some(Ordre::Dissoudre(None)))
        );
        // It is named later, by the first free name.
        assert_eq!(
            lu("create", &Valeur::Rien),
            Ok(Some(Ordre::Creer(None, Depuis::Active, None)))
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
