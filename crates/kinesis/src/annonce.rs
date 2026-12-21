//! Un bandeau en haut de la vue, pour ce que l'utilisateur doit savoir : une
//! faute dans sa configuration, ou ce qu'un programme lui dit par `hyprctl`.

use std::time::Duration;

use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster, get_raster_width};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Point, Transform};

use crate::etat::Kinesis;

const FOND: [u8; 3] = [0x1d, 0x12, 0x14];
const LISERE: [u8; 3] = [0xe5, 0x48, 0x4d];
const TITRE: [u8; 3] = [0xff, 0xb4, 0xb6];
const TEXTE: [u8; 3] = [0xec, 0xed, 0xee];
/// Au-delà, le texte devient pénible à suivre.
const COLONNES: usize = 100;

/// Celles du titre et du liseré.
type Teintes = [[u8; 3]; 2];

/// Une image et sa place sur la vue.
pub type Dessin = (MemoryRenderBuffer, Point<i32, Physical>);

pub struct Annonce {
    /// Une ligne au-dessus, dans la même couleur que le liseré.
    titre: Option<&'static str>,
    texte: String,
    teintes: Teintes,
    /// L'image et sa place, pour cette largeur de vue et cette échelle.
    dessin: Option<(i32, f64, Dessin)>,
}

impl Kinesis {
    /// Montre une faute, ou retire celle qu'on montrait.
    pub fn annoncer(&mut self, texte: Option<String>) {
        self.annonce = texte.map(|texte| Annonce {
            titre: Some("Configuration ignorée : les derniers réglages valides restent."),
            texte,
            teintes: [TITRE, LISERE],
            dessin: None,
        });
        self.redessiner();
    }

    /// Montre ce qu'un programme veut dire, pour un temps ou jusqu'au
    /// prochain. Une faute de configuration passe devant.
    pub fn aviser(&mut self, texte: String, teinte: [u8; 3], duree: Option<Duration>) {
        self.taire_l_avis();
        self.avis = Some(Annonce {
            titre: None,
            texte,
            teintes: [teinte; 2],
            dessin: None,
        });
        if let Some(duree) = duree {
            let source = Timer::from_duration(duree);
            let jeton = self.boucle.insert_source(source, |_, (), kinesis| {
                kinesis.fin_de_l_avis = None;
                kinesis.taire_l_avis();
                TimeoutAction::Drop
            });
            self.fin_de_l_avis = jeton.ok();
        }
        self.redessiner();
    }

    pub fn taire_l_avis(&mut self) {
        if let Some(jeton) = self.fin_de_l_avis.take() {
            self.boucle.remove(jeton);
        }
        if self.avis.take().is_some() {
            self.redessiner();
        }
    }
}

impl Annonce {
    pub fn texte(&self) -> &str {
        &self.texte
    }

    pub fn dessin(&self) -> Option<&Dessin> {
        self.dessin.as_ref().map(|(_, _, dessin)| dessin)
    }

    /// Prépare l'image pour cette vue, si elle ne l'est pas déjà.
    pub fn dessiner(&mut self, vue: i32, echelle: f64) {
        if matches!(&self.dessin, Some((v, e, _)) if (*v, *e) == (vue, echelle)) {
            return;
        }
        let corps = [
            (RasterHeight::Size16, 1.1),
            (RasterHeight::Size20, 1.35),
            (RasterHeight::Size24, 1.75),
            (RasterHeight::Size32, f64::INFINITY),
        ]
        .into_iter()
        .find(|(_, limite)| echelle < *limite)
        .map_or(RasterHeight::Size16, |(corps, _)| corps);
        let hauteur = corps.val();
        let chasse = get_raster_width(FontWeight::Regular, corps);
        let marge = hauteur;
        let vue_utile = usize::try_from(vue).unwrap_or(0);
        let place = vue_utile.saturating_sub(4 * marge) / chasse;
        let colonnes = place.clamp(1, COLONNES);

        let mut lignes = Vec::new();
        let titre = self.titre.map(|titre| (true, titre));
        for (titre, texte) in titre.into_iter().chain([(false, self.texte.as_str())]) {
            lignes.extend(
                plier(texte, colonnes)
                    .into_iter()
                    .map(|ligne| (titre, ligne)),
            );
        }
        let longueur = lignes.iter().map(|(_, ligne)| ligne.chars().count()).max();
        let interligne = hauteur * 5 / 4;
        let mut toile = Toile::new(
            longueur.unwrap_or(0) * chasse + 2 * marge,
            lignes.len() * interligne + marge,
            hauteur / 8,
            self.teintes[1],
        );
        for (rang, (titre, ligne)) in lignes.iter().enumerate() {
            let y = marge / 2 + rang * interligne + (interligne - hauteur) / 2;
            let teinte = if *titre { self.teintes[0] } else { TEXTE };
            for (colonne, lettre) in ligne.chars().enumerate() {
                toile.lettre(marge + colonne * chasse, y, lettre, corps, teinte);
            }
        }
        let taille = (toile.largeur as i32, toile.hauteur as i32);
        let image = MemoryRenderBuffer::from_slice(
            &toile.pixels,
            Fourcc::Abgr8888,
            taille,
            1,
            Transform::Normal,
            None,
        );
        let coin = ((vue - taille.0).max(0) / 2, marge as i32).into();
        self.dessin = Some((vue, echelle, (image, coin)));
    }
}

struct Toile {
    largeur: usize,
    hauteur: usize,
    pixels: Vec<u8>,
}

impl Toile {
    fn new(largeur: usize, hauteur: usize, lisere: usize, teinte: [u8; 3]) -> Self {
        let mut pixels = Vec::with_capacity(largeur * hauteur * 4);
        for y in 0..hauteur {
            for x in 0..largeur {
                let bord =
                    x < lisere || y < lisere || x + lisere >= largeur || y + lisere >= hauteur;
                let [r, g, b] = if bord { teinte } else { FOND };
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Self {
            largeur,
            hauteur,
            pixels,
        }
    }

    fn lettre(&mut self, x: usize, y: usize, lettre: char, corps: RasterHeight, teinte: [u8; 3]) {
        let graisse = FontWeight::Regular;
        let Some(dessin) =
            get_raster(lettre, graisse, corps).or_else(|| get_raster('?', graisse, corps))
        else {
            return;
        };
        for (dy, ligne) in dessin.rows().enumerate() {
            for (dx, force) in ligne.iter().enumerate() {
                let debut = ((y + dy) * self.largeur + x + dx) * 4;
                let Some(pixel) = self.pixels.get_mut(debut..debut + 3) else {
                    continue;
                };
                for (composante, voulue) in pixel.iter_mut().zip(teinte) {
                    let force = u16::from(*force);
                    let melange =
                        u16::from(*composante) * (255 - force) + u16::from(voulue) * force;
                    *composante = (melange / 255) as u8;
                }
            }
        }
    }
}

/// Coupe un texte en lignes, aux espaces quand il y en a.
fn plier(texte: &str, colonnes: usize) -> Vec<String> {
    let mut lignes = Vec::new();
    for paragraphe in texte.lines() {
        let mut ligne: Vec<char> = Vec::new();
        for lettre in paragraphe.chars() {
            ligne.push(if lettre == '\t' { ' ' } else { lettre });
            if ligne.len() > colonnes {
                let coupe = ligne
                    .iter()
                    .rposition(|l| *l == ' ')
                    .filter(|rang| *rang > 0);
                let suite = match coupe {
                    Some(rang) => ligne.split_off(rang + 1),
                    None => ligne.split_off(colonnes),
                };
                lignes.push(ligne.iter().collect::<String>().trim_end().to_owned());
                ligne = suite;
            }
        }
        lignes.push(ligne.into_iter().collect());
    }
    lignes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_texte_se_plie_sans_rien_perdre() {
        assert_eq!(plier("un deux trois", 7), ["un deux", "trois"]);
        assert_eq!(plier("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(plier("a\nbc", 10), ["a", "bc"]);
        assert_eq!(plier("été à l'ouest", 5), ["été à", "l'oue", "st"]);
    }
}
