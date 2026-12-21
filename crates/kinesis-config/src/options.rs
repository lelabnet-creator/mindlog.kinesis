//! Ce que vaut une clé de `hl.config`, dit comme Hyprland le dit : une valeur
//! pour `hl.get_config`, un texte pour `hyprctl getoption`.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Valeur;
use crate::controle::forme_du_reglage;
use crate::formes::{self, Forme};

pub use crate::formes::argb;

/// Les valeurs d'origine d'Hyprland 0.57.2, écrites comme par `getoption`.
static ORIGINES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    let lignes = include_str!("origines.txt").lines();
    lignes
        .map(|ligne| ligne.split_once(' ').unwrap_or((ligne, "")))
        .collect()
});

/// Un texte vide, quand personne ne l'a réglé.
const VIDE: &str = "[[EMPTY]]";

fn genre(cle: &str) -> &'static str {
    forme_du_reglage(cle).map_or("", |forme| Forme::lire(forme).genre())
}

/// En simple précision, comme Hyprland la garde.
#[allow(clippy::cast_possible_truncation)]
fn simple(nombre: f64) -> f64 {
    f64::from(nombre as f32)
}

fn degrade(couleurs: impl IntoIterator<Item = u32>, angle: f64) -> Valeur {
    let couleurs = couleurs.into_iter().map(|c| format!("0x{c:08X}").into());
    Valeur::champs([
        ("angle", simple(angle).into()),
        ("colors", Valeur::suite(couleurs)),
    ])
}

fn paire(x: f64, y: f64) -> Valeur {
    let (x, y) = (Valeur::from(simple(x)), Valeur::from(simple(y)));
    Valeur::Table(vec![
        (1.into(), x.clone()),
        (2.into(), y.clone()),
        ("x".into(), x),
        ("y".into(), y),
    ])
}

fn marges(cotes: [i64; 4]) -> Valeur {
    let [haut, droite, bas, gauche] = cotes.map(Valeur::from);
    Valeur::champs([
        ("top", haut),
        ("right", droite),
        ("bottom", bas),
        ("left", gauche),
    ])
}

/// La valeur d'origine d'une clé connue.
pub fn origine(cle: &str) -> Option<Valeur> {
    let ecrite = *ORIGINES.get(cle)?;
    let nombres = || ecrite.split(' ').filter_map(|n| n.parse::<f64>().ok());
    let entier = || Valeur::Entier(ecrite.parse().unwrap_or(0));
    Some(match genre(cle) {
        "logique" => (ecrite == "true").into(),
        "entier" | "graisse" => entier(),
        "nombre" => simple(ecrite.parse().unwrap_or(0.0)).into(),
        // Aucune : la couleur vient d'un autre réglage.
        "couleur" if ecrite == "-1" => entier(),
        "couleur" => format!("0x{:08X}", ecrite.parse().unwrap_or(0_u32)).into(),
        "degrade" => {
            let couleurs = ecrite.split(' ').filter(|mot| !mot.ends_with("deg"));
            degrade(
                couleurs.filter_map(|c| u32::from_str_radix(c, 16).ok()),
                0.0,
            )
        }
        "marges" => {
            let mut cotes = nombres().map(|n| n as i64);
            marges([(); 4].map(|()| cotes.next().unwrap_or(0)))
        }
        "paire" => {
            let mut deux = nombres();
            paire(deux.next().unwrap_or(0.0), deux.next().unwrap_or(0.0))
        }
        _ if ecrite == VIDE => "".into(),
        _ => ecrite.into(),
    })
}

/// La valeur que `hl.get_config` rend de celle qu'`hl.config` a reçue.
pub fn rendue(cle: &str, valeur: &Valeur) -> Valeur {
    let nombre = |valeur: &Valeur| formes::nombre(valeur).unwrap_or(0.0);
    let argb = |valeur: &Valeur| formes::texte(valeur).and_then(|texte| formes::argb(&texte));
    match genre(cle) {
        "nombre" => simple(nombre(valeur)).into(),
        "couleur" => argb(valeur).map_or(Valeur::Rien, |c| format!("0x{c:08X}").into()),
        "degrade" => match valeur.champ("colors") {
            Some(couleurs) => degrade(
                formes::rangs(couleurs).into_iter().filter_map(argb),
                valeur.champ("angle").map_or(0.0, nombre),
            ),
            None => degrade(argb(valeur), 0.0),
        },
        "marges" => match valeur {
            Valeur::Table(_) => marges(
                ["top", "right", "bottom", "left"]
                    .map(|cote| valeur.champ(cote).map_or(0, |v| nombre(v) as i64)),
            ),
            _ => marges([nombre(valeur) as i64; 4]),
        },
        "paire" => {
            let deux = match valeur {
                Valeur::Table(_) => formes::rangs(valeur).into_iter().map(nombre).collect(),
                _ => formes::texte(valeur).map_or(Vec::new(), |texte| {
                    let mots = texte.split([' ', ',']);
                    mots.filter_map(|mot| mot.parse().ok()).collect()
                }),
            };
            match deux[..] {
                [x, y] => paire(x, y),
                _ => Valeur::Rien,
            }
        }
        "graisse" => {
            let nom = valeur.texte().map(str::to_lowercase);
            let connue = nom.and_then(|nom| formes::graisse(&nom));
            connue.unwrap_or(nombre(valeur) as i64).into()
        }
        _ => valeur.clone(),
    }
}

/// Comment `hyprctl getoption` dit une valeur.
#[derive(Debug, PartialEq, Eq)]
pub struct Dite {
    pub texte: String,
    /// La clé et la valeur, en JSON.
    pub json: String,
}

/// Dit une valeur que rendent [`origine`] ou [`rendue`].
pub fn dire(cle: &str, valeur: &Valeur) -> Dite {
    let nombre = |valeur: Option<&Valeur>| valeur.and_then(formes::nombre).unwrap_or(0.0);
    let guillemets = |texte: &str| serde_json::Value::from(texte).to_string();
    let hexa = |valeur: &Valeur| {
        let texte = valeur.texte().unwrap_or_default();
        u32::from_str_radix(texte.trim_start_matches("0x"), 16).unwrap_or(0)
    };
    let (titre, json, texte) = match genre(cle) {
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
            let (x, y) = (nombre(valeur.champ("x")), nombre(valeur.champ("y")));
            return Dite {
                texte: format!("vec2: [{x}, {y}]"),
                json: format!("\"vec2\": [{x},{y}]"),
            };
        }
        "marges" => {
            let cotes = ["top", "right", "bottom", "left"];
            let cotes = cotes.map(|cote| nombre(valeur.champ(cote)).to_string());
            ("css gap data", "css", cotes.join(" "))
        }
        "degrade" => {
            let couleurs = valeur.champ("colors").map_or(Vec::new(), formes::rangs);
            let mut mots: Vec<_> = couleurs.iter().map(|c| format!("{:x}", hexa(c))).collect();
            mots.push(format!("{:.0}deg", nombre(valeur.champ("angle")).trunc()));
            ("gradient data", "gradient", mots.join(" "))
        }
        _ => {
            let texte = formes::texte(valeur).unwrap_or_default();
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
    fn chaque_cle_a_sa_valeur_d_origine() {
        for (cle, _) in crate::reglages() {
            let valeur = origine(cle).unwrap_or_else(|| panic!("{cle}"));
            assert_ne!(valeur, Valeur::Rien, "{cle}");
        }
        assert_eq!(ORIGINES.len(), crate::reglages().count());
    }

    /// Relevé sur un vrai Hyprland.
    #[test]
    fn les_valeurs_se_disent_comme_hyprland() {
        let table = Valeur::champs([
            (
                "colors",
                Valeur::suite(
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
                Valeur::champs([("top", 1.into()), ("left", 2.into())]),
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
            assert_eq!(dire(cle, &rendue(cle, &valeur)).texte, attendue);
        }
        let vide = origine("cursor.default_monitor").unwrap();
        assert_eq!(vide, "".into());
        let dite = dire("cursor.default_monitor", &vide);
        assert_eq!(dite.json, "\"str\": \"[[EMPTY]]\"");
    }
}
