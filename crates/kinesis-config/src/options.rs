//! What a `hl.config` key is worth, said the way Hyprland says it: a value for
//! `hl.get_config`, a text for `hyprctl getoption`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Valeur;
use crate::controle::setting_shape;
use crate::formes::{self, Forme};

pub use crate::formes::argb;

/// Hyprland 0.57.2's original values, written as by `getoption`.
static ORIGINES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    let lignes = include_str!("origines.txt").lines();
    lignes
        .map(|ligne| ligne.split_once(' ').unwrap_or((ligne, "")))
        .collect()
});

/// An empty text, when nobody set it.
const VIDE: &str = "[[EMPTY]]";

fn kind(cle: &str) -> &'static str {
    setting_shape(cle).map_or("", |forme| Forme::parse(forme).kind())
}

/// In single precision, the way Hyprland keeps it.
#[allow(clippy::cast_possible_truncation)]
fn single_precision(nombre: f64) -> f64 {
    f64::from(nombre as f32)
}

fn gradient(couleurs: impl IntoIterator<Item = u32>, angle: f64) -> Valeur {
    let couleurs = couleurs.into_iter().map(|c| format!("0x{c:08X}").into());
    Valeur::from_fields([
        ("angle", single_precision(angle).into()),
        ("colors", Valeur::list(couleurs)),
    ])
}

fn pair(x: f64, y: f64) -> Valeur {
    let (x, y) = (
        Valeur::from(single_precision(x)),
        Valeur::from(single_precision(y)),
    );
    Valeur::Table(vec![
        (1.into(), x.clone()),
        (2.into(), y.clone()),
        ("x".into(), x),
        ("y".into(), y),
    ])
}

fn margins(cotes: [i64; 4]) -> Valeur {
    let [haut, droite, bas, gauche] = cotes.map(Valeur::from);
    Valeur::from_fields([
        ("top", haut),
        ("right", droite),
        ("bottom", bas),
        ("left", gauche),
    ])
}

/// The original value of a known key.
pub fn default_value(cle: &str) -> Option<Valeur> {
    let ecrite = *ORIGINES.get(cle)?;
    let nombres = || ecrite.split(' ').filter_map(|n| n.parse::<f64>().ok());
    let entier = || Valeur::Entier(ecrite.parse().unwrap_or(0));
    Some(match kind(cle) {
        "logique" => (ecrite == "true").into(),
        "entier" | "graisse" => entier(),
        "nombre" => single_precision(ecrite.parse().unwrap_or(0.0)).into(),
        // None: the color comes from another setting.
        "couleur" if ecrite == "-1" => entier(),
        "couleur" => format!("0x{:08X}", ecrite.parse().unwrap_or(0_u32)).into(),
        "degrade" => {
            let couleurs = ecrite.split(' ').filter(|mot| !mot.ends_with("deg"));
            gradient(
                couleurs.filter_map(|c| u32::from_str_radix(c, 16).ok()),
                0.0,
            )
        }
        "marges" => {
            let mut cotes = nombres().map(|n| n as i64);
            margins([(); 4].map(|()| cotes.next().unwrap_or(0)))
        }
        "paire" => {
            let mut deux = nombres();
            pair(deux.next().unwrap_or(0.0), deux.next().unwrap_or(0.0))
        }
        _ if ecrite == VIDE => "".into(),
        _ => ecrite.into(),
    })
}

/// The value `hl.get_config` returns for the one `hl.config` received.
pub fn returned_value(cle: &str, valeur: &Valeur) -> Valeur {
    let nombre = |valeur: &Valeur| formes::number(valeur).unwrap_or(0.0);
    let argb = |valeur: &Valeur| formes::text(valeur).and_then(|texte| formes::argb(&texte));
    match kind(cle) {
        "nombre" => single_precision(nombre(valeur)).into(),
        "couleur" => argb(valeur).map_or(Valeur::Rien, |c| format!("0x{c:08X}").into()),
        "degrade" => match valeur.field("colors") {
            Some(couleurs) => gradient(
                formes::items(couleurs).into_iter().filter_map(argb),
                valeur.field("angle").map_or(0.0, nombre),
            ),
            None => gradient(argb(valeur), 0.0),
        },
        "marges" => match valeur {
            Valeur::Table(_) => margins(
                ["top", "right", "bottom", "left"]
                    .map(|cote| valeur.field(cote).map_or(0, |v| nombre(v) as i64)),
            ),
            _ => margins([nombre(valeur) as i64; 4]),
        },
        "paire" => {
            let deux = match valeur {
                Valeur::Table(_) => formes::items(valeur).into_iter().map(nombre).collect(),
                _ => formes::text(valeur).map_or(Vec::new(), |texte| {
                    let mots = texte.split([' ', ',']);
                    mots.filter_map(|mot| mot.parse().ok()).collect()
                }),
            };
            match deux[..] {
                [x, y] => pair(x, y),
                _ => Valeur::Rien,
            }
        }
        "graisse" => {
            let nom = valeur.as_text().map(str::to_lowercase);
            let connue = nom.and_then(|nom| formes::font_weight(&nom));
            connue.unwrap_or(nombre(valeur) as i64).into()
        }
        _ => valeur.clone(),
    }
}

/// How `hyprctl getoption` says a value.
#[derive(Debug, PartialEq, Eq)]
pub struct Dite {
    pub texte: String,
    /// The key and the value, in JSON.
    pub json: String,
}

/// Says a value that [`default_value`] or [`returned_value`] return.
pub fn as_getoption(cle: &str, valeur: &Valeur) -> Dite {
    let nombre = |valeur: Option<&Valeur>| valeur.and_then(formes::number).unwrap_or(0.0);
    let guillemets = |texte: &str| serde_json::Value::from(texte).to_string();
    let hexa = |valeur: &Valeur| {
        let texte = valeur.as_text().unwrap_or_default();
        u32::from_str_radix(texte.trim_start_matches("0x"), 16).unwrap_or(0)
    };
    let (titre, json, texte) = match kind(cle) {
        "logique" => {
            let vrai = *valeur == Valeur::Logique(true);
            ("bool", "bool", vrai.to_string())
        }
        "entier" | "graisse" => ("int", "int", format!("{}", nombre(Some(valeur)))),
        "couleur" => match valeur {
            Valeur::Entier(aucune) => ("int", "int", aucune.to_string()),
            _ => ("int", "int", hexa(valeur).to_string()),
        },
        "nombre" => ("float", "float", format!("{:.6}", nombre(Some(valeur)))),
        "paire" => {
            let (x, y) = (nombre(valeur.field("x")), nombre(valeur.field("y")));
            return Dite {
                texte: format!("vec2: [{x}, {y}]"),
                json: format!("\"vec2\": [{x},{y}]"),
            };
        }
        "marges" => {
            let cotes = ["top", "right", "bottom", "left"];
            let cotes = cotes.map(|cote| nombre(valeur.field(cote)).to_string());
            ("css gap data", "css", cotes.join(" "))
        }
        "degrade" => {
            let couleurs = valeur.field("colors").map_or(Vec::new(), formes::items);
            let mut mots: Vec<_> = couleurs.iter().map(|c| format!("{:x}", hexa(c))).collect();
            mots.push(format!("{:.0}deg", nombre(valeur.field("angle")).trunc()));
            ("gradient data", "gradient", mots.join(" "))
        }
        _ => {
            let texte = formes::text(valeur).unwrap_or_default();
            let vide = texte.is_empty() && ORIGINES.get(cle) == Some(&VIDE);
            ("str", "str", if vide { VIDE.into() } else { texte })
        }
    };
    let en_texte = matches!(json, "str" | "css" | "gradient");
    Dite {
        json: format!(
            "\"{json}\": {}",
            if en_texte {
                guillemets(&texte)
            } else {
                texte.clone()
            }
        ),
        texte: format!("{titre}: {texte}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_default_value() {
        for (cle, _) in crate::settings() {
            let valeur = default_value(cle).unwrap_or_else(|| panic!("{cle}"));
            assert_ne!(valeur, Valeur::Rien, "{cle}");
        }
        assert_eq!(ORIGINES.len(), crate::settings().count());
    }

    /// Collected on a real Hyprland.
    #[test]
    fn values_are_worded_like_hyprland() {
        let table = Valeur::from_fields([
            (
                "colors",
                Valeur::list(
                    [
                        "rgba(1,2,3,0.5)",
                        "#abc",
                        "#01020304",
                        "0x1",
                        "rgb(1,2,3)",
                        "4294901760",
                    ]
                    .map(Valeur::from),
                ),
            ),
            ("angle", 45.5.into()),
        ]);
        for (cle, valeur, attendue) in [
            (
                "general.col.active_border",
                table,
                "gradient data: 7f010203 ffaabbcc 4010203 1 ff010203 ffff0000 45deg",
            ),
            (
                "general.gaps_out",
                Valeur::from_fields([("top", 1.into()), ("left", 2.into())]),
                "css gap data: 1 0 0 2",
            ),
            ("general.gaps_in", 4.7.into(), "css gap data: 4 4 4 4"),
            ("decoration.shadow.offset", "1 2.5".into(), "vec2: [1, 2.5]"),
            ("decoration.active_opacity", 0.5.into(), "float: 0.500000"),
            (
                "decoration.blur.fluid_jar.color",
                "rgba(11223344)".into(),
                "int: 1141973555",
            ),
        ] {
            assert_eq!(
                as_getoption(cle, &returned_value(cle, &valeur)).texte,
                attendue
            );
        }
        let vide = default_value("cursor.default_monitor").unwrap();
        assert_eq!(vide, "".into());
        let dite = as_getoption("cursor.default_monitor", &vide);
        assert_eq!(dite.json, "\"str\": \"[[EMPTY]]\"");
    }
}
