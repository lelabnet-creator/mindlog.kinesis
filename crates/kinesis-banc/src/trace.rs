//! What a compositor did with a scenario, with nothing that changes from one
//! run to the next: memory addresses become order numbers.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The effect of one action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Etape {
    pub action: String,
    /// The reply to the command; empty for a test window.
    pub reponse: String,
    pub evenements: Vec<String>,
    /// The windows, workspaces and screens once everything has settled.
    pub etat: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub version: String,
    pub etapes: Vec<Etape>,
}

/// The addresses already seen, in order.
#[derive(Default)]
pub struct Adresses(Vec<String>);

impl Adresses {
    /// The stable name of this hexadecimal address, with or without `0x`.
    fn stable_name(&mut self, adresse: &str) -> String {
        let adresse = adresse.trim_start_matches("0x");
        let rang = self.0.iter().position(|vue| vue == adresse);
        let rang = rang.unwrap_or_else(|| {
            self.0.push(adresse.to_owned());
            self.0.len() - 1
        });
        format!("fenetre-{}", rang + 1)
    }

    /// Replaces the addresses of an event line.
    pub fn event(&mut self, ligne: &str) -> String {
        let Some((nom, valeurs)) = ligne.split_once(">>") else {
            return ligne.to_owned();
        };
        let valeurs: Vec<_> = valeurs
            .split(',')
            .map(|valeur| {
                if is_address(valeur) {
                    self.stable_name(valeur)
                } else {
                    valeur.to_owned()
                }
            })
            .collect();
        format!("{nom}>>{}", valeurs.join(","))
    }

    /// Replaces the addresses of a state, and removes the process number.
    pub fn state(&mut self, valeur: &mut Value) {
        match valeur {
            Value::String(texte) => {
                if texte.strip_prefix("0x").is_some_and(is_address) {
                    *texte = self.stable_name(texte);
                }
            }
            Value::Array(valeurs) => valeurs.iter_mut().for_each(|valeur| self.state(valeur)),
            Value::Object(champs) => {
                champs.remove("pid");
                champs.values_mut().for_each(|valeur| self.state(valeur));
            }
            _ => {}
        }
    }
}

/// A window address: at least six hexadecimal digits, like the twelve of
/// Hyprland or the seven of Kinesis.
fn is_address(texte: &str) -> bool {
    texte.len() >= 6 && texte.bytes().all(|octet| octet.is_ascii_hexdigit())
}

/// Keeps only these fields of an object.
pub(crate) fn keep_fields(valeur: &Value, champs: &[&str]) -> Value {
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
    fn addresses_become_numbers() {
        let mut adresses = Adresses::default();
        let ouverte = adresses.event("openwindow>>55ffcd114b80,1,kitty,titre");
        assert_eq!(ouverte, "openwindow>>fenetre-1,1,kitty,titre");
        assert_eq!(adresses.event("workspace>>3"), "workspace>>3");
        let mut etat = json!([{ "address": "0x55ffcd114b80", "pid": 7, "swallowing": "0x0" }]);
        adresses.state(&mut etat);
        assert_eq!(
            etat,
            json!([{ "address": "fenetre-1", "swallowing": "0x0" }])
        );
    }
}
