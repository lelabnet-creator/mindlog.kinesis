//! What Kinesis draws over the plane to say what is about to happen: where
//! the next window will open, after `preselect` (DISP-7).

use kinesis_core::Rect;
use smithay::backend::renderer::gles::Uniform;
use smithay::utils::{Physical, Point, Rectangle, Size};

use crate::decor::{Habillage, Quad, rayon_contenu};
use crate::etat::Kinesis;
use crate::reglages;

/// How much of the plane the fill hides.
const VOILE: f32 = 0.16;
const CONTOUR: f32 = 0.9;
const EPAISSEUR: f64 = 2.0;

/// A box of the plane, filled lightly and outlined.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Trace {
    quoi: &'static str,
    boite: Rect,
    couleur: reglages::Couleur,
}

impl Kinesis {
    /// The traces to draw now. None most of the time, and then it costs
    /// nothing.
    pub(crate) fn traces(&self) -> Vec<Trace> {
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
                boite,
                couleur: self.configuration.reglages.decor.reperes.couleur,
            })
            .into_iter()
            .collect()
    }
}

impl Trace {
    /// Its pieces on the view, from the closest to the farthest.
    pub fn pieces(
        &self,
        habillage: &Habillage,
        decor: &reglages::Decor,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> [Quad; 2] {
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
            (0, self.quoi, 0),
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
            (0, self.quoi, 1),
            habillage.bande.clone(),
            boite,
            vec![boite],
            VOILE,
            vec![
                Uniform::new("taille", [l, h]),
                Uniform::new("rayon", rayon as f32),
                Uniform::new("puissance", 2.0f32),
                Uniform::new("coins_bas", 1.0f32),
                Uniform::new("couleur", self.couleur.0),
            ],
        );
        [contour, fond]
    }
}
