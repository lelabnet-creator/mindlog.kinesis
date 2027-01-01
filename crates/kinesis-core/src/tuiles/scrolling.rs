//! `scrolling`: a tape of columns, and a view that follows the focus along
//! it.
//!
//! Ported from Hyprland 0.57.2's `ScrollingAlgorithm` and
//! `ScrollTapeController` (`src/layout/algorithm/tiled/scrolling/`). The
//! windows stand in columns side by side (or one under the other, depending
//! on the direction), a column may hold several windows one under the other,
//! and the view is a camera resting on the tape: its offset is the position
//! of the start of what it shows.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::minimums::{Besoins, hold};
use super::{Cadre, Coin, Disposition, Minimums, RaisonFocus, Refus, Zone};
use crate::{Fenetre, Marges, Point, Rect, Sens};

/// How wide a column may be, as a fraction of the screen: Hyprland's
/// `MIN_COLUMN_WIDTH` and `MAX_COLUMN_WIDTH`.
const LARGEUR_MIN: f32 = 0.05;
const LARGEUR_MAX: f32 = 1.0;
/// How tall a row may be, as a fraction of the column: Hyprland's
/// `MIN_ROW_HEIGHT` and `MAX_ROW_HEIGHT`.
const HAUTEUR_MIN: f32 = 0.1;
const HAUTEUR_MAX: f32 = 1.0;

/// In which direction the tape runs, and where the new windows appear.
/// Their names are the ones of Hyprland's `scrolling:direction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SensBande {
    /// Toward the right: columns side by side, the new ones on the right.
    #[default]
    #[serde(rename = "right")]
    Droite,
    /// Toward the left: the same, the tape flipped.
    #[serde(rename = "left")]
    Gauche,
    /// Toward the bottom: rows one under the other, the new ones below.
    #[serde(rename = "down")]
    Bas,
    /// Toward the top: the same, the tape flipped.
    #[serde(rename = "up")]
    Haut,
}

impl SensBande {
    /// Its name in Hyprland's configuration.
    #[must_use]
    pub fn from_name(nom: &str) -> Option<Self> {
        Some(match nom {
            "right" => Self::Droite,
            "left" => Self::Gauche,
            "down" => Self::Bas,
            "up" => Self::Haut,
            _ => return None,
        })
    }

    /// The tape runs along the width of the screen.
    fn horizontal(self) -> bool {
        matches!(self, Self::Droite | Self::Gauche)
    }

    /// The tape runs toward the start of its axis.
    fn renversee(self) -> bool {
        matches!(self, Self::Gauche | Self::Haut)
    }
}

/// A width one asks for: a share of the view, or pixels, gaps included. In a
/// file: a number, or a text like `"800px"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Largeur {
    Part(f64),
    Pixels(f64),
}

impl Largeur {
    /// Reads `0.5` or `800px`.
    #[must_use]
    pub fn read(texte: &str) -> Option<Self> {
        let texte = texte.trim();
        let (nombre, unite): (_, fn(f64) -> Self) = match texte.strip_suffix("px") {
            Some(nombre) => (nombre.trim_end(), Self::Pixels),
            None => (texte, Self::Part),
        };
        let nombre: f64 = nombre.parse().ok()?;
        nombre.is_finite().then(|| unite(nombre))
    }

    /// What it is of a view this long. Pixels stay between the allowed
    /// shares; a share is for the caller to clamp.
    fn share(self, utile: f64) -> f32 {
        match self {
            Self::Part(part) => part as f32,
            Self::Pixels(pixels) => {
                let part = pixels / utile.max(1.0);
                part.clamp(f64::from(LARGEUR_MIN), f64::from(LARGEUR_MAX)) as f32
            }
        }
    }

    /// The same, a share being kept between these bounds.
    fn clamped(self, au_moins: f32, au_plus: f32) -> Self {
        match self {
            Self::Part(part) => Self::Part(part.clamp(au_moins.into(), au_plus.into())),
            pixels @ Self::Pixels(_) => pixels,
        }
    }
}

impl From<f64> for Largeur {
    fn from(part: f64) -> Self {
        Self::Part(part)
    }
}

impl Serialize for Largeur {
    fn serialize<S: Serializer>(&self, vers: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Part(part) => vers.serialize_f64(*part),
            Self::Pixels(pixels) => vers.collect_str(&format_args!("{pixels}px")),
        }
    }
}

impl<'de> Deserialize<'de> for Largeur {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        struct Lecture;
        impl serde::de::Visitor<'_> for Lecture {
            type Value = Largeur;
            fn expecting(&self, dicte: &mut fmt::Formatter) -> fmt::Result {
                dicte.write_str("une part de l'écran, ou des pixels comme \"800px\"")
            }
            fn visit_f64<E: serde::de::Error>(self, part: f64) -> Result<Largeur, E> {
                Ok(Largeur::Part(part))
            }
            fn visit_i64<E: serde::de::Error>(self, part: i64) -> Result<Largeur, E> {
                Ok(Largeur::Part(part as f64))
            }
            fn visit_u64<E: serde::de::Error>(self, part: u64) -> Result<Largeur, E> {
                Ok(Largeur::Part(part as f64))
            }
            fn visit_str<E: serde::de::Error>(self, texte: &str) -> Result<Largeur, E> {
                let refus = || E::invalid_value(serde::de::Unexpected::Str(texte), &self);
                Largeur::read(texte).ok_or_else(refus)
            }
        }
        source.deserialize_any(Lecture)
    }
}

/// How the view welcomes the column of the focused window: Hyprland's
/// `scrolling:focus_fit_method`, kept as its number (0 or 1), and one more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ajustement(pub u8);

impl Ajustement {
    /// The column is centered on the screen.
    pub const CENTRER: u8 = 0;
    /// The column is brought inside the view, without moving more.
    pub const AJUSTER: u8 = 1;
    /// As the last one if a neighbor shows beside the column, centered
    /// otherwise, without showing what lies past the ends of the tape.
    pub const SELON_LA_PLACE: u8 = 2;
}

/// Accepts the number (`0`, `1` or `2`) or its name (`center`, `fit`, `smart`).
fn ajustement_de<'de, D: Deserializer<'de>>(desir: D) -> Result<u8, D::Error> {
    struct Nombre;
    impl serde::de::Visitor<'_> for Nombre {
        type Value = u8;
        fn expecting(&self, dicte: &mut std::fmt::Formatter) -> std::fmt::Result {
            dicte.write_str("0, 1, 2, \"center\", \"fit\" ou \"smart\"")
        }
        fn visit_u64<E: serde::de::Error>(self, nombre: u64) -> Result<u8, E> {
            u8::try_from(nombre).map_err(|_| {
                E::invalid_value(serde::de::Unexpected::Unsigned(nombre), &"0, 1 ou 2")
            })
        }
        fn visit_str<E: serde::de::Error>(self, texte: &str) -> Result<u8, E> {
            match texte {
                "center" => Ok(0),
                "fit" => Ok(1),
                "smart" => Ok(2),
                autre => Err(E::invalid_value(
                    serde::de::Unexpected::Str(autre),
                    &"\"center\", \"fit\" ou \"smart\"",
                )),
            }
        }
    }
    desir.deserialize_any(Nombre)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReglesDefilant {
    /// In which direction the tape runs, and where the new windows appear.
    #[serde(rename = "direction")]
    pub sens: SensBande,
    /// The width of a new column, as a fraction of the screen, from 0.1 to 1,
    /// or in pixels.
    #[serde(rename = "column_width")]
    pub largeur: Largeur,
    /// The widths `colresize +conf` and `-conf` cycle through, comma
    /// separated, like `0.333, 0.5, 800px, 1.0`.
    #[serde(rename = "column_widths")]
    pub largeurs: String,
    /// How the column of the focused window enters the view: 0 centers it,
    /// 1 fits it in without moving more than needed, 2 fits it in if a
    /// neighbor shows beside it, and centers it otherwise.
    #[serde(deserialize_with = "ajustement_de")]
    #[serde(rename = "fit_method")]
    pub ajustement: u8,
    /// Whether the view follows the focus: 0 never, 1 if the window is not
    /// visible enough, 2 as 1, without asking anything of the clicks.
    #[serde(rename = "follow_focus")]
    pub suivre_focus: u8,
    /// The fraction of a window that must be visible for the focus to follow
    /// it, from 0 to 1.
    #[serde(rename = "follow_min_visible")]
    pub visible_min: f64,
    /// True: a lone column spans the whole screen.
    #[serde(rename = "fullscreen_on_one_column")]
    pub plein_sur_une_colonne: bool,
    /// The focus between columns wraps around the tape.
    #[serde(rename = "wrap_focus")]
    pub boucle_focus: bool,
    /// `swapcol` wraps around the tape.
    #[serde(rename = "wrap_swap")]
    pub boucle_echange: bool,
    /// How much of the columns on both sides of the active one shows at
    /// least, in pixels. Zero shows nothing more, as Hyprland.
    #[serde(rename = "adjacent_preview", default)]
    pub apercu: f64,
}

impl Default for ReglesDefilant {
    fn default() -> Self {
        Self {
            sens: SensBande::default(),
            largeur: Largeur::Part(0.5),
            largeurs: "0.333, 0.5, 0.667, 1.0".to_owned(),
            ajustement: Ajustement::AJUSTER,
            suivre_focus: 1,
            visible_min: 0.4,
            plein_sur_une_colonne: true,
            boucle_focus: true,
            boucle_echange: true,
            apercu: 0.0,
        }
    }
}

/// The widths `colresize +conf` and `-conf` cycle through, as Hyprland reads
/// them: separated by commas, clamped, and the default ones if none survives.
fn largeurs_configurees(regles: &ReglesDefilant) -> Vec<Largeur> {
    let lues: Vec<_> = regles
        .largeurs
        .split(',')
        .filter_map(Largeur::read)
        .map(|largeur| largeur.clamped(LARGEUR_MIN, LARGEUR_MAX))
        .collect();
    if lues.is_empty() {
        return [0.333, 0.5, 0.667, 1.0].map(Largeur::Part).to_vec();
    }
    lues
}

/// A column of the tape: windows one under the other, and a width.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Colonne {
    /// The windows, from the first row to the last.
    fenetres: Vec<Fenetre>,
    /// The share of each of them along the secondary axis. Kept in single
    /// precision, as in Hyprland: without this, some half-pixels round to
    /// the other side.
    tailles: Vec<f32>,
    /// The share of the screen the column takes, along the primary axis.
    largeur: f32,
    /// The pixels one asked for, and the share they made: they hold as long
    /// as nothing else changes the share, and on a screen of another size.
    #[serde(default)]
    pixels: Option<(f64, f32)>,
    /// The last window of this column that had the keyboard: the focus
    /// between columns comes back to it.
    vue: Option<Fenetre>,
    /// The tile of each window, in the same order.
    tuiles: Vec<(Fenetre, Rect)>,
    /// The least its windows need along the primary axis, in pixels.
    #[serde(skip)]
    minimum: f64,
}

impl Colonne {
    fn nouveau(fenetre: Fenetre, largeur: Largeur, utile: f64) -> Self {
        let mut colonne = Self {
            fenetres: vec![fenetre],
            tailles: vec![1.0],
            largeur: 0.0,
            pixels: None,
            vue: None,
            tuiles: Vec::new(),
            minimum: 0.0,
        };
        colonne.widen(largeur, utile);
        colonne
    }

    /// Gives it this width, in a view this long.
    fn widen(&mut self, voulue: Largeur, utile: f64) {
        self.largeur = voulue.share(utile);
        self.pixels = match voulue {
            Largeur::Pixels(pixels) => Some((pixels, self.largeur)),
            Largeur::Part(_) => None,
        };
    }

    /// Keeps the pixels one asked for, if nobody changed the width since.
    fn follow_pixels(&mut self, utile: f64) {
        if let Some((pixels, part)) = self.pixels.take()
            && part == self.largeur
        {
            self.widen(Largeur::Pixels(pixels), utile);
        }
    }
}

/// Puts the shares back to one after one of them went away.
fn renormaliser(tailles: &mut [f32]) {
    let somme: f32 = tailles.iter().sum();
    if somme > 0.0 {
        for taille in tailles {
            *taille /= somme;
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Defilant {
    colonnes: Vec<Colonne>,
    /// The position of the view on the tape, in pixels along the primary
    /// axis.
    offset: f64,
    /// The settings as they were last seen: the focus follows them, and
    /// nothing passes them again at that moment.
    regles: ReglesDefilant,
    /// Some: the tape does not move anymore, and keeps this offset.
    bloquee: Option<f64>,
    /// What the windows need at least; the compositor tells it again.
    #[serde(skip)]
    minimums: Arc<Minimums>,
}

impl Defilant {
    pub(super) fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.colonnes
            .iter()
            .flat_map(|colonne| colonne.tuiles.iter().cloned())
            .collect()
    }

    /// The column and the row of this window.
    fn place_de(&self, fenetre: Fenetre) -> Option<(usize, usize)> {
        for (ci, colonne) in self.colonnes.iter().enumerate() {
            if let Some(ri) = colonne.fenetres.iter().position(|f| *f == fenetre) {
                return Some((ci, ri));
            }
        }
        None
    }

    fn colonne_de(&self, fenetre: Fenetre) -> Option<usize> {
        self.colonnes
            .iter()
            .position(|colonne| colonne.fenetres.contains(&fenetre))
    }

    /// The extent of the screen the tape runs along.
    fn primaire(&self, zone: &Zone) -> f64 {
        if self.regles.sens.horizontal() {
            zone.utile.l
        } else {
            zone.utile.h
        }
    }

    /// The extent of the screen the tape runs across.
    fn secondaire(&self, zone: &Zone) -> f64 {
        if self.regles.sens.horizontal() {
            zone.utile.h
        } else {
            zone.utile.l
        }
    }

    /// How much of the primary axis this column takes.
    fn taille_bande(&self, ci: usize, zone: &Zone) -> f64 {
        let utile = self.primaire(zone);
        if self.regles.plein_sur_une_colonne && self.colonnes.len() == 1 {
            return utile;
        }
        self.plain_size(ci, zone) + self.surplus(ci, zone)
    }

    /// What this column takes by its share alone. It leaves room for what
    /// one wants to see of its neighbors.
    fn plain_size(&self, ci: usize, zone: &Zone) -> f64 {
        let utile = self.primaire(zone);
        let voulue = utile * f64::from(self.colonnes[ci].largeur);
        let (avant, apres) = self.peeks(ci, zone);
        if avant + apres > 0.0 {
            voulue.min(utile - avant - apres)
        } else {
            voulue
        }
    }

    /// How much of the columns before and after this one must show.
    fn peeks(&self, ci: usize, zone: &Zone) -> (f64, f64) {
        let apercu = self.regles.apercu.clamp(0.0, self.primaire(zone) / 4.0);
        let si = |voisine: bool| if voisine { apercu } else { 0.0 };
        (si(ci > 0), si(ci + 1 < self.colonnes.len()))
    }

    /// What this column takes beyond its share, for its windows to have what
    /// they need: the tape grows, nobody else shrinks. Never more than the
    /// view, where one would not see it whole.
    fn surplus(&self, ci: usize, zone: &Zone) -> f64 {
        let utile = self.primaire(zone);
        let colonne = &self.colonnes[ci];
        (colonne.minimum.min(utile) - self.plain_size(ci, zone)).max(0.0)
    }

    /// Notes what each column needs: before any move of the view.
    fn measure(&mut self, zone: &Zone) {
        let utile = self.primaire(zone);
        for colonne in &mut self.colonnes {
            colonne.follow_pixels(utile);
        }
        let besoins = Besoins::new(&self.minimums, zone);
        let couchee = self.regles.sens.horizontal();
        for colonne in &mut self.colonnes {
            colonne.minimum = colonne
                .fenetres
                .iter()
                .filter_map(|fenetre| besoins.announced(*fenetre))
                .map(|(l, h)| if couchee { l } else { h })
                .fold(0.0, f64::max);
        }
    }

    /// Where this column begins on the tape.
    fn debut_bande(&self, ci: usize, zone: &Zone) -> f64 {
        (0..ci).map(|j| self.taille_bande(j, zone)).sum()
    }

    /// How long the whole tape is.
    fn etendue(&self, zone: &Zone) -> f64 {
        let utile = self.primaire(zone);
        if self.regles.plein_sur_une_colonne && self.colonnes.len() == 1 {
            return utile;
        }
        if self.regles.apercu > 0.0 {
            return self.debut_bande(self.colonnes.len(), zone);
        }
        self.colonnes
            .iter()
            .map(|colonne| f64::from(colonne.largeur))
            .sum::<f64>()
            * utile
            + (0..self.colonnes.len())
                .map(|ci| self.surplus(ci, zone))
                .sum::<f64>()
    }

    /// Moves the view, unless the tape is inhibited.
    fn regler_offset(&mut self, voulu: f64) {
        self.offset = self.bloquee.unwrap_or(voulu);
    }

    fn pousser_offset(&mut self, delta: f64) {
        let voulu = self.offset + delta;
        self.regler_offset(voulu);
    }

    /// Centers the tape when it fits in the view, and keeps the view on the
    /// tape otherwise: Hyprland's `calculateCameraOffset`.
    fn caler_camera(&mut self, zone: &Zone) {
        let utile = self.primaire(zone);
        let etendue = self.etendue(zone);
        if etendue < utile {
            self.regler_offset(((etendue - utile) / 2.0).round());
        }
        if etendue > utile && self.offset < 0.0 && self.regles.ajustement != Ajustement::CENTRER {
            self.regler_offset(0.0);
        }
    }

    /// The box of a whole column.
    fn box_bande(&self, ci: usize, zone: &Zone) -> Rect {
        let utile = self.primaire(zone);
        let secondaire = self.secondaire(zone);
        let debut = self.debut_bande(ci, zone);
        let taille = self.taille_bande(ci, zone);
        let pos = if self.regles.sens.renversee() {
            utile - debut - taille + self.offset
        } else {
            debut - self.offset
        };
        if self.regles.sens.horizontal() {
            Rect::new(zone.utile.x + pos, zone.utile.y, taille, secondaire)
        } else {
            Rect::new(zone.utile.x, zone.utile.y + pos, secondaire, taille)
        }
    }

    /// Where each row of this column begins, and its size.
    fn rows(&self, ci: usize, zone: &Zone) -> Vec<(f64, f64)> {
        let secondaire = self.secondaire(zone);
        let colonne = &self.colonnes[ci];
        let tailles = colonne.tailles.iter().map(|t| f64::from(*t) * secondaire);
        let mut tailles: Vec<_> = tailles.collect();
        let besoins = Besoins::new(&self.minimums, zone);
        let travers = |(l, h)| {
            if self.regles.sens.horizontal() { h } else { l }
        };
        let trop_petite = colonne.fenetres.iter().zip(&tailles).any(|(f, taille)| {
            let annonce = besoins.announced(*f).map(travers);
            annonce.is_some_and(|mini| *taille < mini - 0.5)
        });
        if trop_petite {
            let voulues = tailles.clone();
            besoins.settle(|besoins| {
                let fenetres = colonne.fenetres.iter();
                let minimums: Vec<_> = fenetres.map(|f| travers(besoins.of(*f))).collect();
                tailles.clone_from(&voulues);
                hold(secondaire, &mut tailles, &minimums)
            });
        }
        let mut pos = 0.0;
        let place = |taille: f64| {
            let ici = pos;
            pos += taille;
            (ici, taille)
        };
        tailles.into_iter().map(place).collect()
    }

    /// The shares of the rows become those that show, when their minimums
    /// hold them.
    fn keep_shown_rows(&mut self, ci: usize, zone: &Zone) {
        let secondaire = self.secondaire(zone);
        let rangees = self.rows(ci, zone);
        // Minimums that do not fit may crush a row below what a share can be.
        if rangees
            .iter()
            .any(|(_, h)| *h < f64::from(HAUTEUR_MIN) * secondaire)
        {
            return;
        }
        for (taille, (_, montree)) in self.colonnes[ci].tailles.iter_mut().zip(rangees) {
            if (montree - f64::from(*taille) * secondaire).abs() > 0.5 {
                *taille = (montree / secondaire) as f32;
            }
        }
    }

    /// Redoes the tape, and the box of every window.
    pub(super) fn redistribute(&mut self, zone: &Zone, regles: &ReglesDefilant) {
        self.regles = regles.clone();
        self.measure(zone);
        self.caler_camera(zone);
        let reprises: Vec<_> = self
            .colonnes
            .iter()
            .enumerate()
            .map(|(ci, colonne)| {
                let bande = self.box_bande(ci, zone);
                let rangees = self.rows(ci, zone).into_iter();
                let boites = rangees.map(|(pos, taille)| {
                    if self.regles.sens.horizontal() {
                        Rect::new(bande.x, bande.y + pos, bande.l, taille)
                    } else {
                        Rect::new(bande.x + pos, bande.y, taille, bande.h)
                    }
                });
                let fenetres = colonne.fenetres.iter().copied();
                fenetres.zip(boites).collect::<Vec<_>>()
            })
            .collect();
        for (tuiles, colonne) in reprises.into_iter().zip(&mut self.colonnes) {
            colonne.tuiles = tuiles;
        }
    }

    /// The gaps and border of this tile. On the primary axis the gap stays
    /// on both sides, the tape continues behind; along the secondary axis,
    /// the ends of the tape keep their edge. What Hyprland's
    /// `targetBoxWithGaps` does.
    pub(super) fn content(
        &self,
        entre: Marges,
        bordure: f64,
        fenetre: Fenetre,
        tuile: &Rect,
    ) -> Rect {
        let (haut, bas, gauche, droite) = match self.place_de(fenetre) {
            Some((ci, ri)) => {
                let nombre = self.colonnes[ci].fenetres.len();
                let (voisine_avant, voisine_apres) = if self.regles.sens.renversee() {
                    (ri + 1 < nombre, ri > 0)
                } else {
                    (ri > 0, ri + 1 < nombre)
                };
                // The gap stays where a neighbor stands, along the secondary
                // axis; on the primary one, the tape continues behind.
                if self.regles.sens.horizontal() {
                    (
                        if voisine_avant { entre.haut } else { 0.0 },
                        if voisine_apres { entre.bas } else { 0.0 },
                        entre.gauche,
                        entre.droite,
                    )
                } else {
                    (
                        entre.haut,
                        entre.bas,
                        if voisine_avant { entre.gauche } else { 0.0 },
                        if voisine_apres { entre.droite } else { 0.0 },
                    )
                }
            }
            // Nobody we know: only the border.
            None => (0.0, 0.0, 0.0, 0.0),
        };
        // The surface of the window, border taken off first, and its edges
        // rounded: what the client of Hyprland is told, and the fractions
        // of the tape often fall on half pixels.
        Rect {
            x: tuile.x + gauche,
            y: tuile.y + haut,
            l: (tuile.l - gauche - droite).max(0.0),
            h: (tuile.h - haut - bas).max(0.0),
        }
        .inset(bordure.into())
        .pixel_snapped()
    }

    /// The width of a new column.
    fn largeur_par_defaut(regles: &ReglesDefilant) -> Largeur {
        regles.largeur.clamped(0.1, LARGEUR_MAX)
    }

    /// Tiles a new window in a column of its own, just after the one of
    /// `sur`, and welcomes it in the view.
    fn poser(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        zone: &Zone,
        regles: &ReglesDefilant,
    ) {
        if self.colonne_de(fenetre).is_some() {
            return;
        }
        let ici = sur.and_then(|sur| self.colonne_de(sur));
        let rang = ici.map_or(self.colonnes.len(), |ici| ici + 1);
        let utile = self.primaire(zone);
        let colonne = Colonne::nouveau(fenetre, Self::largeur_par_defaut(regles), utile);
        self.colonnes.insert(rang, colonne);
        self.fit_col(rang, zone);
        self.redistribute(zone, regles);
    }

    /// The window under this point, the one Hyprland's hit test finds for
    /// the drop of a window: only the tiled ones answer, on the boxes as
    /// they show, gaps and border taken off. A point on the shared edge of
    /// two windows belongs to the last one opened, so the walk keeps the
    /// last match, and the edges count for both neighbors.
    fn tile_at(&self, point: Point, (entre, bordure): (Marges, f64)) -> Option<Fenetre> {
        // Strictly inside: a point on a shared edge, or in a gap, falls on
        // no window of Hyprland either, and the tape grows by one column.
        let mut trouvee = None;
        for colonne in &self.colonnes {
            for (fenetre, tuile) in &colonne.tuiles {
                let boite = self.content(entre, bordure, *fenetre, tuile);
                if point.x > boite.x
                    && point.x < boite.right()
                    && point.y > boite.y
                    && point.y < boite.bottom()
                {
                    trouvee = Some(*fenetre);
                }
            }
        }
        trouvee
    }

    pub(super) fn open(
        &mut self,
        fenetre: Fenetre,
        _sur: Option<Fenetre>,
        souris: Point,
        zone: &Zone,
        regles: &ReglesDefilant,
        apparence: (Marges, f64),
    ) {
        // Hyprland drops the window on the tiled window under the pointer,
        // and without one, gives it a column at the end of the tape: the
        // active one counts for nothing here.
        let sur = self.tile_at(souris, apparence);
        self.poser(fenetre, sur, zone, regles);
    }

    /// Tiles a window that floated or comes from another screen: after the
    /// column under `vers` if it says where, else after the one of `sur`.
    pub(super) fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        _souris: Point,
        vers: Option<Point>,
        zone: &Zone,
        (regles, apparence): (&ReglesDefilant, (Marges, f64)),
    ) {
        let sur = vers
            .and_then(|vers| self.tile_at(vers, apparence))
            .or_else(|| sur.filter(|sur| self.colonne_de(*sur).is_some()));
        self.poser(fenetre, sur, zone, regles);
    }

    /// Takes a window out of its column. True if the column emptied and
    /// left the tape.
    fn retirer(&mut self, ci: usize, ri: usize) -> bool {
        let colonne = &mut self.colonnes[ci];
        colonne.fenetres.remove(ri);
        colonne.tailles.remove(ri);
        renormaliser(&mut colonne.tailles);
        if colonne.fenetres.is_empty() {
            self.colonnes.remove(ci);
            return true;
        }
        false
    }

    /// Adds a window to a column, right after this row: the shares rescale,
    /// and the new one takes one more of the column.
    fn ajouter_dans(&mut self, ci: usize, fenetre: Fenetre, apres: usize) {
        let colonne = &mut self.colonnes[ci];
        let nombre = colonne.fenetres.len();
        let nouvelle = 1.0 / (nombre + 1) as f32;
        for taille in &mut colonne.tailles {
            *taille *= nombre as f32 / (nombre + 1) as f32;
        }
        colonne.fenetres.insert(apres + 1, fenetre);
        colonne.tailles.insert(apres + 1, nouvelle);
    }

    /// A column of its own, put in this place of the tape.
    fn planter_colonne(
        &mut self,
        rang: usize,
        fenetre: Fenetre,
        zone: &Zone,
        regles: &ReglesDefilant,
    ) {
        let utile = self.primaire(zone);
        let colonne = Colonne::nouveau(fenetre, Self::largeur_par_defaut(regles), utile);
        self.colonnes.insert(rang.min(self.colonnes.len()), colonne);
    }

    pub(super) fn close(&mut self, fenetre: Fenetre, zone: &Zone, regles: &ReglesDefilant) {
        let Some((ci, ri)) = self.place_de(fenetre) else {
            return;
        };
        let derniere = ci + 1 == self.colonnes.len();
        let vide = self.colonnes[ci].fenetres.len() <= 1;
        if derniere && vide {
            // The view goes back by the width of the column that leaves, so
            // that no empty space stays in sight.
            self.pousser_offset(-(self.plain_size(ci, zone) + self.surplus(ci, zone)));
        }
        let partie = self.retirer(ci, ri);
        if partie {
            // No extra space may stay behind the tape.
            let au_plus = (self.etendue(zone) - self.primaire(zone)).max(1.0);
            self.regler_offset(self.offset.clamp(0.0, au_plus));
        }
        self.redistribute(zone, regles);
    }

    /// Changes which window stands on this place, without moving anything.
    pub(super) fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        for colonne in &mut self.colonnes {
            for fenetre in &mut colonne.fenetres {
                if *fenetre == ancienne {
                    *fenetre = nouvelle;
                }
            }
            if colonne.vue == Some(ancienne) {
                colonne.vue = Some(nouvelle);
            }
            for (fenetre, _) in &mut colonne.tuiles {
                if *fenetre == ancienne {
                    *fenetre = nouvelle;
                }
            }
        }
    }

    pub(super) fn swap(&mut self, a: Fenetre, b: Fenetre) {
        let (Some((ca, ra)), Some((cb, rb))) = (self.place_de(a), self.place_de(b)) else {
            return;
        };
        self.colonnes[ca].fenetres[ra] = b;
        self.colonnes[cb].fenetres[rb] = a;
    }

    /// Translates a gesture direction into the axes of the tape: what
    /// Hyprland's `rotateDir` does.
    fn tourner(&self, sens: Sens) -> Sens {
        match self.regles.sens {
            SensBande::Droite => sens,
            SensBande::Gauche => match sens {
                Sens::Gauche => Sens::Droite,
                Sens::Droite => Sens::Gauche,
                autre => autre,
            },
            SensBande::Haut => match sens {
                Sens::Haut => Sens::Droite,
                Sens::Bas => Sens::Gauche,
                Sens::Gauche => Sens::Haut,
                Sens::Droite => Sens::Bas,
            },
            SensBande::Bas => match sens {
                Sens::Haut => Sens::Gauche,
                Sens::Bas => Sens::Droite,
                Sens::Gauche => Sens::Haut,
                Sens::Droite => Sens::Bas,
            },
        }
    }

    /// The row to insert after, from a coordinate along the secondary axis:
    /// Hyprland's `idxForHeight`, on the boxes as they stand.
    fn rang_sur(&self, ci: usize, secondaire: f64) -> usize {
        let tuiles = &self.colonnes[ci].tuiles;
        if tuiles.is_empty() {
            return 0;
        }
        let premiere = |tuile: &Rect| {
            if self.regles.sens.horizontal() {
                tuile.y
            } else {
                tuile.x
            }
        };
        for (i, (_, tuile)) in tuiles.iter().enumerate() {
            if premiere(tuile) < secondaire {
                continue;
            }
            return i.saturating_sub(1);
        }
        tuiles.len() - 1
    }

    /// Where the pointer would be: at the middle of the moved window, where
    /// it rests while the window has the focus. Hyprland reads the true
    /// pointer there; this is the knowledge we have of it.
    fn souris_presumee(&self, fenetre: Fenetre) -> Option<f64> {
        let tuile = self
            .place_de(fenetre)
            .and_then(|(ci, ri)| self.colonnes[ci].tuiles.get(ri))
            .map(|(_, tuile)| *tuile)?;
        Some(if self.regles.sens.horizontal() {
            tuile.center().y
        } else {
            tuile.center().x
        })
    }

    pub(super) fn move_window(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        _voisine: Option<Fenetre>,
        zone: &Zone,
        regles: &ReglesDefilant,
    ) {
        let Some((ci, ri)) = self.place_de(fenetre) else {
            return;
        };
        let souris = self.souris_presumee(fenetre);
        let seule = self.colonnes[ci].fenetres.len() == 1;
        match self.tourner(sens) {
            // One row up or down: the two windows trade their places, and
            // the row sizes stay where they are, attached to the places
            // (Hyprland's `SColumnData::up` and `down`).
            tourne @ (Sens::Haut | Sens::Bas) => {
                let nombre = self.colonnes[ci].fenetres.len();
                let vers = if tourne == Sens::Haut {
                    ri.checked_sub(1)
                } else {
                    (ri + 1 < nombre).then_some(ri + 1)
                };
                if let Some(vers) = vers {
                    let colonne = &mut self.colonnes[ci];
                    colonne.fenetres.swap(ri, vers);
                }
            }
            Sens::Gauche => {
                // Alone at the origin, going back has no meaning.
                if ci == 0 && seule {
                    // Hyprland still brings the view back on the column.
                    self.center_or_fit(ci, zone);
                    self.redistribute(zone, regles);
                    return;
                }
                let la = ci.checked_sub(1);
                self.retirer(ci, ri);
                match la {
                    Some(la) => {
                        let rang = souris.map_or(0, |souris| self.rang_sur(la, souris));
                        self.ajouter_dans(la, fenetre, rang);
                    }
                    None => self.planter_colonne(0, fenetre, zone, regles),
                }
                let ici = self.colonne_de(fenetre).unwrap_or(0);
                self.center_or_fit(ici, zone);
            }
            Sens::Droite => {
                let derniere = ci + 1 == self.colonnes.len();
                // Alone at the end, going further has no meaning.
                if derniere && seule {
                    self.center_or_fit(ci, zone);
                    self.redistribute(zone, regles);
                    return;
                }
                let suivante = (ci + 1 < self.colonnes.len()).then_some(ci + 1);
                let partie = self.retirer(ci, ri);
                match suivante {
                    Some(la) => {
                        // The column that emptied left the tape: the next
                        // one took its place.
                        let la = if partie { la - 1 } else { la };
                        let rang = souris.map_or(0, |souris| self.rang_sur(la, souris));
                        self.ajouter_dans(la, fenetre, rang);
                    }
                    None => self.planter_colonne(self.colonnes.len(), fenetre, zone, regles),
                }
                let ici = self.colonne_de(fenetre).unwrap_or(0);
                self.center_or_fit(ici, zone);
            }
        }
        self.redistribute(zone, regles);
    }

    pub(super) fn resize(
        &mut self,
        fenetre: Fenetre,
        (dx, dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &ReglesDefilant,
    ) {
        let Some((ci, ri)) = self.place_de(fenetre) else {
            return;
        };
        let horizontal = self.regles.sens.horizontal();
        let (ajuste_dx, ajuste_dy) = if horizontal { (dx, dy) } else { (dy, dx) };
        let (utile, haut_utile) = (self.primaire(zone), zone.utile.h);
        // As in Hyprland: the fractions come from the deltas over the width
        // and the height of the screen, whatever the direction of the tape.
        let frac_x = (ajuste_dx / zone.utile.l) as f32;
        let frac_y = (ajuste_dy / haut_utile) as f32;
        let mut mod_y = frac_y;
        // Hyprland, with no corner: it resizes from the bottom right, unless
        // there is a row above, and then from the top right, the other way
        // around.
        let plusieurs = self.colonnes[ci].fenetres.len() > 1;
        let (bord_gauche, bord_bas, bord_haut) = match coin {
            None if plusieurs => {
                if ri > 0 {
                    mod_y = -mod_y;
                    (false, false, true)
                } else {
                    (false, true, false)
                }
            }
            None => (false, false, false),
            Some(coin) => {
                let gauche = if horizontal { coin.gauche } else { coin.haut };
                (gauche, !coin.haut, coin.haut)
            }
        };

        // An edge one drags leaves from where it is seen.
        let surplus = self.surplus(ci, zone);
        let montree = self.plain_size(ci, zone);
        let retenue = montree < utile * f64::from(self.colonnes[ci].largeur);
        if (surplus > 0.0 || retenue) && frac_x != 0.0 {
            self.colonnes[ci].largeur = ((montree + surplus) / utile) as f32;
        }
        let au_moins = (self.colonnes[ci].minimum.min(utile) / utile) as f32;
        let au_moins = au_moins.max(LARGEUR_MIN);
        if plusieurs && frac_y != 0.0 {
            self.keep_shown_rows(ci, zone);
        }

        let debut = self.debut_bande(ci, zone);
        let fin = debut + self.taille_bande(ci, zone);
        let (sur_ecran_debut, sur_ecran_fin) = (debut - self.offset, fin - self.offset);
        if bord_gauche {
            // The right edge stays where it stands: the view follows.
            let ancienne = self.colonnes[ci].largeur;
            let mut reel = (ancienne - frac_x).clamp(au_moins, LARGEUR_MAX) - ancienne;
            if f64::from(reel) * utile > sur_ecran_debut {
                reel = (sur_ecran_debut / utile) as f32;
            }
            // Hyprland lets the column shrink past its minimum here, down to
            // a negative width; the tape of ours stays a tape.
            reel = reel.max(au_moins - ancienne);
            if reel != 0.0 {
                self.colonnes[ci].largeur += reel;
                self.pousser_offset(f64::from(reel) * utile);
            }
        } else {
            let ancienne = self.colonnes[ci].largeur;
            let mut reel = (ancienne + frac_x).clamp(au_moins, LARGEUR_MAX) - ancienne;
            if sur_ecran_fin + f64::from(reel) * utile > utile {
                reel = ((utile - sur_ecran_fin) / utile) as f32;
            }
            // As on the other edge: the tape of ours stays a tape.
            reel = reel.max(au_moins - ancienne);
            if reel != 0.0 {
                self.colonnes[ci].largeur += reel;
            }
        }

        // Between two rows of the column.
        if plusieurs {
            let tailles = &mut self.colonnes[ci].tailles;
            let suivante = (ri + 1 < tailles.len()).then_some(ri + 1);
            let precedente = ri.checked_sub(1);
            if bord_bas && let Some(rsuiv) = suivante {
                let (taille_moi, taille_suiv) = (tailles[ri], tailles[rsuiv]);
                if !(taille_suiv <= HAUTEUR_MIN && mod_y >= 0.0) {
                    let ajuste = mod_y.clamp(-taille_moi + HAUTEUR_MIN, taille_suiv - HAUTEUR_MIN);
                    tailles[rsuiv] = (taille_suiv - ajuste).clamp(HAUTEUR_MIN, HAUTEUR_MAX);
                    tailles[ri] = (taille_moi + ajuste).clamp(HAUTEUR_MIN, HAUTEUR_MAX);
                }
            } else if bord_haut && let Some(rprec) = precedente {
                let (taille_moi, taille_prec) = (tailles[ri], tailles[rprec]);
                if !((taille_prec <= HAUTEUR_MIN && mod_y <= 0.0)
                    || (taille_moi <= HAUTEUR_MIN && dy >= 0.0))
                {
                    let ajuste =
                        mod_y.clamp(-(taille_prec - HAUTEUR_MIN), taille_moi - HAUTEUR_MIN);
                    tailles[rprec] = (taille_prec + ajuste).clamp(HAUTEUR_MIN, HAUTEUR_MAX);
                    tailles[ri] = (taille_moi - ajuste).clamp(HAUTEUR_MIN, HAUTEUR_MAX);
                }
            }
        }
        if plusieurs && frac_y != 0.0 {
            self.keep_shown_rows(ci, zone);
        }
        self.redistribute(zone, regles);
    }

    fn center_col(&mut self, ci: usize, zone: &Zone) {
        self.measure(zone);
        let utile = self.primaire(zone);
        let debut = self.debut_bande(ci, zone);
        let taille = self.taille_bande(ci, zone);
        self.regler_offset(debut - (utile - taille) / 2.0);
    }

    fn fit_col(&mut self, ci: usize, zone: &Zone) {
        self.measure(zone);
        let utile = self.primaire(zone);
        let debut = self.debut_bande(ci, zone);
        let taille = self.taille_bande(ci, zone);
        let (avant, apres) = self.peeks(ci, zone);
        let (lo, hi) = (debut - utile + taille + apres, debut - avant);
        // A column held to what its neighbors leave fills it to a rounding.
        let (lo, hi) = if avant + apres > 0.0 && (lo - hi).abs() < 0.01 {
            (hi, hi)
        } else {
            (lo, hi)
        };
        if lo > hi {
            // The column is wider than the view: centered, it shows at
            // least its middle.
            self.center_col(ci, zone);
            return;
        }
        self.regler_offset(self.offset.clamp(lo, hi));
    }

    fn center_or_fit(&mut self, ci: usize, zone: &Zone) {
        match self.regles.ajustement {
            Ajustement::CENTRER => self.center_col(ci, zone),
            Ajustement::SELON_LA_PLACE if !self.shows_with_a_neighbor(ci, zone) => {
                self.center_col(ci, zone);
                let fin = (self.etendue(zone) - self.primaire(zone)).max(0.0);
                self.regler_offset(self.offset.clamp(0.0, fin));
            }
            _ => self.fit_col(ci, zone),
        }
    }

    /// True if the view is long enough for this column and one beside it,
    /// or if it has none.
    fn shows_with_a_neighbor(&self, ci: usize, zone: &Zone) -> bool {
        let taille = |j| self.taille_bande(j, zone);
        let a_cote = |j: &usize| j.abs_diff(ci) == 1;
        let mut voisines = (0..self.colonnes.len()).filter(a_cote).peekable();
        voisines.peek().is_none()
            || voisines.any(|j| taille(ci) + taille(j) <= self.primaire(zone) + 1.0)
    }

    /// True if the column stands entirely in the view.
    fn visible(&self, ci: usize, zone: &Zone, entiere: bool) -> bool {
        let utile = self.primaire(zone);
        let debut = self.debut_bande(ci, zone);
        let fin = debut + self.taille_bande(ci, zone);
        if entiere {
            debut >= self.offset && fin <= self.offset + utile
        } else {
            debut < self.offset + utile && self.offset < fin
        }
    }

    /// The column at the middle of the view.
    fn colonne_au_centre(&self, zone: &Zone) -> usize {
        let centre = self.offset + self.primaire(zone) / 2.0;
        let mut fin = 0.0;
        for i in 0..self.colonnes.len() {
            fin += self.taille_bande(i, zone);
            if fin >= centre - 2.0 {
                return i;
            }
        }
        self.colonnes.len().saturating_sub(1)
    }

    /// The view offset that puts the column `ci` at the start: Hyprland
    /// sums the widths over `USABLE.w`, whatever the direction of the tape,
    /// and the vertical tapes keep this overshoot.
    fn somme_avant(&self, ci: usize, zone: &Zone) -> f64 {
        if self.regles.apercu > 0.0 {
            return self.debut_bande(ci, zone);
        }
        self.colonnes[..ci]
            .iter()
            .map(|colonne| zone.utile.l * f64::from(colonne.largeur))
            .sum::<f64>()
            + (0..ci).map(|j| self.surplus(j, zone)).sum::<f64>()
    }

    /// The view welcomes the column of the window that took the keyboard,
    /// the way Hyprland's focus event does, according to the reason: a hard
    /// one always brings the column into the view; a dispatch asks
    /// `follow_focus`; a soft one asks, besides, that the window be visible
    /// enough.
    pub(super) fn focus(
        &mut self,
        fenetre: Option<Fenetre>,
        raison: super::RaisonFocus,
        zone: &Zone,
    ) {
        let Some((ci, ri)) = fenetre.and_then(|fenetre| self.place_de(fenetre)) else {
            return;
        };
        let regles = self.regles.clone();
        match raison {
            super::RaisonFocus::Forte => {}
            super::RaisonFocus::Dispatch => {
                if regles.suivre_focus == 0 {
                    return;
                }
            }
            super::RaisonFocus::Douce => {
                if regles.suivre_focus == 0 {
                    return;
                }
                if regles.visible_min > 0.0
                    && let Some(tuile) = self.colonnes[ci].tuiles.get(ri).map(|(_, tuile)| *tuile)
                {
                    // The part of the window the screen shows, along the
                    // tape. Hyprland reads the window once the gaps are
                    // taken off; a whole gap of difference changes nothing
                    // at the threshold.
                    let (debut, fin, etendue) = if self.regles.sens.horizontal() {
                        (tuile.x, tuile.right(), zone.ecran.l)
                    } else {
                        (tuile.y, tuile.bottom(), zone.ecran.h)
                    };
                    let visible = fin.min(zone.ecran.right()) - debut.max(zone.ecran.x);
                    if visible < etendue * regles.visible_min.clamp(0.0, 1.0) {
                        return;
                    }
                }
                if self.visible(ci, zone, true) {
                    return;
                }
            }
        }
        self.center_or_fit(ci, zone);
        self.redistribute(zone, &regles);
    }

    pub(super) fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        zone: &Zone,
        regles: &ReglesDefilant,
    ) -> Result<Option<Fenetre>, Refus> {
        let argument = arguments.first().copied().unwrap_or("");
        let place = || {
            active
                .and_then(|active| self.place_de(active))
                .ok_or(Refus::Etat("aucune tuile active"))
        };
        // Hyprland's `getPlusMinusKeywordResult`: `+2`, `-2` and `2`, the
        // sign carried by the number itself.
        let plus_ou_moins = |texte: &str| -> Option<f64> { texte.trim().parse().ok() };
        let mut a_activer = None;
        match mot {
            "move" => match argument {
                "+col" | "col" => {
                    let (ci, _) = place()?;
                    let Some(suivante) = (ci + 1 < self.colonnes.len()).then_some(ci + 1) else {
                        // Nothing further: the view goes to the end of the
                        // tape, and nobody keeps the keyboard.
                        self.regler_offset(self.etendue(zone));
                        self.redistribute(zone, regles);
                        return Ok(None);
                    };
                    self.center_or_fit(suivante, zone);
                    a_activer = self.colonnes[suivante].fenetres.first().copied();
                }
                "-col" => {
                    let Some((ci, _)) = active.and_then(|active| self.place_de(active)) else {
                        // Nobody here: the view goes to the last column, and
                        // its last window takes the keyboard.
                        if let Some(derniere) = self.colonnes.len().checked_sub(1) {
                            self.center_col(derniere, zone);
                            a_activer = self.colonnes[derniere].fenetres.last().copied();
                            self.redistribute(zone, regles);
                        }
                        return Ok(a_activer);
                    };
                    if let Some(precedente) = ci.checked_sub(1) {
                        self.center_or_fit(precedente, zone);
                        a_activer = self.colonnes[precedente].fenetres.last().copied();
                    }
                }
                _ => {
                    let delta = plus_ou_moins(argument).ok_or(Refus::Argument("decalage"))?;
                    self.pousser_offset(-delta);
                    if !self.colonnes.is_empty() {
                        let au_centre = self.colonne_au_centre(zone);
                        a_activer = self.colonnes[au_centre].fenetres.first().copied();
                    }
                }
            },
            "colresize" => {
                let (ci, _) = place()?;
                let utile = self.primaire(zone);
                if argument == "all" {
                    let valeur = arguments
                        .get(1)
                        .and_then(|v| Largeur::read(v))
                        .ok_or(Refus::Argument("largeur"))?;
                    for colonne in &mut self.colonnes {
                        colonne.widen(valeur, utile);
                    }
                } else if argument == "+conf" || argument == "-conf" {
                    let largeurs = largeurs_configurees(regles);
                    let largeur = self.colonnes[ci].largeur;
                    let essais = largeurs.iter();
                    let voulue = if argument == "+conf" {
                        // The next configured width above, or back to the
                        // first one.
                        essais
                            .copied()
                            .find(|essai| essai.share(utile) > largeur)
                            .unwrap_or(largeurs[0])
                    } else {
                        // The next configured width below, or back to the
                        // last one.
                        essais
                            .copied()
                            .rev()
                            .find(|essai| essai.share(utile) < largeur)
                            .unwrap_or(largeurs[largeurs.len() - 1])
                    };
                    self.colonnes[ci].widen(voulue, utile);
                } else if argument.starts_with(['+', '-']) {
                    match Largeur::read(argument).ok_or(Refus::Argument("largeur"))? {
                        Largeur::Part(delta) => self.colonnes[ci].largeur += delta as f32,
                        Largeur::Pixels(delta) => {
                            let avant = utile * f64::from(self.colonnes[ci].largeur);
                            let voulue = Largeur::Pixels((avant + delta).round());
                            self.colonnes[ci].widen(voulue, utile);
                        }
                    }
                } else {
                    // Without a sign, the width becomes this one.
                    let valeur = Largeur::read(argument).ok_or(Refus::Argument("largeur"))?;
                    self.colonnes[ci].widen(valeur, utile);
                }
                self.borner_largeur(ci);
                self.center_or_fit(ci, zone);
            }
            "fit" => match argument {
                "active" => {
                    let (ci, _) = place()?;
                    self.colonnes[ci].largeur = 1.0;
                    let avant = self.somme_avant(ci, zone);
                    self.regler_offset(avant - self.peeks(ci, zone).0);
                }
                "all" => {
                    let part = 1.0 / self.colonnes.len() as f32;
                    for colonne in &mut self.colonnes {
                        colonne.largeur = part;
                    }
                    self.regler_offset(0.0);
                }
                "expand" => {
                    let (ci, _) = place()?;
                    let mut occupee = 0.0;
                    for (j, colonne) in self.colonnes.iter().enumerate() {
                        if j != ci && self.visible(j, zone, false) {
                            occupee += f64::from(colonne.largeur);
                        }
                    }
                    let reste = (1.0 - occupee).clamp(0.0, 1.0) as f32;
                    if reste != self.colonnes[ci].largeur {
                        self.colonnes[ci].largeur = reste;
                        self.regler_offset(0.0);
                        self.center_or_fit(ci, zone);
                    }
                }
                "toend" | "tobeg" => {
                    let (ci, _) = place()?;
                    let (premier, dernier) = if argument == "toend" {
                        (ci, self.colonnes.len())
                    } else {
                        (0, ci + 1)
                    };
                    let part = 1.0 / (dernier - premier) as f32;
                    for colonne in &mut self.colonnes[premier..dernier] {
                        colonne.largeur = part;
                    }
                    self.regler_offset(self.somme_avant(premier, zone));
                }
                "visible" => {
                    let (ci, _) = place()?;
                    let _ = ci;
                    // The visible columns, from the first one that is.
                    let mut premier = None;
                    let mut vues = Vec::new();
                    for j in 0..self.colonnes.len() {
                        let visible = self.visible(j, zone, false);
                        if premier.is_none() {
                            if visible {
                                premier = Some(j);
                            } else {
                                continue;
                            }
                        }
                        if !visible {
                            break;
                        }
                        vues.push(j);
                    }
                    if let Some(premier) = premier
                        && !vues.is_empty()
                    {
                        let part = 1.0 / vues.len() as f32;
                        for &j in &vues {
                            self.colonnes[j].largeur = part;
                        }
                        self.regler_offset(self.somme_avant(premier, zone));
                    }
                }
                _ => return Err(Refus::Argument("fit")),
            },
            "focus" => {
                let (ci, ri) = place()?;
                let verticale = matches!(self.regles.sens, SensBande::Bas | SensBande::Haut);
                let caractere = argument.as_bytes().first().copied().unwrap_or(b' ');
                let (avant_dans, apres_dans, avant_bande, apres_bande) = if verticale {
                    (
                        caractere == b'l',
                        caractere == b'r',
                        caractere == b'u' || caractere == b't',
                        caractere == b'b' || caractere == b'd',
                    )
                } else {
                    (
                        caractere == b'u' || caractere == b't',
                        caractere == b'b' || caractere == b'd',
                        caractere == b'l',
                        caractere == b'r',
                    )
                };
                let nombre = self.colonnes[ci].fenetres.len();
                if avant_dans {
                    // Around the rows of the column: Hyprland falls back to
                    // the ends (`general:no_focus_fallback` is false).
                    let vers = ri
                        .checked_sub(1)
                        .unwrap_or_else(|| nombre.saturating_sub(1));
                    a_activer = self.colonnes[ci].fenetres.get(vers).copied();
                } else if apres_dans {
                    let vers = if ri + 1 < nombre { ri + 1 } else { 0 };
                    a_activer = self.colonnes[ci].fenetres.get(vers).copied();
                } else if avant_bande || apres_bande {
                    let cible = if avant_bande {
                        ci.checked_sub(1)
                    } else {
                        (ci + 1 < self.colonnes.len()).then_some(ci + 1)
                    };
                    let cible = cible.unwrap_or(if avant_bande {
                        if self.regles.boucle_focus {
                            self.colonnes.len() - 1
                        } else {
                            0
                        }
                    } else if self.regles.boucle_focus {
                        0
                    } else {
                        self.colonnes.len() - 1
                    });
                    let vers = self.meilleure_voisine(ci, ri, cible);
                    if let Some(vers) = vers {
                        a_activer = Some(vers);
                        self.center_or_fit(cible, zone);
                    }
                }
            }
            "promote" => {
                let (ci, ri) = place()?;
                self.expulser(ci, ri, Some(ci), zone, regles);
            }
            "expel" => {
                let (ci, _) = place()?;
                if self.colonnes[ci].fenetres.len() < 2 {
                    return Err(Refus::Etat("une seule tuile dans la colonne"));
                }
                let ri = self.colonnes[ci].fenetres.len() - 1;
                // The next column receives it between the two, or the tape
                // grows by one column at the end.
                let rang = (ci + 1 < self.colonnes.len()).then_some(ci);
                self.expulser(ci, ri, rang, zone, regles);
            }
            "consume" => {
                let (ci, _) = place()?;
                let Some(suivante) = (ci + 1 < self.colonnes.len()).then_some(ci + 1) else {
                    return Err(Refus::Etat("aucune colonne après"));
                };
                let fenetre = self.colonnes[suivante].fenetres[0];
                self.retirer(suivante, 0);
                let ici = ci.min(self.colonnes.len().saturating_sub(1));
                let bout = self.colonnes[ici].fenetres.len() - 1;
                self.ajouter_dans(ici, fenetre, bout);
                self.center_or_fit(ici, zone);
            }
            "consume_or_expel" => {
                let (ci, ri) = place()?;
                if argument != "prev" && argument != "next" {
                    return Err(Refus::Argument("direction"));
                }
                let avant = argument == "prev";
                if self.colonnes[ci].fenetres.len() > 1 {
                    let rang = if avant { ci.checked_sub(1) } else { Some(ci) };
                    self.expulser(ci, ri, rang, zone, regles);
                } else {
                    let cible = if avant {
                        ci.checked_sub(1)
                    } else {
                        (ci + 1 < self.colonnes.len()).then_some(ci + 1)
                    };
                    let Some(cible) = cible else {
                        return Err(Refus::Etat("aucune colonne à côté"));
                    };
                    self.retirer(ci, ri);
                    // The column emptied and left the tape: the one after it
                    // took its place.
                    let cible = if cible > ci { cible - 1 } else { cible };
                    let bout = self.colonnes[cible].fenetres.len() - 1;
                    self.ajouter_dans(cible, active.unwrap(), bout);
                    self.center_or_fit(cible, zone);
                }
            }
            "swapcol" => {
                let (ci, _) = place()?;
                if self.colonnes.len() < 2 {
                    return Err(Refus::Etat("pas assez de colonnes"));
                }
                let cible = match argument {
                    "l" if ci == 0 => {
                        if self.regles.boucle_echange {
                            self.colonnes.len() - 1
                        } else {
                            ci
                        }
                    }
                    "l" => ci - 1,
                    "r" if ci + 1 == self.colonnes.len() => {
                        if self.regles.boucle_echange {
                            0
                        } else {
                            ci
                        }
                    }
                    "r" => ci + 1,
                    _ => return Err(Refus::Argument("direction")),
                };
                self.colonnes.swap(ci, cible);
                self.center_or_fit(cible, zone);
            }
            "center" => {
                let (ci, _) = place()?;
                self.center_col(ci, zone);
            }
            "fit_into_view" => {
                let (ci, _) = place()?;
                self.center_or_fit(ci, zone);
            }
            "inhibit_scroll" => match argument {
                "" => {
                    // Toggled: the tape stops, or starts again.
                    self.bloquee = if self.bloquee.is_none() {
                        Some(self.offset)
                    } else {
                        None
                    };
                }
                "0" | "false" => self.bloquee = None,
                _ => self.bloquee = Some(self.offset),
            },
            _ => return Err(Refus::Inconnu(mot.to_owned())),
        }
        // The window that a message of the layout gives the keyboard to
        // becomes the one the focus between columns comes back to.
        if let Some(fenetre) = a_activer
            && let Some(cible) = self.colonne_de(fenetre)
        {
            self.colonnes[cible].vue = Some(fenetre);
        }
        self.redistribute(zone, regles);
        Ok(a_activer)
    }

    /// Takes this window out of its column and gives it a column of its own
    /// at this place of the tape: Hyprland's `expelTarget`, which plants the
    /// column before taking the window out, since the emptied column leaves.
    fn expulser(
        &mut self,
        ci: usize,
        ri: usize,
        apres: Option<usize>,
        zone: &Zone,
        regles: &ReglesDefilant,
    ) {
        let fenetre = self.colonnes[ci].fenetres[ri];
        let plante = apres.map(|apres| apres + 1);
        let partie = self.retirer(ci, ri);
        let rang = match plante {
            // The column that emptied left the tape: the new one takes its
            // place.
            Some(rang) if partie && rang > ci => rang - 1,
            Some(rang) => rang,
            None => self.colonnes.len(),
        };
        self.planter_colonne(rang, fenetre, zone, regles);
        let ici = self.colonne_de(fenetre).unwrap_or(0);
        self.center_or_fit(ici, zone);
    }

    /// The window of the column `cible` which stands at the same height as
    /// the row `ri` of the column `ici`: the last one focused there if it
    /// still overlaps, else the one that overlaps, else the first one. What
    /// Hyprland's `findBestNeighbor` does.
    fn meilleure_voisine(&self, ici: usize, ri: usize, cible: usize) -> Option<Fenetre> {
        let sienne = self.colonnes[ici].tuiles.get(ri)?.1;
        let etendue = |tuile: &Rect| {
            if self.regles.sens.horizontal() {
                (tuile.y, tuile.bottom())
            } else {
                (tuile.x, tuile.right())
            }
        };
        let (haut_sienne, bas_sienne) = etendue(&sienne);
        let chevauchantes: Vec<(Fenetre, Rect)> = self.colonnes[cible]
            .tuiles
            .iter()
            .filter(|(_, tuile)| {
                let (haut, bas) = etendue(tuile);
                haut < bas_sienne && bas > haut_sienne
            })
            .cloned()
            .collect();
        if chevauchantes.is_empty() {
            return self.colonnes[cible].fenetres.first().copied();
        }
        if let Some(vue) = self.colonnes[cible].vue
            && chevauchantes.iter().any(|(fenetre, _)| *fenetre == vue)
        {
            return Some(vue);
        }
        chevauchantes
            .iter()
            .min_by_key(|(_, tuile)| f64::to_bits(etendue(tuile).0))
            .map(|(fenetre, _)| *fenetre)
    }

    /// Puts the width of a column back between the allowed shares.
    fn borner_largeur(&mut self, ci: usize) {
        let colonne = &mut self.colonnes[ci];
        colonne.largeur = colonne.largeur.clamp(LARGEUR_MIN, LARGEUR_MAX);
    }
}

impl Disposition for Defilant {
    fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tiles()
    }

    fn open(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, souris: Point, cadre: Cadre) {
        let Cadre { zone, regles } = cadre;
        let apparence = (regles.entre, regles.bordure);
        self.open(fenetre, sur, souris, zone, &regles.defilant, apparence);
    }

    fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        vers: Option<Point>,
        cadre: Cadre,
    ) {
        let Cadre { zone, regles } = cadre;
        let apparence = (regles.entre, regles.bordure);
        let regles = (&regles.defilant, apparence);
        self.receive(fenetre, sur, souris, vers, zone, regles);
    }

    fn adopt(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, _boite: Rect, cadre: Cadre) {
        // The tape keeps the order they come in.
        self.poser(fenetre, sur, cadre.zone, &cadre.regles.defilant);
    }

    fn close(&mut self, fenetre: Fenetre, cadre: Cadre) {
        self.close(fenetre, cadre.zone, &cadre.regles.defilant);
    }

    fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        self.replace(ancienne, nouvelle);
    }

    fn redistribute(&mut self, cadre: Cadre) {
        self.redistribute(cadre.zone, &cadre.regles.defilant);
    }

    fn constrain(&mut self, minimums: &Arc<Minimums>) {
        self.minimums = Arc::clone(minimums);
    }

    fn swap(&mut self, a: Fenetre, b: Fenetre) {
        self.swap(a, b);
    }

    fn move_window(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        voisine: Option<Fenetre>,
        cadre: Cadre,
    ) {
        self.move_window(fenetre, sens, voisine, cadre.zone, &cadre.regles.defilant);
    }

    fn resize(&mut self, fenetre: Fenetre, delta: (f64, f64), coin: Option<Coin>, cadre: Cadre) {
        self.resize(fenetre, delta, coin, cadre.zone, &cadre.regles.defilant);
    }

    fn focus(&mut self, fenetre: Option<Fenetre>, raison: RaisonFocus, zone: &Zone) {
        self.focus(fenetre, raison, zone);
    }

    /// The gap stays on both sides of the primary axis, whatever the
    /// position of the column.
    fn content(&self, fenetre: Fenetre, tuile: &Rect, cadre: Cadre) -> Rect {
        self.content(cadre.regles.entre, cadre.regles.bordure, fenetre, tuile)
    }

    fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus> {
        self.handle_message(active, mot, arguments, cadre.zone, &cadre.regles.defilant)
    }
}
