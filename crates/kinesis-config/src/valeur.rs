//! What travels between Lua and Kinesis.

use std::path::PathBuf;

/// A value given by the configuration, or handed back to it.
#[derive(Debug, Clone, PartialEq)]
pub enum Valeur {
    Rien,
    Logique(bool),
    Entier(i64),
    Nombre(f64),
    Texte(String),
    Table(Vec<(Valeur, Valeur)>),
    /// A function kept by the engine, to be replayed by its number.
    Fonction(u64),
    /// What another call returned: a `hl.dsp` action, a rule…
    Appel(Box<Appel>),
}

/// A call of the API by the configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Appel {
    pub numero: u64,
    /// `hl.window_rule`, `hl.dsp.focus`, `hl.window_rule:set_enabled`…
    pub nom: String,
    /// For a method, the number of the call that returned its object.
    pub sur: Option<u64>,
    pub arguments: Vec<Valeur>,
    pub fichier: PathBuf,
    pub ligne: u32,
}

impl Valeur {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Texte(texte) => Some(texte),
            _ => None,
        }
    }

    /// Adds the functions it contains, without duplicates.
    pub fn collect_functions(&self, trouvees: &mut Vec<u64>) {
        match self {
            Self::Fonction(numero) if !trouvees.contains(numero) => trouvees.push(*numero),
            Self::Table(paires) => {
                for (_, contenu) in paires {
                    contenu.collect_functions(trouvees);
                }
            }
            _ => {}
        }
    }

    /// A table made of these fields.
    pub fn from_fields<const N: usize>(champs: [(&str, Valeur); N]) -> Self {
        let paires = champs.into_iter();
        Self::Table(paires.map(|(nom, valeur)| (nom.into(), valeur)).collect())
    }

    /// A list, numbered from 1.
    pub fn list(valeurs: impl IntoIterator<Item = Valeur>) -> Self {
        Self::Table((1..).map(Self::Entier).zip(valeurs).collect())
    }

    /// This field of a table.
    pub fn field(&self, nom: &str) -> Option<&Valeur> {
        let Self::Table(paires) = self else {
            return None;
        };
        let trouvee = paires.iter().find(|(cle, _)| cle.as_text() == Some(nom));
        trouvee.map(|(_, valeur)| valeur)
    }
}

impl From<&str> for Valeur {
    fn from(texte: &str) -> Self {
        Self::Texte(texte.to_owned())
    }
}

impl From<String> for Valeur {
    fn from(texte: String) -> Self {
        Self::Texte(texte)
    }
}

impl From<bool> for Valeur {
    fn from(logique: bool) -> Self {
        Self::Logique(logique)
    }
}

impl From<i64> for Valeur {
    fn from(entier: i64) -> Self {
        Self::Entier(entier)
    }
}

impl From<f64> for Valeur {
    fn from(nombre: f64) -> Self {
        Self::Nombre(nombre)
    }
}

impl From<serde_json::Value> for Valeur {
    fn from(json: serde_json::Value) -> Self {
        use serde_json::Value as Json;
        match json {
            Json::Null => Self::Rien,
            Json::Bool(logique) => Self::Logique(logique),
            Json::Number(nombre) => nombre.as_i64().map_or_else(
                || Self::Nombre(nombre.as_f64().unwrap_or(f64::NAN)),
                Self::Entier,
            ),
            Json::String(texte) => Self::Texte(texte),
            Json::Array(suite) => Self::list(suite.into_iter().map(Self::from)),
            Json::Object(champs) => {
                let champs = champs.into_iter();
                Self::Table(champs.map(|(nom, v)| (nom.into(), v.into())).collect())
            }
        }
    }
}

impl TryFrom<&Valeur> for serde_json::Value {
    type Error = String;

    /// A table numbered from 1 to n becomes a list, any other an object.
    fn try_from(valeur: &Valeur) -> Result<Self, String> {
        Ok(match valeur {
            Valeur::Rien => Self::Null,
            Valeur::Logique(logique) => (*logique).into(),
            Valeur::Entier(entier) => (*entier).into(),
            Valeur::Nombre(nombre) => serde_json::Number::from_f64(*nombre)
                .ok_or("un nombre fini est attendu")?
                .into(),
            Valeur::Texte(texte) => texte.as_str().into(),
            Valeur::Fonction(_) => return Err("une fonction n'est pas une valeur".into()),
            Valeur::Appel(appel) => return Err(format!("{} n'est pas une valeur", appel.nom)),
            Valeur::Table(paires) => {
                let mut rangees: Vec<_> = paires.iter().collect();
                rangees.sort_by_key(|(cle, _)| match cle {
                    Valeur::Entier(rang) => *rang,
                    _ => 0,
                });
                let numerotee = (1..)
                    .zip(&rangees)
                    .all(|(rang, (cle, _))| *cle == Valeur::Entier(rang));
                if numerotee && !paires.is_empty() {
                    let suite = rangees.iter().map(|(_, contenu)| contenu.try_into());
                    Self::Array(suite.collect::<Result<_, _>>()?)
                } else {
                    let mut objet = serde_json::Map::new();
                    for (cle, contenu) in paires {
                        let nom = match cle {
                            Valeur::Texte(nom) => nom.clone(),
                            autre => return Err(format!("nom de champ attendu, reçu {autre:?}")),
                        };
                        objet.insert(nom, contenu.try_into()?);
                    }
                    Self::Object(objet)
                }
            }
        })
    }
}
