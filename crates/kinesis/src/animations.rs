//! The animations of Hyprland (REN-1, QUO-10), told by the declared curves.
//!
//! Everything that moves or fades follows a leaf of one tree: a window that
//! opens travels along `windowsIn` while it fades along `fadeIn`, one that
//! closes along `windowsOut` and `fadeOut`, and so on. A leaf nobody spoke of
//! follows its parent, up to `global`; a leaf one spoke of stands whole, and
//! takes nothing from its parent any more — its style neither.
//!
//! The percent of an animation runs the way the hyprutils of Hyprland runs
//! it: the elapsed milliseconds, divided by 100, divided by the speed, held
//! in [0, 1] — so an animation at speed 8, the default, lasts 800 ms. The
//! value of the curve at that percent is the height of the bezier at the
//! abscissa, read the way `CBezierCurve::getYForPoint` reads it: over 255
//! points baked along the parameter.
//!
//! The styles say where a window comes from and goes to: `popin`, from the
//! middle of its box, `slide`, from an edge of its screen, `gnome`, from a
//! line across its middle.

use std::time::{Duration, Instant};

use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::reglages::{Animations, Courbe};

/// A box on its way: between two pixels most of the time.
pub type Boite = Rectangle<f64, Logical>;

/// What a leaf says of an animation, once the tree is walked.
#[derive(Debug, Clone, PartialEq)]
pub struct Recit {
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
impl Default for Recit {
    fn default() -> Self {
        Self {
            vitesse: 8.0,
            courbe: Courbe::Bezier([(0.25, 0.1), (0.25, 1.0)]),
            style: String::new(),
        }
    }
}

/// Where one animation stands, at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pas {
    /// The height of the curve: 0 at the first image, 1 at the last.
    pub pointe: f32,
    /// True once the percent of the animation has reached 1.
    pub finie: bool,
}

/// The parent of a leaf in the tree of Hyprland.
fn parent_leaf(feuille: &str) -> Option<&'static str> {
    Some(match feuille {
        "global" => return None,
        "windowsIn" | "windowsOut" | "windowsMove" => "windows",
        "layersIn" | "layersOut" => "layers",
        "fadeLayersIn" | "fadeLayersOut" => "fadeLayers",
        "fadePopupsIn" | "fadePopupsOut" => "fadePopups",
        "workspacesIn" | "workspacesOut" | "specialWorkspace" => "workspaces",
        "specialWorkspaceIn" | "specialWorkspaceOut" => "specialWorkspace",
        _ if feuille.starts_with("fade") && feuille != "fade" => "fade",
        _ => "global",
    })
}

/// What the tree says of this leaf. None when nothing moves: the animations
/// are off, the reduced motion of the accessibility holds (A11Y-1), or the
/// leaf is.
pub fn leaf(animations: &Animations, nom: &str) -> Option<Recit> {
    if !animations.actives || animations.still() {
        return None;
    }
    let mut lieu = Some(nom);
    let dite = loop {
        let Some(feuille) = lieu else {
            return Some(slowed(Recit::default(), animations.slowness()));
        };
        if let Some(dite) = animations.feuilles.get(feuille) {
            break dite;
        }
        // Ours, and no affair of `global`: it must not slow one down.
        if feuille == "monocle" {
            let recit = Recit {
                vitesse: 1.6,
                ..Recit::default()
            };
            return Some(slowed(recit, animations.slowness()));
        }
        // The turning gradients wait to be asked for.
        if matches!(feuille, "borderangle" | "shadowangle" | "glowangle") {
            return None;
        }
        lieu = parent_leaf(feuille);
    };
    if dite.actif == Some(false) {
        return None;
    }
    let defaut = Recit::default();
    // A curve of no such name falls back to the default one, the way a
    // missing bezier does in Hyprland.
    let courbe = dite
        .courbe
        .as_ref()
        .and_then(|nom| animations.courbes.get(nom))
        .copied()
        .unwrap_or(defaut.courbe);
    let recit = Recit {
        vitesse: dite.vitesse.unwrap_or(defaut.vitesse).max(0.05),
        courbe,
        style: dite.style.clone().unwrap_or_default(),
    };
    Some(slowed(recit, animations.slowness()))
}

/// The same animation, so many times longer (VIV-3).
fn slowed(mut recit: Recit, fois: f32) -> Recit {
    recit.vitesse *= fois;
    // A spring knows no speed: a softer one, damped as much, draws the same
    // curve in more time.
    if let Courbe::Ressort { raideur, frein, .. } = &mut recit.courbe {
        *raideur /= fois * fois;
        *frein /= fois;
    }
    recit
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

/// The box a popin starts from: a part of the goal, about its center.
fn popin_box(but: Boite, style: &str) -> Boite {
    let part = part_du_style(style);
    let cote = |entier: f64| (entier * part).clamp(5.0f64.min(entier), entier.max(0.0));
    let taille = Size::from((cote(but.size.w), cote(but.size.h)));
    let recul = Point::from(((but.size.w - taille.w) / 2.0, (but.size.h - taille.h) / 2.0));
    Rectangle::new(but.loc + recul, taille)
}

/// Where a window comes from when it opens, and goes to when it closes, on
/// this screen.
pub fn away_box(but: Boite, style: &str, ecran: Boite) -> Boite {
    let style = style.to_lowercase();
    let mut mots = style.split_whitespace();
    match mots.next() {
        Some("gnome" | "gnomed") => Rectangle::new(
            but.loc + Point::from((0.0, but.size.h / 2.0)),
            Size::from((but.size.w, 0.0)),
        ),
        Some("slide") => {
            let milieu = but.loc + but.size.downscale(2.0).to_point();
            let fin = ecran.loc + ecran.size.to_point();
            // The closest edge, in the order Hyprland asks them.
            let bords = [
                ("bottom", fin.y - milieu.y),
                ("left", milieu.x - ecran.loc.x),
                ("right", fin.x - milieu.x),
                ("top", milieu.y - ecran.loc.y),
            ];
            let proche = bords
                .iter()
                .fold(bords[0], |a, b| if b.1 < a.1 { *b } else { a });
            let coin = match mots.next().unwrap_or(proche.0) {
                "bottom" => (but.loc.x, fin.y),
                "left" => (but.loc.x - but.size.w, but.loc.y),
                "right" => (but.loc.x + but.size.w, but.loc.y),
                _ => (but.loc.x, ecran.loc.y - but.size.h),
            };
            Rectangle::new(coin.into(), but.size)
        }
        _ => popin_box(but, &style),
    }
}

/// The same for a layer: by default it only fades, and it slides from
/// outside of the screen.
pub fn away_layer(but: Boite, style: &str, ecran: Boite) -> Boite {
    let mut mots = style.split_whitespace();
    let premier = mots.next().unwrap_or_default();
    if premier.starts_with("popin") {
        return popin_box(but, style);
    }
    if !premier.starts_with("slide") {
        return but;
    }
    let (l, h) = (ecran.size.w, ecran.size.h);
    let milieu = but.loc + but.size.downscale(2.0).to_point() - ecran.loc;
    // The points Hyprland measures from: the one of the left edge is the
    // bottom corner, there as here.
    let points = [
        ("top", (l / 2.0, 0.0)),
        ("bottom", (l / 2.0, h)),
        ("left", (0.0, h)),
        ("right", (l, h / 2.0)),
    ];
    let distance = |(x, y): (f64, f64)| (milieu.x - x).hypot(milieu.y - y);
    let proche = points.iter().fold(points[0], |a, b| {
        if distance(b.1) < distance(a.1) { *b } else { a }
    });
    let bord = mots
        .next()
        .filter(|mot| points.iter().any(|(nom, _)| nom == mot))
        .unwrap_or(proche.0);
    let coin = match bord {
        "top" => (but.loc.x, ecran.loc.y - but.size.h),
        "bottom" => (but.loc.x, ecran.loc.y + h),
        "left" => (ecran.loc.x - but.size.w, but.loc.y),
        _ => (ecran.loc.x + l, but.loc.y),
    };
    Rectangle::new(coin.into(), but.size)
}

/// What can stand part of the way between two values.
pub trait Melange: Copy + PartialEq {
    fn blend(self, vers: Self, part: f64) -> Self;
}

impl Melange for f32 {
    fn blend(self, vers: Self, part: f64) -> Self {
        self + (vers - self) * part as f32
    }
}

impl Melange for Boite {
    fn blend(self, vers: Self, part: f64) -> Self {
        let entre = |a: f64, b: f64| a + (b - a) * part;
        Rectangle::new(
            Point::from((entre(self.loc.x, vers.loc.x), entre(self.loc.y, vers.loc.y))),
            // A curve that overshoots never turns a window inside out.
            Size::from((
                entre(self.size.w, vers.size.w).max(0.0),
                entre(self.size.h, vers.size.h).max(0.0),
            )),
        )
    }
}

/// A value on its way along a leaf.
#[derive(Debug, Clone, Copy)]
pub struct Trajet<T> {
    de: T,
    vers: T,
    /// Since when, and along which leaf. None, it has arrived.
    depuis: Option<(Instant, &'static str)>,
}

impl<T: Melange> Trajet<T> {
    /// At rest.
    pub fn at(valeur: T) -> Self {
        Self {
            de: valeur,
            vers: valeur,
            depuis: None,
        }
    }

    /// On its way.
    pub fn between(de: T, vers: T, feuille: &'static str, maintenant: Instant) -> Self {
        Self {
            de,
            vers,
            depuis: (de != vers).then_some((maintenant, feuille)),
        }
    }

    /// Where it goes, or is.
    pub fn target(&self) -> T {
        self.vers
    }

    /// Leaves for another value, from where it is.
    pub fn aim(
        &mut self,
        vers: T,
        feuille: &'static str,
        animations: &Animations,
        maintenant: Instant,
    ) {
        if vers != self.vers {
            let de = self.value(animations, maintenant);
            *self = Self::between(de, vers, feuille, maintenant);
        }
    }

    /// Changes where it goes without starting over.
    pub fn redirect(&mut self, vers: T) {
        self.vers = vers;
        if self.depuis.is_none() {
            self.de = vers;
        }
    }

    fn step(&self, animations: &Animations, maintenant: Instant) -> Option<Pas> {
        let (depuis, feuille) = self.depuis?;
        let recit = leaf(animations, feuille)?;
        Some(pas(depuis, &recit, maintenant)).filter(|pas| !pas.finie)
    }

    pub fn value(&self, animations: &Animations, maintenant: Instant) -> T {
        match self.step(animations, maintenant) {
            Some(pas) => self.de.blend(self.vers, f64::from(pas.pointe)),
            None => self.vers,
        }
    }

    /// Its value now; and whether some way remains.
    pub fn advance(&mut self, animations: &Animations, maintenant: Instant) -> (T, bool) {
        let pas = self.step(animations, maintenant);
        if pas.is_none() {
            self.depuis = None;
        }
        (self.value(animations, maintenant), pas.is_some())
    }
}

/// Where an animation stands: the percent of the time spent, held in [0, 1],
/// and the height of the curve there.
pub fn pas(depuis: Instant, recit: &Recit, maintenant: Instant) -> Pas {
    let ecoule = maintenant
        .checked_duration_since(depuis)
        .unwrap_or(Duration::ZERO);
    let (pointe, finie) = match recit.courbe {
        Courbe::Bezier(points) => {
            let pourcent =
                (ecoule.as_secs_f64() / duree_vitesse(recit.vitesse).as_secs_f64()).clamp(0.0, 1.0);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reglages::{Courbe, Feuille, Niveau};
    use std::collections::BTreeMap;

    fn animations(feuilles: &[(&str, Feuille)]) -> Animations {
        Animations {
            actives: true,
            niveau: Niveau::Vivant,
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

    fn said(vitesse: f32, courbe: &str, style: &str) -> Feuille {
        Feuille {
            actif: Some(true),
            vitesse: Some(vitesse),
            courbe: Some(courbe.to_owned()),
            style: Some(style.to_owned()),
        }
    }

    #[test]
    fn a_leaf_follows_its_parent_until_it_speaks() {
        // Nobody spoke: the defaults of Hyprland.
        let recit = leaf(&animations(&[]), "windowsIn").unwrap();
        assert_eq!(recit, Recit::default());
        let tout = animations(&[
            ("global", said(3.0, "linéaire", "")),
            ("windows", said(5.0, "linéaire", "slide")),
            ("windowsOut", said(7.0, "inconnue", "")),
        ]);
        let vitesse = |nom| leaf(&tout, nom).unwrap().vitesse;
        assert_eq!(vitesse("windowsIn"), 5.0);
        assert_eq!(leaf(&tout, "windowsIn").unwrap().style, "slide");
        assert_eq!(vitesse("fadeLayersIn"), 3.0);
        assert_eq!(vitesse("fadeSwitch"), 3.0);
        assert_eq!(vitesse("specialWorkspaceIn"), 3.0);
        // A leaf one spoke of takes nothing from its parent.
        let sortie = leaf(&tout, "windowsOut").unwrap();
        assert_eq!((sortie.vitesse, sortie.style.as_str()), (7.0, ""));
        // A curve of no name is the default one.
        assert_eq!(sortie.courbe, Recit::default().courbe);
        // The turning of the borders waits to be asked for, whatever
        // `global` says.
        assert_eq!(leaf(&tout, "borderangle"), None);
        let tourne = animations(&[("borderangle", said(50.0, "linéaire", "loop"))]);
        assert_eq!(leaf(&tourne, "borderangle").unwrap().style, "loop");
    }

    #[test]
    fn nothing_moves_when_told_so() {
        let mut muette = said(5.0, "linéaire", "");
        muette.actif = Some(false);
        let tout = animations(&[("fade", muette)]);
        assert_eq!(leaf(&tout, "fadeIn"), None);
        assert!(leaf(&tout, "windowsIn").is_some());
        let mut coupees = animations(&[]);
        coupees.actives = false;
        assert_eq!(leaf(&coupees, "windowsIn"), None);
        // The reduced motion wins, even over a leaf that asks (A11Y-1).
        let mut reduites = animations(&[("windowsIn", said(5.0, "linéaire", ""))]);
        reduites.mouvement_reduit = true;
        assert_eq!(leaf(&reduites, "windowsIn"), None);
    }

    fn boite(x: f64, y: f64, l: f64, h: f64) -> Boite {
        Rectangle::new((x, y).into(), (l, h).into())
    }

    #[test]
    fn the_styles_say_where_a_window_comes_from() {
        let ecran = boite(1000.0, 0.0, 1280.0, 800.0);
        let but = boite(1100.0, 300.0, 400.0, 200.0);
        let de = |style| away_box(but, style, ecran);
        assert_eq!(de(""), boite(1297.5, 397.5, 5.0, 5.0));
        assert_eq!(de("popin 50%"), boite(1200.0, 350.0, 200.0, 100.0));
        assert_eq!(de("gnome"), boite(1100.0, 400.0, 400.0, 0.0));
        assert_eq!(de("slide bottom"), boite(1100.0, 800.0, 400.0, 200.0));
        assert_eq!(de("slide top"), boite(1100.0, -200.0, 400.0, 200.0));
        assert_eq!(de("slide right"), boite(1500.0, 300.0, 400.0, 200.0));
        // Its middle is closest to the left edge.
        assert_eq!(de("slide"), de("slide left"));
        assert_eq!(de("slide").loc.x, 700.0);
    }

    #[test]
    fn a_layer_fades_or_comes_from_outside() {
        let ecran = boite(0.0, 0.0, 1280.0, 800.0);
        let barre = boite(0.0, 0.0, 1280.0, 30.0);
        assert_eq!(away_layer(barre, "", ecran), barre);
        assert_eq!(away_layer(barre, "fade", ecran), barre);
        assert_eq!(away_layer(barre, "slide", ecran).loc.y, -30.0);
        assert_eq!(away_layer(barre, "slide right", ecran).loc.x, 1280.0);
        assert_eq!(away_layer(barre, "popin 50%", ecran).size.w, 640.0);
    }

    #[test]
    fn a_value_leaves_from_where_it_is() {
        let tout = animations(&[("fadeSwitch", said(10.0, "linéaire", ""))]);
        let depart = Instant::now();
        let a = |ms| depart + Duration::from_millis(ms);
        let mut trajet = Trajet::at(0.0f32);
        trajet.aim(1.0, "fadeSwitch", &tout, depart);
        let moitie = trajet.value(&tout, a(500));
        assert!((moitie - 0.5).abs() < 0.02, "{moitie}");
        // Told to come back halfway, it starts from there.
        trajet.aim(0.0, "fadeSwitch", &tout, a(500));
        let retour = trajet.value(&tout, a(1000));
        assert!((retour - 0.25).abs() < 0.02, "{retour}");
        assert_eq!(trajet.advance(&tout, a(1600)), (0.0, false));
        // The leaf off, it arrives at once.
        let mut coupees = tout.clone();
        coupees.actives = false;
        trajet.aim(1.0, "fadeSwitch", &coupees, a(1600));
        assert_eq!(trajet.advance(&coupees, a(1601)), (1.0, false));
    }

    #[test]
    fn le_pas_suit_la_courbe_et_se_termine() {
        let recit = Recit {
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

    #[test]
    fn a_level_rules_every_leaf() {
        let mut tout = animations(&[("windows", said(5.0, "linéaire", "slide"))]);
        tout.courbes.insert(
            "ressort".to_owned(),
            Courbe::Ressort {
                raideur: 80.0,
                frein: 12.0,
                masse: 1.0,
            },
        );
        tout.feuilles
            .insert("fade".to_owned(), said(5.0, "ressort", ""));
        let depart = Instant::now();
        let valeur = |tout: &Animations, nom, ms: f32| {
            let recit = leaf(tout, nom).unwrap();
            pas(
                depart,
                &recit,
                depart + Duration::from_secs_f32(ms / 1000.0),
            )
            .pointe
        };
        let mut lent = tout.clone();
        lent.niveau = Niveau::Cinema;
        // The same curve, a little later; a spring as well as a bezier.
        for nom in ["windowsIn", "fadeIn", "layersIn"] {
            for ms in [40.0, 120.0, 300.0] {
                let (un, autre) = (valeur(&tout, nom, ms), valeur(&lent, nom, ms * 1.6));
                assert!((un - autre).abs() < 0.01, "{nom} {ms} : {un} {autre}");
            }
        }
        lent.niveau = Niveau::Calme;
        assert_eq!(leaf(&lent, "windowsIn"), None);
        assert_eq!(leaf(&lent, "fadeIn"), None);
    }
}
