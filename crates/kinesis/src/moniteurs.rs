//! Several monitors, one mouse (QUO-23): which output the pointer is on, how
//! it goes from one to the other, and what each output shows of the plane.
//!
//! The mouse is told by its place on the view of its output; the outputs
//! stand side by side in the layout, where it walks. Every output has a
//! camera of its own.

use std::collections::BTreeMap;

use kinesis_core::univers::Forme;
use kinesis_core::{Ancre, Case, Etat, Fenetre, Point as PointDuPlan, Rect};
use smithay::backend::input::InputTime;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::pointer_constraints::with_pointer_constraint;
use smithay::wayland::session_lock::LockSurface;
use tracing::warn;

use crate::etat::Kinesis;

/// A lock surface, and the output it covers.
pub struct SurfaceVerrou {
    pub surface: LockSurface,
    /// The `rang` of its output.
    pub sortie: u32,
}

impl std::ops::Deref for SurfaceVerrou {
    type Target = LockSurface;

    fn deref(&self) -> &LockSurface {
        &self.surface
    }
}

/// How far the view goes along one axis to show this stretch, start first when
/// it is too long for it.
fn step_into((debut, longueur): (f64, f64), (de, a): (f64, f64)) -> f64 {
    if debut < de {
        debut - de
    } else {
        (debut + longueur - a).min(debut - de).max(0.0)
    }
}

impl Kinesis {
    /// The rank in `sorties` of the output the mouse is on.
    pub fn mouse_output(&self) -> usize {
        let sur = self.souris_sur;
        let rang = self.sorties.iter().position(|une| une.rang == sur);
        rang.unwrap_or(0)
    }

    /// The corner, on the plane, of what this output shows.
    pub fn view_of(&self, rang: usize) -> Point<f64, Logical> {
        let echelle = self.sorties[rang].echelle();
        self.camera_of(rang).to_f64().to_logical(echelle)
    }

    /// The corner of the view the mouse is on.
    pub fn mouse_view(&self) -> Point<f64, Logical> {
        self.view_of(self.mouse_output())
    }

    pub fn mouse_view_size(&self) -> Size<i32, Logical> {
        self.sorties[self.mouse_output()].vue()
    }

    /// Where the mouse is in the layout of the outputs.
    pub fn mouse_in_layout(&self) -> Point<f64, Logical> {
        let sur_ecran = self.on_glass(self.mouse_or_center());
        sur_ecran + self.sorties[self.mouse_output()].place().to_f64()
    }

    /// The rank of this output, given by its handle.
    pub fn rank_of_output(&self, sortie: &Output) -> Option<usize> {
        self.sorties.iter().position(|une| une.poignee == *sortie)
    }

    /// The output that holds this point of the layout. A mirror holds none:
    /// the mouse is on the one it copies.
    fn output_at(&self, lieu: Point<f64, Logical>) -> Option<usize> {
        self.sorties.iter().position(|une| {
            let cadre = Rectangle::new(une.place(), une.vue());
            !une.miroir && cadre.to_f64().contains(lieu)
        })
    }

    /// The output this point of the layout belongs to: the one that holds it,
    /// else the closest.
    fn output_near(&self, lieu: Point<f64, Logical>) -> usize {
        let ecart = |rang: usize| {
            let une = &self.sorties[rang];
            let (coin, vue) = (une.place().to_f64(), une.vue().to_f64());
            let hors = |p: f64, debut: f64, longueur: f64| {
                (debut - p).max(p - (debut + longueur)).max(0.0)
            };
            hors(lieu.x, coin.x, vue.w).hypot(hors(lieu.y, coin.y, vue.h))
        };
        self.output_at(lieu).unwrap_or_else(|| {
            let vives = (0..self.sorties.len()).filter(|rang| !self.sorties[*rang].miroir);
            let proche = vives.min_by(|a, b| ecart(*a).total_cmp(&ecart(*b)));
            proche.unwrap_or(0)
        })
    }

    /// Where the windows pinned to the view count from, in the layout: the
    /// corner of the first output, less the margin its view leaves around the
    /// cells of the plan.
    fn pin_base(&self) -> Point<f64, Logical> {
        let marge = self.monde.plan().margin(self.view_size().to_f64().into());
        self.sorties[0].place().to_f64() - Point::from((marge.x, marge.y))
    }

    /// The place of a window pinned to the view, in the layout of the
    /// monitors. It stands on the glass: it is this place that says which
    /// monitor carries it, never the one that has the keyboard.
    pub fn pinned_in_layout(&self, fenetre: Fenetre) -> Option<Point<f64, Logical>> {
        let boite = self.monde.pinned_box(fenetre)?;
        Some(Point::from((boite.x, boite.y)) + self.pin_base())
    }

    /// The output a window pinned to the view stands on, by its middle.
    pub fn output_of_pinned(&self, fenetre: Fenetre) -> Option<usize> {
        let boite = self.monde.pinned_box(fenetre)?;
        let milieu = Point::from((boite.l / 2.0, boite.h / 2.0));
        Some(self.output_near(self.pinned_in_layout(fenetre)? + milieu))
    }

    /// The point of the plane from which the windows pinned on this output
    /// are counted.
    pub fn pin_origin_on(&self, rang: usize) -> PointDuPlan {
        let vue = self.view_of(rang).to_i32_round::<i32>().to_f64();
        let origine = vue - self.sorties[rang].place().to_f64() + self.pin_base();
        PointDuPlan {
            x: origine.x,
            y: origine.y,
        }
    }

    /// What a window of this screen moves by when it is pinned, to stay where
    /// one sees it: from its cell to the layout.
    pub fn pin_shift(&self, numero: u32) -> PointDuPlan {
        let sortie = &self.sorties[self.output_for(numero)];
        let marge = self.monde.plan().margin(sortie.vue().to_f64().into());
        let (base, derive) = (self.pin_base(), self.drift_on(numero));
        let place = sortie.place().to_f64();
        PointDuPlan {
            x: place.x - marge.x - derive.x - base.x,
            y: place.y - marge.y - derive.y - base.y,
        }
    }

    /// Pins the active window to this, or gives it back to a screen: it stays
    /// where one sees it, on its monitor.
    pub fn anchor_active(&mut self, ancre: Option<Ancre>) {
        let Some(active) = self.monde.active() else {
            return;
        };
        let avant = self.monde.anchor_of(active);
        if avant == ancre {
            return;
        }
        let ici = self.monde.active_screen();
        let decalage = self.pin_shift(ici);
        let sienne = self.output_of_pinned(active);
        match (avant, ancre) {
            (Some(Ancre::Vue), None) => {
                let numero = self.screen_on(sienne.unwrap_or(0));
                let retour = self.pin_shift(numero);
                let retour = PointDuPlan {
                    x: -retour.x,
                    y: -retour.y,
                };
                self.monde.shift_pinned(active, retour);
                self.monde.unpin_on(numero);
            }
            (None, Some(Ancre::Vue)) => {
                self.monde.anchor(ancre, PointDuPlan::default());
                self.monde.shift_pinned(active, decalage);
            }
            _ => {
                // Between the plan and the glass: by the view of the output it
                // is seen on.
                let rang = sienne.unwrap_or_else(|| self.output_seeing(active));
                self.monde.anchor(ancre, self.pin_origin_on(rang));
            }
        }
    }

    /// The output that sees the middle of this window; none, the one that has
    /// the focus.
    fn output_seeing(&self, fenetre: Fenetre) -> usize {
        let suivie = self.fenetres.iter().find(|f| f.numero == fenetre);
        let place = suivie.and_then(|suivie| suivie.place);
        let voit = |rang: &usize, milieu: Point<f64, Logical>| {
            let une = &self.sorties[*rang];
            let cadre = Rectangle::new(self.view_of(*rang), une.vue().to_f64());
            !une.miroir && cadre.contains(milieu)
        };
        let vu = place.and_then(|place| {
            let boite = place.boite.to_f64();
            let milieu = boite.loc + boite.size.downscale(2.0).to_point();
            (0..self.sorties.len()).find(|rang| voit(rang, milieu))
        });
        vu.unwrap_or_else(|| self.focused_output())
    }

    /// An output leaves: the windows pinned on it go to the one that stays,
    /// at the same place, and the others do not move.
    fn rehome_pinned(&mut self, rang: usize) {
        let accueil = usize::from(rang == 0);
        if accueil >= self.sorties.len() {
            return;
        }
        let vers = self.sorties[accueil].place() - self.sorties[rang].place();
        // They count from the first output: the next one takes that role.
        let marge = |sortie: &crate::sortie::Sortie| {
            let marge = self.monde.plan().margin(sortie.vue().to_f64().into());
            Point::<f64, Logical>::from((marge.x, marge.y))
        };
        let base = match rang {
            0 => {
                let (avant, apres) = (&self.sorties[0], &self.sorties[1]);
                (apres.place().to_f64() - marge(apres)) - (avant.place().to_f64() - marge(avant))
            }
            _ => Point::default(),
        };
        let pas: Vec<_> = self
            .fenetres
            .iter()
            .filter_map(|suivie| {
                let sienne = self.output_of_pinned(suivie.numero)?;
                let chemin = if sienne == rang {
                    vers.to_f64()
                } else {
                    Point::default()
                };
                let pas = chemin - base;
                Some((suivie.numero, PointDuPlan { x: pas.x, y: pas.y }))
            })
            .collect();
        for (fenetre, pas) in pas {
            self.monde.shift_pinned(fenetre, pas);
        }
    }

    /// The size of the view that shows this screen of the plane, or would.
    pub fn view_size_of(&self, numero: u32) -> Size<i32, Logical> {
        self.sorties[self.monitor_rank_of(numero)].vue()
    }

    /// The screen this output shows.
    pub fn screen_on(&self, rang: usize) -> u32 {
        if rang == 0 {
            self.main_screen()
        } else {
            self.sorties[rang].numero
        }
    }

    /// The middle of a screen, for the camera of this output.
    pub fn middle_of(&self, rang: usize, numero: u32) -> PointDuPlan {
        let case = self.monde.cell_of(numero).unwrap_or_default();
        let vue = self.sorties[rang].vue().to_f64();
        self.monde.plan().frame_of(case, vue.into())
    }

    /// Where the camera of this output settles: its screen is centered,
    /// unless the free plan lets it look beside.
    pub fn target_of(&self, rang: usize) -> PointDuPlan {
        let milieu = self.middle_of(rang, self.screen_on(rang));
        let derive = self.drift_of(rang);
        PointDuPlan {
            x: milieu.x + derive.x,
            y: milieu.y + derive.y,
        }
    }

    /// How far this output looks from the middle of its screen. The free
    /// plan (DRI-1) has no cell to snap onto: the view stays where the hand
    /// leaves it. The tiles bring it back, and so does a window that covers
    /// the screen, for as long as it does.
    pub fn drift_of(&self, rang: usize) -> PointDuPlan {
        let numero = self.screen_on(rang);
        let ecran = self.monde.screen(numero);
        let couvert = ecran.is_some_and(|ecran| ecran.fullscreen().is_some());
        match self.sorties[rang].derive {
            // On the plane without an edge, what covers the screen comes to
            // where one looks.
            Some((sur, derive))
                if sur == numero
                    && (!couvert || self.monde.is_boundless(numero))
                    && self.view_roams(numero) =>
            {
                derive
            }
            _ => PointDuPlan::default(),
        }
    }

    /// The same, for the output that shows this screen; none, no drift.
    pub fn drift_on(&self, numero: u32) -> PointDuPlan {
        let rang = (0..self.sorties.len()).find(|rang| self.screen_on(*rang) == numero);
        rang.map_or_else(PointDuPlan::default, |rang| self.drift_of(rang))
    }

    /// True where the view stops anywhere: on the plane without an edge
    /// whatever the layout, and over the free plan of a screen no universe
    /// counts. In a row, a grid or a globe, a screen has neighbors: the view
    /// stands on one or on the other, never between them.
    pub fn view_roams(&self, numero: u32) -> bool {
        match self.monde.universe_of(numero) {
            Some((.., univers)) => univers.forme == Forme::Libre,
            None => self.free_screen(numero),
        }
    }

    /// Leaves the view of this output there, on the free plan. It belongs to
    /// the screen it is over; over a cell without any, to the one it comes
    /// from: looking around creates no screen. False when tiles are there:
    /// the view snaps onto them as usual.
    pub fn leave_view(&mut self, rang: usize, la: PointDuPlan, case: Case) -> bool {
        let ici = self.screen_on(rang);
        let autre = self.monde.screen_at(case).filter(|autre| {
            let mut autres = (0..self.sorties.len()).filter(|r| *r != rang);
            autres.all(|r| self.screen_on(r) != *autre)
        });
        let numero = autre.unwrap_or(ici);
        if !self.view_roams(ici) || !self.view_roams(numero) {
            return false;
        }
        self.monde.goto(numero);
        self.derniere_image = None;
        self.arrange();
        // Last: the window that takes the keyboard there does not lead the
        // view, the hand does.
        let milieu = self.middle_of(rang, numero);
        self.sorties[rang].derive = Some((
            numero,
            PointDuPlan {
                x: (la.x - milieu.x).round(),
                y: (la.y - milieu.y).round(),
            },
        ));
        self.arrange();
        true
    }

    /// Going to the screen one is on brings the view back from wherever it
    /// went on the free plan: to its middle, or to the active window if it
    /// is not there.
    pub fn come_back(&mut self) {
        let rang = self.focused_output();
        if self.sorties[rang].derive.take().is_some() {
            self.derniere_image = None;
            self.show_active(false);
        }
    }

    /// Forgets where an output looked on a screen it no longer shows.
    pub fn forget_drifts(&mut self) {
        for rang in 0..self.sorties.len() {
            let numero = self.screen_on(rang);
            self.sorties[rang].derive.take_if(|(sur, _)| *sur != numero);
        }
    }

    /// On the free plan, a window can be anywhere: the one that just got the
    /// keyboard comes into the view, by as little as it takes. One the mouse
    /// is on is seen already, and nothing moves under a hand.
    ///
    /// On the plane without an edge, where the mouse happens to be says
    /// nothing: a shortcut or the bar may name a window that is half out.
    /// There, only the hand that chose it (`de_la_main`) keeps the view.
    pub fn show_active(&mut self, de_la_main: bool) {
        let rang = self.focused_output();
        // Seen from afar, the mouse is not where it seems.
        let de_pres = self.plane_factor(rang) == 1.0;
        let retenue = if self.monde.is_boundless(self.screen_on(rang)) {
            de_la_main
        } else {
            rang == self.mouse_output() && self.mouse_on_active(rang)
        };
        if !de_pres || !retenue {
            self.lead_to_active(false);
        }
    }

    /// True when the mouse is over the active window, once the view of this
    /// output is settled.
    fn mouse_on_active(&self, rang: usize) -> bool {
        let but = self.target_of(rang);
        let coin = Point::<f64, Logical>::from((but.x, but.y));
        let place = self.active_window().and_then(|suivie| suivie.place);
        place
            .zip(self.souris)
            .is_some_and(|(p, souris)| p.boite.to_f64().contains(souris + coin))
    }

    /// Leads the view to the active window, if it does not show whole; in
    /// any case when asked to. Never while something is in the hand.
    pub fn lead_to_active(&mut self, toujours: bool) {
        let rang = self.focused_output();
        let numero = self.screen_on(rang);
        let libre = self.free_screen(numero) && self.view_roams(numero);
        if !libre || self.glisse.is_some() || self.prise.is_some() {
            return;
        }
        let place = self.active_window().and_then(|suivie| suivie.place);
        let Some(place) = place.filter(|p| p.etat == Etat::Flottante && !p.epinglee) else {
            return;
        };
        let boite = place.boite.to_f64();
        let but = self.target_of(rang);
        let coin = Point::<f64, Logical>::from((but.x, but.y));
        let vue = self.sorties[rang].vue().to_f64();
        let reserve = self.reserves.get(rang).copied().unwrap_or_default();
        let debut = coin + Point::from((reserve.gauche, reserve.haut));
        let fin = coin + Point::from((vue.w - reserve.droite, vue.h - reserve.bas));
        let mut pas = PointDuPlan {
            x: step_into((boite.loc.x, boite.size.w), (debut.x, fin.x)),
            y: step_into((boite.loc.y, boite.size.h), (debut.y, fin.y)),
        };
        // The plane without an edge is crossed from window to window: the
        // one that does not show whole takes the middle.
        let entiere = pas == PointDuPlan::default() && !toujours;
        if !entiere && self.monde.is_boundless(numero) {
            let milieu = |(debut, long): (f64, f64), (d, f): (f64, f64)| {
                let pas = debut + long / 2.0 - f64::midpoint(d, f);
                // Larger than the view, it shows its beginning.
                pas.min(debut - d)
            };
            pas = PointDuPlan {
                x: milieu((boite.loc.x, boite.size.w), (debut.x, fin.x)),
                y: milieu((boite.loc.y, boite.size.h), (debut.y, fin.y)),
            };
        }
        if pas != PointDuPlan::default() {
            let derive = self.drift_of(rang);
            let derive = PointDuPlan {
                x: (derive.x + pas.x).round(),
                y: (derive.y + pas.y).round(),
            };
            self.sorties[rang].derive = Some((numero, derive));
            self.derniere_image = None;
        }
    }

    /// Leads every camera to its screen; at once, when nothing may glide.
    pub fn aim_cameras(&mut self, d_un_coup: bool) {
        for rang in 0..self.sorties.len() {
            let but = self.target_of(rang);
            let [x, y] = &mut self.sorties[rang].camera;
            if d_un_coup {
                x.poser(but.x, 0.0);
                y.poser(but.y, 0.0);
            } else if (x.cible, y.cible) != (but.x, but.y) {
                (x.cible, y.cible) = (but.x, but.y);
                self.derniere_image = None;
            }
        }
    }

    /// The largest view: a cell of the plane holds it.
    pub fn largest_view(&self) -> Size<i32, Logical> {
        let vues = self.sorties.iter().filter(|une| !une.miroir);
        vues.fold(self.view_size(), |plus, une| {
            let vue = une.vue();
            (plus.w.max(vue.w), plus.h.max(vue.h)).into()
        })
    }

    /// Fits every screen of the plane to the output that shows it: its size,
    /// unless the settings give one to the cells, and its bars.
    pub fn fit_screens(&mut self) {
        let plan = self.monde.plan();
        let entiere = Rect::new(0.0, 0.0, plan.largeur, plan.hauteur);
        let imposee = self.configuration.reglages.espace.case.is_some();
        let mut cadres = BTreeMap::new();
        for (numero, ..) in self.monde.screens() {
            let rang = self.output_for(numero);
            let vue = self.sorties[rang].vue().to_f64();
            let cadre = if imposee {
                entiere
            } else {
                let marge = plan.margin(vue.into());
                Rect::new(marge.x, marge.y, vue.w, vue.h)
            };
            let reserve = self.reserves.get(rang).copied().unwrap_or_default();
            if cadre != entiere || reserve != self.reserve {
                cadres.insert(numero, (cadre, reserve));
            }
        }
        self.monde.fit_screens(cadres);
    }

    /// The mouse goes to this point of the layout, on whichever output it is.
    pub fn move_on_layout(&mut self, lieu: Point<f64, Logical>, temps: InputTime) {
        let sur_vue = self.enter_layout(lieu);
        self.move_pointer(sur_vue, temps);
    }

    /// Passes to the output of this point of the layout: where it is there.
    pub fn enter_layout(&mut self, lieu: Point<f64, Logical>) -> Point<f64, Logical> {
        let ici = self.mouse_output();
        if let Some(rang) = self.output_at(lieu).filter(|rang| *rang != ici) {
            self.cross_to(rang);
        }
        lieu - self.sorties[self.mouse_output()].place().to_f64()
    }

    /// What the outputs cover together. It may start before the origin.
    pub fn layout(&self) -> Rectangle<i32, Logical> {
        let sorties = self.sorties.iter().filter(|une| !une.miroir);
        sorties
            .map(|une| Rectangle::new(une.place(), une.vue()))
            .reduce(Rectangle::merge)
            .unwrap_or_default()
    }

    /// Where a move of the mouse ends: on the output it reaches, or at the
    /// edge of its own.
    pub fn end_of_push(
        &mut self,
        depart: Point<f64, Logical>,
        ecart: Point<f64, Logical>,
    ) -> Point<f64, Logical> {
        let ici = self.mouse_output();
        let lieu = self.sorties[ici].place().to_f64() + depart + ecart;
        if let Some(rang) = self.output_at(lieu).filter(|rang| *rang != ici) {
            self.cross_to(rang);
        }
        let sortie = &self.sorties[self.mouse_output()];
        let (but, vue) = (lieu - sortie.place().to_f64(), sortie.vue().to_f64());
        Point::from((but.x.clamp(0.0, vue.w - 1.0), but.y.clamp(0.0, vue.h - 1.0)))
    }

    /// The mouse joins the monitor an action led the focus to, at its middle,
    /// like in Hyprland (`cursor.no_warps` keeps it).
    pub fn bring_mouse(&mut self) {
        let rang = self.focused_output();
        if self.configuration.reglages.souris.sans_saut
            || self.verrouille
            || rang == self.mouse_output()
            || self.prise.is_some()
            || !self.cross_to(rang)
        {
            return;
        }
        // No window takes the focus on the way: what it touches there is
        // told once the view is settled.
        let milieu = self.mouse_view_size().to_f64().downscale(2.0).to_point();
        self.souris = Some(milieu);
        if let Some(curseur) = &mut self.curseur {
            curseur.position = milieu;
        }
        self.redraw();
    }

    /// True while a program holds the mouse.
    pub(crate) fn pointer_held(&self) -> bool {
        let Some(pointeur) = self.siege.get_pointer() else {
            return false;
        };
        let Some(surface) = pointeur.current_focus().map(|vise| vise.surface) else {
            return false;
        };
        with_pointer_constraint(&surface, &pointeur, |constraint| {
            constraint.is_some_and(|constraint| constraint.is_active())
        })
    }

    /// The mouse passes to this output, with the window it carries, and the
    /// focus follows. False: it is held where it is.
    fn cross_to(&mut self, rang: usize) -> bool {
        if self.glisse.is_some() || self.pointer_held() {
            return false;
        }
        let portee = self.carried();
        let avant = &self.sorties[self.mouse_output()];
        let (place, vue) = (avant.place(), avant.vue().to_f64());
        self.leave_edges();
        let sortie = &self.sorties[rang];
        self.souris_sur = sortie.rang;
        // Its place of before, told in the words of its new view: the move
        // is the one the hand made.
        let decalage = (place - sortie.place()).to_f64();
        if let Some(souris) = &mut self.souris {
            *souris += decalage;
        }
        self.redraw();
        let (numero, neuve) = (sortie.numero, sortie.vue().to_f64());
        let libre = self.siege.get_pointer().is_none_or(|p| !p.is_grabbed());
        if self.verrouille {
            self.grant_keyboard();
            return true;
        }
        // A pinned one stands on the glass: it passes with the mouse, and
        // belongs to no screen of the plane.
        let sur_verre = portee.is_some_and(|f| self.monde.pinned_box(f).is_some());
        let portee = portee.filter(|_| !sur_verre && self.monde.active_screen() != numero);
        let Some(fenetre) = portee else {
            if let Some(prise) = &mut self.prise {
                prise.souris += decalage;
            } else if libre && self.monde.active_screen() != numero {
                self.monde.goto(numero);
                self.arrange();
            }
            return true;
        };
        // The window keeps its place in its cell: the hand asks for the way
        // from there, less the margins the two views leave around them.
        let depuis = self.monde.active_screen();
        // One that only floats because of its plane stays in the hand as it
        // is, and takes a tile once let go where there are some.
        let d_office = self.monde.is_matter_of_course(fenetre);
        self.monde.set_matter_of_course(fenetre, false);
        self.move_to_view(fenetre, numero, self.drift_of(rang));
        self.monde.focus(fenetre);
        let plan = self.monde.plan();
        let (ici, la) = (plan.margin(vue.into()), plan.margin(neuve.into()));
        if let Some(prise) = &mut self.prise {
            prise.souris += Point::from((ici.x - la.x, ici.y - la.y));
            prise.depuis.get_or_insert(depuis);
            prise.rangee |= d_office;
        }
        self.arrange();
        true
    }

    /// Puts the outputs in accord with the screens plugged in the machine:
    /// one that comes lights up, one that leaves takes its output with it,
    /// and each runs in the mode of its rule. The last one never leaves.
    /// `sonder` asks the cables themselves.
    pub fn recheck_screens(&mut self, sonder: bool) {
        let Some(carte) = self.surface.card().filter(|carte| !carte.is_asleep()) else {
            return;
        };
        let branches = match carte.plugged(sonder) {
            Ok(branches) => branches,
            Err(erreur) => {
                warn!("écrans non relus : {erreur:#}");
                return;
            }
        };
        let regle = |nom: String| self.configuration.regle_moniteur(&nom);
        let mut voulus: Vec<_> = branches
            .iter()
            .filter_map(|branche| {
                let regle = regle(branche.to_string());
                let eteint = regle.is_some_and(|regle| regle.desactive == Some(true));
                (!eteint).then(|| (branche, regle.and_then(|regle| regle.mode.clone())))
            })
            .collect();
        if voulus.is_empty()
            && let Some(branche) = branches
                .iter()
                .find(|branche| carte.rank_of(branche.handle()).is_some())
        {
            warn!("toutes les règles éteignent : {branche} reste allumé");
            voulus.push((branche, None));
        }
        // Those that come first: the windows of those that leave have
        // somewhere to go.
        for (branche, mode) in &voulus {
            let Some(carte) = self.surface.card() else {
                return;
            };
            let resultat = match carte.rank_of(branche.handle()) {
                Some(rang) => carte.screens_mut()[rang].follow(branche, mode.as_ref()),
                None => carte
                    .light(branche, mode.as_ref())
                    .and_then(|()| self.add_output().map(|_| ())),
            };
            if let Err(erreur) = resultat {
                warn!("{branche} : {erreur:#}");
            }
        }
        for rang in (0..self.sorties.len()).rev() {
            let Some(ecran) = self.surface.screen(rang) else {
                continue;
            };
            if voulus.iter().any(|(un, _)| ecran.is_on(un.handle())) {
                continue;
            }
            if self.sorties.len() == 1 {
                ecran.lose();
            } else if let Err(erreur) = self.remove_output(rang) {
                warn!("écran débranché : {erreur:#}");
            }
        }
        // A cable that drops and comes back while its screen is dark — some
        // monitors do it as they fall asleep — does not light it.
        self.apply_output_power();
        self.follow_modes();
    }

    /// Tells the clients the modes the screens run in.
    fn follow_modes(&mut self) {
        let mut change = false;
        for (rang, une) in self.sorties.iter_mut().enumerate() {
            let mode = crate::sortie::output_mode(&self.surface, rang);
            if mode == une.mode() {
                continue;
            }
            une.poignee
                .change_current_state(Some(mode), None, None, None);
            une.degats = OutputDamageTracker::from_output(&une.poignee);
            change = true;
        }
        if change {
            self.arrange_layout();
            self.remeasure();
            self.aim_cameras(true);
        }
        self.redraw();
        // An image asked for in the dark is still waiting: no scan will come
        // to wake it.
        self.render_if_ready();
    }

    /// The lock surface of this output.
    pub fn lock_surface_of(&self, rang: usize) -> Option<WlSurface> {
        let sortie = self.sorties[rang].rang;
        let mut vivantes = self.surfaces_verrou.iter().filter(|s| s.alive());
        let sienne = vivantes.find(|s| s.sortie == sortie)?;
        Some(sienne.wl_surface().clone())
    }

    /// An output leaves: its layers close, and the mouse goes to the first
    /// that stays.
    pub fn leave_output(&mut self, rang: usize) {
        self.rehome_pinned(rang);
        let poignee = self.sorties[rang].poignee.clone();
        let mut carte = smithay::desktop::layer_map_for_output(&poignee);
        let couches: Vec<_> = carte.layers().cloned().collect();
        for couche in couches {
            carte.unmap_layer(&couche);
            couche.layer_surface().send_close();
        }
        drop(carte);
        let sien = self.sorties[rang].rang;
        self.surfaces_verrou.retain(|s| s.sortie != sien);
        if self.souris_sur == sien {
            self.leave_edges();
            self.prise = None;
            self.glisse = None;
            let accueil = usize::from(rang == 0);
            self.souris_sur = self.sorties[accueil].rang;
            self.souris = None;
            if let Some(curseur) = &mut self.curseur {
                let vue = self.sorties[accueil].vue().to_f64();
                curseur.position = vue.downscale(2.0).to_point();
            }
        }
    }

    /// The rank of the output that carries this layer.
    pub fn layer_output(&self, surface: &WlSurface) -> Option<usize> {
        self.sorties.iter().position(|une| {
            let carte = smithay::desktop::layer_map_for_output(&une.poignee);
            carte.layers().any(|couche| couche.wl_surface() == surface)
        })
    }
}
