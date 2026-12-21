//! Le rangement en tuiles : `dwindle` et `master`, aux règles d'Hyprland.
//!
//! Les deux partagent la zone utile entre les fenêtres. Les tuiles se touchent :
//! écarts et bordures sont retirés ensuite, par [`Regles::contenu`].

mod dwindle;
mod maitre;

use std::fmt;

pub use dwindle::{Cote, Dwindle, ReglesDwindle};
pub use maitre::{Maitre, Orientation, ReglesMaitre, StatutNouvelle, VoisinageNouvelle};

use crate::{Fenetre, Marges, Point, Rect, Sens};

/// Quel rangement un écran utilise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rangement {
    #[default]
    Dwindle,
    Maitre,
}

/// Les réglages du rangement, aux valeurs par défaut d'Hyprland.
#[derive(Debug, Clone, PartialEq)]
pub struct Regles {
    pub rangement: Rangement,
    pub bordure: f64,
    /// Entre deux tuiles, et entre les tuiles et le bord de l'écran.
    pub entre: Marges,
    pub autour: Marges,
    pub dwindle: ReglesDwindle,
    pub maitre: ReglesMaitre,
}

impl Default for Regles {
    fn default() -> Self {
        Self {
            rangement: Rangement::default(),
            bordure: 1.0,
            entre: 5.0.into(),
            autour: 20.0.into(),
            dwindle: ReglesDwindle::default(),
            maitre: ReglesMaitre::default(),
        }
    }
}

impl Regles {
    /// Ce qu'une fenêtre occupe de sa tuile : sans la bordure, et sans l'écart
    /// du côté où elle a une voisine.
    #[must_use]
    pub fn contenu(&self, tuile: &Rect, zone: &Zone) -> Rect {
        let [gauche, haut, droite, bas] = tuile.bords_colles(&zone.utile);
        let ecart = |au_bord: bool, ecart: f64| if au_bord { 0.0 } else { ecart };
        tuile
            .au_pixel()
            .sans(Marges {
                gauche: ecart(gauche, self.entre.gauche),
                haut: ecart(haut, self.entre.haut),
                droite: ecart(droite, self.entre.droite),
                bas: ecart(bas, self.entre.bas),
            })
            .sans(self.bordure.into())
            .au_pixel()
    }
}

/// La place dont dispose un écran.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Zone {
    /// L'écran entier.
    pub ecran: Rect,
    /// Sans ce que les barres réservent.
    pub libre: Rect,
    /// Sans, en plus, l'écart autour des tuiles.
    pub utile: Rect,
}

impl Zone {
    #[must_use]
    pub fn new(ecran: Rect, reserve: Marges, regles: &Regles) -> Self {
        let libre = ecran.sans(reserve);
        Self {
            ecran,
            libre,
            utile: libre.sans(regles.autour),
        }
    }

    /// Une tuile, étendue jusqu'au bord de l'écran là où elle touche la zone
    /// utile : elle touche ainsi ce qui se trouve de l'autre côté.
    #[must_use]
    pub fn etendre(&self, tuile: &Rect) -> Rect {
        let proche = |a: f64, b: f64| (a - b).abs() < 1.0;
        let bord = |a: f64, utile: f64, ecran: f64| if proche(a, utile) { ecran } else { a };
        let (u, e) = (&self.utile, &self.ecran);
        let x = bord(tuile.x, u.x, e.x).trunc();
        let y = bord(tuile.y, u.y, e.y).trunc();
        let droite = bord(tuile.droite(), u.droite(), e.droite());
        let bas = bord(tuile.bas(), u.bas(), e.bas());
        Rect::new(x, y, (droite - x).trunc(), (bas - y).trunc())
    }
}

/// Le coin par lequel on tire une fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coin {
    pub gauche: bool,
    pub haut: bool,
}

/// Pourquoi un message n'a rien fait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refus {
    Inconnu(String),
    Argument(&'static str),
    /// Rien à faire dans l'état présent.
    Etat(&'static str),
}

impl fmt::Display for Refus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inconnu(message) => write!(f, "message inconnu : {message}"),
            Self::Argument(quoi) => write!(f, "argument refusé : {quoi}"),
            Self::Etat(quoi) => write!(f, "sans effet : {quoi}"),
        }
    }
}

impl std::error::Error for Refus {}

/// Les fenêtres rangées d'un écran.
#[derive(Debug, Clone)]
pub enum Tuiles {
    Dwindle(Dwindle),
    Maitre(Maitre),
}

impl Default for Tuiles {
    fn default() -> Self {
        Self::new(Rangement::default())
    }
}

impl Tuiles {
    #[must_use]
    pub fn new(rangement: Rangement) -> Self {
        match rangement {
            Rangement::Dwindle => Self::Dwindle(Dwindle::default()),
            Rangement::Maitre => Self::Maitre(Maitre::default()),
        }
    }

    #[must_use]
    pub fn rangement(&self) -> Rangement {
        match self {
            Self::Dwindle(_) => Rangement::Dwindle,
            Self::Maitre(_) => Rangement::Maitre,
        }
    }

    /// Change de rangement sans perdre une fenêtre.
    pub fn ranger(&mut self, zone: &Zone, regles: &Regles) {
        if self.rangement() != regles.rangement {
            let fenetres: Vec<_> = self.tuiles().into_iter().map(|(f, _)| f).collect();
            *self = Self::new(regles.rangement);
            let mut precedente = None;
            for fenetre in fenetres {
                self.ouvrir(fenetre, precedente, zone.utile.milieu(), zone, regles);
                precedente = Some(fenetre);
            }
        }
        self.disposer(zone, regles);
    }

    /// Range une nouvelle fenêtre, à côté de `sur` si elle est rangée ici.
    pub fn ouvrir(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        zone: &Zone,
        regles: &Regles,
    ) {
        match self {
            Self::Dwindle(d) => d.ouvrir(fenetre, sur, souris, zone, &regles.dwindle),
            Self::Maitre(m) => m.ouvrir(fenetre, sur, true, zone, &regles.maitre),
        }
    }

    /// Range une fenêtre qui flottait ou qui vient d'un autre écran, au plus
    /// près de `vers` s'il est donné.
    pub fn accueillir(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        vers: Option<Point>,
        zone: &Zone,
        regles: &Regles,
    ) {
        match self {
            Self::Dwindle(d) => match vers {
                Some(point) => d.ouvrir_vers(fenetre, point, zone, &regles.dwindle),
                None => d.ouvrir(fenetre, sur, souris, zone, &regles.dwindle),
            },
            Self::Maitre(m) => m.ouvrir(fenetre, sur, false, zone, &regles.maitre),
        }
    }

    pub fn fermer(&mut self, fenetre: Fenetre, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.fermer(fenetre, zone, &regles.dwindle),
            Self::Maitre(m) => m.fermer(fenetre, zone, &regles.maitre),
        }
    }

    /// Refait le partage, après un changement de zone ou de réglages.
    pub fn disposer(&mut self, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.disposer(zone, &regles.dwindle),
            Self::Maitre(m) => m.disposer(zone, &regles.maitre),
        }
    }

    /// Les tuiles, dans l'ordre du rangement.
    #[must_use]
    pub fn tuiles(&self) -> Vec<(Fenetre, Rect)> {
        match self {
            Self::Dwindle(d) => d.tuiles(),
            Self::Maitre(m) => m.tuiles(),
        }
    }

    #[must_use]
    pub fn tuile(&self, fenetre: Fenetre) -> Option<Rect> {
        self.tuiles()
            .into_iter()
            .find_map(|(f, tuile)| (f == fenetre).then_some(tuile))
    }

    /// La fenêtre dont la tuile est la plus proche de ce point.
    #[must_use]
    pub fn plus_proche(&self, point: Point) -> Option<Fenetre> {
        plus_proche(&self.tuiles(), point)
    }

    /// Qui prend le clavier après la fermeture d'une fenêtre qui était là.
    #[must_use]
    pub fn suivante(&self, etait: &Rect, regles: &Regles) -> Option<Fenetre> {
        match self {
            Self::Maitre(m) if regles.maitre.activer_maitre => m.maitre(),
            _ => self.plus_proche(etait.milieu()),
        }
    }

    /// Échange les places de deux fenêtres.
    pub fn echanger(&mut self, a: Fenetre, b: Fenetre, zone: &Zone, regles: &Regles) {
        match self {
            Self::Dwindle(d) => d.echanger(a, b),
            Self::Maitre(m) => m.echanger(a, b),
        }
        self.disposer(zone, regles);
    }

    /// Déplace une fenêtre dans ce sens. `voisine` est celle de ce côté.
    pub fn deplacer(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        voisine: Option<Fenetre>,
        zone: &Zone,
        regles: &Regles,
    ) {
        match self {
            Self::Dwindle(d) => d.deplacer(fenetre, sens, zone, &regles.dwindle),
            Self::Maitre(_) => {
                if let Some(voisine) = voisine {
                    self.echanger(fenetre, voisine, zone, regles);
                }
            }
        }
    }

    /// Agrandit une fenêtre de `dx` et `dy` pixels, en tirant ce coin.
    pub fn redimensionner(
        &mut self,
        fenetre: Fenetre,
        (dx, dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &Regles,
    ) {
        match self {
            Self::Dwindle(d) => d.redimensionner(fenetre, (dx, dy), coin, zone, &regles.dwindle),
            Self::Maitre(m) => m.redimensionner(fenetre, (dx, dy), coin, zone, &regles.maitre),
        }
    }

    /// Un message `hl.dsp.layout`. Rend la fenêtre à activer, s'il en change.
    pub fn message(
        &mut self,
        active: Option<Fenetre>,
        message: &str,
        zone: &Zone,
        regles: &Regles,
    ) -> Result<Option<Fenetre>, Refus> {
        let mots: Vec<&str> = message.split_whitespace().collect();
        let (mot, arguments) = mots.split_first().ok_or(Refus::Argument("message vide"))?;
        match self {
            Self::Dwindle(d) => d
                .message(active, mot, arguments, zone, &regles.dwindle)
                .map(|()| None),
            Self::Maitre(m) => m.message(active, mot, arguments, zone, &regles.maitre),
        }
    }
}

/// À distance égale, la première gagne.
fn plus_proche(tuiles: &[(Fenetre, Rect)], point: Point) -> Option<Fenetre> {
    let mut choix: Option<(Fenetre, f64)> = None;
    for (fenetre, tuile) in tuiles {
        let distance = tuile.distance2(point);
        if choix.is_none_or(|(_, d)| distance < d) {
            choix = Some((*fenetre, distance));
        }
    }
    choix.map(|(fenetre, _)| fenetre)
}
