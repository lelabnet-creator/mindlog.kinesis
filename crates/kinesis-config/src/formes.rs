//! The values Hyprland 0.57.2 accepts, shape by shape.
//!
//! Collected on a real Hyprland: its verdicts are compared to ours, case by
//! case, in `crates/kinesis/tests/essais/verification.rs`.

use crate::Valeur;

/// What a value must be, written « entier 0 20 » or « texte a,b ».
#[derive(Debug, Clone, Copy)]
pub struct Forme<'a> {
    genre: &'a str,
    suite: &'a str,
}

type Lu = Result<(), String>;

/// A number in Lua's sense: « 1.5 » as text is one.
pub fn number(valeur: &Valeur) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    match valeur {
        Valeur::Entier(entier) => Some(*entier as f64),
        Valeur::Nombre(nombre) => Some(*nombre),
        Valeur::Texte(texte) => {
            let texte = texte.trim();
            if let Some(hexa) = texte.strip_prefix("0x") {
                return i64::from_str_radix(hexa, 16).ok().map(|n| n as f64);
            }
            // Rust also reads « inf » and « nan », Lua does not.
            let chiffre = texte.contains(|c: char| c.is_ascii_digit());
            texte.parse().ok().filter(|_| chiffre)
        }
        _ => None,
    }
}

/// A text in Lua's sense: a number is one.
pub fn text(valeur: &Valeur) -> Option<String> {
    match valeur {
        Valeur::Texte(texte) => Some(texte.clone()),
        Valeur::Entier(entier) => Some(entier.to_string()),
        Valeur::Nombre(nombre) => Some(nombre.to_string()),
        _ => None,
    }
}

/// True or false, when written the way Hyprland accepts it.
pub fn boolean(valeur: &Valeur) -> Option<bool> {
    match valeur {
        Valeur::Logique(logique) => Some(*logique),
        _ => match number(valeur)? {
            0.0 => Some(false),
            1.0 => Some(true),
            _ => None,
        },
    }
}

/// What a table contains, in order, as long as the indexes follow one another.
pub fn items(valeur: &Valeur) -> Vec<&Valeur> {
    let Valeur::Table(paires) = valeur else {
        return Vec::new();
    };
    (1..)
        .map_while(|rang| {
            let rang = Valeur::Entier(rang);
            paires.iter().find(|(cle, _)| *cle == rang).map(|(_, v)| v)
        })
        .collect()
}

/// A color, in `0xAARRVVBB`.
pub fn argb(texte: &str) -> Option<u32> {
    let hexa = |chiffres: &str, nombre: usize| {
        let bien = chiffres.len() == nombre && chiffres.chars().all(|c| c.is_ascii_hexdigit());
        bien.then(|| u32::from_str_radix(chiffres, 16).ok())?
    };
    // `rrvvbbaa`, the web page order.
    let web = |chiffres| hexa(chiffres, 8).map(|rvba| rvba.rotate_right(8));
    let pleine = |chiffres| hexa(chiffres, 6).map(|rvb| rvb | 0xff00_0000);
    let dans = |nom: &str| Some(texte.strip_prefix(nom)?.strip_suffix(')')?.trim());
    let teintes = |morceaux: &[&str]| {
        let teintes = morceaux.iter().map(|m| m.trim().parse::<u8>().ok());
        teintes.collect::<Option<Vec<_>>>()
    };
    let assembler = |opacite: u8, teintes: &[u8]| {
        teintes
            .iter()
            .fold(u32::from(opacite), |argb, t| argb << 8 | u32::from(*t))
    };
    if let Some(contenu) = dans("rgba(") {
        let morceaux: Vec<_> = contenu.split(',').collect();
        return match morceaux[..] {
            [seul] => web(seul),
            [_, _, _, opacite] => {
                let opacite = opacite.trim().parse::<f64>().ok()?;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let opacite = (opacite.clamp(0.0, 1.0) * 255.0) as u8;
                Some(assembler(opacite, &teintes(&morceaux[..3])?))
            }
            _ => None,
        };
    }
    if let Some(contenu) = dans("rgb(") {
        let morceaux: Vec<_> = contenu.split(',').collect();
        return match morceaux[..] {
            [seul] => pleine(seul),
            [_, _, _] => Some(assembler(255, &teintes(&morceaux)?)),
            _ => None,
        };
    }
    if let Some(chiffres) = texte.strip_prefix("0x") {
        #[allow(clippy::cast_possible_truncation)]
        return u64::from_str_radix(chiffres, 16).ok().map(|n| n as u32);
    }
    if let Some(chiffres) = texte.strip_prefix('#') {
        return match chiffres.len() {
            3 => pleine(&chiffres.chars().flat_map(|c| [c, c]).collect::<String>()),
            6 => pleine(chiffres),
            _ => web(chiffres),
        };
    }
    texte.parse().ok()
}

pub fn is_color(texte: &str) -> bool {
    argb(texte).is_some()
}

fn check_gradient(table: &Valeur) -> Lu {
    let Some(couleurs) = table.field("colors") else {
        return Err("un dégradé a une suite « colors »".into());
    };
    let couleurs = items(couleurs);
    if couleurs.is_empty() {
        return Err("« colors » est vide".into());
    }
    for ecrite in couleurs {
        Forme::parse("couleur").check(ecrite)?;
    }
    match table.field("angle") {
        Some(angle) if number(angle).is_none() => Err("« angle » est un nombre de degrés".into()),
        _ => Ok(()),
    }
}

const GRAISSES: &[(&str, i64)] = &[
    ("thin", 100),
    ("ultralight", 200),
    ("light", 300),
    ("semilight", 350),
    ("book", 380),
    ("normal", 400),
    ("medium", 500),
    ("semibold", 600),
    ("bold", 700),
    ("ultrabold", 800),
    ("heavy", 900),
    ("ultraheavy", 1000),
];

/// The font weight bearing this name, in lower case.
pub fn font_weight(nom: &str) -> Option<i64> {
    let connue = GRAISSES.iter().find(|(connu, _)| *connu == nom);
    connue.map(|(_, graisse)| *graisse)
}

/// A monitor mode: « 1920x1080@60 », « preferred »…
fn is_monitor_mode(texte: &str) -> bool {
    if matches!(texte, "" | "preferred" | "highres" | "highrr" | "maxwidth") {
        return true;
    }
    if let Some(ligne) = texte.strip_prefix("modeline ") {
        return ligne.split_whitespace().count() >= 9;
    }
    let (taille, cadence) = texte.split_once('@').unwrap_or((texte, "60"));
    let taille = taille.split_once('x');
    taille.is_some_and(|(l, h)| starts_with_number(l) && starts_with_number(h))
        && starts_with_number(cadence)
}

/// True if the text starts with a number: the rest is ignored.
fn starts_with_number(texte: &str) -> bool {
    let texte = texte.trim_start();
    let texte = texte.strip_prefix(['-', '+']).unwrap_or(texte);
    texte.starts_with(|c: char| c.is_ascii_digit())
}

/// A monitor position: « 0x0 », « auto-left »…
fn is_monitor_position(texte: &str) -> bool {
    if texte.is_empty() || texte == "auto" {
        return true;
    }
    if let Some(cote) = texte.strip_prefix("auto-") {
        let cote = cote.strip_prefix("center-").unwrap_or(cote);
        return matches!(cote, "right" | "left" | "up" | "down");
    }
    let place = texte.split_once('x');
    place.is_some_and(|(x, y)| starts_with_number(x) && starts_with_number(y))
}

/// A border rule: colors, then an angle, separated by spaces.
fn check_border(texte: &str) -> Lu {
    let mut couleurs = 0;
    for (rang, mot) in words(texte).into_iter().enumerate() {
        let angle = mot.strip_suffix("deg").unwrap_or(&mot);
        if is_color(&mot) {
            couleurs += 1;
        } else if rang == 0 && !mot.ends_with("deg") || angle.parse::<f64>().is_err() {
            return Err(format!("couleur invalide « {mot} »"));
        }
    }
    if couleurs == 0 {
        return Err("aucune couleur".into());
    }
    Ok(())
}

/// The words, without cutting what is between parentheses.
pub fn words(texte: &str) -> Vec<String> {
    let mut mots = vec![String::new()];
    let mut ouvertes = 0_i32;
    for c in texte.chars() {
        ouvertes += i32::from(c == '(') - i32::from(c == ')');
        if c.is_whitespace() && ouvertes <= 0 {
            mots.push(String::new());
        } else if let Some(mot) = mots.last_mut() {
            mot.push(c);
        }
    }
    mots.retain(|mot| !mot.is_empty());
    mots
}

/// One to three opacities, each followed or not by « override ».
fn is_opacity_list(texte: &str) -> bool {
    let mut nombres = texte.split_whitespace().filter(|mot| *mot != "override");
    let nombre = nombres.by_ref().take(4).map(|mot| mot.parse::<f64>());
    let lus: Vec<_> = nombre.collect();
    lus.len() <= 3 && lus.iter().all(Result::is_ok)
}

/// A window, a monitor or a workspace: its name, its number, or the object
/// itself.
fn is_target(valeur: &Valeur) -> bool {
    text(valeur).is_some()
        || ["address", "id", "name"]
            .iter()
            .any(|cle| valeur.field(cle).is_some())
}

impl<'a> Forme<'a> {
    pub fn parse(ecrite: &'a str) -> Self {
        let (genre, suite) = ecrite.split_once(' ').unwrap_or((ecrite, ""));
        Self { genre, suite }
    }

    pub fn kind(&self) -> &'a str {
        self.genre
    }

    /// Does the value have this shape? If not, says which one is expected.
    pub fn check(&self, valeur: &Valeur) -> Lu {
        let attendu = |quoi: &str| Err(format!("{quoi} est attendu"));
        let attendue = |quoi: &str| Err(format!("{quoi} est attendue"));
        match self.genre {
            "logique" if boolean(valeur).is_none() => attendu("true ou false"),
            "entier" => self.check_integer(valeur),
            // An action does not take `true` for a number, a setting does.
            "nombre" | "reel" => match (valeur, number(valeur)) {
                (Valeur::Logique(vaut), _) if self.genre == "nombre" => {
                    self.check_bounds(f64::from(u8::from(*vaut)))
                }
                (_, Some(vaut)) => self.check_bounds(vaut),
                _ => attendu("un nombre"),
            },
            "texte" => match text(valeur) {
                Some(texte) => self.check_choice(&texte),
                None => attendu("un texte"),
            },
            // Anything but a text is ignored.
            "mot" => text(valeur).map_or(Ok(()), |texte| self.check_choice(&texte)),
            "nomme" => match text(valeur) {
                Some(texte) if !texte.is_empty() => Ok(()),
                _ => attendu("un texte non vide"),
            },
            "couleur" => match text(valeur) {
                Some(texte) if is_color(&texte) => Ok(()),
                Some(texte) => Err(format!("couleur invalide « {texte} »")),
                None => attendue("une couleur"),
            },
            "degrade" => match valeur {
                Valeur::Table(_) => check_gradient(valeur),
                _ => Self::parse("couleur").check(valeur),
            },
            "bordure" => match (valeur, text(valeur)) {
                (Valeur::Table(_), _) => check_gradient(valeur),
                (_, Some(texte)) => check_border(&texte),
                _ => attendue("une couleur"),
            },
            "paire" => {
                let nombres = match valeur {
                    Valeur::Table(_) => items(valeur).into_iter().map(number).collect(),
                    _ => text(valeur).map_or(Vec::new(), |texte| {
                        let mots = texte.split([' ', ',']).filter(|mot| !mot.is_empty());
                        mots.map(|mot| mot.parse().ok()).collect()
                    }),
                };
                match nombres[..] {
                    [Some(_), Some(_)] => Ok(()),
                    _ => Err("deux nombres sont attendus".into()),
                }
            }
            "marges" => match valeur {
                Valeur::Table(_) => {
                    let faux = ["top", "right", "bottom", "left"].into_iter().find(|cote| {
                        let cote = valeur.field(cote);
                        cote.is_some_and(|cote| number(cote).is_none())
                    });
                    faux.map_or(Ok(()), |cote| attendu(&format!("{cote} : un nombre")))
                }
                _ if number(valeur).is_some() => Ok(()),
                _ => attendu("un nombre, ou une table top, right, bottom, left,"),
            },
            "graisse" => match number(valeur) {
                Some(vaut) if vaut >= 0.0 => Ok(()),
                None if text(valeur)
                    .is_some_and(|nom| font_weight(&nom.to_lowercase()).is_some()) =>
                {
                    Ok(())
                }
                _ => attendue("une graisse, comme 400 ou « bold »,"),
            },
            "mode" | "place" | "echelle" => match text(valeur) {
                None => attendu("un texte"),
                Some(texte) => {
                    let bon = match self.genre {
                        "mode" => is_monitor_mode(&texte),
                        "place" => is_monitor_position(&texte),
                        _ => {
                            matches!(texte.as_str(), "" | "auto")
                                || texte.parse::<f64>().is_ok_and(|echelle| echelle >= 0.25)
                        }
                    };
                    if bon {
                        Ok(())
                    } else {
                        Err(format!("« {texte} » n'est pas compris"))
                    }
                }
            },
            "expressions" => {
                let bon = match valeur {
                    Valeur::Table(_) => {
                        let rangs = items(valeur);
                        rangs.len() == 2 && rangs.iter().all(|v| text(v).is_some())
                    }
                    _ => text(valeur).is_some_and(|t| t.is_empty() || words(&t).len() >= 2),
                };
                if bon {
                    Ok(())
                } else {
                    Err("deux nombres ou deux calculs sont attendus".into())
                }
            }
            "plein" => {
                let bon = text(valeur).is_some_and(|texte| {
                    let mots: Vec<_> = texte.split_whitespace().collect();
                    !mots.is_empty() && mots.iter().take(2).all(|m| m.parse::<i32>().is_ok())
                });
                if bon {
                    Ok(())
                } else {
                    Err("deux états sont attendus, comme « 2 1 »".into())
                }
            }
            "opacites" => match text(valeur) {
                Some(texte) if is_opacity_list(&texte) => Ok(()),
                _ => Err("une à trois opacités sont attendues".into()),
            },
            "options" => {
                let Valeur::Table(paires) = valeur else {
                    return attendue("une table");
                };
                for (nom, contenu) in paires {
                    let Valeur::Texte(nom) = nom else {
                        return Err("chaque option a un nom".into());
                    };
                    if text(contenu).is_none() && !matches!(contenu, Valeur::Logique(_)) {
                        return attendu(&format!("{nom} : un texte, un nombre ou un booléen"));
                    }
                }
                Ok(())
            }
            "cible" if !is_target(valeur) => attendu("un objet, un nom ou un numéro"),
            _ => Ok(()),
        }
    }

    fn check_integer(&self, valeur: &Valeur) -> Lu {
        #[allow(clippy::cast_precision_loss)]
        match valeur {
            Valeur::Logique(logique) => self.check_bounds(f64::from(u8::from(*logique))),
            Valeur::Entier(entier) => self.check_bounds(*entier as f64),
            Valeur::Texte(nom) if self.named_integers().any(|(connu, _)| connu == nom) => Ok(()),
            _ if self.named_integers().next().is_none() => Err("un entier est attendu".into()),
            _ => {
                let noms: Vec<_> = self.named_integers().map(|(nom, _)| nom).collect();
                Err(format!(
                    "un entier est attendu, ou l'un de : {}",
                    noms.join(", ")
                ))
            }
        }
    }

    /// The integers that have a name.
    fn named_integers(&self) -> impl Iterator<Item = (&'a str, i64)> + use<'a> {
        let noms = self.suite.split(' ').nth(2).unwrap_or("");
        noms.split(',').filter_map(|nomme| {
            let (nom, entier) = nomme.split_once('=')?;
            Some((nom, entier.parse().ok()?))
        })
    }

    /// An accepted value, always written the same way: `"1"` and `1` both give
    /// `true` where true or false is expected. None: it does not count.
    pub fn normalize(&self, valeur: &Valeur) -> Option<Valeur> {
        #[allow(clippy::cast_possible_truncation)]
        let chiffre = |lu: f64| match lu.fract() {
            0.0 => Valeur::Entier(lu as i64),
            _ => Valeur::Nombre(lu),
        };
        let normale = match (self.genre, valeur) {
            ("logique", _) => boolean(valeur).map(Valeur::Logique),
            ("entier" | "nombre", Valeur::Logique(vaut)) => Some(i64::from(*vaut).into()),
            ("entier", Valeur::Texte(nom)) => {
                let connu = self.named_integers().find(|(connu, _)| connu == nom);
                connu.map(|(_, entier)| entier.into())
            }
            ("nombre" | "reel" | "marges", Valeur::Texte(_)) => number(valeur).map(chiffre),
            ("texte" | "nomme" | "opacites" | "plein", _) => text(valeur).map(Valeur::Texte),
            ("mot", _) => return text(valeur).map(Valeur::Texte),
            _ => None,
        };
        Some(normale.unwrap_or_else(|| valeur.clone()))
    }

    fn check_bounds(&self, vaut: f64) -> Lu {
        // Hyprland keeps its bounds in single precision: 0.1 is refused there
        // when the minimum is 0.1.
        let mut bornes = self.suite.split(' ').map(|borne| {
            #[allow(clippy::cast_possible_truncation)]
            match borne.parse::<f64>().ok()? {
                borne if self.genre == "entier" => Some(borne),
                borne => Some(f64::from(borne as f32)),
            }
        });
        let (moins, plus) = (bornes.next().flatten(), bornes.next().flatten());
        if let Some(moins) = moins.filter(|moins| vaut < *moins) {
            return Err(format!("{vaut} est sous le minimum, {moins}"));
        }
        if let Some(plus) = plus.filter(|plus| vaut > *plus) {
            return Err(format!("{vaut} dépasse le maximum, {plus}"));
        }
        Ok(())
    }

    fn check_choice(&self, texte: &str) -> Lu {
        let admis = self.suite.is_empty()
            || self.suite.split(',').any(|choix| {
                choix
                    .strip_suffix('*')
                    .map_or(choix == texte, |debut| texte.starts_with(debut))
            });
        if admis {
            Ok(())
        } else {
            Err(format!("« {texte} » n'est pas l'un de : {}", self.suite))
        }
    }
}
