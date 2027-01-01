//! The gestures of the touchpad (QUO-4): what several fingers draw, and what
//! `hl.gesture` makes of it.
//!
//! Two halves. [`Main`] watches the fingers and says whether they scroll,
//! swipe or pinch: the part libinput plays for Hyprland. The rest follows the
//! `trackpad` of Hyprland 0.57.2: the same thresholds, the same directions.

use std::collections::BTreeMap;

use kinesis_config::Valeur;
use kinesis_core::tuiles::Coin;
use kinesis_core::{Etat, Fenetre, Numero, Plein, Sens};
use smithay::backend::input::InputTime;
use smithay::input::pointer::{
    GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
    GestureSwipeEndEvent, GestureSwipeUpdateEvent,
};
use smithay::utils::SERIAL_COUNTER;

use crate::doigts::{Pincee, Traine};
use crate::etat::Kinesis;
use crate::hl::{Action, Bascule, Cible, Lieu, Lu, fault, number};
use crate::raccourcis::Modificateurs;

/// How far the fingers go before they mean something, as a share of the
/// width of the pad: about a millimeter and a half.
const DEPART: f64 = 0.015;
/// Below this course, in pixels, a swipe has no direction yet.
const SANS_DIRECTION: f64 = 5.0;
/// Below this change of scale, a pinch has none either.
const SANS_ECHELLE: f64 = 0.1;

/// What the fingers do together, from one moment to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mouvement {
    Debut {
        pincement: bool,
        doigts: u32,
    },
    Suite {
        /// Of the middle of the fingers, in pixels.
        delta: (f64, f64),
        /// The spread of the fingers, 1 at the start.
        echelle: f64,
        /// In degrees, clockwise.
        rotation: f64,
    },
    Fin {
        annule: bool,
    },
}

/// Who gets what the fingers just moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voie {
    /// The cursor or the scrolling.
    Libre,
    /// Nobody yet: they may still pinch.
    Retenue,
    /// The gesture.
    Prise,
}

type Points = BTreeMap<usize, (f64, f64)>;

#[derive(Debug, Default)]
enum Jeu {
    /// Less than two fingers.
    #[default]
    Libre,
    /// They landed there, and did not say what they want.
    Attente(Points),
    Defilement(usize),
    Balayage(Points),
    Pincement {
        avant: Points,
        ecart: f64,
    },
    /// A gesture ended: the fingers left on the pad move nothing.
    Muet,
}

/// The fingers on a pad.
#[derive(Debug, Default)]
pub struct Main {
    jeu: Jeu,
}

fn middle(points: &Points) -> (f64, f64) {
    let nombre = points.len().max(1) as f64;
    let (x, y) = points
        .values()
        .fold((0.0, 0.0), |(x, y), point| (x + point.0, y + point.1));
    (x / nombre, y / nombre)
}

/// How far the fingers stand from their middle, on average.
fn spread(points: &Points) -> f64 {
    let (x, y) = middle(points);
    let ecarts = points
        .values()
        .map(|point| (point.0 - x).hypot(point.1 - y));
    ecarts.sum::<f64>() / points.len().max(1) as f64
}

/// How much the fingers turned around their middle, in degrees.
fn turn(avant: &Points, apres: &Points) -> f64 {
    let (centre_avant, centre) = (middle(avant), middle(apres));
    let mut somme = 0.0;
    for (doigt, point) in apres {
        let Some(ancien) = avant.get(doigt) else {
            continue;
        };
        let (ax, ay) = (ancien.0 - centre_avant.0, ancien.1 - centre_avant.1);
        let (bx, by) = (point.0 - centre.0, point.1 - centre.1);
        somme += (ax * by - ay * bx).atan2(ax * bx + ay * by);
    }
    (somme / apres.len().max(1) as f64).to_degrees()
}

fn walk(avant: &Points, apres: &Points) -> (f64, f64) {
    let (a, b) = (middle(avant), middle(apres));
    (b.0 - a.0, b.1 - a.1)
}

impl Main {
    /// A gesture is under way: the contact is no click.
    pub fn is_playing(&self) -> bool {
        matches!(
            self.jeu,
            Jeu::Balayage(_) | Jeu::Pincement { .. } | Jeu::Muet
        )
    }

    /// The fingers are there, in pixels of a pad this wide.
    pub fn follow(&mut self, doigts: &Points, largeur: f64) -> (Vec<Mouvement>, Voie) {
        let mut dits = Vec::new();
        let nombre = doigts.len();
        let compte = match &self.jeu {
            Jeu::Balayage(avant) | Jeu::Pincement { avant, .. } => Some(avant.len()),
            _ => None,
        };
        if let Some(compte) = compte.filter(|compte| *compte != nombre) {
            // A finger more is another gesture; a finger less ends this one.
            let annule = nombre > compte;
            dits.push(Mouvement::Fin { annule });
            self.jeu = if annule { Jeu::Libre } else { Jeu::Muet };
        }
        match &self.jeu {
            _ if nombre == 0 => self.jeu = Jeu::Libre,
            Jeu::Muet => return (dits, Voie::Prise),
            _ if nombre == 1 => self.jeu = Jeu::Libre,
            Jeu::Libre => self.jeu = Jeu::Attente(doigts.clone()),
            Jeu::Attente(depart) if !depart.keys().eq(doigts.keys()) => {
                self.jeu = Jeu::Attente(doigts.clone());
            }
            Jeu::Defilement(compte) if *compte != nombre => {
                self.jeu = Jeu::Attente(doigts.clone());
            }
            _ => {}
        }
        if let Jeu::Attente(depart) = &self.jeu {
            let (dx, dy) = walk(depart, doigts);
            let course = dx.hypot(dy);
            let ecart = spread(depart);
            let ouverture = (spread(doigts) - ecart).abs();
            let seuil = DEPART * largeur;
            if course.max(ouverture) < seuil {
                return (dits, Voie::Retenue);
            }
            // Two fingers scroll far more often than they pinch.
            let poids = if nombre == 2 { 2.0 } else { 1.0 };
            let pincement = ouverture > course * poids && ecart > 0.0;
            if nombre == 2 && !pincement {
                self.jeu = Jeu::Defilement(nombre);
            } else {
                dits.push(Mouvement::Debut {
                    pincement,
                    doigts: u32::try_from(nombre).unwrap_or(u32::MAX),
                });
                let avant = depart.clone();
                self.jeu = if pincement {
                    Jeu::Pincement { avant, ecart }
                } else {
                    Jeu::Balayage(avant)
                };
            }
        }
        match &mut self.jeu {
            Jeu::Balayage(avant) => {
                let delta = walk(avant, doigts);
                if delta != (0.0, 0.0) {
                    dits.push(Mouvement::Suite {
                        delta,
                        echelle: 1.0,
                        rotation: 0.0,
                    });
                }
                avant.clone_from(doigts);
                (dits, Voie::Prise)
            }
            Jeu::Pincement { avant, ecart } => {
                if *avant != *doigts {
                    dits.push(Mouvement::Suite {
                        delta: walk(avant, doigts),
                        echelle: spread(doigts) / *ecart,
                        rotation: turn(avant, doigts),
                    });
                }
                avant.clone_from(doigts);
                (dits, Voie::Prise)
            }
            _ => (dits, Voie::Libre),
        }
    }
}

/// The way a gesture goes. The names of the pinch are those of Hyprland:
/// `pinchin`, the fingers move apart, what they hold grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Balayage,
    Horizontal,
    Vertical,
    Gauche,
    Droite,
    Haut,
    Bas,
    Pincement,
    Agrandir,
    Reduire,
}

impl Direction {
    pub fn parse(nom: &str) -> Option<Self> {
        Some(match nom.to_lowercase().as_str() {
            "swipe" => Self::Balayage,
            "horizontal" | "horiz" => Self::Horizontal,
            "vertical" | "vert" => Self::Vertical,
            "left" | "l" => Self::Gauche,
            "right" | "r" => Self::Droite,
            "up" | "u" | "top" | "t" => Self::Haut,
            "down" | "d" | "bottom" | "b" => Self::Bas,
            "pinch" => Self::Pincement,
            "pinchin" | "zoomin" => Self::Agrandir,
            "pinchout" | "zoomout" => Self::Reduire,
            _ => return None,
        })
    }

    /// The name the functions of the configuration receive.
    fn name(self) -> &'static str {
        match self {
            Self::Balayage => "SWIPE",
            Self::Horizontal => "HORIZONTAL",
            Self::Vertical => "VERTICAL",
            Self::Gauche => "LEFT",
            Self::Droite => "RIGHT",
            Self::Haut => "UP",
            Self::Bas => "DOWN",
            Self::Pincement => "PINCH",
            Self::Agrandir => "PINCH_IN",
            Self::Reduire => "PINCH_OUT",
        }
    }

    /// The family it belongs to.
    fn axis(self) -> Self {
        match self {
            Self::Gauche | Self::Droite => Self::Horizontal,
            Self::Haut | Self::Bas => Self::Vertical,
            Self::Agrandir | Self::Reduire => Self::Pincement,
            autre => autre,
        }
    }

    /// A gesture laid down for this direction answers one that goes there.
    fn welcomes(self, vue: Self) -> bool {
        self == vue
            || self == vue.axis()
            || (self == Self::Balayage && vue.axis() != Self::Pincement)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Loupe {
    /// To this level, and back.
    Bascule(f64),
    /// That many times closer.
    Fois(f64),
    /// As the fingers spread.
    Suit,
}

/// What a gesture does.
#[derive(Debug, Clone, PartialEq)]
pub enum Effet {
    /// A function, once, when the fingers leave.
    Fonction(u64),
    /// A function at each phase.
    Phases {
        debut: Option<u64>,
        suite: Option<u64>,
        fin: Option<u64>,
    },
    Espace,
    Deplacer,
    Redimensionner,
    Special(String),
    Fermer,
    Flotter(Bascule),
    Couvrir(Plein),
    Loupe(Loupe),
    Bande,
    /// Steps back from the plane, or comes closer, as the fingers spread.
    Recul,
}

/// A `hl.gesture`.
#[derive(Debug, Clone, PartialEq)]
pub struct Geste {
    pub doigts: u32,
    pub direction: Direction,
    pub modificateurs: Modificateurs,
    pub echelle: f64,
    pub effet: Effet,
}

impl Geste {
    /// The gesture of this table; no effect, it takes away the ones laid
    /// down for the same fingers.
    pub fn parse(table: &Valeur) -> Lu<(Self, bool)> {
        let texte = |champ: &str| table.field(champ).and_then(Valeur::as_text);
        let Some(direction) = texte("direction").and_then(Direction::parse) else {
            return fault("direction : elle n'est pas comprise");
        };
        let doigts = number(table.field("fingers")).unwrap_or_default() as u32;
        let mode = texte("mode").unwrap_or_default().to_lowercase();
        let mut retirer = false;
        let effet = match table.field("action") {
            Some(Valeur::Fonction(numero)) => Effet::Fonction(*numero),
            Some(phases @ Valeur::Table(_)) => {
                let fonction = |nom: &str| match phases.field(nom) {
                    Some(Valeur::Fonction(numero)) => Some(*numero),
                    _ => None,
                };
                Effet::Phases {
                    debut: fonction("start"),
                    suite: fonction("update"),
                    fin: fonction("finish").or_else(|| fonction("end")),
                }
            }
            action => match action.and_then(Valeur::as_text).unwrap_or_default() {
                "workspace" => Effet::Espace,
                "move" => Effet::Deplacer,
                "resize" => Effet::Redimensionner,
                "special" => {
                    let nom = texte("workspace_name").filter(|nom| !nom.is_empty());
                    Effet::Special(nom.unwrap_or("special").to_owned())
                }
                "close" => Effet::Fermer,
                "float" => Effet::Flotter(match mode.as_str() {
                    mode if mode.starts_with("float") => Bascule::Mettre,
                    mode if mode.starts_with("tile") => Bascule::Oter,
                    _ => Bascule::Inverser,
                }),
                "fullscreen" if mode.starts_with("maximize") => Effet::Couvrir(Plein::Maximise),
                "fullscreen" => Effet::Couvrir(Plein::Entier),
                "cursorZoom" | "cursor_zoom" => {
                    let niveau = number(table.field("zoom_level")).unwrap_or(1.0);
                    Effet::Loupe(match mode.as_str() {
                        "mult" => Loupe::Fois(niveau),
                        "live" => Loupe::Suit,
                        _ => Loupe::Bascule(niveau),
                    })
                }
                "scroll_move" => Effet::Bande,
                "unset" => {
                    retirer = true;
                    Effet::Fermer
                }
                autre => return fault(format!("action : « {autre} » n'est pas comprise")),
            },
        };
        let geste = Self {
            doigts,
            direction,
            modificateurs: Modificateurs::from_text(texte("mods").unwrap_or_default()),
            echelle: number(table.field("scale")).unwrap_or(1.0),
            effet,
        };
        Ok((geste, retirer))
    }

    /// What these fingers do on the plane without an edge, when the
    /// configuration says nothing of them.
    fn of_plane(doigte: &Doigte) -> Self {
        let (direction, effet) = match doigte.pincement {
            true => (Direction::Pincement, Effet::Recul),
            false => (Direction::Balayage, Effet::Espace),
        };
        Self {
            doigts: doigte.doigts,
            direction,
            modificateurs: Modificateurs::default(),
            echelle: 1.0,
            effet,
        }
    }

    /// Laid down for the same fingers.
    pub fn is_twin(&self, autre: &Self) -> bool {
        (self.doigts, self.direction, self.modificateurs)
            == (autre.doigts, autre.direction, autre.modificateurs)
    }
}

/// The fingers at work.
#[derive(Debug)]
pub struct Doigte {
    pincement: bool,
    doigts: u32,
    total: (f64, f64),
    /// They are for the plane without an edge, unless the configuration
    /// answers them. The client under the pointer hears nothing of them.
    plan: bool,
    /// None, no direction yet; the inner one, nothing answers.
    joue: Option<Option<Joue>>,
}

/// A gesture being played.
#[derive(Debug)]
struct Joue {
    geste: Geste,
    direction: Direction,
    /// How far the fingers went the way of the gesture.
    course: f64,
    /// The course drawn, for a tile carried away.
    chemin: (f64, f64),
    derniere_echelle: f64,
    fenetre: Option<Fenetre>,
    prise: Prise,
}

/// What it holds from its start to its end.
#[derive(Debug)]
enum Prise {
    Rien,
    /// The action done at the start is undone by this one, below this course
    /// of the fingers.
    Reversible(Action, f64),
    /// Done at the end only, beyond this course.
    AuBout(Action, f64),
    Coin(Coin),
    Vue(Balade),
    Plan(Traine),
    Recul(Pincee),
    Zoom(f64),
}

/// The view led from a screen to its neighbor.
#[derive(Debug)]
struct Balade {
    depuis: Numero,
    delta: f64,
    sens: f64,
    vitesse: f64,
    points: f64,
}

fn vector((x, y): (f64, f64)) -> Valeur {
    Valeur::Table(vec![
        ("x".into(), Valeur::Nombre(x)),
        ("y".into(), Valeur::Nombre(y)),
    ])
}

impl Kinesis {
    /// The fingers of a touchpad play together: the gesture of the
    /// configuration, and the client under the pointer, both hear it, the way
    /// Hyprland does.
    pub fn finger_gesture(&mut self, mouvement: Mouvement) {
        self.note_activity();
        let plan = match mouvement {
            Mouvement::Debut { pincement, doigts } => self.fingers_lead_plane(pincement, doigts),
            _ => self.doigte.as_ref().is_some_and(|doigte| doigte.plan),
        };
        if !plan {
            self.tell_gesture_to_client(mouvement);
        }
        if self.verrouille {
            self.doigte = None;
            return;
        }
        match mouvement {
            Mouvement::Debut { pincement, doigts } => {
                self.doigte = Some(Doigte {
                    pincement,
                    doigts,
                    total: (0.0, 0.0),
                    plan,
                    joue: None,
                });
            }
            Mouvement::Suite {
                delta,
                echelle,
                rotation,
            } => {
                let Some(mut doigte) = self.doigte.take() else {
                    return;
                };
                self.advance_gesture(&mut doigte, delta, echelle, rotation);
                self.doigte = Some(doigte);
            }
            Mouvement::Fin { annule } => {
                let doigte = self.doigte.take();
                let pincement = doigte.as_ref().is_some_and(|doigte| doigte.pincement);
                if let Some(Some(joue)) = doigte.and_then(|doigte| doigte.joue) {
                    self.end_gesture(joue, pincement, annule);
                }
            }
        }
    }

    fn tell_gesture_to_client(&mut self, mouvement: Mouvement) {
        let Some(pointeur) = self.siege.get_pointer() else {
            return;
        };
        let (serial, time) = (SERIAL_COUNTER.next_serial(), InputTime::now());
        let en_cours = self.doigte.as_ref().map(|doigte| doigte.pincement);
        match mouvement {
            Mouvement::Debut { pincement, doigts } => {
                let fingers = doigts;
                if pincement {
                    let debut = GesturePinchBeginEvent {
                        serial,
                        time,
                        fingers,
                    };
                    pointeur.gesture_pinch_begin(self, &debut);
                } else {
                    let debut = GestureSwipeBeginEvent {
                        serial,
                        time,
                        fingers,
                    };
                    pointeur.gesture_swipe_begin(self, &debut);
                }
            }
            Mouvement::Suite {
                delta,
                echelle,
                rotation,
            } => match en_cours {
                Some(true) => {
                    let suite = GesturePinchUpdateEvent {
                        time,
                        delta: delta.into(),
                        scale: echelle,
                        rotation,
                    };
                    pointeur.gesture_pinch_update(self, &suite);
                }
                Some(false) => {
                    let suite = GestureSwipeUpdateEvent {
                        time,
                        delta: delta.into(),
                    };
                    pointeur.gesture_swipe_update(self, &suite);
                }
                None => {}
            },
            Mouvement::Fin { annule } => {
                let cancelled = annule;
                match en_cours {
                    Some(true) => {
                        let fin = GesturePinchEndEvent {
                            serial,
                            time,
                            cancelled,
                        };
                        pointeur.gesture_pinch_end(self, &fin);
                    }
                    Some(false) => {
                        let fin = GestureSwipeEndEvent {
                            serial,
                            time,
                            cancelled,
                        };
                        pointeur.gesture_swipe_end(self, &fin);
                    }
                    None => {}
                }
            }
        }
    }

    fn advance_gesture(
        &mut self,
        doigte: &mut Doigte,
        delta: (f64, f64),
        echelle: f64,
        rotation: f64,
    ) {
        doigte.total.0 += delta.0;
        doigte.total.1 += delta.1;
        if doigte.joue.is_none() {
            let (x, y) = doigte.total;
            let direction = if doigte.pincement {
                if (echelle - 1.0).abs() < SANS_ECHELLE {
                    return;
                }
                if echelle < 1.0 {
                    Direction::Reduire
                } else {
                    Direction::Agrandir
                }
            } else {
                if x.abs() < SANS_DIRECTION && y.abs() < SANS_DIRECTION {
                    return;
                }
                match x.abs() > y.abs() {
                    true if x < 0.0 => Direction::Gauche,
                    true => Direction::Droite,
                    false if y < 0.0 => Direction::Haut,
                    false => Direction::Bas,
                }
            };
            let modificateurs = self.read_modifiers();
            let geste = self.configuration.gestes.iter().find(|geste| {
                geste.doigts == doigte.doigts
                    && geste.modificateurs == modificateurs
                    && geste.direction.welcomes(direction)
            });
            let du_plan = || doigte.plan.then(|| Geste::of_plane(doigte));
            let geste = geste.cloned().or_else(du_plan);
            doigte.joue = Some(geste.map(|geste| self.begin_gesture(geste, direction)));
            if let Some(Some(joue)) = &doigte.joue
                && let Effet::Phases {
                    debut: Some(fonction),
                    ..
                } = joue.geste.effet
            {
                let suite = (delta, echelle, rotation);
                let dit = gesture_event("start", doigte, direction, suite);
                self.replay_function(fonction, &[dit]);
            }
        }
        let doigts = Doigte {
            joue: None,
            ..*doigte
        };
        let Some(Some(joue)) = &mut doigte.joue else {
            return;
        };
        let pas = joue.distance(delta, echelle);
        joue.course += pas;
        joue.chemin.0 += delta.0;
        joue.chemin.1 += delta.1;
        let active = joue.fenetre.filter(|f| self.monde.active() == Some(*f));
        match &mut joue.prise {
            Prise::Vue(balade) => {
                let pas = match self.configuration.reglages.gestes.inverser {
                    true => -pas,
                    false => pas,
                };
                self.walk_view(balade, pas);
            }
            Prise::Plan(traine) => {
                let fois = joue.geste.echelle;
                self.lead_plane(traine, (delta.0 * fois, delta.1 * fois));
            }
            Prise::Recul(pincee) => self.pinch_plane(pincee, echelle),
            Prise::Zoom(depart) if doigts.pincement => {
                let voulu = (*depart * echelle).clamp(1.0, 100.0);
                self.zoom.facteur = if voulu < 1.05 { 1.0 } else { voulu };
                self.redraw();
            }
            Prise::Coin(coin) if active.is_some() => {
                self.monde.resize(delta, Some(*coin));
                self.arrange();
            }
            _ => match joue.geste.effet {
                Effet::Deplacer if active.is_some() && self.active_floats() => {
                    self.monde.push(delta);
                    self.arrange();
                }
                Effet::Bande => {
                    let (x, y) = delta;
                    let pas = match joue.direction.axis() {
                        Direction::Horizontal => x,
                        Direction::Vertical => y,
                        _ => return,
                    } * joue.geste.echelle;
                    if pas != 0.0 {
                        self.perform(&Action::Ranger(format!("move {pas}")));
                    }
                }
                Effet::Phases {
                    suite: Some(fonction),
                    ..
                } => {
                    let suite = (delta, echelle, rotation);
                    let dit = gesture_event("update", &doigts, joue.direction, suite);
                    self.replay_function(fonction, &[dit]);
                }
                _ => {}
            },
        }
    }

    fn active_floats(&self) -> bool {
        let place = self.active_window().and_then(|suivie| suivie.place);
        place.is_some_and(|place| place.etat == Etat::Flottante)
    }

    /// The fingers took a direction, and this gesture answers.
    fn begin_gesture(&mut self, geste: Geste, direction: Direction) -> Joue {
        let fenetre = self.monde.active();
        let place = self.active_window().and_then(|suivie| suivie.place);
        let etat = place.map(|place| place.etat);
        let sur = |action: Action| {
            let cible = Cible::Numero(fenetre.map_or(0, |fenetre| fenetre.0));
            Action::Sur(cible, Box::new(action))
        };
        let prise = match &geste.effet {
            Effet::Espace => match self.take_plane() {
                Some(traine) => Prise::Plan(traine),
                None => self.start_walk().map_or(Prise::Rien, Prise::Vue),
            },
            Effet::Recul => self.start_pinch().map_or(Prise::Rien, Prise::Recul),
            Effet::Special(nom) => {
                let ouvrir = Action::Special(nom.clone());
                let ici = self.monde.active_screen();
                if self.monde.shown_special(ici) == Some(nom.as_str()) {
                    Prise::AuBout(ouvrir, 45.0)
                } else {
                    self.perform(&ouvrir);
                    Prise::Reversible(ouvrir, 45.0)
                }
            }
            Effet::Fermer => Prise::AuBout(
                Action::Fermer(Cible::Numero(fenetre.map_or(0, |fenetre| fenetre.0))),
                40.0,
            ),
            Effet::Flotter(bascule) => match etat {
                Some(etat) if bascule.should_change(etat == Etat::Flottante) => {
                    let action = sur(Action::Flotter(Bascule::Inverser));
                    self.perform(&action);
                    Prise::Reversible(action, 50.0)
                }
                _ => Prise::Rien,
            },
            Effet::Couvrir(voulu) => match etat {
                Some(etat) => {
                    let (plein, bascule, retour) = match etat {
                        Etat::Pleine(plein) => (plein, Bascule::Oter, Bascule::Mettre),
                        _ => (*voulu, Bascule::Mettre, Bascule::Oter),
                    };
                    self.perform(&sur(Action::Couvrir(plein, bascule)));
                    Prise::Reversible(sur(Action::Couvrir(plein, retour)), 50.0)
                }
                None => Prise::Rien,
            },
            Effet::Redimensionner => {
                let point = self.mouse_or_center() + self.mouse_view();
                place.map_or(Prise::Rien, |place| {
                    self.impose_size();
                    Prise::Coin(crate::entrees::nearest_corner(place.boite, point))
                })
            }
            Effet::Loupe(loupe) => {
                let facteur = self.zoom.facteur;
                match *loupe {
                    Loupe::Bascule(niveau) => {
                        let niveau = niveau.clamp(1.0, 100.0);
                        let repos = self.configuration.reglages.zoom.facteur;
                        self.set_zoom(if facteur == niveau {
                            repos.clamp(1.0, 100.0)
                        } else {
                            niveau
                        });
                        Prise::Rien
                    }
                    Loupe::Fois(fois) => {
                        self.set_zoom((facteur * fois).clamp(1.0, 100.0));
                        Prise::Rien
                    }
                    Loupe::Suit => Prise::Zoom(facteur.clamp(1.0, 100.0)),
                }
            }
            _ => Prise::Rien,
        };
        Joue {
            geste,
            direction,
            course: 0.0,
            chemin: (0.0, 0.0),
            derniere_echelle: 1.0,
            fenetre,
            prise,
        }
    }

    /// The fingers left, or another one came.
    fn end_gesture(&mut self, joue: Joue, pincement: bool, annule: bool) {
        match joue.prise {
            Prise::Vue(balade) => self.end_walk(&balade),
            Prise::Plan(traine) => self.let_plane_go(&traine, annule),
            Prise::Recul(pincee) => self.end_pinch(&pincee),
            Prise::Reversible(retour, seuil) if joue.course < seuil => {
                self.perform(&retour);
            }
            Prise::AuBout(action, seuil) if joue.course >= seuil => {
                self.perform(&action);
            }
            _ => {}
        }
        match joue.geste.effet {
            // Once, like a shortcut.
            Effet::Fonction(fonction) => self.replay_function(fonction, &[]),
            Effet::Phases {
                fin: Some(fonction),
                ..
            } => {
                let sorte = if pincement { "pinch" } else { "swipe" };
                let dit = Valeur::Table(vec![
                    ("phase".into(), "end".into()),
                    ("direction".into(), joue.geste.direction.name().into()),
                    ("type".into(), sorte.into()),
                    ("time_ms".into(), now_in_ms().into()),
                    ("cancelled".into(), annule.into()),
                ]);
                self.replay_function(fonction, &[dit]);
            }
            Effet::Bande if self.configuration.reglages.gestes.caler_la_bande => {
                self.perform(&Action::Ranger("fit active".into()));
            }
            // A tile leaves for its neighbor's place.
            Effet::Deplacer
                if joue.fenetre.is_some()
                    && self.monde.active() == joue.fenetre
                    && !self.active_floats() =>
            {
                let (x, y) = joue.chemin;
                if x.hypot(y) >= 0.1 {
                    self.perform(&Action::Deplacer(match x.abs() > y.abs() {
                        true if x > 0.0 => Sens::Droite,
                        true => Sens::Gauche,
                        false if y > 0.0 => Sens::Bas,
                        false => Sens::Haut,
                    }));
                }
            }
            _ => {}
        }
    }

    /// The screens on both sides: the one before, and the one after, which
    /// may not exist yet.
    fn walk_ends(&self, depuis: Numero) -> [Option<Numero>; 2] {
        if self.monde.universe_of(depuis).is_some() {
            return [Sens::Gauche, Sens::Droite].map(|sens| self.monde.beside(sens));
        }
        let gestes = &self.configuration.reglages.gestes;
        let voisin = |ecart: i32| {
            let lieu = if gestes.tous_les_numeros {
                Lieu::Relatif(ecart)
            } else {
                Lieu::Occupe(ecart)
            };
            self.find_screen(&lieu)
        };
        let avant = voisin(-1).filter(|numero| *numero < depuis);
        let suivant = voisin(1).filter(|numero| *numero > depuis);
        // A new one opens at the end, but not after an empty one.
        let neuf = || {
            let plein = self.monde.screen(depuis).is_some_and(|e| !e.is_empty());
            let creer = gestes.creer && plein;
            creer.then(|| self.find_screen(&Lieu::Relatif(1))).flatten()
        };
        [avant, suivant.or_else(neuf)]
    }

    fn start_walk(&self) -> Option<Balade> {
        let depuis = self.monde.active_screen();
        let bouts = self.walk_ends(depuis);
        bouts.iter().any(Option::is_some).then_some(Balade {
            depuis,
            delta: 0.0,
            sens: 0.0,
            vitesse: 0.0,
            points: 0.0,
        })
    }

    /// The view follows the fingers, on the way to the neighbor screen.
    fn walk_view(&mut self, balade: &mut Balade, pas: f64) {
        // Something else changed the screen meanwhile.
        if self.monde.active_screen() != balade.depuis {
            return;
        }
        let gestes = self.configuration.reglages.gestes.clone();
        let distance = f64::from(gestes.distance.max(1));
        balade.vitesse = (balade.vitesse * balade.points + pas.abs()) / (balade.points + 1.0);
        balade.points += 1.0;
        balade.delta = (balade.delta + pas).clamp(-distance, distance);
        if gestes.garder_le_sens {
            if balade.sens != 0.0 && balade.sens != balade.delta.signum() {
                balade.delta = 0.0;
            } else if balade.sens == 0.0 && balade.delta.abs() > f64::from(gestes.seuil_du_sens) {
                balade.sens = balade.delta.signum();
            }
        }
        let [avant, apres] = self.walk_ends(balade.depuis);
        let but = if balade.delta < 0.0 { avant } else { apres };
        let Some(but) = but else {
            balade.delta = 0.0;
            self.arrange();
            return;
        };
        let sens = if balade.delta < 0.0 {
            Sens::Gauche
        } else {
            Sens::Droite
        };
        self.monde.approach(but, Some(sens));
        let rang = self.focused_output();
        let taille = self.sorties[rang].vue().to_f64();
        let plan = self.monde.plan();
        let cadre = |numero: Numero| {
            let case = self.monde.cell_for(numero);
            plan.frame_of(case, (taille.w, taille.h))
        };
        let (depart, arrivee) = (cadre(balade.depuis), cadre(but));
        let part = balade.delta.abs() / distance;
        let [x, y] = &mut self.sorties[rang].camera;
        x.poser(depart.x + (arrivee.x - depart.x) * part, 0.0);
        y.poser(depart.y + (arrivee.y - depart.y) * part, 0.0);
        self.redraw();
        if gestes.sans_fin && balade.delta.abs() >= distance {
            self.perform(&Action::Aller(Lieu::Numero(but)));
            *balade = Balade {
                depuis: self.monde.active_screen(),
                delta: 0.0,
                sens: 0.0,
                vitesse: 0.0,
                points: 0.0,
            };
        }
    }

    /// Far enough or fast enough, the view goes to the neighbor; otherwise
    /// it comes back.
    fn end_walk(&mut self, balade: &Balade) {
        let gestes = &self.configuration.reglages.gestes;
        let loin = balade.delta.abs() >= f64::from(gestes.distance) * gestes.part_pour_changer;
        let vite = gestes.vitesse_pour_changer != 0
            && balade.vitesse >= f64::from(gestes.vitesse_pour_changer);
        let [avant, apres] = self.walk_ends(balade.depuis);
        let but = if balade.delta < 0.0 { avant } else { apres };
        self.derniere_image = None;
        match but {
            Some(but)
                if (loin || vite)
                    && balade.delta.abs() >= 2.0
                    && self.monde.active_screen() == balade.depuis =>
            {
                self.perform(&Action::Aller(Lieu::Numero(but)));
            }
            _ => self.arrange(),
        }
    }
}

impl Joue {
    /// How far this step goes the way of the gesture. A pinch counts in the
    /// same unit, as Hyprland weighs it.
    fn distance(&mut self, (x, y): (f64, f64), echelle: f64) -> f64 {
        // The view reads the direction the configuration wrote.
        let direction = match self.geste.effet {
            Effet::Espace => self.geste.direction,
            _ => self.direction,
        };
        let pas = match direction {
            Direction::Gauche => -x,
            Direction::Droite | Direction::Horizontal => x,
            Direction::Haut => -y,
            Direction::Bas | Direction::Vertical => y,
            Direction::Balayage => x.hypot(y),
            Direction::Pincement | Direction::Agrandir | Direction::Reduire => {
                let pas = echelle - std::mem::replace(&mut self.derniere_echelle, echelle);
                if direction == Direction::Agrandir {
                    pas * 400.0
                } else {
                    -pas * 1.6 * 400.0
                }
            }
        };
        pas * self.geste.echelle
    }
}

fn now_in_ms() -> i64 {
    let depuis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let millis = depuis.map_or(0, |depuis| depuis.as_millis());
    // The clock of the input events holds on 32 bits.
    i64::from(millis as u32)
}

/// What a function of the configuration receives.
fn gesture_event(
    phase: &str,
    doigte: &Doigte,
    direction: Direction,
    (delta, echelle, rotation): ((f64, f64), f64, f64),
) -> Valeur {
    let sorte = if doigte.pincement { "pinch" } else { "swipe" };
    let mut dit = vec![
        ("phase".into(), phase.into()),
        ("direction".into(), direction.name().into()),
        ("type".into(), sorte.into()),
        ("time_ms".into(), now_in_ms().into()),
        ("fingers".into(), i64::from(doigte.doigts).into()),
        ("delta".into(), vector(delta)),
    ];
    if doigte.pincement {
        dit.push(("scale".into(), Valeur::Nombre(echelle)));
        dit.push(("rotation".into(), Valeur::Nombre(rotation)));
    }
    Valeur::Table(dit)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGEUR: f64 = 1000.0;

    /// Where a finger lands, and how far it goes.
    type Trajet = ((f64, f64), (f64, f64));

    /// Fingers that go from their places by so much, in ten steps, then
    /// leave the pad one after the other.
    fn play(main: &mut Main, doigts: &[Trajet]) -> (Vec<Mouvement>, Vec<Voie>) {
        let mut dits = Vec::new();
        let mut voies = Vec::new();
        let mut suivre = |main: &mut Main, points: &Points| {
            let (suite, voie) = main.follow(points, LARGEUR);
            dits.extend(suite);
            voies.push(voie);
        };
        let mut points = Points::new();
        // They never land all at once.
        for (rang, (depart, _)) in doigts.iter().enumerate() {
            points.insert(rang, *depart);
            suivre(main, &points);
        }
        for pas in 1..=10 {
            let part = f64::from(pas) / 10.0;
            for (rang, ((x, y), (dx, dy))) in doigts.iter().enumerate() {
                points.insert(rang, (x + dx * part, y + dy * part));
            }
            suivre(main, &points);
        }
        for rang in 0..doigts.len() {
            points.remove(&rang);
            suivre(main, &points);
        }
        (dits, voies)
    }

    /// The sum of the steps, the last scale, and the ends.
    fn sum(dits: &[Mouvement]) -> ((f64, f64), f64) {
        dits.iter()
            .fold(((0.0, 0.0), 1.0), |((x, y), avant), dit| match dit {
                Mouvement::Suite { delta, echelle, .. } => ((x + delta.0, y + delta.1), *echelle),
                _ => ((x, y), avant),
            })
    }

    #[test]
    fn three_fingers_swipe() {
        let monte = |x| ((x, 500.0), (0.0, -200.0));
        let mut main = Main::default();
        let (dits, _) = play(&mut main, &[monte(300.0), monte(400.0), monte(500.0)]);
        assert_eq!(
            dits[0],
            Mouvement::Debut {
                pincement: false,
                doigts: 3
            }
        );
        assert_eq!(dits.last(), Some(&Mouvement::Fin { annule: false }));
        let ((x, y), _) = sum(&dits);
        assert!(x.abs() < 1e-6 && (y + 200.0).abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn four_fingers_pinch() {
        let coins = [
            ((400.0, 400.0), (-100.0, -100.0)),
            ((600.0, 400.0), (100.0, -100.0)),
            ((400.0, 600.0), (-100.0, 100.0)),
            ((600.0, 600.0), (100.0, 100.0)),
        ];
        let mut main = Main::default();
        let (dits, _) = play(&mut main, &coins);
        assert_eq!(
            dits[0],
            Mouvement::Debut {
                pincement: true,
                doigts: 4
            }
        );
        let ((x, y), echelle) = sum(&dits);
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6);
        assert!((echelle - 2.0).abs() < 1e-6, "{echelle}");
        assert_eq!(dits.last(), Some(&Mouvement::Fin { annule: false }));
    }

    /// Two fingers keep scrolling as before; what they moved before they were
    /// understood is not lost, since it is only held back.
    #[test]
    fn two_fingers_scroll_or_pinch() {
        let descend = |x| ((x, 300.0), (0.0, 200.0));
        let mut main = Main::default();
        let (dits, voies) = play(&mut main, &[descend(400.0), descend(500.0)]);
        assert_eq!(dits, []);
        assert_eq!(voies[1], Voie::Retenue);
        assert_eq!(voies[4], Voie::Libre);
        let mut main = Main::default();
        let ecarte = [
            ((450.0, 500.0), (-150.0, 0.0)),
            ((550.0, 500.0), (150.0, 0.0)),
        ];
        let (dits, _) = play(&mut main, &ecarte);
        assert!((sum(&dits).1 - 4.0).abs() < 1e-6, "{dits:?}");
    }

    /// The fingers left on the pad after a gesture do not move the cursor,
    /// and one that comes late makes another gesture.
    #[test]
    fn the_count_of_the_fingers_ends_a_gesture() {
        let mut main = Main::default();
        let mut points: Points = (0..3).map(|i| (i, (i as f64 * 100.0, 0.0))).collect();
        main.follow(&points, LARGEUR);
        for point in points.values_mut() {
            point.0 += 50.0;
        }
        assert_eq!(main.follow(&points, LARGEUR).1, Voie::Prise);
        points.insert(3, (400.0, 0.0));
        let (dits, _) = main.follow(&points, LARGEUR);
        assert_eq!(dits, [Mouvement::Fin { annule: true }]);
        for point in points.values_mut() {
            point.0 += 50.0;
        }
        let (dits, _) = main.follow(&points, LARGEUR);
        assert!(matches!(dits[0], Mouvement::Debut { doigts: 4, .. }));
        points.retain(|rang, _| *rang == 0);
        let (dits, voie) = main.follow(&points, LARGEUR);
        assert_eq!(dits, [Mouvement::Fin { annule: false }]);
        assert_eq!(voie, Voie::Prise);
        points.insert(0, (900.0, 0.0));
        assert_eq!(main.follow(&points, LARGEUR), (vec![], Voie::Prise));
        points.clear();
        main.follow(&points, LARGEUR);
        points.insert(0, (10.0, 10.0));
        assert_eq!(main.follow(&points, LARGEUR).1, Voie::Libre);
    }

    #[test]
    fn the_fingers_turn() {
        let avant = Points::from([(0, (-10.0, 0.0)), (1, (10.0, 0.0))]);
        let apres = Points::from([(0, (0.0, -10.0)), (1, (0.0, 10.0))]);
        assert!((turn(&avant, &apres) - 90.0).abs() < 1e-6);
    }
}
