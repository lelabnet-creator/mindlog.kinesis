//! What calls the eye to a window (VIV-2): brackets close on the corners of
//! the one that takes the keyboard, a wave leaves the one that arrives, and
//! a glow stays around the one that asks to be seen.
//!
//! Each has its own switch. The brackets and the wave are motion, and go
//! with it: without animations, neither shows. The glow is a message: it
//! breathes a few times, then holds still — nothing is drawn again for it —
//! until the window has the keyboard.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use kinesis_core::{Etat, Plein};
use smithay::backend::renderer::gles::{GlesPixelProgram, Uniform};
use smithay::utils::{Physical, Point, Rectangle, Size};

use crate::decor::{Quad, boite_dessinee, rayon_contenu};
use crate::fenetres::{Place, Suivie};
use crate::reglages;

const CROCHETS: Duration = Duration::from_millis(900);
const ONDE: Duration = Duration::from_millis(700);
const SOUFFLE: Duration = Duration::from_millis(1200);
const SOUFFLES: u32 = 3;

/// Since when each of them runs.
#[derive(Debug, Default)]
pub struct Reperes {
    pub crochets: Option<Instant>,
    pub onde: Option<Instant>,
    /// The window asked for the keyboard, and did not get it yet.
    pub urgente: Option<Instant>,
}

/// What of them shows at one instant.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Vus {
    /// How far each is on its way, from 0 to 1.
    crochets: Option<f32>,
    onde: Option<f32>,
    /// The strength of the glow.
    lueur: Option<f32>,
}

impl Reperes {
    /// What shows now, and whether it still moves. `lenteur` says how many
    /// times longer each lasts; None, that nothing may move.
    pub fn advance(
        &mut self,
        reglages: &reglages::Reperes,
        lenteur: Option<f32>,
        maintenant: Instant,
    ) -> (Vus, bool) {
        let part = |depuis: &mut Option<Instant>, permis: bool, duree: Duration| {
            let ecoule = maintenant.saturating_duration_since((*depuis)?);
            let duree = duree.mul_f32(lenteur.unwrap_or(0.0));
            if !permis || ecoule >= duree {
                *depuis = None;
                return None;
            }
            Some(ecoule.as_secs_f32() / duree.as_secs_f32())
        };
        let crochets = part(&mut self.crochets, reglages.crochets, CROCHETS);
        let onde = part(&mut self.onde, reglages.onde, ONDE);
        let depuis = self.urgente.filter(|_| reglages.lueur);
        let souffle_entier = SOUFFLE.mul_f32(lenteur.unwrap_or(0.0));
        let souffle = depuis
            .map(|depuis| maintenant.saturating_duration_since(depuis))
            .filter(|ecoule| *ecoule < souffle_entier * SOUFFLES)
            .map(|ecoule| (TAU * ecoule.as_secs_f32() / souffle_entier.as_secs_f32()).sin());
        let vus = Vus {
            crochets,
            onde,
            lueur: depuis.map(|_| 0.7 + 0.3 * souffle.unwrap_or(0.0)),
        };
        let bouge = crochets.is_some() || onde.is_some() || souffle.is_some();
        (vus, bouge)
    }
}

/// Fast at first, then slower and slower.
fn slow_down(part: f32) -> f32 {
    1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3)
}

/// The marks of a window seen at this place, from the closest to the
/// farthest.
pub fn marks(
    programme: &GlesPixelProgram,
    decor: &reglages::Decor,
    suivie: &Suivie,
    place: Place,
    vue: Point<i32, Physical>,
    echelle: f64,
) -> Vec<Quad> {
    let vus = suivie.reperes_vus;
    if vus == Vus::default() || place.etat == Etat::Pleine(Plein::Entier) {
        return Vec::new();
    }
    let fois = echelle as f32;
    let bord = (f64::from(suivie.bord) * echelle).round() as i32;
    let mut boite = boite_dessinee(&place, echelle);
    boite.loc -= vue + Point::from((bord, bord));
    boite.size += Size::from((2 * bord, 2 * bord));
    let arrondis = rayon_contenu(decor, echelle);
    let rayon = if arrondis > 0 { arrondis + bord } else { 0 };
    let demi = [boite.size.w as f32 / 2.0, boite.size.h as f32 / 2.0];
    // `portee` is as far as the mark goes from the window.
    let quad = |quoi, couleur: reglages::Couleur, alpha: f32, trait_: [f32; 3], portee: f32| {
        let [ecart, epaisseur, longueur] = trait_;
        let marge = portee.ceil() as i32;
        let place = Rectangle::new(
            boite.loc - Point::from((marge, marge)),
            boite.size + Size::from((2 * marge, 2 * marge)),
        );
        let dedans = Rectangle::new(
            boite.loc + Point::from((rayon, rayon)),
            Size::from((
                (boite.size.w - 2 * rayon).max(0),
                (boite.size.h - 2 * rayon).max(0),
            )),
        );
        let uniforms = vec![
            Uniform::new("taille", [place.size.w as f32, place.size.h as f32]),
            Uniform::new("demi", demi),
            Uniform::new("rayon", rayon as f32),
            Uniform::new("ecart", ecart),
            Uniform::new("epaisseur", epaisseur),
            Uniform::new("longueur", longueur),
            Uniform::new("portee", portee),
            Uniform::new("couleur", couleur.0),
        ];
        let morceaux = place.subtract_rect(dedans);
        let a_qui = (suivie.numero.0, quoi, 0);
        Quad::new(a_qui, programme.clone(), place, morceaux, alpha, uniforms)
    };
    let mut marques = Vec::new();
    if let Some(part) = vus.crochets {
        let ecart = (4.0 + 14.0 * (1.0 - slow_down(part / 0.3))) * fois;
        let alpha = (part / 0.1).min((1.0 - part) / 0.35).clamp(0.0, 1.0);
        let longueur = (24.0 * fois).min(demi[0] / 2.0).min(demi[1] / 2.0);
        let trait_ = [ecart, 3.0 * fois, longueur];
        let couleur = decor.reperes.couleur;
        marques.push(quad("crochets", couleur, alpha, trait_, 22.0 * fois));
    }
    if let Some(part) = vus.onde {
        let ecart = 48.0 * slow_down(part) * fois;
        let alpha = 0.8 * (1.0 - part);
        let trait_ = [ecart, 3.0 * fois, 0.0];
        let couleur = decor.reperes.couleur;
        marques.push(quad("onde", couleur, alpha, trait_, 52.0 * fois));
    }
    if let Some(force) = vus.lueur {
        let couleur = decor.reperes.couleur_lueur;
        marques.push(quad("lueur", couleur, force, [0.0; 3], 28.0 * fois));
    }
    marques
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reperes(depuis: Instant) -> Reperes {
        Reperes {
            crochets: Some(depuis),
            onde: Some(depuis),
            urgente: Some(depuis),
        }
    }

    #[test]
    fn each_mark_has_its_own_switch() {
        let tout = reglages::Reperes::default();
        let debut = Instant::now();
        let apres = debut + Duration::from_millis(100);
        let vus = |reglages: &reglages::Reperes| {
            let (vus, bouge) = reperes(debut).advance(reglages, Some(1.0), apres);
            assert!(bouge);
            [
                vus.crochets.is_some(),
                vus.onde.is_some(),
                vus.lueur.is_some(),
            ]
        };
        assert_eq!(vus(&tout), [true; 3]);
        let mut un = tout.clone();
        un.crochets = false;
        assert_eq!(vus(&un), [false, true, true]);
        let mut un = tout.clone();
        un.onde = false;
        assert_eq!(vus(&un), [true, false, true]);
        let mut un = tout;
        un.lueur = false;
        assert_eq!(vus(&un), [true, true, false]);
    }

    #[test]
    fn only_the_glow_stays_and_it_holds_still() {
        let tout = reglages::Reperes::default();
        let debut = Instant::now();
        let reste = Vus {
            lueur: Some(0.7),
            ..Vus::default()
        };
        // Without motion, at once; with it, after a few breaths.
        assert_eq!(reperes(debut).advance(&tout, None, debut), (reste, false));
        let tard = debut + SOUFFLE * SOUFFLES;
        assert_eq!(
            reperes(debut).advance(&tout, Some(1.0), tard),
            (reste, false)
        );
    }
}
