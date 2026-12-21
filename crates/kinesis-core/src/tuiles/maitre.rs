//! `master` : une ou plusieurs fenêtres maîtresses, et la pile des autres.

use serde::{Deserialize, Serialize};

use super::{Coin, Refus, Zone};
use crate::{Fenetre, Rect};

/// Où se tient la zone maîtresse.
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

    /// Son nom dans la configuration d'Hyprland.
    #[must_use]
    pub fn lire(nom: &str) -> Option<Self> {
        Some(match nom {
            "left" => Self::Gauche,
            "top" => Self::Haut,
            "right" => Self::Droite,
            "bottom" => Self::Bas,
            "center" => Self::Centre,
            _ => return None,
        })
    }

    /// La zone maîtresse est en haut ou en bas.
    fn couchee(self) -> bool {
        matches!(self, Self::Haut | Self::Bas)
    }
}

/// Ce que devient une nouvelle fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatutNouvelle {
    #[default]
    #[serde(rename = "slave")]
    Pile,
    #[serde(rename = "master")]
    Maitresse,
    /// Comme la fenêtre active.
    #[serde(rename = "inherit")]
    Heritee,
}

/// Où elle va dans la pile, par rapport à la fenêtre active.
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
    /// La part de la zone maîtresse, de 0 à 1.
    pub part: f64,
    pub nouvelle: StatutNouvelle,
    pub pres_de_l_active: VoisinageNouvelle,
    /// En haut de la pile plutôt qu'en bas.
    pub en_tete: bool,
    pub orientation: Orientation,
    /// Au centre seulement à partir de ce nombre de fenêtres dans la pile.
    pub pile_pour_centrer: usize,
    /// L'orientation en attendant.
    pub a_defaut_de_centre: Orientation,
    /// Centre sur l'écran, barres comprises.
    pub centre_sur_l_ecran: bool,
    pub redimension_fine: bool,
    /// Plusieurs maîtresses même s'il ne reste personne dans la pile.
    pub petites_parts: bool,
    /// Une fenêtre seule garde la place d'une maîtresse.
    pub garder_place: bool,
    /// Fermer une fenêtre active la maîtresse.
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

#[derive(Debug, Clone)]
struct Place {
    fenetre: Fenetre,
    maitresse: bool,
    /// La part de la zone maîtresse, si elle l'est.
    part: f64,
    /// Sa taille dans sa colonne ; 1 est la moyenne.
    poids: f64,
    tuile: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct Maitre {
    places: Vec<Place>,
    /// Choisie par un message ; sinon c'est celle des réglages.
    orientation: Option<Orientation>,
    /// D'où `focusmaster previous` est parti.
    precedente: Option<Fenetre>,
}

/// Combien de fenêtres de la pile vont à gauche et à droite du centre. Elles
/// alternent ; la première, donc l'éventuelle impaire, est du côté par défaut.
fn colonnes(pile: usize, droite_d_abord: bool) -> [usize; 2] {
    let grande = pile.div_ceil(2);
    if droite_d_abord {
        [pile - grande, grande]
    } else {
        [grande, pile - grande]
    }
}

/// Répartit une longueur entre des poids, comme Hyprland : au plus 90 % de ce
/// qui reste, et le reste à la dernière. En redimension fine, les poids sont
/// remis à l'échelle et gardés.
fn repartir(longueur: f64, poids: &mut [&mut f64], fine: bool) -> Vec<f64> {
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
    pub(super) fn tuiles(&self) -> Vec<(Fenetre, Rect)> {
        self.places.iter().map(|p| (p.fenetre, p.tuile)).collect()
    }

    pub(super) fn maitre(&self) -> Option<Fenetre> {
        self.premiere().map(|rang| self.places[rang].fenetre)
    }

    fn premiere(&self) -> Option<usize> {
        self.places.iter().position(|place| place.maitresse)
    }

    fn rang(&self, fenetre: Fenetre) -> Option<usize> {
        self.places.iter().position(|p| p.fenetre == fenetre)
    }

    fn maitresses(&self) -> usize {
        self.places.iter().filter(|place| place.maitresse).count()
    }

    fn orientation(&self, regles: &ReglesMaitre) -> Orientation {
        self.orientation.unwrap_or(regles.orientation)
    }

    pub(super) fn ouvrir(
        &mut self,
        fenetre: Fenetre,
        sur: Option<Fenetre>,
        nouvelle: bool,
        zone: &Zone,
        regles: &ReglesMaitre,
    ) {
        if self.rang(fenetre).is_some() {
            return;
        }
        let d_office = regles.nouvelle == StatutNouvelle::Maitresse;
        // Une fenêtre qui flottait est encore l'active quand elle revient : elle
        // n'est ni maîtresse, ni sa propre voisine.
        let revient = sur == Some(fenetre);
        let sur = sur.and_then(|sur| self.rang(sur));
        let pres = sur.filter(|rang| {
            let seule = self.maitresses() == 1 || regles.nouvelle == StatutNouvelle::Pile;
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
            None => !revient && self.premiere().is_some(),
        };
        let nombre = self.places.len() + 1;
        let maitresse = d_office
            || nombre == 1
            || (nombre > 2 && !nouvelle && maitresse_active)
            || (regles.nouvelle == StatutNouvelle::Heritee && maitresse_active);
        let mut part = regles.part;
        if maitresse {
            // Elle prend la place d'une maîtresse, et sa part.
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
        self.disposer(zone, regles);
    }

    pub(super) fn fermer(&mut self, fenetre: Fenetre, zone: &Zone, regles: &ReglesMaitre) {
        let Some(rang) = self.rang(fenetre) else {
            return;
        };
        let avant = self.maitresses();
        let fermee = self.places[rang].clone();
        if fermee.maitresse
            && (avant <= 1 || regles.petites_parts)
            && let Some(place) = self.places.iter_mut().find(|p| !p.maitresse)
        {
            place.maitresse = true;
            place.part = fermee.part;
        }
        self.places.remove(rang);
        if self.maitresses() == self.places.len()
            && avant > 1
            && let Some(place) = self.places.last_mut()
        {
            place.maitresse = false;
        }
        if let [seule] = self.places.as_mut_slice() {
            seule.maitresse = true;
        }
        self.disposer(zone, regles);
    }

    pub(super) fn echanger(&mut self, a: Fenetre, b: Fenetre) {
        if let (Some(ici), Some(la)) = (self.rang(a), self.rang(b)) {
            self.places[ici].fenetre = b;
            self.places[la].fenetre = a;
        }
    }

    pub(super) fn disposer(&mut self, zone: &Zone, regles: &ReglesMaitre) {
        let Some(premiere) = self.premiere() else {
            return;
        };
        let utile = zone.utile;
        let part = self.places[premiere].part;
        let maitresses = self.maitresses();
        let pile = self.places.len() - maitresses;
        let voulue = self.orientation(regles);
        let centre = voulue == Orientation::Centre && pile >= regles.pile_pour_centrer;
        let orientation = match voulue {
            Orientation::Centre if !centre => match regles.a_defaut_de_centre {
                Orientation::Centre => Orientation::Gauche,
                autre => autre,
            },
            autre => autre,
        };

        if self.places.len() == 1 && !centre {
            let l = utile.l * part;
            self.places[0].tuile = match orientation {
                _ if !regles.garder_place => utile,
                Orientation::Droite => Rect::new(utile.droite() - l, utile.y, l, utile.h),
                _ => Rect { l, ..utile },
            };
            return;
        }

        // La bande des maîtresses, et celles de la pile.
        let (bande, piles) = if orientation.couchee() {
            let h = if pile == 0 { utile.h } else { utile.h * part };
            let haut = Rect { h, ..utile };
            let bas = Rect::new(utile.x, utile.bas() - h, utile.l, h);
            let reste = Rect {
                h: utile.h - h,
                ..utile
            };
            if orientation == Orientation::Haut {
                (haut, vec![reste.decale(0.0, h)])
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
                    zone.ecran.droite() - zone.libre.droite(),
                ]
            } else {
                [0.0, 0.0]
            };
            let l = large * part;
            let cote = (large - l) / 2.0;
            let bande = Rect::new(utile.x - reserve_g + cote, utile.y, l, utile.h);
            let gauche = Rect {
                l: cote - reserve_g,
                ..utile
            };
            let droite = Rect::new(bande.droite(), utile.y, cote - reserve_d, utile.h);
            (bande, vec![gauche, droite])
        } else {
            let l = if pile == 0 { utile.l } else { utile.l * part };
            let reste = Rect {
                l: utile.l - l,
                ..utile
            };
            if orientation == Orientation::Droite {
                (
                    Rect::new(utile.droite() - l, utile.y, l, utile.h),
                    vec![reste],
                )
            } else {
                (Rect { l, ..utile }, vec![reste.decale(l, 0.0)])
            }
        };

        let fine = regles.redimension_fine;
        self.remplir(bande, orientation.couchee(), fine, |_, maitresse| maitresse);
        let droite_d_abord = usize::from(regles.a_defaut_de_centre == Orientation::Droite);
        let bandes = piles.len();
        for (colonne, rect) in piles.into_iter().enumerate() {
            self.remplir(rect, orientation.couchee(), fine, |rang, maitresse| {
                !maitresse && (bandes == 1 || (rang + droite_d_abord) % 2 == colonne)
            });
        }
    }

    /// Empile dans une bande les fenêtres choisies. `choisir` reçoit le rang de
    /// chacune parmi ses pareilles, et si elle est maîtresse.
    fn remplir(
        &mut self,
        bande: Rect,
        couchee: bool,
        fine: bool,
        choisir: impl Fn(usize, bool) -> bool,
    ) {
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
        let tailles = repartir(longueur, &mut poids, fine);
        let mut debut = 0.0;
        for (place, taille) in choisies.into_iter().zip(tailles) {
            place.tuile = if couchee {
                Rect::new(bande.x + debut, bande.y, taille, bande.h)
            } else {
                Rect::new(bande.x, bande.y + debut, bande.l, taille)
            };
            debut += taille;
        }
    }

    pub(super) fn redimensionner(
        &mut self,
        fenetre: Fenetre,
        (dx, dy): (f64, f64),
        coin: Option<Coin>,
        zone: &Zone,
        regles: &ReglesMaitre,
    ) {
        let Some(rang) = self.rang(fenetre) else {
            return;
        };
        let maitresses = self.maitresses();
        let pile = self.places.len() - maitresses;
        let orientation = self.orientation(regles);
        let centre = orientation == Orientation::Centre && pile >= regles.pile_pour_centrer;
        if self.places.len() == 1 && !centre {
            return;
        }
        let place = self.places[rang].clone();
        let [a_gauche, en_haut, a_droite, en_bas] = place.tuile.bords_colles(&zone.libre);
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
        for place in self.places.iter_mut().filter(|place| place.maitresse) {
            place.part = (place.part + delta).clamp(0.05, 0.95);
        }

        // Le long de la colonne.
        let couchee = orientation.couchee();
        let etendue = if couchee { zone.libre.l } else { zone.libre.h };
        let delta = if couchee { dx } else { dy };
        let rang_de_pile = self.places[..rang].iter().filter(|p| !p.maitresse).count();
        let droite_d_abord = regles.a_defaut_de_centre == Orientation::Droite;
        let dans_la_colonne = if place.maitresse {
            maitresses
        } else if orientation == Orientation::Centre {
            let a_gauche = (rang_de_pile % 2 == 0) != droite_d_abord;
            colonnes(pile, droite_d_abord)[usize::from(!a_gauche)]
        } else {
            pile
        };
        if delta != 0.0 && dans_la_colonne > 1 {
            let moyenne = etendue / dans_la_colonne as f64;
            if regles.redimension_fine {
                let vers_l_avant = if couchee {
                    (tire_gauche || a_droite) && !a_gauche
                } else {
                    (tire_haut || en_bas) && !en_haut
                };
                self.tirer(rang, delta, vers_l_avant, couchee, orientation, moyenne);
            } else {
                let poids = &mut self.places[rang].poids;
                *poids = (*poids + delta / moyenne).clamp(0.05, 1.95);
            }
        }
        self.disposer(zone, regles);
    }

    /// Donne à une fenêtre ce qu'elle prend aux suivantes de sa colonne, ou aux
    /// précédentes, sans en réduire une à moins du cinquième de la moyenne.
    fn tirer(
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
            // Une sur deux est de l'autre côté du centre.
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
        // Des bornes croisées arrivent quand tout est déjà au minimum.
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

    /// La suivante ou la précédente, maîtresses puis pile.
    fn apres(&self, fenetre: Fenetre, suivante: bool, boucle: bool) -> Option<Fenetre> {
        let ici = self.rang(fenetre)?;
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

    pub(super) fn message(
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
        let active = active.filter(|f| self.rang(*f).is_some());
        let pile = |maitre: &Self| {
            let place = maitre.places.iter().find(|place| !place.maitresse);
            place.map(|place| place.fenetre)
        };
        let mut a_activer = None;
        match mot {
            "swapwithmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                let maitre = self.maitre().ok_or(Refus::Etat("aucune maîtresse"))?;
                if maitre != active {
                    self.echanger(active, maitre);
                    a_activer = Some(if argument == "child" { maitre } else { active });
                } else if !arguments.contains(&"ignoremaster")
                    && let Some(autre) = pile(self)
                {
                    self.echanger(autre, maitre);
                    a_activer = Some(if argument == "master" { autre } else { maitre });
                }
            }
            "focusmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                let maitre = self.maitre().ok_or(Refus::Etat("aucune maîtresse"))?;
                if maitre != active {
                    if argument == "previous" {
                        self.precedente = Some(active);
                    }
                    return Ok(Some(maitre));
                }
                let precedente = self
                    .precedente
                    .filter(|f| argument == "previous" && *f != active && self.rang(*f).is_some());
                return Ok(if argument == "master" {
                    None
                } else {
                    precedente.or_else(|| pile(self))
                });
            }
            "cyclenext" | "cycleprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                return Ok(self.apres(active, mot == "cyclenext", boucle));
            }
            "swapnext" | "swapprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if let Some(autre) = self.apres(active, mot == "swapnext", boucle) {
                    self.echanger(active, autre);
                    a_activer = Some(active);
                }
            }
            "addmaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if self.maitresses() + 2 > self.places.len() && !regles.petites_parts {
                    return Err(Refus::Etat("il ne resterait personne dans la pile"));
                }
                let rang = self.rang(active).filter(|r| !self.places[*r].maitresse);
                let rang = rang.or_else(|| self.places.iter().position(|p| !p.maitresse));
                if let Some(rang) = rang {
                    self.places[rang].maitresse = true;
                }
            }
            "removemaster" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                if self.maitresses() < 2 {
                    return Err(Refus::Etat("une seule maîtresse"));
                }
                let rang = self.rang(active).filter(|r| self.places[*r].maitresse);
                let rang = rang.or_else(|| self.places.iter().rposition(|p| p.maitresse));
                if let Some(rang) = rang {
                    self.places[rang].maitresse = false;
                }
            }
            "orientationnext" | "orientationprev" | "orientationcycle" => {
                let nommees: Vec<_> = arguments
                    .iter()
                    .filter_map(|nom| Orientation::lire(nom))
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
                let premiere = self.premiere().ok_or(Refus::Etat("aucune maîtresse"))?;
                let place = &mut self.places[premiere];
                let part = if exacte { part } else { place.part + part };
                place.part = part.clamp(0.05, 0.95);
            }
            "rollnext" | "rollprev" => {
                let active = active.ok_or(SANS_ACTIVE)?;
                a_activer = self.rouler(active, mot == "rollnext");
            }
            _ => {
                let nom = mot.strip_prefix("orientation").unwrap_or("");
                let orientation = Orientation::lire(nom);
                self.orientation = Some(orientation.ok_or(Refus::Inconnu(mot.to_owned()))?);
            }
        }
        self.disposer(zone, regles);
        Ok(a_activer)
    }

    /// Fait tourner la pile : la première de la pile, ou la dernière, devient
    /// maîtresse, et l'ancienne maîtresse va à l'autre bout.
    fn rouler(&mut self, active: Fenetre, suivante: bool) -> Option<Fenetre> {
        let ici = self.rang(active)?;
        let ancienne = if self.places[ici].maitresse {
            ici
        } else {
            self.premiere()?
        };
        let nouvelle = if suivante {
            self.places.iter().position(|place| !place.maitresse)?
        } else {
            self.places.iter().rposition(|place| !place.maitresse)?
        };
        self.places[nouvelle].maitresse = true;
        self.places[ancienne].maitresse = false;
        let fenetre = self.places[nouvelle].fenetre;
        // La nouvelle prend le rang de l'ancienne.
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
