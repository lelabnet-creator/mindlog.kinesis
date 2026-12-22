//! What the `hl.*` calls ask, translated without doing anything.
//!
//! The same translation serves the compositor and `kinesis check`: what the
//! one applies and what the other announces cannot differ.

use kinesis_config::{Appel, Valeur};
use kinesis_core::{Plein, Sens};
use serde_json::{Value as Json, json};

use crate::regles::{self, Attentes, Effet};

/// Why a call is not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    /// The configuration is wrong.
    Faute(String),
    /// Kinesis cannot do it yet; this ticket will bring it.
    PlusTard(&'static str),
}

pub type Lu<T> = Result<T, Refus>;

/// A gesture of the compositor.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Rien,
    /// A function of the configuration.
    Fonction(u64),
    Naviguer(Sens),
    Aller(Lieu),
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
    /// Gives this name to a screen, or this number.
    Nommer(Lieu, String),
    Renumeroter(Lieu, u32),
    Fermer(Cible),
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
    Centrer,
    /// A message to the tiling.
    Ranger(String),
    /// A command line, for `sh`, and what applies to its windows.
    Lancer(String, Vec<(String, Effet)>),
    /// The sub-mode of shortcuts; empty, we leave it.
    SousMode(String),
    Recharger,
    Quitter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prise {
    Fenetre,
    Coin,
    Vue,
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
    Precedent,
    /// The first one without a window.
    Vide,
    Nomme(String),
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

    fn parse(table: &Valeur) -> Lu<Self> {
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
        if texte.starts_with("special") {
            return Err(Refus::PlusTard("FEN-3"));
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

impl Action {
    /// What a shortcut, a `hl.dispatch` or a timer does.
    pub fn from_value(valeur: Option<&Valeur>) -> Lu<Self> {
        match valeur {
            Some(Valeur::Fonction(numero)) => Ok(Self::Fonction(*numero)),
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
            | Self::Centrer => match Cible::parse(premier)? {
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
            "reload_config" => Self::Recharger,
            "exec_cmd" | "exec_raw" => Self::Lancer(
                texte()?,
                match appel.arguments.get(1) {
                    Some(regles @ Valeur::Table(_)) => regles::effects_from(regles, attentes)?,
                    _ => Vec::new(),
                },
            ),
            "layout" => Self::Ranger(texte()?),
            "submap" => Self::SousMode(match texte()?.as_str() {
                "reset" => String::new(),
                nom => nom.to_owned(),
            }),
            "pan" => Self::Prendre(Prise::Vue),
            "focus" => {
                if let Some(sens) = direction(premier)? {
                    Self::Naviguer(sens)
                } else if let Some(lieu) = premier.field("workspace") {
                    Self::Aller(Lieu::parse(lieu)?)
                } else if premier.field("window").is_some() {
                    Self::Activer(Cible::parse(premier)?)
                } else if premier.field("monitor").is_some() {
                    return Err(Refus::PlusTard("AFF-2"));
                } else if ["last", "urgent_or_last"]
                    .iter()
                    .any(|n| premier.field(n).is_some())
                {
                    // No window is urgent yet (PRO-1).
                    Self::Revenir
                } else {
                    return fault(
                        "un de ces champs est attendu : direction, workspace, monitor, window, \
                         urgent_or_last, last",
                    );
                }
            }
            "window.close" => Self::Fermer(Cible::parse(premier)?),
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
                } else if premier.field("monitor").is_some() {
                    return Err(Refus::PlusTard("AFF-2"));
                } else if ["into_group", "out_of_group", "into_or_create_group"]
                    .iter()
                    .any(|n| premier.field(n).is_some())
                {
                    return Err(Refus::PlusTard("FEN-3"));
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
            _ => return Err(Refus::PlusTard(ticket_for(nom, ACTIONS))),
        })
    }
}

/// The ticket of the first fitting prefix.
fn ticket_for(nom: &str, tickets: &[(&str, &'static str)]) -> &'static str {
    let trouve = tickets.iter().find(|(prefixe, _)| nom.starts_with(prefixe));
    trouve.map_or("PAR-1", |(_, ticket)| ticket)
}

const ACTIONS: &[(&str, &str)] = &[
    ("group", "FEN-3"),
    ("workspace.toggle_special", "FEN-3"),
    ("workspace.swap_monitors", "AFF-2"),
    ("workspace.move", "AFF-2"),
    ("window.deny_from_group", "FEN-3"),
    ("window", "PAR-1"),
    ("cursor", "ENT-1"),
    ("dpms", "AFF-1"),
    ("event", "IPC-2"),
    ("global", "ENT-3"),
    ("pass", "ENT-3"),
    ("send", "ENT-3"),
    ("release_input", "ENT-3"),
    ("force_idle", "PRO-1"),
];

/// Which ticket a call that is not an action will bring.
pub fn call_ticket(nom: &str) -> &'static str {
    ticket_for(
        nom,
        &[
            ("hl.get_layers", "PRO-1"),
            ("hl.monitor", "AFF-2"),
            ("hl.gesture", "ENT-1"),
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
    Couleur,
    Ecart,
    /// `dwindle.force_split`.
    Cote,
    Suivi,
}

const REGLAGES: &[(&str, &str, Passage)] = &[
    ("general.gaps_in", "fenetres.entre", Passage::Ecart),
    ("general.gaps_out", "fenetres.autour", Passage::Ecart),
    ("general.border_size", "fenetres.bordure", Passage::Tel),
    ("general.layout", "fenetres.rangement", Passage::Tel),
    (
        "general.col.active_border",
        "fenetres.active",
        Passage::Couleur,
    ),
    (
        "general.col.inactive_border",
        "fenetres.inactive",
        Passage::Couleur,
    ),
    (
        "dwindle.preserve_split",
        "dwindle.garder_sens",
        Passage::Logique,
    ),
    (
        "dwindle.smart_split",
        "dwindle.partage_fin",
        Passage::Logique,
    ),
    (
        "dwindle.smart_resizing",
        "dwindle.redimension_fine",
        Passage::Logique,
    ),
    (
        "dwindle.permanent_direction_override",
        "dwindle.direction_durable",
        Passage::Logique,
    ),
    (
        "dwindle.split_bias",
        "dwindle.part_a_la_nouvelle",
        Passage::Logique,
    ),
    ("dwindle.force_split", "dwindle.cote", Passage::Cote),
    (
        "dwindle.split_width_multiplier",
        "dwindle.forme",
        Passage::Tel,
    ),
    ("dwindle.default_split_ratio", "dwindle.part", Passage::Tel),
    ("master.mfact", "maitre.part", Passage::Tel),
    ("master.new_status", "maitre.nouvelle", Passage::Tel),
    (
        "master.new_on_active",
        "maitre.pres_de_l_active",
        Passage::Tel,
    ),
    ("master.new_on_top", "maitre.en_tete", Passage::Logique),
    ("master.orientation", "maitre.orientation", Passage::Tel),
    (
        "master.slave_count_for_center_master",
        "maitre.pile_pour_centrer",
        Passage::Tel,
    ),
    (
        "master.center_master_fallback",
        "maitre.a_defaut_de_centre",
        Passage::Tel,
    ),
    (
        "master.center_ignores_reserved",
        "maitre.centre_sur_l_ecran",
        Passage::Logique,
    ),
    (
        "master.smart_resizing",
        "maitre.redimension_fine",
        Passage::Logique,
    ),
    (
        "master.allow_small_split",
        "maitre.petites_parts",
        Passage::Logique,
    ),
    (
        "master.always_keep_position",
        "maitre.garder_place",
        Passage::Logique,
    ),
    (
        "master.focus_master_on_close",
        "maitre.activer_maitre",
        Passage::Logique,
    ),
    ("input.kb_layout", "clavier.disposition", Passage::Tel),
    ("input.kb_variant", "clavier.variante", Passage::Tel),
    ("input.kb_model", "clavier.modele", Passage::Tel),
    ("input.kb_options", "clavier.options", Passage::Tel),
    ("input.kb_rules", "clavier.regles", Passage::Tel),
    ("input.repeat_rate", "clavier.cadence", Passage::Tel),
    ("input.repeat_delay", "clavier.delai", Passage::Tel),
    (
        "input.numlock_by_default",
        "clavier.verr_num",
        Passage::Logique,
    ),
    ("input.follow_mouse", "souris.suivre", Passage::Suivi),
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
    ("general.allow_tearing", "AFF-5"),
    ("misc.vrr", "AFF-5"),
    ("render.cm", "AFF-6"),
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
    ("group.", "FEN-3"),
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
        (Passage::Tel, _) if *reglage == "fenetres.rangement" => match valeur.as_text() {
            Some("dwindle" | "master") => tel()?,
            _ => return Err(Refus::PlusTard("RAN-2")),
        },
        (Passage::Tel, _) => tel()?,
        (Passage::Logique, Valeur::Entier(entier)) => json!(*entier != 0),
        (Passage::Logique, _) => tel()?,
        (Passage::Cote, Valeur::Entier(cote @ 0..=2)) => {
            json!(["souris", "avant", "apres"][usize::try_from(*cote).unwrap_or(0)])
        }
        (Passage::Suivi, Valeur::Entier(0) | Valeur::Logique(false)) => json!(false),
        (Passage::Suivi, Valeur::Entier(1) | Valeur::Logique(true)) => json!(true),
        (Passage::Suivi, Valeur::Entier(_)) => return Err(Refus::PlusTard("ENT-1")),
        (Passage::Ecart, _) => gap(cle, valeur)?,
        (Passage::Couleur, _) => color(cle, valeur)?,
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
            Some("avant") => 1.into(),
            Some("apres") => 2.into(),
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
    let chiffres = if let Some(contenu) = dans("rgba(").or_else(|| dans("rgb(")) {
        if contenu.contains(',') {
            let nombres = contenu.split(',').take(3);
            let nombres: Option<Vec<u8>> = nombres.map(|n| n.trim().parse().ok()).collect();
            nombres.map(|n| n.iter().map(|n| format!("{n:02x}")).collect::<String>())
        } else {
            contenu.get(..6).map(str::to_owned)
        }
    } else if let Some(rvb) = texte.strip_prefix('#') {
        // `#f00` is worth `#ff0000`.
        match rvb.len() {
            3 => Some(rvb.chars().flat_map(|c| [c, c]).collect()),
            _ => rvb.get(..6).map(str::to_owned),
        }
    } else if let Some(argb) = texte.strip_prefix("0x") {
        let argb = format!("{argb:0>8}");
        argb.get(argb.len() - 6..).map(str::to_owned)
    } else {
        None
    };
    match chiffres {
        Some(chiffres) if chiffres.chars().all(|c| c.is_ascii_hexdigit()) => {
            Ok(json!(format!("#{chiffres}")))
        }
        _ => fault(format!("{cle} : couleur invalide « {texte} »")),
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

    #[test]
    fn les_ecrans_designes() {
        for (ecrit, lu) in [
            ("3", Ok(Lieu::Numero(3))),
            ("+1", Ok(Lieu::Relatif(1))),
            ("r-2", Ok(Lieu::Relatif(-2))),
            ("e+1", Ok(Lieu::Occupe(1))),
            ("previous", Ok(Lieu::Precedent)),
            ("empty", Ok(Lieu::Vide)),
            ("special:magic", Err(Refus::PlusTard("FEN-3"))),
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
}
