//! A banner at the top of the view, for what the user must know: a fault in
//! their configuration, or what a program tells them through `hyprctl`.

use std::time::Duration;

use noto_sans_mono_bitmap::RasterHeight;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Physical, Point, Transform};

use crate::etat::Kinesis;
use crate::lettres;

const FOND: [u8; 3] = [0x1d, 0x12, 0x14];
const LISERE: [u8; 3] = [0xe5, 0x48, 0x4d];
const TITRE: [u8; 3] = [0xff, 0xb4, 0xb6];
const TEXTE: [u8; 3] = [0xec, 0xed, 0xee];
const REPOS: [u8; 3] = [0x6b, 0x72, 0x7a];
/// Beyond it, the text becomes a pain to follow.
const COLONNES: usize = 100;

/// Those of the title and of the border line.
type Teintes = [[u8; 3]; 2];

/// An image and its place on the view.
pub type Dessin = (MemoryRenderBuffer, Point<i32, Physical>);

pub struct Annonce {
    /// A line above, in the same color as the border line.
    titre: Option<&'static str>,
    texte: String,
    teintes: Teintes,
    /// The image and its place, for this width of view and this scale.
    dessin: Option<(i32, f64, Dessin)>,
}

impl Kinesis {
    /// Shows a fault, or removes the one being shown.
    pub fn announce_fault(&mut self, texte: Option<String>) {
        self.show_fault(
            "Kinesis : configuration ignorée, les derniers réglages valides restent.",
            texte,
        );
    }

    /// Shows the fault of a function of the configuration, played after
    /// loading: the configuration itself stays in place.
    pub fn announce_failed_function(&mut self, texte: Option<String>) {
        self.show_fault(
            "Kinesis : une fonction de la configuration a échoué, les réglages restent en place.",
            texte,
        );
    }

    fn show_fault(&mut self, titre: &'static str, texte: Option<String>) {
        self.annonce = texte.map(|texte| Annonce {
            titre: Some(titre),
            texte,
            teintes: [TITRE, LISERE],
            dessin: None,
        });
        self.redraw();
    }

    /// Shows what a program wants to say, for a while or until the next one. A
    /// configuration fault takes precedence.
    pub fn show_notice(&mut self, texte: String, teinte: [u8; 3], duree: Option<Duration>) {
        self.clear_notice();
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
                kinesis.clear_notice();
                TimeoutAction::Drop
            });
            self.fin_de_l_avis = jeton.ok();
        }
        self.redraw();
    }

    pub fn clear_notice(&mut self) {
        if let Some(jeton) = self.fin_de_l_avis.take() {
            self.boucle.remove(jeton);
        }
        if self.avis.take().is_some() {
            self.redraw();
        }
    }
}

impl Annonce {
    /// A label to lay on something, in the colors of what is at rest.
    pub fn label(texte: String) -> Self {
        Self {
            titre: None,
            texte,
            teintes: [REPOS; 2],
            dessin: None,
        }
    }

    pub fn message(&self) -> &str {
        &self.texte
    }

    pub fn drawing(&self) -> Option<&Dessin> {
        self.dessin.as_ref().map(|(_, _, dessin)| dessin)
    }

    /// Prepares the image for this view, if it is not ready yet.
    pub fn render(&mut self, vue: i32, echelle: f64) {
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
        let chasse = lettres::width(corps);
        let marge = hauteur;
        let vue_utile = usize::try_from(vue).unwrap_or(0);
        let place = vue_utile.saturating_sub(4 * marge) / chasse;
        let colonnes = place.clamp(1, COLONNES);

        let mut lignes = Vec::new();
        let titre = self.titre.map(|titre| (true, titre));
        for (titre, texte) in titre.into_iter().chain([(false, self.texte.as_str())]) {
            lignes.extend(
                wrap(texte, colonnes)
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
                toile.draw_glyph(marge + colonne * chasse, y, lettre, corps, teinte);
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

    fn draw_glyph(
        &mut self,
        x: usize,
        y: usize,
        lettre: char,
        corps: RasterHeight,
        teinte: [u8; 3],
    ) {
        for (dy, ligne) in lettres::rows(lettre, corps).enumerate() {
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

/// Cuts a text into lines, at spaces when there are any.
fn wrap(texte: &str, colonnes: usize) -> Vec<String> {
    let mut lignes = Vec::new();
    for paragraphe in texte.lines() {
        let mut ligne: Vec<char> = Vec::new();
        for lettre in lettres::drawable(paragraphe) {
            ligne.push(lettre);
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
        assert_eq!(wrap("un deux trois", 7), ["un deux", "trois"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\nbc", 10), ["a", "bc"]);
        assert_eq!(wrap("été à l'ouest", 5), ["été à", "l'oue", "st"]);
    }
}
