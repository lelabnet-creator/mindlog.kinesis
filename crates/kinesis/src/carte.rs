//! The map of the free plan (DISP-11): every window of the plane in a corner
//! of the view, its islands, and what each monitor sees of it. A press on it
//! leads the view there.
//!
//! The plane is bare unless somebody asks for it (MLG-860): `free.minimap`
//! says when it shows, and it costs nothing the rest of the time.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use kinesis_core::{Fenetre as Numero, Point as PointDuPlan, Rect};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};

use crate::entrees::BOUTON_GAUCHE;
use crate::etat::Kinesis;
use crate::hl::Bascule;
use crate::moteur::Moteur;
use crate::reglages::{CoinDeCarte, MontrerCarte};
use crate::rendu::Element;

/// From the edges of the view, and from the edge of the map to the plane.
const DU_BORD: f64 = 16.0;
const MARGE: f64 = 6.0;
const RAYON: f64 = 8.0;
/// The plane it shows is at least this many views wide: a lone window does
/// not fill it.
const RECUL: f64 = 2.5;
/// How long it stays once the view has stopped.
const MOMENT: Duration = Duration::from_millis(1200);
/// A press that moves less than this is a click, in pixels of the glass.
const CLIC: f64 = 3.0;

/// A window never gets smaller than this, in pixels; under the second one it
/// has no rim.
const POINT: f32 = 2.0;
const AVEC_BORD: f32 = 7.0;

const PLAQUE: [f32; 3] = [0.06, 0.08, 0.09];
const FENETRE: [f32; 3] = [0.3, 0.35, 0.4];
const BORD: [f32; 3] = [0.5, 0.56, 0.62];
const ENDORMIE: [f32; 3] = [0.17, 0.2, 0.23];
const REGARD: [f32; 3] = [0.93, 0.95, 0.96];

type Boite = Rectangle<f64, Logical>;

/// What the session knows of its maps.
#[derive(Default)]
pub(crate) struct Cartes {
    /// An action opened it or closed it, whatever the setting says.
    voulue: Option<bool>,
    /// Where the views were at the last image, and until when what moved
    /// shows.
    vues: Vec<(f64, f64)>,
    fin: Option<Instant>,
    minuterie: Option<RegistrationToken>,
    tenue: Option<Tenue>,
}

/// The press that holds a map. What the map shows stands still meanwhile:
/// the plane would run from under the hand.
struct Tenue {
    bouton: u32,
    rang: usize,
    cadrage: Cadrage,
    depuis: Point<f64, Logical>,
    partie: bool,
}

/// How the plane fits in the map.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cadrage {
    /// The map on the glass, and the part of the plane it shows.
    carte: Boite,
    monde: Boite,
    echelle: f64,
}

impl Cadrage {
    /// All of this, seen from a view of that size.
    fn new(carte: Boite, tout: Boite, vue: Size<f64, Logical>) -> Self {
        let taille = Size::<f64, Logical>::from((
            tout.size.w.max(RECUL * vue.w),
            tout.size.h.max(RECUL * vue.h),
        ));
        let echelle = ((carte.size.w - 2.0 * MARGE) / taille.w)
            .min((carte.size.h - 2.0 * MARGE) / taille.h)
            .max(f64::MIN_POSITIVE);
        let monde = Size::from((carte.size.w / echelle, carte.size.h / echelle));
        let milieu = tout.loc + tout.size.downscale(2.0).to_point();
        Self {
            carte,
            monde: Rectangle::new(milieu - monde.downscale(2.0).to_point(), monde),
            echelle,
        }
    }

    /// This box of the plane, counted from the corner of the map.
    fn on_map(&self, boite: Boite) -> Boite {
        Rectangle::new(
            (boite.loc - self.monde.loc).upscale(self.echelle),
            boite.size.upscale(self.echelle),
        )
    }

    /// The point of the plane under this one of the glass, never beside what
    /// the map shows.
    fn on_plane(&self, sur_vue: Point<f64, Logical>) -> Point<f64, Logical> {
        let dans = (sur_vue - self.carte.loc).downscale(self.echelle);
        let (fin, debut) = (self.monde.size, self.monde.loc);
        debut + Point::from((dans.x.clamp(0.0, fin.w), dans.y.clamp(0.0, fin.h)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Genre {
    Fenetre,
    Active,
    Endormie,
}

/// A map to draw.
#[derive(Debug, Clone)]
pub(crate) struct Carte {
    cadrage: Cadrage,
    /// Counted from its corner, from the lowest window to the highest.
    fenetres: Vec<(Boite, Genre)>,
    /// Each with its color.
    ilots: Vec<(Boite, [f32; 3])>,
    /// What the other monitors see, then what this one does.
    vues: Vec<Boite>,
    couleur: [f32; 3],
    alpha: f32,
}

impl Kinesis {
    /// Opens the map for good, or closes it.
    pub(crate) fn toggle_map(&mut self, bascule: Bascule) {
        let toujours = self.configuration.reglages.libre.carte.montrer == MontrerCarte::Toujours;
        let ouverte = self.cartes.voulue.unwrap_or(toujours);
        if bascule.should_change(ouverte) {
            // Closed, it is again what the setting says, unless that is open.
            self.cartes.voulue = Some(!ouverte).filter(|ouvrir| *ouvrir || toujours);
            self.cartes.fin = None;
        }
        self.redraw();
    }

    /// The views may have moved since the last image: the map shows, for a
    /// moment.
    pub(crate) fn follow_views(&mut self, maintenant: Instant) {
        if self.configuration.reglages.libre.carte.montrer != MontrerCarte::EnChemin {
            return;
        }
        let places = |une: &crate::sortie::Sortie| {
            let [x, y] = &une.camera;
            (x.position, y.position)
        };
        let vues: Vec<_> = self.sorties.iter().map(places).collect();
        if vues == self.cartes.vues {
            return;
        }
        // A monitor more or less is no move.
        let bougent = self.cartes.vues.len() == vues.len();
        self.cartes.vues = vues;
        if !bougent {
            return;
        }
        self.cartes.fin = Some(maintenant + MOMENT);
        if self.cartes.minuterie.is_some() {
            return;
        }
        let minuterie = Timer::from_duration(MOMENT);
        let posee = self.boucle.insert_source(minuterie, |_, (), kinesis| {
            let fin = kinesis.cartes.fin;
            let reste = fin.map(|fin| fin.saturating_duration_since(Instant::now()));
            if let Some(reste) = reste.filter(|reste| !reste.is_zero()) {
                return TimeoutAction::ToDuration(reste);
            }
            kinesis.cartes.minuterie = None;
            kinesis.redraw();
            TimeoutAction::Drop
        });
        self.cartes.minuterie = posee.ok();
    }

    /// How much of the map shows; none when it does not.
    fn map_strength(&self, maintenant: Instant) -> Option<f32> {
        let montrer = self.configuration.reglages.libre.carte.montrer;
        let ouverte = self
            .cartes
            .voulue
            .unwrap_or(montrer == MontrerCarte::Toujours);
        if ouverte || self.cartes.tenue.is_some() {
            return Some(1.0);
        }
        if montrer != MontrerCarte::EnChemin {
            return None;
        }
        let fin = self.cartes.fin?;
        crate::monocle::fading(fin, maintenant, &self.configuration.reglages.animations)
    }

    /// True while the map fades out.
    pub(crate) fn map_fades(&self, maintenant: Instant) -> bool {
        let part = self.map_strength(maintenant);
        part.is_some_and(|part| part < 1.0)
    }

    /// The place of the map on the glass of this output, and how much of it
    /// shows. Only over a plane one goes about, and not from afar: there, the
    /// plane is its own map.
    fn map_place(&self, rang: usize) -> Option<(Boite, f32)> {
        let force = self.map_strength(Instant::now())?;
        let numero = self.screen_on(rang);
        let couvert = self.monde.screen(numero).and_then(|e| e.fullscreen());
        if self.verrouille
            || couvert.is_some()
            || self.plane_factor(rang) != 1.0
            || !self.view_roams(numero)
            || self.globe_of(rang).is_some()
        {
            return None;
        }
        let vue = self.sorties[rang].vue().to_f64();
        let reglages = &self.configuration.reglages.libre.carte;
        let reserve = self.reserves.get(rang).copied().unwrap_or_default();
        let largeur = f64::from(reglages.taille);
        let taille = Size::from((largeur, (largeur * vue.h / vue.w).round()));
        let (gauche, haut) = (reserve.gauche + DU_BORD, reserve.haut + DU_BORD);
        let droite = vue.w - reserve.droite - DU_BORD - taille.w;
        let bas = vue.h - reserve.bas - DU_BORD - taille.h;
        // A view too small for it has none.
        if droite < gauche || bas < haut {
            return None;
        }
        let coin = match reglages.coin {
            CoinDeCarte::HautGauche => (gauche, haut),
            CoinDeCarte::HautDroite => (droite, haut),
            CoinDeCarte::BasGauche => (gauche, bas),
            CoinDeCarte::BasDroite => (droite, bas),
        };
        Some((Rectangle::new(coin.into(), taille), force))
    }

    /// The screens of the plane this output is over: its own, where there is
    /// no edge; those of its universe, or those that have none.
    fn screens_of_plane(&self, rang: usize) -> BTreeSet<u32> {
        let ici = self.screen_on(rang);
        if self.monde.is_boundless(ici) {
            return BTreeSet::from([ici]);
        }
        let bloc = |numero| self.monde.universe_of(numero).map(|(bloc, ..)| bloc);
        let ecrans = self.monde.screens().map(|(numero, ..)| numero);
        ecrans
            .filter(|numero| !self.monde.is_boundless(*numero) && bloc(*numero) == bloc(ici))
            .collect()
    }

    /// The windows of these screens, from the lowest to the highest.
    fn windows_of_plane(&self, ecrans: &BTreeSet<u32>) -> Vec<(Numero, Boite, Genre)> {
        let ecrans = ecrans.iter().filter_map(|n| self.monde.screen(*n));
        let siennes: BTreeSet<Numero> = ecrans.flat_map(|e| e.windows()).copied().collect();
        let active = self.monde.active();
        let vivantes = self.fenetres.iter().map(|f| {
            let genre = match Some(f.numero) == active {
                true => Genre::Active,
                false => Genre::Fenetre,
            };
            (f.numero, f.hauteur, f.place.map(|p| f.place_now(p)), genre)
        });
        let endormies = self.veilleuses.iter();
        let endormies = endormies.map(|v| (v.numero, v.hauteur, v.place, Genre::Endormie));
        let mut toutes: Vec<_> = vivantes
            .chain(endormies)
            .filter(|(numero, ..)| siennes.contains(numero))
            .filter_map(|(numero, hauteur, place, genre)| {
                // What is held to the view is nowhere on the plane.
                let place = place.filter(|p| !p.cachee && !p.masquee && !p.epinglee)?;
                Some((hauteur, (numero, place.boite.to_f64(), genre)))
            })
            .collect();
        toutes.sort_by_key(|(hauteur, _)| *hauteur);
        toutes.into_iter().map(|(_, fenetre)| fenetre).collect()
    }

    /// What the views over these screens see: this one last.
    fn views_of_plane(&self, rang: usize, ecrans: &BTreeSet<u32>) -> Vec<Boite> {
        let autres = (0..self.sorties.len()).filter(|autre| *autre != rang);
        let autres = autres.filter(|autre| ecrans.contains(&self.screen_on(*autre)));
        autres
            .chain([rang])
            .map(|r| Rectangle::new(self.view_of(r), self.sorties[r].vue().to_f64()))
            .collect()
    }

    /// The map of this output now. None most of the time, and then it costs
    /// nothing.
    pub(crate) fn map_of(&self, rang: usize) -> Option<Carte> {
        let (place, alpha) = self.map_place(rang)?;
        let ecrans = self.screens_of_plane(rang);
        let fenetres = self.windows_of_plane(&ecrans);
        let vues = self.views_of_plane(rang, &ecrans);
        let cadrage = self.framing(rang, place, &fenetres, &vues);
        let sur = |boite| cadrage.on_map(boite);
        let ilots = ecrans.iter().flat_map(|n| {
            let siens = self.monde.islands_on(*n).into_iter().enumerate();
            siens.map(|(rang, i)| (sur(rectangle(i.cadre)), crate::ilots::shade(&i, rang)))
        });
        let ilots = ilots.collect();
        let reperes = &self.configuration.reglages.decor.reperes;
        Some(Carte {
            cadrage,
            fenetres: fenetres
                .iter()
                .map(|(_, b, genre)| (sur(*b), *genre))
                .collect(),
            ilots,
            vues: vues.into_iter().map(sur).collect(),
            couleur: reperes.couleur.0,
            alpha,
        })
    }

    /// How the plane fits in the map: as it did when the hand took it.
    fn framing(
        &self,
        rang: usize,
        place: Boite,
        fenetres: &[(Numero, Boite, Genre)],
        vues: &[Boite],
    ) -> Cadrage {
        let tenue = self.cartes.tenue.as_ref().filter(|t| t.rang == rang);
        if let Some(tenue) = tenue {
            return tenue.cadrage;
        }
        let boites = fenetres.iter().map(|(_, boite, _)| *boite);
        let tout = boites.chain(vues.iter().copied()).reduce(Rectangle::merge);
        let vue = self.sorties[rang].vue().to_f64();
        Cadrage::new(place, tout.unwrap_or(place), vue)
    }

    /// True when the output of the mouse shows it.
    pub(crate) fn is_map_shown(&self) -> bool {
        self.map_place(self.mouse_output()).is_some()
    }

    /// True when the map is under this point of the view of the mouse.
    pub(crate) fn is_map_at(&self, sur_vue: Point<f64, Logical>) -> bool {
        let place = self.map_place(self.mouse_output());
        place.is_some_and(|(place, _)| place.contains(sur_vue))
    }

    /// A press on the map leads the view there. True when it took it.
    pub(crate) fn press_on_map(&mut self, bouton: u32, sur_vue: Point<f64, Logical>) -> bool {
        let rang = self.mouse_output();
        let Some((place, _)) = self.map_place(rang).filter(|(p, _)| p.contains(sur_vue)) else {
            return false;
        };
        if bouton != BOUTON_GAUCHE || self.cartes.tenue.is_some() {
            return true;
        }
        // The bar and the menus are over it.
        let point = sur_vue + self.mouse_view();
        if self.bar_beneath(point).is_some() || self.menu_beneath(point).is_some() {
            return false;
        }
        let ecrans = self.screens_of_plane(rang);
        let fenetres = self.windows_of_plane(&ecrans);
        let vues = self.views_of_plane(rang, &ecrans);
        let cadrage = self.framing(rang, place, &fenetres, &vues);
        self.cartes.tenue = Some(Tenue {
            bouton,
            rang,
            cadrage,
            depuis: sur_vue,
            partie: false,
        });
        let vise = self.corner_around(rang, cadrage.on_plane(sur_vue));
        self.settle_view(rang, vise);
        true
    }

    /// The hand that holds the map moves. True when it holds it.
    pub(crate) fn lead_on_map(&mut self, sur_vue: Point<f64, Logical>) -> bool {
        let Some(tenue) = &mut self.cartes.tenue else {
            return false;
        };
        let ecart = sur_vue - tenue.depuis;
        tenue.partie |= ecart.x.hypot(ecart.y) > CLIC;
        if tenue.partie && tenue.rang < self.sorties.len() {
            let (rang, cadrage) = (tenue.rang, tenue.cadrage);
            let vise = self.corner_around(rang, cadrage.on_plane(sur_vue));
            let [x, y] = &self.sorties[rang].camera;
            let pas = (vise.x - x.position, vise.y - y.position);
            self.shift_view(rang, pas);
        }
        true
    }

    /// The button that held the map is released: the view stays there. A
    /// click on a window also gives it the keyboard. True when it held it.
    pub(crate) fn release_map(&mut self, bouton: u32) -> bool {
        let Some(tenue) = self.cartes.tenue.take_if(|tenue| tenue.bouton == bouton) else {
            return false;
        };
        self.redraw();
        if tenue.rang >= self.sorties.len() {
            return true;
        }
        if tenue.partie {
            self.release_view(tenue.rang, (0.0, 0.0));
            return true;
        }
        let point = tenue.cadrage.on_plane(tenue.depuis);
        let fenetres = self.windows_of_plane(&self.screens_of_plane(tenue.rang));
        // A window may be a mere dot there: close is enough.
        let autour = CLIC / tenue.cadrage.echelle;
        let sous = |marge: f64| {
            fenetres.iter().rev().find(|(_, boite, _)| {
                let marge = Point::from((marge, marge));
                let coin = boite.loc - marge;
                let bout = boite.loc + boite.size.to_point() + marge;
                Rectangle::from_extremities(coin, bout).contains(point)
            })
        };
        if let Some((numero, ..)) = sous(0.0).or_else(|| sous(autour)) {
            self.monde.focus(*numero);
            self.de_la_main = true;
            self.arrange();
            self.lead_to_active(false);
        }
        true
    }

    /// The session was locked under the hand: the map lets go.
    pub(crate) fn forget_map(&mut self) {
        self.cartes.tenue = None;
    }

    /// The corner of a view of this output that has this point in its middle.
    fn corner_around(&self, rang: usize, point: Point<f64, Logical>) -> PointDuPlan {
        let vue = self.sorties[rang].vue().to_f64();
        PointDuPlan {
            x: (point.x - vue.w / 2.0).round(),
            y: (point.y - vue.h / 2.0).round(),
        }
    }
}

fn rectangle(boite: Rect) -> Boite {
    Rectangle::new((boite.x, boite.y).into(), (boite.l, boite.h).into())
}

/// The numbers a map was painted from, and its image.
type Peinte = (Vec<u32>, MemoryRenderBuffer);

thread_local! {
    /// The last image of the map of each output. While the view moves, each
    /// image has its own: nothing older is worth its memory.
    static PEINTES: RefCell<BTreeMap<u32, Peinte>> = const { RefCell::new(BTreeMap::new()) };
}

impl Carte {
    /// Where it stands on this output, and its image.
    pub fn element(&self, moteur: &mut Moteur, sortie: u32, echelle: f64) -> Option<Element> {
        let boite = self.cadrage.carte;
        let coin: Point<i32, Physical> = boite.loc.to_physical_precise_round(echelle);
        let taille: Size<i32, Physical> = boite.size.to_physical_precise_round(echelle);
        let nombres = self.numbers(taille, echelle);
        let image = PEINTES.with_borrow_mut(|peintes| {
            if let Some((deja, image)) = peintes.get(&sortie)
                && *deja == nombres
            {
                return image.clone();
            }
            let image = MemoryRenderBuffer::from_slice(
                &self.paint(taille, echelle),
                Fourcc::Abgr8888,
                (taille.w, taille.h),
                1,
                Transform::Normal,
                None,
            );
            peintes.insert(sortie, (nombres, image.clone()));
            image
        });
        let element = MemoryRenderBufferRenderElement::from_buffer(
            moteur,
            coin.to_f64(),
            &image,
            Some(self.alpha),
            None,
            None,
            Kind::Unspecified,
        );
        element.ok().map(Element::Annonce)
    }

    fn numbers(&self, taille: Size<i32, Physical>, echelle: f64) -> Vec<u32> {
        let boite =
            |b: &Boite| [b.loc.x, b.loc.y, b.size.w, b.size.h].map(|v| (v as f32).to_bits());
        let mut nombres = vec![taille.w as u32, taille.h as u32, (echelle as f32).to_bits()];
        nombres.extend(self.couleur.map(f32::to_bits));
        // How many of each: a window gone is no view more.
        nombres.extend([self.fenetres.len(), self.ilots.len()].map(|n| n as u32));
        for (place, genre) in &self.fenetres {
            nombres.extend(boite(place));
            nombres.push(*genre as u32);
        }
        let ilots = self.ilots.iter();
        nombres.extend(ilots.clone().flat_map(|(_, c)| c.map(f32::to_bits)));
        nombres.extend(ilots.map(|(b, _)| b).chain(&self.vues).flat_map(boite));
        nombres
    }

    /// Its pixels, premultiplied.
    fn paint(&self, taille: Size<i32, Physical>, echelle: f64) -> Vec<u8> {
        let mut toile = Toile::new(taille);
        let pixels = |b: &Boite| {
            let [x, y, l, h] = [b.loc.x, b.loc.y, b.size.w, b.size.h];
            [x, y, x + l, y + h].map(|v| (v * echelle) as f32)
        };
        let trait_fin = echelle.round().max(1.0) as f32;
        let (l, h) = (taille.w as f32, taille.h as f32);
        toile.fill([0.0, 0.0, l, h], PLAQUE, 0.88);
        toile.frame([0.0, 0.0, l, h], trait_fin, REGARD, 0.08);
        for (place, genre) in &self.fenetres {
            let boite = at_least(pixels(place), POINT * trait_fin);
            let (fond, bord) = match genre {
                Genre::Fenetre => (FENETRE, BORD),
                Genre::Active => (self.couleur.map(|c| c * 0.75), self.couleur),
                Genre::Endormie => (ENDORMIE, FENETRE),
            };
            toile.fill(boite, fond, 1.0);
            let petite = (boite[2] - boite[0]).min(boite[3] - boite[1]);
            if petite >= AVEC_BORD * trait_fin {
                toile.frame(boite, trait_fin, bord, 1.0);
            }
        }
        for (ilot, couleur) in &self.ilots {
            // A little around its windows, to be told from their rims.
            let [x, y, x2, y2] = pixels(ilot);
            let autour = 2.0 * trait_fin;
            let cadre = [x - autour, y - autour, x2 + autour, y2 + autour];
            toile.frame(cadre, trait_fin, *couleur, 0.9);
        }
        if let Some((ici, autres)) = self.vues.split_last() {
            for autre in autres {
                toile.frame(pixels(autre), trait_fin, REGARD, 0.35);
            }
            toile.fill(pixels(ici), REGARD, 0.1);
            toile.frame(pixels(ici), 1.5 * trait_fin, REGARD, 0.95);
        }
        toile.finish((RAYON * echelle) as f32)
    }
}

/// A box no smaller than this on a side, around the same middle.
fn at_least([x, y, x2, y2]: [f32; 4], moins: f32) -> [f32; 4] {
    let autour = |debut: f32, fin: f32| {
        let manque = (moins - (fin - debut)).max(0.0) / 2.0;
        (debut - manque, fin + manque)
    };
    let ((x, x2), (y, y2)) = (autour(x, x2), autour(y, y2));
    [x, y, x2, y2]
}

/// An image made by the processor. What ends inside a pixel covers it in
/// part: the map slides without a jump.
struct Toile {
    large: usize,
    haut: usize,
    pixels: Vec<[f32; 4]>,
}

impl Toile {
    fn new(taille: Size<i32, Physical>) -> Self {
        let (large, haut) = (taille.w.max(1) as usize, taille.h.max(1) as usize);
        Self {
            large,
            haut,
            pixels: vec![[0.0; 4]; large * haut],
        }
    }

    fn fill(&mut self, [x, y, x2, y2]: [f32; 4], [r, v, b]: [f32; 3], opacite: f32) {
        let bornes = |debut: f32, fin: f32, long: usize| {
            let (debut, fin) = (debut.max(0.0), fin.min(long as f32));
            debut as usize..(fin.ceil().max(0.0) as usize).min(long)
        };
        let couvert = |debut: f32, fin: f32, ici: usize| {
            let ici = ici as f32;
            (fin.min(ici + 1.0) - debut.max(ici)).clamp(0.0, 1.0)
        };
        let colonnes = bornes(x, x2, self.large);
        for ligne in bornes(y, y2, self.haut) {
            let part = opacite * couvert(y, y2, ligne);
            for colonne in colonnes.clone() {
                let part = part * couvert(x, x2, colonne);
                let pixel = &mut self.pixels[ligne * self.large + colonne];
                for (ici, neuf) in pixel.iter_mut().zip([r, v, b, 1.0]) {
                    *ici = neuf * part + *ici * (1.0 - part);
                }
            }
        }
    }

    /// A line this thick inside the edges of the box.
    fn frame(&mut self, boite: [f32; 4], trait_: f32, couleur: [f32; 3], opacite: f32) {
        let [x, y, x2, y2] = boite;
        let (bas, droite) = ((y2 - trait_).max(y), (x2 - trait_).max(x));
        let (haut, gauche) = ((y + trait_).min(bas), (x + trait_).min(droite));
        self.fill([x, y, x2, haut], couleur, opacite);
        self.fill([x, bas, x2, y2], couleur, opacite);
        self.fill([x, haut, gauche, bas], couleur, opacite);
        self.fill([droite, haut, x2, bas], couleur, opacite);
    }

    /// The image, its corners this round.
    fn finish(self, rayon: f32) -> Vec<u8> {
        let (large, haut) = (self.large, self.haut);
        let loin = |ici: usize, long: usize| {
            let ici = ici as f32 + 0.5;
            (rayon - ici).max(ici - (long as f32 - rayon)).max(0.0)
        };
        let rond = |rang: usize| {
            let (dx, dy) = (loin(rang % large, large), loin(rang / large, haut));
            (rayon - dx.hypot(dy) + 0.5).clamp(0.0, 1.0)
        };
        let pixels = self.pixels.iter().enumerate();
        pixels
            .flat_map(|(rang, pixel)| {
                let part = rond(rang) * 255.0;
                pixel.map(|valeur| (valeur * part).round() as u8)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vue() -> Size<f64, Logical> {
        (1280.0, 720.0).into()
    }

    fn boite(x: f64, y: f64, l: f64, h: f64) -> Boite {
        Rectangle::new((x, y).into(), (l, h).into())
    }

    fn place() -> Boite {
        boite(1044.0, 580.0, 220.0, 124.0)
    }

    #[test]
    fn all_of_the_plane_fits_in_the_map() {
        for tout in [
            boite(0.0, 0.0, 1280.0, 720.0),
            boite(-9000.0, 300.0, 40000.0, 900.0),
            boite(1.0e6, -1.0e6, 500.0, 90000.0),
        ] {
            let cadrage = Cadrage::new(place(), tout, vue());
            let vu = cadrage.on_map(tout);
            let (fin, carte) = (vu.loc + vu.size.to_point(), place().size);
            assert!(
                vu.loc.x >= MARGE - 0.01 && vu.loc.y >= MARGE - 0.01,
                "{vu:?}"
            );
            assert!(fin.x <= carte.w - MARGE + 0.01, "{vu:?}");
            assert!(fin.y <= carte.h - MARGE + 0.01, "{vu:?}");
        }
    }

    #[test]
    fn a_point_of_the_map_is_one_of_the_plane() {
        let tout = boite(-3000.0, 200.0, 9000.0, 2500.0);
        let cadrage = Cadrage::new(place(), tout, vue());
        for point in [(-2500.0, 300.0), (1500.0, 1450.0), (5999.0, 2699.0)] {
            let la = cadrage.on_map(boite(point.0, point.1, 0.0, 0.0)).loc;
            let retour = cadrage.on_plane(place().loc + la);
            assert!((retour.x - point.0).abs() < 0.01 && (retour.y - point.1).abs() < 0.01);
        }
        // Beside the map, the closest it shows.
        let bord = cadrage.on_plane(Point::from((0.0, 0.0)));
        assert_eq!(bord, cadrage.monde.loc);
    }

    #[test]
    fn a_lone_view_does_not_fill_it() {
        let cadrage = Cadrage::new(place(), boite(0.0, 0.0, 1280.0, 720.0), vue());
        let vue = cadrage.on_map(boite(0.0, 0.0, 1280.0, 720.0));
        assert!(vue.size.w < 0.42 * place().size.w, "{vue:?}");
    }

    #[test]
    fn a_window_far_away_is_still_a_dot() {
        let carte = Carte {
            cadrage: Cadrage::new(place(), boite(0.0, 0.0, 1.0e6, 1.0e5), vue()),
            fenetres: vec![(boite(100.0, 60.0, 0.02, 0.01), Genre::Fenetre)],
            ilots: Vec::new(),
            vues: Vec::new(),
            couleur: [0.45, 0.93, 0.76],
            alpha: 1.0,
        };
        let pixels = carte.paint(Size::from((220, 124)), 1.0);
        let pixel = |x: usize, y: usize| &pixels[(y * 220 + x) * 4..][..4];
        assert!(
            pixel(100, 60)[0] > pixel(50, 60)[0] + 30,
            "{:?}",
            pixel(100, 60)
        );
        // Round corners: nothing at the very corner.
        assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(110, 1)[3], 224);
    }

    #[test]
    fn what_ends_inside_a_pixel_covers_a_part_of_it() {
        let mut toile = Toile::new(Size::from((4, 1)));
        toile.fill([0.5, 0.0, 2.25, 1.0], [1.0; 3], 1.0);
        let parts: Vec<f32> = toile.pixels.iter().map(|p| p[3]).collect();
        assert_eq!(parts, [0.5, 1.0, 0.25, 0.0]);
        // Beside it, nothing, and no panic.
        toile.fill([-9.0, -9.0, -3.0, 5.0], [1.0; 3], 1.0);
        toile.fill([9.0, 0.0, 12.0, 1.0], [1.0; 3], 1.0);
        assert_eq!(toile.pixels[3][3], 0.0);
    }
}
