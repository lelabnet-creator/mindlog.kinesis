//! Les vraies fenêtres, à la place que leur donne le plan.
//!
//! `kinesis-core` décide de tout ce qui est place et activation ; ici, on le
//! dit aux clients et à l'écran.

use kinesis_core::{Case, Etat, Fenetre as Numero, Plein, Point as PointDuPlan, Rect};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::{CommitCounter, with_renderer_surface_state};
use smithay::desktop::{Space, Window, WindowSurfaceType};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData};

use crate::etat::Kinesis;
use crate::reglages::Couleur;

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
}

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
    fn peindre(&mut self, Couleur([r, g, b]): Couleur) {
        let couleur = Color32F::new(r, g, b, 1.0);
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

impl Suivie {
    pub fn surface(&self) -> Option<&WlSurface> {
        self.fenetre
            .toplevel()
            .map(|toplevel| toplevel.wl_surface())
    }

    /// Un dialogue, ou une fenêtre qui n'a qu'une taille : elle flotte.
    fn a_part(&self) -> bool {
        let Some(toplevel) = self.fenetre.toplevel() else {
            return false;
        };
        toplevel.parent().is_some()
            || with_states(toplevel.wl_surface(), |etats| {
                let mut etat = etats.cached_state.get::<SurfaceCachedState>();
                let bornes = etat.current();
                bornes.min_size == bornes.max_size && !bornes.min_size.is_empty()
            })
    }

    fn montre_quelque_chose(&self) -> bool {
        self.surface().is_some_and(|surface| {
            with_renderer_surface_state(surface, |etat| etat.buffer().is_some()).unwrap_or(false)
        })
    }

    /// Dit au client son état et sa taille. Une flottante libre choisit.
    fn dire(&self, etat: Etat, taille: Option<Size<i32, Logical>>) {
        let Some(toplevel) = self.fenetre.toplevel() else {
            return;
        };
        toplevel.with_pending_state(|attente| {
            attente.size = taille;
            let etats = [
                (State::Fullscreen, etat == Etat::Pleine(Plein::Entier)),
                (State::Maximized, etat == Etat::Pleine(Plein::Maximise)),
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

    fn par_numero(&mut self, numero: Numero) -> Option<&mut Suivie> {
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
        });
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

    /// Propose d'emblée à une fenêtre la place qu'elle aura : elle ne se
    /// dessine ainsi qu'une fois.
    pub fn proposer(&mut self, surface: &WlSurface) {
        let souris = self.souris_dans_l_ecran();
        let Some(suivie) = self.suivie(surface) else {
            return;
        };
        if suivie.a_part() {
            suivie.dire(Etat::Flottante, None);
        } else if let Some(boite) = self.monde.prevoir(suivie.numero, souris) {
            suivie.dire(Etat::Rangee, Some(rectangle(&boite).size));
        }
        if let Some(toplevel) = suivie.fenetre.toplevel() {
            toplevel.send_configure();
        }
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
                let parent = suivie.fenetre.toplevel().and_then(|t| t.parent());
                let parent = parent.and_then(|parent| Some(self.suivie(&parent)?.numero));
                if let Some(parent) = parent {
                    self.monde.ouvrir_sur(numero, parent, voulue);
                } else if suivie.a_part() {
                    self.monde.ouvrir_flottante(numero, voulue);
                } else {
                    self.monde.ouvrir(numero, self.souris_dans_l_ecran());
                }
                self.arranger();
            }
            Some(_) if !montre => {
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
        self.espace.unmap_elem(&suivie.fenetre);
        self.monde.fermer(suivie.numero);
        self.arranger();
    }

    /// Met tout en accord avec le plan : places, clavier et vue.
    pub fn arranger(&mut self) {
        let actif = self.monde.actif();
        if actif != self.dernier {
            self.precedent = std::mem::replace(&mut self.dernier, actif);
        }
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
        let but = self.but();
        if (self.camera[0].cible, self.camera[1].cible) != (but.x, but.y) {
            self.camera[0].cible = but.x;
            self.camera[1].cible = but.y;
            self.derniere_image = None;
        }
        self.redessiner();
    }

    /// Le clavier va à la fenêtre active, sauf si un menu ouvert le tient.
    pub fn accorder_le_clavier(&mut self) {
        let surface = self.active().and_then(|suivie| suivie.surface().cloned());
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
            let place = Place {
                boite: rectangle(&pose.boite),
                etat: pose.etat,
                cachee: pose.cachee,
                epinglee: posee.ecran.is_none(),
            };
            let avant = suivie.place.replace(place);
            if avant.map(|p| (p.boite.size, p.etat)) != Some((place.boite.size, place.etat)) {
                if avant.is_some_and(|avant| avant.etat != place.etat) {
                    // Elle flotte à la taille qu'on lui choisit.
                    suivie.imposee = true;
                }
                let libre = place.etat == Etat::Flottante && !suivie.imposee;
                suivie.dire(place.etat, (!libre).then_some(place.boite.size));
            }
            let teinte = if Some(suivie.numero) == active {
                teintes.active
            } else {
                teintes.inactive
            };
            suivie.cadre.peindre(teinte);
            if place.cachee {
                self.espace.unmap_elem(&suivie.fenetre);
            } else {
                self.espace
                    .map_element(suivie.fenetre.clone(), place.boite.loc, false);
            }
        }
    }

    pub fn bordure(&self) -> i32 {
        self.monde.regles().bordure.round() as i32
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
        if let Some(suivie) = self.suivie(surface) {
            self.monde.couvrir(suivie.numero, plein);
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
        let bord = self.bordure();
        self.visibles().find_map(|(suivie, place)| {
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
}

/// Ce qui se trouve sous un point.
pub struct Dessous {
    pub numero: Numero,
    pub surface: Option<(WlSurface, Point<f64, Logical>)>,
}
