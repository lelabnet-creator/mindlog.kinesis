//! Ce que demandent les appels `hl.*`, traduit sans rien faire.
//!
//! La même traduction sert au compositeur et à `kinesis check` : ce que
//! l'un applique et ce que l'autre annonce ne peuvent pas différer.

use kinesis_config::{Appel, Valeur};
use kinesis_core::{Plein, Sens};
use serde_json::{Value as Json, json};

use crate::regles::{self, Attentes, Effet};

/// Pourquoi un appel n'est pas appliqué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    /// La configuration se trompe.
    Faute(String),
    /// Kinesis ne sait pas encore le faire ; ce ticket l'apportera.
    PlusTard(&'static str),
}

pub type Lu<T> = Result<T, Refus>;

/// Un geste du compositeur.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Rien,
    /// Une fonction de la configuration.
    Fonction(u64),
    Naviguer(Sens),
    Aller(Lieu),
    Activer(Cible),
    Deplacer(Sens),
    Echanger(Sens),
    /// Avec la suivante ou la précédente, dans l'ordre d'ouverture.
    EchangerLaSuivante(bool),
    EchangerAvec(Cible),
    /// Active la suivante ou la précédente ; `rangees` choisit lesquelles.
    Cycler {
        avant: bool,
        rangees: Option<bool>,
    },
    Envoyer {
        cible: Cible,
        lieu: Lieu,
        suivre: bool,
    },
    /// Déplace une flottante, de tant ou jusque-là.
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
    /// Tant que le bouton est tenu : déplacer la fenêtre, tirer son coin, ou
    /// faire glisser la vue.
    Prendre(Prise),
    /// Fait ce geste, qui ne vaut que pour l'active, sur une autre fenêtre.
    Sur(Cible, Box<Action>),
    /// Retourne à la fenêtre active d'avant.
    Revenir,
    /// Donne ce nom à un écran, ou ce numéro.
    Nommer(Lieu, String),
    Renumeroter(Lieu, u32),
    Fermer(Cible),
    /// Arrête son programme par ce signal.
    Signaler(Cible, i32),
    /// Met ou ôte une étiquette ; aucune, les ôte toutes.
    Etiqueter(Cible, Option<String>),
    /// Donne à une fenêtre un effet de règle ; aucun, le lui ôte.
    Regler(Cible, String, Option<Effet>),
    Pseudo(Bascule),
    /// Ce qu'on montre, et ce qu'on dit au client.
    EtatPlein(u8, u8, Bascule),
    Lever,
    Flotter(Bascule),
    Couvrir(Plein, Bascule),
    Epingler(Bascule),
    Centrer,
    /// Un message au rangement.
    Ranger(String),
    /// Une ligne de commande, pour `sh`, et ce qui s'applique à ses fenêtres.
    Lancer(String, Vec<(String, Effet)>),
    /// Le sous-mode de raccourcis ; vide, on en sort.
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
    /// Faut-il changer ce qui est ainsi ?
    pub fn change(self, est: bool) -> bool {
        match self {
            Self::Inverser => true,
            Self::Mettre => !est,
            Self::Oter => est,
        }
    }
}

/// Une fenêtre désignée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cible {
    Active,
    Numero(u64),
    /// La première qui répond à cela : `class:kitty`, `floating`…
    Choisie(String),
}

/// Un écran virtuel désigné, comme un espace de travail d'Hyprland.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lieu {
    Numero(u32),
    /// Tant de numéros plus loin, qu'il existe ou non.
    Relatif(i32),
    /// Tant d'écrans plus loin, parmi ceux qui ont une fenêtre.
    Occupe(i32),
    Precedent,
    /// Le premier sans fenêtre.
    Vide,
    Nomme(String),
}

pub fn faute<T>(message: impl Into<String>) -> Lu<T> {
    Err(Refus::Faute(message.into()))
}

pub fn nombre(valeur: Option<&Valeur>) -> Option<f64> {
    match valeur? {
        #[allow(clippy::cast_precision_loss)]
        Valeur::Entier(entier) => Some(*entier as f64),
        Valeur::Nombre(nombre) => Some(*nombre),
        Valeur::Texte(texte) => texte.trim().parse().ok(),
        _ => None,
    }
    .filter(|nombre| nombre.is_finite())
}

fn vrai(table: &Valeur, nom: &str) -> Option<bool> {
    match table.champ(nom)? {
        Valeur::Logique(logique) => Some(*logique),
        _ => None,
    }
}

fn sens(table: &Valeur) -> Lu<Option<Sens>> {
    let Some(valeur) = table.champ("direction") else {
        return Ok(None);
    };
    Ok(Some(match valeur.texte() {
        Some("left" | "l") => Sens::Gauche,
        Some("right" | "r") => Sens::Droite,
        Some("up" | "u" | "t") => Sens::Haut,
        Some("down" | "d" | "b") => Sens::Bas,
        _ => return faute("direction : left, right, up ou down est attendu"),
    }))
}

fn bascule(table: &Valeur) -> Bascule {
    match table.champ("action").and_then(Valeur::texte) {
        Some("set" | "enable" | "on") => Bascule::Mettre,
        Some("unset" | "disable" | "off") => Bascule::Oter,
        _ => Bascule::Inverser,
    }
}

fn plein(table: &Valeur) -> Lu<Plein> {
    match table.champ("mode") {
        None => Ok(Plein::Entier),
        Some(mode) => match mode.texte() {
            Some("fullscreen" | "0") => Ok(Plein::Entier),
            Some("maximized" | "1") => Ok(Plein::Maximise),
            _ => faute("mode : fullscreen ou maximized est attendu"),
        },
    }
}

impl Cible {
    /// L'adresse d'une fenêtre, telle que l'API la donne : longue comme celle
    /// d'un objet, certains programmes comptant ses chiffres.
    pub fn adresse(numero: u64) -> String {
        format!("0x{:x}", ADRESSES + (numero << 8))
    }

    fn numero(adresse: &str) -> Option<u64> {
        let adresse = u64::from_str_radix(adresse, 16).ok()?;
        Some(adresse.checked_sub(ADRESSES)? >> 8)
    }

    fn lire(table: &Valeur) -> Lu<Self> {
        match table.champ("window") {
            None => Ok(Self::Active),
            Some(fenetre) => Self::designee(fenetre),
        }
    }

    pub fn designee(fenetre: &Valeur) -> Lu<Self> {
        let designee = fenetre.champ("address").unwrap_or(fenetre);
        let texte = designee.texte().unwrap_or_default();
        if matches!(texte, "activewindow" | "active" | "") {
            return Ok(Self::Active);
        }
        let adresse = texte.trim_start_matches("address:").strip_prefix("0x");
        Ok(match adresse {
            // Inconnue, elle ne désigne personne : aucune ne porte le numéro 0.
            Some(adresse) => Self::Numero(Self::numero(adresse).unwrap_or(0)),
            None => Self::Choisie(texte.to_owned()),
        })
    }
}

/// D'où partent les adresses des fenêtres.
const ADRESSES: u64 = 0x5555_0000_0000;

impl Lieu {
    pub fn lire(valeur: &Valeur) -> Lu<Self> {
        let objet = ["id", "addressable_name"];
        let objet = objet.iter().find_map(|cle| valeur.champ(cle));
        let texte = match objet.unwrap_or(valeur) {
            Valeur::Entier(numero) => numero.to_string(),
            Valeur::Texte(texte) => texte.clone(),
            _ => return faute("workspace : un numéro ou un nom est attendu"),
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
            Ok(_) => faute(format!("workspace : « {texte} » n'est pas un numéro")),
            Err(_) => match texte.strip_prefix("name:").unwrap_or(&texte) {
                "" => faute("workspace : un nom est attendu"),
                nom => Ok(Self::Nomme(nom.to_owned())),
            },
        }
    }
}

impl Action {
    /// Ce que fait un raccourci, un `hl.dispatch` ou une minuterie.
    pub fn donnee(valeur: Option<&Valeur>) -> Lu<Self> {
        match valeur {
            Some(Valeur::Fonction(numero)) => Ok(Self::Fonction(*numero)),
            Some(Valeur::Appel(appel)) if appel.nom.contains(".dsp.") => Self::lire(appel),
            _ => faute("une action est attendue, comme hl.dsp.window.close(), ou une fonction"),
        }
    }

    /// Une action de `hl.dsp` ou de `kinesis.dsp`.
    pub fn lire(appel: &Appel) -> Lu<Self> {
        Self::lire_et_dire(appel, &mut Attentes::new())
    }

    /// La même, qui dit aussi ce qu'une part de l'action attend encore.
    pub fn lire_et_dire(appel: &Appel, attentes: &mut Attentes) -> Lu<Self> {
        let action = Self::traduire(appel, attentes)?;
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
            | Self::Centrer => match Cible::lire(premier)? {
                Cible::Active => action,
                cible => Self::Sur(cible, Box::new(action)),
            },
            _ => action,
        })
    }

    fn traduire(appel: &Appel, attentes: &mut Attentes) -> Lu<Self> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let texte = || match premier {
            Valeur::Texte(texte) => Ok(texte.clone()),
            _ => faute("un texte est attendu"),
        };
        let coordonnees = || {
            let (x, y) = (nombre(premier.champ("x")), nombre(premier.champ("y")));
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
                    Some(regles @ Valeur::Table(_)) => regles::effets(regles, attentes)?,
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
                if let Some(sens) = sens(premier)? {
                    Self::Naviguer(sens)
                } else if let Some(lieu) = premier.champ("workspace") {
                    Self::Aller(Lieu::lire(lieu)?)
                } else if premier.champ("window").is_some() {
                    Self::Activer(Cible::lire(premier)?)
                } else if premier.champ("monitor").is_some() {
                    return Err(Refus::PlusTard("AFF-2"));
                } else if ["last", "urgent_or_last"]
                    .iter()
                    .any(|n| premier.champ(n).is_some())
                {
                    // Aucune fenêtre n'est encore urgente (PRO-1).
                    Self::Revenir
                } else {
                    return faute(
                        "un de ces champs est attendu : direction, workspace, monitor, window, \
                         urgent_or_last, last",
                    );
                }
            }
            "window.close" => Self::Fermer(Cible::lire(premier)?),
            "window.drag" => Self::Prendre(Prise::Fenetre),
            "window.resize" if appel.arguments.is_empty() => Self::Prendre(Prise::Coin),
            "window.resize" => match coordonnees() {
                Some((x, y)) => {
                    let relatif = vrai(premier, "relative") == Some(true);
                    Self::Redimensionner { x, y, relatif }
                }
                None if premier.champ("keep_aspect_ratio").is_some() => Self::Prendre(Prise::Coin),
                None => return faute("x et y sont attendus, ou aucun argument"),
            },
            "window.move" => {
                if let Some(sens) = sens(premier)? {
                    Self::Deplacer(sens)
                } else if let Some(lieu) = premier.champ("workspace") {
                    Self::Envoyer {
                        cible: Cible::lire(premier)?,
                        lieu: Lieu::lire(lieu)?,
                        suivre: vrai(premier, "follow") != Some(false),
                    }
                } else if let Some((x, y)) = coordonnees() {
                    let relatif = vrai(premier, "relative") == Some(true);
                    Self::Placer { x, y, relatif }
                } else if premier.champ("monitor").is_some() {
                    return Err(Refus::PlusTard("AFF-2"));
                } else if ["into_group", "out_of_group", "into_or_create_group"]
                    .iter()
                    .any(|n| premier.champ(n).is_some())
                {
                    return Err(Refus::PlusTard("FEN-3"));
                } else {
                    return faute(
                        "un de ces champs est attendu : direction, x et y, workspace, monitor, \
                         into_group, out_of_group",
                    );
                }
            }
            "window.swap" => match sens(premier)? {
                Some(sens) => Self::Echanger(sens),
                None if premier.champ("next").is_some() => Self::EchangerLaSuivante(true),
                None if premier.champ("prev").is_some() => Self::EchangerLaSuivante(false),
                None => {
                    let autre = ["target", "with", "other"].iter();
                    match autre.filter_map(|nom| premier.champ(nom)).next() {
                        Some(autre) => Self::EchangerAvec(Cible::designee(autre)?),
                        None => {
                            return faute(
                                "un de ces champs est attendu : direction, target, next, prev",
                            );
                        }
                    }
                }
            },
            "window.cycle_next" => Self::Cycler {
                avant: vrai(premier, "next") != Some(false) && vrai(premier, "prev") != Some(true),
                rangees: match (vrai(premier, "tiled"), vrai(premier, "floating")) {
                    (Some(true), Some(true)) => None,
                    (Some(true), _) => Some(true),
                    (_, Some(true)) => Some(false),
                    _ => None,
                },
            },
            "window.kill" => Self::Signaler(Cible::lire(premier)?, 9),
            "window.signal" => match nombre(premier.champ("signal")) {
                Some(signal) if (1.0..=64.0).contains(&signal) => {
                    Self::Signaler(Cible::lire(premier)?, signal as i32)
                }
                _ => return faute("signal : un numéro de 1 à 64 est attendu"),
            },
            "window.tag" => match premier.champ("tag") {
                Some(Valeur::Texte(mot)) => {
                    Self::Etiqueter(Cible::lire(premier)?, Some(mot.clone()))
                }
                _ => return faute("tag est attendu"),
            },
            "window.clear_tags" => Self::Etiqueter(Cible::lire(premier)?, None),
            "window.set_prop" => {
                let (Some(prop), Some(valeur)) = (
                    premier.champ("prop").and_then(Valeur::texte),
                    premier.champ("value"),
                ) else {
                    return faute("prop et value sont attendus");
                };
                let effet = regles::propriete(prop, valeur)?;
                Self::Regler(Cible::lire(premier)?, prop.to_owned(), effet)
            }
            "window.pseudo" => Self::Pseudo(bascule(premier)),
            "window.fullscreen_state" => {
                let etat = |nom| nombre(premier.champ(nom)).filter(|n| (0.0..=3.0).contains(n));
                let (Some(montre), Some(dit)) = (etat("internal"), etat("client")) else {
                    return faute("internal et client sont attendus, de 0 à 3");
                };
                let bascule = match premier.champ("action").and_then(Valeur::texte) {
                    Some("toggle") => Bascule::Inverser,
                    _ => Bascule::Mettre,
                };
                Self::EtatPlein(montre as u8, dit as u8, bascule)
            }
            "window.bring_to_top" => Self::Lever,
            "window.fullscreen" => Self::Couvrir(plein(premier)?, bascule(premier)),
            "window.float" => Self::Flotter(bascule(premier)),
            "window.pin" => Self::Epingler(bascule(premier)),
            "window.center" => Self::Centrer,
            "workspace.rename" | "workspace.change_id" => {
                let Some(lieu) = premier.champ("workspace") else {
                    return faute("workspace est attendu");
                };
                let lieu = Lieu::lire(lieu)?;
                if nom == "workspace.rename" {
                    let nom = premier.champ("name").and_then(Valeur::texte);
                    Self::Nommer(lieu, nom.unwrap_or_default().to_owned())
                } else {
                    match nombre(premier.champ("id")) {
                        Some(numero) if numero >= 1.0 && numero < f64::from(regles::NOMMES) => {
                            Self::Renumeroter(lieu, numero as u32)
                        }
                        _ => return faute("un numéro d'au moins 1 est attendu"),
                    }
                }
            }
            _ => return Err(Refus::PlusTard(ticket(nom, ACTIONS))),
        })
    }
}

/// Le ticket du premier préfixe qui convient.
fn ticket(nom: &str, tickets: &[(&str, &'static str)]) -> &'static str {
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

/// Quel ticket apportera un appel qui n'est pas une action.
pub fn ticket_d_appel(nom: &str) -> &'static str {
    ticket(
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

/// Comment une clé de `hl.config` devient un réglage de Kinesis.
#[derive(Clone, Copy)]
enum Passage {
    Tel,
    /// `0` et `1` valent faux et vrai.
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

/// Ce qui n'a pas d'objet : Kinesis n'a ni logo, ni nouvelles à annoncer, ni
/// vérification à taire, et dessine lui-même son curseur.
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

/// Le réglage de Kinesis que change cette clé, et sa valeur. Rien si Kinesis
/// fait déjà ce qu'elle demande.
pub fn reglage(cle: &str, valeur: &Valeur) -> Lu<Option<(&'static str, Json)>> {
    if !kinesis_config::cle_connue(cle) {
        return faute(format!("réglage inconnu : {cle}"));
    }
    if SANS_OBJET.iter().any(|connue| cle.starts_with(connue)) {
        return Ok(None);
    }
    let Some((_, reglage, passage)) = REGLAGES.iter().find(|(nom, ..)| *nom == cle) else {
        // Ce qu'on ne sait pas faire est déjà éteint.
        let eteint = match valeur {
            Valeur::Logique(false) | Valeur::Entier(0) => true,
            Valeur::Nombre(nombre) => *nombre == 0.0,
            Valeur::Texte(texte) => texte.is_empty(),
            _ => false,
        };
        return if eteint {
            Ok(None)
        } else {
            Err(Refus::PlusTard(ticket(cle, CLES)))
        };
    };
    let tel = || Json::try_from(valeur).map_err(|erreur| Refus::Faute(format!("{cle} : {erreur}")));
    let json = match (passage, valeur) {
        (Passage::Tel, _) if *reglage == "fenetres.rangement" => match valeur.texte() {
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
        (Passage::Ecart, _) => ecart(cle, valeur)?,
        (Passage::Couleur, _) => couleur(cle, valeur)?,
        _ => return faute(format!("{cle} : valeur inattendue")),
    };
    Ok(Some((reglage, json)))
}

/// L'inverse de [`reglage`] : ce qu'il aurait fallu écrire dans `hl.config`.
pub fn rendre_un_reglage(cle: &str, valeur: &Valeur) -> Valeur {
    let passage = REGLAGES.iter().find(|(nom, ..)| *nom == cle).map(|r| r.2);
    match (passage, valeur) {
        (Some(Passage::Cote), _) => match valeur.texte() {
            Some("avant") => 1.into(),
            Some("apres") => 2.into(),
            _ => 0.into(),
        },
        (Some(Passage::Suivi), Valeur::Logique(suit)) => i64::from(*suit).into(),
        _ => valeur.clone(),
    }
}

/// La valeur d'une clé de `hl.config`, si Kinesis la règle.
pub fn reglage_de(cle: &str) -> Option<&'static str> {
    REGLAGES.iter().find(|(nom, ..)| *nom == cle).map(|r| r.1)
}

/// Un écart, le même de chaque côté.
fn ecart(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let cotes: Vec<f64> = match valeur {
        Valeur::Texte(texte) => texte
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect(),
        Valeur::Table(_) => ["top", "right", "bottom", "left"]
            .map(|cote| nombre(valeur.champ(cote)).unwrap_or(0.0))
            .to_vec(),
        _ => nombre(Some(valeur)).into_iter().collect(),
    };
    match cotes.split_first() {
        None => faute(format!("{cle} : un nombre de pixels est attendu")),
        #[allow(clippy::cast_possible_truncation)]
        Some((premier, autres)) if autres.iter().all(|c| c == premier) => {
            Ok(json!(premier.round() as i64))
        }
        Some(_) => Err(Refus::PlusTard("REN-1")),
    }
}

/// Une couleur d'Hyprland, sans sa transparence ; d'un dégradé, la première.
pub fn couleur(cle: &str, valeur: &Valeur) -> Lu<Json> {
    let premiere = match valeur.champ("colors") {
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
        // `#f00` vaut `#ff0000`.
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
        _ => faute(format!("{cle} : couleur invalide « {texte} »")),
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
            assert_eq!(couleur("c", &ecrite.into()), Ok(json!(attendue)));
        }
        let degrade = Valeur::champs([
            (
                "colors",
                Valeur::suite(["rgb(010203)".into(), "rgb(040506)".into()]),
            ),
            ("angle", 45.into()),
        ]);
        assert_eq!(couleur("c", &degrade), Ok(json!("#010203")));
        assert!(couleur("c", &"rouge".into()).is_err());
        assert!(couleur("c", &"rgb(éé12)".into()).is_err());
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
            assert_eq!(Lieu::lire(&ecrit.into()), lu, "{ecrit}");
        }
        assert!(Lieu::lire(&"0".into()).is_err());
    }

    /// Une clé traduite est une clé d'Hyprland, et mène à un vrai réglage.
    #[test]
    fn chaque_cle_traduite_existe_des_deux_cotes() {
        let reglages = crate::reglages::Reglages::default();
        for (cle, reglage, _) in REGLAGES {
            assert!(kinesis_config::cle_connue(cle), "{cle}");
            assert!(reglages.lire(reglage).is_ok(), "{reglage}");
        }
        for (prefixe, _) in CLES {
            let connue = kinesis_config::reglages().any(|(cle, _)| cle.starts_with(prefixe));
            assert!(connue, "{prefixe}");
        }
    }
}
