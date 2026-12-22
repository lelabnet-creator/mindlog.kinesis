//! The settings of Kinesis, and `kinesis.config` that changes them.

use std::num::NonZeroU16;

use kinesis_config::Valeur;
use kinesis_core::tuiles::{self, Regles, ReglesDwindle, ReglesMaitre};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value as Json;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reglages {
    pub mouvement: Mouvement,
    pub espace: Espace,
    pub fenetres: Fenetres,
    pub dwindle: ReglesDwindle,
    pub maitre: ReglesMaitre,
    pub fond: Fond,
    pub clavier: Clavier,
    pub souris: Souris,
    pub pave: Pave,
    pub xwayland: Xwayland,
}

/// The X11 windows, through Xwayland.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Xwayland {
    /// True: the X11 windows keep their raw pixels, placed on the pixel grid
    /// of the screen, and stay sharp (Hyprland's `force_zero_scaling`).
    /// False: Xwayland scales them itself by the scale of the screen.
    pub pixels_bruts: bool,
}

/// The keymap. Empty, a field leaves the choice to XKB.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Clavier {
    pub disposition: String,
    pub variante: String,
    pub modele: String,
    pub options: String,
    pub regles: String,
    /// Repetitions per second of a held key, and the time before the first.
    pub cadence: u16,
    pub delai: u16,
    pub verr_num: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Souris {
    /// The hovered window becomes active.
    pub suivre: bool,
    /// The wheel follows the content: a notch down scrolls up.
    pub molette_naturelle: bool,
    /// The speed of the pointer, from -1 (slow) to 1 (fast).
    pub sensibilite: f64,
    /// How much a notch of the wheel scrolls, 1 being a notch.
    pub facteur_molette: f64,
    /// The two main buttons of the mouse are swapped.
    pub main_gauche: bool,
    /// "flat" (what Kinesis does) or "adaptive"; empty, the choice of XKB,
    /// which is flat as well.
    pub acceleration: String,
}

/// The touchpads, before a rule of their own says otherwise.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pave {
    /// The fingers follow the content: a swipe down scrolls up.
    pub molette_naturelle: bool,
    /// How much a swipe across the pad scrolls.
    pub facteur_molette: f64,
    /// A brief contact of one to three fingers clicks.
    pub tap: bool,
    pub axe_x_inverse: bool,
    pub axe_y_inverse: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mouvement {
    #[serde(deserialize_with = "positive")]
    pub raideur: f64,
    pub elan: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Espace {
    #[serde(deserialize_with = "positive")]
    pub ecart: f64,
    /// The size of a virtual screen, in logical pixels: the one of the main
    /// monitor. Failing that, the one of the view.
    pub case: Option<(NonZeroU16, NonZeroU16)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fenetres {
    pub rangement: Rangement,
    pub bordure: u8,
    pub entre: u8,
    pub autour: u8,
    pub active: Couleur,
    pub inactive: Couleur,
}

/// The name of a layout, like in the configuration of Hyprland.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rangement {
    Dwindle,
    Master,
}

impl Reglages {
    pub fn rules(&self) -> Regles {
        let fenetres = &self.fenetres;
        Regles {
            rangement: match fenetres.rangement {
                Rangement::Dwindle => tuiles::Rangement::Dwindle,
                Rangement::Master => tuiles::Rangement::Maitre,
            },
            bordure: fenetres.bordure.into(),
            entre: f64::from(fenetres.entre).into(),
            autour: f64::from(fenetres.autour).into(),
            dwindle: self.dwindle.clone(),
            maitre: self.maitre.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fond {
    pub haut: Couleur,
    pub bas: Couleur,
    pub points_lointains: Couleur,
    pub points_proches: Couleur,
    pub contour: Couleur,
    pub force_contour: f32,
    pub parallaxe: f32,
}

/// A color `#rrggbb`, in components from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Couleur(pub [f32; 3]);

impl From<Couleur> for String {
    fn from(Couleur(composantes): Couleur) -> Self {
        let [r, g, b] = composantes.map(|c| (c * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

impl TryFrom<String> for Couleur {
    type Error = String;

    fn try_from(texte: String) -> Result<Self, String> {
        let erreur = || format!("couleur attendue sous la forme #rrggbb, reçu « {texte} »");
        let chiffres = texte.strip_prefix('#').filter(|c| c.len() == 6);
        let valeur = u32::from_str_radix(chiffres.ok_or_else(erreur)?, 16).map_err(|_| erreur())?;
        let [_, r, g, b] = valeur.to_be_bytes();
        Ok(Self([r, g, b].map(|c| f32::from(c) / 255.0)))
    }
}

/// A spring without stiffness never arrives; a negative gap superimposes the
/// screens.
fn positive<'de, D: Deserializer<'de>>(source: D) -> Result<f64, D::Error> {
    let valeur = f64::deserialize(source)?;
    if valeur.is_finite() && valeur > 0.0 {
        Ok(valeur)
    } else {
        Err(serde::de::Error::custom("un nombre positif est attendu"))
    }
}

// The original settings. `kinesis.lua`, at the root of the repository, takes
// them all up.
impl Default for Reglages {
    fn default() -> Self {
        Self {
            mouvement: Mouvement::default(),
            espace: Espace::default(),
            fenetres: Fenetres::default(),
            // Without this, changing the side of a share by hand would have no
            // effect.
            dwindle: ReglesDwindle {
                garder_sens: true,
                ..ReglesDwindle::default()
            },
            maitre: ReglesMaitre::default(),
            fond: Fond::default(),
            clavier: Clavier::default(),
            souris: Souris::default(),
            pave: Pave::default(),
            xwayland: Xwayland::default(),
        }
    }
}

impl Default for Souris {
    fn default() -> Self {
        Self {
            suivre: false,
            molette_naturelle: false,
            sensibilite: 0.0,
            facteur_molette: 1.0,
            main_gauche: false,
            acceleration: String::new(),
        }
    }
}

impl Default for Pave {
    fn default() -> Self {
        Self {
            // Like Hyprland: the finger drags the view (a swipe down scrolls
            // down), and a brief contact of one to three fingers clicks.
            molette_naturelle: false,
            facteur_molette: 1.0,
            tap: true,
            axe_x_inverse: false,
            axe_y_inverse: false,
        }
    }
}

impl Default for Xwayland {
    fn default() -> Self {
        // Unlike Hyprland, whose `force_zero_scaling` is false: the raw
        // pixels of an X11 window fall on the pixels of the screen, and its
        // text never blurs. Asking for the scaling of Xwayland itself is the
        // exception, not the rule.
        Self { pixels_bruts: true }
    }
}

impl Default for Clavier {
    fn default() -> Self {
        Self {
            disposition: String::new(),
            variante: String::new(),
            modele: String::new(),
            options: String::new(),
            regles: String::new(),
            cadence: 30,
            delai: 400,
            verr_num: false,
        }
    }
}

impl Default for Mouvement {
    fn default() -> Self {
        Self {
            raideur: 13.0,
            elan: 0.18,
        }
    }
}

impl Default for Espace {
    fn default() -> Self {
        Self {
            ecart: 120.0,
            case: None,
        }
    }
}

impl Default for Fenetres {
    fn default() -> Self {
        Self {
            rangement: Rangement::Dwindle,
            bordure: 2,
            entre: 5,
            autour: 20,
            active: Couleur::rgb(0x73, 0xed, 0xc2),
            inactive: Couleur::rgb(0x2a, 0x31, 0x34),
        }
    }
}

impl Default for Fond {
    fn default() -> Self {
        Self {
            haut: Couleur::rgb(0x10, 0x12, 0x14),
            bas: Couleur::rgb(0x0a, 0x0c, 0x0e),
            points_lointains: Couleur::rgb(0x0e, 0x12, 0x14),
            points_proches: Couleur::rgb(0x18, 0x1c, 0x1f),
            contour: Couleur::rgb(0x73, 0xed, 0xc2),
            force_contour: 0.30,
            parallaxe: 0.45,
        }
    }
}

impl Couleur {
    fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b].map(|c| f32::from(c) / 255.0))
    }
}

impl Reglages {
    /// `kinesis.config(table)`. Everything goes through, or nothing changes.
    pub fn apply(&mut self, table: &Valeur) -> Result<(), String> {
        let mut voulus = Vec::new();
        let tout = serde_json::to_value(&*self).map_err(|erreur| erreur.to_string())?;
        leaves(&Json::try_from(table)?, &tout, "", &mut voulus)?;
        self.set(voulus)
    }

    /// Changes these settings, named by their path. All, or none.
    pub fn set(&mut self, voulus: Vec<(String, Json)>) -> Result<(), String> {
        let mut tout = serde_json::to_value(&*self).map_err(|erreur| erreur.to_string())?;
        let mut resultat = self.clone();
        for (chemin, valeur) in voulus {
            if let Some(place) = tout.pointer_mut(&json_pointer(&chemin)) {
                *place = valeur.clone();
            }
            // One at a time: the error says so which one.
            resultat = serde_json::from_value(tout.clone()).map_err(|erreur| {
                format!("{chemin} : {}", reword_error(&erreur.to_string(), &valeur))
            })?;
        }
        *self = resultat;
        Ok(())
    }

    /// `kinesis.get_config("fond.haut")`.
    pub fn read(&self, chemin: &str) -> Result<Valeur, String> {
        let tout = serde_json::to_value(self).map_err(|erreur| erreur.to_string())?;
        tout.pointer(&json_pointer(chemin))
            .map(|valeur| valeur.clone().into())
            .ok_or_else(|| format!("réglage inconnu : {chemin}"))
    }
}

/// The refusals of `serde` are in English and speak of Rust types.
fn reword_error(erreur: &str, valeur: &Json) -> String {
    let Some((_, attendu)) = erreur.split_once(", expected ") else {
        return erreur.to_owned();
    };
    let attendu = match attendu {
        "f32" | "f64" => "un nombre".to_owned(),
        "u8" => "un entier de 0 à 255".to_owned(),
        "u16" => "un entier de 0 à 65535".to_owned(),
        "usize" => "un entier".to_owned(),
        "a boolean" => "true ou false".to_owned(),
        "a string" => "un texte".to_owned(),
        "a nonzero u16" => "un entier de 1 à 65535".to_owned(),
        "a tuple of size 2" => "deux entiers".to_owned(),
        autre => autre.replace(" or ", " ou "),
    };
    format!("{valeur} ne convient pas, il faut {attendu}")
}

fn json_pointer(chemin: &str) -> String {
    format!("/{}", chemin.replace('.', "/"))
}

/// What `voulu` changes in `connu`, setting by setting.
fn leaves(
    voulu: &Json,
    connu: &Json,
    prefixe: &str,
    trouvees: &mut Vec<(String, Json)>,
) -> Result<(), String> {
    let Json::Object(connus) = connu else {
        trouvees.push((prefixe.to_owned(), voulu.clone()));
        return Ok(());
    };
    let Json::Object(voulus) = voulu else {
        let ou = if prefixe.is_empty() {
            "kinesis.config"
        } else {
            prefixe
        };
        return Err(format!("{ou} : une table de réglages est attendue"));
    };
    for (nom, valeur) in voulus {
        let chemin = match prefixe {
            "" => nom.clone(),
            _ => format!("{prefixe}.{nom}"),
        };
        let connu = connus.get(nom).ok_or_else(|| {
            let noms: Vec<_> = connus.keys().map(String::as_str).collect();
            format!(
                "réglage inconnu : {chemin} (possibles : {})",
                noms.join(", ")
            )
        })?;
        leaves(valeur, connu, &chemin, trouvees)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_valeur(json: Json) -> Valeur {
        json.into()
    }

    #[test]
    fn un_reglage_ne_change_que_lui() {
        let mut reglages = Reglages::default();
        let voulus = to_valeur(serde_json::json!({
            "fond": { "haut": "#ff0080" },
            "mouvement": { "raideur": 9 },
            "espace": { "case": [1920, 1080] },
        }));
        reglages.apply(&voulus).unwrap();
        assert_eq!(reglages.fond.haut.0[..2], [1.0, 0.0]);
        assert_eq!(reglages.mouvement.raideur, 9.0);
        assert_eq!(
            reglages.read("espace.case").unwrap(),
            to_valeur(serde_json::json!([1920, 1080]))
        );
        assert_eq!(reglages.fond.bas, Reglages::default().fond.bas);
        assert_eq!(reglages.read("fond.haut").unwrap(), "#ff0080".into());
    }

    #[test]
    fn une_faute_nomme_le_reglage_et_ne_change_rien() {
        for (json, attendu) in [
            (
                r#"{"mouvement": {"elan": 1, "raideur": -1}}"#,
                "mouvement.raideur : un nombre positif",
            ),
            (
                r#"{"mouvement": {"raideu": 1}}"#,
                "réglage inconnu : mouvement.raideu (possibles : ",
            ),
            (
                r#"{"fond": {"haut": "rouge"}}"#,
                "fond.haut : couleur attendue",
            ),
            (
                r#"{"mouvement": {"raideur": "vite"}}"#,
                "mouvement.raideur : \"vite\" ne convient pas, il faut un nombre",
            ),
            (
                r#"{"fenetres": {"rangement": "grille"}}"#,
                "fenetres.rangement : \"grille\" ne convient pas, il faut `dwindle` ou `master`",
            ),
            (
                r#"{"espace": {"case": [0, 5]}}"#,
                "espace.case : [0,5] ne convient pas, il faut un entier de 1 à 65535",
            ),
            (
                r#"{"espace": {"case": [5]}}"#,
                "espace.case : [5] ne convient pas, il faut deux entiers",
            ),
            (r#"{"fond": 3}"#, "fond : une table"),
            (
                r#"{"fenetres": {"bordure": 300}}"#,
                "fenetres.bordure : 300 ne convient pas, il faut un entier de 0 à 255",
            ),
        ] {
            let mut reglages = Reglages::default();
            let voulus = to_valeur(serde_json::from_str(json).unwrap());
            let erreur = reglages.apply(&voulus).unwrap_err();
            assert!(erreur.starts_with(attendu), "{erreur}");
            assert_eq!(reglages, Reglages::default());
        }
        assert!(Couleur::try_from("#12345é".to_owned()).is_err());
    }

    /// The types file follows the settings: same groups, same names.
    #[test]
    fn les_types_decrivent_chaque_reglage() {
        let types = include_str!("../../../types/kinesis.meta.lua");
        let champs = |classe: &str| -> Vec<String> {
            let debut = format!("---@class kinesis.{classe}\n");
            let suite = types.split(&debut).nth(1).unwrap_or_default();
            let mut noms: Vec<_> = suite
                .lines()
                .take_while(|ligne| ligne.starts_with("---"))
                .filter_map(|ligne| ligne.strip_prefix("---@field ")?.split('?').next())
                .map(str::to_owned)
                .collect();
            noms.sort();
            noms
        };
        let Json::Object(tout) = serde_json::to_value(Reglages::default()).unwrap() else {
            unreachable!()
        };
        let noms = |objet: &serde_json::Map<String, Json>| {
            let mut noms: Vec<_> = objet.keys().cloned().collect();
            noms.sort();
            noms
        };
        assert_eq!(champs("Reglages"), noms(&tout));
        for (groupe, contenu) in &tout {
            let classe = groupe[..1].to_uppercase() + &groupe[1..];
            assert_eq!(
                champs(&classe),
                noms(contenu.as_object().unwrap()),
                "{groupe}"
            );
        }
    }
}
