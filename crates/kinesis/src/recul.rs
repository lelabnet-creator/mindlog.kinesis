//! The semantic zoom of the plane (ZOO-1), from 150 % down to 10 %.
//!
//! The lens of the accessibility magnifies the image of a view; this one
//! steps back from the plane itself, and shows more of it. The bars stay in
//! front, at their size. Under one hundred, each screen is a card with its
//! name; when the text of the windows can no longer be read, their titles
//! stand over them, always at the size of a text. The plane without an edge
//! has no screens: only the places somebody chose say their name there.
//!
//! The atlas (ZOO-2) is the level where every screen fits. From that far, a
//! window is carried to another screen by hand.
//!
//! At one hundred, nothing of this is on the way: the image is drawn as if
//! the zoom did not exist.

use kinesis_core::{Case, Fenetre as Numero, Point as PointDuPlan};
use kinesis_motion::Ressort;
use smithay::backend::renderer::Renderer as _;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::{CommitCounter, DamageSnapshot};
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};

use crate::departs::paint;
use crate::etat::Kinesis;
use crate::reglages::Decor;
use crate::rendu::Element;

/// The level where the plane is drawn as it is.
pub const CENT: f64 = 100.0;

/// Under this one, the windows are told by their titles, and a click goes to
/// them instead of into them.
pub const TITRES: f64 = 0.6;

/// The weight of the atlas once it is open.
const PLEIN: f64 = 10_000.0;

/// The size of the texts, in logical pixels, and the room around them.
const TEXTE: u32 = 16;
const MARGE: i32 = 6;

/// The colors, premultiplied: the card of a screen, its rim, the one of the
/// active screen, and what lies under a text.
const CARTE: [f32; 4] = [0.02, 0.03, 0.05, 0.35];
const LISERE: [f32; 4] = [0.25, 0.28, 0.34, 0.8];
const LISERE_ACTIF: [f32; 4] = [0.45, 0.93, 0.76, 1.0];
const DESSOUS: [f32; 4] = [0.03, 0.04, 0.07, 0.85];
const ENCRE: [f32; 3] = [0.92, 0.95, 0.98];

/// The grid the screens stand on: a hint of a line, premultiplied, and the
/// level where it is all there.
const TRAME: [f32; 4] = [0.17, 0.18, 0.2, 0.2];
const TRAME_PLEINE: f64 = 0.8;
/// More lines than this on a side would be a veil, not a grid.
const TRAITS: f64 = 100.0;

/// The level of the zoom of the plane, held by the compositor.
pub struct Recul {
    /// In percents, on its way to the asked one.
    niveau: Ressort,
    /// The `rang` of the output that steps back.
    sortie: u32,
    /// The point of the plane the atlas is centered on, while it is open.
    atlas: Option<Point<f64, Logical>>,
    /// The last one, and how much of it the view follows, on its way.
    centre: Point<f64, Logical>,
    poids: Ressort,
    /// The window the mouse carries.
    porte: Option<Porte>,
    /// The button whose press was taken: its release is too.
    pub bouton: Option<u32>,
    /// Where this button went down, with no window in hand: a click goes
    /// there, unless the hand leads the view.
    vide: Option<Point<f64, Logical>>,
}

impl Default for Recul {
    fn default() -> Self {
        Self {
            niveau: Ressort::immobile(CENT, 1.0),
            sortie: 0,
            atlas: None,
            centre: Point::default(),
            poids: Ressort::immobile(0.0, 1.0),
            porte: None,
            bouton: None,
            vide: None,
        }
    }
}

impl Recul {
    /// The session was locked under the hand: what it held stays in place.
    pub fn forget_press(&mut self) {
        self.bouton = None;
        self.porte = None;
        self.vide = None;
    }

    /// True while a press without a window in hand may still be a click.
    pub fn may_click(&self) -> bool {
        self.vide.is_some()
    }
}

/// A window carried over the plane, from one of its points to another.
#[derive(Clone, Copy)]
struct Porte {
    numero: Numero,
    depart: Point<f64, Logical>,
    ici: Point<f64, Logical>,
    /// The mouse went far enough: it is no longer a click.
    partie: bool,
}

/// What a shortcut asks of the zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pas {
    Plus,
    Moins,
    /// This level, in percents.
    A(f64),
    /// That many times larger, around the mouse.
    Fois(f64),
}

/// The next step from this level, or the level itself at the end of the
/// way. One hundred is always a step.
fn next_step(etapes: &[u32], depuis: f64, avant: bool) -> f64 {
    let etapes = etapes.iter().map(|e| f64::from(*e)).chain([CENT]);
    if avant {
        etapes.filter(|e| *e > depuis).reduce(f64::min)
    } else {
        etapes.filter(|e| *e < depuis).reduce(f64::max)
    }
    .unwrap_or(depuis)
}

/// Where the lines of the grid cross this stretch of the plane: in the middle
/// of the gap between two cells.
fn grid_lines(debut: f64, longueur: f64, cellule: f64, ecart: f64) -> Vec<f64> {
    let pas = cellule + ecart;
    if pas <= 0.0 || longueur / pas > TRAITS {
        return Vec::new();
    }
    let premier = ((debut + ecart / 2.0) / pas).ceil();
    std::iter::successors(Some(premier), |rang| Some(rang + 1.0))
        .map(|rang| rang * pas - ecart / 2.0)
        .take_while(|place| *place < debut + longueur)
        .collect()
}

/// How far the drawn plane stands from the one at one hundred, in the
/// coordinates of the view: its middle stays when stepping back, the point
/// under the mouse when coming closer.
fn offset(
    facteur: f64,
    vue: Size<f64, Logical>,
    souris: Point<f64, Logical>,
) -> Point<f64, Logical> {
    let fixe = if facteur > 1.0 {
        souris
    } else {
        vue.downscale(2.0).to_point()
    };
    fixe.upscale(1.0 - 1.0 / facteur)
}

/// A text laid over the plane, and where its middle goes, in pixels of the
/// view.
struct Etiquette {
    texte: String,
    milieu: Point<i32, Physical>,
    /// The width it may take.
    largeur: i32,
}

/// The view that stepped back: what the scene draws instead of the plain
/// one.
pub struct VueReculee {
    pub vue: Point<i32, Physical>,
    /// The pixels of the screen for one pixel of the plane.
    pub echelle: f64,
    /// The decor without the blur, which only knows the plain view.
    pub decor: Decor,
    /// The window in the hand, and how far from its place.
    pub portee: Option<(Numero, Point<i32, Logical>)>,
    /// The screens, and whether each is the active one.
    cartes: Vec<(Rectangle<i32, Physical>, bool)>,
    /// The lines of the grid, and how much of them shows.
    trame: Vec<Rectangle<i32, Physical>>,
    presence: f32,
    etiquettes: Vec<Etiquette>,
    /// The corner and the scale the background is drawn from.
    pub fond: (Point<i32, Physical>, f64),
    /// The ball these screens are rolled on.
    pub globe: Option<crate::globe::Globe>,
}

impl Kinesis {
    /// How much larger than one this output draws the plane.
    pub fn plane_factor(&self, rang: usize) -> f64 {
        if self.verrouille || self.sorties[rang].rang != self.recul.sortie {
            return 1.0;
        }
        self.recul.niveau.position / CENT
    }

    /// Where the middle of this output looks on its plane, the atlas open or
    /// not, counted from the first cell.
    pub fn looked_at(&self, rang: usize) -> PointDuPlan {
        let (ici, saut) = (self.drift_of(rang), self.atlas_shift(rang));
        PointDuPlan {
            x: (ici.x + saut.x).round(),
            y: (ici.y + saut.y).round(),
        }
    }

    /// How open the atlas is, from 0 to 1.
    pub fn atlas_weight(&self) -> f64 {
        self.recul.poids.position / PLEIN
    }

    /// How far the middle of what shows is from the one of the view: the
    /// atlas looks at all the screens. A globe turns under the view instead.
    fn atlas_shift(&self, rang: usize) -> Point<f64, Logical> {
        if self.globe_of(rang).is_some() {
            return Point::default();
        }
        let vue = self.sorties[rang].vue().to_f64();
        let milieu = self.view_of(rang) + vue.downscale(2.0).to_point();
        (self.recul.centre - milieu).upscale(self.recul.poids.position / PLEIN)
    }

    /// The point of the view, at one hundred, that shows at this place of
    /// the screen.
    pub fn through_plane(&self, ecran: Point<f64, Logical>) -> Point<f64, Logical> {
        let rang = self.mouse_output();
        let facteur = self.plane_factor(rang);
        if facteur == 1.0 {
            return ecran;
        }
        let vue = self.sorties[rang].vue().to_f64();
        if let Some(boule) = self.ball_of(rang) {
            let milieu = vue.downscale(2.0).to_point();
            return milieu + boule.to_plane(ecran - milieu);
        }
        let decalage = if facteur < 1.0 {
            self.atlas_shift(rang)
        } else {
            Point::default()
        };
        offset(facteur, vue, ecran) + decalage + ecran.downscale(facteur)
    }

    /// The other way: where a point of the view shows on the screen.
    pub fn on_glass(&self, sur_vue: Point<f64, Logical>) -> Point<f64, Logical> {
        let rang = self.mouse_output();
        let facteur = self.plane_factor(rang);
        if facteur >= 1.0 {
            // The point under the mouse is the fixed one.
            return sur_vue;
        }
        let vue = self.sorties[rang].vue().to_f64();
        if let Some(boule) = self.ball_of(rang) {
            let milieu = vue.downscale(2.0).to_point();
            return milieu + boule.to_glass(sur_vue - milieu);
        }
        (sur_vue - offset(facteur, vue, sur_vue) - self.atlas_shift(rang)).upscale(facteur)
    }

    /// Changes the level with the mouse held in place on the screen.
    fn move_level(&mut self, change: impl FnOnce(&mut Recul)) {
        let sur_ecran = self.souris.map(|souris| self.on_glass(souris));
        change(&mut self.recul);
        self.souris = sur_ecran.map(|point| self.through_plane(point));
    }

    /// Steps back from the plane, or comes closer.
    pub fn plane_zoom(&mut self, pas: Pas) {
        let pas = match pas {
            Pas::Fois(fois) if self.zoom_plane_by(fois) => return,
            Pas::Fois(fois) if fois < 1.0 => Pas::Moins,
            Pas::Fois(_) => Pas::Plus,
            autre => autre,
        };
        let reglages = &self.configuration.reglages;
        let depuis = self.recul.niveau.cible;
        let voulu = match pas {
            Pas::Fois(_) => return,
            Pas::Plus => next_step(&reglages.zoom.plan, depuis, true),
            Pas::Moins => next_step(&reglages.zoom.plan, depuis, false),
            Pas::A(niveau) => niveau.clamp(5.0, 400.0),
        };
        if voulu != depuis || self.recul.atlas.is_some() {
            self.aim_level(voulu, None);
        }
    }

    /// Opens the atlas, every screen at once, or closes it on the active
    /// one (ZOO-2).
    pub fn toggle_atlas(&mut self) {
        if self.recul.atlas.is_some() {
            self.aim_level(CENT, None);
        } else {
            self.open_atlas(self.mouse_output());
        }
    }

    /// Fits all the screens in this output, with half a cell around: the
    /// free places are places to drop a window on.
    fn open_atlas(&mut self, rang: usize) {
        if let Some(niveau) = self.globe_level(rang) {
            let vue = self.sorties[rang].vue().to_f64();
            let milieu = self.view_of(rang) + vue.downscale(2.0).to_point();
            self.aim_level((niveau * CENT).clamp(5.0, 50.0), Some(milieu));
            // The ball shows every side: each screen on its own.
            self.arrange();
            return;
        }
        let (plan, vue) = (self.monde.plan(), self.sorties[rang].vue().to_f64());
        let boites = self.screen_boxes(rang).into_iter().map(|(.., boite)| boite);
        let montre = self.screen_on(rang);
        // Without an edge, all there is to see is the windows, wherever they
        // are.
        let fenetres = match self.monde.is_boundless(montre) {
            true => {
                let reperes = self.landmark_boxes(rang).into_iter();
                let boites = reperes.map(|(_, boite)| boite);
                let boites = boites.chain(self.plane_extent(montre));
                boites.reduce(Rectangle::merge)
            }
            false => None,
        };
        let marge = if fenetres.is_some() { 0.15 } else { 1.0 };
        let ici = Rectangle::new(self.view_of(rang), vue);
        let tout = fenetres.or_else(|| boites.reduce(Rectangle::merge));
        let tout = tout.unwrap_or(ici);
        let largeur = tout.size.w + marge * (plan.largeur + plan.ecart);
        let hauteur = tout.size.h + marge * (plan.hauteur + plan.ecart);
        let niveau = (vue.w / largeur).min(vue.h / hauteur) * CENT;
        let centre = tout.loc + tout.size.downscale(2.0).to_point();
        self.aim_level(niveau.clamp(5.0, 50.0), Some(centre));
    }

    /// Closes the atlas without moving what it shows: the view goes where it
    /// looked, and the level stays. Nothing without it.
    pub fn land_atlas(&mut self, rang: usize) {
        if self.sorties[rang].rang != self.recul.sortie || self.recul.poids.position == 0.0 {
            return;
        }
        let saut = self.atlas_shift(rang);
        let verre = self.souris.map(|souris| self.on_glass(souris));
        self.recul.atlas = None;
        self.recul.poids.poser(0.0, 0.0);
        let niveau = self.recul.niveau.position;
        self.recul.niveau.poser(niveau, 0.0);
        self.shift_view(rang, (saut.x, saut.y));
        self.souris = verre.map(|point| self.through_plane(point));
    }

    /// The level follows the hand on this output from now on: the lens
    /// closes, and another output that stepped back comes to one hundred.
    /// Returns the level, in percents.
    pub fn take_level(&mut self, rang: usize) -> f64 {
        self.set_zoom(1.0);
        let sortie = self.sorties[rang].rang;
        if self.recul.sortie != sortie {
            self.recul.atlas = None;
            self.recul.poids.poser(0.0, 0.0);
            self.recul.niveau.poser(CENT, 0.0);
            self.recul.sortie = sortie;
        }
        self.recul.niveau.position
    }

    /// Draws the plane that many times larger, under this ceiling, with the
    /// point under the mouse held in place.
    pub fn scale_plane(&mut self, rang: usize, rapport: f64, plafond: f64) {
        let avant = self.recul.niveau.position;
        let etapes = &self.configuration.reglages.zoom.plan;
        let plancher = etapes.iter().map(|e| f64::from(*e)).fold(CENT, f64::min);
        let voulu = (avant * rapport).clamp(plancher.min(avant), plafond.max(avant));
        let verre = self.on_glass(self.mouse_or_center());
        // Stepping back turns around the middle of the view: the view goes
        // the way that is missing for the mouse. Closer than one hundred, the
        // mouse is the fixed point already.
        let loin = |niveau: f64| (CENT / niveau).max(1.0);
        let part = loin(avant) - loin(voulu);
        let vue = self.sorties[rang].vue().to_f64();
        let (x, y) = (verre.x - vue.w / 2.0, verre.y - vue.h / 2.0);
        self.recul.niveau.poser(voulu, 0.0);
        self.shift_view(rang, (x * part, y * part));
        if self.souris.is_some() {
            self.souris = Some(self.through_plane(verre));
        }
    }

    fn aim_level(&mut self, voulu: f64, atlas: Option<Point<f64, Logical>>) {
        let reglages = &self.configuration.reglages;
        let repos = !self.plane_moves() && self.recul.niveau.cible == CENT;
        let (immobile, raideur) = (reglages.animations.still(), reglages.camera_stiffness());
        // One zoom at a time: the lens closes.
        self.set_zoom(1.0);
        if repos {
            self.recul.sortie = self.sorties[self.mouse_output()].rang;
        }
        if !self.is_moving() {
            self.derniere_image = None;
        }
        self.move_level(|recul| {
            recul.atlas = atlas;
            recul.centre = atlas.unwrap_or(recul.centre);
            let poids = if atlas.is_some() { PLEIN } else { 0.0 };
            for (ressort, but) in [(&mut recul.niveau, voulu), (&mut recul.poids, poids)] {
                ressort.raideur = raideur;
                ressort.cible = but;
                if immobile {
                    ressort.poser(but, 0.0);
                }
            }
        });
        self.redraw();
    }

    /// Brings the level to this instant. True, some way remains.
    pub fn advance_plane(&mut self, dt: f64) -> bool {
        if !self.plane_moves() {
            return false;
        }
        self.move_level(|recul| {
            recul.niveau.avancer(dt);
            recul.poids.avancer(dt);
            // Together: one landed before the other would make a jump.
            if recul.niveau.arrive() && recul.poids.arrive() {
                recul.niveau.conclure();
                recul.poids.conclure();
            }
        });
        self.plane_moves()
    }

    pub fn plane_moves(&self) -> bool {
        [&self.recul.niveau, &self.recul.poids]
            .iter()
            .any(|ressort| ressort.position != ressort.cible)
    }

    /// A press while the windows are told by their titles. The left button
    /// takes the window under it, to carry it; anywhere else, and with the
    /// other buttons everywhere, the hand leads the view. Released without a
    /// move, it is a click: see [`Self::go_from_afar`]. True when taken.
    pub fn press_on_plane(&mut self, bouton: u32, point: Point<f64, Logical>) -> bool {
        let rang = self.mouse_output();
        if self.plane_factor(rang) >= TITRES {
            return false;
        }
        let point = self.around(rang, point);
        let visee = self
            .beneath(point)
            .filter(|_| !self.is_off_the_ball(rang))
            .map(|dessous| dessous.numero);
        self.recul.bouton = Some(bouton);
        self.recul.porte = visee
            .filter(|numero| bouton == crate::entrees::BOUTON_GAUCHE && self.can_carry(*numero))
            .map(|numero| Porte {
                numero,
                depart: point,
                ici: point,
                partie: false,
            });
        if self.recul.porte.is_some() {
            return true;
        }
        self.recul.vide = Some(point);
        self.take_view(bouton, false);
        true
    }

    /// A click from afar goes to the window, or to the screen, and back to
    /// one hundred. Beside all of them, it does nothing.
    fn go_from_afar(&mut self, point: Point<f64, Logical>) {
        let rang = self.mouse_output();
        if self.is_off_the_ball(rang) {
            return;
        }
        if let Some(dessous) = self.beneath(point) {
            self.monde.focus(dessous.numero);
            self.arrange();
            self.bring_active();
        } else if self.monde.is_boundless(self.screen_on(rang)) {
            self.look_over(point);
        } else if let Some(case) = self.screen_at(point) {
            self.visit_cell(case);
        } else {
            return;
        }
        self.plane_zoom(Pas::A(CENT));
    }

    /// The hand that pressed from afar moved: it was no click, it leads the
    /// view from here. Nothing without such a press.
    pub fn lead_from_afar(&mut self) {
        if self.recul.vide.take().is_none() {
            return;
        }
        let rang = self.mouse_output();
        let ici = self.screen_on(rang);
        if self.monde.is_boundless(ici) {
            return;
        }
        // The view joins a screen of this monitor once released.
        self.monde.goto(ici);
        // A ball turns under the view; flat, the atlas would hold it still.
        if self.globe_of(rang).is_none() {
            self.land_atlas(rang);
        }
    }

    /// Brings the view around this point of its plane without an edge.
    fn look_over(&mut self, point: Point<f64, Logical>) {
        let hote = self.screen_on(self.mouse_output());
        self.monde.goto(hote);
        let plan = self.monde.plan();
        let coin = plan.origin(self.monde.cell_of(hote).unwrap_or_default());
        self.look_at(PointDuPlan {
            x: point.x - coin.x - plan.largeur / 2.0,
            y: point.y - coin.y - plan.hauteur / 2.0,
        });
    }

    /// True for a window that lives on a screen, awake.
    fn can_carry(&self, numero: Numero) -> bool {
        !self.monde.is_pinned(numero) && self.fenetres.iter().any(|f| f.numero == numero)
    }

    /// The mouse moves with a window in hand: it follows. True when there is
    /// one.
    pub fn carry_on_plane(&mut self, point: Point<f64, Logical>) -> bool {
        let facteur = self.plane_factor(self.mouse_output());
        let point = self.around(self.mouse_output(), point);
        let seuil = f64::from(self.configuration.reglages.souris.seuil_de_glisse).max(4.0);
        let Some(porte) = &mut self.recul.porte else {
            return false;
        };
        porte.ici = point;
        let chemin = (point - porte.depart).upscale(facteur);
        porte.partie |= chemin.x.hypot(chemin.y) > seuil;
        self.redraw();
        true
    }

    /// The button that pressed on the plane is released. True when it was
    /// taken.
    pub fn release_on_plane(&mut self, bouton: u32) -> bool {
        let Some(tenu) = self.recul.bouton.take_if(|tenu| *tenu == bouton) else {
            return false;
        };
        if let Some(la) = self.recul.vide.take() {
            self.go_from_afar(la);
        }
        let Some(porte) = self.recul.porte.take().filter(|_| tenu == bouton) else {
            return true;
        };
        // Closed in the meantime.
        if !self.can_carry(porte.numero) {
            return true;
        }
        if porte.partie {
            self.drop_on_plane(porte);
        } else {
            self.monde.focus(porte.numero);
            self.arrange();
            self.bring_active();
            self.plane_zoom(Pas::A(CENT));
        }
        true
    }

    /// The places somebody chose on the plane this output shows, and what the
    /// view shows from each.
    fn landmark_boxes(&self, rang: usize) -> Vec<(u32, Rectangle<f64, Logical>)> {
        let hote = self.screen_on(rang);
        let milieu = self.middle_of(rang, hote);
        let vue = self.sorties[rang].vue().to_f64();
        let places = self.monde.places_of(hote).into_iter().flatten();
        places
            .filter_map(|numero| Some((numero, self.monde.landmark(numero)?)))
            .map(|(numero, la)| {
                let coin = (milieu.x + la.x, milieu.y + la.y);
                (numero, Rectangle::new(coin.into(), vue))
            })
            .collect()
    }

    /// The cell of the plane this point is the closest to.
    fn cell_under(&self, point: Point<f64, Logical>) -> Case {
        let plan = self.monde.plan();
        plan.closest(PointDuPlan {
            x: point.x - plan.largeur / 2.0,
            y: point.y - plan.hauteur / 2.0,
        })
    }

    /// Leaves the window on the screen under it, new if the place was free.
    fn drop_on_plane(&mut self, porte: Porte) {
        let case = self.cell_under(porte.ici);
        let montre = self.screen_on(self.mouse_output());
        let vers = match self.monde.is_boundless(montre) {
            true => Some(montre),
            false => self.monde.screen_at(case),
        };
        let Some(vers) = vers.or_else(|| self.monde.create(case)) else {
            return;
        };
        if self.monde.screen_of(porte.numero) != Some(vers) {
            self.monde.send_to(porte.numero, vers);
        } else if self.is_floating(porte.numero)
            && let Some(jeton) = self.monde.aim_at(porte.numero)
        {
            let chemin = porte.ici - porte.depart;
            self.monde.push((chemin.x, chemin.y));
            self.monde.restore(jeton);
        }
        self.arrange();
        if self.recul.atlas.is_some() {
            let sienne = |une: &crate::sortie::Sortie| une.rang == self.recul.sortie;
            let rang = self.sorties.iter().position(sienne);
            self.open_atlas(rang.unwrap_or(0));
        }
    }

    /// The screens of the plane this output steps back from, and the box each
    /// one shows: those of its universe, or those that have none.
    fn screen_boxes(&self, rang: usize) -> Vec<(u32, Case, Rectangle<f64, Logical>)> {
        let plan = self.monde.plan();
        let bloc = |numero| self.monde.universe_of(numero).map(|(bloc, ..)| bloc);
        let sien = bloc(self.screen_on(rang));
        self.monde
            .screens()
            .filter(|(numero, ..)| bloc(*numero) == sien)
            // A plane without an edge has none.
            .filter(|(numero, ..)| !self.monde.is_boundless(*numero))
            .map(|(numero, case, _)| {
                let vue = self.view_size_of(numero).to_f64();
                let coin = plan.frame_of(case, vue.into());
                (numero, case, Rectangle::new((coin.x, coin.y).into(), vue))
            })
            .collect()
    }

    /// The screen that holds this point of the plane.
    fn screen_at(&self, point: Point<f64, Logical>) -> Option<Case> {
        let boites = self.screen_boxes(self.mouse_output());
        let (_, case, _) = boites
            .into_iter()
            .find(|(.., boite)| boite.contains(point))?;
        Some(case)
    }

    /// What this output draws when it stepped back; none, at one hundred.
    pub fn stepped_back(&self, rang: usize) -> Option<VueReculee> {
        let facteur = self.plane_factor(rang);
        if facteur == 1.0 {
            return None;
        }
        let une = &self.sorties[rang];
        let globe = self.globe_view(rang);
        let echelle = globe.map_or(une.echelle() * facteur, |globe| globe.echelle);
        let souris = if rang == self.mouse_output() {
            self.mouse_or_center()
        } else {
            une.vue().to_f64().downscale(2.0).to_point()
        };
        let mut coin = self.view_of(rang) + offset(facteur, une.vue().to_f64(), souris);
        if facteur < 1.0 {
            coin += self.atlas_shift(rang);
        }
        // The background does not roll with the screens.
        let echelle_fond = une.echelle() * facteur;
        let fond = (coin.to_physical(echelle_fond).to_i32_round(), echelle_fond);
        coin = globe.map_or(coin, |globe| globe.plat.loc);
        let porte = self.recul.porte.filter(|porte| porte.partie);
        let portee = porte.map(|porte| {
            let chemin = porte.ici - porte.depart;
            (porte.numero, chemin.to_i32_round())
        });
        let vue: Point<i32, Physical> = coin.to_physical(echelle).to_i32_round();
        let a_l_ecran = |boite: Rectangle<f64, Logical>| {
            let mut boite: Rectangle<i32, Physical> = boite.to_physical_precise_round(echelle);
            boite.loc -= vue;
            boite
        };
        let mut decor = self.configuration.reglages.decor.clone();
        decor.flou.actif = false;
        let mut cartes = Vec::new();
        let mut etiquettes = Vec::new();
        let mut trame = Vec::new();
        if facteur < 1.0 {
            let plan = self.monde.plan();
            let montre = globe.map_or(une.vue().to_f64().downscale(facteur), |g| g.plat.size);
            let ecran: Size<i32, Physical> = montre.to_physical_precise_round(echelle);
            let textes = globe.map_or(une.echelle(), |globe| globe.textes);
            let trait_ = (textes.round() as i32).max(1);
            let sans_bord = self.monde.is_boundless(self.screen_on(rang));
            let colonnes = match sans_bord {
                true => Vec::new(),
                false => grid_lines(coin.x, montre.w, plan.largeur, plan.ecart),
            };
            let lignes = match sans_bord {
                true => Vec::new(),
                false => grid_lines(coin.y, montre.h, plan.hauteur, plan.ecart),
            };
            for x in colonnes {
                let x = ((x - coin.x) * echelle).round() as i32;
                trame.push(Rectangle::new((x, 0).into(), (trait_, ecran.h).into()));
            }
            for y in lignes {
                let y = ((y - coin.y) * echelle).round() as i32;
                trame.push(Rectangle::new((0, y).into(), (ecran.w, trait_).into()));
            }
            let ligne = (f64::from(TEXTE) * textes) as i32 + 2 * MARGE;
            // The lit card says where the window in the hand would land.
            let vise = porte
                .filter(|_| !sans_bord)
                .map(|porte| self.cell_under(porte.ici));
            let actif = self.active_number();
            if let Some(case) = vise.filter(|case| self.monde.screen_at(*case).is_none()) {
                let vue = une.vue().to_f64();
                let coin = self.monde.plan().frame_of(case, vue.into());
                let libre = Rectangle::new((coin.x, coin.y).into(), vue);
                cartes.push((a_l_ecran(libre), true));
            }
            for (numero, case, boite) in self.screen_boxes(rang) {
                let carte = a_l_ecran(boite);
                let nom = self.screen_name(numero);
                etiquettes.push(Etiquette {
                    texte: nom.map_or_else(|| self.local_name(numero), str::to_owned),
                    // Just inside its top: the gap between two screens is
                    // too thin for it.
                    milieu: (carte.loc.x + carte.size.w / 2, carte.loc.y + ligne / 2).into(),
                    largeur: carte.size.w,
                });
                let allumee = vise.map_or(numero == actif, |vise| vise == case);
                cartes.push((carte, allumee));
            }
            for (numero, boite) in self.landmark_boxes(rang) {
                let boite = a_l_ecran(boite);
                let rang = self.local_name(numero);
                etiquettes.push(Etiquette {
                    texte: match self.screen_name(numero) {
                        Some(nom) => format!("{rang} · {nom}"),
                        None => rang,
                    },
                    milieu: (boite.loc.x + boite.size.w / 2, boite.loc.y + ligne / 2).into(),
                    largeur: boite.size.w.max(ligne),
                });
            }
        }
        if facteur < TITRES {
            let mut dessus: Vec<Rectangle<i32, Physical>> = Vec::new();
            // The one in the hand is over the others.
            let mut fenetres: Vec<_> = self.visible_windows().collect();
            fenetres.sort_by_key(|(suivie, _)| portee.is_none_or(|(n, _)| n != suivie.numero));
            for (suivie, place) in fenetres {
                let mut boite = suivie.place_now(place).boite;
                if let Some((_, chemin)) = portee.filter(|(n, _)| *n == suivie.numero) {
                    boite.loc += chemin;
                }
                let boite = a_l_ecran(boite.to_f64());
                let milieu = boite.loc + boite.size.downscale(2).to_point();
                // Under another window, its title would be read as the one
                // of the other.
                if !dessus.iter().any(|autre| autre.contains(milieu)) {
                    let (classe, titre) = suivie.names();
                    let court = classe.rsplit('.').next().unwrap_or_default();
                    // Far away, the program says more than half a title.
                    let texte = if titre.is_empty() || facteur < 0.2 && !court.is_empty() {
                        court.to_owned()
                    } else {
                        titre
                    };
                    etiquettes.push(Etiquette {
                        texte,
                        milieu,
                        largeur: boite.size.w,
                    });
                }
                dessus.push(boite);
            }
        }
        Some(VueReculee {
            vue,
            echelle,
            decor,
            portee,
            cartes,
            trame,
            globe,
            fond,
            presence: ((1.0 - facteur) / (1.0 - TRAME_PLEINE)).clamp(0.0, 1.0) as f32,
            etiquettes,
        })
    }
}

impl VueReculee {
    /// The titles and the names, over the plane.
    pub(crate) fn labels(&self, moteur: &mut GlesRenderer, echelle: f64) -> Vec<Element> {
        let mut elements = Vec::new();
        for etiquette in &self.etiquettes {
            let Some((dessin, taille)) = label(etiquette, echelle) else {
                continue;
            };
            let coin = etiquette.milieu - taille.downscale(2).to_point();
            if let Ok(texte) = MemoryRenderBufferRenderElement::from_buffer(
                moteur,
                coin.to_f64(),
                &dessin,
                None,
                None,
                None,
                Kind::Unspecified,
            ) {
                elements.push(Element::Annonce(texte));
            }
            let marge = Point::from((MARGE, MARGE / 2));
            let fond = Rectangle::new(coin - marge, taille + marge.upscale(2).to_size());
            elements.push(flat(fond, DESSOUS));
        }
        elements
    }

    /// The cards of the screens, under the windows, and the grid under them.
    pub(crate) fn cards(&self) -> Vec<Element> {
        let mut elements = Vec::new();
        for (carte, actif) in &self.cartes {
            let (trait_, couleur) = if *actif {
                (3, LISERE_ACTIF)
            } else {
                (1, LISERE)
            };
            let (l, h) = (carte.size.w, carte.size.h);
            for (x, y, l, h) in [
                (0, 0, l, trait_),
                (0, h - trait_, l, trait_),
                (0, 0, trait_, h),
                (l - trait_, 0, trait_, h),
            ] {
                let cote = Rectangle::new(carte.loc + Point::from((x, y)), (l, h).into());
                elements.push(flat(cote, couleur));
            }
            elements.push(flat(*carte, CARTE));
        }
        let couleur = TRAME.map(|part| part * self.presence);
        elements.extend(self.trame.iter().map(|trait_| flat(*trait_, couleur)));
        elements
    }

    /// The windows, drawn at this scale into one image. Far away, twice as
    /// large as shown: a smaller step for the sampling, which only looks at
    /// four pixels.
    pub(crate) fn flatten(
        &self,
        moteur: &mut GlesRenderer,
        taille: Size<i32, Physical>,
        echelle_ecran: f64,
        pieces: impl FnOnce(
            &mut GlesRenderer,
            Point<i32, Physical>,
            Size<i32, Physical>,
            f64,
        ) -> Vec<Element>,
    ) -> Option<Element> {
        let fois = if self.globe.is_none() && self.echelle < 0.5 && taille.w <= 4096 {
            2
        } else {
            1
        };
        let (vue, echelle) = (self.vue.upscale(fois), self.echelle * f64::from(fois));
        let grande = taille.upscale(fois);
        let pieces = pieces(moteur, vue, grande, echelle);
        let texture = paint(moteur, &pieces, grande, echelle)?;
        Some(Element::Flou(
            TextureRenderElement::from_texture_with_damage(
                Id::new(),
                moteur.context_id(),
                Point::default(),
                texture,
                1,
                Transform::Normal,
                None,
                Some(Rectangle::from_size((grande.w, grande.h).into()).to_f64()),
                Some(taille.to_f64().to_logical(echelle_ecran).to_i32_round()),
                None,
                DamageSnapshot::empty(),
                Kind::Unspecified,
            ),
        ))
    }
}

/// A plain rectangle.
fn flat(place: Rectangle<i32, Physical>, couleur: [f32; 4]) -> Element {
    Element::from(SolidColorRenderElement::new(
        Id::new(),
        place,
        CommitCounter::default(),
        couleur,
        Kind::Unspecified,
    ))
}

/// The text of a label and its size, cut with an ellipsis to the width it may
/// take; none when less than three letters would fit.
fn label(etiquette: &Etiquette, echelle: f64) -> Option<(MemoryRenderBuffer, Size<i32, Physical>)> {
    let (chasse, hauteur) = crate::decor::text_step(TEXTE, echelle);
    let place = usize::try_from((etiquette.largeur - 2 * MARGE) / chasse).ok()?;
    let texte: String = crate::lettres::drawable(&etiquette.texte).collect();
    let texte = if texte.chars().count() <= place {
        texte
    } else if place >= 3 {
        let debut: String = texte.chars().take(place - 1).collect();
        format!("{}…", debut.trim_end())
    } else {
        return None;
    };
    let largeur = i32::try_from(texte.chars().count()).ok()? * chasse;
    let (dessin, _) = crate::decor::texte_bande(&texte, ENCRE, TEXTE, largeur, hauteur, echelle)?;
    Some((dessin, (largeur, hauteur).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_go_through_one_hundred() {
        let etapes = [75, 10, 150, 25, 50];
        let mut niveau = CENT;
        let mut vus = Vec::new();
        for _ in 0..6 {
            niveau = next_step(&etapes, niveau, false);
            vus.push(niveau);
        }
        assert_eq!(vus, [75.0, 50.0, 25.0, 10.0, 10.0, 10.0]);
        vus.clear();
        for _ in 0..6 {
            niveau = next_step(&etapes, niveau, true);
            vus.push(niveau);
        }
        assert_eq!(vus, [25.0, 50.0, 75.0, 100.0, 150.0, 150.0]);
    }

    #[test]
    fn the_grid_runs_in_the_gaps() {
        // Cells of 1920 with 120 between them: a line 60 before each.
        assert_eq!(
            grid_lines(-500.0, 5000.0, 1920.0, 120.0),
            [-60.0, 1980.0, 4020.0]
        );
        // The same lines, wherever one looks from.
        assert_eq!(grid_lines(1980.0, 100.0, 1920.0, 120.0), [1980.0]);
        assert!(grid_lines(0.0, 1900.0, 1920.0, 120.0).is_empty());
        // Neither an endless loop nor a veil.
        assert!(grid_lines(0.0, 1e6, 10.0, 0.0).is_empty());
        assert!(grid_lines(0.0, 100.0, 0.0, 0.0).is_empty());
    }

    #[test]
    fn a_text_is_cut_to_its_window_or_left_out() {
        let dit = |texte: &str, largeur| {
            let etiquette = Etiquette {
                texte: texte.to_owned(),
                milieu: Point::default(),
                largeur,
            };
            label(&etiquette, 1.0).map(|(_, taille)| taille.w)
        };
        let (chasse, _) = crate::decor::text_step(TEXTE, 1.0);
        assert_eq!(dit("kitty", 400), Some(5 * chasse));
        assert_eq!(
            dit("un-titre-bien-long", 10 * chasse + 12),
            Some(10 * chasse)
        );
        assert_eq!(dit("kitty", 2 * chasse + 12), None);
        assert_eq!(dit("1", chasse + 12), Some(chasse));
    }
}
