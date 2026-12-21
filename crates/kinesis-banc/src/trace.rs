//! Ce qu'un compositeur a fait d'un scénario, sans rien qui change d'une fois
//! sur l'autre : les adresses mémoire deviennent des numéros d'ordre.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// L'effet d'une action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Etape {
    pub action: String,
    /// La réponse à la commande ; vide pour une fenêtre d'essai.
    pub reponse: String,
    pub evenements: Vec<String>,
    /// Les fenêtres, espaces et écrans une fois tout posé.
    pub etat: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub version: String,
    pub etapes: Vec<Etape>,
}

/// Les adresses déjà vues, dans l'ordre.
#[derive(Default)]
pub struct Adresses(Vec<String>);

impl Adresses {
    /// Le nom stable de cette adresse hexadécimale, avec ou sans `0x`.
    fn nommer(&mut self, adresse: &str) -> String {
        let adresse = adresse.trim_start_matches("0x");
        let rang = self.0.iter().position(|vue| vue == adresse);
        let rang = rang.unwrap_or_else(|| {
            self.0.push(adresse.to_owned());
            self.0.len() - 1
        });
        format!("fenetre-{}", rang + 1)
    }

    /// Remplace les adresses d'une ligne d'événement.
    pub fn evenement(&mut self, ligne: &str) -> String {
        let Some((nom, valeurs)) = ligne.split_once(">>") else {
            return ligne.to_owned();
        };
        let valeurs: Vec<_> = valeurs
            .split(',')
            .map(|valeur| {
                if est_adresse(valeur) {
                    self.nommer(valeur)
                } else {
                    valeur.to_owned()
                }
            })
            .collect();
        format!("{nom}>>{}", valeurs.join(","))
    }

    /// Remplace les adresses d'un état, et ôte le numéro de processus.
    pub fn etat(&mut self, valeur: &mut Value) {
        match valeur {
            Value::String(texte) => {
                if texte.strip_prefix("0x").is_some_and(est_adresse) {
                    *texte = self.nommer(texte);
                }
            }
            Value::Array(valeurs) => valeurs.iter_mut().for_each(|valeur| self.etat(valeur)),
            Value::Object(champs) => {
                champs.remove("pid");
                champs.values_mut().for_each(|valeur| self.etat(valeur));
            }
            _ => {}
        }
    }
}

/// Une adresse d'une fenêtre : au moins six chiffres hexadécimaux, comme les
/// douze d'Hyprland ou les sept de Kinesis.
fn est_adresse(texte: &str) -> bool {
    texte.len() >= 6 && texte.bytes().all(|octet| octet.is_ascii_hexdigit())
}

/// Ne garde d'un objet que ces champs.
pub(crate) fn garder(valeur: &Value, champs: &[&str]) -> Value {
    let garde: Map<_, _> = champs
        .iter()
        .filter_map(|champ| Some(((*champ).to_owned(), valeur.get(champ)?.clone())))
        .collect();
    Value::Object(garde)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn les_adresses_deviennent_des_numeros() {
        let mut adresses = Adresses::default();
        let ouverte = adresses.evenement("openwindow>>55ffcd114b80,1,kitty,titre");
        assert_eq!(ouverte, "openwindow>>fenetre-1,1,kitty,titre");
        assert_eq!(adresses.evenement("workspace>>3"), "workspace>>3");
        let mut etat = json!([{ "address": "0x55ffcd114b80", "pid": 7, "swallowing": "0x0" }]);
        adresses.etat(&mut etat);
        assert_eq!(
            etat,
            json!([{ "address": "fenetre-1", "swallowing": "0x0" }])
        );
    }
}
