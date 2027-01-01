//! `master`: one or more master windows, and the stack of the others.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::minimums::{Besoins, hold, hold_first};
use super::{Cadre, Coin, Disposition, Minimums, Refus, Regles, Zone, closest_tile};
use crate::{Fenetre, Point, Rect, Sens};

/// The least a window keeps of its column, against the average.
const POIDS_MIN: f64 = 0.2;

/// Where the master area stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Orientation {
    #[default]
    #[serde(rename = "left")]
    Gauche,
    #[serde(rename = "top")]
    Haut,
    #[serde(rename = "right")]
    Droite,
    #[serde(rename = "bottom")]
    Bas,
    #[serde(rename = "center")]
    Centre,
}

impl Orientation {
    const TOUTES: [Self; 5] = [
        Self::Gauche,
        Self::Haut,
        Self::Droite,
        Self::Bas,
        Self::Centre,
    ];

    /// Its name in Hyprland's configuration.
    #[must_use]
    pub fn from_name(nom: &str) -> Option<Self> {
        Some(match nom {
            "left" => Self::Gauche,
            "top" => Self::Haut,
            "right" => Self::Droite,
            "bottom" => Self::Bas,
            "center" => Self::Centre,
            _ => return None,
        })
    }

    /// The master area is at the top or at the bottom.
    fn is_horizontal(self) -> bool {
        matches!(self, Self::Haut | Self::Bas)
    }
}

/// What a new window becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatutNouvelle {
    #[default]
    #[serde(rename = "slave")]
    Pile,
    #[serde(rename = "master")]
    Maitresse,
    /// Like the active window.
    #[serde(rename = "inherit")]
    Heritee,
}

/// Where it goes in the stack, relative to the active window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VoisinageNouvelle {
    #[default]
    #[serde(rename = "none")]
    Aucun,
    #[serde(rename = "before")]
    Avant,
    #[serde(rename = "after")]
    Apres,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReglesMaitre {
    /// The share of the master area, from 0 to 1.
    #[serde(rename = "ratio")]
    pub part: f64,
    #[serde(rename = "new_status")]
    pub nouvelle: StatutNouvelle,
    #[serde(rename = "new_near_active")]
    pub pres_de_l_active: VoisinageNouvelle,
    /// At the top of the stack rather than at the bottom.
    #[serde(rename = "new_on_top")]
    pub en_tete: bool,
    pub orientation: Orientation,
    /// Centered only from this number of windows in the stack.
    #[serde(rename = "center_min_stack")]
    pub pile_pour_centrer: usize,
    /// The orientation meanwhile.
    #[serde(rename = "center_fallback")]
    pub a_defaut_de_centre: Orientation,
    /// Centers on the screen, bars included.
    #[serde(rename = "center_on_screen")]
    pub centre_sur_l_ecran: bool,
    #[serde(rename = "smart_resizing")]
    pub redimension_fine: bool,
    /// Several masters even if no one remains in the stack.
    #[serde(rename = "allow_small_split")]
    pub petites_parts: bool,
    /// A lone window keeps the place of a master.
    #[serde(rename = "keep_position")]
    pub garder_place: bool,
    /// Closing a window focuses the master.
    #[serde(rename = "focus_master_on_close")]
    pub activer_maitre: bool,
}

impl Default for ReglesMaitre {
    fn default() -> Self {
        Self {
            part: 0.55,
            nouvelle: StatutNouvelle::default(),
            pres_de_l_active: VoisinageNouvelle::default(),
            en_tete: false,
            orientation: Orientation::default(),
            pile_pour_centrer: 2,
            a_defaut_de_centre: Orientation::Gauche,
            centre_sur_l_ecran: false,
            redimension_fine: true,
            petites_parts: false,
            garder_place: false,
            activer_maitre: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Place {
    fenetre: Fenetre,
    maitresse: bool,
    /// The share of the master area, if it is one.
    part: f64,
    /// Its size in its column; 1 is the average.
    poids: f64,
    tuile: Rect,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Maitre {
    places: Vec<Place>,
    /// Chosen by a message; otherwise the settings' one.
    orientation: Option<Orientation>,
    /// Where `focusmaster previous` started from.
    precedente: Option<Fenetre>,
    /// What the windows need at least; the compositor tells it again.
    #[serde(skip)]
    minimums: Arc<Minimums>,
    /// The last split had to hold to them.
    #[serde(skip)]
    contrainte: bool,
}

/// How many stack windows go to the left and to the right of the center.
/// They alternate; the first, hence the possible odd one, is on the default
/// side.
fn side_columns(pile: usize, droite_d_abord: bool) -> [usize; 2] {
    let grande = pile.div_ceil(2);
    if droite_d_abord {
        [pile - grande, grande]
    } else {
        [grande, pile - grande]
    }
}

/// Distributes a length between weights, as Hyprland does: at most 90% of
/// what remains, and the rest to the last. In fine resizing, the weights are
/// rescaled and kept.
fn distribute(longueur: f64, poids: &mut [&mut f64], fine: bool) -> Vec<f64> {
    let nombre = poids.len();
    let somme: f64 = poids.iter().map(|poids| **poids).sum();
    let mut reste = longueur;
    let mut tailles = Vec::with_capacity(nombre);
    for (rang, poids) in poids.iter_mut().enumerate() {
        let restantes = nombre - rang;
        let taille = if fine {
            **poids *= nombre as f64 / somme;
            longueur / nombre as f64 * **poids
        } else if restantes > 1 {
            (reste / restantes as f64 * **poids).min(reste * 0.9)
        } else {
            reste
        };
        reste -= taille;
        tailles.push(taille);
    }
    tailles
}

impl Maitre {
    pub(super) fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.places.iter().map(|p| (p.fenetre, p.tuile)).collect()
    }

    pub(super) fn master(&self) -> Option<Fenetre> {
        self.first_master_rank()
            .map(|rang| self.places[rang].fenetre)
    }

    fn first_master_rank(&self) -> Option<usize> {
        self.places.iter().position(|place| place.maitresse)
    }

    fn rank_of(&self, fenetre: Fenetre) -> Option<usize> {
        self.places.iter().position(|p| p.fenetre == fenetre)
    }

    fn master_count(&self) -> usize {
        self.places.iter().filter(|place| place.maitresse).count()
    }

    fn orientation(&self, regles: &ReglesMaitre) -> Orientation {
        self.orientation.unwrap_or(regles.orientation)
    }

    pub(super) fn open(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        nouvelle: bool,
        zone: &Zone,
        regles: &ReglesMaitre,
    ) {
        if self.rank_of(fenetre).is_some() {
            return;
        }
        let d_office = regles.nouvelle == StatutNouvelle::Maitresse;
        // A window that floated is still the active one when it comes back:
        // it is neither master, nor its own neighbor.
        let revient = sur == Some(fenetre);
        let sur = sur.and_then(|sur| self.rank_of(sur));
        let pres = sur.filter(|rang| {
            let seule = self.master_count() == 1 || regles.nouvelle == StatutNouvelle::Pile;
            !d_office && !(self.places[*rang].maitresse && seule)
        });
        let rang = match (regles.pres_de_l_active, pres) {
            (VoisinageNouvelle::Avant, Some(rang)) => rang,
            (VoisinageNouvelle::Apres, Some(rang)) => rang + 1,
            _ if regles.en_tete => 0,
            _ => self.places.len(),
        };
        let maitresse_active = match sur {
            Some(rang) => self.places[rang].maitresse,
            None => !revient && self.first_master_rank().is_some(),
        };
        let nombre = self.places.len() + 1;
        let maitresse = d_office
            || nombre == 1
            || (nombre > 2 && !nouvelle && maitresse_active)
            || (regles.nouvelle == StatutNouvelle::Heritee && maitresse_active);
        let mut part = regles.part;
        if maitresse {
            // It takes the place of a master, and its share.
            let avant = regles.pres_de_l_active == VoisinageNouvelle::Avant;
            let detronee = if avant {
                self.places.iter_mut().rev().find(|p| p.maitresse)
            } else {
                self.places.iter_mut().find(|p| p.maitresse)
            };
            if let Some(place) = detronee {
                place.maitresse = false;
                part = place.part;
            }
        }
        self.places.insert(
            rang,
            Place {
                fenetre,
                maitresse,
                part,
                poids: 1.0,
                tuile: zone.utile,
            },
        );
        self.redistribute(zone, regles);
    }

    /// Changes which window stands on this place, without moving anything.
    pub(super) fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        for place in &mut self.places {
            if place.fenetre == ancienne {
                place.fenetre = nouvelle;
            }
        }
    }

    pub(super) fn close(&mut self, fenetre: Fenetre, zone: &Zone, regles: &ReglesMaitre) {
        let Some(rang) = self.rank_of(fenetre) else {
            return;
        };
        let avant = self.master_count();
        let fermee = self.places[rang].clone();
        if fermee.maitresse
            && (avant <= 1 || regles.petites_parts)
            && let Some(place) = self.places.iter_mut().find(|p| !p.maitresse)
        {
            place.maitresse = true;
            place.part = fermee.part;
        }
        self.places.remove(rang);
        if self.master_count() == self.places.len()
            && avant > 1
            && let Some(place) = self.places.last_mut()
        {
            place.maitresse = false;
        }
        if let [seule] = self.places.as_mut_slice() {
            seule.maitresse = true;
        }
        self.redistribute(zone, regles);
    }

    pub(super) fn swap(&mut self, a: Fenetre, b: Fenetre) {
        if let (Some(ici), Some(la)) = (self.rank_of(a), self.rank_of(b)) {
            self.places[ici].fenetre = b;
            self.places[la].fenetre = a;
        }
    }

    pub(super) fn redistribute(&mut self, zone: &Zone, regles: &ReglesMaitre) {
        self.share(zone, regles, None);
        let minimums = Arc::clone(&self.minimums);
        let besoins = Besoins::new(&minimums, zone);
        self.contrainte = !besoins.held_by(self.places.iter().map(|p| (p.fenetre, &p.tuile)));
        if self.contrainte {
            besoins.settle(|besoins| self.share(zone, regles, Some(besoins)));
        }
    }

    /// The orientation that shows: too small a stack does not surround a
    /// centered master.
    fn shown_orientation(&self, regles: &ReglesMaitre) -> Orientation {
        let pile = self.places.len() - self.master_count();
        match self.orientation(regles) {
            Orientation::Centre if pile < regles.pile_pour_centrer => {
                match regles.a_defaut_de_centre {
                    Orientation::Centre => Orientation::Gauche,
                    autre => autre,
                }
            }
            autre => autre,
        }
    }

    /// The most the masters, or the others, need across their band.
    fn need_across(&self, maitresse: bool, couchee: bool, besoins: Option<&Besoins>) -> f64 {
        let Some(besoins) = besoins else { return 0.0 };
        let elles = self.places.iter().filter(|p| p.maitresse == maitresse);
        elles
            .map(|place| {
                let (l, h) = besoins.of(place.fenetre);
                if couchee { h } else { l }
            })
            .fold(0.0, f64::max)
    }

    /// Shares the room, holding to these needs if given: false if they do
    /// not fit.
    fn share(&mut self, zone: &Zone, regles: &ReglesMaitre, besoins: Option<&Besoins>) -> bool {
        let Some(premiere) = self.first_master_rank() else {
            return true;
        };
        let utile = zone.utile;
        let part = self.places[premiere].part;
        let maitresses = self.master_count();
        let pile = self.places.len() - maitresses;
        let orientation = self.shown_orientation(regles);
        let centre = orientation == Orientation::Centre;

        let couchee = orientation.is_horizontal();
        let des_maitresses = self.need_across(true, couchee, besoins);
        let des_autres = self.need_across(false, couchee, besoins);
        if self.places.len() == 1 && !centre {
            let l = (utile.l * part).max(des_maitresses.min(utile.l));
            self.places[0].tuile = match orientation {
                _ if !regles.garder_place => utile,
                Orientation::Droite => Rect::new(utile.right() - l, utile.y, l, utile.h),
                _ => Rect { l, ..utile },
            };
            return true;
        }

        // The masters' band, and those of the stack.
        let (bande, piles) = if orientation.is_horizontal() {
            let h = if pile == 0 {
                utile.h
            } else {
                hold_first(utile.h, utile.h * part, [des_maitresses, des_autres])
            };
            let haut = Rect { h, ..utile };
            let bas = Rect::new(utile.x, utile.bottom() - h, utile.l, h);
            let reste = Rect {
                h: utile.h - h,
                ..utile
            };
            if orientation == Orientation::Haut {
                (haut, vec![reste.translate(0.0, h)])
            } else {
                (bas, vec![reste])
            }
        } else if centre {
            let large = if regles.centre_sur_l_ecran {
                zone.ecran.l - (zone.libre.l - utile.l)
            } else {
                utile.l
            };
            let [reserve_g, reserve_d] = if regles.centre_sur_l_ecran {
                [
                    zone.libre.x - zone.ecran.x,
                    zone.ecran.right() - zone.libre.right(),
                ]
            } else {
                [0.0, 0.0]
            };
            // Both sides are alike: what one needs, the other gives too.
            let cotes = 2.0 * (des_autres + reserve_g.max(reserve_d));
            let l = match besoins {
                Some(_) => hold_first(large, large * part, [des_maitresses, cotes]),
                None => large * part,
            };
            let cote = (large - l) / 2.0;
            let bande = Rect::new(utile.x - reserve_g + cote, utile.y, l, utile.h);
            let gauche = Rect {
                l: cote - reserve_g,
                ..utile
            };
            let droite = Rect::new(bande.right(), utile.y, cote - reserve_d, utile.h);
            (bande, vec![gauche, droite])
        } else {
            let l = if pile == 0 {
                utile.l
            } else {
                hold_first(utile.l, utile.l * part, [des_maitresses, des_autres])
            };
            let reste = Rect {
                l: utile.l - l,
                ..utile
            };
            if orientation == Orientation::Droite {
                (
                    Rect::new(utile.right() - l, utile.y, l, utile.h),
                    vec![reste],
                )
            } else {
                (Rect { l, ..utile }, vec![reste.translate(l, 0.0)])
            }
        };

        let fine = regles.redimension_fine;
        let travers = if couchee { utile.h } else { utile.l };
        let cotes = if centre { 2.0 } else { 1.0 };
        let mut tient = pile == 0 || des_maitresses + cotes * des_autres <= travers;
        tient &= self.fill_band(bande, couchee, (fine, besoins), |_, maitresse| maitresse);
        let droite_d_abord = usize::from(regles.a_defaut_de_centre == Orientation::Droite);
        let bandes = piles.len();
        for (colonne, rect) in piles.into_iter().enumerate() {
            tient &= self.fill_band(rect, couchee, (fine, besoins), |rang, maitresse| {
                !maitresse && (bandes == 1 || (rang + droite_d_abord) % 2 == colonne)
            });
        }
        tient
    }

    /// Stacks the chosen windows in a band. `choisir` receives the rank of
    /// each among its likes, and whether it is master.
    fn fill_band(
        &mut self,
        bande: Rect,
        couchee: bool,
        (fine, besoins): (bool, Option<&Besoins>),
        choisir: impl Fn(usize, bool) -> bool,
    ) -> bool {
        let mut tient = true;
        let mut rangs = [0, 0];
        let mut choisies: Vec<&mut Place> = self
            .places
            .iter_mut()
            .filter(|place| {
                let rang = &mut rangs[usize::from(place.maitresse)];
                *rang += 1;
                choisir(*rang - 1, place.maitresse)
            })
            .collect();
        let longueur = if couchee { bande.l } else { bande.h };
        let mut poids: Vec<_> = choisies.iter_mut().map(|place| &mut place.poids).collect();
        let mut tailles = distribute(longueur, &mut poids, fine);
        if let Some(besoins) = besoins {
            let minimums: Vec<_> = choisies
                .iter()
                .map(|place| {
                    let (l, h) = besoins.of(place.fenetre);
                    if couchee { l } else { h }
                })
                .collect();
            tient = hold(longueur, &mut tailles, &minimums);
        }
        let mut debut = 0.0;
        for (place, taille) in choisies.into_iter().zip(tailles) {
            place.tuile = if couchee {
                Rect::new(bande.x + debut, bande.y, taille, bande.h)
            } else {
                Rect::new(bande.x, bande.y + debut, bande.l, taille)
            };
            debut += taille;
        }
        tient
    }

    pub(super) fn resize(
        &mut self,
        fenetre: Fenetre,
        (dx, dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &ReglesMaitre,
    ) {
        let Some(rang) = self.rank_of(fenetre) else {
            return;
        };
        let maitresses = self.master_count();
        let pile = self.places.len() - maitresses;
        let orientation = self.orientation(regles);
        let centre = orientation == Orientation::Centre && pile >= regles.pile_pour_centrer;
        if self.places.len() == 1 && !centre {
            return;
        }
        let place = self.places[rang].clone();
        let [a_gauche, en_haut, a_droite, en_bas] = place.tuile.touching_edges(&zone.libre);
        let (tire_gauche, tire_haut) = coin.map_or((false, false), |c| (c.gauche, c.haut));

        let delta = match orientation {
            Orientation::Gauche => dx / zone.ecran.l,
            Orientation::Droite => -dx / zone.ecran.l,
            Orientation::Haut => dy / zone.ecran.h,
            Orientation::Bas => -dy / zone.ecran.h,
            Orientation::Centre => {
                let mut delta = dx / zone.ecran.l;
                if centre {
                    if coin.is_some() || !place.maitresse {
                        delta *= 2.0;
                    }
                    let inverse = if place.maitresse {
                        tire_gauche && regles.redimension_fine
                    } else {
                        a_gauche
                    };
                    if inverse {
                        delta = -delta;
                    }
                }
                delta
            }
        };
        if delta != 0.0 {
            self.keep_shown_share(zone, regles);
        }
        for place in self.places.iter_mut().filter(|place| place.maitresse) {
            place.part = (place.part + delta).clamp(0.05, 0.95);
        }
        let partagee = delta != 0.0;

        // Along the column.
        let couchee = orientation.is_horizontal();
        let etendue = if couchee { zone.libre.l } else { zone.libre.h };
        let delta = if couchee { dx } else { dy };
        let rang_de_pile = self.places[..rang].iter().filter(|p| !p.maitresse).count();
        let droite_d_abord = regles.a_defaut_de_centre == Orientation::Droite;
        let dans_la_colonne = if place.maitresse {
            maitresses
        } else if orientation == Orientation::Centre {
            let a_gauche = (rang_de_pile % 2 == 0) != droite_d_abord;
            side_columns(pile, droite_d_abord)[usize::from(!a_gauche)]
        } else {
            pile
        };
        if delta != 0.0 && dans_la_colonne > 1 {
            let moyenne = etendue / dans_la_colonne as f64;
            if regles.redimension_fine {
                self.keep_shown_weights(rang, couchee);
                let vers_l_avant = if couchee {
                    (tire_gauche || a_droite) && !a_gauche
                } else {
                    (tire_haut || en_bas) && !en_haut
                };
                self.drag(rang, delta, vers_l_avant, couchee, orientation, moyenne);
            } else {
                let poids = &mut self.places[rang].poids;
                *poids = (*poids + delta / moyenne).clamp(0.05, 1.95);
            }
        }
        self.redistribute(zone, regles);
        if partagee {
            self.keep_shown_share(zone, regles);
        }
        if delta != 0.0 && dans_la_colonne > 1 && regles.redimension_fine {
            self.keep_shown_weights(rang, couchee);
        }
    }

    /// When the minimums hold the masters' band, its share becomes the one
    /// that shows: an edge one drags leaves from where it is seen.
    fn keep_shown_share(&mut self, zone: &Zone, regles: &ReglesMaitre) {
        let Some(premiere) = self.first_master_rank().filter(|_| self.contrainte) else {
            return;
        };
        let tuile = self.places[premiere].tuile;
        let orientation = self.orientation(regles);
        let part = if orientation.is_horizontal() {
            tuile.h / zone.utile.h
        } else if orientation == Orientation::Centre && regles.centre_sur_l_ecran {
            tuile.l / (zone.ecran.l - (zone.libre.l - zone.utile.l))
        } else {
            tuile.l / zone.utile.l
        };
        for place in self.places.iter_mut().filter(|place| place.maitresse) {
            place.part = part.clamp(0.05, 0.95);
        }
    }

    /// The same for the weights of the column this window is in.
    fn keep_shown_weights(&mut self, rang: usize, couchee: bool) {
        if !self.contrainte {
            return;
        }
        let moi = self.places[rang].clone();
        let travers = |tuile: &Rect| if couchee { tuile.y } else { tuile.x };
        let longueur = |tuile: &Rect| if couchee { tuile.l } else { tuile.h };
        let mut colonne: Vec<_> = self
            .places
            .iter_mut()
            .filter(|p| p.maitresse == moi.maitresse && travers(&p.tuile) == travers(&moi.tuile))
            .collect();
        let etendue: f64 = colonne.iter().map(|p| longueur(&p.tuile)).sum();
        let nombre = colonne.len() as f64;
        for place in &mut colonne {
            place.poids = longueur(&place.tuile) * nombre / etendue;
        }
    }

    /// Gives a window this share of its column, 1 being the average; the
    /// others keep their proportions. `voulu` receives the one it shows.
    fn weigh(
        &mut self,
        rang: usize,
        voulu: impl Fn(f64) -> f64,
        regles: &ReglesMaitre,
    ) -> Result<(), Refus> {
        let (colonne, mut tailles) = self.column_of(rang, regles);
        let etendue: f64 = tailles.iter().sum();
        let nombre = tailles.len() as f64;
        if colonne.len() < 2 || etendue <= 0.0 {
            return Err(Refus::Etat("seule dans sa colonne"));
        }
        for taille in &mut tailles {
            *taille *= nombre / etendue;
        }
        let ici = colonne.iter().position(|autre| *autre == rang);
        let ici = ici.unwrap_or_default();
        let avant = tailles.remove(ici);
        let moi = voulu(avant).clamp(POIDS_MIN, nombre - POIDS_MIN * (nombre - 1.0));
        for taille in &mut tailles {
            *taille *= (nombre - moi) / (nombre - avant);
        }
        let au_moins = vec![POIDS_MIN; tailles.len()];
        hold(nombre - moi, &mut tailles, &au_moins);
        tailles.insert(ici, moi);
        let mut reste = nombre;
        for (place, (taille, autre)) in tailles.iter().zip(colonne).enumerate() {
            // Without fine resizing, a weight counts against what is left.
            let moyenne = if regles.redimension_fine {
                1.0
            } else {
                reste / (nombre - place as f64)
            };
            self.places[autre].poids = taille / moyenne;
            reste -= taille;
        }
        Ok(())
    }

    /// The windows of the column this one is in, and the size of each.
    fn column_of(&self, rang: usize, regles: &ReglesMaitre) -> (Vec<usize>, Vec<f64>) {
        let couchee = self.shown_orientation(regles).is_horizontal();
        let travers = |tuile: &Rect| if couchee { tuile.y } else { tuile.x };
        let moi = &self.places[rang];
        let colonne = self.places.iter().enumerate().filter(|(_, autre)| {
            autre.maitresse == moi.maitresse && travers(&autre.tuile) == travers(&moi.tuile)
        });
        colonne
            .map(|(rang, place)| {
                let Rect { l, h, .. } = place.tuile;
                (rang, if couchee { l } else { h })
            })
            .unzip()
    }

    /// Gives a window what it takes from the following ones of its column, or
    /// the preceding ones, without shrinking any below a fifth of the
    /// average.
    fn drag(
        &mut self,
        rang: usize,
        delta: f64,
        vers_l_avant: bool,
        couchee: bool,
        orientation: Orientation,
        moyenne: f64,
    ) {
        let longueur = |tuile: &Rect| if couchee { tuile.l } else { tuile.h };
        let moi = self.places[rang].clone();
        let autres: Vec<usize> = if vers_l_avant {
            (0..rang).rev().collect()
        } else {
            (rang + 1..self.places.len()).collect()
        };
        let mut voisines: Vec<usize> = autres
            .into_iter()
            .filter(|autre| self.places[*autre].maitresse == moi.maitresse)
            .collect();
        if !moi.maitresse && orientation == Orientation::Centre {
            // One in two is on the other side of the center.
            voisines = voisines.into_iter().skip(1).step_by(2).collect();
        }
        let minimum = moyenne * 0.2;
        let place: f64 = voisines
            .iter()
            .map(|v| longueur(&self.places[*v].tuile))
            .sum();
        let au_plus = place - voisines.len() as f64 * minimum;
        let au_moins = minimum - longueur(&moi.tuile);
        let delta = if vers_l_avant { -delta } else { delta };
        // Crossed bounds happen when everything is already at the minimum.
        let delta = delta.min(au_plus).max(au_moins.min(au_plus));
        self.places[rang].poids += delta / moyenne;
        for &voisine in &voisines {
            let place = &mut self.places[voisine];
            let cede = if au_plus == 0.0 {
                delta / voisines.len() as f64
            } else {
                delta * (longueur(&place.tuile) - minimum) / au_plus
            };
            place.poids -= cede / moyenne;
        }
    }

    /// The next or the previous one, masters then stack.
    fn cycle_neighbor(&self, fenetre: Fenetre, suivante: bool, boucle: bool) -> Option<Fenetre> {
        let ici = self.rank_of(fenetre)?;
        let maitresse = self.places[ici].maitresse;
        let ordre: Vec<usize> = if suivante {
            (0..self.places.len()).collect()
        } else {
            (0..self.places.len()).rev().collect()
        };
        let position = ordre.iter().position(|rang| *rang == ici)?;
        let pareille = |rang: &&usize| self.places[**rang].maitresse == maitresse;
        let trouvee = ordre[position + 1..]
            .iter()
            .find(pareille)
            .or_else(|| ordre.iter().find(|rang| !pareille(rang)))
            .map(|rang| &self.places[*rang])?;
        let fait_le_tour = if suivante {
            trouvee.maitresse
        } else {
            !trouvee.maitresse && maitresse
        };
        (boucle || !fait_le_tour).then_some(trouvee.fenetre)
    }

    pub(super) fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        zone: &Zone,
        regles: &ReglesMaitre,
    ) -> Result<Option<Fenetre>, Refus> {
        const SANS_ACTIVE: Refus = Refus::Etat("aucune tuile active");
        let argument = arguments.first().copied().unwrap_or("");
        let boucle = argument != "noloop";
        let active = active.filter(|f| self.rank_of(*f).is_some());
        let pile = |maitre: &Self| {
            let place = maitre.places.iter().find(|place| !place.maitresse);
            place.map(|place| place.fenetre)
        };
        let mut a_activer = None;
        match mot {
            "swapwithmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                let maitre = self.master().ok_or(Refus::Etat("aucune maîtresse"))?;
                if maitre != active {
                    self.swap(active, maitre);
                    a_activer = Some(if argument == "child" { maitre } else { active });
                } else if !arguments.contains(&"ignoremaster")
                    && let Some(autre) = pile(self)
                {
                    self.swap(autre, maitre);
                    a_activer = Some(if argument == "master" { autre } else { maitre });
                }
            }
            "focusmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                let maitre = self.master().ok_or(Refus::Etat("aucune maîtresse"))?;
                if maitre != active {
                    if argument == "previous" {
                        self.precedente = Some(active);
                    }
                    return Ok(Some(maitre));
                }
                let precedente = self.precedente.filter(|f| {
                    argument == "previous" && *f != active && self.rank_of(*f).is_some()
                });
                return Ok(if argument == "master" {
                    None
                } else {
                    precedente.or_else(|| pile(self))
                });
            }
            "cyclenext" | "cycleprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                return Ok(self.cycle_neighbor(active, mot == "cyclenext", boucle));
            }
            "swapnext" | "swapprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if let Some(autre) = self.cycle_neighbor(active, mot == "swapnext", boucle) {
                    self.swap(active, autre);
                    a_activer = Some(active);
                }
            }
            "addmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if self.master_count() + 2 > self.places.len() && !regles.petites_parts {
                    return Err(Refus::Etat("il ne resterait personne dans la pile"));
                }
                let rang = self.rank_of(active).filter(|r| !self.places[*r].maitresse);
                let rang = rang.or_else(|| self.places.iter().position(|p| !p.maitresse));
                if let Some(rang) = rang {
                    self.places[rang].maitresse = true;
                }
            }
            "removemaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if self.master_count() < 2 {
                    return Err(Refus::Etat("une seule maîtresse"));
                }
                let rang = self.rank_of(active).filter(|r| self.places[*r].maitresse);
                let rang = rang.or_else(|| self.places.iter().rposition(|p| p.maitresse));
                if let Some(rang) = rang {
                    self.places[rang].maitresse = false;
                }
            }
            "orientationnext" | "orientationprev" | "orientationcycle" => {
                let nommees: Vec<_> = arguments
                    .iter()
                    .filter_map(|nom| Orientation::from_name(nom))
                    .collect();
                let cycle: &[Orientation] = if mot == "orientationcycle" && !nommees.is_empty() {
                    &nommees
                } else {
                    &Orientation::TOUTES
                };
                let ici = cycle.iter().position(|o| *o == self.orientation(regles));
                let rang = match (ici, mot) {
                    (None, _) => 0,
                    (Some(ici), "orientationprev") => ici + cycle.len() - 1,
                    (Some(ici), _) => ici + 1,
                };
                self.orientation = Some(cycle[rang % cycle.len()]);
            }
            "mfact" => {
                let exacte = argument == "exact";
                let valeur = arguments.get(usize::from(exacte)).copied().unwrap_or("");
                let part: f64 = valeur.parse().map_err(|_| Refus::Argument("part"))?;
                let premiere = self
                    .first_master_rank()
                    .ok_or(Refus::Etat("aucune maîtresse"))?;
                let place = &mut self.places[premiere];
                let part = if exacte { part } else { place.part + part };
                place.part = part.clamp(0.05, 0.95);
            }
            "weight" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                let rang = self.rank_of(active).ok_or(SANS_ACTIVE)?;
                if argument == "reset" {
                    for autre in self.column_of(rang, regles).0 {
                        self.places[autre].poids = 1.0;
                    }
                } else {
                    let exact = argument == "exact";
                    let valeur = arguments.get(usize::from(exact)).copied().unwrap_or("");
                    let poids: f64 = valeur.parse().map_err(|_| Refus::Argument("poids"))?;
                    let voulu = |avant: f64| if exact { poids } else { avant + poids };
                    self.weigh(rang, voulu, regles)?;
                }
            }
            "rollnext" | "rollprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                a_activer = self.roll(active, mot == "rollnext");
            }
            _ => {
                let nom = mot.strip_prefix("orientation").unwrap_or("");
                let orientation = Orientation::from_name(nom);
                self.orientation = Some(orientation.ok_or(Refus::Inconnu(mot.to_owned()))?);
            }
        }
        self.redistribute(zone, regles);
        Ok(a_activer)
    }

    /// Rotates the stack: the first of the stack, or the last, becomes
    /// master, and the old master goes to the other end.
    fn roll(&mut self, active: Fenetre, suivante: bool) -> Option<Fenetre> {
        let ici = self.rank_of(active)?;
        let ancienne = if self.places[ici].maitresse {
            ici
        } else {
            self.first_master_rank()?
        };
        let nouvelle = if suivante {
            self.places.iter().position(|place| !place.maitresse)?
        } else {
            self.places.iter().rposition(|place| !place.maitresse)?
        };
        self.places[nouvelle].maitresse = true;
        self.places[ancienne].maitresse = false;
        let fenetre = self.places[nouvelle].fenetre;
        // The new one takes the rank of the old one.
        let place = self.places.remove(nouvelle);
        self.places
            .insert(ancienne - usize::from(nouvelle < ancienne), place);
        let sortante = ancienne + usize::from(nouvelle > ancienne);
        let place = self.places.remove(sortante);
        let bout = if suivante { self.places.len() } else { 0 };
        self.places.insert(bout, place);
        Some(fenetre)
    }
}

impl Disposition for Maitre {
    fn tiles(&self) -> Vec<(Fenetre, Rect)> {
        self.tiles()
    }

    fn open(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, _souris: Point, cadre: Cadre) {
        self.open(fenetre, sur, true, cadre.zone, &cadre.regles.maitre);
    }

    fn receive(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        _souris: Point,
        _vers: Option<Point>,
        cadre: Cadre,
    ) {
        self.open(fenetre, sur, false, cadre.zone, &cadre.regles.maitre);
    }

    fn adopt(&mut self, fenetre: Fenetre, sur: Option<Fenetre>, _boite: Rect, cadre: Cadre) {
        // As a new window: one that comes back would dethrone the master.
        self.open(fenetre, sur, true, cadre.zone, &cadre.regles.maitre);
    }

    fn close(&mut self, fenetre: Fenetre, cadre: Cadre) {
        self.close(fenetre, cadre.zone, &cadre.regles.maitre);
    }

    fn replace(&mut self, ancienne: Fenetre, nouvelle: Fenetre) {
        self.replace(ancienne, nouvelle);
    }

    fn redistribute(&mut self, cadre: Cadre) {
        self.redistribute(cadre.zone, &cadre.regles.maitre);
    }

    fn constrain(&mut self, minimums: &Arc<Minimums>) {
        self.minimums = Arc::clone(minimums);
    }

    fn swap(&mut self, a: Fenetre, b: Fenetre) {
        self.swap(a, b);
    }

    fn move_window(
        &mut self,
        fenetre: Fenetre,
        _sens: Sens,
        voisine: Option<Fenetre>,
        cadre: Cadre,
    ) {
        if let Some(voisine) = voisine {
            self.swap(fenetre, voisine);
            self.redistribute(cadre.zone, &cadre.regles.maitre);
        }
    }

    fn resize(&mut self, fenetre: Fenetre, delta: (f64, f64), coin: Option<Coin>, cadre: Cadre) {
        self.resize(fenetre, delta, coin, cadre.zone, &cadre.regles.maitre);
    }

    fn next_focus(&self, etait: &Rect, regles: &Regles) -> Option<Fenetre> {
        if regles.maitre.activer_maitre {
            self.master()
        } else {
            closest_tile(&self.tiles(), etait.center())
        }
    }

    fn handle_message(
        &mut self,
        active: Option<Fenetre>,
        mot: &str,
        arguments: &[&str],
        cadre: Cadre,
    ) -> Result<Option<Fenetre>, Refus> {
        self.handle_message(active, mot, arguments, cadre.zone, &cadre.regles.maitre)
    }
}
