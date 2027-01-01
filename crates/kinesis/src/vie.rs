//! What of a window is still on its way (QUO-10): its box, its fade, its
//! opacity, the colors of its border and of its shadow.
//!
//! The plan says where a window belongs; its life says where it is seen
//! meanwhile. Each of these follows its own leaf of the animations, as in
//! Hyprland: a window that takes the keyboard while it still opens fades
//! along `fadeIn`, changes color along `border`, and lands along
//! `windowsIn`.

use std::time::Instant;

use smithay::utils::{Logical, Point, Rectangle};

use crate::animations::{Boite, Trajet, away_box, duree_courbe, leaf, pas};
use crate::reglages::{Animations, CouleurAlpha, Degrade};

/// The colors of a border at one instant.
#[derive(Debug, Clone, PartialEq)]
pub struct Teinte {
    pub couleurs: Degrade,
    /// The ones it comes from, and how far it is from them.
    pub avant: Option<(Degrade, f32)>,
}

impl Teinte {
    pub fn new(couleurs: Degrade) -> Self {
        Self {
            couleurs,
            avant: None,
        }
    }

    /// The only color it shows. None, several melt into one another.
    pub fn plain(&self) -> Option<CouleurAlpha> {
        let [couleur] = self.couleurs.couleurs[..] else {
            return None;
        };
        let Some((avant, part)) = &self.avant else {
            return Some(couleur);
        };
        let [avant] = avant.couleurs[..] else {
            return None;
        };
        let (de, vers) = (avant.oklab(), couleur.oklab());
        Some(CouleurAlpha::from_oklab(std::array::from_fn(|c| {
            de[c] + (vers[c] - de[c]) * part
        })))
    }
}

/// Colors that change along a leaf, and may turn.
#[derive(Debug)]
struct Teinture {
    avant: Degrade,
    couleurs: Degrade,
    passage: Trajet<f32>,
    /// Since when the angle turns.
    tour: Option<Instant>,
}

impl Teinture {
    fn new(couleurs: Degrade) -> Self {
        Self {
            avant: couleurs.clone(),
            couleurs,
            passage: Trajet::at(1.0),
            tour: None,
        }
    }

    fn aim(&mut self, couleurs: Degrade, feuille: &'static str, maintenant: Instant) {
        if couleurs == self.couleurs {
            return;
        }
        self.avant = std::mem::replace(&mut self.couleurs, couleurs);
        self.passage = Trajet::between(0.0, 1.0, feuille, maintenant);
    }

    /// The colors now, and whether they still change.
    fn advance(&mut self, animations: &Animations, maintenant: Instant) -> (Teinte, bool) {
        let (part, mut en_route) = self.passage.advance(animations, maintenant);
        let mut teinte = Teinte::new(self.couleurs.clone());
        teinte.avant = en_route.then(|| (self.avant.clone(), part));
        let Some(recit) = leaf(animations, "borderangle") else {
            return (teinte, en_route);
        };
        let Some(mut depuis) = self.tour else {
            return (teinte, en_route);
        };
        let boucle = recit.style == "loop";
        if boucle {
            let tour = duree_courbe(&recit.courbe, recit.vitesse).as_nanos().max(1);
            let ecoule = maintenant.saturating_duration_since(depuis).as_nanos() % tour;
            let ecoule = std::time::Duration::from_nanos(ecoule as u64);
            depuis = maintenant.checked_sub(ecoule).unwrap_or(maintenant);
        }
        let pas = pas(depuis, &recit, maintenant);
        if pas.finie && !boucle {
            self.tour = None;
            return (teinte, en_route);
        }
        teinte.couleurs.angle += pas.pointe * 360.0;
        if let Some((avant, _)) = &mut teinte.avant {
            avant.angle = teinte.couleurs.angle;
        }
        // One color alone turns without being seen.
        en_route |= teinte.plain().is_none();
        (teinte, en_route)
    }
}

/// What a window shows at one instant.
pub struct Instantane {
    /// Where it is seen, when it is not where the plan has it.
    pub boite: Option<Rectangle<i32, Logical>>,
    /// How far it has faded in.
    pub voile: f32,
    /// The opacity its state gives it.
    pub presence: f32,
    pub bordure: Teinte,
    pub ombre: Teinte,
    pub en_route: bool,
}

/// How a window is told to enter, or not to.
pub struct Entree<'a> {
    pub boite: Boite,
    pub ecran: Boite,
    /// See [`Vie::move_to`].
    pub coin: Point<f64, Logical>,
    pub presence: f32,
    pub bordure: Degrade,
    pub ombre: Degrade,
    /// The style of a rule wins over the one of the leaf.
    pub style: Option<&'a str>,
    /// False, it is there at once.
    pub animee: bool,
}

/// The life of a window, from its first placing.
#[derive(Debug)]
pub struct Vie {
    boite: Trajet<Boite>,
    voile: Trajet<f32>,
    presence: Trajet<f32>,
    bordure: Teinture,
    ombre: Teinture,
    /// The corner of its screen: when it changes, the window has changed
    /// screen, or the plan its cells, and nothing travels.
    coin: Point<f64, Logical>,
}

impl Vie {
    pub fn open(entree: Entree, animations: &Animations, maintenant: Instant) -> Self {
        let but = entree.boite;
        let (mut boite, mut voile) = (Trajet::at(but), Trajet::at(1.0));
        if entree.animee {
            voile = Trajet::between(0.0, 1.0, "fadeIn", maintenant);
            if let Some(recit) = leaf(animations, "windowsIn") {
                let style = entree.style.unwrap_or(&recit.style);
                let de = away_box(but, style, entree.ecran);
                boite = Trajet::between(de, but, "windowsIn", maintenant);
            }
        }
        let mut bordure = Teinture::new(entree.bordure);
        bordure.tour = Some(maintenant);
        Self {
            boite,
            voile,
            presence: Trajet::at(entree.presence),
            bordure,
            ombre: Teinture::new(entree.ombre),
            coin: entree.coin,
        }
    }

    /// The plan has it here. A new corner of its screen, `coin`, and it is
    /// there at once.
    pub fn move_to(
        &mut self,
        boite: Boite,
        coin: Point<f64, Logical>,
        voyage: Voyage,
        animations: &Animations,
        maintenant: Instant,
    ) {
        let ailleurs = std::mem::replace(&mut self.coin, coin) != coin;
        match voyage {
            _ if ailleurs => self.boite = Trajet::at(boite),
            Voyage::Aucun => self.boite = Trajet::at(boite),
            Voyage::Taille => self.boite.redirect(boite),
            Voyage::Anime => self.boite.aim(boite, "windowsMove", animations, maintenant),
        }
    }

    /// It takes the place of another, coming from this box.
    pub fn relay(&mut self, de: Boite, maintenant: Instant) {
        self.boite = Trajet::between(de, self.boite.target(), "monocle", maintenant);
        self.voile = Trajet::between(0.0, 1.0, "monocle", maintenant);
    }

    /// True if the plan has it there already.
    pub fn goes_to(&self, boite: Boite, coin: Point<f64, Logical>) -> bool {
        self.coin == coin && self.boite.target() == boite
    }

    /// True if its screen has not changed corner.
    pub fn stays(&self, coin: Point<f64, Logical>) -> bool {
        self.coin == coin
    }

    /// What it looks like changes with who has the keyboard.
    pub fn dress(
        &mut self,
        presence: f32,
        bordure: Degrade,
        ombre: Degrade,
        animations: &Animations,
        maintenant: Instant,
    ) {
        self.presence
            .aim(presence, "fadeSwitch", animations, maintenant);
        self.bordure.aim(bordure, "border", maintenant);
        self.ombre.aim(ombre, "fadeShadow", maintenant);
    }

    /// The keyboard comes to it: its border turns once more.
    pub fn focus(&mut self, maintenant: Instant) {
        self.bordure.tour.get_or_insert(maintenant);
    }

    pub fn advance(&mut self, animations: &Animations, maintenant: Instant) -> Instantane {
        let (boite, voyage) = self.boite.advance(animations, maintenant);
        let (voile, fondu) = self.voile.advance(animations, maintenant);
        let (presence, bascule) = self.presence.advance(animations, maintenant);
        let (bordure, teinte) = self.bordure.advance(animations, maintenant);
        let (ombre, portee) = self.ombre.advance(animations, maintenant);
        Instantane {
            boite: voyage.then(|| boite.to_i32_round()),
            voile: voile.clamp(0.0, 1.0),
            presence: presence.clamp(0.0, 1.0),
            bordure,
            ombre,
            en_route: voyage || fondu || bascule || teinte || portee,
        }
    }
}

/// How a window goes from a box to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voyage {
    Anime,
    /// It chose its size itself: its image is already at it.
    Taille,
    /// The hand holds it, or the view does.
    Aucun,
}
