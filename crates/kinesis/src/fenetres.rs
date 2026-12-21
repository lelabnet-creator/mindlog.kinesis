//! Les vraies fenêtres, à la place que leur donne le plan.
//!
//! `kinesis-core` décide de tout ce qui est place et activation ; ici, on le
//! dit aux clients et à l'écran.

use std::collections::BTreeSet;
use std::time::Instant;

use kinesis_core::tuiles::Regles as Reglage;
use kinesis_core::{Case, Etat, Fenetre as Numero, Monde, Plein, Point as PointDuPlan, Rect};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::{CommitCounter, with_renderer_surface_state};
use smithay::desktop::{Space, Window, WindowSurfaceType, layer_map_for_output};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{KeyboardInteractivity, Layer as WlrLayer};
use smithay::wayland::shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData};

use crate::etat::Kinesis;
use crate::hl::Action;
use crate::reglages::Couleur;
use crate::regles::{self, EcranVu, Effet, Jugement, Profil};

/// La place d'une fenêtre sur le plan, sans sa bordure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub boite: Rectangle<i32, Logical>,
    pub etat: Etat,
    /// Sous un plein écran : ni dessinée, ni cliquable.
    pub cachee: bool,
    /// Tenue à la vue, et non au plan.
    pub epinglee: bool,
}

/// Une fenêtre que Kinesis connaît, affichée ou pas encore.
pub struct Suivie {
    pub numero: Numero,
    pub fenetre: Window,
    /// Absente tant qu'elle n'a rien montré.
    pub place: Option<Place>,
    /// Flottante, elle choisit sa taille, sauf si on lui en a donné une.
    imposee: bool,
    pub cadre: Cadre,
    /// Ce que les règles font d'elle.
    pub jugement: Jugement,
    /// Les effets qu'on lui a donnés à elle seule.
    pub propres: Vec<(String, Effet)>,
    /// Les étiquettes mises par un geste ; celles des règles sont à part.
    pub etiquettes: BTreeSet<String>,
    /// Sa classe et son titre quand elle s'est présentée.
    pub initiale: (String, String),
    /// Les siens, tels que le socket des événements les a dits.
    pub annonces: (String, String),
    /// Rangée, mais à sa taille, bordure comprise.
    pub pseudo: Option<(f64, f64)>,
    /// L'état qu'on lui dit dans cet état-ci, s'il n'est pas le vrai.
    pub feint: Option<(Etat, u8)>,
    /// Ce qu'elle a demandé avant de s'ouvrir.
    demande: Option<Plein>,
    /// Ce qu'on lui a dit la dernière fois.
    dite: Option<Annonce>,
    /// L'épaisseur de sa bordure.
    pub bord: i32,
    pub opacite: f32,
    pub ouverte: Option<Instant>,
}

/// La taille, l'état et l'état dit d'une configuration.
type Annonce = (Option<Size<i32, Logical>>, Etat, u8);

/// La bordure d'une fenêtre.
pub struct Cadre {
    cotes: [Id; 4],
    couleur: Color32F,
    /// Avance quand la couleur change : c'est ce qui la fait redessiner.
    version: CommitCounter,
}

impl Default for Cadre {
    fn default() -> Self {
        Self {
            cotes: std::array::from_fn(|_| Id::new()),
            couleur: Color32F::default(),
            version: CommitCounter::default(),
        }
    }
}

impl Cadre {
    fn peindre(&mut self, Couleur([r, g, b]): Couleur, opacite: f32) {
        let couleur = Color32F::new(r, g, b, 1.0) * opacite;
        if couleur != self.couleur {
            self.couleur = couleur;
            self.version.increment();
        }
    }

    /// Les quatre côtés autour de cette boîte, en pixels de l'écran.
    pub fn elements(
        &self,
        boite: Rectangle<i32, Physical>,
        bord: i32,
    ) -> impl Iterator<Item = SolidColorRenderElement> {
        let (x, y) = (boite.loc.x - bord, boite.loc.y - bord);
        let (l, h) = (boite.size.w + 2 * bord, boite.size.h);
        let places = [
            Rectangle::new((x, y).into(), (l, bord).into()),
            Rectangle::new((x, boite.loc.y + h).into(), (l, bord).into()),
            Rectangle::new((x, boite.loc.y).into(), (bord, h).into()),
            Rectangle::new(
                (boite.loc.x + boite.size.w, boite.loc.y).into(),
                (bord, h).into(),
            ),
        ];
        self.cotes.iter().zip(places).map(|(id, place)| {
            let genre = Kind::Unspecified;
            SolidColorRenderElement::new(id.clone(), place, self.version, self.couleur, genre)
        })
    }
}

fn rectangle(boite: &Rect) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (boite.x.round() as i32, boite.y.round() as i32).into(),
        (boite.l.round() as i32, boite.h.round() as i32).into(),
    )
}

/// La place d'une fenêtre rangée ou maximisée, à partir de celle qu'elle aurait
/// avec la bordure de tous.
fn ajuster(boite: &Rect, commune: f64, bord: f64, pseudo: Option<(f64, f64)>) -> Rect {
    let entiere = boite.sans((-commune).into());
    let entiere = match pseudo {
        // Trop grande pour sa tuile, elle garde sa forme.
        Some((l, h)) if l > 0.0 && h > 0.0 => {
            let part = (entiere.l / l).min(entiere.h / h).min(1.0);
            Rect::autour(entiere.milieu(), l * part, h * part)
        }
        _ => entiere,
    };
    entiere.sans(bord.into())
}

impl Suivie {
    /// Sa classe et son titre du moment.
    pub fn noms(&self) -> (String, String) {
        let noms = self.surface().and_then(|surface| {
            with_states(surface, |etats| {
                let donnees = etats.data_map.get::<XdgToplevelSurfaceData>()?;
                let donnees = donnees.lock().ok()?;
                Some((donnees.app_id.clone(), donnees.title.clone()))
            })
        });
        let (classe, titre) = noms.unwrap_or_default();
        (classe.unwrap_or_default(), titre.unwrap_or_default())
    }

    /// Ce qui la désigne toute sa vie, en hexadécimal.
    pub fn identite(&self) -> String {
        format!("{:x}", 0x1800_0000 + self.numero.0 - 1)
    }

    /// L'état qu'on dit au client : 1 maximisé, 2 en plein écran, 3 les deux.
    pub fn dit(&self, etat: Etat) -> u8 {
        let feint = self.feint.filter(|(quand, _)| *quand == etat);
        feint.map_or_else(|| plein(etat), |(_, dit)| dit)
    }

    pub fn surface(&self) -> Option<&WlSurface> {
        self.fenetre
            .toplevel()
            .map(|toplevel| toplevel.wl_surface())
    }

    /// Un dialogue, qui s'ouvre sur sa fenêtre.
    fn parent(&self) -> Option<WlSurface> {
        self.fenetre.toplevel()?.parent()
    }

    /// Le minimum et le maximum que le client annonce ; zéro, aucun.
    fn bornes(&self) -> [Size<i32, Logical>; 2] {
        self.surface().map_or_else(Default::default, |surface| {
            with_states(surface, |etats| {
                let mut etat = etats.cached_state.get::<SurfaceCachedState>();
                [etat.current().min_size, etat.current().max_size]
            })
        })
    }

    /// Ramène une taille entre ses bornes : celles des règles, sinon celles du
    /// client.
    fn borner(
        &self,
        (l, h): (f64, f64),
        mini: Option<(f64, f64)>,
        maxi: Option<(f64, f64)>,
    ) -> (f64, f64) {
        let [petite, grande] = self.bornes();
        let ou = |borne: i32, defaut: f64| if borne > 0 { f64::from(borne) } else { defaut };
        let mini = mini.unwrap_or((ou(petite.w, 1.0), ou(petite.h, 1.0)));
        let maxi = maxi.unwrap_or((ou(grande.w, f64::MAX), ou(grande.h, f64::MAX)));
        let entre = |n: f64, mini: f64, maxi: f64| n.min(maxi).max(mini).max(1.0);
        (entre(l, mini.0, maxi.0), entre(h, mini.1, maxi.1))
    }

    /// Une fenêtre qui n'a qu'une taille flotte, sauf si une règle la range.
    fn a_une_seule_taille(&self) -> bool {
        let [petite, grande] = self.bornes();
        petite == grande && !petite.is_empty()
    }

    /// Comment elle couvrira son écran : une règle le dit, ou elle le demande
    /// et rien ne le lui interdit.
    fn plein_voulu(&self, jugement: &Jugement) -> Option<Plein> {
        let demande = self.demande.filter(|plein| !jugement.refuse(*plein));
        jugement.plein().or(demande)
    }

    fn flottera(&self) -> bool {
        let voulu = self.jugement.flotte;
        voulu.unwrap_or_else(|| self.parent().is_some() || self.a_une_seule_taille())
    }

    fn montre_quelque_chose(&self) -> bool {
        self.surface().is_some_and(|surface| {
            with_renderer_surface_state(surface, |etat| etat.buffer().is_some()).unwrap_or(false)
        })
    }

    /// Dit au client son état et sa taille. Une flottante libre choisit.
    fn dire(&mut self, etat: Etat, taille: Option<Size<i32, Logical>>) {
        let dit = self.dit(etat);
        let dite = Some((taille, etat, dit));
        if std::mem::replace(&mut self.dite, dite) == dite {
            return;
        }
        let Some(toplevel) = self.fenetre.toplevel() else {
            return;
        };
        toplevel.with_pending_state(|attente| {
            attente.size = taille;
            let etats = [
                (State::Fullscreen, dit & 2 != 0),
                (State::Maximized, dit & 1 != 0),
                (State::TiledLeft, etat == Etat::Rangee),
                (State::TiledRight, etat == Etat::Rangee),
                (State::TiledTop, etat == Etat::Rangee),
                (State::TiledBottom, etat == Etat::Rangee),
            ];
            for (nom, vrai) in etats {
                if vrai {
                    attente.states.set(nom);
                } else {
                    attente.states.unset(nom);
                }
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
}

/// 0, ou 1 maximisée, ou 2 en plein écran.
pub fn plein(etat: Etat) -> u8 {
    match etat {
        Etat::Pleine(Plein::Entier) => 2,
        Etat::Pleine(Plein::Maximise) => 1,
        _ => 0,
    }
}

/// Les fenêtres visibles, de la plus haute à la plus basse.
pub fn visibles<'a>(
    espace: &'a Space<Window>,
    fenetres: &'a [Suivie],
) -> impl Iterator<Item = (&'a Suivie, Place)> {
    espace.elements().rev().filter_map(|fenetre| {
        let suivie = fenetres.iter().find(|f| f.fenetre == *fenetre)?;
        Some((suivie, suivie.place?))
    })
}

impl Kinesis {
    pub fn suivie(&self, surface: &WlSurface) -> Option<&Suivie> {
        self.fenetres.iter().find(|f| f.surface() == Some(surface))
    }

    pub fn par_numero(&mut self, numero: Numero) -> Option<&mut Suivie> {
        self.fenetres.iter_mut().find(|f| f.numero == numero)
    }

    /// La fenêtre active, celle qui a ou aura le clavier.
    pub fn active(&self) -> Option<&Suivie> {
        let active = self.monde.active()?;
        self.fenetres.iter().find(|f| f.numero == active)
    }

    /// Commence à suivre une fenêtre qui n'a encore rien dit d'elle.
    pub fn accueillir(&mut self, fenetre: Window) {
        self.prochain += 1;
        self.fenetres.push(Suivie {
            numero: Numero(self.prochain),
            fenetre,
            place: None,
            imposee: false,
            cadre: Cadre::default(),
            jugement: Jugement::default(),
            propres: Vec::new(),
            etiquettes: BTreeSet::new(),
            initiale: Default::default(),
            annonces: Default::default(),
            pseudo: None,
            feint: None,
            demande: None,
            dite: None,
            bord: 0,
            opacite: 1.0,
            ouverte: None,
        });
    }

    /// Un écran, tel que le voient les règles.
    fn ecran_vu(&self, numero: u32) -> EcranVu {
        let ecran = self.monde.ecran(numero);
        let nombres = |visibles| ecran.map_or((0, 0), |ecran| ecran.nombres(visibles));
        let (rangees, flottantes) = nombres(false);
        EcranVu {
            numero,
            nom: self.nom_d_ecran(numero).map(str::to_owned),
            rangees,
            flottantes,
            visibles: nombres(true),
            plein: ecran
                .and_then(|ecran| ecran.pleine())
                .map(|(_, plein)| plein),
            moniteur: self.sortie.name(),
        }
    }

    /// Les réglages qu'aura cet écran quand une fenêtre de plus y sera.
    fn reglage_a_venir(&self, numero: u32, flottante: bool) -> Reglage {
        let mut vu = self.ecran_vu(numero);
        if flottante {
            vu.flottantes += 1;
            vu.visibles.1 += 1;
        } else {
            vu.rangees += 1;
            vu.plein = None;
            vu.visibles = (vu.rangees, vu.flottantes);
        }
        self.configuration.regles.regler(&vu, self.monde.regles())
    }

    /// Donne à chaque écran les réglages que ses règles lui font.
    fn regler_les_ecrans(&mut self) {
        let numeros: Vec<_> = self.monde.ecrans().map(|(numero, ..)| numero).collect();
        let mut a_lancer = Vec::new();
        for numero in numeros {
            let vu = self.ecran_vu(numero);
            let regles = &self.configuration.regles;
            if self.connus.insert(numero)
                && vu.rangees + vu.flottantes == 0
                && let Some(commande) = regles.a_lancer(&vu)
            {
                a_lancer.push(Action::Lancer(commande, Vec::new()));
            }
            let reglage = self.configuration.regles.regler(&vu, self.monde.regles());
            let sien = (reglage != *self.monde.regles()).then_some(reglage);
            self.monde.particulariser(numero, sien);
        }
        for action in a_lancer {
            self.agir(&action);
        }
    }

    /// Ce que les règles font d'une fenêtre, dans son état présent.
    fn juger(&self, suivie: &Suivie) -> Jugement {
        let (classe, titre) = suivie.noms();
        let etat = suivie.place.map(|place| place.etat);
        let ecran = self.monde.ou(suivie.numero).unwrap_or(self.monde.actif());
        let profil = Profil {
            classe,
            titre,
            classe_initiale: suivie.initiale.0.clone(),
            titre_initial: suivie.initiale.1.clone(),
            flotte: match etat {
                None => suivie.flottera(),
                Some(_) => self.flotte(suivie.numero),
            },
            epinglee: self.monde.epinglee(suivie.numero),
            active: self.monde.active() == Some(suivie.numero),
            plein: etat.map_or(0, plein),
            dit: etat.map_or(0, |etat| suivie.dit(etat)),
            etiquettes: suivie.etiquettes.clone(),
            ecran: self.ecran_vu(ecran),
        };
        self.configuration.regles.juger(&profil, &suivie.propres)
    }

    /// Vrai si cette fenêtre flotte, même sous un plein écran.
    pub fn flotte(&self, numero: Numero) -> bool {
        self.monde.flottante(numero).is_some() || self.monde.epinglee(numero)
    }

    /// Fait suivre leurs règles aux fenêtres.
    fn juger_les_fenetres(&mut self) {
        for rang in 0..self.fenetres.len() {
            let suivie = &self.fenetres[rang];
            if suivie.propres.is_empty() && self.configuration.regles.est_vide() {
                self.fenetres[rang].jugement = Jugement::default();
                continue;
            }
            let jugement = self.juger(suivie);
            let suivie = &mut self.fenetres[rang];
            if jugement.sans_clavier != suivie.jugement.sans_clavier && suivie.place.is_some() {
                let muette = jugement.sans_clavier.then_some(true);
                self.monde.taire(suivie.numero, muette);
            }
            suivie.jugement = jugement;
        }
    }

    /// Où est la souris, vue de l'écran actif.
    pub fn souris_dans_l_ecran(&self) -> PointDuPlan {
        // La vue s'arrête toujours centrée sur l'écran actif.
        let souris = self.souris_ou_milieu();
        let marge = self.monde.plan().marge(self.taille_vue().to_f64().into());
        PointDuPlan {
            x: souris.x + marge.x,
            y: souris.y + marge.y,
        }
    }

    /// Une fenêtre dit son nom, ou en change.
    pub fn renommer(&mut self, surface: &WlSurface) {
        let dite = {
            let Some(suivie) = self
                .fenetres
                .iter()
                .find(|f| f.surface() == Some(surface))
                .filter(|suivie| suivie.place.is_some())
            else {
                return;
            };
            let noms = suivie.noms();
            (noms != suivie.annonces).then_some((suivie.numero, suivie.identite(), noms))
        };
        let Some((numero, adresse, (classe, titre))) = dite else {
            if !self.configuration.regles.est_vide() {
                self.arranger();
            }
            return;
        };
        if let Some(suivie) = self.fenetres.iter_mut().find(|f| f.numero == numero) {
            suivie.annonces = (classe.clone(), titre.clone());
        }
        self.evenement("windowtitle", &adresse);
        self.evenement("windowtitlev2", &format!("{adresse},{titre}"));
        self.dire_les_fenetres(numero);
        if Some(numero) == self.monde.active() {
            self.evenement("activewindow", &format!("{classe},{titre}"));
            self.evenement("activewindowv2", &adresse);
        }
        if !self.configuration.regles.est_vide() {
            self.arranger();
        }
    }

    /// L'écran où s'ouvrira cette fenêtre, et s'il faut rester ici.
    fn destination(&mut self, jugement: &Jugement) -> (u32, bool) {
        let ici = self.monde.actif();
        let (la, silencieux) = match &jugement.ecran {
            Some((lieu, silencieux)) => (self.numero_de(lieu), *silencieux),
            None => (ici, false),
        };
        let muette = jugement.sans_activation || jugement.sans_clavier;
        (la, la != ici && (silencieux || muette))
    }

    /// Propose d'emblée à une fenêtre la place qu'elle aura : elle ne se
    /// dessine ainsi qu'une fois.
    pub fn proposer(&mut self, surface: &WlSurface) {
        let Some(rang) = self
            .fenetres
            .iter()
            .position(|f| f.surface() == Some(surface))
        else {
            return;
        };
        let pid = surface.client().and_then(|client| {
            let droits = client.get_credentials(&self.affichage).ok()?;
            u32::try_from(droits.pid).ok()
        });
        let propres = pid.map_or_else(Vec::new, |pid| self.regles_du_lancement(pid));
        let suivie = &mut self.fenetres[rang];
        suivie.initiale = suivie.noms();
        suivie.propres = propres;
        let jugement = self.juger(&self.fenetres[rang]);
        self.fenetres[rang].jugement = jugement.clone();

        let (ecran, _) = self.destination(&jugement);
        let suivie = &self.fenetres[rang];
        let souris = self.souris_dans_l_ecran();
        // Sa propre taille n'est pas encore connue.
        let calcul = |paire: &Option<regles::Paire>| self.calculer(paire.as_ref()?, None);
        let flottera = suivie.flottera()
            || self
                .trop_grande(rang, ecran, calcul(&jugement.maxi))
                .is_some();
        let (etat, taille) = if flottera {
            let taille = calcul(&jugement.taille);
            let taille = taille.map(|taille| {
                suivie.borner(taille, calcul(&jugement.mini), calcul(&jugement.maxi))
            });
            (
                Etat::Flottante,
                taille.map(|(l, h)| Rect::new(0.0, 0.0, l, h)),
            )
        } else {
            let reglage = self.reglage_a_venir(ecran, false);
            let boite = self.monde.prevoir(ecran, &reglage, suivie.numero, souris);
            let commune = reglage.bordure;
            let bord = jugement.bordure().unwrap_or(commune);
            let muette = jugement.sans_activation || jugement.sans_clavier;
            match suivie.plein_voulu(&jugement).filter(|_| !muette) {
                Some(Plein::Entier) => {
                    let plan = self.monde.plan();
                    let entier = Rect::new(0.0, 0.0, plan.largeur, plan.hauteur);
                    (Etat::Pleine(Plein::Entier), Some(entier))
                }
                Some(plein) => (
                    Etat::Pleine(plein),
                    boite.map(|boite| ajuster(&boite, commune, bord, None)),
                ),
                None => {
                    let pseudo = calcul(&jugement.taille).filter(|_| jugement.pseudo);
                    (
                        Etat::Rangee,
                        boite.map(|boite| ajuster(&boite, commune, bord, pseudo)),
                    )
                }
            }
        };
        let suivie = &mut self.fenetres[rang];
        suivie.feint = jugement.dit().map(|dit| (etat, dit));
        suivie.dire(etat, taille.map(|boite| rectangle(&boite).size));
        if let Some(toplevel) = suivie.fenetre.toplevel() {
            toplevel.send_configure();
        }
    }

    /// Calcule deux valeurs d'une règle. `fenetre` est la place qu'aurait la
    /// fenêtre sans elles, si on la connaît.
    fn calculer(&self, paire: &regles::Paire, fenetre: Option<Rect>) -> Option<(f64, f64)> {
        let plan = self.monde.plan();
        let souris = self.souris_dans_l_ecran();
        let valeur = |nom: &str| match nom {
            "monitor_w" => Some(plan.largeur),
            "monitor_h" => Some(plan.hauteur),
            "window_x" => fenetre.map(|f| f.x),
            "window_y" => fenetre.map(|f| f.y),
            "window_w" => fenetre.map(|f| f.l),
            "window_h" => fenetre.map(|f| f.h),
            "cursor_x" => Some(souris.x),
            "cursor_y" => Some(souris.y),
            _ => None,
        };
        let calculee = |mot: &String| regles::calculer(mot, &valeur).map(f64::round);
        Some((calculee(&paire[0])?, calculee(&paire[1])?))
    }

    /// Si la tuile qu'elle partagerait dépasse son maximum, une fenêtre flotte.
    /// Voici alors la part qu'elle aurait eue.
    fn trop_grande(&self, rang: usize, ecran: u32, maxi: Option<(f64, f64)>) -> Option<(f64, f64)> {
        let suivie = &self.fenetres[rang];
        let [_, grande] = suivie.bornes();
        let borne = |borne: i32| {
            if borne > 0 {
                f64::from(borne)
            } else {
                f64::MAX
            }
        };
        let (l, h) = maxi.unwrap_or((borne(grande.w), borne(grande.h)));
        let reglage = self.reglage_a_venir(ecran, false);
        let souris = self.souris_dans_l_ecran();
        let (tuile, part) = self.monde.part(ecran, &reglage, suivie.numero, souris);
        (tuile.l > l || tuile.h > h).then_some((part.l, part.h))
    }

    /// Ouvre une fenêtre qui vient de se montrer, comme ses règles le veulent.
    fn ouvrir(&mut self, rang: usize, voulue: (f64, f64)) {
        let jugement = self.juger(&self.fenetres[rang]);
        let (ecran, ailleurs) = self.destination(&jugement);
        let suivie = &self.fenetres[rang];
        let numero = suivie.numero;
        let parent = suivie.parent().filter(|_| jugement.ecran.is_none());
        let parent = parent.and_then(|parent| Some(self.suivie(&parent)?.numero));
        let souris = self.souris_dans_l_ecran();
        let plan = self.monde.plan();
        let mut flotte = self.fenetres[rang].flottera();
        let milieu = self.monde.milieu();
        let naturelle = Rect::autour(milieu, voulue.0, voulue.1);
        let calcul =
            |paire: &Option<regles::Paire>| self.calculer(paire.as_ref()?, Some(naturelle));
        let taille = calcul(&jugement.taille);
        let (mini, maxi) = (calcul(&jugement.mini), calcul(&jugement.maxi));
        let mut depart = voulue;
        if !flotte && let Some(place) = self.trop_grande(rang, ecran, maxi) {
            (flotte, depart) = (true, place);
        }
        let finale = self.fenetres[rang].borner(taille.unwrap_or(depart), mini, maxi);
        let voulu = Rect::autour(milieu, finale.0, finale.1);
        let position = jugement.position.as_ref();
        let position = position.and_then(|paire| self.calculer(paire, Some(voulu)));
        let imposee = flotte && (taille.is_some() || finale != voulue);
        let epinglee = flotte && jugement.epingle;
        let plein = self.fenetres[rang].plein_voulu(&jugement);
        // Comme chez Hyprland : couvrir l'écran sans avoir le clavier gênerait.
        let muette = jugement.sans_activation || jugement.sans_clavier;
        let plein = plein.filter(|_| !epinglee && !muette);

        let ici = self.monde.actif();
        self.monde.preparer(ecran);
        let reglage = self.reglage_a_venir(ecran, flotte);
        let sien = (reglage != *self.monde.regles()).then_some(reglage);
        self.monde.particulariser(ecran, sien);
        let gestes = |monde: &mut Monde| {
            match parent {
                _ if !flotte => monde.ouvrir(numero, souris),
                Some(parent) => monde.ouvrir_sur(numero, parent, finale),
                None => monde.ouvrir_flottante(numero, finale),
            }
            if let Some(boite) = monde.flottante(numero)
                && (imposee || position.is_some() || jugement.centre)
            {
                let milieu = match parent {
                    Some(_) if !jugement.centre => boite.milieu(),
                    _ => milieu,
                };
                let mut boite = Rect::autour(milieu, finale.0, finale.1);
                if let Some((x, y)) = position {
                    (boite.x, boite.y) = (x, y);
                }
                // Trop grande, c'est son début qui sort : ainsi fait Hyprland.
                boite.x = boite.x.max(0.0).min(plan.largeur - boite.l);
                boite.y = boite.y.max(0.0).min(plan.hauteur - boite.h);
                monde.caler(numero, boite);
            }
            if epinglee && monde.active() == Some(numero) {
                monde.epingler();
            } else if plein.is_some() {
                monde.couvrir(numero, plein);
            }
            if jugement.sans_clavier {
                monde.taire(numero, Some(true));
            } else if jugement.sans_activation && !ailleurs {
                monde.taire(numero, Some(false));
            }
        };
        if ailleurs {
            self.monde.ailleurs(ecran, gestes);
        } else {
            if ecran != self.monde.actif() {
                self.monde.aller(ecran);
            }
            let avant = self.monde.active();
            gestes(&mut self.monde);
            if let Some(avant) = avant.filter(|_| muette && ecran == ici) {
                self.monde.survoler(avant);
            }
        }
        let etat = match plein {
            Some(plein) => Etat::Pleine(plein),
            None if flotte => Etat::Flottante,
            None => Etat::Rangee,
        };
        let dits = {
            let suivie = &mut self.fenetres[rang];
            suivie.imposee = imposee;
            suivie.feint = jugement.dit().map(|dit| (etat, dit));
            suivie.pseudo = jugement.pseudo.then(|| taille.unwrap_or_default());
            let premiere = suivie.ouverte.is_none();
            suivie.ouverte = Some(Instant::now());
            suivie.jugement = jugement;
            if premiere {
                let (classe, titre) = suivie.noms();
                suivie.annonces = (classe.clone(), titre.clone());
                Some((suivie.identite(), classe, titre))
            } else {
                // Montrée de nouveau : elle s'était déjà annoncée.
                None
            }
        };
        self.recentes.push(numero);
        if let Some((adresse, classe, titre)) = dits
            && let Some(ecran) = self.monde.ou(numero)
        {
            let nom = self.ficher_un_ecran(ecran).adresse();
            self.evenement("windowtitle", &adresse);
            self.evenement("windowtitlev2", &format!("{adresse},{titre}"));
            self.evenement("openwindow", &format!("{adresse},{nom},{classe},{titre}"));
        }
        self.dire_les_fenetres(numero);
        self.arranger();
    }

    /// Une fenêtre vient de changer d'image : elle s'ouvre à la première, et se
    /// referme si elle n'en a plus.
    pub fn suivre(&mut self, surface: &WlSurface) {
        let Some(suivie) = self.suivie(surface) else {
            return;
        };
        suivie.fenetre.on_commit();
        let (numero, montre) = (suivie.numero, suivie.montre_quelque_chose());
        let taille = suivie.fenetre.geometry().size;
        let voulue = (f64::from(taille.w), f64::from(taille.h));
        match suivie.place {
            None if montre && !taille.is_empty() => {
                let rang = self.fenetres.iter().position(|f| f.numero == numero);
                if let Some(rang) = rang {
                    self.ouvrir(rang, voulue);
                }
            }
            Some(_) if !montre => {
                self.recentes.retain(|recente| *recente != numero);
                self.monde.fermer(numero);
                self.arranger();
            }
            Some(place)
                if place.etat == Etat::Flottante
                    && !suivie.imposee
                    && place.boite.size != taille =>
            {
                self.monde.mesurer(numero, voulue);
                self.arranger();
            }
            _ => {}
        }
    }

    /// Oublie une fenêtre détruite.
    pub fn oublier(&mut self, surface: &WlSurface) {
        let Some(rang) = self
            .fenetres
            .iter()
            .position(|f| f.surface() == Some(surface))
        else {
            return;
        };
        let suivie = self.fenetres.remove(rang);
        if suivie.ouverte.is_some() {
            self.evenement("closewindow", &suivie.identite());
        }
        self.taire_une_fenetre(suivie.numero);
        self.espace.unmap_elem(&suivie.fenetre);
        self.monde.fermer(suivie.numero);
        self.recentes.retain(|recente| *recente != suivie.numero);
        self.arranger();
    }

    /// Met tout en accord avec le plan : places, clavier et vue.
    pub fn arranger(&mut self) {
        if self.en_visee {
            return;
        }
        let actif = self.monde.actif();
        if actif != self.dernier {
            self.precedent = std::mem::replace(&mut self.dernier, actif);
        }
        if !self.configuration.regles.est_vide() {
            self.regler_les_ecrans();
        }
        self.juger_les_fenetres();
        self.poser();
        let active = self.active().map(|suivie| suivie.fenetre.clone());
        for suivie in &self.fenetres {
            suivie
                .fenetre
                .set_activated(Some(&suivie.fenetre) == active.as_ref());
            if let Some(toplevel) = suivie.fenetre.toplevel()
                && toplevel.is_initial_configure_sent()
            {
                toplevel.send_pending_configure();
            }
        }
        self.accorder_le_clavier();
        if let Some(active) = self.monde.active()
            && self.recentes.first() != Some(&active)
        {
            self.recentes.retain(|recente| *recente != active);
            self.recentes.insert(0, active);
        }
        let but = self.but();
        if (self.camera[0].cible, self.camera[1].cible) != (but.x, but.y) {
            self.camera[0].cible = but.x;
            self.camera[1].cible = but.y;
            self.derniere_image = None;
        }
        self.raconter();
        self.redessiner();
    }

    /// Le clavier va à la fenêtre active, au verrou ou à une couche qui le
    /// veut avant, sauf si un menu ouvert le tient. Une couche interactive
    /// qui l'a pris d'elle-même (à la demande, cliquée) le garde : un
    /// réarrangement n'est pas une activation ; seule une activation
    /// délibérée d'ailleurs — une fenêtre activée, sa fin — le lui reprend.
    pub fn accorder_le_clavier(&mut self) {
        let exclusive = self.couche_qui_veut_le_clavier();
        if exclusive.is_none()
            && let Some((surface, active)) = &self.clavier_de_couche
        {
            let tenue = layer_map_for_output(&self.sortie).layers().any(|couche| {
                couche.wl_surface() == surface
                    && couche.cached_state().keyboard_interactivity != KeyboardInteractivity::None
            }) && self.monde.active() == *active;
            if tenue {
                return;
            }
            self.clavier_de_couche = None;
        }
        let surface = self
            .surface_verrou()
            .or(exclusive)
            .or_else(|| self.active().and_then(|suivie| suivie.surface().cloned()));
        if let Some(clavier) = self.siege.get_keyboard()
            && !clavier.is_grabbed()
            && clavier.current_focus() != surface
        {
            clavier.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    /// Ce que montrera la vue une fois posée devant cette fenêtre.
    pub fn cadre_de(&self, suivie: &Suivie) -> Rectangle<i32, Logical> {
        let vue = self.taille_vue();
        let case = self
            .monde
            .ou(suivie.numero)
            .and_then(|numero| self.monde.case(numero));
        let coin = case.map_or_else(
            || self.vue().to_i32_round(),
            |case| {
                let coin = self.monde.plan().cadrer(case, vue.to_f64().into());
                Point::<f64, Logical>::from((coin.x, coin.y)).to_i32_round()
            },
        );
        Rectangle::new(coin, vue)
    }

    /// Pose les fenêtres là où le plan les veut.
    pub fn poser(&mut self) {
        // Au pixel logique : une épinglée garde ainsi sa distance à la vue.
        let vue = self.vue().to_i32_round::<i32>().to_f64();
        let marge = self.monde.plan().marge(self.taille_vue().to_f64().into());
        let vue = PointDuPlan {
            x: vue.x - marge.x,
            y: vue.y - marge.y,
        };
        let poses = self.monde.poses(vue);
        let active = self.monde.active();
        let teintes = self.configuration.reglages.fenetres.clone();
        for suivie in &mut self.fenetres {
            if suivie.place.is_some() && poses.iter().all(|p| p.pose.fenetre != suivie.numero) {
                suivie.place = None;
                self.espace.unmap_elem(&suivie.fenetre);
            }
        }
        // De la plus basse à la plus haute : l'ordre où on les pose est celui
        // de la pile.
        for posee in &poses {
            let pose = &posee.pose;
            let Some(suivie) = self.fenetres.iter_mut().find(|f| f.numero == pose.fenetre) else {
                continue;
            };
            let commune = posee
                .ecran
                .map_or(self.monde.regles(), |n| self.monde.regles_de(n));
            let commune = commune.bordure;
            let bord = suivie.jugement.bordure().unwrap_or(commune);
            suivie.bord = bord.round() as i32;
            let boite = match pose.etat {
                Etat::Rangee => {
                    if suivie.pseudo == Some((0.0, 0.0)) {
                        // Assez plus petite pour que cela se voie.
                        let marge = 2.0 * commune - 10.0;
                        suivie.pseudo = Some((pose.boite.l + marge, pose.boite.h + marge));
                    }
                    ajuster(&pose.boite, commune, bord, suivie.pseudo)
                }
                Etat::Pleine(Plein::Maximise) => ajuster(&pose.boite, commune, bord, None),
                _ => pose.boite,
            };
            let place = Place {
                boite: rectangle(&boite),
                etat: pose.etat,
                cachee: pose.cachee,
                epinglee: posee.ecran.is_none(),
            };
            let avant = suivie.place.replace(place);
            if avant.is_some_and(|avant| avant.etat != place.etat) {
                // Elle flotte à la taille qu'on lui choisit.
                suivie.imposee = true;
            }
            let libre = place.etat == Etat::Flottante && !suivie.imposee;
            suivie.dire(place.etat, (!libre).then_some(place.boite.size));
            let (jugement, est_active) = (&suivie.jugement, Some(suivie.numero) == active);
            let teinte = match (est_active, &jugement.teintes[..]) {
                (true, [active, ..]) => *active,
                (false, [_, inactive]) => *inactive,
                (true, _) => teintes.active,
                (false, _) => teintes.inactive,
            };
            suivie.opacite = match (place.etat, jugement.opacite) {
                (_, None) => 1.0,
                (Etat::Pleine(_), Some([_, _, pleine])) => pleine,
                (_, Some([active, inactive, _])) => {
                    if est_active {
                        active
                    } else {
                        inactive
                    }
                }
            };
            suivie.cadre.peindre(teinte, suivie.opacite);
            if place.cachee {
                self.espace.unmap_elem(&suivie.fenetre);
            } else {
                self.espace
                    .map_element(suivie.fenetre.clone(), place.boite.loc, false);
            }
        }
    }

    /// Là où la vue se pose : l'écran actif y est centré.
    pub fn but(&self) -> PointDuPlan {
        self.monde
            .plan()
            .cadrer(self.case(), self.taille_vue().to_f64().into())
    }

    /// La case de l'écran actif.
    pub fn case(&self) -> Case {
        self.monde.case(self.monde.actif()).unwrap_or_default()
    }

    /// Fait flotter l'active, ou la range. Une fenêtre qui n'a jamais flotté
    /// prend une taille confortable, pas celle de sa tuile.
    pub fn flotter(&mut self) {
        let plan = self.monde.plan();
        let taille = ((plan.largeur * 0.6).round(), (plan.hauteur * 0.65).round());
        self.monde.flotter(taille, self.souris_dans_l_ecran());
        self.arranger();
    }

    /// L'active flotte désormais à la taille qu'on lui donne, plus à la sienne.
    pub fn imposer_la_taille(&mut self) {
        if let Some(active) = self.monde.active()
            && let Some(suivie) = self.par_numero(active)
        {
            suivie.imposee = true;
        }
    }

    /// Le coin haut gauche de la vue, une fois posée devant l'écran actif.
    pub fn vue_posee(&self) -> Point<i32, Logical> {
        let but = self.but();
        Point::<f64, Logical>::from((but.x, but.y)).to_i32_round()
    }

    /// Un client demande à couvrir l'écran, ou à ne plus le faire.
    pub fn couvrir(&mut self, surface: &WlSurface, plein: Option<Plein>) {
        let Some(suivie) = self
            .fenetres
            .iter_mut()
            .find(|f| f.surface() == Some(surface))
        else {
            return;
        };
        if suivie.place.is_none() {
            suivie.demande = plein;
        } else if !plein.is_some_and(|plein| suivie.jugement.refuse(plein)) {
            let numero = suivie.numero;
            self.monde.couvrir(numero, plein);
            self.arranger();
        }
    }

    pub fn visibles(&self) -> impl Iterator<Item = (&Suivie, Place)> {
        visibles(&self.espace, &self.fenetres)
    }

    /// Ce que la souris touche en ce point du plan : une fenêtre, et la surface
    /// qui reçoit le geste, avec sa position. Hors de sa place, une fenêtre ne
    /// reçoit rien ; ses menus, si.
    pub fn dessous(&self, point: Point<f64, Logical>) -> Option<Dessous> {
        self.visibles().find_map(|(suivie, place)| {
            let bord = suivie.bord;
            let origine = place.boite.loc - suivie.fenetre.geometry().loc;
            let relatif = point - origine.to_f64();
            let sous = |sorte| suivie.fenetre.surface_under(relatif, sorte);
            let dans = place.boite.to_f64().contains(point);
            let surface =
                sous(WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE).or_else(|| {
                    dans.then(|| sous(WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE))
                        .flatten()
                });
            let mut avec_bord = place.boite;
            avec_bord.loc -= (bord, bord).into();
            avec_bord.size += (2 * bord, 2 * bord).into();
            (surface.is_some() || avec_bord.to_f64().contains(point)).then(|| Dessous {
                numero: suivie.numero,
                surface: surface.map(|(surface, d)| (surface, (d + origine).to_f64())),
            })
        })
    }

    /// Vrai si la première configuration de cette fenêtre reste à envoyer.
    pub fn attend_une_place(&self, surface: &WlSurface) -> bool {
        self.suivie(surface).is_some()
            && !with_states(surface, |etats| {
                let donnees = etats.data_map.get::<XdgToplevelSurfaceData>()?;
                Some(donnees.lock().ok()?.initial_configure_sent)
            })
            .unwrap_or(true)
    }

    /// Ce que la souris touche en ce point, couches comprises : celles du
    /// dessus (barre, assistant) d'abord, puis les fenêtres, puis celles du
    /// dessous — comme chez Hyprland. Une couche qui ne veut rien sous ce
    /// point (sa région d'entrée y est vide) laisse passer.
    pub fn viser(&self, point: Point<f64, Logical>) -> Option<Viser> {
        let carte = layer_map_for_output(&self.sortie);
        for niveau in [WlrLayer::Overlay, WlrLayer::Top] {
            if let Some(couche) = carte.layer_under(niveau, point) {
                let Some(place) = carte.layer_geometry(couche) else {
                    continue;
                };
                let relatif = point - place.loc.to_f64();
                let sorte = WindowSurfaceType::POPUP
                    | WindowSurfaceType::SUBSURFACE
                    | WindowSurfaceType::TOPLEVEL;
                if let Some((surface, loc)) = couche.surface_under(relatif, sorte) {
                    return Some(Viser::Couche(surface, (loc + place.loc).to_f64()));
                }
            }
        }
        if let Some(dessous) = self.dessous(point) {
            return Some(Viser::Fenetre(dessous));
        }
        for niveau in [WlrLayer::Bottom, WlrLayer::Background] {
            if let Some(couche) = carte.layer_under(niveau, point) {
                let Some(place) = carte.layer_geometry(couche) else {
                    continue;
                };
                let relatif = point - place.loc.to_f64();
                let sorte = WindowSurfaceType::POPUP
                    | WindowSurfaceType::SUBSURFACE
                    | WindowSurfaceType::TOPLEVEL;
                if let Some((surface, loc)) = couche.surface_under(relatif, sorte) {
                    return Some(Viser::Couche(surface, (loc + place.loc).to_f64()));
                }
            }
        }
        None
    }
}

/// Ce que la souris peut toucher sous un point : une couche du bureau, ou une
/// fenêtre.
pub enum Viser {
    /// Une couche : sa surface qui reçoit le geste, et sa position à l'écran.
    Couche(WlSurface, Point<f64, Logical>),
    /// Une fenêtre, avec ce qu'elle touche.
    Fenetre(Dessous),
}

/// Ce qui se trouve sous un point.
pub struct Dessous {
    pub numero: Numero,
    pub surface: Option<(WlSurface, Point<f64, Logical>)>,
}
