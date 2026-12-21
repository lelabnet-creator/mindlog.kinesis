//! Un écran virtuel : ses fenêtres, rangées, flottantes ou en plein écran.

use std::collections::HashMap;

use crate::tuiles::{Coin, Refus, Regles, Tuiles, Zone};
use crate::voisinage::{Candidate, voisine};
use crate::{Fenetre, Marges, Point, Rect, Sens};

/// Une flottante qu'on tire ne disparaît pas : c'est le minimum d'Hyprland.
const MINIMUM: f64 = 20.0;

/// Comment une fenêtre couvre son écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plein {
    /// Tout l'écran, sans bordure.
    Entier,
    /// Ce que les barres laissent, avec sa bordure ; et l'écart autour des
    /// tuiles si elle en est une.
    Maximise,
}

/// L'état d'une fenêtre sur son écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Rangee,
    Flottante,
    Pleine(Plein),
}

/// Une fenêtre et sa place, sans la bordure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub fenetre: Fenetre,
    pub boite: Rect,
    pub etat: Etat,
    /// Cachée par une fenêtre en plein écran.
    pub cachee: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Ecran {
    zone: Zone,
    tuiles: Tuiles,
    /// De la plus basse à la plus haute.
    flottantes: Vec<(Fenetre, Rect)>,
    pleine: Option<(Fenetre, Plein)>,
    /// Les flottantes ouvertes par-dessus la pleine : elles restent visibles.
    dessus: Vec<Fenetre>,
    /// De la plus ancienne active à celle qui l'est.
    recentes: Vec<Fenetre>,
    /// Celles qui n'ont pas le clavier : pour toujours, ou tant qu'on ne le
    /// leur donne pas.
    muettes: HashMap<Fenetre, bool>,
    /// Ce que mesurait une fenêtre la dernière fois qu'elle flottait.
    mesures: HashMap<Fenetre, (f64, f64)>,
}

impl Ecran {
    #[must_use]
    pub fn new(ecran: Rect, reserve: Marges, regles: &Regles) -> Self {
        Self {
            zone: Zone::new(ecran, reserve, regles),
            tuiles: Tuiles::new(regles.rangement),
            ..Self::default()
        }
    }

    /// Refait la place, après un changement d'écran, de barres ou de réglages.
    pub fn disposer(&mut self, ecran: Rect, reserve: Marges, regles: &Regles) {
        self.zone = Zone::new(ecran, reserve, regles);
        self.tuiles.ranger(&self.zone, regles);
    }

    #[must_use]
    pub fn vide(&self) -> bool {
        self.recentes.is_empty()
    }

    /// Combien de fenêtres sont rangées, et combien flottent ; toutes, ou
    /// celles qu'un plein écran ne cache pas.
    #[must_use]
    pub fn nombres(&self, visibles: bool) -> (usize, usize) {
        let Some((pleine, _)) = self.pleine.filter(|_| visibles) else {
            return (self.tuiles.tuiles().len(), self.flottantes.len());
        };
        let flotte = usize::from(self.flotte(pleine));
        (1 - flotte, self.dessus.len() + flotte)
    }

    /// La tuile que partagerait une nouvelle fenêtre : celle de l'active, ou
    /// toute la place.
    fn a_partager(&self) -> Option<Rect> {
        self.tuiles.tuile(self.active()?)
    }

    #[must_use]
    pub fn contient(&self, fenetre: Fenetre) -> bool {
        self.recentes.contains(&fenetre)
    }

    /// La fenêtre qui a le clavier quand l'écran l'a.
    #[must_use]
    pub fn active(&self) -> Option<Fenetre> {
        let parlantes = self.recentes.iter().rev();
        parlantes.copied().find(|f| !self.muettes.contains_key(f))
    }

    /// Prive une fenêtre du clavier, à jamais ou jusqu'à ce qu'on l'active.
    pub(crate) fn taire(&mut self, fenetre: Fenetre, a_jamais: Option<bool>) {
        match a_jamais {
            Some(a_jamais) => {
                self.muettes.insert(fenetre, a_jamais);
            }
            None => {
                self.muettes.remove(&fenetre);
            }
        }
    }

    #[must_use]
    pub fn flotte(&self, fenetre: Fenetre) -> bool {
        self.flottantes.iter().any(|(f, _)| *f == fenetre)
    }

    #[must_use]
    pub fn pleine(&self) -> Option<(Fenetre, Plein)> {
        self.pleine
    }

    pub fn activer(&mut self, fenetre: Fenetre) {
        if !self.contient(fenetre) || self.muettes.get(&fenetre) == Some(&true) {
            return;
        }
        self.muettes.remove(&fenetre);
        self.recentes.retain(|f| *f != fenetre);
        self.recentes.push(fenetre);
    }

    #[must_use]
    pub fn flottante(&self, fenetre: Fenetre) -> Option<Rect> {
        let trouvee = self.flottantes.iter().find(|(f, _)| *f == fenetre);
        trouvee.map(|(_, boite)| *boite)
    }

    pub(crate) fn caler(&mut self, fenetre: Fenetre, boite: Rect) {
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == fenetre) {
            self.flottantes[rang].1 = boite;
        }
    }

    /// Fait voir une fenêtre qu'un plein écran cache : une flottante passe
    /// au-dessus, une tuile y met fin.
    pub(crate) fn montrer(&mut self, fenetre: Fenetre) {
        let Some((pleine, _)) = self.pleine.filter(|_| self.contient(fenetre)) else {
            return;
        };
        if pleine == fenetre {
            // Rien ne la cache.
        } else if !self.flotte(fenetre) {
            self.pleine = None;
        } else if !self.dessus.contains(&fenetre) {
            self.dessus.push(fenetre);
        }
    }

    /// Remonte une flottante au-dessus des autres.
    pub fn lever(&mut self, fenetre: Fenetre) {
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == fenetre) {
            let flottante = self.flottantes.remove(rang);
            self.flottantes.push(flottante);
        }
    }

    /// Ouvre une fenêtre rangée. `souris` choisit son côté.
    pub fn ouvrir(&mut self, fenetre: Fenetre, souris: Point, regles: &Regles) {
        if self.contient(fenetre) {
            return;
        }
        let sur = self.active().filter(|active| !self.flotte(*active));
        self.pleine = None;
        self.tuiles.ouvrir(fenetre, sur, souris, &self.zone, regles);
        self.recentes.push(fenetre);
    }

    /// Ce que partagerait une nouvelle fenêtre, puis la part qu'elle en aurait,
    /// écarts et bordure compris.
    pub(crate) fn part(&self, fenetre: Fenetre, souris: Point, regles: &Regles) -> (Rect, Rect) {
        let Some(avant) = self.a_partager() else {
            return (self.zone.utile, self.zone.utile);
        };
        let mut essai = self.clone();
        essai.ouvrir(fenetre, souris, regles);
        (avant, essai.tuiles.tuile(fenetre).unwrap_or(avant))
    }

    /// Ouvre une fenêtre flottante, au milieu de l'écran.
    pub fn ouvrir_flottante(&mut self, fenetre: Fenetre, taille: (f64, f64), regles: &Regles) {
        self.ouvrir_autour(fenetre, taille, self.zone.libre.milieu(), regles);
    }

    /// Ouvre un dialogue, au milieu de son parent.
    pub fn ouvrir_sur(
        &mut self,
        fenetre: Fenetre,
        parent: Fenetre,
        taille: (f64, f64),
        regles: &Regles,
    ) {
        let poses = self.poses(regles);
        let parent = poses.iter().find(|pose| pose.fenetre == parent);
        let milieu = parent.map_or(self.zone.libre, |pose| pose.boite).milieu();
        self.ouvrir_autour(fenetre, taille, milieu, regles);
    }

    fn ouvrir_autour(
        &mut self,
        fenetre: Fenetre,
        (l, h): (f64, f64),
        milieu: Point,
        regles: &Regles,
    ) {
        if self.contient(fenetre) {
            return;
        }
        let boite = Rect::autour(milieu, l, h).dans(&self.zone.libre.sans(regles.bordure.into()));
        self.flottantes.push((fenetre, boite));
        if self.pleine.is_some() {
            self.dessus.push(fenetre);
        }
        self.recentes.push(fenetre);
    }

    /// Ferme une fenêtre. Si elle était active, une autre le devient.
    pub fn fermer(&mut self, fenetre: Fenetre, regles: &Regles) {
        if !self.contient(fenetre) {
            return;
        }
        let etait_active = self.active() == Some(fenetre);
        self.recentes.retain(|f| *f != fenetre);
        self.dessus.retain(|f| *f != fenetre);
        self.mesures.remove(&fenetre);
        self.muettes.remove(&fenetre);
        if self.pleine.is_some_and(|(f, _)| f == fenetre) {
            self.pleine = None;
        }
        if self.flotte(fenetre) {
            self.flottantes.retain(|(f, _)| *f != fenetre);
            return;
        }
        let tuile = self.tuiles.tuile(fenetre).unwrap_or_default();
        self.tuiles.fermer(fenetre, &self.zone, regles);
        if etait_active && let Some(suivante) = self.tuiles.suivante(&tuile, regles) {
            self.activer(suivante);
        }
    }

    /// Retire une fenêtre qui part ailleurs. Rend sa boîte si elle flottait.
    pub(crate) fn detacher(&mut self, fenetre: Fenetre, regles: &Regles) -> Option<Rect> {
        let flottante = self.flottantes.iter().find(|(f, _)| *f == fenetre);
        let boite = flottante.map(|(_, boite)| *boite);
        self.fermer(fenetre, regles);
        boite
    }

    /// Reçoit une fenêtre venue d'ailleurs, dans sa boîte si elle flottait, au
    /// plus près de `vers` sinon. Elle devient l'active.
    pub(crate) fn accueillir(
        &mut self,
        fenetre: Fenetre,
        boite: Option<Rect>,
        vers: Point,
        regles: &Regles,
    ) {
        self.pleine = None;
        self.recentes.push(fenetre);
        match boite {
            Some(boite) => self.flottantes.push((fenetre, boite)),
            None => {
                self.tuiles
                    .accueillir(fenetre, None, vers, Some(vers), &self.zone, regles);
            }
        }
    }

    /// La fenêtre que l'on rencontre en entrant dans l'écran par ce bord, ou la
    /// dernière active.
    pub(crate) fn premiere(&self, sens: Sens) -> Option<Fenetre> {
        let bord = self.entree(sens);
        let candidates = self.candidates(None);
        voisine(&bord, false, sens, &candidates).or(self.active())
    }

    /// Le milieu du bord par lequel on entre.
    pub(crate) fn seuil(&self, sens: Sens) -> Point {
        self.entree(sens).milieu()
    }

    /// La boîte d'une fenêtre pour qui cherche sa voisine.
    fn boite(&self, fenetre: Fenetre) -> Option<Rect> {
        if self.pleine.is_some_and(|(f, _)| f == fenetre) {
            return Some(self.zone.ecran);
        }
        Some(self.zone.etendre(&self.place(fenetre)?))
    }

    /// Sa tuile, ou sa boîte si elle flotte.
    fn place(&self, fenetre: Fenetre) -> Option<Rect> {
        let flottante = self.flottantes.iter().find(|(f, _)| *f == fenetre);
        flottante
            .map(|(_, boite)| *boite)
            .or_else(|| self.tuiles.tuile(fenetre))
    }

    /// La fenêtre atteinte depuis l'active dans ce sens, sans quitter l'écran.
    #[must_use]
    pub fn voisine(&self, sens: Sens) -> Option<Fenetre> {
        self.depuis(&self.boite(self.active()?)?, sens)
    }

    /// La fenêtre du bord opposé : celle où l'on arrive en faisant le tour.
    /// Aucune si l'active va déjà d'un bord à l'autre.
    #[must_use]
    pub fn de_l_autre_bord(&self, sens: Sens) -> Option<Fenetre> {
        let active = self.place(self.active()?)?;
        let [gauche, haut, droite, bas] = active.bords_colles(&self.zone.ecran);
        let traverse = if sens.vertical() {
            haut && bas
        } else {
            gauche && droite
        };
        if traverse {
            return None;
        }
        self.depuis(&self.entree(sens), sens)
    }

    /// Le bord par lequel on entre dans l'écran en allant dans ce sens.
    fn entree(&self, sens: Sens) -> Rect {
        let e = self.zone.ecran;
        match sens {
            Sens::Gauche => Rect::new(e.droite(), e.y, 1.0, e.h),
            Sens::Droite => Rect::new(e.x - 1.0, e.y, 1.0, e.h),
            Sens::Haut => Rect::new(e.x, e.bas(), e.l, 1.0),
            Sens::Bas => Rect::new(e.x, e.y - 1.0, e.l, 1.0),
        }
    }

    fn depuis(&self, depart: &Rect, sens: Sens) -> Option<Fenetre> {
        let active = self.active()?;
        if self.pleine.is_some() {
            return None;
        }
        voisine(
            depart,
            self.flotte(active),
            sens,
            &self.candidates(Some(active)),
        )
    }

    fn candidates(&self, sauf: Option<Fenetre>) -> Vec<Candidate> {
        self.recentes
            .iter()
            .enumerate()
            .filter(|(_, fenetre)| Some(**fenetre) != sauf)
            .filter(|(_, fenetre)| self.muettes.get(fenetre) != Some(&true))
            .filter_map(|(recence, fenetre)| {
                Some(Candidate {
                    fenetre: *fenetre,
                    boite: self.boite(*fenetre)?,
                    flottante: self.flotte(*fenetre),
                    recence,
                })
            })
            .collect()
    }

    /// Déplace l'active dans ce sens : une tuile change de place, une flottante
    /// va contre le bord. Faux si une fenêtre en plein écran l'interdit.
    pub fn deplacer(&mut self, sens: Sens, regles: &Regles) -> bool {
        let Some(active) = self.active() else {
            return false;
        };
        if self.pleine.is_some_and(|(f, _)| f == active) {
            return false;
        }
        if let Some((_, boite)) = self.flottantes.iter_mut().find(|(f, _)| *f == active) {
            let libre = self.zone.libre.sans(regles.bordure.into());
            match sens {
                Sens::Gauche => boite.x = libre.x,
                Sens::Droite => boite.x = libre.droite() - boite.l,
                Sens::Haut => boite.y = libre.y,
                Sens::Bas => boite.y = libre.bas() - boite.h,
            }
            return true;
        }
        let voisine = self.voisine(sens);
        self.tuiles
            .deplacer(active, sens, voisine, &self.zone, regles);
        true
    }

    /// Vrai si l'active ne peut plus aller plus loin dans ce sens.
    pub(crate) fn au_bord(&self, sens: Sens, regles: &Regles) -> bool {
        let Some(active) = self.active() else {
            return false;
        };
        if !self.flotte(active) {
            return self.voisine(sens).is_none();
        }
        let libre = self.zone.libre.sans(regles.bordure.into());
        self.place(active).is_some_and(|boite| match sens {
            Sens::Gauche => boite.x <= libre.x,
            Sens::Droite => boite.droite() >= libre.droite(),
            Sens::Haut => boite.y <= libre.y,
            Sens::Bas => boite.bas() >= libre.bas(),
        })
    }

    /// Échange l'active avec sa voisine de ce côté.
    pub fn echanger(&mut self, sens: Sens, regles: &Regles) -> bool {
        match self.voisine(sens) {
            Some(autre) => self.echanger_avec(autre, regles),
            None => false,
        }
    }

    /// Échange l'active et cette fenêtre.
    pub(crate) fn echanger_avec(&mut self, autre: Fenetre, regles: &Regles) -> bool {
        let Some(active) = self
            .active()
            .filter(|a| *a != autre && self.contient(autre))
        else {
            return false;
        };
        if self.flotte(active) != self.flotte(autre) {
            return false;
        }
        let rang = |f| self.flottantes.iter().position(|(g, _)| *g == f);
        if let (Some(ici), Some(la)) = (rang(active), rang(autre)) {
            let boite = self.flottantes[ici].1;
            self.flottantes[ici].1 = self.flottantes[la].1;
            self.flottantes[la].1 = boite;
        } else {
            self.tuiles.echanger(active, autre, &self.zone, regles);
        }
        true
    }

    /// Agrandit l'active de `dx` et `dy` pixels, en tirant ce coin.
    pub fn redimensionner(&mut self, (dx, dy): (f64, f64), coin: Option<Coin>, regles: &Regles) {
        let Some(active) = self.active() else {
            return;
        };
        if self.pleine.is_some_and(|(f, _)| f == active) {
            return;
        }
        if let Some((_, boite)) = self.flottantes.iter_mut().find(|(f, _)| *f == active) {
            *boite = match coin {
                None => Rect::autour(boite.milieu(), boite.l + dx, boite.h + dy),
                // Le coin opposé ne bouge pas.
                Some(coin) => {
                    let tirer = |debut: f64, longueur: f64, d: f64, au_debut: bool| {
                        let voulue = (longueur + if au_debut { -d } else { d }).max(MINIMUM);
                        let debut = if au_debut {
                            debut + longueur - voulue
                        } else {
                            debut
                        };
                        (debut, voulue)
                    };
                    let (x, l) = tirer(boite.x, boite.l, dx, coin.gauche);
                    let (y, h) = tirer(boite.y, boite.h, dy, coin.haut);
                    Rect::new(x, y, l, h)
                }
            };
            return;
        }
        self.tuiles
            .redimensionner(active, (dx, dy), coin, &self.zone, regles);
    }

    /// Pousse l'active de `dx` et `dy` pixels, si elle flotte.
    pub fn pousser(&mut self, (dx, dy): (f64, f64)) {
        let active = self.active();
        if let Some((_, boite)) = self.flottantes.iter_mut().find(|(f, _)| Some(*f) == active) {
            *boite = boite.decale(dx, dy);
        }
    }

    /// Fait flotter l'active, ou la range. `voulue` est la taille qu'elle
    /// demande, si elle n'a jamais flotté.
    pub fn flotter(&mut self, voulue: (f64, f64), souris: Point, regles: &Regles) {
        let Some(active) = self.active() else {
            return;
        };
        let pleine = self.pleine.take_if(|(f, _)| *f == active);
        if let Some(rang) = self.flottantes.iter().position(|(f, _)| *f == active) {
            let (_, boite) = self.flottantes.remove(rang);
            self.mesures.insert(active, (boite.l, boite.h));
            self.tuiles
                .accueillir(active, Some(active), souris, None, &self.zone, regles);
        } else if let Some(tuile) = self.tuiles.tuile(active) {
            self.tuiles.fermer(active, &self.zone, regles);
            let (mut l, mut h) = self.mesures.get(&active).copied().unwrap_or(voulue);
            // Sinon le changement ne se verrait pas.
            if (l - tuile.l).abs() < 5.0 && (h - tuile.h).abs() < 5.0 {
                (l, h) = (l + 10.0, h + 10.0);
            }
            self.flottantes
                .push((active, Rect::autour(tuile.milieu(), l, h)));
        }
        self.pleine = self.pleine.or(pleine);
    }

    /// Met l'active en plein écran, ou l'en sort si elle l'est déjà ainsi.
    pub fn remplir(&mut self, plein: Plein) {
        if let Some(active) = self.active() {
            let deja = self.pleine == Some((active, plein));
            self.pleine = (!deja).then_some((active, plein));
            self.dessus.clear();
        }
    }

    /// Couvre l'écran avec une fenêtre, ou cesse si `plein` est absent.
    pub(crate) fn couvrir(&mut self, fenetre: Fenetre, plein: Option<Plein>) {
        match plein {
            Some(plein) if self.contient(fenetre) => {
                self.pleine = Some((fenetre, plein));
                self.dessus.clear();
            }
            _ => {
                self.pleine.take_if(|(f, _)| *f == fenetre);
            }
        }
    }

    /// Suit la taille qu'une flottante s'est donnée, sans bouger son milieu ni
    /// la pousser hors de l'écran.
    pub(crate) fn mesurer(&mut self, fenetre: Fenetre, (l, h): (f64, f64), regles: &Regles) {
        let cadre = self.zone.libre.sans(regles.bordure.into());
        if let Some((_, boite)) = self.flottantes.iter_mut().find(|(f, _)| *f == fenetre) {
            let entiere = *boite == boite.dans(&cadre);
            *boite = Rect::autour(boite.milieu(), l, h);
            if entiere {
                *boite = boite.dans(&cadre);
            }
        }
    }

    /// Remet une flottante au milieu de l'écran.
    pub fn centrer(&mut self) {
        let active = self.active();
        if let Some((_, boite)) = self.flottantes.iter_mut().find(|(f, _)| Some(*f) == active) {
            *boite = Rect::autour(self.zone.libre.milieu(), boite.l, boite.h);
        }
    }

    /// Un message `hl.dsp.layout`.
    pub fn message(&mut self, message: &str, regles: &Regles) -> Result<(), Refus> {
        let active = self.active();
        let a_activer = self.tuiles.message(active, message, &self.zone, regles)?;
        if let Some(fenetre) = a_activer {
            self.activer(fenetre);
        }
        Ok(())
    }

    /// Les fenêtres et leur place, de la plus basse à la plus haute.
    #[must_use]
    pub fn poses(&self, regles: &Regles) -> Vec<Pose> {
        let rangees = self.tuiles.tuiles().into_iter().map(|(fenetre, tuile)| {
            let boite = regles.contenu(&tuile, &self.zone);
            (fenetre, boite, Etat::Rangee)
        });
        let flottantes = self
            .flottantes
            .iter()
            .map(|(fenetre, boite)| (*fenetre, boite.au_pixel(), Etat::Flottante));
        let mut poses: Vec<_> = rangees
            .chain(flottantes)
            .map(|(fenetre, boite, etat)| Pose {
                fenetre,
                boite,
                etat,
                cachee: self.pleine.is_some() && !self.dessus.contains(&fenetre),
            })
            .collect();
        if let Some((pleine, plein)) = self.pleine
            && let Some(rang) = poses.iter().position(|pose| pose.fenetre == pleine)
        {
            let mut pose = poses.remove(rang);
            pose.etat = Etat::Pleine(plein);
            pose.cachee = false;
            pose.boite = match plein {
                Plein::Entier => self.zone.ecran,
                Plein::Maximise if self.flotte(pleine) => {
                    self.zone.libre.sans(regles.bordure.into())
                }
                Plein::Maximise => self.zone.utile.sans(regles.bordure.into()),
            };
            // Sous celles ouvertes par-dessus, au-dessus de toutes les autres.
            let rang = poses.iter().position(|pose| !pose.cachee);
            poses.insert(rang.unwrap_or(poses.len()), pose);
            poses.sort_by_key(|pose| !pose.cachee);
        }
        poses
    }
}
