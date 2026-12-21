//! Tous les écrans virtuels, posés sur le plan.
//!
//! Chaque écran a un numéro et une case. Rien d'automatique ne lui fait changer
//! de case : ni une fenêtre qui s'ouvre, ni un écran qui se vide. On retrouve
//! toujours les choses où on les a laissées.

use std::collections::{BTreeMap, BTreeSet};

use crate::tuiles::{Coin, Refus, Regles};
use crate::{Case, Ecran, Etat, Fenetre, Marges, Plan, Plein, Point, Pose, Rect, Sens};

/// Le numéro d'un écran virtuel, celui de l'espace de travail pour Hyprland.
pub type Numero = u32;

/// Une fenêtre à sa place sur le plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posee {
    /// Son écran ; aucun si elle est épinglée, car elle suit la vue.
    pub ecran: Option<Numero>,
    pub pose: Pose,
}

#[derive(Debug, Clone)]
struct Lieu {
    case: Case,
    ecran: Ecran,
    /// Ses réglages, s'il en a d'autres que ceux de tous.
    regles: Option<Regles>,
}

/// Ce qu'il faut remettre après un geste sur une fenêtre qui n'est pas l'active.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Visee {
    fenetre: Fenetre,
    actif: Numero,
    epinglee: Option<Fenetre>,
    /// L'écran de la fenêtre visée, et celle qu'il avait pour active.
    dans: Option<(Numero, Option<Fenetre>)>,
}

#[derive(Debug, Clone)]
pub struct Monde {
    plan: Plan,
    reserve: Marges,
    regles: Regles,
    lieux: BTreeMap<Numero, Lieu>,
    actif: Numero,
    /// Les flottantes épinglées à la vue, dans ses coordonnées.
    epinglees: Vec<(Fenetre, Rect)>,
    /// Les épinglées qui n'ont jamais le clavier.
    muettes: BTreeSet<Fenetre>,
    /// Celle des épinglées qui a le clavier, s'il n'est pas à l'écran actif.
    epinglee_active: Option<Fenetre>,
}

impl Monde {
    /// Un plan qui porte un seul écran, le numéro 1, dans la case d'origine.
    #[must_use]
    pub fn new(plan: Plan, regles: Regles) -> Self {
        let mut monde = Self {
            plan,
            reserve: Marges::default(),
            regles,
            lieux: BTreeMap::new(),
            actif: 1,
            epinglees: Vec::new(),
            muettes: BTreeSet::new(),
            epinglee_active: None,
        };
        monde.poser(1, Case::default());
        monde
    }

    fn poser(&mut self, numero: Numero, case: Case) {
        let ecran = Ecran::new(self.cadre(), self.reserve, &self.regles);
        let lieu = Lieu {
            case,
            ecran,
            regles: None,
        };
        self.lieux.insert(numero, lieu);
    }

    /// Un écran, dans ses propres coordonnées.
    fn cadre(&self) -> Rect {
        Rect::new(0.0, 0.0, self.plan.largeur, self.plan.hauteur)
    }

    #[must_use]
    pub fn plan(&self) -> Plan {
        self.plan
    }

    #[must_use]
    pub fn regles(&self) -> &Regles {
        &self.regles
    }

    /// Les réglages de cet écran.
    #[must_use]
    pub fn regles_de(&self, numero: Numero) -> &Regles {
        let siens = self.lieux.get(&numero).and_then(|l| l.regles.as_ref());
        siens.unwrap_or(&self.regles)
    }

    /// Donne à un écran ses propres réglages ; aucun, il reprend ceux de tous.
    pub fn particulariser(&mut self, numero: Numero, regles: Option<Regles>) {
        let (cadre, reserve) = (self.cadre(), self.reserve);
        if let Some(lieu) = self.lieux.get_mut(&numero)
            && lieu.regles != regles
        {
            lieu.regles = regles;
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.disposer(cadre, reserve, regles);
        }
    }

    /// Change la taille des cases, la place des barres ou les réglages. Les
    /// écrans gardent leur case.
    pub fn regler(&mut self, plan: Plan, reserve: Marges, regles: Regles) {
        (self.plan, self.reserve, self.regles) = (plan, reserve, regles);
        let cadre = self.cadre();
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.disposer(cadre, reserve, regles);
        }
    }

    /// Le numéro de l'écran actif.
    #[must_use]
    pub fn actif(&self) -> Numero {
        self.actif
    }

    #[must_use]
    pub fn ecran(&self, numero: Numero) -> Option<&Ecran> {
        self.lieux.get(&numero).map(|lieu| &lieu.ecran)
    }

    /// Les écrans et leur case, par numéro.
    pub fn ecrans(&self) -> impl Iterator<Item = (Numero, Case, &Ecran)> {
        self.lieux
            .iter()
            .map(|(numero, lieu)| (*numero, lieu.case, &lieu.ecran))
    }

    #[must_use]
    pub fn case(&self, numero: Numero) -> Option<Case> {
        self.lieux.get(&numero).map(|lieu| lieu.case)
    }

    #[must_use]
    pub fn a(&self, case: Case) -> Option<Numero> {
        self.ecrans().find(|e| e.1 == case).map(|e| e.0)
    }

    /// L'écran où se trouve une fenêtre, sauf si elle est épinglée.
    #[must_use]
    pub fn ou(&self, fenetre: Fenetre) -> Option<Numero> {
        self.ecrans().find(|e| e.2.contient(fenetre)).map(|e| e.0)
    }

    /// La fenêtre qui a le clavier.
    #[must_use]
    pub fn active(&self) -> Option<Fenetre> {
        self.epinglee_active
            .or_else(|| self.ecran(self.actif)?.active())
    }

    fn courant(&mut self) -> (&mut Ecran, &Regles) {
        // L'écran actif existe toujours : aucun retrait ne le vise.
        let lieu = self.lieux.entry(self.actif).or_insert_with(|| Lieu {
            case: Case::default(),
            ecran: Ecran::default(),
            regles: None,
        });
        (
            &mut lieu.ecran,
            lieu.regles.as_ref().unwrap_or(&self.regles),
        )
    }

    /// Va à un écran, et le crée s'il n'existe pas : à droite de l'actif, dans
    /// la première case libre.
    pub fn aller(&mut self, numero: Numero) {
        self.preparer(numero);
        self.actif = numero;
        let avant = self.epinglee_active.take();
        if self.active().is_none() {
            // Dans un écran vide, il ne reste qu'elles : celle qui l'avait
            // garde le clavier.
            let mut epinglees = self.epinglees.iter().rev().map(|(f, _)| *f);
            let autre = || epinglees.find(|f| !self.muettes.contains(f));
            self.epinglee_active = avant.or_else(autre);
        }
    }

    /// Crée cet écran s'il n'existe pas, sans y aller.
    pub fn preparer(&mut self, numero: Numero) {
        if !self.lieux.contains_key(&numero) {
            let mut case = self.case(self.actif).unwrap_or_default();
            while self.a(case).is_some() {
                case = case.voisine(1, 0);
            }
            self.poser(numero, case);
        }
    }

    /// Fait ces gestes dans un autre écran, sans y aller.
    pub fn ailleurs(&mut self, numero: Numero, gestes: impl FnOnce(&mut Self)) {
        self.preparer(numero);
        let ici = (self.actif, self.epinglee_active.take());
        self.actif = numero;
        let avant = self.courant().0.active();
        gestes(self);
        // Ce qui s'y ouvre en silence n'y prend pas non plus le clavier.
        if let Some(avant) = avant {
            self.courant().0.activer(avant);
        }
        (self.actif, self.epinglee_active) = ici;
    }

    /// Fait comme si cette fenêtre était l'active, le temps de quelques gestes.
    /// Rien, si elle n'est nulle part.
    pub fn viser(&mut self, fenetre: Fenetre) -> Option<Visee> {
        let mut visee = Visee {
            fenetre,
            actif: self.actif,
            epinglee: self.epinglee_active,
            dans: None,
        };
        if self.epinglee(fenetre) {
            self.epinglee_active = Some(fenetre);
        } else {
            let numero = self.ou(fenetre)?;
            self.epinglee_active = None;
            self.actif = numero;
            let ecran = self.courant().0;
            visee.dans = Some((numero, ecran.active()));
            ecran.activer(fenetre);
        }
        Some(visee)
    }

    /// Remet le clavier où il était avant [`Self::viser`].
    pub fn revenir(&mut self, visee: Visee) {
        if let Some((numero, Some(avant))) = visee.dans
            && avant != visee.fenetre
            && let Some(lieu) = self.lieux.get_mut(&numero)
        {
            lieu.ecran.activer(avant);
        }
        self.actif = visee.actif;
        self.epinglee_active = visee.epinglee.filter(|f| self.epinglee(*f));
    }

    /// Donne un autre numéro à un écran, si aucun ne le porte.
    pub fn renumeroter(&mut self, numero: Numero, voulu: Numero) -> bool {
        if voulu == 0 || self.lieux.contains_key(&voulu) {
            return false;
        }
        let Some(lieu) = self.lieux.remove(&numero) else {
            return false;
        };
        self.lieux.insert(voulu, lieu);
        if self.actif == numero {
            self.actif = voulu;
        }
        true
    }

    /// Prive une fenêtre du clavier, à jamais ou jusqu'à ce qu'on l'active ;
    /// rien, elle y a droit.
    pub fn taire(&mut self, fenetre: Fenetre, a_jamais: Option<bool>) {
        if a_jamais.is_some() {
            self.epinglee_active.take_if(|f| *f == fenetre);
        }
        if a_jamais == Some(true) {
            self.muettes.insert(fenetre);
        } else {
            self.muettes.remove(&fenetre);
        }
        if let Some(lieu) = self.lieux.values_mut().find(|l| l.ecran.contient(fenetre)) {
            lieu.ecran.taire(fenetre, a_jamais);
        }
    }

    /// Donne sa boîte à une flottante, dans les coordonnées de son écran.
    pub fn caler(&mut self, fenetre: Fenetre, boite: Rect) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.caler(fenetre, boite);
        }
    }

    /// La boîte d'une flottante, dans les coordonnées de son écran.
    #[must_use]
    pub fn flottante(&self, fenetre: Fenetre) -> Option<Rect> {
        self.ecrans()
            .find_map(|(.., ecran)| ecran.flottante(fenetre))
    }

    /// Le milieu de ce que les barres laissent.
    #[must_use]
    pub fn milieu(&self) -> Point {
        self.cadre().sans(self.reserve).milieu()
    }

    /// Échange les places de l'active et de celle-ci, si les deux sont rangées
    /// ou flottent sur l'écran actif.
    pub fn echanger_avec(&mut self, autre: Fenetre) {
        let (ecran, regles) = self.courant();
        ecran.echanger_avec(autre, regles);
    }

    /// Crée un écran dans une case libre, sans y aller.
    pub fn creer(&mut self, case: Case) -> Option<Numero> {
        if self.a(case).is_some() {
            return None;
        }
        let numero = (1..).find(|numero| !self.lieux.contains_key(numero))?;
        self.poser(numero, case);
        Some(numero)
    }

    /// Va à l'écran de cette case, et le crée si elle est libre.
    pub fn visiter(&mut self, case: Case) {
        if let Some(numero) = self.a(case).or_else(|| self.creer(case)) {
            self.aller(numero);
        }
    }

    /// Change un écran de case, à la demande de l'utilisateur. Si la case est
    /// prise, les deux écrans échangent la leur.
    pub fn deplacer_ecran(&mut self, numero: Numero, vers: Case) {
        let Some(depuis) = self.case(numero) else {
            return;
        };
        if let Some(autre) = self.a(vers).and_then(|n| self.lieux.get_mut(&n)) {
            autre.case = depuis;
        }
        if let Some(lieu) = self.lieux.get_mut(&numero) {
            lieu.case = vers;
        }
    }

    /// Retire un écran vide et inactif, à la demande de l'utilisateur.
    pub fn retirer_ecran(&mut self, numero: Numero) -> bool {
        let vide = self.ecran(numero).is_some_and(Ecran::vide);
        vide && numero != self.actif && self.lieux.remove(&numero).is_some()
    }

    /// L'écran voisin dans ce sens : le plus proche sur la même ligne ou
    /// colonne, ou à défaut le moins de travers. Les trous et les écrans vides
    /// sont sautés : un écran vide garde sa case, on y va par son numéro.
    #[must_use]
    pub fn voisin(&self, sens: Sens) -> Option<Numero> {
        let ici = self.case(self.actif)?;
        let mesurer = |case: Case| {
            let dc = i64::from(case.colonne) - i64::from(ici.colonne);
            let dl = i64::from(case.ligne) - i64::from(ici.ligne);
            let (avance, travers) = match sens {
                Sens::Gauche => (-dc, dl),
                Sens::Droite => (dc, dl),
                Sens::Haut => (-dl, dc),
                Sens::Bas => (dl, dc),
            };
            (avance > 0).then_some((travers.abs(), avance, travers))
        };
        self.ecrans()
            .filter(|e| !e.2.vide())
            .filter_map(|(numero, case, _)| Some((mesurer(case)?, numero)))
            .min()
            .map(|(_, numero)| numero)
    }

    /// Ouvre une fenêtre dans l'écran actif. `souris` est relative à la vue.
    pub fn ouvrir(&mut self, fenetre: Fenetre, souris: Point) {
        self.epinglee_active = None;
        let (ecran, regles) = self.courant();
        ecran.ouvrir(fenetre, souris, regles);
    }

    pub fn ouvrir_flottante(&mut self, fenetre: Fenetre, taille: (f64, f64)) {
        self.epinglee_active = None;
        let (ecran, regles) = self.courant();
        ecran.ouvrir_flottante(fenetre, taille, regles);
    }

    /// Ouvre un dialogue au milieu de son parent, dans l'écran de celui-ci :
    /// la vue ne bouge pas si l'on regarde ailleurs.
    pub fn ouvrir_sur(&mut self, fenetre: Fenetre, parent: Fenetre, taille: (f64, f64)) {
        match self.ou(parent).and_then(|n| self.lieux.get_mut(&n)) {
            Some(lieu) => {
                self.epinglee_active = None;
                let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
                lieu.ecran.ouvrir_sur(fenetre, parent, taille, regles);
            }
            None => self.ouvrir_flottante(fenetre, taille),
        }
    }

    pub fn fermer(&mut self, fenetre: Fenetre) {
        self.epinglees.retain(|(f, _)| *f != fenetre);
        self.epinglee_active.take_if(|f| *f == fenetre);
        self.muettes.remove(&fenetre);
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.fermer(fenetre, regles);
        }
    }

    /// Donne le clavier à une fenêtre, et va à son écran.
    pub fn activer(&mut self, fenetre: Fenetre) {
        let parle = self.epinglee(fenetre) && !self.muettes.contains(&fenetre);
        self.epinglee_active = parle.then_some(fenetre);
        if let Some(numero) = self.ou(fenetre) {
            self.actif = numero;
            let ecran = self.courant().0;
            ecran.activer(fenetre);
            ecran.montrer(fenetre);
            ecran.lever(fenetre);
        }
    }

    /// Donne le clavier à la fenêtre que la souris survole, sans rien bouger :
    /// ni la vue, ni l'ordre des fenêtres.
    pub fn survoler(&mut self, fenetre: Fenetre) {
        if self.epinglee(fenetre) {
            self.epinglee_active = Some(fenetre);
        } else if self.ou(fenetre) == Some(self.actif) {
            self.epinglee_active = None;
            self.courant().0.activer(fenetre);
        }
    }

    /// Va dans ce sens : à la fenêtre d'à côté, sinon à l'écran voisin, sinon
    /// au bord opposé. Tout est ainsi à portée de quatre touches.
    pub fn naviguer(&mut self, sens: Sens) {
        self.epinglee_active = None;
        let ecran = self.courant().0;
        if let Some(voisine) = ecran.voisine(sens) {
            ecran.activer(voisine);
        } else if let Some(voisin) = self.voisin(sens) {
            self.actif = voisin;
            let ecran = self.courant().0;
            if let Some(premiere) = ecran.premiere(sens) {
                ecran.activer(premiere);
            }
        } else {
            let ecran = self.courant().0;
            if let Some(opposee) = ecran.de_l_autre_bord(sens) {
                ecran.activer(opposee);
            }
        }
    }

    /// Déplace l'active dans ce sens, et jusque dans l'écran voisin si elle est
    /// déjà au bord.
    pub fn deplacer(&mut self, sens: Sens) {
        let voisin = self.voisin(sens);
        let (ecran, regles) = self.courant();
        let Some(active) = ecran.active() else {
            return;
        };
        let au_bord = ecran.au_bord(sens, regles);
        match voisin {
            Some(voisin) if au_bord && ecran.pleine().is_none() => {
                let seuil = ecran.seuil(sens);
                let flotte = ecran.flotte(active);
                self.porter(active, voisin, Some(seuil));
                self.actif = voisin;
                if flotte {
                    // Elle entre par le bord qu'elle vient de franchir.
                    let (ecran, regles) = self.courant();
                    ecran.deplacer(sens.oppose(), regles);
                }
            }
            _ => {
                ecran.deplacer(sens, regles);
            }
        }
    }

    /// Envoie une fenêtre dans un autre écran, créé s'il le faut, sans y aller.
    pub fn envoyer(&mut self, fenetre: Fenetre, numero: Numero) {
        self.preparer(numero);
        self.epinglee_active = None;
        self.porter(fenetre, numero, None);
    }

    fn porter(&mut self, fenetre: Fenetre, vers: Numero, point: Option<Point>) {
        let point = point.unwrap_or(self.cadre().milieu());
        let depuis = self.ou(fenetre);
        if depuis == Some(vers) || !self.lieux.contains_key(&vers) {
            return;
        }
        let Some(lieu) = depuis.and_then(|numero| self.lieux.get_mut(&numero)) else {
            return;
        };
        let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
        let boite = lieu.ecran.detacher(fenetre, regles);
        if let Some(lieu) = self.lieux.get_mut(&vers) {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.accueillir(fenetre, boite, point, regles);
        }
    }

    /// Épingle l'active à la vue si elle flotte ; si elle est déjà épinglée, la
    /// rend à l'écran actif, là où on la voit.
    pub fn epingler(&mut self) {
        if let Some(epinglee) = self.epinglee_active.take() {
            if let Some(rang) = self.epinglees.iter().position(|(f, _)| *f == epinglee) {
                let (_, boite) = self.epinglees.remove(rang);
                let (ecran, regles) = self.courant();
                ecran.accueillir(epinglee, Some(boite), boite.milieu(), regles);
            }
            return;
        }
        let (ecran, regles) = self.courant();
        let active = ecran.active().filter(|active| ecran.flotte(*active));
        if let Some(active) = active
            && let Some(boite) = ecran.detacher(active, regles)
        {
            self.epinglees.push((active, boite));
            self.epinglee_active = Some(active);
        }
    }

    /// Vrai s'il y a des fenêtres à faire suivre quand la vue bouge.
    #[must_use]
    pub fn epingle(&self) -> bool {
        !self.epinglees.is_empty()
    }

    #[must_use]
    pub fn epinglee(&self, fenetre: Fenetre) -> bool {
        self.epinglees.iter().any(|(f, _)| *f == fenetre)
    }

    /// Échange l'active avec sa voisine de ce côté.
    pub fn echanger(&mut self, sens: Sens) {
        let (ecran, regles) = self.courant();
        ecran.echanger(sens, regles);
    }

    pub fn redimensionner(&mut self, delta: (f64, f64), coin: Option<Coin>) {
        let (ecran, regles) = self.courant();
        ecran.redimensionner(delta, coin, regles);
    }

    /// Pousse l'active, si elle flotte ou si elle est épinglée.
    pub fn pousser(&mut self, delta: (f64, f64)) {
        let active = self.epinglee_active;
        match self.epinglees.iter_mut().find(|(f, _)| Some(*f) == active) {
            Some((_, boite)) => *boite = boite.decale(delta.0, delta.1),
            None => self.courant().0.pousser(delta),
        }
    }

    pub fn flotter(&mut self, voulue: (f64, f64), souris: Point) {
        let (ecran, regles) = self.courant();
        ecran.flotter(voulue, souris, regles);
    }

    pub fn remplir(&mut self, plein: Plein) {
        // Une épinglée est déjà au-dessus de tout : elle ne couvre rien, mais
        // met fin à ce qui couvre.
        let epinglee = self.epinglee_active.is_some();
        let ecran = self.courant().0;
        match ecran.pleine() {
            Some((pleine, _)) if epinglee => ecran.couvrir(pleine, None),
            None if epinglee => {}
            _ => ecran.remplir(plein),
        }
    }

    /// Couvre son écran avec cette fenêtre, ou cesse si `plein` est absent.
    pub fn couvrir(&mut self, fenetre: Fenetre, plein: Option<Plein>) {
        for lieu in self.lieux.values_mut() {
            lieu.ecran.couvrir(fenetre, plein);
        }
    }

    /// Suit la taille qu'une flottante s'est donnée.
    pub fn mesurer(&mut self, fenetre: Fenetre, (l, h): (f64, f64)) {
        for lieu in self.lieux.values_mut() {
            let regles = lieu.regles.as_ref().unwrap_or(&self.regles);
            lieu.ecran.mesurer(fenetre, (l, h), regles);
        }
        if let Some((_, boite)) = self.epinglees.iter_mut().find(|(f, _)| *f == fenetre) {
            *boite = Rect::autour(boite.milieu(), l, h);
        }
    }

    /// Ce que cette fenêtre partagerait dans cet écran, et sa part : les deux
    /// sont entiers, écarts et bordure compris.
    #[must_use]
    pub fn part(
        &self,
        numero: Numero,
        regles: &Regles,
        fenetre: Fenetre,
        souris: Point,
    ) -> (Rect, Rect) {
        let mut essai = self.ecran(numero).cloned().unwrap_or_default();
        essai.disposer(self.cadre(), self.reserve, regles);
        essai.part(fenetre, souris, regles)
    }

    /// La place qu'aurait cette fenêtre si elle s'ouvrait maintenant dans cet
    /// écran, sous ces réglages.
    #[must_use]
    pub fn prevoir(
        &self,
        numero: Numero,
        regles: &Regles,
        fenetre: Fenetre,
        souris: Point,
    ) -> Option<Rect> {
        let mut essai = self.ecran(numero).cloned().unwrap_or_default();
        essai.disposer(self.cadre(), self.reserve, regles);
        essai.ouvrir(fenetre, souris, regles);
        let poses = essai.poses(regles);
        let pose = poses.iter().find(|pose| pose.fenetre == fenetre)?;
        Some(pose.boite)
    }

    pub fn centrer(&mut self) {
        self.courant().0.centrer();
    }

    /// Un message `hl.dsp.layout` pour l'écran actif.
    pub fn message(&mut self, message: &str) -> Result<(), Refus> {
        let (ecran, regles) = self.courant();
        ecran.message(message, regles)
    }

    /// Toutes les fenêtres à leur place sur le plan, de la plus basse à la plus
    /// haute. `vue` est le coin haut gauche de ce qu'on regarde.
    #[must_use]
    pub fn poses(&self, vue: Point) -> Vec<Posee> {
        let mut poses = Vec::new();
        for (numero, case, ecran) in self.ecrans() {
            let origine = self.plan.origine(case);
            poses.extend(
                ecran
                    .poses(self.regles_de(numero))
                    .into_iter()
                    .map(|mut pose| {
                        pose.boite = pose.boite.decale(origine.x, origine.y);
                        Posee {
                            ecran: Some(numero),
                            pose,
                        }
                    }),
            );
        }
        poses.extend(self.epinglees.iter().map(|(fenetre, boite)| Posee {
            ecran: None,
            pose: Pose {
                fenetre: *fenetre,
                boite: boite.decale(vue.x, vue.y).au_pixel(),
                etat: Etat::Flottante,
                cachee: false,
            },
        }));
        poses
    }
}
