//! What leaves the screen without disappearing at once (QUO-10): a window
//! that closes, a layer, a menu.
//!
//! The client is gone: only its last image is left. It is taken at the last
//! moment the client's own image still stands — a surface about to lose its
//! buffer, or to be destroyed — and drawn on, carried by the leaves of the
//! closings, until it has faded out. The layers and the menus have no life of
//! their own besides: their surface keeps the hour it first showed itself.

use std::sync::Mutex;
use std::time::Instant;

use crate::moteur::{Moteur, Texture};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::{
    DamageSnapshot, RendererSurfaceStateUserData, with_renderer_surface_state,
};
use smithay::backend::renderer::{Bind, Offscreen, Renderer as _};
use smithay::desktop::PopupManager;
use smithay::desktop::utils::bbox_from_surface_tree;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Resource, Weak};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::{
    SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};

use crate::animations::{Boite, Trajet, away_box, away_layer, leaf};
use crate::etat::Kinesis;
use crate::fenetres::Place;
use crate::reglages::Animations;
use crate::rendu::Element;

/// Where an image that leaves stands among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// A window, at its rank in the pile.
    Fenetre {
        hauteur: usize,
        etat: kinesis_core::Etat,
    },
    /// A layer, from 0 (background) to 3 (above everything).
    Couche(u8),
    /// A menu, over the windows; fixed to the screen when a layer opened it.
    Menu { fixe: bool },
}

/// The last image of something that is gone, on its way out.
pub struct Depart {
    pub plan: Plan,
    /// The `rang` of the output it stands on, when it is fixed to a screen.
    sortie: u32,
    image: Texture,
    /// What the image covers, borders and shadow included.
    entiere: Boite,
    /// The box that travels, as it was when the image was taken.
    source: Boite,
    trajet: Trajet<Boite>,
    voile: Trajet<f32>,
    /// It let what is behind show through, blurred.
    pub flou: Option<crate::regles::FlouCouche>,
    /// What it shows now: told at every image.
    moment: Boite,
    pub alpha: f32,
}

impl Depart {
    /// The box of the moment, in pixels of the plane or of the screen.
    pub fn frame(&self, echelle: f64) -> Rectangle<i32, Physical> {
        self.moment.to_physical_precise_round(Scale::from(echelle))
    }

    /// True for what stands on the screen, wherever the view goes.
    pub fn is_fixed(&self) -> bool {
        matches!(self.plan, Plan::Couche(_) | Plan::Menu { fixe: true })
    }

    /// True if the output of this `rang` shows it.
    pub fn shows_on(&self, sortie: u32) -> bool {
        !self.is_fixed() || self.sortie == sortie
    }

    fn advance(&mut self, animations: &Animations, maintenant: Instant) -> bool {
        self.moment = self.trajet.advance(animations, maintenant).0;
        let (alpha, reste) = self.voile.advance(animations, maintenant);
        self.alpha = alpha.clamp(0.0, 1.0);
        reste
    }

    /// The image, stretched with its box.
    pub(crate) fn element(
        &self,
        moteur: &Moteur,
        vue: Point<i32, Physical>,
        echelle: f64,
        alpha: f32,
    ) -> Element {
        let part = |ici: f64, avant: f64| if avant > 0.0 { ici / avant } else { 1.0 };
        let (px, py) = (
            part(self.moment.size.w, self.source.size.w),
            part(self.moment.size.h, self.source.size.h),
        );
        let marge = self.entiere.loc - self.source.loc;
        let place = Boite::new(
            self.moment.loc + Point::from((marge.x * px, marge.y * py)),
            (self.entiere.size.w * px, self.entiere.size.h * py).into(),
        );
        let coin: Point<i32, Physical> = place.loc.to_physical_precise_round(Scale::from(echelle));
        let vue = if self.is_fixed() {
            Point::default()
        } else {
            vue
        };
        let taille = place.size.to_i32_round::<i32>();
        let pixels = self.image_size();
        Element::Flou(TextureRenderElement::from_texture_with_damage(
            Id::new(),
            moteur.context_id(),
            (coin - vue).to_f64(),
            self.image.clone(),
            1,
            Transform::Normal,
            Some(alpha),
            Some(Rectangle::from_size(pixels.to_f64())),
            Some((taille.w.max(1), taille.h.max(1)).into()),
            None,
            DamageSnapshot::empty(),
            Kind::Unspecified,
        ))
    }

    fn image_size(&self) -> Size<i32, Logical> {
        use smithay::backend::renderer::Texture as _;
        (self.image.width() as i32, self.image.height() as i32).into()
    }
}

/// The surfaces under this one, itself included, the way they stood at its
/// last commit: from the top one down, with their place.
#[derive(Default)]
struct Arbre(Mutex<Vec<Posee>>);

type Posee = (Weak<WlSurface>, Point<f64, Logical>);

/// Remembers the surfaces under this root. A program that dies takes its
/// surfaces apart before anyone is told: the last image is drawn from here.
pub fn remember_tree(racine: &WlSurface) {
    let vus = std::cell::RefCell::new(Vec::new());
    let place = |etats: &SurfaceData, lieu: &Point<f64, Logical>| {
        let vue = etats.data_map.get::<RendererSurfaceStateUserData>()?;
        let vue = vue.lock().unwrap().view()?;
        Some(*lieu + vue.offset.to_f64())
    };
    with_surface_tree_downward(
        racine,
        Point::default(),
        |_, etats, lieu| match place(etats, lieu) {
            Some(lieu) => TraversalAction::DoChildren(lieu),
            None => TraversalAction::SkipChildren,
        },
        |surface, etats, lieu| {
            if let Some(lieu) = place(etats, lieu) {
                vus.borrow_mut().push((surface.downgrade(), lieu));
            }
        },
        |_, _, _| true,
    );
    with_states(racine, |etats| {
        let arbre = etats.data_map.get_or_insert_threadsafe(Arbre::default);
        *arbre.0.lock().unwrap() = vus.into_inner();
    });
}

/// The surfaces of a tree as rendering elements. Of a root its program just
/// lost, those it had.
pub fn tree_elements<E>(
    moteur: &mut Moteur,
    racine: &WlSurface,
    coin: Point<i32, Physical>,
    fois: Scale<f64>,
    alpha: f32,
) -> Vec<E>
where
    E: From<WaylandSurfaceRenderElement<Moteur>>,
{
    let kind = Kind::Unspecified;
    let elements = render_elements_from_surface_tree(moteur, racine, coin, fois, alpha, kind);
    if !elements.is_empty() || racine.is_alive() {
        return elements;
    }
    let gardes = with_states(racine, |etats| {
        let arbre = etats.data_map.get::<Arbre>();
        arbre.map(|arbre| arbre.0.lock().unwrap().clone())
    });
    let gardes = gardes.unwrap_or_default().into_iter();
    let pieces = gardes.filter_map(|(surface, lieu)| {
        // The root is dead to its weak handle already, not to us.
        let surface = match surface.upgrade() {
            Ok(surface) => surface,
            Err(_) if surface.id() == racine.id() => racine.clone(),
            Err(_) => return None,
        };
        let lieu = coin.to_f64() + lieu.to_physical(fois);
        let element = with_states(&surface, |etats| {
            WaylandSurfaceRenderElement::from_surface(moteur, &surface, etats, lieu, alpha, kind)
        });
        element.ok().flatten().map(E::from)
    });
    pieces.collect()
}

/// Draws these pieces into a texture of this size.
pub(crate) fn paint(
    moteur: &mut Moteur,
    pieces: &[Element],
    taille: Size<i32, Physical>,
    echelle: f64,
) -> Option<Texture> {
    let taille = Size::from((taille.w.max(1), taille.h.max(1)));
    let mut texture: Texture = moteur
        .create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())
        .ok()?;
    let mut cible = moteur.bind(&mut texture).ok()?;
    OutputDamageTracker::new(taille, echelle, Transform::Normal)
        .render_output(moteur, &mut cible, 0, pieces, [0.0; 4])
        .ok()?;
    drop(cible);
    Some(texture)
}

/// What a surface without a window is.
#[derive(Debug, Clone, PartialEq)]
enum Genre {
    Menu {
        fixe: bool,
    },
    /// Of an X11 program: a window without a border, for Hyprland.
    MenuX11,
    Couche {
        niveau: u8,
        regle: crate::regles::AnimationCouche,
        flou: crate::regles::FlouCouche,
    },
}

/// Since when a surface shows something, and where.
struct Naissance {
    depuis: Instant,
    /// What its image covers.
    lieu: Rectangle<i32, Logical>,
    genre: Genre,
    /// The `rang` of its output.
    sortie: u32,
}

type Fiche = Mutex<Option<Naissance>>;

/// How far a menu or a layer has faded in.
pub fn surface_veil(surface: &WlSurface, animations: &Animations, maintenant: Instant) -> f32 {
    with_birth(surface, |ne| {
        let feuille = match &ne.genre {
            Genre::Menu { .. } => "fadePopupsIn",
            Genre::MenuX11 => "fadeIn",
            Genre::Couche { regle, .. } if regle.muette => return 1.0,
            Genre::Couche { .. } => "fadeLayersIn",
        };
        let voile = Trajet::between(0.0, 1.0f32, feuille, ne.depuis);
        voile.value(animations, maintenant).clamp(0.0, 1.0)
    })
    .unwrap_or(1.0)
}

/// Where a layer that enters is seen.
pub fn layer_box(
    surface: &WlSurface,
    place: Rectangle<i32, Logical>,
    ecran: Size<i32, Logical>,
    regle: &crate::regles::AnimationCouche,
    animations: &Animations,
    maintenant: Instant,
) -> Rectangle<i32, Logical> {
    let recit = leaf(animations, "layersIn").filter(|_| !regle.muette);
    let (Some(recit), Some(depuis)) = (recit, with_birth(surface, |ne| ne.depuis)) else {
        return place;
    };
    let style = regle.style.as_deref().unwrap_or(&recit.style);
    let but = place.to_f64();
    let de = away_layer(but, style, Rectangle::from_size(ecran.to_f64()));
    Trajet::between(de, but, "layersIn", depuis)
        .value(animations, maintenant)
        .to_i32_round()
}

fn with_birth<R>(surface: &WlSurface, lire: impl FnOnce(&Naissance) -> R) -> Option<R> {
    with_states(surface, |etats| {
        let fiche = etats.data_map.get::<Fiche>()?;
        let fiche = fiche.lock().ok()?;
        fiche.as_ref().map(lire)
    })
}

/// A surface shows something here; it is born the first time.
fn note_birth(
    surface: &WlSurface,
    lieu: Rectangle<i32, Logical>,
    genre: Genre,
    sortie: u32,
    maintenant: Instant,
) {
    if !with_renderer_surface_state(surface, |etat| etat.buffer().is_some()).unwrap_or_default() {
        return;
    }
    with_states(surface, |etats| {
        etats.data_map.insert_if_missing_threadsafe(Fiche::default);
        if let Some(Ok(mut fiche)) = etats.data_map.get::<Fiche>().map(Mutex::lock) {
            let depuis = fiche.as_ref().map_or(maintenant, |ne| ne.depuis);
            *fiche = Some(Naissance {
                depuis,
                lieu,
                genre,
                sortie,
            });
        }
    });
}

/// The menus of a window or of a layer, and where their surface starts,
/// counted from the corner of its geometry.
pub(crate) fn menus_of(
    surface: &WlSurface,
) -> impl Iterator<Item = (WlSurface, Point<i32, Logical>)> {
    PopupManager::popups_for_surface(surface)
        .map(|(menu, decalage)| (menu.wl_surface().clone(), decalage - menu.geometry().loc))
}

impl Kinesis {
    /// Brings everything that moves or fades to this instant. True, some way
    /// remains.
    pub fn animate(&mut self, maintenant: Instant) -> bool {
        self.note_births(maintenant);
        let animations = &self.configuration.reglages.animations;
        let mut en_route = false;
        for suivie in &mut self.fenetres {
            en_route |= suivie.live(&self.configuration.reglages, maintenant);
        }
        self.departs
            .retain_mut(|depart| depart.advance(animations, maintenant));
        en_route
            || !self.departs.is_empty()
            || self.births_run(maintenant)
            || self.label_fades(maintenant)
            || self.map_fades(maintenant)
    }

    /// Every menu and every layer, with the place of its image.
    fn surfaces_apart(&self) -> Vec<(WlSurface, Rectangle<i32, Logical>, Genre, u32)> {
        let image =
            |surface: &WlSurface, coin: Point<i32, Logical>| bbox_from_surface_tree(surface, coin);
        let mut toutes = Vec::new();
        for suivie in &self.fenetres {
            let (Some(place), Some(surface)) = (suivie.place, suivie.surface()) else {
                continue;
            };
            let coin = suivie.place_now(place).boite.loc;
            for (menu, decalage) in menus_of(&surface) {
                let lieu = image(&menu, coin + decalage);
                toutes.push((menu, lieu, Genre::Menu { fixe: false }, 1));
            }
        }
        let couches = self.sorties.iter().enumerate().flat_map(|(rang, une)| {
            let montrees = self.layers_of(rang).into_iter();
            montrees.map(|montree| (montree, une.rang))
        });
        for (montree, sortie) in couches {
            let surface = montree.couche.wl_surface();
            for (menu, decalage) in menus_of(surface) {
                let lieu = image(&menu, montree.boite.loc + decalage);
                toutes.push((menu, lieu, Genre::Menu { fixe: true }, sortie));
            }
            let genre = Genre::Couche {
                niveau: montree.niveau,
                regle: montree.animation.clone(),
                flou: montree.flou,
            };
            toutes.push((surface.clone(), montree.place, genre, sortie));
        }
        for (x11, boite) in crate::menus_x11::menus(&self.espace) {
            if let Some(surface) = x11.wl_surface() {
                let lieu = image(&surface, boite.loc);
                toutes.push((surface, lieu, Genre::MenuX11, 1));
            }
        }
        toutes
    }

    fn note_births(&self, maintenant: Instant) {
        for (surface, lieu, genre, sortie) in self.surfaces_apart() {
            note_birth(&surface, lieu, genre, sortie, maintenant);
        }
    }

    /// True while a menu or a layer still enters.
    fn births_run(&self, maintenant: Instant) -> bool {
        let animations = &self.configuration.reglages.animations;
        let running = |feuille, depuis| {
            Trajet::between(0.0, 1.0f32, feuille, depuis)
                .advance(animations, maintenant)
                .1
        };
        self.surfaces_apart().iter().any(|(surface, ..)| {
            with_birth(surface, |ne| {
                let feuilles: &[&'static str] = match &ne.genre {
                    Genre::Menu { .. } => &["fadePopupsIn"],
                    Genre::MenuX11 => &["fadeIn"],
                    Genre::Couche { regle, .. } if regle.muette => &[],
                    Genre::Couche { .. } => &["fadeLayersIn", "layersIn"],
                };
                feuilles.iter().any(|feuille| running(feuille, ne.depuis))
            })
            .unwrap_or_default()
        })
    }

    /// This surface is about to lose its image: what it was leaves from
    /// there. Told twice of the same end, it leaves once.
    pub fn keep_last_image(&mut self, surface: &WlSurface) {
        if let Some(numero) = self.by_surface(surface).map(|suivie| suivie.numero) {
            self.keep_window_image(numero);
        } else {
            self.keep_surface_image(surface);
        }
    }

    pub fn keep_window_image(&mut self, numero: kinesis_core::Fenetre) {
        let animations = &self.configuration.reglages.animations;
        let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero) else {
            return;
        };
        let montree = suivie
            .surface()
            .and_then(|surface| {
                with_renderer_surface_state(&surface, |etat| etat.buffer().is_some())
            })
            .unwrap_or_default();
        let seen = suivie
            .place
            .filter(|place| !place.cachee && !place.masquee && montree);
        // Asleep, it leaves its image elsewhere (DRI-5).
        let retenue = suivie.coucher.is_some()
            || suivie.partie
            || suivie.ouverte.is_none()
            || suivie.jugement.sans_animation
            || self.verrouille
            || leaf(animations, "fadeOut").is_none();
        let Some(place) = seen.filter(|_| !retenue) else {
            return;
        };
        let source = suivie.place_now(place).boite.to_f64();
        let but = leaf(animations, "windowsOut").map_or(source, |recit| {
            let style = suivie.jugement.animation.as_deref();
            let ecran = self.view_frame(suivie).to_f64();
            away_box(source, style.unwrap_or(&recit.style), ecran)
        });
        let maintenant = Instant::now();
        let trajet = Trajet::between(source, but, "windowsOut", maintenant);
        let voile = Trajet::between(1.0, 0.0, "fadeOut", maintenant);
        if !self.send_image_off(numero, None, trajet, voile) {
            return;
        }
        if let Some(suivie) = self.by_number(numero) {
            // Its end may be told again before it is forgotten.
            suivie.partie = true;
        }
    }

    /// Leaves the image of a window that `monocle` hides under the one that
    /// takes its place, at `hauteur`, until that one is there.
    pub fn leave_image_under(
        &mut self,
        numero: kinesis_core::Fenetre,
        hauteur: usize,
        decalage: Point<f64, Logical>,
    ) {
        let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero) else {
            return;
        };
        let Some(place) = suivie.place else {
            return;
        };
        let source = suivie.place_now(place).boite.to_f64();
        let but = Rectangle::new(source.loc + decalage, source.size);
        // It fades only if one sees through it: the background would show
        // between two opaque windows that both fade.
        let fin = if suivie.is_translucent() { 0.0 } else { 0.999 };
        let maintenant = Instant::now();
        let trajet = Trajet::between(source, but, "monocle", maintenant);
        let voile = Trajet::between(1.0, fin, "monocle", maintenant);
        self.send_image_off(numero, Some(hauteur), trajet, voile);
    }

    /// Takes the image of a window that shows, and sends it along this way.
    fn send_image_off(
        &mut self,
        numero: kinesis_core::Fenetre,
        hauteur: Option<usize>,
        trajet: Trajet<Boite>,
        voile: Trajet<f32>,
    ) -> bool {
        let echelle = self.sorties[self.window_output(numero)].echelle();
        let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero) else {
            return false;
        };
        let Some(place) = suivie.place else {
            return false;
        };
        let place = Place {
            epinglee: false,
            ..suivie.place_now(place)
        };
        let source = place.boite.to_f64();
        let decor = &self.configuration.reglages.decor;
        // Its border, its band and its shadow leave with it.
        let marge = i32::from(decor.ombre.actif)
            * (decor.ombre.portee as i32
                + decor.ombre.decalage[0]
                    .abs()
                    .max(decor.ombre.decalage[1].abs()))
            + suivie.bord
            + 2;
        let mut entiere = place.boite;
        entiere.loc -= Point::from((marge, marge + place.barre as i32));
        entiere.size += Size::from((2 * marge, 2 * marge + place.barre as i32));
        let fois = Scale::from(echelle);
        let vue: Point<i32, Physical> = entiere.loc.to_physical_precise_round(fois);
        let taille: Size<i32, Physical> = entiere.size.to_physical_precise_round(fois);
        let membres: Vec<_> = suivie
            .onglets
            .membres
            .iter()
            .filter_map(|numero| self.fenetres.iter().find(|f| f.numero == *numero))
            .collect();
        let moteur = self.surface.renderer();
        let habillage = self.habillage.as_ref();
        let pieces = crate::decor::window_pieces(
            moteur, habillage, None, decor, suivie, place, &membres, vue, echelle,
        );
        let Some(image) = paint(moteur, &pieces, taille, echelle) else {
            return false;
        };
        let flou = (decor.flou.actif && suivie.is_translucent()).then(Default::default);
        let depart = Depart {
            plan: Plan::Fenetre {
                hauteur: hauteur.unwrap_or(suivie.hauteur),
                etat: place.etat,
            },
            sortie: 1,
            image,
            entiere: entiere.to_f64(),
            source,
            trajet,
            voile,
            flou,
            moment: source,
            alpha: 1.0,
        };
        self.departs.push(depart);
        self.redraw();
        true
    }

    fn keep_surface_image(&mut self, surface: &WlSurface) {
        // It may go before it had wholly come.
        let animations = &self.configuration.reglages.animations;
        let alpha = surface_veil(surface, animations, Instant::now());
        let ne = with_states(surface, |etats| {
            let fiche = etats.data_map.get::<Fiche>()?;
            fiche.lock().ok()?.take()
        });
        let Some(ne) = ne else {
            return;
        };
        let animations = &self.configuration.reglages.animations;
        let sienne = self.sorties.iter().find(|une| une.rang == ne.sortie);
        let sienne = sienne.unwrap_or(&self.sorties[0]);
        let ecran = Rectangle::from_size(sienne.vue().to_f64());
        let source = ne.lieu.to_f64();
        let (plan, feuilles, but, flou) = match ne.genre {
            Genre::Menu { fixe } => (
                Plan::Menu { fixe },
                ["global", "fadePopupsOut"],
                source,
                None,
            ),
            Genre::MenuX11 => (
                Plan::Menu { fixe: false },
                ["global", "fadeOut"],
                source,
                None,
            ),
            Genre::Couche { regle, .. } if regle.muette => return,
            Genre::Couche {
                niveau,
                regle,
                flou,
            } => {
                let but = leaf(animations, "layersOut").map_or(source, |recit| {
                    let style = regle.style.as_deref().unwrap_or(&recit.style);
                    away_layer(source, style, ecran)
                });
                let feuilles = ["layersOut", "fadeLayersOut"];
                (
                    Plan::Couche(niveau),
                    feuilles,
                    but,
                    flou.actif.then_some(flou),
                )
            }
        };
        if leaf(animations, feuilles[1]).is_none() || self.verrouille {
            return;
        }
        let maintenant = Instant::now();
        let echelle = sienne.echelle();
        let fois = Scale::from(echelle);
        let coin = bbox_from_surface_tree(surface, (0, 0)).loc;
        let moteur = self.surface.renderer();
        let coin = Point::<i32, Logical>::from((-coin.x, -coin.y));
        let coin = coin.to_physical_precise_round(fois);
        let pieces = tree_elements::<Element>(moteur, surface, coin, fois, 1.0);
        let taille = ne.lieu.size.to_physical_precise_round(fois);
        let Some(image) = paint(moteur, &pieces, taille, echelle) else {
            return;
        };
        self.departs.push(Depart {
            plan,
            sortie: ne.sortie,
            image,
            entiere: source,
            source,
            trajet: Trajet::between(source, but, feuilles[0], maintenant),
            voile: Trajet::between(alpha, 0.0, feuilles[1], maintenant),
            flou,
            moment: source,
            alpha,
        });
        self.redraw();
    }
}
