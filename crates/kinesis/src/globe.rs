//! The atlas of a globe: the screens of a monitor, rolled on a ball that
//! turns as one goes from one to the other.
//!
//! The screens are first drawn flat, into one image; a shader rolls it. The
//! ball grows out of the plane as the view steps back: between the two, each
//! point is somewhere on its way. The hand goes through the same way.

use std::f64::consts::{FRAC_PI_2, TAU};

use crate::moteur::{Moteur, Passage, Peinte};
use smithay::backend::renderer::Renderer as _;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::Uniform;
use smithay::backend::renderer::utils::DamageSnapshot;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};

use crate::departs::paint;
use crate::etat::Kinesis;
use crate::rendu::Element;

/// How much of the smallest side of the view the ball takes, from its middle.
const RAYON: f64 = 0.44;

/// The angle a screen covers, whatever their number: less would make a
/// marble of it, more would hide its neighbors.
const ANGLES: (f64, f64) = (0.5, 0.95);

/// The largest side of the flat image, in pixels.
const COTE: f64 = 4096.0;

/// The ball, as the view sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Boule {
    /// In logical pixels of the view.
    rayon: f64,
    /// Radians for a pixel of the plane.
    courbe: f64,
    /// 0, the plane; 1, the ball.
    poids: f64,
}

impl Boule {
    /// The angle seen at this distance from the middle, in radiuses. Past the
    /// rim it goes on, so that every place of the view leads somewhere.
    fn angle(&self, r: f64) -> f64 {
        let rond = if r < 1.0 {
            r.asin()
        } else {
            FRAC_PI_2 + r - 1.0
        };
        r + (rond - r) * self.poids
    }

    /// From the middle of the view to the plane.
    pub fn to_plane(self, d: Point<f64, Logical>) -> Point<f64, Logical> {
        let r = d.x.hypot(d.y) / self.rayon;
        if r == 0.0 {
            return Point::default();
        }
        d.upscale(self.angle(r) / (self.courbe * self.rayon * r))
    }

    /// The other way.
    pub fn to_glass(self, d: Point<f64, Logical>) -> Point<f64, Logical> {
        let angle = d.x.hypot(d.y) * self.courbe;
        if angle == 0.0 {
            return Point::default();
        }
        // The angle grows with the distance, which is never larger than it.
        let (mut de, mut a) = (0.0, angle);
        for _ in 0..50 {
            let milieu = (de + a) / 2.0;
            if self.angle(milieu) < angle {
                de = milieu;
            } else {
                a = milieu;
            }
        }
        d.upscale(a * self.rayon * self.courbe / angle)
    }
}

/// What the atlas of a globe draws.
#[derive(Clone, Copy)]
pub struct Globe {
    boule: Boule,
    /// What the flat image covers of the plane.
    pub plat: Rectangle<f64, Logical>,
    /// The pixels of the flat image for one of the plane.
    pub echelle: f64,
    /// The scale of the texts in it, for them to have their size once rolled.
    pub textes: f64,
    /// The middle of the view, on the plane.
    regard: Point<f64, Logical>,
    boucle: [f32; 2],
}

impl Kinesis {
    fn curvature(&self, rang: usize) -> Option<f64> {
        let (_, univers) = self.globe_of(rang)?;
        let plan = self.monde.plan();
        let angle = (TAU / f64::from(univers.columns())).clamp(ANGLES.0, ANGLES.1);
        Some(angle / (plan.largeur + plan.ecart))
    }

    /// The level where the whole ball shows in this output; none, its screens
    /// are not on a globe.
    pub fn globe_level(&self, rang: usize) -> Option<f64> {
        let vue = self.sorties[rang].vue().to_f64();
        Some(self.curvature(rang)? * vue.w.min(vue.h) * RAYON)
    }

    /// The ball this output draws, or the way to it: none when the view does
    /// not go there.
    pub fn ball_of(&self, rang: usize) -> Option<Boule> {
        let (facteur, poids) = (self.plane_factor(rang), self.atlas_weight());
        if facteur >= 1.0 || poids <= 0.0 {
            return None;
        }
        let courbe = self.curvature(rang)?;
        Some(Boule {
            rayon: facteur / courbe,
            courbe,
            poids: poids.min(1.0),
        })
    }

    /// True when the mouse is beside the ball this output draws: what would
    /// be there is on its hidden side.
    pub fn is_off_the_ball(&self, rang: usize) -> bool {
        let Some(boule) = self.ball_of(rang) else {
            return false;
        };
        let milieu = self.sorties[rang].vue().to_f64().downscale(2.0).to_point();
        let d = self.mouse_or_center() - milieu;
        d.x.hypot(d.y) * boule.courbe > FRAC_PI_2
    }

    /// How much of each axis of the hand turns what this output draws: a ball
    /// does not roll the way it has a single screen, there is nothing there.
    pub fn turns_of(&self, rang: usize) -> (f64, f64) {
        let Some((_, univers)) = self.ball_of(rang).and_then(|_| self.globe_of(rang)) else {
            return (1.0, 1.0);
        };
        let tourne = |tour: u32| if tour > 1 { 1.0 } else { 0.0 };
        (tourne(univers.columns()), tourne(univers.rows()))
    }

    /// What the flat image covers: each screen once, around the one that
    /// shows.
    fn flat_box(&self, rang: usize) -> Option<Rectangle<f64, Logical>> {
        let (_, univers) = self.globe_of(rang)?;
        let plan = self.monde.plan();
        let ici = self.monde.cell_of(self.screen_on(rang))?;
        let [colonnes, lignes] =
            [univers.columns(), univers.rows()].map(|n| i32::try_from(n).unwrap_or(1));
        let coin = plan.origin(ici.offset(-(colonnes - 1) / 2, -(lignes - 1) / 2));
        let (l, h) = (plan.largeur + plan.ecart, plan.hauteur + plan.ecart);
        Some(Rectangle::new(
            (coin.x - plan.ecart / 2.0, coin.y - plan.ecart / 2.0).into(),
            (l * f64::from(colonnes), h * f64::from(lignes)).into(),
        ))
    }

    /// The point of the plane where the screens really are, for one seen on
    /// another side of the ball.
    pub fn around(&self, rang: usize, point: Point<f64, Logical>) -> Point<f64, Logical> {
        let Some(plat) = self.ball_of(rang).and_then(|_| self.flat_box(rang)) else {
            return point;
        };
        let lignes = self.globe_of(rang).map_or(1, |(_, u)| u.rows());
        let tour = |p: f64, debut: f64, longueur: f64| debut + (p - debut).rem_euclid(longueur);
        Point::from((
            tour(point.x, plat.loc.x, plat.size.w),
            if lignes > 1 {
                tour(point.y, plat.loc.y, plat.size.h)
            } else {
                point.y
            },
        ))
    }

    /// What this output draws of its globe.
    pub fn globe_view(&self, rang: usize) -> Option<Globe> {
        let boule = self.ball_of(rang)?;
        let (_, univers) = self.globe_of(rang)?;
        let plat = self.flat_box(rang)?;
        let une = &self.sorties[rang];
        let montree = une.echelle() * self.plane_factor(rang);
        // Larger than shown: the middle of the ball stands out.
        let echelle = (montree * 1.5)
            .min(une.echelle())
            .min(COTE / plat.size.w)
            .min(COTE / plat.size.h);
        Some(Globe {
            boule,
            plat,
            echelle,
            textes: une.echelle() * echelle / montree,
            regard: self.view_of(rang) + une.vue().to_f64().downscale(2.0).to_point(),
            boucle: [univers.columns(), univers.rows()]
                .map(|tour| if tour > 1 { 1.0 } else { 0.0 }),
        })
    }
}

impl Globe {
    /// The size of the flat image.
    pub fn size(&self) -> Size<i32, Physical> {
        self.plat.size.to_physical_precise_round(self.echelle)
    }

    /// Rolls these pieces, drawn flat, on the ball.
    pub(crate) fn roll(
        &self,
        moteur: &mut Moteur,
        programme: &Passage,
        pieces: &[Element],
        taille: Size<i32, Physical>,
        echelle_ecran: f64,
    ) -> Option<Element> {
        let grande = self.size();
        let texture = paint(moteur, pieces, grande, 1.0)?;
        // Or its top edge would borrow from its bottom one.
        moteur.clamp(&texture).ok()?;
        let rendu = TextureRenderElement::from_texture_with_damage(
            Id::new(),
            moteur.context_id(),
            Point::default(),
            texture.clone(),
            1,
            Transform::Normal,
            None,
            Some(Rectangle::from_size((grande.w, grande.h).into()).to_f64()),
            Some(taille.to_f64().to_logical(echelle_ecran).to_i32_round()),
            None,
            DamageSnapshot::empty(),
            Kind::Unspecified,
        );
        let regard = self.regard - self.plat.loc;
        let paire = |x: f64, y: f64| [x as f32, y as f32];
        Some(Element::Decore(Peinte::new(
            (rendu, texture),
            programme.clone(),
            vec![
                Uniform::new("ecran", paire(taille.w.into(), taille.h.into())),
                Uniform::new("rayon", (self.boule.rayon * echelle_ecran) as f32),
                Uniform::new("poids", self.boule.poids as f32),
                Uniform::new("courbe", self.boule.courbe as f32),
                Uniform::new("regard", paire(regard.x, regard.y)),
                Uniform::new("etendue", paire(self.plat.size.w, self.plat.size.h)),
                Uniform::new("boucle", self.boucle),
            ],
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hand_goes_both_ways() {
        for poids in [0.0, 0.3, 1.0] {
            let boule = Boule {
                rayon: 400.0,
                courbe: 0.0005,
                poids,
            };
            for (x, y) in [
                (0.0, 0.0),
                (10.0, -3.0),
                (250.0, 250.0),
                (399.0, 0.0),
                (900.0, 500.0),
            ] {
                let point = Point::<f64, Logical>::from((x, y));
                let retour = boule.to_glass(boule.to_plane(point));
                let ecart = retour - point;
                assert!(
                    ecart.x.hypot(ecart.y) < 0.01,
                    "{poids} {point:?} {retour:?}"
                );
            }
        }
    }

    #[test]
    fn without_weight_it_is_the_plane() {
        // Seen at a fifth of its size.
        let boule = Boule {
            rayon: 0.2 / 0.0005,
            courbe: 0.0005,
            poids: 0.0,
        };
        let vu = boule.to_plane((100.0, 40.0).into());
        assert!((vu.x - 500.0).abs() < 1e-9 && (vu.y - 200.0).abs() < 1e-9);
    }
}
