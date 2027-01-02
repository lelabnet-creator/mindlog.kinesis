//! What Kinesis draws over the plane to say what it is about: where the next
//! window will open, after `preselect` (DISP-7), which window `monocle` shows
//! (DISP-8), what a dragged window lines up with (DISP-9), and the frame of an
//! island (DISP-10).

use kinesis_core::{Guide, Marges, Rect};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::gles::Uniform;
use smithay::utils::{Physical, Point, Rectangle, Size};

use crate::carte::Carte;
use crate::decor::{Habillage, Quad, rayon_contenu, text_step, texte_bande};
use crate::etat::Kinesis;
use crate::monocle::Pastille;
use crate::moteur::Moteur;
use crate::recul::VueReculee;
use crate::rendu::Element;
use crate::{memoire, reglages};

/// How much of the plane the fill hides.
const VOILE: f32 = 0.16;
const CONTOUR: f32 = 0.9;
/// The same, for an island.
const VOILE_ILOT: f32 = 0.10;
const EPAISSEUR: f64 = 2.0;

/// The label of `monocle`, in logical pixels.
const CORPS: u32 = 14;
const HAUTEUR: f64 = 34.0;
const MARGE: f64 = 16.0;
const DU_BORD: f64 = 28.0;
const ENCRE: [f32; 3] = [0.93, 0.95, 0.96];
const PLAQUE: [f32; 3] = [0.06, 0.08, 0.09];
const PRESENCE: f32 = 0.88;
const ILOT: &str = "ilot";
/// The name of an island: how high, and how far over its frame.
const TITRE: f64 = 26.0;
const AU_DESSUS: f64 = 6.0;

/// What is drawn over the windows now.
#[derive(Debug, Default)]
pub(crate) struct Traces {
    pub boites: Vec<Trace>,
    /// The frames of the islands: under the windows, they cross none.
    pub ilots: Vec<Trace>,
    pub guides: Vec<Ligne>,
    pub pastilles: Vec<Pastille>,
    /// The map of the plane (DISP-11).
    pub carte: Option<Carte>,
}

/// A box of the plane, outlined, and filled lightly.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Trace {
    quoi: &'static str,
    rang: usize,
    boite: Rect,
    couleur: reglages::Couleur,
}

impl Kinesis {
    /// What to draw over the windows of this output now. Nothing most of the time, and then
    /// it costs nothing.
    pub(crate) fn traces(&self, rang: usize, recul: Option<&VueReculee>) -> Traces {
        let (ilots, mut pastilles) = self.island_frames(rang, recul);
        pastilles.extend(self.label());
        Traces {
            boites: self.next_places(),
            ilots,
            guides: self.alignments(),
            pastilles,
            carte: self.map_of(rang),
        }
    }

    /// What the window in hand lines up with, on the free plan.
    fn alignments(&self) -> Vec<Ligne> {
        let reglages = &self.configuration.reglages;
        let entier = self.island_in_hand().is_some();
        let en_main = entier || self.carried().is_some();
        if !reglages.libre.guides || !en_main || self.magnet_silenced() {
            return Vec::new();
        }
        let couleur = reglages.decor.reperes.couleur;
        let guides = self
            .monde
            .guides(&self.seen_of_screen(), entier)
            .into_iter();
        guides.map(|guide| Ligne { guide, couleur }).collect()
    }

    fn next_places(&self) -> Vec<Trace> {
        if !self.monde.direction_chosen() {
            return Vec::new();
        }
        let regles = self.upcoming_rules(self.monde.active_screen(), false);
        if !regles.dwindle.apercu {
            return Vec::new();
        }
        let prochaine = self.monde.preview_next(&regles, self.mouse_on_screen());
        prochaine
            .map(|boite| Trace {
                quoi: "prochaine",
                rang: 0,
                boite,
                couleur: self.configuration.reglages.decor.reperes.couleur,
            })
            .into_iter()
            .collect()
    }
}

impl Trace {
    /// The frame of an island, of its rank among the others.
    pub fn outline(rang: usize, boite: Rect, couleur: reglages::Couleur) -> Self {
        Self {
            quoi: ILOT,
            rang,
            boite,
            couleur,
        }
    }

    /// Its pieces on the view, from the closest to the farthest.
    pub fn pieces(
        &self,
        habillage: &Habillage,
        decor: &reglages::Decor,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> Vec<Quad> {
        let pixels = |valeur: f64| (valeur * echelle).round() as i32;
        let coin = Point::from((pixels(self.boite.x), pixels(self.boite.y))) - vue;
        let bout = Point::from((pixels(self.boite.right()), pixels(self.boite.bottom()))) - vue;
        let boite = Rectangle::from_extremities(coin, bout);
        let (l, h) = (boite.size.w as f32, boite.size.h as f32);
        let rayon = rayon_contenu(decor, echelle);
        let epaisseur = pixels(EPAISSEUR).max(1);

        let autour = Rectangle::new(
            boite.loc - Point::from((epaisseur, epaisseur)),
            boite.size + Size::from((2 * epaisseur, 2 * epaisseur)),
        );
        let dedans = Rectangle::new(
            boite.loc + Point::from((rayon, rayon)),
            Size::from((
                (boite.size.w - 2 * rayon).max(0),
                (boite.size.h - 2 * rayon).max(0),
            )),
        );
        let contour = Quad::new(
            (0, self.quoi, 2 * self.rang),
            habillage.repere.clone(),
            autour,
            autour.subtract_rect(dedans),
            CONTOUR,
            vec![
                Uniform::new("taille", [autour.size.w as f32, autour.size.h as f32]),
                Uniform::new("demi", [l / 2.0, h / 2.0]),
                Uniform::new("rayon", rayon as f32),
                Uniform::new("ecart", epaisseur as f32 / 2.0),
                Uniform::new("epaisseur", epaisseur as f32),
                Uniform::new("longueur", 0.0f32),
                Uniform::new("portee", epaisseur as f32),
                Uniform::new("couleur", self.couleur.0),
            ],
        );
        let fond = Quad::new(
            (0, self.quoi, 2 * self.rang + 1),
            habillage.bande.clone(),
            boite,
            vec![boite],
            if self.quoi == ILOT { VOILE_ILOT } else { VOILE },
            vec![
                Uniform::new("taille", [l, h]),
                Uniform::new("rayon", rayon as f32),
                Uniform::new("puissance", 2.0f32),
                Uniform::new("coins_bas", 1.0f32),
                Uniform::new("couleur", self.couleur.0),
            ],
        );
        vec![contour, fond]
    }
}

/// A line of the plane.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ligne {
    guide: Guide,
    couleur: reglages::Couleur,
}

impl Ligne {
    /// The line on the view, of its rank among the others.
    pub fn piece(
        &self,
        rang: usize,
        habillage: &Habillage,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> Quad {
        let pixels = |valeur: f64| (valeur * echelle).round() as i32;
        let large = (echelle.round() as i32).max(1);
        let Guide {
            vertical,
            place,
            debut,
            fin,
        } = self.guide;
        let (place, debut) = (pixels(place) - large / 2, pixels(debut));
        let long = (pixels(fin) - debut).max(1);
        let boite = if vertical {
            Rectangle::new((place, debut).into(), (large, long).into())
        } else {
            Rectangle::new((debut, place).into(), (long, large).into())
        };
        let boite = Rectangle::new(boite.loc - vue, boite.size);
        plate(
            (0, "guide", rang),
            habillage,
            boite,
            0.0,
            CONTOUR,
            self.couleur.0,
        )
    }
}

/// A plain plate of this color, its corners this round.
fn plate(
    a_qui: memoire::Proprietaire,
    habillage: &Habillage,
    boite: Rectangle<i32, Physical>,
    rayon: f32,
    opacite: f32,
    couleur: [f32; 3],
) -> Quad {
    Quad::new(
        a_qui,
        habillage.bande.clone(),
        boite,
        vec![boite],
        opacite,
        vec![
            Uniform::new("taille", [boite.size.w as f32, boite.size.h as f32]),
            Uniform::new("rayon", rayon),
            Uniform::new("puissance", 2.0f32),
            Uniform::new("coins_bas", 1.0f32),
            Uniform::new("couleur", couleur),
        ],
    )
}

impl Pastille {
    /// The name of an island, over the corner of its frame.
    pub fn above(
        rang: usize,
        cadre: Rect,
        texte: String,
        couleur: [f32; 3],
        barres: Marges,
    ) -> Self {
        Self {
            barres,
            texte,
            couleur: Some(couleur),
            libre: cadre,
            sur: Some(rang),
            alpha: 1.0,
        }
    }

    /// How high it is, and how wide its text, in pixels of the view.
    fn sizes(&self, echelle: f64, textes: f64) -> (i32, i32) {
        let pixels = |valeur: f64| (valeur * textes).round() as i32;
        let haute = if self.sur.is_some() { TITRE } else { HAUTEUR };
        let libre = (self.libre.l * echelle).round() as i32;
        let place = (libre - 4 * pixels(MARGE)).max(pixels(160.0));
        let lettres = self.texte.chars().count() as i32;
        let largeur = (lettres * text_step(CORPS, textes).0).min(place);
        (pixels(haute), largeur)
    }

    /// Its plate on the view. The plane is drawn at `echelle`, the texts at
    /// `textes`: from afar, a name stays one can read.
    pub fn plate(
        &self,
        vue: Point<i32, Physical>,
        echelle: f64,
        textes: f64,
    ) -> Rectangle<i32, Physical> {
        let sur_plan = |valeur: f64| (valeur * echelle).round() as i32;
        let pixels = |valeur: f64| (valeur * textes).round() as i32;
        let marge = pixels(MARGE);
        let (hauteur, largeur) = self.sizes(echelle, textes);
        let coin = if self.sur.is_some() {
            // Over the frame, and still in reach when the frame goes higher.
            let bord = pixels(AU_DESSUS);
            let coin = Point::from((sur_plan(self.libre.x), sur_plan(self.libre.y)));
            let coin = coin - vue - Point::from((0, hauteur + bord));
            Point::from((
                coin.x.max(pixels(self.barres.gauche) + bord),
                coin.y.max(pixels(self.barres.haut) + bord),
            ))
        } else {
            let milieu = Point::from((
                sur_plan(self.libre.center().x),
                sur_plan(self.libre.bottom()) - pixels(DU_BORD) - hauteur,
            ));
            milieu - vue - Point::from((largeur / 2 + marge, 0))
        };
        Rectangle::new(coin, Size::from((largeur + 2 * marge, hauteur)))
    }

    /// Its text and the plate under it, where it stands.
    pub fn pieces(
        &self,
        moteur: &mut Moteur,
        habillage: &Habillage,
        vue: Point<i32, Physical>,
        echelle: f64,
        textes: f64,
    ) -> Vec<Element> {
        let marge = (MARGE * textes).round() as i32;
        let (hauteur, largeur) = self.sizes(echelle, textes);
        let plaque = self.plate(vue, echelle, textes);
        // On its color, the ink that reads best.
        let encre = match self.couleur {
            Some([r, v, b]) if 0.299 * r + 0.587 * v + 0.114 * b > 0.5 => PLAQUE,
            _ => ENCRE,
        };
        let rang = self.sur.map_or(0, |rang| 2 * rang + 2);
        let mut pieces = Vec::new();
        let nombres = (self.texte.chars().map(u32::from))
            .chain([largeur as u32, hauteur as u32, (textes as f32).to_bits()])
            .chain(encre.map(f32::to_bits))
            .collect();
        let dessin = memoire::drawing((0, "pastille", rang), nombres, || {
            texte_bande(&self.texte, encre, CORPS, largeur, hauteur, textes)
        });
        if let Some((dessin, lieu)) = dessin
            && let Ok(texte) = MemoryRenderBufferRenderElement::from_buffer(
                moteur,
                (plaque.loc + Point::from((marge, 0)) + lieu).to_f64(),
                &dessin,
                Some(self.alpha),
                None,
                None,
                Kind::Unspecified,
            )
        {
            pieces.push(Element::Annonce(texte));
        }
        pieces.push(Element::Ombre(plate(
            (0, "pastille", rang + 1),
            habillage,
            plaque,
            hauteur as f32 / 2.0,
            PRESENCE * self.alpha,
            self.couleur.unwrap_or(PLAQUE),
        )));
        pieces
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays_in_reach_under_the_bar() {
        let barres = Marges {
            haut: 36.0,
            ..Marges::default()
        };
        let plaque = |y: f64, textes: f64| {
            let cadre = Rect::new(100.0, y, 400.0, 900.0);
            let nom = Pastille::above(0, cadre, "veille".into(), [0.0; 3], barres);
            nom.plate(Point::default(), textes, textes)
        };
        // Room over the frame: right there.
        let libre = plaque(200.0, 1.0);
        assert!(libre.loc.y > 100 && libre.loc.y + libre.size.h <= 200);
        // The frame goes over the top: the name stops under the bar, whose
        // height grows with the scale of the output.
        assert!((36..50).contains(&plaque(-300.0, 1.0).loc.y));
        assert!((72..100).contains(&plaque(-300.0, 2.0).loc.y));
    }
}
