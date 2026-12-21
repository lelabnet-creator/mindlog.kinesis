//! `dwindle` : chaque fenêtre coupe en deux la tuile sur laquelle elle s'ouvre.
//!
//! Les partages forment un arbre. Une fermeture rend sa place à la sœur.

use serde::{Deserialize, Serialize};

use super::{Coin, Refus, Zone, plus_proche};
use crate::{Fenetre, Point, Rect, Sens};

/// De quel côté de la tuile coupée va la nouvelle fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cote {
    /// Du côté de la souris.
    #[default]
    Souris,
    /// À gauche ou en haut.
    Avant,
    /// À droite ou en bas.
    Apres,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReglesDwindle {
    pub cote: Cote,
    /// Garde le sens de chaque partage, même si sa tuile change de forme.
    pub garder_sens: bool,
    /// Coupe selon le quart de la tuile où se trouve la souris.
    pub partage_fin: bool,
    /// Tirer un bord ne bouge que ce bord.
    pub redimension_fine: bool,
    /// Une direction choisie d'avance sert à toutes les ouvertures suivantes.
    pub direction_durable: bool,
    /// Coupe côte à côte si la largeur dépasse la hauteur fois ce nombre.
    pub forme: f64,
    /// La part de la première moitié, de 0,1 à 1,9 ; 1 partage en deux.
    pub part: f64,
    /// La part va à la nouvelle fenêtre, où qu'elle soit.
    pub part_a_la_nouvelle: bool,
}

impl Default for ReglesDwindle {
    fn default() -> Self {
        Self {
            cote: Cote::Souris,
            garder_sens: false,
            partage_fin: false,
            redimension_fine: true,
            direction_durable: false,
            forme: 1.0,
            part: 1.0,
            part_a_la_nouvelle: false,
        }
    }
}

/// Une part permise. Elle est gardée en simple précision, comme dans Hyprland :
/// sans cela, certains demi-pixels s'arrondissent de l'autre côté.
fn borner(part: f64) -> f32 {
    part.clamp(0.1, 1.9) as f32
}

#[derive(Debug, Clone)]
enum Noeud {
    Feuille(Fenetre),
    Partage(Box<Partage>),
}

#[derive(Debug, Clone)]
struct Partage {
    /// L'une au-dessus de l'autre, au lieu de côte à côte.
    empile: bool,
    part: f32,
    zone: Rect,
    enfants: [Noeud; 2],
}

/// Le chemin de la racine à un nœud : 0 pour le premier enfant, 1 pour l'autre.
type Chemin = Vec<usize>;

impl Partage {
    fn moities(&self) -> [Rect; 2] {
        let z = self.zone;
        let moitie =
            |etendue: f64| f64::from((etendue / 2.0 * f64::from(self.part)).max(0.0) as f32);
        if self.empile {
            let h = moitie(z.h);
            [
                Rect { h, ..z },
                Rect::new(z.x, z.y + h, z.l, (z.h - h).max(0.0)),
            ]
        } else {
            let l = moitie(z.l);
            [
                Rect { l, ..z },
                Rect::new(z.x + l, z.y, (z.l - l).max(0.0), z.h),
            ]
        }
    }
}

impl Noeud {
    fn chemin(&self, fenetre: Fenetre) -> Option<Chemin> {
        match self {
            Self::Feuille(f) => (*f == fenetre).then(Vec::new),
            Self::Partage(partage) => partage.enfants.iter().enumerate().find_map(|(i, enfant)| {
                let mut chemin = enfant.chemin(fenetre)?;
                chemin.insert(0, i);
                Some(chemin)
            }),
        }
    }

    fn a(&mut self, chemin: &[usize]) -> &mut Self {
        match (self, chemin) {
            (Self::Partage(partage), [premier, reste @ ..]) => partage.enfants[*premier].a(reste),
            (noeud, _) => noeud,
        }
    }

    fn partage(&mut self, chemin: &[usize]) -> Option<&mut Partage> {
        match self.a(chemin) {
            Self::Partage(partage) => Some(partage),
            Self::Feuille(_) => None,
        }
    }

    /// Répartit la zone, et note la tuile de chaque fenêtre.
    fn disposer(&mut self, zone: Rect, regles: &ReglesDwindle, tuiles: &mut [(Fenetre, Rect)]) {
        match self {
            Self::Feuille(fenetre) => {
                if let Some(tuile) = tuiles.iter_mut().find(|(f, _)| f == fenetre) {
                    tuile.1 = zone;
                }
            }
            Self::Partage(partage) => {
                partage.zone = zone;
                if !regles.garder_sens && !regles.partage_fin {
                    partage.empile = zone.h * regles.forme > zone.l;
                }
                let moities = partage.moities();
                for (enfant, moitie) in partage.enfants.iter_mut().zip(moities) {
                    enfant.disposer(moitie, regles, tuiles);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Dwindle {
    racine: Option<Noeud>,
    /// Les tuiles, de la plus ancienne à la plus récente.
    tuiles: Vec<(Fenetre, Rect)>,
    /// Le côté choisi d'avance pour la prochaine fenêtre.
    direction: Option<Sens>,
}

impl Dwindle {
    pub(super) fn tuiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tuiles.clone()
    }

    pub(super) fn disposer(&mut self, zone: &Zone, regles: &ReglesDwindle) {
        if let Some(racine) = &mut self.racine {
            racine.disposer(zone.utile, regles, &mut self.tuiles);
        }
    }

    pub(super) fn ouvrir(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let sur = sur
            .filter(|sur| self.tuiles.iter().any(|(f, _)| f == sur))
            .or_else(|| plus_proche(&self.tuiles, souris));
        self.inserer(fenetre, sur, souris, regles.cote, zone, regles);
    }

    pub(super) fn ouvrir_vers(
        &mut self,
        fenetre: Fenetre,
        vers: Point,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let sur = plus_proche(&self.tuiles, vers);
        self.inserer(fenetre, sur, vers, Cote::Souris, zone, regles);
    }

    fn inserer(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        souris: Point,
        cote: Cote,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        if self.tuiles.iter().any(|(f, _)| *f == fenetre) {
            return;
        }
        let tuile = self.tuiles.iter().find(|(f, _)| Some(*f) == sur);
        let place = tuile.map_or(zone.utile, |(_, tuile)| *tuile);
        self.tuiles.push((fenetre, place));
        let nouvelle = Noeud::Feuille(fenetre);
        let (Some(racine), Some(sur)) = (&mut self.racine, sur) else {
            self.racine = Some(nouvelle);
            self.disposer(zone, regles);
            return;
        };

        let milieu = place.milieu();
        let (dx, dy) = (souris.x - milieu.x, souris.y - milieu.y);
        let mut empile = place.l <= place.h * regles.forme;
        let avant = if let Some(sens) = self.direction {
            if !regles.direction_durable {
                self.direction = None;
            }
            empile = sens.vertical();
            sens.recule()
        } else if regles.partage_fin {
            // Souris au milieu exact : la pente n'existe pas, on empile.
            let cote_a_cote = (dy / dx).abs() < place.h / place.l;
            empile = !cote_a_cote;
            if empile { dy <= 0.0 } else { dx <= 0.0 }
        } else {
            match cote {
                Cote::Souris if empile => dy < 0.0,
                Cote::Souris => dx < 0.0,
                Cote::Avant => true,
                Cote::Apres => false,
            }
        };
        let part = borner(regles.part);
        let chemin = racine.chemin(sur).unwrap_or_default();
        let ici = racine.a(&chemin);
        let ancienne = std::mem::replace(ici, Noeud::Feuille(fenetre));
        *ici = Noeud::Partage(Box::new(Partage {
            empile,
            part: if regles.part_a_la_nouvelle && avant {
                2.0 - part
            } else {
                part
            },
            zone: place,
            enfants: if avant {
                [nouvelle, ancienne]
            } else {
                [ancienne, nouvelle]
            },
        }));
        self.disposer(zone, regles);
    }

    pub(super) fn fermer(&mut self, fenetre: Fenetre, zone: &Zone, regles: &ReglesDwindle) {
        self.tuiles.retain(|(f, _)| *f != fenetre);
        let Some(racine) = &mut self.racine else {
            return;
        };
        let Some(chemin) = racine.chemin(fenetre) else {
            return;
        };
        let Some((rang, parent)) = chemin.split_last() else {
            self.racine = None;
            return;
        };
        let ici = racine.a(parent);
        if let Noeud::Partage(partage) = std::mem::replace(ici, Noeud::Feuille(fenetre)) {
            let [premier, second] = partage.enfants;
            *ici = if *rang == 0 { second } else { premier };
        }
        self.disposer(zone, regles);
    }

    pub(super) fn echanger(&mut self, a: Fenetre, b: Fenetre) {
        let Some(racine) = &mut self.racine else {
            return;
        };
        let (Some(ici), Some(la)) = (racine.chemin(a), racine.chemin(b)) else {
            return;
        };
        *racine.a(&ici) = Noeud::Feuille(b);
        *racine.a(&la) = Noeud::Feuille(a);
        for (fenetre, _) in &mut self.tuiles {
            if *fenetre == a {
                *fenetre = b;
            } else if *fenetre == b {
                *fenetre = a;
            }
        }
    }

    /// Retire la fenêtre et la repose juste de l'autre côté de son bord.
    pub(super) fn deplacer(
        &mut self,
        fenetre: Fenetre,
        sens: Sens,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let Some((_, tuile)) = self.tuiles.iter().find(|(f, _)| *f == fenetre) else {
            return;
        };
        let boite = zone.etendre(tuile);
        let milieu = boite.milieu();
        let vers = match sens {
            Sens::Gauche => Point {
                x: boite.x - 1.0,
                ..milieu
            },
            Sens::Droite => Point {
                x: boite.droite() + 1.0,
                ..milieu
            },
            Sens::Haut => Point {
                y: boite.y - 1.0,
                ..milieu
            },
            Sens::Bas => Point {
                y: boite.bas() + 1.0,
                ..milieu
            },
        };
        // Face à une sœur seule, passer de l'autre côté d'elle : la remettre au
        // plus près du bord la reposerait là où elle est.
        let chemin = self.racine.as_ref().and_then(|r| r.chemin(fenetre));
        if let (Some(chemin), Some(racine)) = (chemin, &mut self.racine)
            && let Some((rang, parent)) = chemin.split_last()
            && let Some(partage) = racine.partage(parent)
            && partage.empile == sens.vertical()
            && (*rang == 1) == sens.recule()
            && matches!(partage.enfants[1 - rang], Noeud::Feuille(_))
        {
            self.direction = Some(sens);
        }
        self.fermer(fenetre, zone, regles);
        self.ouvrir_vers(fenetre, vers, zone, regles);
    }

    pub(super) fn redimensionner(
        &mut self,
        fenetre: Fenetre,
        (mut dx, mut dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let Some((_, tuile)) = self.tuiles.iter().find(|(f, _)| *f == fenetre) else {
            return;
        };
        let [gauche, haut, droite, bas] = tuile.bords_colles(&zone.libre);
        if gauche && droite {
            dx = 0.0;
        }
        if haut && bas {
            dy = 0.0;
        }
        let Some(chemin) = self.racine.as_ref().and_then(|r| r.chemin(fenetre)) else {
            return;
        };
        if regles.redimension_fine {
            // Les deux partages sont choisis avant d'en bouger un : le premier
            // peut changer le sens du second.
            let en_x = coin.map(|c| [c.gauche || droite, !c.gauche || gauche]);
            let en_y = coin.map(|c| [c.haut || bas, !c.haut || haut]);
            let en_x = self.bords(&chemin, false, en_x.unwrap_or([true; 2]));
            let en_y = self.bords(&chemin, true, en_y.unwrap_or([true; 2]));
            self.tirer(&chemin, en_x, false, dx, zone, regles);
            self.tirer(&chemin, en_y, true, dy, zone, regles);
            return;
        }
        for (empile, delta) in [(false, dx), (true, dy)] {
            let Some(racine) = &mut self.racine else {
                return;
            };
            // Le partage le plus proche dans ce sens.
            for fin in (0..chemin.len()).rev() {
                if let Some(partage) = racine.partage(&chemin[..fin])
                    && partage.empile == empile
                {
                    let etendue = if empile {
                        partage.zone.h
                    } else {
                        partage.zone.l
                    };
                    partage.part = borner(f64::from(partage.part) + delta * 2.0 / etendue);
                    break;
                }
            }
        }
        self.disposer(zone, regles);
    }

    /// Le partage dont le bord est tiré : le premier qui a la fenêtre du bon
    /// côté. Avec lui, s'il y en a un, le partage plus proche dont l'autre
    /// moitié doit garder sa taille. Chacun est donné par sa profondeur.
    fn bords(
        &mut self,
        chemin: &[usize],
        empile: bool,
        [avant, apres]: [bool; 2],
    ) -> Option<(usize, Option<usize>)> {
        let racine = self.racine.as_mut()?;
        let mut dedans = None;
        for profondeur in (0..chemin.len()).rev() {
            if racine.partage(&chemin[..profondeur])?.empile != empile {
                continue;
            }
            if [apres, avant][chemin[profondeur]] {
                return Some((profondeur, dedans));
            }
            dedans = dedans.or(Some(profondeur));
        }
        None
    }

    fn tirer(
        &mut self,
        chemin: &[usize],
        bords: Option<(usize, Option<usize>)>,
        vertical: bool,
        delta: f64,
        zone: &Zone,
        regles: &ReglesDwindle,
    ) {
        let etendue = |rect: &Rect| if vertical { rect.h } else { rect.l };
        let (Some((dehors, dedans)), Some(racine)) = (bords, &mut self.racine) else {
            return;
        };
        let dedans = dedans.and_then(|profondeur| {
            let moities = racine.partage(&chemin[..profondeur])?.moities();
            Some((profondeur, etendue(&moities[chemin[profondeur]])))
        });
        if let Some(partage) = racine.partage(&chemin[..dehors]) {
            partage.part = borner(f64::from(partage.part) + delta * 2.0 / etendue(&partage.zone));
        }
        self.disposer(zone, regles);
        let (Some((profondeur, taille)), Some(racine)) = (dedans, &mut self.racine) else {
            return;
        };
        if let Some(partage) = racine.partage(&chemin[..profondeur]) {
            let etendue = etendue(&partage.zone);
            partage.part = borner(if chemin[profondeur] == 1 {
                2.0 - (taille + delta) / etendue * 2.0
            } else {
                (taille - delta) / etendue * 2.0
            });
        }
        self.disposer(zone, regles);
    }

    pub(super) fn message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        zone: &Zone,
        regles: &ReglesDwindle,
    ) -> Result<(), Refus> {
        if mot == "preselect" {
            let direction = arguments.first().ok_or(Refus::Argument("sens absent"))?;
            self.direction = match direction.as_bytes().first() {
                Some(b'u' | b't') => Some(Sens::Haut),
                Some(b'd' | b'b') => Some(Sens::Bas),
                Some(b'l') => Some(Sens::Gauche),
                Some(b'r') => Some(Sens::Droite),
                _ => None,
            };
            return Ok(());
        }
        let connu = [
            "togglesplit",
            "swapsplit",
            "rotatesplit",
            "movetoroot",
            "splitratio",
        ];
        if !connu.contains(&mot) {
            return Err(Refus::Inconnu(mot.to_owned()));
        }
        let racine = self.racine.as_mut();
        let chemin = active.and_then(|f| racine.as_ref()?.chemin(f));
        let (Some(racine), Some(chemin)) = (racine, chemin) else {
            // Rien d'actif ici : Hyprland ne dit rien, sauf pour la part.
            return match mot {
                "splitratio" | "movetoroot" => Err(Refus::Etat("aucune tuile active")),
                _ => Ok(()),
            };
        };
        let Some((_, parent)) = chemin.split_last() else {
            return match mot {
                "rotatesplit" => Ok(()),
                _ => Err(Refus::Etat("une seule tuile")),
            };
        };
        if mot == "movetoroot" {
            if chemin.len() < 2 {
                return Err(Refus::Etat("déjà à la racine"));
            }
            let stable = arguments.get(1) != Some(&"unstable");
            let autre = [1 - chemin[0]];
            let vide = || Noeud::Feuille(Fenetre(u64::MAX));
            let ici = std::mem::replace(racine.a(&chemin), vide());
            let la = std::mem::replace(racine.a(&autre), ici);
            *racine.a(&chemin) = la;
            if stable && let Some(partage) = racine.partage(&[]) {
                partage.enfants.swap(0, 1);
            }
            self.disposer(zone, regles);
            return Ok(());
        }
        let Some(partage) = racine.partage(parent) else {
            return Ok(());
        };
        match mot {
            "togglesplit" => partage.empile = !partage.empile,
            "swapsplit" => partage.enfants.swap(0, 1),
            "rotatesplit" => {
                let angle = arguments.first().map_or(Ok(90), |a| a.parse::<i32>());
                let quarts = angle.map_err(|_| Refus::Argument("angle"))? / 90;
                let quarts = quarts.rem_euclid(4);
                if quarts == 2
                    || (quarts == 1 && partage.empile)
                    || (quarts == 3 && !partage.empile)
                {
                    partage.enfants.swap(0, 1);
                }
                if quarts % 2 == 1 {
                    partage.empile = !partage.empile;
                }
            }
            _ => {
                let valeur = arguments.first().ok_or(Refus::Argument("part absente"))?;
                let part: f64 = valeur.parse().map_err(|_| Refus::Argument("part"))?;
                let exacte = arguments.get(1).is_some_and(|a| a.starts_with("exact"));
                partage.part = borner(if exacte {
                    part
                } else {
                    f64::from(partage.part) + part
                });
            }
        }
        self.disposer(zone, regles);
        Ok(())
    }
}
