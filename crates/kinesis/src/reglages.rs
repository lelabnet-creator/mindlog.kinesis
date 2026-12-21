//! Les réglages modifiables pendant que Kinesis tourne.
//!
//! Provisoire : la configuration Lua les remplacera. D'ici là, un fichier TOML
//! surveillé permet de juger un ressort ou une couleur à l'œil.

use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use kinesis_core::tuiles::{self, Regles};
use serde::{Deserialize, Deserializer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use tracing::{info, warn};

use crate::etat::Kinesis;

/// Variable d'environnement qui nomme le fichier de réglages.
pub const VARIABLE: &str = "KINESIS_REGLAGES";

/// Les réglages livrés avec Kinesis.
const DEFAUT: &str = include_str!("../../../reglages.toml");

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reglages {
    pub mouvement: Mouvement,
    pub espace: Espace,
    pub fenetres: Fenetres,
    pub fond: Fond,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mouvement {
    #[serde(deserialize_with = "positif")]
    pub raideur: f64,
    pub elan: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Espace {
    #[serde(deserialize_with = "positif")]
    pub ecart: f64,
    /// La taille d'un écran virtuel, en pixels logiques : celle du moniteur
    /// principal. À défaut, celle de la vue.
    pub case: Option<(NonZeroU16, NonZeroU16)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fenetres {
    pub rangement: Rangement,
    pub bordure: u8,
    pub entre: u8,
    pub autour: u8,
    pub active: Couleur,
    pub inactive: Couleur,
}

/// Le nom d'un rangement, comme dans la configuration d'Hyprland.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rangement {
    Dwindle,
    Master,
}

impl Fenetres {
    /// Les règles de rangement. Le sens d'un partage est gardé : sans cela, le
    /// changer à la main n'aurait pas d'effet.
    pub fn regles(&self) -> Regles {
        let mut regles = Regles {
            rangement: match self.rangement {
                Rangement::Dwindle => tuiles::Rangement::Dwindle,
                Rangement::Master => tuiles::Rangement::Maitre,
            },
            bordure: self.bordure.into(),
            entre: f64::from(self.entre).into(),
            autour: f64::from(self.autour).into(),
            ..Regles::default()
        };
        regles.dwindle.garder_sens = true;
        regles
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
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

/// Une couleur `#rrggbb`, en composantes de 0 à 1.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Couleur(pub [f32; 3]);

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

/// Un ressort sans raideur n'arrive jamais ; un écart négatif superpose les
/// écrans.
fn positif<'de, D: Deserializer<'de>>(source: D) -> Result<f64, D::Error> {
    let valeur = f64::deserialize(source)?;
    if valeur.is_finite() && valeur > 0.0 {
        Ok(valeur)
    } else {
        Err(serde::de::Error::custom("un nombre positif est attendu"))
    }
}

impl Default for Reglages {
    fn default() -> Self {
        // Le fichier est compilé avec le programme et vérifié par un test.
        toml::from_str(DEFAUT).expect("reglages.toml livré invalide")
    }
}

fn lire(fichier: &Path) -> Result<Reglages> {
    let texte = std::fs::read_to_string(fichier)?;
    toml::from_str(&texte).with_context(|| fichier.display().to_string())
}

/// Surveille le fichier de réglages, s'il y en a un.
pub fn surveiller(boucle: &EventLoop<'static, Kinesis>) -> Result<()> {
    let Some(fichier) = std::env::var_os(VARIABLE).map(PathBuf::from) else {
        return Ok(());
    };
    let mut vu = SystemTime::UNIX_EPOCH;
    boucle
        .handle()
        .insert_source(Timer::immediate(), move |_, (), kinesis| {
            let date = std::fs::metadata(&fichier).and_then(|details| details.modified());
            if let Ok(date) = date
                && date != vu
            {
                vu = date;
                match lire(&fichier) {
                    Ok(reglages) if reglages != kinesis.reglages => {
                        info!("réglages appliqués");
                        kinesis.regler(reglages);
                    }
                    Ok(_) => {}
                    // Un fichier fautif laisse les réglages en place.
                    Err(erreur) => warn!("réglages ignorés : {erreur:#}"),
                }
            }
            TimeoutAction::ToDuration(Duration::from_millis(200))
        })
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_reglages_livres_sont_valides() {
        assert_eq!(Reglages::default().mouvement.raideur, 13.0);
    }

    #[test]
    fn une_faute_dit_sa_ligne() {
        let texte = DEFAUT.replace("raideur = 13.0", "raideur = -1.0");
        let erreur = toml::from_str::<Reglages>(&texte).unwrap_err().to_string();
        assert!(erreur.contains("line 5"), "{erreur}");
        assert!(erreur.contains("positif"), "{erreur}");
    }

    #[test]
    fn une_couleur_se_lit() {
        assert_eq!(
            Couleur::try_from("#ff0080".to_owned()).unwrap().0[..2],
            [1.0, 0.0]
        );
        assert!(Couleur::try_from("rouge".to_owned()).is_err());
        assert!(Couleur::try_from("#12345é".to_owned()).is_err());
    }
}
