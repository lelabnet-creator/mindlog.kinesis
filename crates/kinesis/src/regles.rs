//! Les règles de fenêtres et d'écrans : `hl.window_rule`, `hl.workspace_rule`.
//!
//! Elles se lisent et se jugent comme dans Hyprland : la dernière qui convient
//! l'emporte, effet par effet, et une règle nommée deux fois se complète.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use kinesis_config::Valeur;
use kinesis_core::tuiles::{Orientation, Rangement, Regles as Reglage};
use kinesis_core::{Marges, Plein};
use regex::Regex;
use serde_json::Value as Json;
use tracing::warn;

use crate::hl::{self, Lieu, Lu, Refus, faute};
use crate::reglages::Couleur;

/// Deux nombres à calculer, comme `monitor_w*0.5 200`.
pub type Paire = [String; 2];

/// Ce qu'une règle fait à une fenêtre.
#[derive(Debug, Clone, PartialEq)]
pub enum Effet {
    Flotter(bool),
    Couvrir(bool),
    Maximiser(bool),
    /// Ce que Kinesis montre, et ce qu'il dit au client.
    EtatPlein(u8, u8),
    Epingler(bool),
    Centrer(bool),
    Pseudo(bool),
    Taille(Paire),
    Position(Paire),
    Mini(Paire),
    Maxi(Paire),
    /// L'écran où s'ouvrir, et s'il faut rester où l'on est. Rien : ici.
    Ecran(Option<(Lieu, bool)>),
    SansActivation(bool),
    SansClavier(bool),
    SansSurvol(bool),
    Bordure(f64),
    /// Active, puis inactive.
    Teintes(Vec<Couleur>),
    Opacite([f32; 3]),
    Decorer(bool),
    Taire(Vec<String>),
    Garder(Duration),
    Etiqueter(String),
}

/// Ce que toutes les règles réunies font d'une fenêtre.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Jugement {
    pub flotte: Option<bool>,
    couvre: bool,
    maximise: bool,
    etat_plein: Option<(u8, u8)>,
    pub epingle: bool,
    pub centre: bool,
    pub pseudo: bool,
    pub taille: Option<Paire>,
    pub position: Option<Paire>,
    pub mini: Option<Paire>,
    pub maxi: Option<Paire>,
    pub ecran: Option<(Lieu, bool)>,
    pub sans_activation: bool,
    pub sans_clavier: bool,
    pub sans_survol: bool,
    bordure: Option<f64>,
    pub teintes: Vec<Couleur>,
    /// Active, inactive, en plein écran.
    pub opacite: Option<[f32; 3]>,
    nue: bool,
    /// Les demandes du client qu'on n'écoute pas.
    tus: Vec<String>,
    pub garde: Duration,
    pub etiquettes: BTreeSet<String>,
}

impl Jugement {
    pub fn appliquer(&mut self, effet: &Effet) {
        match effet.clone() {
            Effet::Flotter(oui) => self.flotte = Some(oui),
            Effet::Couvrir(oui) => self.couvre = oui,
            Effet::Maximiser(oui) => self.maximise = oui,
            Effet::EtatPlein(montre, dit) => self.etat_plein = Some((montre, dit)),
            Effet::Epingler(oui) => self.epingle = oui,
            Effet::Centrer(oui) => self.centre = oui,
            Effet::Pseudo(oui) => self.pseudo = oui,
            Effet::Taille(paire) => self.taille = Some(paire),
            Effet::Position(paire) => self.position = Some(paire),
            Effet::Mini(paire) => self.mini = Some(paire),
            Effet::Maxi(paire) => self.maxi = Some(paire),
            Effet::Ecran(ecran) => self.ecran = ecran,
            Effet::SansActivation(oui) => self.sans_activation = oui,
            Effet::SansClavier(oui) => self.sans_clavier = oui,
            Effet::SansSurvol(oui) => self.sans_survol = oui,
            Effet::Bordure(epaisseur) => self.bordure = Some(epaisseur),
            Effet::Teintes(teintes) => self.teintes = teintes,
            Effet::Opacite(opacite) => self.opacite = Some(opacite),
            Effet::Decorer(oui) => self.nue = !oui,
            Effet::Taire(demandes) => self.tus = demandes,
            Effet::Garder(delai) => self.garde = delai,
            Effet::Etiqueter(mot) => etiqueter(&mut self.etiquettes, &mot),
        }
    }

    /// Comment elle couvre son écran en s'ouvrant.
    pub fn plein(&self) -> Option<Plein> {
        match self.etat_plein {
            Some((1, _)) => Some(Plein::Maximise),
            Some((2.., _)) => Some(Plein::Entier),
            _ if self.maximise => Some(Plein::Maximise),
            _ => self.couvre.then_some(Plein::Entier),
        }
    }

    /// Vrai si l'on n'écoute pas le client qui demande à couvrir l'écran.
    pub fn refuse(&self, plein: Plein) -> bool {
        let demande = match plein {
            Plein::Entier => "fullscreen",
            Plein::Maximise => "maximize",
        };
        self.tus.iter().any(|tu| tu == demande)
    }

    /// L'état annoncé au client, s'il diffère de ce qu'on montre.
    pub fn dit(&self) -> Option<u8> {
        self.etat_plein.map(|(_, dit)| dit)
    }

    /// L'épaisseur de sa bordure, si elle n'a pas celle des autres.
    pub fn bordure(&self) -> Option<f64> {
        if self.nue { Some(0.0) } else { self.bordure }
    }
}

/// `+mot` met une étiquette, `-mot` l'ôte, `mot` fait l'un ou l'autre.
pub fn etiqueter(etiquettes: &mut BTreeSet<String>, ordre: &str) {
    if let Some(mot) = ordre.strip_prefix('-') {
        etiquettes.remove(mot);
    } else if let Some(mot) = ordre.strip_prefix('+') {
        etiquettes.insert(mot.to_owned());
    } else if !etiquettes.remove(ordre) {
        etiquettes.insert(ordre.to_owned());
    }
}

/// Une fenêtre, vue par les règles.
#[derive(Debug, Clone, Default)]
pub struct Profil {
    pub classe: String,
    pub titre: String,
    pub classe_initiale: String,
    pub titre_initial: String,
    pub flotte: bool,
    pub epinglee: bool,
    pub active: bool,
    /// 0, 1 maximisée, 2 en plein écran ; puis ce qui est dit au client.
    pub plein: u8,
    pub dit: u8,
    pub etiquettes: BTreeSet<String>,
    pub ecran: EcranVu,
}

/// Un écran virtuel, vu par les règles.
#[derive(Debug, Clone, Default)]
pub struct EcranVu {
    pub numero: u32,
    /// Le nom qu'on lui a donné, s'il en a un.
    pub nom: Option<String>,
    pub rangees: usize,
    pub flottantes: usize,
    /// Rangées, puis flottantes, qu'un plein écran ne cache pas.
    pub visibles: (usize, usize),
    pub plein: Option<Plein>,
    pub moniteur: String,
}

/// Les écrans qui ont un nom et pas de numéro en reçoivent un à partir d'ici.
pub const NOMMES: u32 = 1 << 31;

impl EcranVu {
    fn nom(&self) -> Cow<'_, str> {
        match &self.nom {
            Some(nom) => nom.into(),
            None => self.numero.to_string().into(),
        }
    }
}

/// Les écrans que désigne une règle : `3`, `r[1-3]`, `w[tv1]f[-1]`…
#[derive(Debug, Clone, PartialEq)]
struct Selecteur(Vec<Condition>);

#[derive(Debug, Clone, PartialEq)]
enum Condition {
    Jamais,
    Entre(u32, u32),
    /// Nommé ou non ; puis un nom entier, son début ou sa fin.
    Nomme(bool),
    Nom(String),
    Debut(String),
    Fin(String),
    /// Tant de fenêtres : les rangées, les flottantes ou les deux, et si seules
    /// comptent les visibles.
    Fenetres(Option<bool>, bool, usize, usize),
    /// -1 aucune, 0 en plein écran, 1 maximisée.
    Plein(i8),
    Moniteur(String),
}

/// `4` ou `2-4`.
fn plage<T: std::str::FromStr + Copy>(texte: &str) -> Option<(T, T)> {
    let (de, a) = texte.split_once('-').unwrap_or((texte, texte));
    Some((de.parse().ok()?, a.parse().ok()?))
}

impl Selecteur {
    /// `web` ou `name:web`.
    fn nom(texte: &str) -> Option<&str> {
        let nom = texte.strip_prefix("name:");
        nom.or_else(|| {
            let simple = !texte.contains(['[', ']']) && !texte.starts_with("special");
            simple.then_some(texte)
        })
        .filter(|nom| !nom.is_empty())
    }

    fn lire(texte: &str) -> Self {
        if let Ok(numero) = texte.parse() {
            return Self(vec![Condition::Entre(numero, numero)]);
        }
        if let Some(nom) = Self::nom(texte) {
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
                "r" => plage(contenu).map(|(de, a)| Condition::Entre(de, a)),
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
                    // Ni groupe, ni comptage des épinglées, pour l'instant.
                    plage(chiffres)
                        .filter(|_| !genres.contains(['g', 'p']))
                        .map(|(de, a)| Condition::Fenetres(genre, genres.contains('v'), de, a))
                }
                "n" => match (contenu, contenu.split_once(':')) {
                    ("true" | "false", _) => Some(Condition::Nomme(contenu == "true")),
                    (_, Some(("s", debut))) => Some(Condition::Debut(debut.to_owned())),
                    (_, Some(("e", fin))) => Some(Condition::Fin(fin.to_owned())),
                    _ => None,
                },
                // Aucun écran n'est spécial, pour l'instant.
                "s" if contenu == "false" => continue,
                _ => None,
            };
            conditions.push(condition.unwrap_or(Condition::Jamais));
        }
        Self(conditions)
    }

    fn designe(&self, ecran: &EcranVu) -> bool {
        self.0.iter().all(|condition| match condition {
            Condition::Jamais => false,
            Condition::Entre(de, a) => (*de..=*a).contains(&ecran.numero),
            Condition::Nomme(voulu) => (ecran.numero >= NOMMES) == *voulu,
            Condition::Nom(nom) => ecran.nom() == *nom,
            Condition::Debut(debut) => ecran.nom().starts_with(debut),
            Condition::Fin(fin) => ecran.nom().ends_with(fin),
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

    /// L'unique écran désigné par son numéro ou son nom.
    fn seul(&self) -> Option<Lieu> {
        match &self.0[..] {
            [Condition::Entre(de, a)] if de == a && *de > 0 => Some(Lieu::Numero(*de)),
            [Condition::Nom(nom)] => Some(Lieu::Nomme(nom.clone())),
            _ => None,
        }
    }
}

/// Un texte attendu : la classe entière doit convenir, pas un morceau.
#[derive(Debug, Clone)]
pub struct Motif {
    /// Aucune, elle est mal écrite : rien ne lui convient.
    expression: Option<Regex>,
    contraire: bool,
}

impl Motif {
    pub fn lire(texte: &str) -> Self {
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

    pub fn convient(&self, texte: &str) -> bool {
        self.expression
            .as_ref()
            .is_some_and(|e| e.is_match(texte) != self.contraire)
    }
}

/// Ce que doit être une fenêtre pour qu'une règle la concerne.
#[derive(Debug, Clone)]
enum Critere {
    Texte(fn(&Profil) -> &str, Motif),
    Etiquette(Motif),
    Logique(fn(&Profil) -> bool, bool),
    Plein(fn(&Profil) -> u8, i64),
    Ecran(Selecteur),
    Jamais,
}

fn logique(valeur: &Valeur) -> Option<bool> {
    match valeur {
        Valeur::Logique(logique) => Some(*logique),
        Valeur::Entier(entier) => Some(*entier != 0),
        Valeur::Texte(texte) => Some(!matches!(texte.as_str(), "" | "0" | "false" | "no" | "off")),
        _ => None,
    }
}

fn ecrit(valeur: &Valeur) -> Option<String> {
    match valeur {
        Valeur::Texte(texte) => Some(texte.clone()),
        Valeur::Entier(entier) => Some(entier.to_string()),
        Valeur::Nombre(nombre) => Some(nombre.to_string()),
        Valeur::Logique(logique) => Some(logique.to_string()),
        _ => None,
    }
}

impl Critere {
    fn lire(nom: &str, valeur: &Valeur) -> Lu<Self> {
        let Some(texte) = ecrit(valeur) else {
            return faute(format!("match.{nom} : une valeur simple est attendue"));
        };
        let motif = |quoi| Self::Texte(quoi, Motif::lire(&texte));
        let est = |quoi| Self::Logique(quoi, logique(valeur).unwrap_or(false));
        let entier = |quoi| texte.parse().map_or(Self::Jamais, |n| Self::Plein(quoi, n));
        Ok(match nom {
            "class" => motif(|p| &p.classe),
            "title" => motif(|p| &p.titre),
            "initial_class" => motif(|p| &p.classe_initiale),
            "initial_title" => motif(|p| &p.titre_initial),
            "tag" => Self::Etiquette(Motif::lire(&texte)),
            "float" => est(|p| p.flotte),
            "pin" => est(|p| p.epinglee),
            "focus" => est(|p| p.active),
            "fullscreen" => est(|p| p.plein != 0),
            // Kinesis n'a encore ni X11, ni groupe, ni dialogue modal.
            "xwayland" | "group" | "modal" => est(|_| false),
            "fullscreen_state_internal" => entier(|p| p.plein),
            "fullscreen_state_client" => entier(|p| p.dit),
            "workspace" => Self::Ecran(Selecteur::lire(&texte)),
            "content" | "xdg_tag" => motif(|_| ""),
            "namespace" => Self::Jamais,
            _ => return faute(format!("match : critère inconnu « {nom} »")),
        })
    }

    fn convient(&self, profil: &Profil, etiquettes: &BTreeSet<String>) -> bool {
        match self {
            Self::Texte(quoi, motif) => motif.convient(quoi(profil)),
            Self::Etiquette(motif) if motif.contraire => {
                let mut toutes = profil.etiquettes.union(etiquettes);
                toutes.all(|mot| motif.convient(mot))
            }
            Self::Etiquette(motif) => {
                let mut toutes = profil.etiquettes.union(etiquettes);
                toutes.any(|mot| motif.convient(mot))
            }
            Self::Logique(quoi, voulu) => quoi(profil) == *voulu,
            Self::Plein(quoi, voulu) => i64::from(quoi(profil)) == *voulu,
            Self::Ecran(selecteur) => selecteur.designe(&profil.ecran),
            Self::Jamais => false,
        }
    }
}

/// Une règle de fenêtres.
#[derive(Debug, Clone)]
pub struct Regle {
    numero: u64,
    nom: Option<String>,
    actif: bool,
    criteres: Vec<Critere>,
    effets: Vec<(String, Effet)>,
}

/// Ce qu'une règle change à un écran.
#[derive(Debug, Clone, PartialEq)]
enum EffetEcran {
    Entre(Marges),
    Autour(Marges),
    Bordure(f64),
    Decorer(bool),
    Ranger(Rangement),
    Orienter(Orientation),
    Garder(bool),
    /// Quand on le crée et qu'il est vide.
    Lancer(String),
    Nommer(String),
}

#[derive(Debug, Clone)]
pub struct RegleEcran {
    numero: u64,
    /// Les écrans, tels que la configuration les a écrits.
    pub ecrit: String,
    pub actif: bool,
    selecteur: Selecteur,
    effets: Vec<(String, EffetEcran)>,
    /// Ce que dit la règle, même ce qui n'a pas encore d'effet.
    pub dits: Vec<(String, Valeur)>,
}

#[derive(Debug, Default)]
pub struct Regles {
    fenetres: Vec<Regle>,
    pub ecrans: Vec<RegleEcran>,
    /// Vrai tant que les fenêtres ouvertes ne les ont pas suivies.
    pub changees: bool,
}

/// Remplace l'effet de ce nom, ou l'ajoute à la fin.
fn completer<T>(effets: &mut Vec<(String, T)>, nouveaux: Vec<(String, T)>) {
    for (nom, effet) in nouveaux {
        effets.retain(|(autre, _)| *autre != nom);
        effets.push((nom, effet));
    }
    // Dans une même règle, `float` l'emporte sur `tile`.
    effets.sort_by_key(|(nom, _)| nom != "tile");
}

/// Les champs d'une table, dans un ordre qui ne dépend pas de Lua.
fn champs(table: &Valeur) -> Lu<Vec<(&str, &Valeur)>> {
    let Valeur::Table(paires) = table else {
        return faute("une table est attendue");
    };
    let mut champs: Vec<_> = paires
        .iter()
        .map(|(nom, valeur)| (nom.texte().unwrap_or("?"), valeur))
        .collect();
    champs.sort_by_key(|(nom, _)| *nom);
    Ok(champs)
}

/// Ce qui est compris mais n'a pas encore d'effet : le ticket, et quoi.
pub type Attentes = Vec<(&'static str, String)>;

/// Lit des effets, et met de côté ceux que Kinesis ne sait pas encore faire.
fn trier<'a, T>(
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
            Err(Refus::Faute(message)) => return faute(format!("{nom} : {message}")),
        }
    }
    Ok(effets)
}

/// Les effets d'une table sans critère, comme celle de `hl.exec_cmd`.
pub fn effets(table: &Valeur, attentes: &mut Attentes) -> Lu<Vec<(String, Effet)>> {
    trier(champs(table)?, effet, attentes)
}

/// L'effet que donne `hl.dsp.window.set_prop`. Rien : `unset`, ou ce que
/// Kinesis fait déjà.
pub fn propriete(nom: &str, valeur: &Valeur) -> Lu<Option<Effet>> {
    match (effet(nom, valeur), valeur) {
        (_, Valeur::Texte(texte)) if texte == "unset" => Ok(None),
        // Tout y est écrit en texte, même vrai et faux.
        (Err(Refus::Faute(_)), Valeur::Texte(_)) => {
            effet(nom, &(logique(valeur) == Some(true)).into())
        }
        (lu, _) => lu,
    }
}

impl Regles {
    /// `hl.window_rule`.
    pub fn ajouter(&mut self, numero: u64, table: &Valeur) -> Lu<Attentes> {
        let mut attentes = Attentes::new();
        let nom = table.champ("name").and_then(ecrit);
        let actif = table.champ("enabled").and_then(logique).unwrap_or(true);
        let criteres = match table.champ("match") {
            None => Vec::new(),
            Some(criteres) => champs(criteres)?
                .into_iter()
                .map(|(nom, valeur)| Critere::lire(nom, valeur))
                .collect::<Lu<_>>()?,
        };
        let autres = champs(table)?.into_iter();
        let autres = autres.filter(|(nom, _)| !matches!(*nom, "name" | "enabled" | "match"));
        let mut effets = Vec::new();
        completer(&mut effets, trier(autres, effet, &mut attentes)?);
        self.changees = true;
        let deja = nom.as_ref().and_then(|nom| {
            let mut regles = self.fenetres.iter_mut();
            regles.find(|regle| regle.nom.as_ref() == Some(nom))
        });
        if let Some(regle) = deja {
            // La place reste, et l'objet rendu désigne désormais celle-ci.
            (regle.numero, regle.actif) = (numero, actif);
            if !criteres.is_empty() {
                regle.criteres = criteres;
            }
            completer(&mut regle.effets, effets);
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

    /// `hl.workspace_rule`.
    pub fn ajouter_un_ecran(&mut self, numero: u64, table: &Valeur) -> Lu<Attentes> {
        let mut attentes = Attentes::new();
        let Some(ecrit) = table.champ("workspace").and_then(ecrit) else {
            return faute("workspace est attendu");
        };
        if ecrit.starts_with("special") {
            attentes.push(("FEN-3", format!("workspace = {ecrit}")));
        }
        let actif = table.champ("enabled").and_then(logique).unwrap_or(true);
        let autres = champs(table)?.into_iter();
        let autres = autres.filter(|(nom, _)| !matches!(*nom, "workspace" | "enabled"));
        let autres: Vec<_> = autres.collect();
        let dits = autres.iter();
        let dits = dits.map(|(nom, v)| ((*nom).to_owned(), (*v).clone()));
        let dits = dits.collect();
        let effets = trier(autres, effet_d_ecran, &mut attentes)?;
        self.changees = true;
        if let Some(regle) = self.ecrans.iter_mut().find(|r| r.ecrit == ecrit) {
            (regle.numero, regle.actif) = (numero, actif);
            completer(&mut regle.effets, effets);
            completer(&mut regle.dits, dits);
        } else {
            self.ecrans.push(RegleEcran {
                numero,
                selecteur: Selecteur::lire(&ecrit),
                ecrit,
                actif,
                effets,
                dits,
            });
        }
        Ok(attentes)
    }

    pub fn est_vide(&self) -> bool {
        self.fenetres.is_empty() && self.ecrans.is_empty()
    }

    fn interrupteur(&mut self, numero: u64) -> Option<&mut bool> {
        let fenetres = self.fenetres.iter_mut().map(|r| (r.numero, &mut r.actif));
        let ecrans = self.ecrans.iter_mut().map(|r| (r.numero, &mut r.actif));
        let mut toutes = fenetres.chain(ecrans);
        Some(toutes.find(|(n, _)| *n == numero)?.1)
    }

    /// `set_enabled`, sur ce qu'a rendu l'une des deux.
    pub fn activer(&mut self, numero: u64, voulu: bool) {
        if let Some(actif) = self.interrupteur(numero) {
            *actif = voulu;
            self.changees = true;
        }
    }

    pub fn active(&mut self, numero: u64) -> bool {
        self.interrupteur(numero).is_some_and(|actif| *actif)
    }

    /// Ce que les règles font de cette fenêtre. `propres` sont celles du
    /// lancement qui l'a ouverte.
    pub fn juger(&self, profil: &Profil, propres: &[(String, Effet)]) -> Jugement {
        let mut jugement = Jugement::default();
        // Une étiquette mise par une règle peut en appeler une autre ; deux
        // qui se contredisent s'arrêtent là.
        for _ in 0..8 {
            let etiquettes = std::mem::take(&mut jugement).etiquettes;
            for regle in &self.fenetres {
                if regle.actif
                    && !regle.criteres.is_empty()
                    && regle
                        .criteres
                        .iter()
                        .all(|c| c.convient(profil, &etiquettes))
                {
                    for (_, effet) in &regle.effets {
                        jugement.appliquer(effet);
                    }
                }
            }
            for (_, effet) in propres {
                jugement.appliquer(effet);
            }
            if jugement.etiquettes == etiquettes {
                break;
            }
        }
        jugement
    }

    fn effets_d_ecran<'a>(&'a self, ecran: &'a EcranVu) -> impl Iterator<Item = &'a EffetEcran> {
        let siennes = self.ecrans.iter();
        siennes
            .filter(|regle| regle.actif && regle.selecteur.designe(ecran))
            .flat_map(|regle| regle.effets.iter().map(|(_, effet)| effet))
    }

    /// Les réglages de cet écran, à partir de ceux de tous.
    pub fn regler(&self, ecran: &EcranVu, communs: &Reglage) -> Reglage {
        let mut reglage = communs.clone();
        let mut nu = false;
        for effet in self.effets_d_ecran(ecran) {
            match effet {
                EffetEcran::Entre(marges) => reglage.entre = *marges,
                EffetEcran::Autour(marges) => reglage.autour = *marges,
                EffetEcran::Bordure(epaisseur) => reglage.bordure = *epaisseur,
                EffetEcran::Decorer(oui) => nu = !oui,
                EffetEcran::Ranger(rangement) => reglage.rangement = *rangement,
                EffetEcran::Orienter(sens) => reglage.maitre.orientation = *sens,
                EffetEcran::Garder(_) | EffetEcran::Lancer(_) | EffetEcran::Nommer(_) => {}
            }
        }
        if nu {
            reglage.bordure = 0.0;
        }
        reglage
    }

    /// Ce qu'il faut lancer dans cet écran qu'on vient de créer.
    pub fn a_lancer(&self, ecran: &EcranVu) -> Option<String> {
        let effets = self.effets_d_ecran(ecran);
        effets
            .filter_map(|effet| match effet {
                EffetEcran::Lancer(commande) => Some(commande.clone()),
                _ => None,
            })
            .last()
    }

    /// Le nom que les règles donnent à l'écran de ce numéro.
    pub fn nom(&self, numero: u32) -> Option<&str> {
        let siennes = self.ecrans.iter().filter(|regle| regle.actif);
        siennes
            .filter(|regle| regle.selecteur.seul() == Some(Lieu::Numero(numero)))
            .flat_map(|regle| &regle.effets)
            .filter_map(|(_, effet)| match effet {
                EffetEcran::Nommer(nom) => Some(nom.as_str()),
                _ => None,
            })
            .next_back()
    }

    /// Le numéro de l'écran que les règles appellent ainsi.
    pub fn nomme(&self, nom: &str) -> Option<u32> {
        let numeros = self.ecrans.iter().filter_map(|r| r.selecteur.seul());
        let mut numeros = numeros.filter_map(|lieu| match lieu {
            Lieu::Numero(numero) => Some(numero),
            _ => None,
        });
        numeros.find(|numero| self.nom(*numero) == Some(nom))
    }

    /// Les écrans qui existent même vides.
    pub fn permanents(&self) -> impl Iterator<Item = Lieu> {
        let actives = self.ecrans.iter().filter(|regle| regle.actif);
        actives
            .filter(|regle| {
                let mut effets = regle.effets.iter();
                effets.any(|(_, effet)| *effet == EffetEcran::Garder(true))
            })
            .filter_map(|regle| regle.selecteur.seul())
    }
}

/// Les effets vrais ou faux que Kinesis n'a pas encore. Sans ticket, il fait
/// déjà ce qu'ils demandent.
const LOGIQUES: &[(&str, &str)] = &[
    ("persistent_size", "STO-1"),
    ("allows_input", "X11-1"),
    ("dim_around", "REN-1"),
    ("focus_on_activate", "PRO-1"),
    ("keep_aspect_ratio", "ENT-1"),
    ("nearest_neighbor", "REN-1"),
    ("no_anim", ""),
    ("no_blur", ""),
    ("no_dim", ""),
    ("no_max_size", "PAR-1"),
    ("no_shadow", ""),
    ("no_glow", ""),
    ("no_shortcuts_inhibit", ""),
    ("opaque", "REN-1"),
    ("force_rgbx", "REN-1"),
    ("sync_fullscreen", ""),
    ("immediate", "AFF-5"),
    ("xray", "REN-1"),
    ("render_unfocused", "PRO-3"),
    ("no_screen_share", "PRO-2"),
    ("no_vrr", ""),
    ("stay_focused", "PAR-1"),
    ("confine_pointer", "PRO-3"),
    ("no_auto_hdr", ""),
    ("no_xdg_drags", ""),
    ("no_wobble", ""),
];

/// Les autres effets que Kinesis n'a pas encore.
const A_VENIR: &[(&str, &str)] = &[
    ("rounding", "REN-1"),
    ("rounding_power", "REN-1"),
    ("scrolling_width", "RAN-2"),
    ("scroll_mouse", "ENT-1"),
    ("scroll_touchpad", "ENT-1"),
    ("monitor", "AFF-2"),
    ("group", "FEN-3"),
    ("content", "AFF-5"),
    ("animation", "REN-1"),
    ("idle_inhibit", "PRO-1"),
];

/// Un effet de `hl.window_rule`.
fn effet(nom: &str, valeur: &Valeur) -> Lu<Option<Effet>> {
    let oui = || match valeur {
        Valeur::Logique(_) | Valeur::Entier(_) => Ok(logique(valeur) == Some(true)),
        _ => faute("vrai ou faux est attendu"),
    };
    let nombre = || match hl::nombre(Some(valeur)) {
        Some(nombre) if nombre >= 0.0 => Ok(nombre),
        _ => faute("un nombre positif est attendu"),
    };
    let texte = || match valeur {
        Valeur::Texte(texte) => Ok(texte.as_str()),
        _ => faute("un texte est attendu"),
    };
    Ok(Some(match nom {
        "float" => Effet::Flotter(oui()?),
        "tile" => Effet::Flotter(!oui()?),
        "fullscreen" => Effet::Couvrir(oui()?),
        "maximize" => Effet::Maximiser(oui()?),
        "pin" => Effet::Epingler(oui()?),
        "center" => Effet::Centrer(oui()?),
        "pseudo" => Effet::Pseudo(oui()?),
        "no_initial_focus" => Effet::SansActivation(oui()?),
        "no_focus" => Effet::SansClavier(oui()?),
        "no_follow_mouse" => Effet::SansSurvol(oui()?),
        "decorate" => Effet::Decorer(oui()?),
        "border_size" => Effet::Bordure(nombre()?.round()),
        "no_close_for" => Effet::Garder(Duration::from_secs_f64(nombre()?.min(1e9) / 1000.0)),
        "size" => return Ok(paire(nom, valeur)?.map(Effet::Taille)),
        "move" => return Ok(paire(nom, valeur)?.map(Effet::Position)),
        "min_size" => return Ok(paire(nom, valeur)?.map(Effet::Mini)),
        "max_size" => return Ok(paire(nom, valeur)?.map(Effet::Maxi)),
        "tag" => Effet::Etiqueter(match texte()? {
            // Une règle met une étiquette : elle ne la fait pas aller et venir.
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
                _ => return faute("deux nombres de 0 à 3 sont attendus"),
            }
        }
        "workspace" => {
            let entier = ecrit(valeur).unwrap_or_default();
            let (silencieux, lieu) = match entier.strip_suffix("silent") {
                Some(lieu) => (true, lieu.trim()),
                None => (false, entier.trim()),
            };
            match lieu {
                "" => return faute("un écran est attendu"),
                "unset" => Effet::Ecran(None),
                lieu => Effet::Ecran(Some((Lieu::lire(&lieu.into())?, silencieux))),
            }
        }
        "opacity" => {
            let entier = ecrit(valeur).unwrap_or_default();
            let mots = entier.split_whitespace().filter(|mot| *mot != "override");
            let forces: Option<Vec<f32>> = mots.map(|mot| mot.parse().ok()).collect();
            let forces = forces.unwrap_or_default();
            if !forces.iter().all(|force| (0.0..=1.0).contains(force)) {
                return faute("des nombres de 0 à 1 sont attendus");
            }
            Effet::Opacite(match forces[..] {
                [une] => [une; 3],
                [active, inactive] => [active, inactive, active],
                [active, inactive, pleine] => [active, inactive, pleine],
                _ => return faute("un à trois nombres sont attendus"),
            })
        }
        "border_color" => Effet::Teintes(teintes(valeur)?),
        _ => {
            if let Some((_, ticket)) = LOGIQUES.iter().find(|(connu, _)| *connu == nom) {
                return if oui()? && !ticket.is_empty() {
                    Err(Refus::PlusTard(ticket))
                } else {
                    Ok(None)
                };
            }
            return match A_VENIR.iter().find(|(connu, _)| *connu == nom) {
                Some(_) if nom == "rounding" && nombre()? == 0.0 => Ok(None),
                Some((_, ticket)) => Err(Refus::PlusTard(ticket)),
                None => faute("effet inconnu"),
            };
        }
    }))
}

/// Une couleur, puis celle des inactives ; ou un dégradé, dont on garde la
/// première.
fn teintes(valeur: &Valeur) -> Lu<Vec<Couleur>> {
    // Un angle, comme `45deg`, ne sert qu'à un dégradé.
    let mots: Vec<Valeur> = match valeur {
        Valeur::Texte(texte) => {
            let mots = kinesis_config::mots(texte).into_iter();
            let couleurs = mots.filter(|mot| mot.contains(['(', '#', 'x']));
            couleurs.map(Valeur::from).collect()
        }
        _ => vec![valeur.clone()],
    };
    let teintes: Vec<Couleur> = mots
        .iter()
        .take(2)
        .map(|mot| match hl::couleur("couleur", mot)? {
            Json::String(texte) => texte.try_into().map_err(Refus::Faute),
            _ => faute("une couleur est attendue"),
        })
        .collect::<Lu<_>>()?;
    if teintes.is_empty() {
        return faute("une couleur est attendue");
    }
    Ok(teintes)
}

fn paire(nom: &str, valeur: &Valeur) -> Lu<Option<Paire>> {
    let mots: Vec<String> = match valeur {
        Valeur::Texte(texte) => kinesis_config::mots(texte),
        Valeur::Table(paires) if valeur.champ("x").is_none() => {
            paires.iter().filter_map(|(_, v)| ecrit(v)).collect()
        }
        _ => Vec::new(),
    };
    let Ok(paire) = Paire::try_from(mots) else {
        return faute("deux valeurs sont attendues, comme \"800 600\" ou {800, 600}");
    };
    // Comme Hyprland : elle est acceptée, mais ne sert pas.
    if paire
        .iter()
        .any(|mot| calculer(mot, &|_| Some(997.3)).is_none())
    {
        warn!("{nom} : « {} {} » ne se calcule pas", paire[0], paire[1]);
        return Ok(None);
    }
    Ok(Some(paire))
}

/// `hl.layer_rule` : on dit ses fautes, son effet viendra avec les couches.
pub fn verifier_une_couche(table: &Valeur) -> Lu<()> {
    for (nom, valeur) in champs(table)? {
        match nom {
            "match" => {
                for (nom, valeur) in champs(valeur)? {
                    Critere::lire(nom, valeur)?;
                }
            }
            "above_lock" | "animation" | "blur" | "blur_popups" | "dim_around" | "enabled"
            | "ignore_alpha" | "name" | "no_anim" | "no_screen_share" | "order" | "xray" => {}
            _ => return faute(format!("{nom} : effet inconnu")),
        }
    }
    Ok(())
}

/// Un effet de `hl.workspace_rule`.
fn effet_d_ecran(nom: &str, valeur: &Valeur) -> Lu<Option<EffetEcran>> {
    let oui = || match valeur {
        Valeur::Logique(_) | Valeur::Entier(_) => Ok(logique(valeur) == Some(true)),
        _ => faute("vrai ou faux est attendu"),
    };
    let nombre = |valeur: &Valeur| match valeur {
        Valeur::Entier(_) | Valeur::Nombre(_) => hl::nombre(Some(valeur)),
        _ => None,
    };
    let marges = || match valeur {
        Valeur::Table(_) => {
            let cote = |nom| valeur.champ(nom).and_then(nombre).unwrap_or(0.0);
            Ok(Marges {
                haut: cote("top"),
                droite: cote("right"),
                bas: cote("bottom"),
                gauche: cote("left"),
            })
        }
        _ => match nombre(valeur) {
            Some(ecart) => Ok(ecart.into()),
            None => faute("un nombre, ou une table top, right, bottom, left, est attendu"),
        },
    };
    Ok(Some(match nom {
        "gaps_in" => EffetEcran::Entre(marges()?),
        "gaps_out" => EffetEcran::Autour(marges()?),
        "border_size" => match nombre(valeur) {
            Some(epaisseur) if epaisseur >= 0.0 => EffetEcran::Bordure(epaisseur.round()),
            _ => return faute("un nombre positif est attendu"),
        },
        "no_border" => EffetEcran::Decorer(!oui()?),
        "decorate" => EffetEcran::Decorer(oui()?),
        "layout" => EffetEcran::Ranger(match valeur.texte() {
            Some("dwindle") => Rangement::Dwindle,
            Some("master") => Rangement::Maitre,
            Some(_) => return Err(Refus::PlusTard("RAN-2")),
            None => return faute("un texte est attendu"),
        }),
        "layout_opts" => {
            let mut trouvee = None;
            for (option, choix) in champs(valeur)? {
                if option != "orientation" {
                    return Err(Refus::PlusTard("RAN-2"));
                }
                trouvee = choix.texte().and_then(Orientation::lire);
                if trouvee.is_none() {
                    return faute("orientation : left, right, top, bottom ou center est attendu");
                }
            }
            return Ok(trouvee.map(EffetEcran::Orienter));
        }
        "persistent" => EffetEcran::Garder(oui()?),
        "on_created_empty" => match valeur.texte() {
            Some(commande) => EffetEcran::Lancer(commande.to_owned()),
            None => return faute("un texte est attendu"),
        },
        // Il n'y a qu'un moniteur, et pas d'ombre ni d'arrondi.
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
        "default_name" => match valeur.texte() {
            Some(nom) if !nom.is_empty() => EffetEcran::Nommer(nom.to_owned()),
            _ => return faute("un nom est attendu"),
        },
        "animation" | "float_gaps" => return Err(Refus::PlusTard("REN-1")),
        _ => return faute("effet inconnu"),
    }))
}

/// Calcule `(monitor_w - window_w) / 2`. Rien si c'est mal écrit, ou si une
/// valeur manque.
pub fn calculer(texte: &str, valeur: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    struct Lecture<'a> {
        reste: &'a str,
        profondeur: usize,
        valeur: &'a dyn Fn(&str) -> Option<f64>,
    }
    impl Lecture<'_> {
        fn suivant(&mut self, signes: [char; 2]) -> Option<char> {
            self.reste = self.reste.trim_start();
            let signe = self.reste.chars().next().filter(|c| signes.contains(c))?;
            self.reste = &self.reste[1..];
            Some(signe)
        }
        fn somme(&mut self) -> Option<f64> {
            let mut total = self.produit()?;
            while let Some(signe) = self.suivant(['+', '-']) {
                let terme = self.produit()?;
                total += if signe == '+' { terme } else { -terme };
            }
            Some(total)
        }
        fn produit(&mut self) -> Option<f64> {
            let mut total = self.terme()?;
            while let Some(signe) = self.suivant(['*', '/']) {
                let terme = self.terme()?;
                total = if signe == '*' {
                    total * terme
                } else {
                    total / terme
                };
            }
            Some(total)
        }
        fn terme(&mut self) -> Option<f64> {
            // Une ligne de mille parenthèses ne doit pas épuiser la pile.
            self.profondeur += 1;
            if self.profondeur > 64 {
                return None;
            }
            let resultat = if let Some(signe) = self.suivant(['+', '-']) {
                let terme = self.terme()?;
                if signe == '-' { -terme } else { terme }
            } else if self.suivant(['(', '(']).is_some() {
                let total = self.somme()?;
                self.suivant([')', ')'])?;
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
    let total = lecture.somme()?;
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
            assert_eq!(calculer(ecrit, &ecran), attendu, "{ecrit}");
        }
        assert_eq!(calculer(&"(".repeat(100_000), &ecran), None);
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
            assert_eq!(Selecteur::lire(ecrit).designe(&ecran), designe, "{ecrit}");
        }
    }

    fn table(champs: &[(&str, Valeur)]) -> Valeur {
        let champs = champs.iter();
        Valeur::Table(champs.map(|(n, v)| ((*n).into(), v.clone())).collect())
    }

    fn classe(motif: &str) -> (&'static str, Valeur) {
        ("match", table(&[("class", motif.into())]))
    }

    #[test]
    fn la_derniere_regle_l_emporte_et_un_nom_se_complete() {
        let profil = Profil {
            classe: "a".into(),
            ..Profil::default()
        };
        let bordure = |regles: &Regles| regles.juger(&profil, &[]).bordure();
        let mut regles = Regles::default();
        regles
            .ajouter(
                1,
                &table(&[
                    ("name", "n".into()),
                    classe("a"),
                    ("border_size", 10.into()),
                ]),
            )
            .unwrap();
        assert_eq!(bordure(&regles), Some(10.0));
        regles
            .ajouter(2, &table(&[classe("x|a"), ("border_size", 30.into())]))
            .unwrap();
        assert_eq!(bordure(&regles), Some(30.0));
        // La première garde sa place, donc la seconde l'emporte encore.
        regles
            .ajouter(3, &table(&[("name", "n".into()), ("float", true.into())]))
            .unwrap();
        assert_eq!(bordure(&regles), Some(30.0));
        assert_eq!(regles.juger(&profil, &[]).flotte, Some(true));
        regles.activer(2, false);
        assert_eq!(bordure(&regles), Some(10.0));
        assert!(!regles.active(2) && regles.active(3));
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
                .ajouter(1, &table(&[classe("firefox"), ("tag", "+jeu".into())]))
                .unwrap();
            let vise = ("match", table(&[(critere, valeur.clone())]));
            regles
                .ajouter(2, &table(&[vise, ("pin", true.into())]))
                .unwrap();
            let epingle = regles.juger(&profil, &[]).epingle;
            assert_eq!(epingle, convient, "{critere} = {valeur:?}");
        }
        // Sans critère, une règle ne vise personne.
        let mut regles = Regles::default();
        regles.ajouter(1, &table(&[("pin", true.into())])).unwrap();
        assert!(!regles.juger(&profil, &[]).epingle);
    }

    #[test]
    fn ce_qu_hyprland_refuse_est_refuse() {
        for champ in [
            ("no_border", Valeur::from(true)),
            ("float", "yes".into()),
            ("size", table(&[("x", 1.into()), ("y", 2.into())])),
            ("size", "800".into()),
            ("opacity", "beaucoup".into()),
            ("border_color", "rouge".into()),
            ("fullscreen_state", "9".into()),
            ("match", table(&[("couleur", "x".into())])),
        ] {
            let lue = Regles::default().ajouter(1, &table(std::slice::from_ref(&champ)));
            assert!(matches!(lue, Err(Refus::Faute(_))), "{champ:?}");
        }
        for champ in [
            ("gaps_out", Valeur::from("5")),
            ("inconnu", true.into()),
            ("layout_opts", table(&[("orientation", "travers".into())])),
        ] {
            let table = table(&[("workspace", 1.into()), champ.clone()]);
            let lue = Regles::default().ajouter_un_ecran(1, &table);
            assert!(matches!(lue, Err(Refus::Faute(_))), "{champ:?}");
        }
        assert!(Regles::default().ajouter_un_ecran(1, &table(&[])).is_err());
    }

    #[test]
    fn un_ecran_reprend_ce_qu_on_ne_lui_change_pas() {
        let mut regles = Regles::default();
        let haut = table(&[("top", 100.into())]);
        regles
            .ajouter_un_ecran(1, &table(&[("workspace", 1.into()), ("gaps_out", haut)]))
            .unwrap();
        regles
            .ajouter_un_ecran(
                2,
                &table(&[("workspace", 1.into()), ("no_border", true.into())]),
            )
            .unwrap();
        let communs = Reglage::default();
        let un = EcranVu {
            numero: 1,
            ..EcranVu::default()
        };
        let regle = regles.regler(&un, &communs);
        let haut = Marges {
            haut: 100.0,
            ..Marges::default()
        };
        assert_eq!((regle.autour, regle.bordure), (haut, 0.0));
        assert_eq!(regle.entre, communs.entre);
        assert_eq!(regles.regler(&EcranVu::default(), &communs), communs);
    }
}
