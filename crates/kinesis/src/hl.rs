//! What the `hl.*` calls ask, translated without doing anything.
//!
//! The same translation serves the compositor and `kinesis check`: what the
//! one applies and what the other announces cannot differ.

use kinesis_config::procedures::APPEL;
use kinesis_config::{Appel, Valeur};
use kinesis_core::{Ancre, Plein, Sens};
use serde_json::{Value as Json, json};

use crate::favoris::Geste;
use crate::regles::{self, Attentes, Cm, Effet};

/// Why a call is not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    /// The configuration is wrong.
    Faute(String),
    /// Kinesis cannot do it yet; this ticket will bring it.
    PlusTard(&'static str),
}

pub type Lu<T> = Result<T, Refus>;

/// The layout one wants for a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choix {
    Un(kinesis_core::tuiles::Rangement),
    /// The next one, or the previous one, going around.
    Suivant(bool),
    /// What the configuration says again.
    Defaut,
}

/// A gesture of the compositor.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Rien,
    /// Lights this monitor or puts it out; all of them without one.
    Allumer(Bascule, Option<Moniteur>),
    /// A function of the configuration.
    Fonction(u64),
    /// A procedure of the database, by its whole name (QUO-31).
    Procedure(String, Vec<Valeur>),
    Naviguer(Sens),
    Aller(Lieu),
    /// Keeps, recalls or forgets the favorite of this name (DRI-4).
    Favori(Geste, String),
    Activer(Cible),
    Deplacer(Sens),
    Echanger(Sens),
    /// With the next or the previous one, in opening order.
    EchangerLaSuivante(bool),
    EchangerAvec(Cible),
    /// Activates the next or the previous one; `rangees` chooses which.
    Cycler {
        avant: bool,
        rangees: Option<bool>,
    },
    Envoyer {
        cible: Cible,
        lieu: Lieu,
        suivre: bool,
    },
    /// Gives the focus to this monitor, and to the screen it shows.
    AllerMoniteur(Moniteur),
    /// Takes a screen, the active one unless named, to this monitor.
    DeplacerEcran {
        lieu: Option<Lieu>,
        moniteur: Moniteur,
    },
    /// Exchanges the screens two monitors show.
    EchangerMoniteurs(Moniteur, Moniteur),
    /// Sends it to the screen the monitor named shows, Hyprland's `monitor`
    /// field of `window.move` (AFF-2). The focus follows it, unless `follow`
    /// says no.
    EnvoyerMoniteur {
        cible: Cible,
        moniteur: Moniteur,
        suivre: bool,
    },
    /// Moves a floating one, by so much or up to there.
    Placer {
        x: f64,
        y: f64,
        relatif: bool,
    },
    Redimensionner {
        x: f64,
        y: f64,
        relatif: bool,
    },
    /// As long as the button is held: move the window, drag its corner, or
    /// glide the view.
    Prendre(Prise),
    /// Does this gesture, which only holds for the active one, on another
    /// window.
    Sur(Cible, Box<Action>),
    /// Goes back to the active window of before.
    Revenir,
    /// To the window that asks to be seen, else to the previous one.
    AllerUrgente,
    /// Gives this name to a screen, or this number.
    Nommer(Lieu, String),
    Renumeroter(Lieu, u32),
    Fermer(Cible),
    /// Closes it and leaves its image, or starts its program again (DRI-5).
    Endormir(Cible),
    Reveiller(Cible),
    /// Stops its program with this signal.
    Signaler(Cible, i32),
    /// Puts or removes a tag; none, removes them all.
    Etiqueter(Cible, Option<String>),
    /// Gives a window a rule effect; none, takes it away.
    Regler(Cible, String, Option<Effet>),
    Pseudo(Bascule),
    /// What is shown, and what is told to the client.
    EtatPlein(u8, u8, Bascule),
    Lever,
    Flotter(Bascule),
    Couvrir(Plein, Bascule),
    Epingler(Bascule),
    /// Pins to the view or to the plan; nothing, gives back to its screen
    /// (DRI-7).
    Ancrer(Option<Ancre>),
    Centrer,
    /// A message to the tiling.
    Ranger(String),
    /// Changes the layout of the screens, like `general.layout` does.
    RangerEcran(crate::reglages::Rangement),
    /// Changes the layout of this screen alone; none, the active one
    /// (DISP-2).
    RangerCetEcran(Option<Lieu>, Choix),
    /// Opens a group around the designated one, or closes its own.
    Grouper,
    /// Shows the next or the previous tab of its group.
    OngletGroupe(bool),
    /// Shows the tab at this rank, counted from 1; none, the last one.
    RangGroupe(usize),
    /// Swaps the visible tab with the next or the previous one.
    OrdreGroupe(bool),
    /// Locks its group, or all of them: none takes a window in.
    VerrouillerGroupe {
        tous: bool,
        voulu: Bascule,
    },
    /// Denies its group: no window moves into it.
    RefuserGroupe,
    /// Moves it into the group on this side; asked, creates one there.
    DansGroupe {
        sens: Sens,
        creer: bool,
    },
    /// Takes it out of its group, on this side if one is given.
    HorsGroupe(Option<Sens>),
    /// Shows or hides this named special workspace of the active screen.
    Special(String),
    /// A command line, for `sh`, and what applies to its windows.
    Lancer(String, Vec<(String, Effet)>),
    /// The sub-mode of shortcuts; empty, we leave it.
    SousMode(String),
    /// A custom event, told on the event socket (`custom>>…`). The portals
    /// read it there: the GlobalShortcuts one of hyprdesk poses binds with
    /// `hl.dsp.event` and turns the lines into its `Activated` signals
    /// (ENT-3).
    Evenement(String),
    /// Gives the inputs back: ends every activation of the capture of the
    /// inputs (ENT-3, Hyprland's `release_input_capture`).
    RelacherCaptures,
    /// One step of the screen magnifier of the accessibility, up (`true`) or
    /// down (A11Y-1): an extension of ours — Hyprland drives its zoom by
    /// `cursor.zoom_factor` and a pinch gesture, not by a dispatcher.
    Zoom(bool),
    /// One step of the semantic zoom of the plane, or this level (ZOO-1).
    Reculer(crate::recul::Pas),
    /// All the screens at once, or back to the active one (ZOO-2).
    Atlas,
    /// Opens or closes the map of the plane (DISP-11).
    Carte(Bascule),
    /// To the screen beside, empty or not, with the active window or alone.
    AllerACote {
        sens: Sens,
        emporter: bool,
    },
    /// This place of the plane without an edge is where one looks from now
    /// on, or goes back where a grid would have it.
    Reperer {
        lieu: Lieu,
        voulu: Bascule,
    },
    /// What one asks of an island of the free plan (DISP-10).
    Ilot(crate::ilots::Ordre),
    /// The mouse goes free of the program that holds it (QUO-11).
    LibererSouris,
    Recharger,
    Quitter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prise {
    Fenetre,
    Coin,
    Vue,
    /// The whole island of the window.
    Ilot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bascule {
    Inverser,
    Mettre,
    Oter,
}

impl Bascule {
    /// Must what is so change?
    pub fn should_change(self, est: bool) -> bool {
        match self {
            Self::Inverser => true,
            Self::Mettre => !est,
            Self::Oter => est,
        }
    }
}

/// A designated window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cible {
    Active,
    Numero(u64),
    /// The first one that answers this: `class:kitty`, `floating`…
    Choisie(String),
}

/// A designated virtual screen, like a workspace of Hyprland.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lieu {
    Numero(u32),
    /// So many numbers further, whether it exists or not.
    Relatif(i32),
    /// So many screens further, among those that have a window.
    Occupe(i32),
    /// The one of this rank on the monitor that has the focus, from 1:
    /// Hyprland's `r~3`.
    Local(u32),
    /// The one of this rank on that monitor: `DP-4~3`, ours.
    Sur(String, u32),
    Precedent,
    /// The first one without a window.
    Vide,
    Nomme(String),
    /// The special workspace of this name: `magic` for `special:magic`.
    Special(String),
}

pub fn fault<T>(message: impl Into<String>) -> Lu<T> {
    Err(Refus::Faute(message.into()))
}

pub fn number(valeur: Option<&Valeur>) -> Option<f64> {
    match valeur? {
        #[allow(clippy::cast_precision_loss)]
        Valeur::Entier(entier) => Some(*entier as f64),
        Valeur::Nombre(nombre) => Some(*nombre),
        Valeur::Texte(texte) => texte.trim().parse().ok(),
        _ => None,
    }
    .filter(|nombre| nombre.is_finite())
}

fn is_true(table: &Valeur, nom: &str) -> Option<bool> {
    match table.field(nom)? {
        Valeur::Logique(logique) => Some(*logique),
        _ => None,
    }
}

/// A direction from a field that may hold the direction or be true: the
/// `out_of_group = true` form.
fn direction_value(valeur: &Valeur) -> Option<Sens> {
    match valeur {
        Valeur::Logique(true) => None,
        _ => valeur.as_text().and_then(|texte| match texte {
            "left" | "l" => Some(Sens::Gauche),
            "right" | "r" => Some(Sens::Droite),
            "up" | "u" | "t" => Some(Sens::Haut),
            "down" | "d" | "b" => Some(Sens::Bas),
            _ => None,
        }),
    }
}

fn direction(table: &Valeur) -> Lu<Option<Sens>> {
    let Some(valeur) = table.field("direction") else {
        return Ok(None);
    };
    Ok(Some(match valeur.as_text() {
        Some("left" | "l") => Sens::Gauche,
        Some("right" | "r") => Sens::Droite,
        Some("up" | "u" | "t") => Sens::Haut,
        Some("down" | "d" | "b") => Sens::Bas,
        _ => return fault("direction : left, right, up ou down est attendu"),
    }))
}

fn toggle(table: &Valeur) -> Bascule {
    match table.field("action").and_then(Valeur::as_text) {
        Some("set" | "enable" | "on") => Bascule::Mettre,
        Some("unset" | "disable" | "off") => Bascule::Oter,
        _ => Bascule::Inverser,
    }
}

fn fullscreen(table: &Valeur) -> Lu<Plein> {
    match table.field("mode") {
        None => Ok(Plein::Entier),
        Some(mode) => match mode.as_text() {
            Some("fullscreen" | "0") => Ok(Plein::Entier),
            Some("maximized" | "1") => Ok(Plein::Maximise),
            _ => fault("mode : fullscreen ou maximized est attendu"),
        },
    }
}

impl Cible {
    /// The address of a window, the way the API gives it: as long as the one
    /// of an object, some programs counting its digits.
    pub fn address(numero: u64) -> String {
        format!("0x{:x}", ADRESSES + (numero << 8))
    }

    fn from_address(adresse: &str) -> Option<u64> {
        let adresse = u64::from_str_radix(adresse, 16).ok()?;
        Some(adresse.checked_sub(ADRESSES)? >> 8)
    }

    pub fn parse(table: &Valeur) -> Lu<Self> {
        match table.field("window") {
            None => Ok(Self::Active),
            Some(fenetre) => Self::designated(fenetre),
        }
    }

    pub fn designated(fenetre: &Valeur) -> Lu<Self> {
        let designee = fenetre.field("address").unwrap_or(fenetre);
        let texte = designee.as_text().unwrap_or_default();
        if matches!(texte, "activewindow" | "active" | "") {
            return Ok(Self::Active);
        }
        let adresse = texte.trim_start_matches("address:").strip_prefix("0x");
        Ok(match adresse {
            // Unknown, it designates nobody: none carries the number 0.
            Some(adresse) => Self::Numero(Self::from_address(adresse).unwrap_or(0)),
            None => Self::Choisie(texte.to_owned()),
        })
    }
}

/// Where the addresses of the windows start.
const ADRESSES: u64 = 0x5555_0000_0000;

impl Lieu {
    pub fn parse(valeur: &Valeur) -> Lu<Self> {
        let objet = ["id", "addressable_name"];
        let objet = objet.iter().find_map(|cle| valeur.field(cle));
        let texte = match objet.unwrap_or(valeur) {
            Valeur::Entier(numero) => numero.to_string(),
            Valeur::Texte(texte) => texte.clone(),
            _ => return fault("workspace : un numéro ou un nom est attendu"),
        };
        if let Some(nom) = texte
            .strip_prefix("special:")
            .or_else(|| (texte == "special").then_some("special"))
        {
            return Ok(Self::Special(nom.to_owned()));
        }
        let ecart = |texte: &str| {
            let signe = texte.starts_with(['+', '-']);
            signe.then(|| texte.parse().ok()).flatten()
        };
        match texte.as_str() {
            "previous" | "previous_per_monitor" => return Ok(Self::Precedent),
            "empty" | "emptym" | "emptyn" | "emptynm" => return Ok(Self::Vide),
            _ => {}
        }
        if let Some(ecart) = ecart(&texte) {
            return Ok(Self::Relatif(ecart));
        }
        if let Some(ecart) = texte.strip_prefix(['e', 'm']).and_then(ecart) {
            return Ok(Self::Occupe(ecart));
        }
        if let Some(ecart) = texte.strip_prefix('r').and_then(ecart) {
            return Ok(Self::Relatif(ecart));
        }
        if let Some((moniteur, rang)) = texte.rsplit_once('~')
            && let Ok(rang @ 1..) = rang.parse()
        {
            return Ok(match moniteur {
                "r" | "m" => Self::Local(rang),
                nom => Self::Sur(nom.to_owned(), rang),
            });
        }
        match texte.parse() {
            Ok(numero) if (1..regles::NOMMES).contains(&numero) => Ok(Self::Numero(numero)),
            Ok(_) => fault(format!("workspace : « {texte} » n'est pas un numéro")),
            Err(_) => match texte.strip_prefix("name:").unwrap_or(&texte) {
                "" => fault("workspace : un nom est attendu"),
                nom => Ok(Self::Nomme(nom.to_owned())),
            },
        }
    }
}

/// What a window is asked to hold on to; the outer nothing, an unknown word.
pub fn anchor(mot: &str) -> Option<Option<Ancre>> {
    Some(match mot {
        "plane" => Some(Ancre::Plan),
        "screen" => Some(Ancre::Vue),
        "none" => None,
        _ => return None,
    })
}

impl Action {
    /// What a shortcut, a `hl.dispatch` or a timer does.
    pub fn from_value(valeur: Option<&Valeur>) -> Lu<Self> {
        match valeur {
            Some(Valeur::Fonction(numero)) => Ok(Self::Fonction(*numero)),
            Some(Valeur::Appel(appel)) if appel.nom.starts_with(APPEL) => Ok(Self::Procedure(
                appel.nom[APPEL.len()..].to_owned(),
                appel.arguments.clone(),
            )),
            Some(Valeur::Appel(appel)) if appel.nom.contains(".dsp.") => Self::parse(appel),
            _ => fault("une action est attendue, comme hl.dsp.window.close(), ou une fonction"),
        }
    }

    /// An action of `hl.dsp` or of `kinesis.dsp`.
    pub fn parse(appel: &Appel) -> Lu<Self> {
        Self::parse_and_expect(appel, &mut Attentes::new())
    }

    /// The same one, which also tells what a share of the action still waits
    /// for.
    pub fn parse_and_expect(appel: &Appel, attentes: &mut Attentes) -> Lu<Self> {
        let action = Self::translate(appel, attentes)?;
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        Ok(match action {
            Self::Deplacer(_)
            | Self::EnvoyerMoniteur { .. }
            | Self::Echanger(_)
            | Self::EchangerLaSuivante(_)
            | Self::EchangerAvec(_)
            | Self::Placer { .. }
            | Self::Redimensionner { .. }
            | Self::Pseudo(_)
            | Self::EtatPlein(..)
            | Self::Lever
            | Self::Flotter(_)
            | Self::Couvrir(..)
            | Self::Epingler(_)
            | Self::Ancrer(_)
            | Self::Centrer
            | Self::Grouper
            | Self::OngletGroupe(_)
            | Self::RangGroupe(_)
            | Self::OrdreGroupe(_)
            | Self::VerrouillerGroupe { .. }
            | Self::RefuserGroupe
            | Self::DansGroupe { .. }
            | Self::HorsGroupe(_) => match Cible::parse(premier)? {
                Cible::Active => action,
                cible => Self::Sur(cible, Box::new(action)),
            },
            Self::Ilot(ref ordre) => match ordre.target(premier)? {
                Cible::Active => action,
                cible => Self::Sur(cible, Box::new(action)),
            },
            _ => action,
        })
    }

    fn translate(appel: &Appel, attentes: &mut Attentes) -> Lu<Self> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let texte = || match premier {
            Valeur::Texte(texte) => Ok(texte.clone()),
            _ => fault("un texte est attendu"),
        };
        let coordonnees = || {
            let (x, y) = (number(premier.field("x")), number(premier.field("y")));
            x.zip(y)
        };
        let nom = appel.nom.split_once(".dsp.").map_or("", |(_, nom)| nom);
        Ok(match nom {
            "no_op" => Self::Rien,
            "exit" => Self::Quitter,
            "dpms" => Self::Allumer(
                toggle(premier),
                premier.field("monitor").map(Moniteur::parse).transpose()?,
            ),
            "reload_config" => Self::Recharger,
            "exec_cmd" | "exec_raw" => Self::Lancer(
                texte()?,
                match appel.arguments.get(1) {
                    Some(regles @ Valeur::Table(_)) => regles::effects_from(regles, attentes)?,
                    _ => Vec::new(),
                },
            ),
            "layout" => {
                // `hl.dsp.layout { name = "scrolling" }`: the layout of the
                // screen changes, keeping its windows, the way
                // `hl.config({ general = { layout = nom } })` does. `free`
                // is ours alone (DRI-1): the free plan of driftwm, which
                // Hyprland does not know.
                if let Some(nom) = premier.field("name").and_then(|nom| nom.as_text()) {
                    match nom {
                        "dwindle" => Self::RangerEcran(crate::reglages::Rangement::Dwindle),
                        "master" => Self::RangerEcran(crate::reglages::Rangement::Master),
                        "scrolling" => Self::RangerEcran(crate::reglages::Rangement::Scrolling),
                        "monocle" => Self::RangerEcran(crate::reglages::Rangement::Monocle),
                        "free" => Self::RangerEcran(crate::reglages::Rangement::Libre),
                        autre => {
                            return fault(format!(
                                "layout : dwindle, master, scrolling, monocle ou free est attendu ({autre})"
                            ));
                        }
                    }
                } else {
                    Self::Ranger(texte()?)
                }
            }
            "submap" => Self::SousMode(match texte()?.as_str() {
                "reset" => String::new(),
                nom => nom.to_owned(),
            }),
            // `hl.dsp.event("…")`: the custom event Hyprland tells on its
            // socket2, the channel the portals watch (ENT-3).
            "event" => Self::Evenement(texte()?),
            // `hl.dsp.release_input_capture()`: the inputs go back to the
            // session (ENT-3).
            "release_input_capture" => Self::RelacherCaptures,
            // `hl.dsp.zoom_in()` and `hl.dsp.zoom_out()`: the steps of the
            // screen magnifier, walked through by a shortcut (A11Y-1).
            "zoom_in" => Self::Zoom(true),
            "zoom_out" => Self::Zoom(false),
            "atlas" => Self::Atlas,
            "minimap" => Self::Carte(toggle(premier)),
            // `kinesis.dsp.workspace.beside({ direction = "left" })`: the step
            // from a screen to the next one in its universe.
            "workspace.beside" => match direction(premier)? {
                Some(sens) => Self::AllerACote {
                    sens,
                    emporter: is_true(premier, "with_window") == Some(true),
                },
                None => return fault("direction : left, right, up ou down est attendu"),
            },
            // `kinesis.dsp.workspace.layout({ name = "master" })`: this screen
            // alone changes, and finds again what it had there.
            "workspace.layout" => {
                let lieu = premier.field("workspace").map(Lieu::parse).transpose()?;
                let nom = premier.field("name").and_then(|nom| nom.as_text());
                let choix = match nom.unwrap_or_default() {
                    "next" => Choix::Suivant(true),
                    "prev" => Choix::Suivant(false),
                    "default" => Choix::Defaut,
                    nom => match kinesis_core::tuiles::Rangement::from_name(nom) {
                        Some(rangement) => Choix::Un(rangement),
                        None => {
                            return fault(format!(
                                "name : dwindle, master, scrolling, monocle, free, next, prev ou default est attendu ({nom})"
                            ));
                        }
                    },
                };
                Self::RangerCetEcran(lieu, choix)
            }
            // `kinesis.dsp.workspace.set_here({ workspace = 3 })`: this place
            // of the plane without an edge is the one in front of the eyes.
            "workspace.set_here" => match premier.field("workspace") {
                Some(lieu) => Self::Reperer {
                    lieu: Lieu::parse(lieu)?,
                    voulu: toggle(premier),
                },
                None => return fault("workspace est attendu"),
            },
            "scale" if premier.field("by").is_some() => match number(premier.field("by")) {
                Some(fois) if fois > 0.0 => Self::Reculer(crate::recul::Pas::Fois(fois)),
                _ => return fault("by : un nombre positif est attendu"),
            },
            "scale" => Self::Reculer(match premier {
                Valeur::Texte(sens) if sens == "in" => crate::recul::Pas::Plus,
                Valeur::Texte(sens) if sens == "out" => crate::recul::Pas::Moins,
                _ => match number(Some(premier)) {
                    Some(niveau) if niveau > 0.0 => crate::recul::Pas::A(niveau),
                    _ => return fault("scale : « in », « out » ou un pourcentage est attendu"),
                },
            }),
            "release_pointer" => Self::LibererSouris,
            "pan" => Self::Prendre(Prise::Vue),
            "island.drag" => Self::Prendre(Prise::Ilot),
            // The favorites of place (DRI-4), ours alone.
            "bookmark.save" | "bookmark.go" | "bookmark.forget" => {
                let favori = texte()?;
                // Its name is the one of a workspace: one that reads as a
                // number or as `previous` could never be gone to.
                if Lieu::parse(&favori.as_str().into()) != Ok(Lieu::Nomme(favori.clone())) {
                    return fault(format!("{favori} ne peut pas nommer un favori"));
                }
                let geste = match nom {
                    "bookmark.save" => Geste::Garder,
                    "bookmark.go" => Geste::Rappeler,
                    _ => Geste::Oublier,
                };
                Self::Favori(geste, favori)
            }
            "focus" => {
                if let Some(sens) = direction(premier)? {
                    Self::Naviguer(sens)
                } else if let Some(lieu) = premier.field("workspace") {
                    Self::Aller(Lieu::parse(lieu)?)
                } else if premier.field("window").is_some() {
                    Self::Activer(Cible::parse(premier)?)
                } else if let Some(moniteur) = premier.field("monitor") {
                    Self::AllerMoniteur(Moniteur::parse(moniteur)?)
                } else if premier.field("urgent_or_last") == Some(&Valeur::Logique(true)) {
                    Self::AllerUrgente
                } else if premier.field("last") == Some(&Valeur::Logique(true)) {
                    Self::Revenir
                } else {
                    return fault(
                        "un de ces champs est attendu : direction, workspace, monitor, window, \
                         urgent_or_last, last",
                    );
                }
            }
            "window.close" => Self::Fermer(Cible::parse(premier)?),
            // The sleeping windows (DRI-5), ours alone.
            "window.sleep" => Self::Endormir(Cible::parse(premier)?),
            "window.wake" => Self::Reveiller(Cible::parse(premier)?),
            // The widgets (DRI-7), ours alone.
            "window.anchor" => match premier.field("to") {
                Some(Valeur::Texte(texte)) if anchor(texte).is_some() => {
                    Self::Ancrer(anchor(texte).flatten())
                }
                _ => return fault("`to` attend `plane`, `screen` ou `none`"),
            },
            "window.drag" => Self::Prendre(Prise::Fenetre),
            "window.resize" if appel.arguments.is_empty() => Self::Prendre(Prise::Coin),
            "window.resize" => match coordonnees() {
                Some((x, y)) => {
                    let relatif = is_true(premier, "relative") == Some(true);
                    Self::Redimensionner { x, y, relatif }
                }
                None if premier.field("keep_aspect_ratio").is_some() => Self::Prendre(Prise::Coin),
                None => return fault("x et y sont attendus, ou aucun argument"),
            },
            "window.move" => {
                if let Some(sens) = direction(premier)? {
                    Self::Deplacer(sens)
                } else if let Some(lieu) = premier.field("workspace") {
                    Self::Envoyer {
                        cible: Cible::parse(premier)?,
                        lieu: Lieu::parse(lieu)?,
                        suivre: is_true(premier, "follow") != Some(false),
                    }
                } else if let Some((x, y)) = coordonnees() {
                    let relatif = is_true(premier, "relative") == Some(true);
                    Self::Placer { x, y, relatif }
                } else if let Some(moniteur) = premier.field("monitor") {
                    // The screen the monitor named shows receives the
                    // window, the way Hyprland's `movetoworkspace` reads the
                    // active workspace of its monitor (AFF-2).
                    Self::EnvoyerMoniteur {
                        cible: Cible::parse(premier)?,
                        moniteur: Moniteur::parse(moniteur)?,
                        suivre: is_true(premier, "follow") != Some(false),
                    }
                } else if let Some(sens) = premier.field("into_group").and_then(direction_value) {
                    Self::DansGroupe { sens, creer: false }
                } else if let Some(sens) = premier
                    .field("into_or_create_group")
                    .and_then(direction_value)
                {
                    Self::DansGroupe { sens, creer: true }
                } else if let Some(hors) = premier.field("out_of_group") {
                    Self::HorsGroupe(direction_value(hors))
                } else {
                    return fault(
                        "un de ces champs est attendu : direction, x et y, workspace, monitor, \
                         into_group, out_of_group",
                    );
                }
            }
            "window.swap" => match direction(premier)? {
                Some(sens) => Self::Echanger(sens),
                None if premier.field("next").is_some() => Self::EchangerLaSuivante(true),
                None if premier.field("prev").is_some() => Self::EchangerLaSuivante(false),
                None => {
                    let autre = ["target", "with", "other"].iter();
                    match autre.filter_map(|nom| premier.field(nom)).next() {
                        Some(autre) => Self::EchangerAvec(Cible::designated(autre)?),
                        None => {
                            return fault(
                                "un de ces champs est attendu : direction, target, next, prev",
                            );
                        }
                    }
                }
            },
            "window.cycle_next" => Self::Cycler {
                avant: is_true(premier, "next") != Some(false)
                    && is_true(premier, "prev") != Some(true),
                rangees: match (is_true(premier, "tiled"), is_true(premier, "floating")) {
                    (Some(true), Some(true)) => None,
                    (Some(true), _) => Some(true),
                    (_, Some(true)) => Some(false),
                    _ => None,
                },
            },
            "window.kill" => Self::Signaler(Cible::parse(premier)?, 9),
            "window.signal" => match number(premier.field("signal")) {
                Some(signal) if (1.0..=64.0).contains(&signal) => {
                    Self::Signaler(Cible::parse(premier)?, signal as i32)
                }
                _ => return fault("signal : un numéro de 1 à 64 est attendu"),
            },
            "window.tag" => match premier.field("tag") {
                Some(Valeur::Texte(mot)) => {
                    Self::Etiqueter(Cible::parse(premier)?, Some(mot.clone()))
                }
                _ => return fault("tag est attendu"),
            },
            "window.clear_tags" => Self::Etiqueter(Cible::parse(premier)?, None),
            "window.set_prop" => {
                let (Some(prop), Some(valeur)) = (
                    premier.field("prop").and_then(Valeur::as_text),
                    premier.field("value"),
                ) else {
                    return fault("prop et value sont attendus");
                };
                let effet = regles::property_effect(prop, valeur)?;
                Self::Regler(Cible::parse(premier)?, prop.to_owned(), effet)
            }
            "window.pseudo" => Self::Pseudo(toggle(premier)),
            "window.fullscreen_state" => {
                let etat = |nom| number(premier.field(nom)).filter(|n| (0.0..=3.0).contains(n));
                let (Some(montre), Some(dit)) = (etat("internal"), etat("client")) else {
                    return fault("internal et client sont attendus, de 0 à 3");
                };
                let bascule = match premier.field("action").and_then(Valeur::as_text) {
                    Some("toggle") => Bascule::Inverser,
                    _ => Bascule::Mettre,
                };
                Self::EtatPlein(montre as u8, dit as u8, bascule)
            }
            "group.toggle" => Self::Grouper,
            "group.next" => Self::OngletGroupe(true),
            "group.prev" => Self::OngletGroupe(false),
            "group.active" => match number(premier.field("index")) {
                Some(index) if index.is_sign_negative() => Self::RangGroupe(0),
                Some(index) if index.fract() == 0.0 && index <= 1e9 => {
                    Self::RangGroupe(index as usize)
                }
                _ => return fault("index : un numéro de tab est attendu"),
            },
            "group.move_window" => Self::OrdreGroupe(is_true(premier, "forward") != Some(false)),
            "group.lock" | "group.lock_active" => Self::VerrouillerGroupe {
                tous: is_true(premier, "all") == Some(true) || nom == "group.lock_active",
                voulu: toggle(premier),
            },
            "window.deny_from_group" => Self::RefuserGroupe,
            "workspace.toggle_special" => Self::Special(match premier {
                Valeur::Texte(nom) => nom.clone(),
                Valeur::Rien => String::new(),
                _ => return fault("un nom de special est attendu"),
            }),
            "window.bring_to_top" => Self::Lever,
            "window.fullscreen" => Self::Couvrir(fullscreen(premier)?, toggle(premier)),
            "window.float" => Self::Flotter(toggle(premier)),
            "window.pin" => Self::Epingler(toggle(premier)),
            "window.center" => Self::Centrer,
            "workspace.rename" | "workspace.change_id" => {
                let Some(lieu) = premier.field("workspace") else {
                    return fault("workspace est attendu");
                };
                let lieu = Lieu::parse(lieu)?;
                if nom == "workspace.rename" {
                    let nom = premier.field("name").and_then(Valeur::as_text);
                    Self::Nommer(lieu, nom.unwrap_or_default().to_owned())
                } else {
                    match number(premier.field("id")) {
                        Some(numero) if numero >= 1.0 && numero < f64::from(regles::NOMMES) => {
                            Self::Renumeroter(lieu, numero as u32)
                        }
                        _ => return fault("un numéro d'au moins 1 est attendu"),
                    }
                }
            }
            "workspace.move" => {
                let Some(moniteur) = premier.field("monitor") else {
                    return fault("monitor est attendu");
                };
                Self::DeplacerEcran {
                    lieu: premier.field("workspace").map(Lieu::parse).transpose()?,
                    moniteur: Moniteur::parse(moniteur)?,
                }
            }
            "workspace.swap_monitors" => {
                let lu = |nom| match premier.field(nom) {
                    Some(moniteur) => Moniteur::parse(moniteur),
                    None => fault("monitor1 et monitor2 sont attendus"),
                };
                Self::EchangerMoniteurs(lu("monitor1")?, lu("monitor2")?)
            }
            _ => {
                let geste = nom.strip_prefix("island.").unwrap_or_default();
                match crate::ilots::Ordre::parse(geste, premier)? {
                    Some(ordre) => Self::Ilot(ordre),
                    None => return Err(Refus::PlusTard(ticket_for(nom, ACTIONS))),
                }
            }
        })
    }
}

/// The ticket of the first fitting prefix.
fn ticket_for(nom: &str, tickets: &[(&str, &'static str)]) -> &'static str {
    let trouve = tickets.iter().find(|(prefixe, _)| nom.starts_with(prefixe));
    trouve.map_or("PAR-1", |(_, ticket)| ticket)
}

const ACTIONS: &[(&str, &str)] = &[
    ("group", "PAR-1"),
    ("window", "PAR-1"),
    ("cursor", "ENT-1"),
    ("global", "ENT-3"),
    ("pass", "ENT-3"),
    ("send", "ENT-3"),
    ("force_idle", "PRO-1"),
];

/// Which ticket a call that is not an action will bring.
pub fn call_ticket(nom: &str) -> &'static str {
    ticket_for(
        nom,
        &[
            ("hl.get_layers", "PRO-1"),
            ("hl.device", "ENT-1"),
            ("hl.is_key_down", "ENT-1"),
            ("hl.animation", "REN-1"),
            ("hl.curve", "REN-1"),
            ("hl.permission", "SEC-2"),
            ("hl.clear_crashed", "SEC-1"),
            ("hl.notification", "HYP-1"),
            ("hl.layout", "RAN-2"),
        ],
    )
}

/// How a key of `hl.config` becomes a setting of Kinesis.
#[derive(Clone, Copy)]
enum Passage {
    Tel,
    /// `0` and `1` are worth false and true.
    Logique,
    /// One color, or several that melt into one another.
    Degrade,
    /// A color of a shadow, with its alpha: `aarrggbb`.
    CouleurAlpha,
    /// The same, or `-1`: the color of another setting.
    CouleurOuRien,
    Ecart,
    /// `dwindle.force_split`.
    Cote,
    Suivi,
    /// A shadow offset: one number, or `x y`.
    Decalage,
}

const REGLAGES: &[(&str, &str, Passage)] = &[
    ("general.gaps_in", "windows.gaps_in", Passage::Ecart),
    ("general.gaps_out", "windows.gaps_out", Passage::Ecart),
    ("general.border_size", "windows.border", Passage::Tel),
    ("general.layout", "windows.layout", Passage::Tel),
    (
        "general.resize_on_border",
        "windows.resize_on_border",
        Passage::Logique,
    ),
    (
        "general.extend_border_grab_area",
        "windows.border_grab_area",
        Passage::Tel,
    ),
    (
        "general.hover_icon_on_border",
        "windows.border_cursor",
        Passage::Logique,
    ),
    (
        "general.col.active_border",
        "windows.active",
        Passage::Degrade,
    ),
    (
        "general.col.inactive_border",
        "windows.inactive",
        Passage::Degrade,
    ),
    (
        "dwindle.preserve_split",
        "dwindle.preserve_split",
        Passage::Logique,
    ),
    (
        "dwindle.smart_split",
        "dwindle.smart_split",
        Passage::Logique,
    ),
    (
        "dwindle.smart_resizing",
        "dwindle.smart_resizing",
        Passage::Logique,
    ),
    (
        "dwindle.permanent_direction_override",
        "dwindle.permanent_direction",
        Passage::Logique,
    ),
    (
        "dwindle.split_bias",
        "dwindle.ratio_to_new",
        Passage::Logique,
    ),
    ("dwindle.force_split", "dwindle.side", Passage::Cote),
    (
        "dwindle.split_width_multiplier",
        "dwindle.split_width_multiplier",
        Passage::Tel,
    ),
    ("dwindle.default_split_ratio", "dwindle.ratio", Passage::Tel),
    ("master.mfact", "master.ratio", Passage::Tel),
    ("master.new_status", "master.new_status", Passage::Tel),
    (
        "master.new_on_active",
        "master.new_near_active",
        Passage::Tel,
    ),
    ("master.new_on_top", "master.new_on_top", Passage::Logique),
    ("master.orientation", "master.orientation", Passage::Tel),
    (
        "master.slave_count_for_center_master",
        "master.center_min_stack",
        Passage::Tel,
    ),
    (
        "master.center_master_fallback",
        "master.center_fallback",
        Passage::Tel,
    ),
    (
        "master.center_ignores_reserved",
        "master.center_on_screen",
        Passage::Logique,
    ),
    (
        "master.smart_resizing",
        "master.smart_resizing",
        Passage::Logique,
    ),
    (
        "master.allow_small_split",
        "master.allow_small_split",
        Passage::Logique,
    ),
    (
        "master.always_keep_position",
        "master.keep_position",
        Passage::Logique,
    ),
    (
        "master.focus_master_on_close",
        "master.focus_master_on_close",
        Passage::Logique,
    ),
    // The `scrolling` layout (RAN-2): the tape.
    ("scrolling.direction", "scrolling.direction", Passage::Tel),
    (
        "scrolling.column_width",
        "scrolling.column_width",
        Passage::Tel,
    ),
    (
        "scrolling.explicit_column_widths",
        "scrolling.column_widths",
        Passage::Tel,
    ),
    (
        "scrolling.focus_fit_method",
        "scrolling.fit_method",
        Passage::Tel,
    ),
    (
        "scrolling.follow_focus",
        "scrolling.follow_focus",
        Passage::Tel,
    ),
    (
        "scrolling.follow_min_visible",
        "scrolling.follow_min_visible",
        Passage::Tel,
    ),
    (
        "scrolling.fullscreen_on_one_column",
        "scrolling.fullscreen_on_one_column",
        Passage::Logique,
    ),
    (
        "scrolling.wrap_focus",
        "scrolling.wrap_focus",
        Passage::Logique,
    ),
    (
        "scrolling.wrap_swapcol",
        "scrolling.wrap_swap",
        Passage::Logique,
    ),
    // The tabbed groups (QUO-9).
    ("group.auto_group", "groups.auto_group", Passage::Logique),
    (
        "group.insert_after_current",
        "groups.insert_after_current",
        Passage::Logique,
    ),
    (
        "group.focus_removed_window",
        "groups.focus_removed_window",
        Passage::Logique,
    ),
    (
        "group.group_on_movetoworkspace",
        "groups.group_on_move",
        Passage::Logique,
    ),
    ("group.drag_into_group", "groups.drag_into", Passage::Tel),
    (
        "group.merge_groups_on_drag",
        "groups.merge",
        Passage::Logique,
    ),
    (
        "group.merge_groups_on_groupbar",
        "groups.merge_on_bar",
        Passage::Logique,
    ),
    (
        "group.merge_floated_into_tiled_on_groupbar",
        "groups.floating_into_bar",
        Passage::Logique,
    ),
    ("group.col.border_active", "groups.active", Passage::Degrade),
    (
        "group.col.border_inactive",
        "groups.inactive",
        Passage::Degrade,
    ),
    (
        "group.col.border_locked_active",
        "groups.active_locked",
        Passage::Degrade,
    ),
    (
        "group.col.border_locked_inactive",
        "groups.inactive_locked",
        Passage::Degrade,
    ),
    (
        "group.groupbar.enabled",
        "groups.bar.enabled",
        Passage::Logique,
    ),
    (
        "group.groupbar.disable_when_only",
        "groups.bar.hide_single",
        Passage::Logique,
    ),
    ("group.groupbar.height", "groups.bar.height", Passage::Tel),
    (
        "group.groupbar.indicator_height",
        "groups.bar.indicator",
        Passage::Tel,
    ),
    (
        "group.groupbar.indicator_gap",
        "groups.bar.indicator_gap",
        Passage::Tel,
    ),
    (
        "group.groupbar.gaps_out",
        "groups.bar.gaps_out",
        Passage::Tel,
    ),
    (
        "group.groupbar.keep_upper_gap",
        "groups.bar.gap_above",
        Passage::Logique,
    ),
    ("group.groupbar.gaps_in", "groups.bar.gaps_in", Passage::Tel),
    (
        "group.groupbar.stacked",
        "groups.bar.stacked",
        Passage::Logique,
    ),
    (
        "group.groupbar.render_titles",
        "groups.bar.titles",
        Passage::Logique,
    ),
    (
        "group.groupbar.font_size",
        "groups.bar.text_size",
        Passage::Tel,
    ),
    (
        "group.groupbar.text_padding",
        "groups.bar.text_padding",
        Passage::Tel,
    ),
    (
        "group.groupbar.text_offset",
        "groups.bar.text_offset",
        Passage::Tel,
    ),
    (
        "group.groupbar.text_color",
        "groups.bar.text_color",
        Passage::CouleurAlpha,
    ),
    (
        "group.groupbar.text_color_inactive",
        "groups.bar.text_color_inactive",
        Passage::CouleurOuRien,
    ),
    (
        "group.groupbar.text_color_locked_active",
        "groups.bar.text_color_active_locked",
        Passage::CouleurOuRien,
    ),
    (
        "group.groupbar.text_color_locked_inactive",
        "groups.bar.text_color_inactive_locked",
        Passage::CouleurOuRien,
    ),
    (
        "group.groupbar.gradients",
        "groups.bar.fill",
        Passage::Logique,
    ),
    (
        "group.groupbar.rounding",
        "groups.bar.rounding",
        Passage::Tel,
    ),
    (
        "group.groupbar.round_only_edges",
        "groups.bar.round_ends_only",
        Passage::Logique,
    ),
    (
        "group.groupbar.gradient_rounding",
        "groups.bar.fill_rounding",
        Passage::Tel,
    ),
    (
        "group.groupbar.gradient_round_only_edges",
        "groups.bar.fill_round_ends_only",
        Passage::Logique,
    ),
    (
        "group.groupbar.col.active",
        "groups.bar.active",
        Passage::CouleurAlpha,
    ),
    (
        "group.groupbar.col.inactive",
        "groups.bar.inactive",
        Passage::CouleurAlpha,
    ),
    (
        "group.groupbar.col.locked_active",
        "groups.bar.active_locked",
        Passage::CouleurAlpha,
    ),
    (
        "group.groupbar.col.locked_inactive",
        "groups.bar.inactive_locked",
        Passage::CouleurAlpha,
    ),
    (
        "group.groupbar.scrolling",
        "groups.bar.scroll",
        Passage::Logique,
    ),
    (
        "group.groupbar.middle_click_close",
        "groups.bar.middle_click_close",
        Passage::Logique,
    ),
    // The decor (REN-1): the windows render like Hyprland's.
    ("decoration.rounding", "decoration.rounding", Passage::Tel),
    (
        "decoration.rounding_power",
        "decoration.rounding_power",
        Passage::Tel,
    ),
    (
        "decoration.active_opacity",
        "decoration.active_opacity",
        Passage::Tel,
    ),
    (
        "decoration.inactive_opacity",
        "decoration.inactive_opacity",
        Passage::Tel,
    ),
    (
        "decoration.fullscreen_opacity",
        "decoration.fullscreen_opacity",
        Passage::Tel,
    ),
    (
        "decoration.shadow.enabled",
        "decoration.shadow.enabled",
        Passage::Logique,
    ),
    (
        "decoration.shadow.range",
        "decoration.shadow.range",
        Passage::Tel,
    ),
    (
        "decoration.shadow.render_power",
        "decoration.shadow.power",
        Passage::Tel,
    ),
    (
        "decoration.shadow.offset",
        "decoration.shadow.offset",
        Passage::Decalage,
    ),
    (
        "decoration.shadow.scale",
        "decoration.shadow.scale",
        Passage::Tel,
    ),
    (
        "decoration.shadow.color",
        "decoration.shadow.color",
        Passage::CouleurAlpha,
    ),
    (
        "decoration.shadow.color_inactive",
        "decoration.shadow.color_inactive",
        Passage::CouleurAlpha,
    ),
    (
        "decoration.shadow.sharp",
        "decoration.shadow.sharp",
        Passage::Logique,
    ),
    // The blur behind the translucent windows (REN-1).
    (
        "decoration.blur.enabled",
        "decoration.blur.enabled",
        Passage::Logique,
    ),
    ("decoration.blur.size", "decoration.blur.size", Passage::Tel),
    (
        "decoration.blur.passes",
        "decoration.blur.passes",
        Passage::Tel,
    ),
    (
        "decoration.blur.brightness",
        "decoration.blur.brightness",
        Passage::Tel,
    ),
    (
        "decoration.blur.contrast",
        "decoration.blur.contrast",
        Passage::Tel,
    ),
    (
        "decoration.blur.noise",
        "decoration.blur.noise",
        Passage::Tel,
    ),
    (
        "decoration.blur.vibrancy",
        "decoration.blur.vibrancy",
        Passage::Tel,
    ),
    (
        "decoration.blur.vibrancy_darkness",
        "decoration.blur.vibrancy_darkness",
        Passage::Tel,
    ),
    (
        "decoration.blur.special",
        "decoration.blur.special",
        Passage::Logique,
    ),
    (
        "decoration.blur.new_optimizations",
        "decoration.blur.new_optimizations",
        Passage::Logique,
    ),
    (
        "decoration.blur.ignore_opacity",
        "decoration.blur.ignore_opacity",
        Passage::Logique,
    ),
    (
        "decoration.blur.xray",
        "decoration.blur.xray",
        Passage::Logique,
    ),
    (
        "decoration.blur.popups",
        "decoration.blur.popups",
        Passage::Logique,
    ),
    (
        "decoration.blur.popups_ignorealpha",
        "decoration.blur.popups_ignorealpha",
        Passage::Tel,
    ),
    (
        "decoration.blur.input_methods",
        "decoration.blur.input_methods",
        Passage::Logique,
    ),
    (
        "decoration.blur.input_methods_ignorealpha",
        "decoration.blur.input_methods_ignorealpha",
        Passage::Tel,
    ),
    ("animations.enabled", "animations.enabled", Passage::Logique),
    // The magnifier of the accessibility (A11Y-1): Hyprland says the level
    // of its lens here, Kinesis opens its own by the same words.
    ("cursor.zoom_factor", "zoom.factor", Passage::Tel),
    ("cursor.no_warps", "mouse.no_warps", Passage::Logique),
    ("input.kb_layout", "keyboard.layout", Passage::Tel),
    ("input.kb_variant", "keyboard.variant", Passage::Tel),
    ("input.kb_model", "keyboard.model", Passage::Tel),
    ("input.kb_options", "keyboard.options", Passage::Tel),
    ("input.kb_rules", "keyboard.rules", Passage::Tel),
    ("input.repeat_rate", "keyboard.repeat_rate", Passage::Tel),
    ("input.repeat_delay", "keyboard.repeat_delay", Passage::Tel),
    (
        "input.numlock_by_default",
        "keyboard.numlock",
        Passage::Logique,
    ),
    ("input.follow_mouse", "mouse.follow", Passage::Suivi),
    (
        "input.natural_scroll",
        "mouse.natural_scroll",
        Passage::Logique,
    ),
    ("input.sensitivity", "mouse.sensitivity", Passage::Tel),
    ("input.scroll_factor", "mouse.scroll_factor", Passage::Tel),
    ("input.left_handed", "mouse.left_handed", Passage::Logique),
    ("input.accel_profile", "mouse.acceleration", Passage::Tel),
    (
        "input.force_no_accel",
        "mouse.no_acceleration",
        Passage::Logique,
    ),
    ("binds.drag_threshold", "mouse.drag_threshold", Passage::Tel),
    (
        "input.touchpad.natural_scroll",
        "touchpad.natural_scroll",
        Passage::Logique,
    ),
    (
        "input.touchpad.scroll_factor",
        "touchpad.scroll_factor",
        Passage::Tel,
    ),
    (
        "input.touchpad.tap_to_click",
        "touchpad.tap",
        Passage::Logique,
    ),
    (
        "gestures.workspace_swipe_distance",
        "gestures.distance",
        Passage::Tel,
    ),
    (
        "gestures.workspace_swipe_invert",
        "gestures.invert",
        Passage::Logique,
    ),
    (
        "gestures.workspace_swipe_cancel_ratio",
        "gestures.switch_ratio",
        Passage::Tel,
    ),
    (
        "gestures.workspace_swipe_min_speed_to_force",
        "gestures.switch_speed",
        Passage::Tel,
    ),
    (
        "gestures.workspace_swipe_create_new",
        "gestures.create_new",
        Passage::Logique,
    ),
    (
        "gestures.workspace_swipe_direction_lock",
        "gestures.lock_direction",
        Passage::Logique,
    ),
    (
        "gestures.workspace_swipe_direction_lock_threshold",
        "gestures.lock_threshold",
        Passage::Tel,
    ),
    (
        "gestures.workspace_swipe_forever",
        "gestures.endless",
        Passage::Logique,
    ),
    (
        "gestures.workspace_swipe_use_r",
        "gestures.all_numbers",
        Passage::Logique,
    ),
    (
        "gestures.scrolling.move_snap_to_grid",
        "gestures.snap_to_columns",
        Passage::Logique,
    ),
    ("input.touchpad.flip_x", "touchpad.flip_x", Passage::Logique),
    ("input.touchpad.flip_y", "touchpad.flip_y", Passage::Logique),
    (
        "input.touchdevice.enabled",
        "touchscreen.enabled",
        Passage::Logique,
    ),
    (
        "input.touchdevice.output",
        "touchscreen.output",
        Passage::Tel,
    ),
    (
        "input.touchdevice.transform",
        "touchscreen.transform",
        Passage::Tel,
    ),
    // Kinesis draws the X11 pixels raw by default, the way Hyprland does
    // with `force_zero_scaling = true`.
    (
        "xwayland.force_zero_scaling",
        "xwayland.raw_pixels",
        Passage::Logique,
    ),
    // The variable refresh rate of the screens (AFF-5): 0 off, 1 always, 2
    // on a fullscreen window, 3 the same for game or video content.
    ("misc.vrr", "display.vrr", Passage::Tel),
    (
        "misc.focus_on_activate",
        "windows.focus_on_request",
        Passage::Logique,
    ),
    // The asynchronous page flips of the games (AFF-5).
    (
        "general.allow_tearing",
        "display.allow_tearing",
        Passage::Logique,
    ),
    // The HDR a fullscreen window may arm by itself (AFF-6), Hyprland's
    // `render:cm_auto_hdr`: 0 never, 1 on a window that claims an HDR image
    // by the color-management protocol, 2 the same where the EDID says HDR.
    // The claim of a client cannot arrive yet — the protocol is not served
    // at the pinned smithay revision — and Kinesis reads no EDID: the
    // setting is taken, and waits for its input (PARITE.md, AFF-6).
    ("render.cm_auto_hdr", "display.auto_hdr", Passage::Tel),
];

/// What has no object: Kinesis has neither logo, nor news to announce, nor
/// check to silence, and draws its cursor itself.
const SANS_OBJET: &[&str] = &[
    "misc.disable_hyprland_logo",
    "misc.disable_splash_rendering",
    "misc.disable_hyprland_guiutils_check",
    "misc.disable_xdg_env_checks",
    "misc.disable_watchdog_warning",
    "misc.force_default_wallpaper",
    "ecosystem.",
    "cursor.no_hardware_cursors",
];

const CLES: &[(&str, &str)] = &[
    // The color surface left out by AFF-6, decided in PARITE.md: the
    // color-management protocol of smithay is not served at the pinned
    // revision, so these have nothing to change yet.
    ("render.cm", "PAR-1"),
    ("render.use_fp16", "PAR-1"),
    ("render.fp16_sdr_tf", "PAR-1"),
    ("render.non_shader_cm", "PAR-1"),
    ("render.icc_vcgt_enabled", "PAR-1"),
    ("render.ctm_animation", "PAR-1"),
    ("experimental.", "PAR-1"),
    ("quirks.", "PAR-1"),
    ("render.direct_scanout", "AFF-4"),
    ("misc.allow_session_lock_restore", "SEC-1"),
    ("misc.session_lock", "SEC-1"),
    ("misc.lockdead", "SEC-1"),
    ("misc.key_press_enables_dpms", "AFF-1"),
    ("misc.mouse_move_enables_dpms", "AFF-1"),
    ("general.", "REN-1"),
    ("animations.", "REN-1"),
    ("decoration.", "REN-1"),
    ("render.", "REN-1"),
    ("input", "ENT-1"),
    ("gestures.", "ENT-1"),
    ("cursor.", "ENT-1"),
    ("binds.", "ENT-1"),
    ("group.", "PAR-1"),
    ("scrolling.", "RAN-2"),
    ("xwayland.", "X11-1"),
];

/// The setting of Kinesis this key changes, and its value. Nothing if Kinesis
/// already does what it asks.
pub fn setting_for(cle: &str, valeur: &Valeur) -> Lu<Option<(&'static str, Json)>> {
    if !kinesis_config::is_known_key(cle) {
        return fault(format!("réglage inconnu : {cle}"));
    }
    if SANS_OBJET.iter().any(|connue| cle.starts_with(connue)) {
        return Ok(None);
    }
    let Some((_, reglage, passage)) = REGLAGES.iter().find(|(nom, ..)| *nom == cle) else {
        // What we cannot do is already off.
        let eteint = match valeur {
            Valeur::Logique(false) | Valeur::Entier(0) => true,
            Valeur::Nombre(nombre) => *nombre == 0.0,
            Valeur::Texte(texte) => texte.is_empty(),
            _ => false,
        };
        return if eteint {
            Ok(None)
        } else {
            Err(Refus::PlusTard(ticket_for(cle, CLES)))
        };
    };
    let tel = || Json::try_from(valeur).map_err(|erreur| Refus::Faute(format!("{cle} : {erreur}")));
    let json = match (passage, valeur) {
        (Passage::Tel, _) if *reglage == "windows.layout" => match valeur.as_text() {
            Some("dwindle" | "master" | "scrolling" | "monocle" | "free") => tel()?,
            _ => return Err(Refus::PlusTard("PAR-1")),
        },
        (Passage::Tel, _) => tel()?,
        (Passage::Logique, Valeur::Entier(entier)) => json!(*entier != 0),
        (Passage::Logique, _) => tel()?,
        (Passage::Cote, Valeur::Entier(cote @ 0..=2)) => {
            json!(["mouse", "before", "after"][usize::try_from(*cote).unwrap_or(0)])
        }
        (Passage::Suivi, Valeur::Entier(0) | Valeur::Logique(false)) => json!(false),
        (Passage::Suivi, Valeur::Entier(1) | Valeur::Logique(true)) => json!(true),
        (Passage::Suivi, Valeur::Entier(_)) => return Err(Refus::PlusTard("ENT-1")),
        (Passage::Ecart, _) => gap(cle, valeur)?,
        (Passage::Degrade, _) => gradient(cle, valeur)?,
        (Passage::CouleurOuRien, Valeur::Entier(-1)) => Json::Null,
        (Passage::CouleurAlpha | Passage::CouleurOuRien, _) => color_alpha(cle, valeur)?,
        (Passage::Decalage, _) => offset(cle, valeur)?,
        _ => return fault(format!("{cle} : valeur inattendue")),
    };
    Ok(Some((reglage, json)))
}

/// The reverse of [`setting_for`]: what should have been written in
/// `hl.config`.
pub fn reverse_setting(cle: &str, valeur: &Valeur) -> Valeur {
    let passage = REGLAGES.iter().find(|(nom, ..)| *nom == cle).map(|r| r.2);
    match (passage, valeur) {
        (Some(Passage::Cote), _) => match valeur.as_text() {
            Some("before") => 1.into(),
            Some("after") => 2.into(),
            _ => 0.into(),
        },
        (Some(Passage::Suivi), Valeur::Logique(suit)) => i64::from(*suit).into(),
        _ => valeur.clone(),
    }
}

/// The value of a key of `hl.config`, if Kinesis rules it.
pub fn setting_key(cle: &str) -> Option<&'static str> {
    REGLAGES.iter().find(|(nom, ..)| *nom == cle).map(|r| r.1)
}

/// What one device of `hl.device` asks, translated.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegleAppareil {
    /// Without capital nor space, the way Hyprland writes the names, and the
    /// way the evdev names are normalized for it.
    pub nom: String,
    pub disposition: Option<String>,
    pub variante: Option<String>,
    pub modele: Option<String>,
    pub regles: Option<String>,
    pub options: Option<String>,
    /// Repetitions per second of a held key, and the time before the first.
    pub cadence: Option<u16>,
    pub delai: Option<u16>,
    pub verr_num: Option<bool>,
    pub molette_naturelle: Option<bool>,
    /// The speed of the pointer, from -1 to 1.
    pub sensibilite: Option<f64>,
    pub facteur_molette: Option<f64>,
    pub main_gauche: Option<bool>,
    pub axe_x_inverse: Option<bool>,
    pub axe_y_inverse: Option<bool>,
    /// A brief contact of one to three fingers clicks.
    pub tap: Option<bool>,
    pub acceleration: Option<String>,
    /// False, the device stays unread.
    pub active: Option<bool>,
    /// False, its keys play no shortcut of Kinesis.
    pub raccourcis: Option<bool>,
    /// What Hyprland accepts here and no raw evdev reading can do, for the
    /// configuration to tell.
    pub sans_effet: Vec<String>,
}

/// The fields of `hl.device` Kinesis applies.
const CHAMPS_FAITS: &[&str] = &[
    "name",
    "kb_layout",
    "kb_variant",
    "kb_model",
    "kb_rules",
    "kb_options",
    "repeat_rate",
    "repeat_delay",
    "numlock_by_default",
    "natural_scroll",
    "sensitivity",
    "scroll_factor",
    "left_handed",
    "flip_x",
    "flip_y",
    "tap_to_click",
    "accel_profile",
    "enabled",
    "keybinds",
];

/// `hl.device`: the settings of one device. The table has already been
/// checked against what Hyprland accepts, so what is left is what Kinesis
/// does of each field.
pub fn device_for(appel: &Appel) -> Lu<RegleAppareil> {
    let table = appel.arguments.first().unwrap_or(&Valeur::Rien);
    let nom = table
        .field("name")
        .and_then(Valeur::as_text)
        .unwrap_or_default()
        .to_lowercase()
        .replace(' ', "-");
    let texte = |champ: &str| {
        table
            .field(champ)
            .and_then(Valeur::as_text)
            .map(str::to_owned)
    };
    let entier = |champ: &str| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        number(table.field(champ)).and_then(|n| {
            (n.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(&n)).then_some(n as u16)
        })
    };
    Ok(RegleAppareil {
        nom,
        disposition: texte("kb_layout"),
        variante: texte("kb_variant"),
        modele: texte("kb_model"),
        regles: texte("kb_rules"),
        options: texte("kb_options"),
        cadence: entier("repeat_rate"),
        delai: entier("repeat_delay"),
        verr_num: is_true(table, "numlock_by_default"),
        molette_naturelle: is_true(table, "natural_scroll"),
        sensibilite: number(table.field("sensitivity")),
        facteur_molette: number(table.field("scroll_factor")),
        main_gauche: is_true(table, "left_handed"),
        axe_x_inverse: is_true(table, "flip_x"),
        axe_y_inverse: is_true(table, "flip_y"),
        tap: is_true(table, "tap_to_click"),
        acceleration: texte("accel_profile"),
        active: is_true(table, "enabled"),
        raccourcis: is_true(table, "keybinds"),
        // What Hyprland would do and the raw reading cannot: told as is,
        // without stopping the fields that do something.
        sans_effet: kinesis_config::flat_keys(table)
            .into_iter()
            .map(|(cle, _)| cle)
            .filter(|cle| !CHAMPS_FAITS.contains(&cle.as_str()))
            .collect(),
    })
}

/// A monitor of the session, the way the actions name it. The resolution —
/// which screen of the plan it shows — happens when the action plays: a
/// monitor absent now may be plugged then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moniteur {
    /// The one we are on.
    Actuel,
    /// The neighbor on this side.
    Cote(Sens),
    /// So many monitors further, among the ones there are.
    Relatif(i32),
    /// The one that carries this number, the one `hyprctl monitors` says.
    Numero(u32),
    /// The one that carries this name.
    Nomme(String),
}

impl Moniteur {
    /// What a monitor field names, the way Hyprland reads it: `current`, a
    /// side, so many further (`+1`), a number, or a name.
    pub fn parse(valeur: &Valeur) -> Lu<Self> {
        let texte = match valeur {
            Valeur::Texte(texte) => texte.trim().to_owned(),
            Valeur::Entier(entier) => entier.to_string(),
            _ => return fault("monitor : un nom, un numéro ou un côté est attendu"),
        };
        if texte.is_empty() {
            return fault("monitor : un nom, un numéro ou un côté est attendu");
        }
        let relatif = |texte: &str| {
            texte
                .strip_prefix(['+', '-'])
                .and_then(|chiffres| chiffres.parse::<i32>().ok())
                .map(|ecart| {
                    if texte.starts_with('-') {
                        -ecart
                    } else {
                        ecart
                    }
                })
                .map(Self::Relatif)
        };
        Ok(match texte.as_str() {
            "current" => Self::Actuel,
            "left" | "l" => Self::Cote(Sens::Gauche),
            "right" | "r" => Self::Cote(Sens::Droite),
            "up" | "u" | "t" => Self::Cote(Sens::Haut),
            "down" | "d" | "b" => Self::Cote(Sens::Bas),
            _ if texte.starts_with(['+', '-']) => match relatif(&texte) {
                Some(moniteur) => moniteur,
                None => return fault(format!("monitor : « {texte} » n'est pas un écart")),
            },
            _ => match texte.parse() {
                Ok(numero) => Self::Numero(numero),
                _ => Self::Nomme(texte),
            },
        })
    }
}

/// What one `hl.monitor` block asks, translated. The fields nothing reads
/// yet are told like the ones of `hl.device`: the rule still stands, and
/// `hyprctl monitors` says what was asked of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegleMoniteur {
    /// The output it names; empty, the rule of the screens without one of
    /// their own.
    pub nom: String,
    /// The mode asked: a size with its refresh, or a named request.
    pub mode: Option<ModeEcran>,
    /// Where it stands, in pixels; none, placed automatically.
    pub place: Option<(i32, i32)>,
    /// Its scale; none inside, `auto`.
    pub echelle: Option<Option<f64>>,
    /// Its rotation or mirror, the `wl_output` number.
    pub transform: Option<u32>,
    /// The variable refresh rate: 0 off, 1 always, 2 or 3 on a fullscreen
    /// window. None, the global setting says.
    pub vrr: Option<i8>,
    /// Ten bits per channel, Hyprland's `bitdepth = 10`.
    pub dix_bits: Option<bool>,
    /// The color mode, Hyprland's `cm`.
    pub couleur: Option<Cm>,
    /// True, the screen stays dark.
    pub desactive: Option<bool>,
    /// The output it mirrors, if one is named.
    pub miroir: Option<String>,
    /// The area kept free around the image: top, right, bottom, left.
    pub reserve: Option<[i32; 4]>,
    /// The fields Hyprland accepts here that nothing reads yet: told at the
    /// reading (AFF-6).
    pub sans_effet: Vec<String>,
}

/// The mode a monitor rule asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum ModeEcran {
    /// `preferred`, `highres`, `highrr` or `maxwidth`: the screen decides.
    Demande(&'static str),
    /// So many pixels wide and high, at this refresh in hertz.
    Fixe {
        taille: (i32, i32),
        cadence: Option<f64>,
    },
    /// A raw modeline, kept as written.
    Ligne(String),
}

impl ModeEcran {
    fn parse(texte: &str) -> Lu<Self> {
        Ok(match texte {
            "" | "preferred" => Self::Demande("preferred"),
            "highres" => Self::Demande("highres"),
            "highrr" => Self::Demande("highrr"),
            "maxwidth" => Self::Demande("maxwidth"),
            ligne if ligne.starts_with("modeline ") => Self::Ligne(ligne.to_owned()),
            texte => {
                let (taille, cadence) = texte.split_once('@').unwrap_or((texte, ""));
                let taille = taille
                    .split_once('x')
                    .and_then(|(l, h)| Some((l.trim().parse().ok()?, h.trim().parse().ok()?)));
                let Some((l, h)) = taille else {
                    return fault(format!("mode : « {texte} » n'est pas compris"));
                };
                Self::Fixe {
                    taille: (l, h),
                    cadence: cadence.trim().parse().ok().filter(|n| *n > 0.0),
                }
            }
        })
    }

    /// The size and the refresh the mode asks, when it says them itself.
    pub fn fixe(&self) -> Option<((i32, i32), Option<f64>)> {
        match self {
            Self::Fixe { taille, cadence } => Some((*taille, *cadence)),
            _ => None,
        }
    }
}

/// The fields of `hl.monitor` Kinesis reads. The others of the same block
/// are told as without effect.
const CHAMPS_MONITEUR_LUS: &[&str] = &[
    "output",
    "mode",
    "position",
    "scale",
    "transform",
    "vrr",
    "bitdepth",
    "cm",
    "disabled",
    "mirror",
    "reserved",
    "reserved_area",
];

/// `hl.monitor({ output = "DP-5", ... })`: the rule of one screen. The
/// shapes were checked already, the way `kinesis check` does it; the rule
/// of an output replaces the one of before.
pub fn monitor_for(appel: &Appel) -> Lu<RegleMoniteur> {
    let table = appel.arguments.first().unwrap_or(&Valeur::Rien);
    let texte = |champ: &str| {
        table
            .field(champ)
            .and_then(Valeur::as_text)
            .map(str::to_owned)
    };
    let place = match texte("position") {
        None => None,
        Some(place) if place.is_empty() || place.starts_with("auto") => None,
        Some(place) => match place.split_once('x') {
            Some((x, y)) => match (x.trim().parse(), y.trim().parse()) {
                (Ok(x), Ok(y)) => Some((x, y)),
                _ => return fault(format!("position : « {place} » n'est pas comprise")),
            },
            None => return fault(format!("position : « {place} » n'est pas comprise")),
        },
    };
    let transform = number(table.field("transform")).map(|valeur| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let entier = valeur as u32;
        entier
    });
    let reserve = table
        .field("reserved")
        .or_else(|| table.field("reserved_area"))
        .map(|marges| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cotes = ["top", "right", "bottom", "left"].map(|cote| {
                number(marges.field(cote)).unwrap_or_else(|| number(Some(marges)).unwrap_or(0.0))
                    as i32
            });
            cotes
        });
    Ok(RegleMoniteur {
        nom: texte("output").unwrap_or_default(),
        mode: texte("mode")
            .map(|mode| ModeEcran::parse(&mode))
            .transpose()?,
        place,
        echelle: table.field("scale").map(|echelle| match echelle.as_text() {
            Some("auto" | "") => None,
            _ => number(Some(echelle)),
        }),
        transform,
        vrr: number(table.field("vrr")).and_then(|vrr| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let vrr = vrr as i8;
            (vrr >= 0).then_some(vrr)
        }),
        dix_bits: number(table.field("bitdepth")).map(|bits| bits == 10.0),
        couleur: table
            .field("cm")
            .and_then(Valeur::as_text)
            .and_then(Cm::from_name),
        desactive: is_true(table, "disabled"),
        miroir: texte("mirror").filter(|nom| !nom.is_empty()),
        reserve,
        sans_effet: kinesis_config::flat_keys(table)
            .into_iter()
            .map(|(cle, _)| cle)
            .filter(|cle| !CHAMPS_MONITEUR_LUS.contains(&cle.as_str()))
            .collect(),
    })
}

/// A gap, the same on each side.
fn gap(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let cotes: Vec<f64> = match valeur {
        Valeur::Texte(texte) => texte
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect(),
        Valeur::Table(_) => ["top", "right", "bottom", "left"]
            .map(|cote| number(valeur.field(cote)).unwrap_or(0.0))
            .to_vec(),
        _ => number(Some(valeur)).into_iter().collect(),
    };
    match cotes.split_first() {
        None => fault(format!("{cle} : un nombre de pixels est attendu")),
        #[allow(clippy::cast_possible_truncation)]
        Some((premier, autres)) if autres.iter().all(|c| c == premier) => {
            Ok(json!(premier.round() as i64))
        }
        Some(_) => Err(Refus::PlusTard("REN-1")),
    }
}

/// A color of Hyprland, without its transparency; of a gradient, the first.
pub fn color(cle: &str, valeur: &Valeur) -> Lu<Json> {
    color_and_alpha(cle, valeur).map(|(rvb, _)| json!(format!("#{rvb}")))
}

/// A color of Hyprland, keeping its transparency: Hyprland writes the alpha
/// first (`aarrggbb`), Kinesis keeps it last (`#rrggbbaa`). None, the alpha
/// is full.
fn color_alpha(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let (rvb, alpha) = color_and_alpha(cle, valeur)?;
    let alpha = alpha.unwrap_or(*b"ff");
    Ok(json!(format!(
        "#{rvb}{}",
        std::str::from_utf8(&alpha).unwrap_or("ff")
    )))
}

/// The colors of a border, and their angle.
fn gradient(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let Some(Valeur::Table(couleurs)) = valeur.field("colors") else {
        return color_alpha(cle, valeur);
    };
    let couleurs = couleurs
        .iter()
        .map(|(_, couleur)| color_alpha(cle, couleur))
        .collect::<Lu<Vec<_>>>()?;
    let ecrit = json!({
        "colors": couleurs,
        "angle": number(valeur.field("angle")).unwrap_or_default(),
    });
    // Written the way the settings write it, to be recognized there.
    match serde_json::from_value::<crate::reglages::Degrade>(ecrit) {
        Ok(degrade) => Ok(json!(degrade)),
        Err(cause) => fault(format!("{cle} : {cause}")),
    }
}

/// The digits of a color of Hyprland, in the order `rrggbb`, and its alpha
/// when it carried one.
fn color_and_alpha(cle: &str, valeur: &Valeur) -> Lu<(String, Option<[u8; 2]>)> {
    let premiere = match valeur.field("colors") {
        Some(couleurs) => match couleurs {
            Valeur::Table(paires) => paires.first().map(|(_, couleur)| couleur),
            _ => None,
        },
        None => Some(valeur),
    };
    let texte = match premiere {
        Some(Valeur::Texte(texte)) => match texte.parse::<u32>() {
            Ok(entier) => format!("0x{entier:x}"),
            Err(_) => texte.trim().to_owned(),
        },
        Some(Valeur::Entier(entier)) => format!("0x{entier:x}"),
        _ => String::new(),
    };
    let dans = |nom: &str| texte.strip_prefix(nom)?.strip_suffix(')');
    let dans_une = dans("rgba(")
        .map(|contenu| (contenu, true))
        .or_else(|| dans("rgb(").map(|contenu| (contenu, false)));
    let couleur = if let Some((contenu, avec_alpha)) = dans_une {
        let parts: Vec<&str> = contenu.split(',').collect();
        if parts.len() > 1 {
            // `rgba(255, 0, 128, 0.5)`.
            let nombres: Option<Vec<u8>> = parts
                .iter()
                .take(3)
                .map(|n| n.trim().parse().ok())
                .collect();
            let alpha = parts.get(3).and_then(|n| alpha_byte(n.trim()));
            let Some(nombres) = nombres else {
                return fault(format!("{cle} : couleur invalide « {texte} »"));
            };
            Some((
                nombres
                    .iter()
                    .map(|n| format!("{n:02x}"))
                    .collect::<String>(),
                alpha,
            ))
        } else {
            // `rgba(ffb86cff)` : the alpha comes last, with `rgba()` only.
            let (rvb, alpha) = if avec_alpha {
                contenu.split_at(contenu.len().saturating_sub(2))
            } else {
                (contenu, "")
            };
            let alpha = alpha_byte_hex(alpha);
            hex_double(rvb).map(|rvb| (rvb, alpha))
        }
    } else if let Some(rvb) = texte.strip_prefix('#') {
        // `#f00` is worth `#ff0000`.
        match rvb.len() {
            3 => Some((rvb.chars().flat_map(|c| [c, c]).collect::<String>(), None)),
            6 => Some((rvb.to_owned(), None)),
            8 => Some((rvb[..6].to_owned(), alpha_byte_hex(&rvb[6..]))),
            _ => None,
        }
    } else if let Some(argb) = texte.strip_prefix("0x") {
        let argb = format!("{argb:0>8}");
        argb.get(..2)
            .zip(argb.get(2..))
            .map(|(alpha, rvb)| (rvb.to_owned(), alpha_byte_hex(alpha)))
    } else {
        None
    };
    let Some((rvb, alpha)) = couleur else {
        return fault(format!("{cle} : couleur invalide « {texte} »"));
    };
    if !rvb.chars().all(|c| c.is_ascii_hexdigit()) {
        return fault(format!("{cle} : couleur invalide « {texte} »"));
    }
    Ok((rvb, alpha))
}

/// Two hexadecimal digits, the alpha of a color.
fn alpha_byte_hex(texte: &str) -> Option<[u8; 2]> {
    let octets = texte.as_bytes();
    (texte.len() == 2 && octets.iter().all(|c| c.is_ascii_hexdigit()))
        .then(|| [octets[0], octets[1]])
}

/// An alpha written as a number from 0 to 1.
fn alpha_byte(texte: &str) -> Option<[u8; 2]> {
    let reel = texte.parse::<f64>().ok()?;
    let byte = (reel.clamp(0.0, 1.0) * 255.0).round() as u8;
    let ecrit = format!("{byte:02x}");
    let octets = ecrit.as_bytes();
    Some([octets[0], octets[1]])
}

/// A hexa string of odd length is not one: doubled digits only.
fn hex_double(texte: &str) -> Option<String> {
    match texte.len() {
        3 => Some(texte.chars().flat_map(|c| [c, c]).collect()),
        6 => Some(texte.to_owned()),
        _ => None,
    }
}

/// A shadow offset: one number, or `x y`.
fn offset(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let cotes: Vec<i64> = match valeur {
        Valeur::Texte(texte) => texte
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect(),
        Valeur::Table(_) => ["x", "y"]
            .map(|cote| {
                number(valeur.field(cote))
                    .map(|n| n.round() as i64)
                    .unwrap_or(0)
            })
            .to_vec(),
        _ => number(Some(valeur))
            .map(|n| n.round() as i64)
            .into_iter()
            .collect(),
    };
    match cotes[..] {
        [un] => Ok(json!([un, 0])),
        [x, y] => Ok(json!([x, y])),
        _ => fault(format!("{cle} : un décalage `x y` est attendu")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_couleurs_d_hyprland() {
        for (ecrite, attendue) in [
            ("rgba(ffb86cff)", "#ffb86c"),
            ("rgb(454158)", "#454158"),
            ("rgba(255, 0, 128, 0.5)", "#ff0080"),
            ("0xee33ccff", "#33ccff"),
        ] {
            assert_eq!(color("c", &ecrite.into()), Ok(json!(attendue)));
        }
        let degrade = Valeur::from_fields([
            (
                "colors",
                Valeur::list(["rgb(010203)".into(), "rgb(040506)".into()]),
            ),
            ("angle", 45.into()),
        ]);
        assert_eq!(color("c", &degrade), Ok(json!("#010203")));
        assert!(color("c", &"rouge".into()).is_err());
        assert!(color("c", &"rgb(éé12)".into()).is_err());
    }

    /// The colors of the shadows: the alpha survives, Hyprland writes it
    /// last (`rrggbbaa`), Kinesis keeps it last.
    #[test]
    fn les_couleurs_avec_alpha() {
        for (ecrite, attendue) in [
            ("rgba(1a1a1aee)", "#1a1a1aee"),
            ("rgb(1a1a1a)", "#1a1a1aff"),
            ("#1a1a1aee", "#1a1a1aee"),
            ("#1a1a1a", "#1a1a1aff"),
            ("rgba(26, 26, 26, 0.93)", "#1a1a1aed"),
            ("0xee1a1a1a", "#1a1a1aee"),
        ] {
            assert_eq!(
                color_alpha("c", &ecrite.into()),
                Ok(json!(attendue)),
                "{ecrite}"
            );
        }
        let pose = setting_for("decoration.shadow.color", &"rgba(1a1a1aee)".into()).unwrap();
        assert_eq!(pose, Some(("decoration.shadow.color", json!("#1a1a1aee"))));
    }

    /// The offset of a shadow: one number, or `x y`.
    #[test]
    fn les_decalages_d_ombre() {
        for (ecrit, attendu) in [("3", json!([3, 0])), ("2 -2", json!([2, -2]))] {
            assert_eq!(
                setting_for("decoration.shadow.offset", &ecrit.into()),
                Ok(Some(("decoration.shadow.offset", attendu))),
                "{ecrit}"
            );
        }
    }

    #[test]
    fn les_ecrans_designes() {
        for (ecrit, lu) in [
            ("3", Ok(Lieu::Numero(3))),
            ("+1", Ok(Lieu::Relatif(1))),
            ("r-2", Ok(Lieu::Relatif(-2))),
            ("e+1", Ok(Lieu::Occupe(1))),
            ("previous", Ok(Lieu::Precedent)),
            ("empty", Ok(Lieu::Vide)),
            ("special:magic", Ok(Lieu::Special("magic".into()))),
            ("special", Ok(Lieu::Special("special".into()))),
            ("name:web", Ok(Lieu::Nomme("web".into()))),
            ("web", Ok(Lieu::Nomme("web".into()))),
        ] {
            assert_eq!(Lieu::parse(&ecrit.into()), lu, "{ecrit}");
        }
        assert!(Lieu::parse(&"0".into()).is_err());
    }

    /// A translated key is a key of Hyprland, and leads to a real setting.
    #[test]
    fn chaque_cle_traduite_existe_des_deux_cotes() {
        let reglages = crate::reglages::Reglages::default();
        for (cle, reglage, _) in REGLAGES {
            assert!(kinesis_config::is_known_key(cle), "{cle}");
            assert!(reglages.read(reglage).is_ok(), "{reglage}");
        }
        for (prefixe, _) in CLES {
            let connue = kinesis_config::settings().any(|(cle, _)| cle.starts_with(prefixe));
            assert!(connue, "{prefixe}");
        }
    }

    /// An `hl.monitor` call: the fields of the real configuration read,
    /// the named requests understood, and what nothing reads yet told.
    #[test]
    fn les_regles_de_moniteur_se_lisent() {
        let appel = |table: Valeur| Appel {
            numero: 1,
            nom: "hl.monitor".into(),
            sur: None,
            arguments: vec![table],
            fichier: "test.lua".into(),
            ligne: 1,
        };
        let regle = monitor_for(&appel(Valeur::from_fields([
            ("output", "DP-5".into()),
            ("mode", "2560x1440@59.95".into()),
            ("position", "2560x-560".into()),
            ("scale", 1.6.into()),
            ("transform", 1.into()),
            ("vrr", 2.into()),
        ])))
        .unwrap();
        assert_eq!(regle.nom, "DP-5");
        assert_eq!(
            regle.mode,
            Some(ModeEcran::Fixe {
                taille: (2560, 1440),
                cadence: Some(59.95),
            })
        );
        assert_eq!(regle.place, Some((2560, -560)));
        assert_eq!(regle.echelle, Some(Some(1.6)));
        assert_eq!(regle.transform, Some(1));
        assert_eq!(regle.vrr, Some(2));
        assert!(regle.sans_effet.is_empty(), "{:?}", regle.sans_effet);

        // The named requests, and the fields nothing reads yet: told, the
        // way the fields of `hl.device` are.
        let regle = monitor_for(&appel(Valeur::from_fields([
            ("output", "".into()),
            ("mode", "preferred".into()),
            ("position", "auto".into()),
            ("scale", "auto".into()),
            ("bitdepth", 10.into()),
            ("cm", "hdr".into()),
            ("disabled", true.into()),
            ("mirror", "DP-4".into()),
            ("sdrbrightness", 1.2.into()),
        ])))
        .unwrap();
        assert_eq!(regle.nom, "");
        assert_eq!(regle.mode, Some(ModeEcran::Demande("preferred")));
        assert_eq!(regle.place, None);
        assert_eq!(regle.echelle, Some(None));
        assert_eq!(regle.dix_bits, Some(true));
        assert_eq!(regle.couleur, Some(Cm::Hdr));
        assert_eq!(regle.desactive, Some(true));
        assert_eq!(regle.miroir.as_deref(), Some("DP-4"));
        assert_eq!(regle.sans_effet, ["sdrbrightness"]);

        // A mode or a place that is not one: said.
        assert!(
            monitor_for(&appel(Valeur::from_fields([
                ("output", "DP-5".into()),
                ("mode", "1920".into()),
            ])))
            .is_err()
        );
        assert!(
            monitor_for(&appel(Valeur::from_fields([
                ("output", "DP-5".into()),
                ("position", "gauche".into()),
            ])))
            .is_err()
        );
    }

    /// A monitor designated by an action: `current`, a side, so many
    /// further, a number or a name, the way Hyprland reads them.
    #[test]
    fn les_moniteurs_designes() {
        for (ecrit, lu) in [
            ("current", Moniteur::Actuel),
            ("left", Moniteur::Cote(Sens::Gauche)),
            ("l", Moniteur::Cote(Sens::Gauche)),
            ("up", Moniteur::Cote(Sens::Haut)),
            ("+1", Moniteur::Relatif(1)),
            ("-2", Moniteur::Relatif(-2)),
            ("0", Moniteur::Numero(0)),
            ("3", Moniteur::Numero(3)),
            ("HDMI-A-2", Moniteur::Nomme("HDMI-A-2".into())),
        ] {
            assert_eq!(Moniteur::parse(&ecrit.into()), Ok(lu), "{ecrit}");
        }
        assert!(Moniteur::parse(&"".into()).is_err());
        assert!(Moniteur::parse(&Valeur::Rien).is_err());
        assert!(Moniteur::parse(&"+un".into()).is_err());
    }

    /// An `hl.device` call: its name normalized the way Hyprland writes the
    /// evdev names, its fields read, and what Kinesis cannot do is told.
    #[test]
    fn les_regles_d_appareil_se_lisent() {
        let appel = |table: Valeur| Appel {
            numero: 1,
            nom: "hl.device".into(),
            sur: None,
            arguments: vec![table],
            fichier: "test.lua".into(),
            ligne: 1,
        };
        let regle = device_for(&appel(Valeur::from_fields([
            ("name", "QEMU Virtio Keyboard".into()),
            ("kb_layout", "fr".into()),
            ("kb_variant", "bepo".into()),
            ("repeat_rate", 25.into()),
            ("repeat_delay", 300.into()),
            ("numlock_by_default", true.into()),
            ("natural_scroll", true.into()),
            ("sensitivity", 0.5.into()),
            ("scroll_factor", 2.0.into()),
            ("left_handed", true.into()),
            ("flip_x", true.into()),
            ("flip_y", false.into()),
            ("tap_to_click", false.into()),
            ("accel_profile", "flat".into()),
            ("enabled", true.into()),
            ("keybinds", false.into()),
        ])))
        .unwrap();
        assert_eq!(regle.nom, "qemu-virtio-keyboard");
        assert_eq!(regle.disposition.as_deref(), Some("fr"));
        assert_eq!(regle.variante.as_deref(), Some("bepo"));
        assert_eq!(regle.cadence, Some(25));
        assert_eq!(regle.delai, Some(300));
        assert_eq!(regle.verr_num, Some(true));
        assert_eq!(regle.molette_naturelle, Some(true));
        assert_eq!(regle.sensibilite, Some(0.5));
        assert_eq!(regle.facteur_molette, Some(2.0));
        assert_eq!(regle.main_gauche, Some(true));
        assert_eq!(regle.axe_x_inverse, Some(true));
        assert_eq!(regle.axe_y_inverse, Some(false));
        assert_eq!(regle.tap, Some(false));
        assert_eq!(regle.acceleration.as_deref(), Some("flat"));
        assert_eq!(regle.active, Some(true));
        assert_eq!(regle.raccourcis, Some(false));
        assert!(regle.sans_effet.is_empty(), "{:?}", regle.sans_effet);

        // What Hyprland accepts and the raw reading cannot: told, not
        // swallowed.
        let regle = device_for(&appel(Valeur::from_fields([
            ("name", "at-translated-set-2-keyboard".into()),
            ("tap_and_drag", true.into()),
            ("scroll_method", "two-finger".into()),
            ("output", "eDP-1".into()),
        ])))
        .unwrap();
        assert_eq!(regle.nom, "at-translated-set-2-keyboard");
        assert_eq!(
            regle.sans_effet,
            ["tap_and_drag", "scroll_method", "output"]
        );
        assert!(regle.disposition.is_none());
        assert_eq!(regle.active, None);
    }
}
