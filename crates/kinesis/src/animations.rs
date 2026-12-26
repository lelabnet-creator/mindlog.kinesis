//! The window animations (REN-1): the opening of Hyprland, told by the
//! declared curves.
//!
//! Hyprland opens its windows twice at once: they fade in — an alpha from 0
//! to 1 — and pop in — a size from 5×5 pixels to their own, held about the
//! center of the goal box — both along the curve of the `windowsIn` leaf,
//! whose settings inherit from `windows`, then `global`. The whole runs at
//! the speed of the leaf, along its curve, and the percent of the animation
//! runs the way the hyprutils of Hyprland runs it: the elapsed
//! milliseconds, divided by 100, divided by the speed, held in [0, 1] — so
//! an animation at speed 8, the default, lasts 800 ms. The value of the
//! curve at that percent is the height of the bezier at the abscissa,
//! read the way `CBezierCurve::getYForPoint` reads it: over 255 points
//! baked along the parameter.
//!
//! Closing windows, the moves of `slide` and `gnome`, the leaves of the
//! layers and of the fade of the borders: not drawn yet (REN-1). An unknown
//! style falls back to the popin, the way the unknown styles of Hyprland
//! do.

use std::time::{Duration, Instant};

use crate::fenetres::Suivie;
use crate::reglages::{Animations, Courbe};

/// The opening of Hyprland, as the leaves say it: the settings of
/// `windowsIn`, resolved down the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Ouverture {
    /// The speed of the leaf: the animation lasts `100 * speed`
    /// milliseconds, the way the hyprutils of Hyprland computes it.
    pub vitesse: f32,
    /// The curve the percent runs along.
    pub courbe: Courbe,
    /// The style: empty, or `popin`, or `popin 40%` — the part of the size
    /// the window starts from.
    pub style: String,
}

/// The defaults of Hyprland: the `global` node of its tree of animations.
impl Default for Ouverture {
    fn default() -> Self {
        Self {
            vitesse: 8.0,
            courbe: Courbe::Bezier([(0.25, 0.1), (0.25, 1.0)]),
            style: String::new(),
        }
    }
}

/// Where one window stands in its opening, at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pas {
    /// The height of the curve: 0 at the first image, 1 at the last. The
    /// fade of the window and the growth of its box follow it.
    pub pointe: f32,
    /// True once the percent of the animation has reached 1.
    pub finie: bool,
}

/// The opening of the windows, as the declared leaves say it. None when the
/// animations are off, when the reduced motion of the accessibility holds
/// (A11Y-1), or the leaf chain disables the opening.
pub fn ouverture(animations: &Animations) -> Option<Ouverture> {
    if !animations.actives || animations.mouvement_reduit {
        return None;
    }
    // Each field takes the first value said along the chain: a leaf that
    // says nothing inherits from its parent, the way the tree of Hyprland
    // propagates its settings down.
    let (mut active, mut vitesse, mut courbe, mut style) = (None, None, None, None);
    for feuille in ["windowsIn", "windows", "global"] {
        let Some(dite) = animations.feuilles.get(feuille) else {
            continue;
        };
        active = active.or(dite.actif);
        vitesse = vitesse.or(dite.vitesse);
        courbe = courbe.or_else(|| dite.courbe.clone().filter(|nom| !nom.is_empty()));
        style = style.or_else(|| dite.style.clone().filter(|nom| !nom.is_empty()));
    }
    if active == Some(false) {
        return None;
    }
    let defaut = Ouverture::default();
    let nom_courbe = courbe.unwrap_or_else(|| "default".to_owned());
    // A curve of no such name falls back to the default one, the way a
    // missing bezier does in Hyprland.
    let courbe = animations
        .courbes
        .get(&nom_courbe)
        .copied()
        .unwrap_or(defaut.courbe);
    Some(Ouverture {
        vitesse: vitesse.unwrap_or(defaut.vitesse).max(0.05),
        courbe,
        style: style.unwrap_or_default(),
    })
}

/// The part of its size a window pops in from: `popin 40%` starts at 40%,
/// plain `popin` and the unknown styles at 0 — where Hyprland clamps the
/// size to at least 5×5 pixels.
pub fn part_du_style(style: &str) -> f64 {
    style
        .split(' ')
        .next_back()
        .and_then(|mot| mot.strip_suffix('%'))
        .and_then(|nombre| nombre.trim().parse::<f64>().ok())
        .map(|part| (part / 100.0).clamp(0.0, 1.0))
        .unwrap_or(0.0)
}

/// Where the opening stands: the percent of the time spent, held in [0, 1],
/// and the height of the curve there.
pub fn pas(depuis: Instant, ouverture: &Ouverture, maintenant: Instant) -> Pas {
    let ecoule = maintenant
        .checked_duration_since(depuis)
        .unwrap_or(Duration::ZERO);
    let (pointe, finie) = match ouverture.courbe {
        Courbe::Bezier(points) => {
            let pourcent = (ecoule.as_secs_f64() / duree_vitesse(ouverture.vitesse).as_secs_f64())
                .clamp(0.0, 1.0);
            (
                if pourcent >= 1.0 {
                    1.0
                } else {
                    hauteur_bezier(points, pourcent)
                },
                pourcent >= 1.0,
            )
        }
        // A spring answers to the time spent, not to a percent: its step
        // response, from rest at 0 to 1, computed in closed form — the way
        // the integration of hyprutils converges there, without being
        // stepped.
        Courbe::Ressort {
            raideur,
            frein,
            masse,
        } => {
            let raideur = f64::from(raideur.max(0.5));
            let frein = f64::from(frein.max(0.0));
            let masse = f64::from(masse.max(0.1));
            let (valeur, vitesse) = reponse_unite(raideur, frein, masse, ecoule.as_secs_f64());
            (
                valeur.clamp(0.0, 2.0),
                (1.0 - valeur).abs() < 0.001 && vitesse.abs() < 0.001,
            )
        }
    };
    Pas {
        pointe: pointe as f32,
        finie,
    }
}

/// How long an animation at this speed lasts, the way the hyprutils of
/// Hyprland computes it: the elapsed milliseconds, divided by 100, divided
/// by the speed, reaches 1 at `100 * speed` ms.
pub fn duree_vitesse(vitesse: f32) -> Duration {
    Duration::from_millis((100.0 * vitesse.max(0.0)).round() as u64)
}

/// How long an animation of this curve goes on: the speed for a bezier,
/// the settling time for a spring.
pub fn duree_courbe(courbe: &Courbe, vitesse: f32) -> Duration {
    match *courbe {
        Courbe::Bezier(_) => duree_vitesse(vitesse),
        Courbe::Ressort {
            raideur,
            frein,
            masse,
        } => {
            let raideur = f64::from(raideur.max(0.5));
            let frein = f64::from(frein.max(0.0));
            let masse = f64::from(masse.max(0.1));
            let pulsation = (raideur / masse).sqrt();
            let zeta = frein / (2.0 * pulsation * masse);
            if zeta <= 1e-6 {
                // Without damping it never settles: a generous second.
                return Duration::from_secs(1);
            }
            Duration::from_secs_f64((1000.0f64).ln() / (zeta * pulsation))
        }
    }
}

/// The step response of a damped spring — value and velocity — from rest
/// at 0 toward 1, under `raideur`, `frein`, `masse`, after `t` seconds.
fn reponse_unite(raideur: f64, frein: f64, masse: f64, t: f64) -> (f64, f64) {
    let pulsation = (raideur / masse).sqrt();
    let zeta = frein / (2.0 * pulsation * masse);
    let chute = (-zeta * pulsation * t).exp();
    let (valeur, vitesse) = if zeta < 1.0 {
        let propre = pulsation * (1.0 - zeta * zeta).sqrt();
        let phase = (propre * t).cos() + zeta / (1.0 - zeta * zeta).sqrt() * (propre * t).sin();
        let phase_vitesse =
            (-propre * t).sin() + zeta / (1.0 - zeta * zeta).sqrt() * propre * (propre * t).cos();
        (1.0 - chute * phase, chute * pulsation * phase_vitesse)
    } else if (zeta - 1.0).abs() < 1e-9 {
        (
            1.0 - chute * (1.0 + pulsation * t),
            chute * pulsation * pulsation * t,
        )
    } else {
        let propre = pulsation * (zeta * zeta - 1.0).sqrt();
        let rapport = zeta / (zeta * zeta - 1.0).sqrt();
        let phase = (propre * t).cosh() + rapport * (propre * t).sinh();
        let phase_vitesse = (propre * t).sinh() + rapport * propre * (propre * t).cosh();
        (1.0 - chute * phase, chute * pulsation * phase_vitesse)
    };
    (valeur, vitesse)
}

/// The height of a bezier at an abscissa, the way
/// `CBezierCurve::getYForPoint` reads it: 255 points baked along the
/// parameter, walked by the same halving steps, then interpolated.
pub fn hauteur_bezier(controle: [(f64, f64); 2], abscisse: f64) -> f64 {
    const POINTS_CUITS: usize = 255;
    if abscisse >= 1.0 {
        return 1.0;
    }
    if abscisse <= 0.0 {
        return 0.0;
    }
    let cuit = |t: f64| -> (f64, f64) {
        let reste = 1.0 - t;
        let (m1, m2, m3) = (3.0 * reste * reste * t, 3.0 * reste * t * t, t * t * t);
        (
            m1 * controle[0].0 + m2 * controle[1].0 + m3,
            m1 * controle[0].1 + m2 * controle[1].1 + m3,
        )
    };
    let cuits: Vec<(f64, f64)> = (0..POINTS_CUITS)
        .map(|rang| cuit(f64::from(rang as u32 + 1) / f64::from(POINTS_CUITS as u32)))
        .collect();
    // The same walk as hyprutils: steps that halve, an index that follows
    // whether the baked abscissa stands above or under the one asked.
    let mut index: i64 = 0;
    let mut etape = (POINTS_CUITS.div_ceil(2)) as i64;
    let mut dessous = cuits[0].0 < abscisse;
    while etape > 0 {
        if dessous {
            index += etape;
        } else {
            index -= etape;
        }
        index = index.clamp(0, (POINTS_CUITS - 1) as i64);
        dessous = cuits[index as usize].0 < abscisse;
        etape /= 2;
    }
    let index = index as usize;
    let bas = if dessous {
        index
    } else {
        index.saturating_sub(1)
    };
    let bas = bas.min(POINTS_CUITS - 2);
    let (bas, haut) = (cuits[bas], cuits[bas + 1]);
    let largeur = haut.0 - bas.0;
    if largeur <= 1e-6 {
        return bas.1;
    }
    let part = ((abscisse - bas.0) / largeur).clamp(0.0, 1.0);
    bas.1 + (haut.1 - bas.1) * part
}

/// True while one window of these is still going through its opening: the
/// redraw keeps going until the last one has landed.
pub fn quelqu_un_anime(fenetres: &[Suivie], animations: &Animations, maintenant: Instant) -> bool {
    let Some(ouverture) = ouverture(animations) else {
        return false;
    };
    let duree = duree_courbe(&ouverture.courbe, ouverture.vitesse);
    fenetres.iter().any(|suivie| {
        suivie
            .apparue
            .is_some_and(|depuis| maintenant.duration_since(depuis) < duree)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reglages::{Courbe, Feuille};
    use std::collections::BTreeMap;

    fn animations(feuilles: &[(&str, Feuille)]) -> Animations {
        Animations {
            actives: true,
            mouvement_reduit: false,
            courbes: BTreeMap::from([
                (
                    "default".to_owned(),
                    Courbe::Bezier([(0.25, 0.1), (0.25, 1.0)]),
                ),
                (
                    "linéaire".to_owned(),
                    Courbe::Bezier([(0.0, 0.0), (1.0, 1.0)]),
                ),
            ]),
            feuilles: feuilles
                .iter()
                .map(|(nom, feuille)| ((*nom).to_owned(), feuille.clone()))
                .collect(),
        }
    }

    #[test]
    fn la_hauteur_de_la_bezier_aux_bornes_et_au_milieu() {
        let points = [(0.25, 0.1), (0.25, 1.0)];
        assert_eq!(hauteur_bezier(points, 0.0), 0.0);
        assert_eq!(hauteur_bezier(points, 1.0), 1.0);
        // La même courbe que Hyprland lit ses valeurs: croissante, et à
        // l'abscisse 0.5 une hauteur qu'une autre lecture retrouve.
        let mut avant = 0.0;
        for rang in 1..100 {
            let x = f64::from(rang) / 100.0;
            let y = hauteur_bezier(points, x);
            assert!(y >= avant, "la courbe retombe à {x}");
            avant = y;
        }
        // La « ease » du CSS: les trois quarts de la hauteur à la moitié.
        let moitie = hauteur_bezier(points, 0.5);
        assert!(
            (0.75..0.85).contains(&moitie),
            "la hauteur à 0.5 attendue vers 0.80 : {moitie}"
        );
    }

    #[test]
    fn la_duree_vaut_cent_fois_la_vitesse() {
        assert_eq!(duree_vitesse(8.0), Duration::from_millis(800));
        assert_eq!(duree_vitesse(1.0), Duration::from_millis(100));
        assert_eq!(
            duree_courbe(&Courbe::Bezier([(0.0, 0.0), (1.0, 1.0)]), 3.0),
            Duration::from_millis(300)
        );
    }

    #[test]
    fn le_style_dit_la_part_du_popin() {
        assert_eq!(part_du_style(""), 0.0);
        assert_eq!(part_du_style("popin"), 0.0);
        assert_eq!(part_du_style("popin 40%"), 0.4);
        assert_eq!(part_du_style("popin 150%"), 1.0);
        assert_eq!(part_du_style("n'importe quoi"), 0.0);
    }

    #[test]
    fn les_feuilles_se_resolvent_jusqu_a_global() {
        // Rien n'est dit: les défauts de Hyprland.
        let recit = ouverture(&animations(&[])).unwrap();
        assert_eq!(recit.vitesse, 8.0);
        assert_eq!(recit.courbe, Courbe::Bezier([(0.25, 0.1), (0.25, 1.0)]));
        // windowsIn dit la vitesse et la courbe, le style reste vide.
        let feuille = Feuille {
            actif: None,
            vitesse: Some(20.0),
            courbe: Some("linéaire".to_owned()),
            style: None,
        };
        let recit = ouverture(&animations(&[("windowsIn", feuille)])).unwrap();
        assert_eq!(recit.vitesse, 20.0);
        assert_eq!(recit.courbe, Courbe::Bezier([(0.0, 0.0), (1.0, 1.0)]));
        assert_eq!(recit.style, "");
        // Une feuille qui se taît sur un champ laisse le parent parler.
        let fille = Feuille {
            actif: None,
            vitesse: None,
            courbe: None,
            style: Some("popin 40%".to_owned()),
        };
        let mere = Feuille {
            actif: None,
            vitesse: Some(5.0),
            courbe: None,
            style: None,
        };
        let recit = ouverture(&animations(&[("windowsIn", fille), ("windows", mere)])).unwrap();
        assert_eq!(recit.vitesse, 5.0);
        assert_eq!(recit.style, "popin 40%");
        // Une feuille désactivée coupe l'ouverture.
        let eteinte = Feuille {
            actif: Some(false),
            vitesse: None,
            courbe: None,
            style: None,
        };
        assert_eq!(ouverture(&animations(&[("windowsIn", eteinte)])), None);
        // Les animations coupées, tout est coupé.
        let mut toutes = animations(&[]);
        toutes.actives = false;
        assert_eq!(ouverture(&toutes), None);
        // Le mouvement réduit de l'accessibilité coupe l'ouverture, même
        // quand les animations sont laissées allumées (A11Y-1).
        let mut reduites = animations(&[]);
        reduites.mouvement_reduit = true;
        assert_eq!(ouverture(&reduites), None);
        // Et une feuille qui dit l'ouverture ne la rend pas pour autant.
        let feuille = Feuille {
            actif: Some(true),
            vitesse: Some(10.0),
            courbe: None,
            style: None,
        };
        let mut reduite_dite = animations(&[("windowsIn", feuille)]);
        reduite_dite.mouvement_reduit = true;
        assert_eq!(ouverture(&reduite_dite), None);
        // Une courbe de aucun nom tombe sur celle par défaut.
        let etrange = Feuille {
            actif: None,
            vitesse: None,
            courbe: Some("inconnue".to_owned()),
            style: None,
        };
        let recit = ouverture(&animations(&[("windowsIn", etrange)])).unwrap();
        assert_eq!(recit.courbe, Courbe::Bezier([(0.25, 0.1), (0.25, 1.0)]));
    }

    #[test]
    fn le_pas_suit_la_courbe_et_se_termine() {
        let recit = Ouverture {
            vitesse: 10.0,
            courbe: Courbe::Bezier([(0.0, 0.0), (1.0, 1.0)]),
            style: String::new(),
        };
        let depart = Instant::now();
        let avant = pas(depart, &recit, depart + Duration::from_millis(250));
        assert!((avant.pointe - 0.25).abs() < 0.01, "{}", avant.pointe);
        assert!(!avant.finie);
        let apres = pas(depart, &recit, depart + Duration::from_millis(150));
        assert!(apres.pointe < avant.pointe);
        let fin = pas(
            depart,
            &recit,
            depart + duree_vitesse(10.0) + Duration::from_millis(1),
        );
        assert!(fin.finie);
        assert_eq!(fin.pointe, 1.0);
        // Avant le départ, rien.
        let zero = pas(depart + Duration::from_millis(5), &recit, depart);
        assert_eq!(zero.pointe, 0.0);
    }

    #[test]
    fn le_ressort_part_de_repos_et_se_pose() {
        let courbe = Courbe::Ressort {
            raideur: 250.0,
            frein: 25.0,
            masse: 1.0,
        };
        let (zero, _) = reponse_unite(250.0, 25.0, 1.0, 0.0);
        assert!((zero - 0.0).abs() < 0.001);
        let (mille, vitesse) = reponse_unite(250.0, 25.0, 1.0, 2.0);
        assert!((mille - 1.0).abs() < 0.001, "{mille}");
        assert!(vitesse.abs() < 0.01, "{vitesse}");
        // La durée de pose couvre le ressort par défaut.
        assert!(duree_courbe(&courbe, 8.0) > Duration::from_millis(400));
    }
}
