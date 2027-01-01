//! The window and screen rules: `hl.window_rule`, `hl.workspace_rule`.
//!
//! They are read and judged like in Hyprland: the last one that fits wins,
//! effect by effect, and a rule named twice completes itself.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use kinesis_config::Valeur;
use kinesis_core::tuiles::{Orientation, Rangement, Regles as Reglage};
use kinesis_core::univers::{AU_PLUS, Forme, Univers};
use kinesis_core::{Ancre, Marges, Plein};
use regex::Regex;
use serde_json::Value as Json;
use tracing::warn;

use crate::hl::{self, Lieu, Lu, Refus, fault};
use crate::reglages::Couleur;
use kinesis_core::tuiles::SensBande;

/// Two numbers to compute, like `monitor_w*0.5 200`.
pub type Paire = [String; 2];

/// What a rule does to a window.
#[derive(Debug, Clone, PartialEq)]
pub enum Effet {
    Flotter(bool),
    Couvrir(bool),
    Maximiser(bool),
    /// What Kinesis shows, and what it tells the client.
    EtatPlein(u8, u8),
    Epingler(bool),
    /// Pinned to the view or to the plan (DRI-7).
    Ancrer(Ancre),
    Centrer(bool),
    Pseudo(bool),
    Taille(Paire),
    Position(Paire),
    Mini(Paire),
    Maxi(Paire),
    /// The screen to open on, and whether to stay where we are. Nothing: here.
    Ecran(Option<(Lieu, bool)>),
    SansActivation(bool),
    /// `focus_on_activate`: it gets the keyboard when it asks for it.
    SurDemande(bool),
    SansClavier(bool),
    SansSurvol(bool),
    Bordure(f64),
    /// Active, then inactive.
    Teintes(Vec<Couleur>),
    Opacite([f32; 3]),
    Decorer(bool),
    Taire(Vec<String>),
    Garder(Duration),
    Etiqueter(String),
    /// The asynchronous page flips the window may ask for, rule in hand
    /// (AFF-5). It wins over the client's own wish by `tearing-control`.
    Immediate(bool),
    /// The variable refresh rate this window never arms on its screen,
    /// whatever the mode of the settings (AFF-5).
    SansVrr(bool),
    /// What a `group` rule asks: open grouped, locked, barred…
    Groupe(Vec<GroupeRegle>),
    /// The style it enters and leaves in, whatever the leaves say.
    Animer(String),
    /// Nothing of it moves nor fades.
    SansAnimation(bool),
    /// `no_title_bar`: no title band over it, whatever the settings say.
    SansBarre(bool),
}

/// What a `group` windowrule asks of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupeRegle {
    /// Open as a group of its own.
    Poser,
    /// The group it opens in is locked: none joins it.
    Verrouillee,
    /// It never joins a group on opening, by `deny`, `barred` or `new`.
    Refusee,
    /// It ignores the locks, the way `invade` does.
    Envahit,
    /// No other group rule counts, like `unset` and `override` leave it.
    Sans,
}

/// What all the rules together make of a window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Jugement {
    pub flotte: Option<bool>,
    couvre: bool,
    maximise: bool,
    etat_plein: Option<(u8, u8)>,
    pub epingle: bool,
    pub ancre: Option<Ancre>,
    pub centre: bool,
    pub pseudo: bool,
    pub taille: Option<Paire>,
    pub position: Option<Paire>,
    pub mini: Option<Paire>,
    pub maxi: Option<Paire>,
    pub ecran: Option<(Lieu, bool)>,
    pub sans_activation: bool,
    /// See [`Effet::SurDemande`]. None, the settings say.
    pub sur_demande: Option<bool>,
    pub sans_clavier: bool,
    pub sans_survol: bool,
    bordure: Option<f64>,
    pub teintes: Vec<Couleur>,
    /// Active, inactive, in full screen.
    pub opacite: Option<[f32; 3]>,
    nue: bool,
    /// The demands of the client we do not listen to.
    tus: Vec<String>,
    pub garde: Duration,
    pub etiquettes: BTreeSet<String>,
    pub groupe: Vec<GroupeRegle>,
    /// The `immediate` rule (AFF-5): the asynchronous page flips the window
    /// may ask for. None, the client's own wish by `tearing-control` says.
    pub immediat: Option<bool>,
    /// The `no_vrr` rule (AFF-5): true, this window never arms the variable
    /// refresh rate of its screen.
    pub sans_vrr: bool,
    /// See [`Effet::Animer`] and [`Effet::SansAnimation`].
    pub animation: Option<String>,
    pub sans_animation: bool,
    /// See [`Effet::SansBarre`].
    pub sans_barre: bool,
}

impl Jugement {
    pub fn apply(&mut self, effet: &Effet) {
        match effet.clone() {
            Effet::Flotter(oui) => self.flotte = Some(oui),
            Effet::Animer(style) => self.animation = Some(style),
            Effet::SansAnimation(oui) => self.sans_animation = oui,
            Effet::SansBarre(oui) => self.sans_barre = oui,
            Effet::Couvrir(oui) => self.couvre = oui,
            Effet::Maximiser(oui) => self.maximise = oui,
            Effet::EtatPlein(montre, dit) => self.etat_plein = Some((montre, dit)),
            Effet::Epingler(oui) => self.epingle = oui,
            Effet::Ancrer(ancre) => self.ancre = Some(ancre),
            Effet::Centrer(oui) => self.centre = oui,
            Effet::Pseudo(oui) => self.pseudo = oui,
            Effet::Taille(paire) => self.taille = Some(paire),
            Effet::Position(paire) => self.position = Some(paire),
            Effet::Mini(paire) => self.mini = Some(paire),
            Effet::Maxi(paire) => self.maxi = Some(paire),
            Effet::Ecran(ecran) => self.ecran = ecran,
            Effet::SansActivation(oui) => self.sans_activation = oui,
            Effet::SurDemande(oui) => self.sur_demande = Some(oui),
            Effet::SansClavier(oui) => self.sans_clavier = oui,
            Effet::SansSurvol(oui) => self.sans_survol = oui,
            Effet::Bordure(epaisseur) => self.bordure = Some(epaisseur),
            Effet::Teintes(teintes) => self.teintes = teintes,
            Effet::Opacite(opacite) => self.opacite = Some(opacite),
            Effet::Decorer(oui) => self.nue = !oui,
            Effet::Taire(demandes) => self.tus = demandes,
            Effet::Garder(delai) => self.garde = delai,
            Effet::Etiqueter(mot) => apply_tag(&mut self.etiquettes, &mot),
            // The rule wins over the wish the client laid by
            // `tearing-control` (AFF-5): it is the window owner who says.
            Effet::Immediate(oui) => self.immediat = Some(oui),
            Effet::SansVrr(oui) => self.sans_vrr = oui,
            Effet::Groupe(regles) => {
                if regles.contains(&GroupeRegle::Sans) {
                    self.groupe.clear();
                } else {
                    self.groupe.extend(regles);
                }
            }
        }
    }

    /// How it covers its screen while opening.
    pub fn fullscreen(&self) -> Option<Plein> {
        match self.etat_plein {
            Some((1, _)) => Some(Plein::Maximise),
            Some((2.., _)) => Some(Plein::Entier),
            _ if self.maximise => Some(Plein::Maximise),
            _ => self.couvre.then_some(Plein::Entier),
        }
    }

    /// True if we do not listen to the client asking to cover the screen.
    pub fn rejects(&self, plein: Plein) -> bool {
        let demande = match plein {
            Plein::Entier => "fullscreen",
            Plein::Maximise => "maximize",
        };
        self.ignores(demande)
    }

    /// True when `suppress_event` names this demand of the client.
    pub fn ignores(&self, demande: &str) -> bool {
        self.tus.iter().any(|tu| tu == demande)
    }

    /// The state announced to the client, if it differs from what is shown.
    pub fn reported(&self) -> Option<u8> {
        self.etat_plein.map(|(_, dit)| dit)
    }

    /// The thickness of its border, if it does not have the one of the
    /// others.
    pub fn border(&self) -> Option<f64> {
        if self.nue { Some(0.0) } else { self.bordure }
    }
}

/// `+word` puts a tag, `-word` takes it away, `word` does one or the other.
pub fn apply_tag(etiquettes: &mut BTreeSet<String>, ordre: &str) {
    if let Some(mot) = ordre.strip_prefix('-') {
        etiquettes.remove(mot);
    } else if let Some(mot) = ordre.strip_prefix('+') {
        etiquettes.insert(mot.to_owned());
    } else if !etiquettes.remove(ordre) {
        etiquettes.insert(ordre.to_owned());
    }
}

/// A window, seen by the rules.
#[derive(Debug, Clone, Default)]
pub struct Profil {
    pub classe: String,
    pub titre: String,
    pub classe_initiale: String,
    pub titre_initial: String,
    pub flotte: bool,
    pub epinglee: bool,
    pub active: bool,
    /// True for a window that came through Xwayland.
    pub xwayland: bool,
    /// 0, 1 maximized, 2 full screen; then what is told to the client.
    pub plein: u8,
    pub dit: u8,
    pub etiquettes: BTreeSet<String>,
    pub ecran: EcranVu,
    /// In a group, tabbed with others.
    pub groupee: bool,
}

/// A virtual screen, seen by the rules.
#[derive(Debug, Clone, Default)]
pub struct EcranVu {
    pub numero: u32,
    /// The name given to it, if it has one.
    pub nom: Option<String>,
    pub rangees: usize,
    pub flottantes: usize,
    /// Tiled, then floating, that a full screen does not hide.
    pub visibles: (usize, usize),
    pub plein: Option<Plein>,
    pub moniteur: String,
}

/// The screens that have a name and no number get one from here on.
pub const NOMMES: u32 = 1 << 31;

impl EcranVu {
    fn display_name(&self) -> Cow<'_, str> {
        match &self.nom {
            Some(nom) => nom.into(),
            None => self.numero.to_string().into(),
        }
    }
}

/// The screens a rule designates: `3`, `r[1-3]`, `w[tv1]f[-1]`…
#[derive(Debug, Clone, PartialEq)]
struct Selecteur(Vec<Condition>);

#[derive(Debug, Clone, PartialEq)]
enum Condition {
    Jamais,
    Entre(u32, u32),
    /// Named or not; then a whole name, its beginning or its end.
    Nomme(bool),
    Nom(String),
    Debut(String),
    Fin(String),
    /// So many windows: the tiled, the floating or both, and whether only the
    /// visible ones count.
    Fenetres(Option<bool>, bool, usize, usize),
    /// -1 none, 0 in full screen, 1 maximized.
    Plein(i8),
    Moniteur(String),
}

/// `4` or `2-4`.
fn range<T: std::str::FromStr + Copy>(texte: &str) -> Option<(T, T)> {
    let (de, a) = texte.split_once('-').unwrap_or((texte, texte));
    Some((de.parse().ok()?, a.parse().ok()?))
}

impl Selecteur {
    /// `web` or `name:web`.
    fn plain_name(texte: &str) -> Option<&str> {
        let nom = texte.strip_prefix("name:");
        nom.or_else(|| {
            let simple = !texte.contains(['[', ']']) && !texte.starts_with("special");
            simple.then_some(texte)
        })
        .filter(|nom| !nom.is_empty())
    }

    fn parse(texte: &str) -> Self {
        if let Ok(numero) = texte.parse() {
            return Self(vec![Condition::Entre(numero, numero)]);
        }
        if let Some(nom) = Self::plain_name(texte) {
            return Self(vec![Condition::Nom(nom.to_owned())]);
        }
        let mut conditions = Vec::new();
        let mut reste = texte;
        while !reste.is_empty() {
            let Some(((sorte, contenu), suite)) = reste
                .split_once(']')
                .and_then(|(debut, suite)| Some((debut.split_once('[')?, suite)))
            else {
                return Self(vec![Condition::Jamais]);
            };
            reste = suite.trim_start();
            let condition = match sorte {
                "r" => range(contenu).map(|(de, a)| Condition::Entre(de, a)),
                "f" => contenu.parse().ok().map(Condition::Plein),
                "m" => Some(Condition::Moniteur(contenu.to_owned())),
                "w" => {
                    let chiffres = contenu.trim_start_matches(char::is_alphabetic);
                    let genres = &contenu[..contenu.len() - chiffres.len()];
                    let genre = match (genres.contains('t'), genres.contains('f')) {
                        (true, false) => Some(true),
                        (false, true) => Some(false),
                        _ => None,
                    };
                    // Neither group, nor counting of the pinned, for now.
                    range(chiffres)
                        .filter(|_| !genres.contains(['g', 'p']))
                        .map(|(de, a)| Condition::Fenetres(genre, genres.contains('v'), de, a))
                }
                "n" => match (contenu, contenu.split_once(':')) {
                    ("true" | "false", _) => Some(Condition::Nomme(contenu == "true")),
                    (_, Some(("s", debut))) => Some(Condition::Debut(debut.to_owned())),
                    (_, Some(("e", fin))) => Some(Condition::Fin(fin.to_owned())),
                    _ => None,
                },
                // No screen is special, for now.
                "s" if contenu == "false" => continue,
                _ => None,
            };
            conditions.push(condition.unwrap_or(Condition::Jamais));
        }
        Self(conditions)
    }

    fn matches(&self, ecran: &EcranVu) -> bool {
        self.0.iter().all(|condition| match condition {
            Condition::Jamais => false,
            Condition::Entre(de, a) => (*de..=*a).contains(&ecran.numero),
            Condition::Nomme(voulu) => (ecran.numero >= NOMMES) == *voulu,
            Condition::Nom(nom) => ecran.display_name() == *nom,
            Condition::Debut(debut) => ecran.display_name().starts_with(debut),
            Condition::Fin(fin) => ecran.display_name().ends_with(fin),
            Condition::Fenetres(genre, visibles, de, a) => {
                let (rangees, flottantes) = if *visibles {
                    ecran.visibles
                } else {
                    (ecran.rangees, ecran.flottantes)
                };
                let nombre = match genre {
                    None => rangees + flottantes,
                    Some(true) => rangees,
                    Some(false) => flottantes,
                };
                (*de..=*a).contains(&nombre)
            }
            Condition::Plein(voulu) => match ecran.plein {
                None => *voulu == -1,
                Some(Plein::Entier) => *voulu == 0,
                Some(Plein::Maximise) => *voulu == 1,
            },
            Condition::Moniteur(nom) => *nom == ecran.moniteur,
        })
    }

    /// The only screen designated by its number or its name.
    fn single(&self) -> Option<Lieu> {
        match &self.0[..] {
            [Condition::Entre(de, a)] if de == a && *de > 0 => Some(Lieu::Numero(*de)),
            [Condition::Nom(nom)] => Some(Lieu::Nomme(nom.clone())),
            _ => None,
        }
    }
}

/// An expected text: the whole class must fit, not a piece of it.
#[derive(Debug, Clone)]
pub struct Motif {
    /// None, it is badly written: nothing fits it.
    expression: Option<Regex>,
    contraire: bool,
}

impl Motif {
    pub fn parse(texte: &str) -> Self {
        let (contraire, texte) = match texte.strip_prefix("negative:") {
            Some(texte) => (true, texte),
            None => (false, texte),
        };
        let expression = Regex::new(&format!("^(?:{texte})$"));
        if let Err(erreur) = &expression {
            warn!("expression illisible, la règle ne servira pas : {erreur}");
        }
        Self {
            expression: expression.ok(),
            contraire,
        }
    }

    pub fn matches(&self, texte: &str) -> bool {
        self.expression
            .as_ref()
            .is_some_and(|e| e.is_match(texte) != self.contraire)
    }
}

/// What a window must be for a rule to bear on it.
#[derive(Debug, Clone)]
enum Critere {
    Texte(fn(&Profil) -> &str, Motif),
    Etiquette(Motif),
    Logique(fn(&Profil) -> bool, bool),
    Plein(fn(&Profil) -> u8, i64),
    Ecran(Selecteur),
    Jamais,
}

fn as_bool(valeur: &Valeur) -> Option<bool> {
    match valeur {
        Valeur::Logique(logique) => Some(*logique),
        Valeur::Entier(entier) => Some(*entier != 0),
        Valeur::Texte(texte) => Some(!matches!(texte.as_str(), "" | "0" | "false" | "no" | "off")),
        _ => None,
    }
}

fn as_string(valeur: &Valeur) -> Option<String> {
    match valeur {
        Valeur::Texte(texte) => Some(texte.clone()),
        Valeur::Entier(entier) => Some(entier.to_string()),
        Valeur::Nombre(nombre) => Some(nombre.to_string()),
        Valeur::Logique(logique) => Some(logique.to_string()),
        _ => None,
    }
}

impl Critere {
    fn parse(nom: &str, valeur: &Valeur) -> Lu<Self> {
        let Some(texte) = as_string(valeur) else {
            return fault(format!("match.{nom} : une valeur simple est attendue"));
        };
        let motif = |quoi| Self::Texte(quoi, Motif::parse(&texte));
        let est = |quoi| Self::Logique(quoi, as_bool(valeur).unwrap_or(false));
        let entier = |quoi| texte.parse().map_or(Self::Jamais, |n| Self::Plein(quoi, n));
        Ok(match nom {
            "class" => motif(|p| &p.classe),
            "title" => motif(|p| &p.titre),
            "initial_class" => motif(|p| &p.classe_initiale),
            "initial_title" => motif(|p| &p.titre_initial),
            "tag" => Self::Etiquette(Motif::parse(&texte)),
            "float" => est(|p| p.flotte),
            "pin" => est(|p| p.epinglee),
            "focus" => est(|p| p.active),
            "fullscreen" => est(|p| p.plein != 0),
            "xwayland" => est(|p| p.xwayland),
            // A grouped one, behind its tab or not.
            "group" => est(|p| p.groupee),
            // Kinesis has no modal dialog yet.
            "modal" => est(|_| false),
            "fullscreen_state_internal" => entier(|p| p.plein),
            "fullscreen_state_client" => entier(|p| p.dit),
            "workspace" => Self::Ecran(Selecteur::parse(&texte)),
            "content" | "xdg_tag" => motif(|_| ""),
            "namespace" => Self::Jamais,
            _ => return fault(format!("match : critère inconnu « {nom} »")),
        })
    }

    fn matches(&self, profil: &Profil, etiquettes: &BTreeSet<String>) -> bool {
        match self {
            Self::Texte(quoi, motif) => motif.matches(quoi(profil)),
            Self::Etiquette(motif) if motif.contraire => {
                let mut toutes = profil.etiquettes.union(etiquettes);
                toutes.all(|mot| motif.matches(mot))
            }
            Self::Etiquette(motif) => {
                let mut toutes = profil.etiquettes.union(etiquettes);
                toutes.any(|mot| motif.matches(mot))
            }
            Self::Logique(quoi, voulu) => quoi(profil) == *voulu,
            Self::Plein(quoi, voulu) => i64::from(quoi(profil)) == *voulu,
            Self::Ecran(selecteur) => selecteur.matches(&profil.ecran),
            Self::Jamais => false,
        }
    }
}

/// A rule of windows.
#[derive(Debug, Clone)]
pub struct Regle {
    numero: u64,
    nom: Option<String>,
    actif: bool,
    criteres: Vec<Critere>,
    effets: Vec<(String, Effet)>,
}

/// What a rule changes on a layer (bar, menu, launcher).
#[derive(Debug, Clone, PartialEq)]
enum EffetCouche {
    Flou(bool),
    /// Under this opacity, the layer lets the plain view through.
    Seuil(f32),
    /// The blur shows the background alone, not the windows.
    Percer(bool),
    /// The style it enters and leaves in.
    Animer(String),
    SansAnimation(bool),
}

/// A rule of layers.
#[derive(Debug, Clone)]
struct RegleCouche {
    numero: u64,
    nom: Option<String>,
    actif: bool,
    /// The namespaces it bears on. None, it has no criterion: it bears on
    /// nothing.
    espaces: Option<Vec<Motif>>,
    effets: Vec<(String, EffetCouche)>,
}

/// What the rules say of the animations of a layer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnimationCouche {
    pub style: Option<String>,
    /// It comes and goes at once.
    pub muette: bool,
}

/// What the rules say of the blur of a layer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FlouCouche {
    pub actif: bool,
    pub seuil: Option<f32>,
    pub percer: Option<bool>,
}

/// What a rule changes on a screen.
#[derive(Debug, Clone, PartialEq)]
enum EffetEcran {
    Entre(Marges),
    Autour(Marges),
    Bordure(f64),
    Decorer(bool),
    Ranger(Rangement),
    /// The options of the layout: the orientation of `master`, the direction
    /// of the scrolling tape.
    Orienter {
        orientation: Option<Orientation>,
        direction: Option<SensBande>,
    },
    Garder(bool),
    /// The variable refresh rate of the screen (AFF-5): Hyprland's monitor
    /// rule `vrr`, -1 meaning the global setting alone says.
    Vrr(i8),
    /// The color mode of the screen (AFF-6): Hyprland's monitor rule `cm`.
    Couleur(Cm),
    /// Ten bits per channel of the image (AFF-6): Hyprland's monitor rule
    /// `bitdepth = 10`. False, eight.
    DixBits(bool),
    /// When it is created and empty.
    Lancer(String),
    Nommer(String),
    /// The universe of a monitor: how its screens stand, how many, and in how
    /// many columns.
    Univers(Forme),
    Compter(u32),
    Colonnes(u32),
}

/// The color mode a screen runs at (AFF-6): the values of Hyprland's
/// monitor rule `cm`, its `NCMType`. `auto` follows the bit depth — srgb
/// for 8 bits, wide for 10 — and is the behavior Kinesis runs without any
/// rule, so it says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cm {
    Auto,
    Srgb,
    Wide,
    Edid,
    Hdr,
    HdrEdid,
    Dcip3,
    Dp3,
    Adobe,
}

impl Cm {
    /// The mode this name carries, the way the monitor rule `cm` writes it.
    pub fn from_name(texte: &str) -> Option<Self> {
        Some(match texte {
            "auto" => Self::Auto,
            "srgb" => Self::Srgb,
            "wide" => Self::Wide,
            "edid" => Self::Edid,
            "hdr" => Self::Hdr,
            "hdredid" => Self::HdrEdid,
            "dcip3" => Self::Dcip3,
            "dp3" => Self::Dp3,
            "adobe" => Self::Adobe,
            _ => return None,
        })
    }

    /// True for the HDR modes: the image goes with the HDR metadata of the
    /// screen (AFF-6), the way Hyprland's `configuredHDR` reads it.
    pub fn is_hdr(self) -> bool {
        matches!(self, Self::Hdr | Self::HdrEdid)
    }
}

/// What the calls on the same screens say together: one rule, as Hyprland
/// shows it. Each call keeps its own part, for what it returned to take back
/// that part and nothing else.
#[derive(Debug, Clone)]
pub struct RegleEcran {
    /// The screens, the way the configuration wrote them.
    pub ecrit: String,
    /// True as long as one of the calls is.
    pub actif: bool,
    selecteur: Selecteur,
    effets: Vec<(String, EffetEcran)>,
    /// What the rule says, even what has no effect yet.
    pub dits: Vec<(String, Valeur)>,
    /// From the oldest to the most recent, which wins.
    apports: Vec<Apport>,
}

/// The part of one call of `hl.workspace_rule`.
#[derive(Debug, Clone)]
struct Apport {
    numero: u64,
    actif: bool,
    effets: Vec<(String, EffetEcran)>,
    dits: Vec<(String, Valeur)>,
}

/// The parts a rule keeps apart. Past that, a session that has been changing
/// its screens for days would pile them up: the oldest ones become one.
const APPORTS: usize = 256;

impl RegleEcran {
    fn add(&mut self, apport: Apport) {
        self.apports.push(apport);
        if self.apports.len() > APPORTS {
            if let Some(eteint) = self.apports.iter().position(|a| !a.actif) {
                self.apports.remove(eteint);
            } else {
                let suivant = self.apports.remove(1);
                let ancien = &mut self.apports[0];
                ancien.numero = suivant.numero;
                merge_effects(&mut ancien.effets, suivant.effets);
                merge_effects(&mut ancien.dits, suivant.dits);
            }
        }
        self.gather();
    }

    /// Puts together what the enabled calls say. A rule with none still says
    /// what it would do.
    fn gather(&mut self) {
        self.actif = self.apports.iter().any(|a| a.actif);
        self.effets.clear();
        self.dits.clear();
        for apport in self.apports.iter().filter(|a| a.actif || !self.actif) {
            merge_effects(&mut self.effets, apport.effets.clone());
            merge_effects(&mut self.dits, apport.dits.clone());
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Regles {
    fenetres: Vec<Regle>,
    pub ecrans: Vec<RegleEcran>,
    couches: Vec<RegleCouche>,
    /// True as long as the open windows have not followed them.
    pub changees: bool,
}

/// Replaces the effect of this name, or adds it at the end.
fn merge_effects<T>(effets: &mut Vec<(String, T)>, nouveaux: Vec<(String, T)>) {
    for (nom, effet) in nouveaux {
        effets.retain(|(autre, _)| *autre != nom);
        effets.push((nom, effet));
    }
    // In a same rule, `float` wins over `tile`.
    effets.sort_by_key(|(nom, _)| nom != "tile");
}

/// The fields of a table, in an order that does not depend on Lua.
fn fields(table: &Valeur) -> Lu<Vec<(&str, &Valeur)>> {
    let Valeur::Table(paires) = table else {
        return fault("une table est attendue");
    };
    let mut champs: Vec<_> = paires
        .iter()
        .map(|(nom, valeur)| (nom.as_text().unwrap_or("?"), valeur))
        .collect();
    champs.sort_by_key(|(nom, _)| *nom);
    Ok(champs)
}

/// What is understood but has no effect yet: the ticket, and what.
pub type Attentes = Vec<(&'static str, String)>;

/// Reads effects, and puts aside those Kinesis cannot do yet.
fn parse_effects<'a, T>(
    champs: impl IntoIterator<Item = (&'a str, &'a Valeur)>,
    lire: impl Fn(&str, &Valeur) -> Lu<Option<T>>,
    attentes: &mut Attentes,
) -> Lu<Vec<(String, T)>> {
    let mut effets = Vec::new();
    for (nom, valeur) in champs {
        match lire(nom, valeur) {
            Ok(Some(effet)) => effets.push((nom.to_owned(), effet)),
            Ok(None) => {}
            Err(Refus::PlusTard(ticket)) => attentes.push((ticket, nom.to_owned())),
            Err(Refus::Faute(message)) => return fault(format!("{nom} : {message}")),
        }
    }
    Ok(effets)
}

/// The effects of a table without criterion, like the one of `hl.exec_cmd`.
pub fn effects_from(table: &Valeur, attentes: &mut Attentes) -> Lu<Vec<(String, Effet)>> {
    parse_effects(fields(table)?, parse_effect, attentes)
}

/// The effect `hl.dsp.window.set_prop` gives. Nothing: `unset`, or what
/// Kinesis already does.
pub fn property_effect(nom: &str, valeur: &Valeur) -> Lu<Option<Effet>> {
    match (parse_effect(nom, valeur), valeur) {
        (_, Valeur::Texte(texte)) if texte == "unset" => Ok(None),
        // Everything is written there as text, even true and false.
        (Err(Refus::Faute(_)), Valeur::Texte(_)) => {
            parse_effect(nom, &(as_bool(valeur) == Some(true)).into())
        }
        (lu, _) => lu,
    }
}

impl Regles {
    /// `hl.window_rule`.
    pub fn add(&mut self, numero: u64, table: &Valeur) -> Lu<Attentes> {
        let mut attentes = Attentes::new();
        let nom = table.field("name").and_then(as_string);
        let actif = table.field("enabled").and_then(as_bool).unwrap_or(true);
        let criteres = match table.field("match") {
            None => Vec::new(),
            Some(criteres) => fields(criteres)?
                .into_iter()
                .map(|(nom, valeur)| Critere::parse(nom, valeur))
                .collect::<Lu<_>>()?,
        };
        let autres = fields(table)?.into_iter();
        let autres = autres.filter(|(nom, _)| !matches!(*nom, "name" | "enabled" | "match"));
        let mut effets = Vec::new();
        merge_effects(
            &mut effets,
            parse_effects(autres, parse_effect, &mut attentes)?,
        );
        self.changees = true;
        let deja = nom.as_ref().and_then(|nom| {
            let mut regles = self.fenetres.iter_mut();
            regles.find(|regle| regle.nom.as_ref() == Some(nom))
        });
        if let Some(regle) = deja {
            // The place stays, and the returned object now designates this
            // one.
            (regle.numero, regle.actif) = (numero, actif);
            if !criteres.is_empty() {
                regle.criteres = criteres;
            }
            merge_effects(&mut regle.effets, effets);
        } else {
            self.fenetres.push(Regle {
                numero,
                nom,
                actif,
                criteres,
                effets,
            });
        }
        Ok(attentes)
    }

    /// `hl.layer_rule`. A rule of the same name is completed, like the ones
    /// of the windows.
    pub fn add_layer(&mut self, numero: u64, table: &Valeur) -> Lu<Attentes> {
        let mut attentes = Attentes::new();
        let nom = table.field("name").and_then(as_string);
        let actif = table.field("enabled").and_then(as_bool).unwrap_or(true);
        let espaces = match table.field("match") {
            None => None,
            Some(criteres) => {
                let mut espaces = Vec::new();
                let criteres = fields(criteres)?;
                for (nom, valeur) in &criteres {
                    // Only the namespace counts on a layer: Hyprland skips
                    // the other criteria.
                    Critere::parse(nom, valeur)?;
                    if *nom == "namespace" {
                        espaces.push(Motif::parse(&as_string(valeur).unwrap_or_default()));
                    }
                }
                (!criteres.is_empty()).then_some(espaces)
            }
        };
        let autres = fields(table)?.into_iter();
        let autres = autres.filter(|(nom, _)| !matches!(*nom, "name" | "enabled" | "match"));
        let nouveaux = parse_effects(autres, parse_layer_effect, &mut attentes)?;
        self.changees = true;
        let deja = nom.as_ref().and_then(|nom| {
            let mut regles = self.couches.iter_mut();
            regles.find(|regle| regle.nom.as_ref() == Some(nom))
        });
        if let Some(regle) = deja {
            (regle.numero, regle.actif) = (numero, actif);
            regle.espaces = espaces.or(regle.espaces.take());
            merge_effects(&mut regle.effets, nouveaux);
        } else {
            self.couches.push(RegleCouche {
                numero,
                nom,
                actif,
                espaces,
                effets: nouveaux,
            });
        }
        Ok(attentes)
    }

    /// What the rules say of the blur of the layers of this namespace: the
    /// last one to speak wins.
    pub fn layer_blur(&self, espace: &str) -> FlouCouche {
        let mut flou = FlouCouche::default();
        for effet in self.layer_effects(espace) {
            match effet {
                EffetCouche::Flou(actif) => flou.actif = *actif,
                EffetCouche::Seuil(seuil) => flou.seuil = Some(*seuil),
                EffetCouche::Percer(percer) => flou.percer = Some(*percer),
                EffetCouche::Animer(_) | EffetCouche::SansAnimation(_) => {}
            }
        }
        flou
    }

    /// The animations of the layers of this namespace.
    pub fn layer_animation(&self, espace: &str) -> AnimationCouche {
        let mut animation = AnimationCouche::default();
        for effet in self.layer_effects(espace) {
            match effet {
                EffetCouche::Animer(style) => animation.style = Some(style.clone()),
                EffetCouche::SansAnimation(oui) => animation.muette = *oui,
                _ => {}
            }
        }
        animation
    }

    /// What the rules that bear on this namespace say, in their order.
    fn layer_effects(&self, espace: &str) -> impl Iterator<Item = &EffetCouche> {
        let portent = move |regle: &&RegleCouche| {
            let motifs = regle.espaces.as_ref();
            regle.actif && motifs.is_some_and(|m| m.iter().all(|motif| motif.matches(espace)))
        };
        let portent = self.couches.iter().filter(portent);
        portent.flat_map(|regle| regle.effets.iter().map(|(_, effet)| effet))
    }

    /// `hl.workspace_rule`.
    pub fn add_screen(&mut self, numero: u64, table: &Valeur) -> Lu<Attentes> {
        let mut attentes = Attentes::new();
        let Some(ecrit) = table.field("workspace").and_then(as_string) else {
            return fault("workspace est attendu");
        };
        if ecrit.starts_with("special") {
            attentes.push(("FEN-3", format!("workspace = {ecrit}")));
        }
        let actif = table.field("enabled").and_then(as_bool).unwrap_or(true);
        let autres = fields(table)?.into_iter();
        let autres = autres.filter(|(nom, _)| !matches!(*nom, "workspace" | "enabled"));
        let autres: Vec<_> = autres.collect();
        let dits = autres.iter();
        let dits = dits.map(|(nom, v)| ((*nom).to_owned(), (*v).clone()));
        let dits = dits.collect();
        let effets = parse_effects(autres, parse_screen_effect, &mut attentes)?;
        self.changees = true;
        let apport = Apport {
            numero,
            actif,
            effets,
            dits,
        };
        let rang = self.ecrans.iter().position(|r| r.ecrit == ecrit);
        let rang = rang.unwrap_or_else(|| {
            self.ecrans.push(RegleEcran {
                selecteur: Selecteur::parse(&ecrit),
                ecrit,
                actif,
                effets: Vec::new(),
                dits: Vec::new(),
                apports: Vec::new(),
            });
            self.ecrans.len() - 1
        });
        let regle = &mut self.ecrans[rang];
        // Written in a rule, `enabled = false` speaks for the whole of it.
        if !actif {
            for autre in &mut regle.apports {
                autre.actif = false;
            }
        }
        regle.add(apport);
        Ok(attentes)
    }

    pub fn is_empty(&self) -> bool {
        self.fenetres.is_empty() && self.ecrans.is_empty()
    }

    fn enabled_mut(&mut self, numero: u64) -> Option<&mut bool> {
        let fenetres = self.fenetres.iter_mut().map(|r| (r.numero, &mut r.actif));
        let apports = self.ecrans.iter_mut().flat_map(|r| &mut r.apports);
        let ecrans = apports.map(|a| (a.numero, &mut a.actif));
        let couches = self.couches.iter_mut().map(|r| (r.numero, &mut r.actif));
        let mut toutes = fenetres.chain(ecrans).chain(couches);
        Some(toutes.find(|(n, _)| *n == numero)?.1)
    }

    /// `set_enabled`, on what one of them returned: it bears on what that call
    /// said, even if others on the same screens came since.
    pub fn set_enabled(&mut self, numero: u64, voulu: bool) {
        if let Some(actif) = self.enabled_mut(numero) {
            *actif = voulu;
            self.ecrans.iter_mut().for_each(RegleEcran::gather);
            self.changees = true;
        }
    }

    pub fn enabled(&mut self, numero: u64) -> bool {
        self.enabled_mut(numero).is_some_and(|actif| *actif)
    }

    /// What the rules make of this window. `propres` are those of the launch
    /// that opened it.
    pub fn judge(&self, profil: &Profil, propres: &[(String, Effet)]) -> Jugement {
        let mut jugement = Jugement::default();
        // A tag put by a rule may call for another; two that contradict each
        // other stop there.
        for _ in 0..8 {
            let etiquettes = std::mem::take(&mut jugement).etiquettes;
            for regle in &self.fenetres {
                if regle.actif
                    && !regle.criteres.is_empty()
                    && regle
                        .criteres
                        .iter()
                        .all(|c| c.matches(profil, &etiquettes))
                {
                    for (_, effet) in &regle.effets {
                        jugement.apply(effet);
                    }
                }
            }
            for (_, effet) in propres {
                jugement.apply(effet);
            }
            if jugement.etiquettes == etiquettes {
                break;
            }
        }
        jugement
    }

    fn screen_effects<'a>(&'a self, ecran: &'a EcranVu) -> impl Iterator<Item = &'a EffetEcran> {
        let siennes = self.ecrans.iter();
        siennes
            .filter(|regle| regle.actif && regle.selecteur.matches(ecran))
            .flat_map(|regle| regle.effets.iter().map(|(_, effet)| effet))
    }

    /// The variable refresh rate the rules ask of this screen (AFF-5), when
    /// one says so: without one, the global setting alone speaks.
    pub fn vrr_of(&self, ecran: &EcranVu) -> Option<i8> {
        self.screen_effects(ecran)
            .filter_map(|effet| match effet {
                EffetEcran::Vrr(vrr) => Some(*vrr),
                _ => None,
            })
            .last()
    }

    /// The color mode the rules ask of this screen (AFF-6), when one says
    /// so: without one, the screen runs `auto`.
    pub fn cm_of(&self, ecran: &EcranVu) -> Option<Cm> {
        self.screen_effects(ecran)
            .filter_map(|effet| match effet {
                EffetEcran::Couleur(mode) => Some(*mode),
                _ => None,
            })
            .last()
    }

    /// True when a rule asks ten bits per channel of this screen (AFF-6).
    pub fn dix_bits_of(&self, ecran: &EcranVu) -> Option<bool> {
        self.screen_effects(ecran)
            .filter_map(|effet| match effet {
                EffetEcran::DixBits(dix) => Some(*dix),
                _ => None,
            })
            .last()
    }

    /// The settings of this screen, from those of everyone.
    pub fn resolve(&self, ecran: &EcranVu, communs: &Reglage) -> Reglage {
        let mut reglage = communs.clone();
        let mut nu = false;
        for effet in self.screen_effects(ecran) {
            match effet {
                EffetEcran::Entre(marges) => reglage.entre = *marges,
                EffetEcran::Autour(marges) => reglage.autour = *marges,
                EffetEcran::Bordure(epaisseur) => reglage.bordure = *epaisseur,
                EffetEcran::Decorer(oui) => nu = !oui,
                EffetEcran::Ranger(rangement) => reglage.rangement = *rangement,
                EffetEcran::Orienter {
                    orientation,
                    direction,
                } => {
                    if let Some(orientation) = orientation {
                        reglage.maitre.orientation = *orientation;
                    }
                    if let Some(direction) = direction {
                        reglage.defilant.sens = *direction;
                    }
                }
                EffetEcran::Vrr(_)
                | EffetEcran::Couleur(_)
                | EffetEcran::DixBits(_)
                | EffetEcran::Garder(_)
                | EffetEcran::Lancer(_)
                | EffetEcran::Nommer(_)
                | EffetEcran::Univers(_)
                | EffetEcran::Compter(_)
                | EffetEcran::Colonnes(_) => {}
            }
        }
        if nu {
            reglage.bordure = 0.0;
        }
        reglage
    }

    /// The universe the rules give this monitor: those written for the whole
    /// of it, `m[DP-4]`, over those of every monitor, `m[*]`. None if they say
    /// neither how its screens stand nor how many it has.
    pub fn universe_of(&self, moniteur: &str) -> Option<Univers> {
        let siennes = ["*", moniteur].into_iter().flat_map(|voulu| {
            self.ecrans.iter().filter(move |regle| {
                regle.actif
                    && matches!(&regle.selecteur.0[..], [Condition::Moniteur(nom)] if nom == voulu)
            })
        });
        let (mut univers, mut dit) = (Univers::default(), false);
        for (_, effet) in siennes.flat_map(|regle| &regle.effets) {
            match effet {
                EffetEcran::Univers(forme) => (univers.forme, dit) = (*forme, true),
                EffetEcran::Compter(nombre) => (univers.nombre, dit) = (*nombre, true),
                EffetEcran::Colonnes(colonnes) => univers.colonnes = Some(*colonnes),
                _ => {}
            }
        }
        dit.then_some(univers)
    }

    /// What must be launched in this screen we just created.
    pub fn launch_command(&self, ecran: &EcranVu) -> Option<String> {
        let effets = self.screen_effects(ecran);
        effets
            .filter_map(|effet| match effet {
                EffetEcran::Lancer(commande) => Some(commande.clone()),
                _ => None,
            })
            .last()
    }

    /// The name the rules give to the screen of this number.
    pub fn screen_name(&self, numero: u32) -> Option<&str> {
        let siennes = self.ecrans.iter().filter(|regle| regle.actif);
        siennes
            .filter(|regle| regle.selecteur.single() == Some(Lieu::Numero(numero)))
            .flat_map(|regle| &regle.effets)
            .filter_map(|(_, effet)| match effet {
                EffetEcran::Nommer(nom) => Some(nom.as_str()),
                _ => None,
            })
            .next_back()
    }

    /// The number of the screen the rules call this way.
    pub fn number_of(&self, nom: &str) -> Option<u32> {
        let numeros = self.ecrans.iter().filter_map(|r| r.selecteur.single());
        let mut numeros = numeros.filter_map(|lieu| match lieu {
            Lieu::Numero(numero) => Some(numero),
            _ => None,
        });
        numeros.find(|numero| self.screen_name(*numero) == Some(nom))
    }

    /// The screens that exist even empty.
    pub fn persistent(&self) -> impl Iterator<Item = Lieu> {
        let actives = self.ecrans.iter().filter(|regle| regle.actif);
        actives
            .filter(|regle| {
                let mut effets = regle.effets.iter();
                effets.any(|(_, effet)| *effet == EffetEcran::Garder(true))
            })
            .filter_map(|regle| regle.selecteur.single())
    }
}

/// The true-or-false effects Kinesis does not have yet. Without a ticket, it
/// already does what they ask.
const LOGIQUES: &[(&str, &str)] = &[
    ("persistent_size", "STO-1"),
    ("allows_input", "X11-1"),
    ("dim_around", "REN-1"),
    ("keep_aspect_ratio", "ENT-1"),
    ("nearest_neighbor", "REN-1"),
    ("no_blur", ""),
    ("no_dim", ""),
    ("no_max_size", "PAR-1"),
    ("no_shadow", ""),
    ("no_glow", ""),
    ("no_shortcuts_inhibit", ""),
    ("opaque", "REN-1"),
    ("force_rgbx", "REN-1"),
    ("sync_fullscreen", ""),
    ("xray", "REN-1"),
    ("render_unfocused", "PRO-3"),
    ("no_screen_share", "PRO-2"),
    ("stay_focused", "PAR-1"),
    ("confine_pointer", "PRO-3"),
    ("no_auto_hdr", ""),
    ("no_xdg_drags", ""),
    ("no_wobble", ""),
];

/// The other effects Kinesis does not have yet.
const A_VENIR: &[(&str, &str)] = &[
    ("rounding", "REN-1"),
    ("rounding_power", "REN-1"),
    ("scrolling_width", "RAN-2"),
    ("scroll_mouse", "ENT-1"),
    ("scroll_touchpad", "ENT-1"),
    ("monitor", "AFF-2"),
    ("content", "AFF-5"),
    ("idle_inhibit", "PRO-1"),
];

/// An effect of `hl.window_rule`.
fn parse_effect(nom: &str, valeur: &Valeur) -> Lu<Option<Effet>> {
    let oui = || match valeur {
        Valeur::Logique(_) | Valeur::Entier(_) => Ok(as_bool(valeur) == Some(true)),
        _ => fault("vrai ou faux est attendu"),
    };
    let nombre = || match hl::number(Some(valeur)) {
        Some(nombre) if nombre >= 0.0 => Ok(nombre),
        _ => fault("un nombre positif est attendu"),
    };
    let texte = || match valeur {
        Valeur::Texte(texte) => Ok(texte.as_str()),
        _ => fault("un texte est attendu"),
    };
    Ok(Some(match nom {
        "float" => Effet::Flotter(oui()?),
        "tile" => Effet::Flotter(!oui()?),
        "fullscreen" => Effet::Couvrir(oui()?),
        "maximize" => Effet::Maximiser(oui()?),
        "pin" => Effet::Epingler(oui()?),
        // Ours alone (DRI-7).
        "anchor" => match hl::anchor(texte()?) {
            Some(Some(ancre)) => Effet::Ancrer(ancre),
            _ => return fault("`plane` ou `screen` est attendu"),
        },
        "center" => Effet::Centrer(oui()?),
        "no_anim" => Effet::SansAnimation(oui()?),
        // Ours alone: the `no_bar` of hyprbars.
        "no_title_bar" => Effet::SansBarre(oui()?),
        "animation" => Effet::Animer(texte()?.to_owned()),
        "pseudo" => Effet::Pseudo(oui()?),
        "no_initial_focus" => Effet::SansActivation(oui()?),
        "focus_on_activate" => Effet::SurDemande(oui()?),
        "no_focus" => Effet::SansClavier(oui()?),
        "no_follow_mouse" => Effet::SansSurvol(oui()?),
        "decorate" => Effet::Decorer(oui()?),
        "border_size" => Effet::Bordure(nombre()?.round()),
        "no_close_for" => Effet::Garder(Duration::from_secs_f64(nombre()?.min(1e9) / 1000.0)),
        "size" => return Ok(parse_pair(nom, valeur)?.map(Effet::Taille)),
        "move" => return Ok(parse_pair(nom, valeur)?.map(Effet::Position)),
        "min_size" => return Ok(parse_pair(nom, valeur)?.map(Effet::Mini)),
        "max_size" => return Ok(parse_pair(nom, valeur)?.map(Effet::Maxi)),
        "tag" => Effet::Etiqueter(match texte()? {
            // A rule puts a tag: it does not make it come and go.
            mot if mot.starts_with(['+', '-']) => mot.to_owned(),
            mot => format!("+{mot}"),
        }),
        "suppress_event" => Effet::Taire(texte()?.split_whitespace().map(str::to_owned).collect()),
        "fullscreen_state" => {
            let nombres: Vec<u8> = texte()?
                .split_whitespace()
                .filter_map(|n| n.parse().ok().filter(|n| *n <= 3))
                .collect();
            match nombres[..] {
                [montre] => Effet::EtatPlein(montre, montre),
                [montre, dit] => Effet::EtatPlein(montre, dit),
                _ => return fault("deux nombres de 0 à 3 sont attendus"),
            }
        }
        "workspace" => {
            let entier = as_string(valeur).unwrap_or_default();
            let (silencieux, lieu) = match entier.strip_suffix("silent") {
                Some(lieu) => (true, lieu.trim()),
                None => (false, entier.trim()),
            };
            match lieu {
                "" => return fault("un écran est attendu"),
                "unset" => Effet::Ecran(None),
                lieu => Effet::Ecran(Some((Lieu::parse(&lieu.into())?, silencieux))),
            }
        }
        "opacity" => {
            let entier = as_string(valeur).unwrap_or_default();
            let mots = entier.split_whitespace().filter(|mot| *mot != "override");
            let forces: Option<Vec<f32>> = mots.map(|mot| mot.parse().ok()).collect();
            let forces = forces.unwrap_or_default();
            if !forces.iter().all(|force| (0.0..=1.0).contains(force)) {
                return fault("des nombres de 0 à 1 sont attendus");
            }
            Effet::Opacite(match forces[..] {
                [une] => [une; 3],
                [active, inactive] => [active, inactive, active],
                [active, inactive, pleine] => [active, inactive, pleine],
                _ => return fault("un à trois nombres sont attendus"),
            })
        }
        "border_color" => Effet::Teintes(parse_colors(valeur)?),
        // The asynchronous page flips the window may ask for (AFF-5), and
        // the VRR it never arms: the rule wins over the client's own wish.
        "immediate" => Effet::Immediate(oui()?),
        "no_vrr" => Effet::SansVrr(oui()?),
        _ => {
            if let Some((_, ticket)) = LOGIQUES.iter().find(|(connu, _)| *connu == nom) {
                return if oui()? && !ticket.is_empty() {
                    Err(Refus::PlusTard(ticket))
                } else {
                    Ok(None)
                };
            }
            if nom == "group" {
                let texte = as_string(valeur).unwrap_or_default();
                let mut demandes = Vec::new();
                let mut mot_precedent = String::new();
                for mot in texte.split_whitespace() {
                    match mot {
                        "group" => {}
                        "set" => demandes.push(GroupeRegle::Poser),
                        "new" => demandes.extend([GroupeRegle::Poser, GroupeRegle::Refusee]),
                        "lock" => demandes.push(GroupeRegle::Verrouillee),
                        "invade" => demandes.push(GroupeRegle::Envahit),
                        "barred" | "deny" => demandes.push(GroupeRegle::Refusee),
                        "override" | "unset" => demandes.push(GroupeRegle::Sans),
                        "always" if mot_precedent == "set" => demandes.push(GroupeRegle::Poser),
                        // What it does not know, it leaves alone, like
                        // Hyprland does in `parseGroupRules`.
                        _ => {}
                    }
                    mot_precedent = mot.to_owned();
                }
                return Ok(Some(Effet::Groupe(demandes)));
            }
            return match A_VENIR.iter().find(|(connu, _)| *connu == nom) {
                Some(_) if nom == "rounding" && nombre()? == 0.0 => Ok(None),
                Some((_, ticket)) => Err(Refus::PlusTard(ticket)),
                None => fault("effet inconnu"),
            };
        }
    }))
}

/// A color, then the one of the inactives; or a gradient, of which we keep
/// the first.
fn parse_colors(valeur: &Valeur) -> Lu<Vec<Couleur>> {
    // An angle, like `45deg`, only serves a gradient.
    let mots: Vec<Valeur> = match valeur {
        Valeur::Texte(texte) => {
            let mots = kinesis_config::words(texte).into_iter();
            let couleurs = mots.filter(|mot| mot.contains(['(', '#', 'x']));
            couleurs.map(Valeur::from).collect()
        }
        _ => vec![valeur.clone()],
    };
    let teintes: Vec<Couleur> = mots
        .iter()
        .take(2)
        .map(|mot| match hl::color("couleur", mot)? {
            Json::String(texte) => texte.try_into().map_err(Refus::Faute),
            _ => fault("une couleur est attendue"),
        })
        .collect::<Lu<_>>()?;
    if teintes.is_empty() {
        return fault("une couleur est attendue");
    }
    Ok(teintes)
}

fn parse_pair(nom: &str, valeur: &Valeur) -> Lu<Option<Paire>> {
    let mots: Vec<String> = match valeur {
        Valeur::Texte(texte) => kinesis_config::words(texte),
        Valeur::Table(paires) if valeur.field("x").is_none() => {
            paires.iter().filter_map(|(_, v)| as_string(v)).collect()
        }
        _ => Vec::new(),
    };
    let Ok(paire) = Paire::try_from(mots) else {
        return fault("deux valeurs sont attendues, comme \"800 600\" ou {800, 600}");
    };
    // Like Hyprland: it is accepted, but does not serve.
    if paire
        .iter()
        .any(|mot| evaluate(mot, &|_| Some(997.3)).is_none())
    {
        warn!("{nom} : « {} {} » ne se calcule pas", paire[0], paire[1]);
        return Ok(None);
    }
    Ok(Some(paire))
}

/// An effect of `hl.layer_rule`. Nothing: what Kinesis already does — it
/// animates no layer, so that `none` is true of all of them.
fn parse_layer_effect(nom: &str, valeur: &Valeur) -> Lu<Option<EffetCouche>> {
    let oui = || match as_bool(valeur) {
        Some(oui) => Ok(oui),
        None => fault("vrai ou faux est attendu"),
    };
    Ok(match nom {
        "blur" => Some(EffetCouche::Flou(oui()?)),
        "xray" => Some(EffetCouche::Percer(oui()?)),
        "ignore_alpha" => match hl::number(Some(valeur)) {
            Some(seuil) => Some(EffetCouche::Seuil(seuil.clamp(0.0, 1.0) as f32)),
            None => return fault("un nombre de 0 à 1 est attendu"),
        },
        "no_anim" => Some(EffetCouche::SansAnimation(oui()?)),
        "animation" => match valeur.as_text() {
            Some(style) => Some(EffetCouche::Animer(style.to_owned())),
            None => return fault("un style est attendu"),
        },
        "above_lock" | "blur_popups" | "dim_around" | "no_screen_share" | "order" => {
            return Err(Refus::PlusTard("PAR-1"));
        }
        _ => return fault("effet inconnu"),
    })
}

/// An effect of `hl.workspace_rule`.
fn parse_screen_effect(nom: &str, valeur: &Valeur) -> Lu<Option<EffetEcran>> {
    let oui = || match valeur {
        Valeur::Logique(_) | Valeur::Entier(_) => Ok(as_bool(valeur) == Some(true)),
        _ => fault("vrai ou faux est attendu"),
    };
    let nombre = |valeur: &Valeur| match valeur {
        Valeur::Entier(_) | Valeur::Nombre(_) => hl::number(Some(valeur)),
        _ => None,
    };
    let marges = || match valeur {
        Valeur::Table(_) => {
            let cote = |nom| valeur.field(nom).and_then(nombre).unwrap_or(0.0);
            Ok(Marges {
                haut: cote("top"),
                droite: cote("right"),
                bas: cote("bottom"),
                gauche: cote("left"),
            })
        }
        _ => match nombre(valeur) {
            Some(ecart) => Ok(ecart.into()),
            None => fault("un nombre, ou une table top, right, bottom, left, est attendu"),
        },
    };
    Ok(Some(match nom {
        "gaps_in" => EffetEcran::Entre(marges()?),
        "gaps_out" => EffetEcran::Autour(marges()?),
        "border_size" => match nombre(valeur) {
            Some(epaisseur) if epaisseur >= 0.0 => EffetEcran::Bordure(epaisseur.round()),
            _ => return fault("un nombre positif est attendu"),
        },
        "no_border" => EffetEcran::Decorer(!oui()?),
        "decorate" => EffetEcran::Decorer(oui()?),
        "layout" => EffetEcran::Ranger(match valeur.as_text() {
            Some("dwindle") => Rangement::Dwindle,
            Some("master") => Rangement::Maitre,
            Some("scrolling") => Rangement::Defilant,
            Some("monocle") => Rangement::Monocle,
            // The free plan (DRI-1), ours alone: Hyprland has no such rule.
            Some("free") => Rangement::Libre,
            Some(_) => return Err(Refus::PlusTard("PAR-1")),
            None => return fault("un texte est attendu"),
        }),
        "layout_opts" => {
            let mut orientation = None;
            let mut direction = None;
            for (option, choix) in fields(valeur)? {
                match option {
                    "orientation" => {
                        orientation = choix.as_text().and_then(Orientation::from_name);
                        if orientation.is_none() {
                            return fault(
                                "orientation : left, right, top, bottom ou center est attendu",
                            );
                        }
                    }
                    // The direction of the scrolling tape.
                    "direction" => {
                        direction = choix.as_text().and_then(SensBande::from_name);
                        if direction.is_none() {
                            return fault("direction : right, left, down ou up est attendu");
                        }
                    }
                    _ => return Err(Refus::PlusTard("PAR-1")),
                }
            }
            return Ok(Some(EffetEcran::Orienter {
                orientation,
                direction,
            }));
        }
        "persistent" => EffetEcran::Garder(oui()?),
        // The universe of a monitor, ours alone.
        "universe" => match valeur.as_text().and_then(Forme::from_name) {
            Some(forme) => EffetEcran::Univers(forme),
            None => return fault("row, grid, pan ou globe est attendu"),
        },
        "workspaces" | "columns" => match nombre(valeur) {
            Some(combien) if (1.0..=f64::from(AU_PLUS)).contains(&combien) => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let combien = combien as u32;
                if nom == "columns" {
                    EffetEcran::Colonnes(combien)
                } else {
                    EffetEcran::Compter(combien)
                }
            }
            _ => return fault(format!("un nombre de 1 à {AU_PLUS} est attendu")),
        },
        // The variable refresh rate of the screen (AFF-5): 0 off, 1 always,
        // 2 on a fullscreen window, 3 the same for game or video content.
        // -1 is Hyprland's “unset”: without a rule of our own, the global
        // setting says.
        "vrr" => match nombre(valeur) {
            Some(vrr) if (-1.0..=3.0).contains(&vrr) => EffetEcran::Vrr(vrr as i8),
            _ => return fault("un nombre de -1 à 3 est attendu"),
        },
        // The color mode of the screen (AFF-6), Hyprland's monitor rule
        // `cm`. The HDR modes ask the metadata of the screen; the others
        // name a gamut the GLES path carries as it is, without conversion.
        "cm" => match valeur.as_text().and_then(Cm::from_name) {
            Some(mode) => EffetEcran::Couleur(mode),
            None => {
                return fault(
                    "un des modes auto, srgb, wide, edid, hdr, hdredid, dcip3, dp3, adobe est attendu",
                );
            }
        },
        // Ten bits per channel (AFF-6), Hyprland's `bitdepth = 10`.
        "bitdepth" => match nombre(valeur) {
            Some(8.0) => EffetEcran::DixBits(false),
            Some(10.0) => EffetEcran::DixBits(true),
            _ => return fault("8 ou 10 bits est attendu"),
        },
        // The rest of the color surface of Hyprland: accepted where it
        // stands, without effect — what each one waits for is written in
        // PARITE.md (AFF-6).
        "sdr_eotf"
        | "sdrbrightness"
        | "sdrsaturation"
        | "icc"
        | "supports_wide_color"
        | "supports_hdr"
        | "sdr_min_luminance"
        | "sdr_max_luminance" => {
            if valeur.as_text().is_none() && nombre(valeur).is_none() {
                return fault("un texte ou un nombre est attendu");
            }
            return Ok(None);
        }
        "on_created_empty" => match valeur.as_text() {
            Some(commande) => EffetEcran::Lancer(commande.to_owned()),
            None => return fault("un texte est attendu"),
        },
        // There is only one monitor, and no shadow nor rounding.
        "no_rounding" | "no_shadow" => {
            oui()?;
            return Ok(None);
        }
        "default" => {
            return if oui()? {
                Err(Refus::PlusTard("AFF-2"))
            } else {
                Ok(None)
            };
        }
        "monitor" => return Err(Refus::PlusTard("AFF-2")),
        "default_name" => match valeur.as_text() {
            Some(nom) if !nom.is_empty() => EffetEcran::Nommer(nom.to_owned()),
            _ => return fault("un nom est attendu"),
        },
        "animation" | "float_gaps" => return Err(Refus::PlusTard("REN-1")),
        _ => return fault("effet inconnu"),
    }))
}

/// Computes `(monitor_w - window_w) / 2`. Nothing if it is badly written, or
/// if a value is missing.
pub fn evaluate(texte: &str, valeur: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    struct Lecture<'a> {
        reste: &'a str,
        profondeur: usize,
        valeur: &'a dyn Fn(&str) -> Option<f64>,
    }
    impl Lecture<'_> {
        fn next_char(&mut self, signes: [char; 2]) -> Option<char> {
            self.reste = self.reste.trim_start();
            let signe = self.reste.chars().next().filter(|c| signes.contains(c))?;
            self.reste = &self.reste[1..];
            Some(signe)
        }
        fn sum(&mut self) -> Option<f64> {
            let mut total = self.product()?;
            while let Some(signe) = self.next_char(['+', '-']) {
                let terme = self.product()?;
                total += if signe == '+' { terme } else { -terme };
            }
            Some(total)
        }
        fn product(&mut self) -> Option<f64> {
            let mut total = self.term()?;
            while let Some(signe) = self.next_char(['*', '/']) {
                let terme = self.term()?;
                total = if signe == '*' {
                    total * terme
                } else {
                    total / terme
                };
            }
            Some(total)
        }
        fn term(&mut self) -> Option<f64> {
            // A line of a thousand parentheses must not exhaust the stack.
            self.profondeur += 1;
            if self.profondeur > 64 {
                return None;
            }
            let resultat = if let Some(signe) = self.next_char(['+', '-']) {
                let terme = self.term()?;
                if signe == '-' { -terme } else { terme }
            } else if self.next_char(['(', '(']).is_some() {
                let total = self.sum()?;
                self.next_char([')', ')'])?;
                total
            } else {
                let du_mot = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
                let fin = self.reste.find(|c| !du_mot(c)).unwrap_or(self.reste.len());
                let (mot, reste) = self.reste.split_at(fin);
                self.reste = reste;
                if mot.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
                    mot.parse().ok()?
                } else {
                    (self.valeur)(mot)?
                }
            };
            self.profondeur -= 1;
            Some(resultat)
        }
    }
    let connu = |nom: &str| {
        matches!(
            nom,
            "monitor_w"
                | "monitor_h"
                | "window_x"
                | "window_y"
                | "window_w"
                | "window_h"
                | "cursor_x"
                | "cursor_y"
        )
    };
    let mut lecture = Lecture {
        reste: texte,
        profondeur: 0,
        valeur: &|nom| connu(nom).then(|| valeur(nom)).flatten(),
    };
    let total = lecture.sum()?;
    (lecture.reste.trim().is_empty() && total.is_finite()).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_calculs() {
        let ecran = |nom: &str| match nom {
            "monitor_w" => Some(1280.0),
            "window_w" => Some(400.0),
            "cursor_x" => None,
            _ => Some(0.0),
        };
        for (ecrit, attendu) in [
            ("2+3*100", Some(302.0)),
            ("(5+5)*20", Some(200.0)),
            ("100-20-30", Some(50.0)),
            ("10/4", Some(2.5)),
            ("-100", Some(-100.0)),
            ("monitor_w-window_w-20", Some(860.0)),
            ("(monitor_w*0.5)", Some(640.0)),
            ("50%", None),
            ("1/0", None),
            ("cursor_x", None),
            ("largeur", None),
            ("(1", None),
            ("1)", None),
            ("", None),
            ("é", None),
        ] {
            assert_eq!(evaluate(ecrit, &ecran), attendu, "{ecrit}");
        }
        assert_eq!(evaluate(&"(".repeat(100_000), &ecran), None);
    }

    #[test]
    fn les_ecrans_designes() {
        let ecran = EcranVu {
            numero: 2,
            nom: Some("web".into()),
            rangees: 1,
            flottantes: 2,
            visibles: (1, 0),
            plein: None,
            moniteur: "HDMI-A-1".into(),
        };
        for (ecrit, designe) in [
            ("2", true),
            ("3", false),
            ("web", true),
            ("name:web", true),
            ("name:2", false),
            ("n[s:we]", true),
            ("n[e:x]", false),
            ("n[true]", false),
            ("r[1-3]", true),
            ("r[3-4]", false),
            ("w[tv1]", true),
            ("w[t2-4]", false),
            ("w[f2]", true),
            ("w[vf2]", false),
            ("w[v1]", true),
            ("w[3]", true),
            ("f[-1]", true),
            ("f[0]", false),
            ("r[1-3]w[t1]f[-1]", true),
            ("r[1-3]w[t2]", false),
            ("m[HDMI-A-1]", true),
            ("m[DP-1]", false),
            ("name:2", false),
            ("special:magic", false),
            ("w[", false),
            ("z[1]", false),
        ] {
            assert_eq!(Selecteur::parse(ecrit).matches(&ecran), designe, "{ecrit}");
        }
    }

    fn table_from(champs: &[(&str, Valeur)]) -> Valeur {
        let champs = champs.iter();
        Valeur::Table(champs.map(|(n, v)| ((*n).into(), v.clone())).collect())
    }

    fn class_field(motif: &str) -> (&'static str, Valeur) {
        ("match", table_from(&[("class", motif.into())]))
    }

    #[test]
    fn la_derniere_regle_l_emporte_et_un_nom_se_complete() {
        let profil = Profil {
            classe: "a".into(),
            ..Profil::default()
        };
        let bordure = |regles: &Regles| regles.judge(&profil, &[]).border();
        let mut regles = Regles::default();
        regles
            .add(
                1,
                &table_from(&[
                    ("name", "n".into()),
                    class_field("a"),
                    ("border_size", 10.into()),
                ]),
            )
            .unwrap();
        assert_eq!(bordure(&regles), Some(10.0));
        regles
            .add(
                2,
                &table_from(&[class_field("x|a"), ("border_size", 30.into())]),
            )
            .unwrap();
        assert_eq!(bordure(&regles), Some(30.0));
        // The first one keeps its place, so the second one wins again.
        regles
            .add(
                3,
                &table_from(&[("name", "n".into()), ("float", true.into())]),
            )
            .unwrap();
        assert_eq!(bordure(&regles), Some(30.0));
        assert_eq!(regles.judge(&profil, &[]).flotte, Some(true));
        regles.set_enabled(2, false);
        assert_eq!(bordure(&regles), Some(10.0));
        assert!(!regles.enabled(2) && regles.enabled(3));
    }

    #[test]
    fn les_criteres() {
        let profil = Profil {
            classe: "firefox".into(),
            flotte: true,
            ..Profil::default()
        };
        for (critere, valeur, convient) in [
            ("class", Valeur::from("fire.*"), true),
            ("class", "fire".into(), false),
            ("class", "Firefox".into(), false),
            ("class", "negative:mpv".into(), true),
            ("class", "negative:firefox".into(), false),
            ("class", "(".into(), false),
            ("title", "".into(), true),
            ("float", true.into(), true),
            ("float", "no".into(), false),
            ("fullscreen_state_internal", 0.into(), true),
            ("tag", "jeu".into(), true),
            ("tag", "travail".into(), false),
        ] {
            let mut regles = Regles::default();
            regles
                .add(
                    1,
                    &table_from(&[class_field("firefox"), ("tag", "+jeu".into())]),
                )
                .unwrap();
            let vise = ("match", table_from(&[(critere, valeur.clone())]));
            regles
                .add(2, &table_from(&[vise, ("pin", true.into())]))
                .unwrap();
            let epingle = regles.judge(&profil, &[]).epingle;
            assert_eq!(epingle, convient, "{critere} = {valeur:?}");
        }
        // Without a criterion, a rule aims at nobody.
        let mut regles = Regles::default();
        regles.add(1, &table_from(&[("pin", true.into())])).unwrap();
        assert!(!regles.judge(&profil, &[]).epingle);
    }

    #[test]
    fn ce_qu_hyprland_refuse_est_refuse() {
        for champ in [
            ("no_border", Valeur::from(true)),
            ("float", "yes".into()),
            ("size", table_from(&[("x", 1.into()), ("y", 2.into())])),
            ("size", "800".into()),
            ("opacity", "beaucoup".into()),
            ("border_color", "rouge".into()),
            ("fullscreen_state", "9".into()),
            ("match", table_from(&[("couleur", "x".into())])),
        ] {
            let lue = Regles::default().add(1, &table_from(std::slice::from_ref(&champ)));
            assert!(matches!(lue, Err(Refus::Faute(_))), "{champ:?}");
        }
        for champ in [
            ("gaps_out", Valeur::from("5")),
            ("inconnu", true.into()),
            (
                "layout_opts",
                table_from(&[("orientation", "travers".into())]),
            ),
        ] {
            let table = table_from(&[("workspace", 1.into()), champ.clone()]);
            let lue = Regles::default().add_screen(1, &table);
            assert!(matches!(lue, Err(Refus::Faute(_))), "{champ:?}");
        }
        assert!(Regles::default().add_screen(1, &table_from(&[])).is_err());
    }

    #[test]
    fn les_modes_de_couleur_et_les_bits_de_lecran() {
        let mut regles = Regles::default();
        regles
            .add_screen(
                1,
                &table_from(&[
                    ("workspace", 1.into()),
                    ("cm", "hdr".into()),
                    ("bitdepth", 10.into()),
                ]),
            )
            .unwrap();
        regles
            .add_screen(
                2,
                &table_from(&[
                    ("workspace", 2.into()),
                    ("cm", "srgb".into()),
                    ("sdrbrightness", 1.5.into()),
                    ("icc", "profile.icc".into()),
                ]),
            )
            .unwrap();
        let un = EcranVu {
            numero: 1,
            ..EcranVu::default()
        };
        let deux = EcranVu {
            numero: 2,
            ..EcranVu::default()
        };
        assert_eq!(regles.cm_of(&un), Some(Cm::Hdr));
        assert!(regles.cm_of(&un).unwrap().is_hdr());
        assert_eq!(regles.dix_bits_of(&un), Some(true));
        assert_eq!(regles.cm_of(&deux), Some(Cm::Srgb));
        assert_eq!(regles.dix_bits_of(&deux), None);
        // Accepted where it stands, without effect: the rule stays whole,
        // the field is only said.
        assert_eq!(
            regles.ecrans[1]
                .dits
                .iter()
                .map(|(nom, _)| nom.as_str())
                .collect::<Vec<_>>(),
            ["cm", "icc", "sdrbrightness"]
        );
        let sans = EcranVu::default();
        assert_eq!(regles.cm_of(&sans), None);
        assert_eq!(regles.dix_bits_of(&sans), None);
    }

    #[test]
    fn un_mode_de_couleur_inconnu_refuse_et_de_mauvais_bits_aussi() {
        let essais: [(&str, Valeur); 3] = [
            ("cm", "tetrahedrique".into()),
            ("bitdepth", 12.into()),
            ("bitdepth", "10".into()),
        ];
        for (champ, valeur) in essais {
            let table = table_from(&[("workspace", 1.into()), (champ, valeur.clone())]);
            let lue = Regles::default().add_screen(1, &table);
            assert!(matches!(lue, Err(Refus::Faute(_))), "{champ} = {valeur:?}");
        }
    }

    #[test]
    fn un_ecran_reprend_ce_qu_on_ne_lui_change_pas() {
        let mut regles = Regles::default();
        let haut = table_from(&[("top", 100.into())]);
        regles
            .add_screen(
                1,
                &table_from(&[("workspace", 1.into()), ("gaps_out", haut)]),
            )
            .unwrap();
        regles
            .add_screen(
                2,
                &table_from(&[("workspace", 1.into()), ("no_border", true.into())]),
            )
            .unwrap();
        let communs = Reglage::default();
        let un = EcranVu {
            numero: 1,
            ..EcranVu::default()
        };
        let regle = regles.resolve(&un, &communs);
        let haut = Marges {
            haut: 100.0,
            ..Marges::default()
        };
        assert_eq!((regle.autour, regle.bordure), (haut, 0.0));
        assert_eq!(regle.entre, communs.entre);
        assert_eq!(regles.resolve(&EcranVu::default(), &communs), communs);
    }

    /// The desktop makes room for a drawer, changes the layout while it is
    /// open, then closes it: only the room must go.
    #[test]
    fn a_disabled_call_takes_back_its_own_effects_only() {
        let ecran = EcranVu {
            numero: 1,
            moniteur: "DP-4".into(),
            ..EcranVu::default()
        };
        let communs = Reglage::default();
        let dire = |champ: &str, valeur: Valeur| {
            table_from(&[("workspace", "m[DP-4]".into()), (champ, valeur)])
        };
        let marge = |droite: i64| dire("gaps_out", table_from(&[("right", droite.into())]));
        let lire = |regles: &Regles| {
            let regle = regles.resolve(&ecran, &communs);
            (regle.autour.droite, regle.rangement)
        };
        let (maitre, dwindle) = (Rangement::Maitre, Rangement::Dwindle);

        // The layout comes after the drawer.
        let mut regles = Regles::default();
        regles.add_screen(1, &marge(956)).unwrap();
        regles
            .add_screen(2, &dire("layout", "master".into()))
            .unwrap();
        assert_eq!(lire(&regles), (956.0, maitre));
        regles.set_enabled(1, false);
        assert_eq!(lire(&regles), (communs.autour.droite, maitre));
        assert!(!regles.enabled(1) && regles.enabled(2));
        // Still one rule to whoever asks, without what was taken back.
        assert_eq!(regles.ecrans.len(), 1);
        assert!(regles.ecrans[0].actif);
        assert!(regles.ecrans[0].dits.iter().all(|(nom, _)| nom == "layout"));

        // The drawer comes after the layout, over a gap of the user.
        let mut regles = Regles::default();
        regles.add_screen(1, &marge(10)).unwrap();
        regles
            .add_screen(2, &dire("layout", "master".into()))
            .unwrap();
        regles.add_screen(3, &marge(956)).unwrap();
        assert_eq!(lire(&regles), (956.0, maitre));
        regles.set_enabled(3, false);
        assert_eq!(lire(&regles), (10.0, maitre));
        regles.set_enabled(3, true);
        assert_eq!(lire(&regles), (956.0, maitre));

        // A new call does not wake up what was disabled.
        regles.set_enabled(3, false);
        regles
            .add_screen(4, &dire("layout", "dwindle".into()))
            .unwrap();
        assert_eq!(lire(&regles), (10.0, dwindle));

        // `enabled = false` written in a rule turns the whole of it off.
        let eteinte = dire("enabled", false.into());
        regles.add_screen(5, &eteinte).unwrap();
        assert!(!regles.ecrans[0].actif);
        assert_eq!(regles.resolve(&ecran, &communs), communs);
    }

    /// A day of drawers does not pile up, and costs nothing to the others.
    #[test]
    fn the_calls_of_a_screen_rule_do_not_pile_up() {
        let mut regles = Regles::default();
        let dire = |champ: &str, valeur: Valeur| {
            table_from(&[("workspace", "m[DP-4]".into()), (champ, valeur)])
        };
        regles
            .add_screen(1, &dire("layout", "master".into()))
            .unwrap();
        for numero in 2..2000 {
            regles
                .add_screen(numero, &dire("gaps_out", 956.into()))
                .unwrap();
            regles.set_enabled(numero, false);
        }
        for numero in 2000..4000 {
            regles
                .add_screen(numero, &dire("border_size", 3.into()))
                .unwrap();
        }
        assert!(regles.ecrans[0].apports.len() <= APPORTS);
        let ecran = EcranVu {
            numero: 1,
            moniteur: "DP-4".into(),
            ..EcranVu::default()
        };
        let regle = regles.resolve(&ecran, &Reglage::default());
        assert_eq!((regle.rangement, regle.bordure), (Rangement::Maitre, 3.0));
        assert_eq!(regle.autour, Reglage::default().autour);
    }

    #[test]
    fn les_regles_de_la_presentation() {
        let mut regles = Regles::default();
        regles
            .add(
                1,
                &table_from(&[
                    ("match", table_from(&[("class", "a".into())])),
                    ("no_vrr", true.into()),
                ]),
            )
            .unwrap();
        regles
            .add(
                2,
                &table_from(&[
                    ("match", table_from(&[("class", "b".into())])),
                    ("immediate", true.into()),
                ]),
            )
            .unwrap();
        regles
            .add(
                3,
                &table_from(&[
                    ("match", table_from(&[("class", "c".into())])),
                    ("immediate", false.into()),
                ]),
            )
            .unwrap();
        let un = Profil {
            classe: "a".into(),
            ..Profil::default()
        };
        let jugement = regles.judge(&un, &[]);
        assert!(jugement.sans_vrr, "no_vrr n'a pas été retenu");
        assert_eq!(jugement.immediat, None);
        let deux = Profil {
            classe: "b".into(),
            ..Profil::default()
        };
        let jugement = regles.judge(&deux, &[]);
        assert_eq!(jugement.immediat, Some(true));
        let trois = Profil {
            classe: "c".into(),
            ..Profil::default()
        };
        let jugement = regles.judge(&trois, &[]);
        assert_eq!(jugement.immediat, Some(false));
    }
}
