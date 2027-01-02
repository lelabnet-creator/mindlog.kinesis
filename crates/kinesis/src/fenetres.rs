//! The real windows, at the place the plan gives them.
//!
//! `kinesis-core` decides everything that is place and activation; here, we
//! tell it to the clients and to the screen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::Instant;

use kinesis_core::tuiles::{Rangement, Regles as Reglage};
use kinesis_core::{
    Ancre, Case, Etat, Fenetre as Numero, Monde, Plein, Point as PointDuPlan, Rect, Vue,
};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::{CommitCounter, with_renderer_surface_state};
use smithay::desktop::utils::under_from_surface_tree;
use smithay::desktop::{Space, Window, WindowSurfaceType, layer_map_for_output};
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Serial, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::input_method::InputMethodSeat;
use smithay::wayland::shell::wlr_layer::Layer as WlrLayer;
use smithay::wayland::shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData};

use crate::etat::Kinesis;
use crate::hl::{Action, Prise};
use crate::reglages::{Animations, BandeGroupe, CouleurAlpha, Placement, Reglages};
use crate::regles::{self, EcranVu, Effet, Jugement, Profil};
use crate::reperes::Reperes;
use crate::vie::{Entree, Teinte, Vie, Voyage};

/// The place of a window on the plane, without its border.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub boite: Rectangle<i32, Logical>,
    pub etat: Etat,
    /// The height of the band drawn right above the box (REN-2, REN-2 bis):
    /// the title band of a window alone, or the strip of tabs of its group
    /// ([`Suivie::onglets`]) — the client begins under it, and the gestures
    /// of the band belong to us. Zero, there is none.
    pub barre: u32,
    /// Under a full screen, or behind the visible tab of its group: neither
    /// drawn, nor clickable, and told not visible.
    pub cachee: bool,
    /// Behind a special workspace that covers its screen: drawn nothing, but
    /// the client is still told visible.
    pub masquee: bool,
    /// Held to the view, and not to the plane.
    pub epinglee: bool,
}

/// The strip of tabs a grouped window carries (REN-2 bis): the members of
/// its group, in tab order, whether the group is locked, and how the
/// settings want the strip. Told again at every placing, the way the place
/// is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Onglets {
    pub membres: Vec<Numero>,
    pub verrou: bool,
    pub bande: BandeGroupe,
}

/// The height of the strip of tabs a grouped window carries (REN-2 bis),
/// whatever the settings make of the title bands (REN-2). None on a whole
/// screen: a full screen window keeps everything, the way Hyprland leaves
/// it.
pub fn hauteur_onglets(bande: &BandeGroupe, nombre: usize, etat: Etat) -> u32 {
    if etat == Etat::Pleine(Plein::Entier) {
        return 0;
    }
    bande.height(nombre)
}

/// A window Kinesis knows of, shown or not yet.
pub struct Suivie {
    pub numero: Numero,
    pub fenetre: Window,
    /// Absent until it has shown something.
    pub place: Option<Place>,
    /// Floating, it chooses its size, unless we gave it one.
    imposee: bool,
    /// The size it asked for when it opened.
    naturelle: (f64, f64),
    pub cadre: Cadre,
    /// What the rules make of it.
    pub jugement: Jugement,
    /// The effects given to it alone.
    pub propres: Vec<(String, Effet)>,
    /// The tags put by a gesture; those of the rules are apart.
    pub etiquettes: BTreeSet<String>,
    /// Its class and its title when it introduced itself.
    pub initiale: (String, String),
    /// Its own, the way the event socket told them.
    pub annonces: (String, String),
    /// Tiled, but at its size, border included.
    pub pseudo: Option<(f64, f64)>,
    /// The state we tell in this very state, if it is not the true one.
    pub feint: Option<(Etat, u8)>,
    /// What it asked before opening.
    pub(crate) demande: Option<Plein>,
    /// The box last told to the X11 client: a configure leaves only when it
    /// changes.
    x11_boite: Option<Rectangle<i32, Logical>>,
    /// The process of an X11 window that does not say it itself.
    pub pid_x11: Option<u32>,
    /// What we told it the last time.
    dite: Option<Annonce>,
    /// The thickness of its border.
    pub bord: i32,
    pub opacite: f32,
    /// The colors of its border and of its shadow, at this instant.
    pub teinte: Teinte,
    pub teinte_ombre: CouleurAlpha,
    /// What of it is on its way (QUO-10), from its first placing.
    vie: Option<Vie>,
    /// Where it is seen, when it is not at its place.
    boite_vue: Option<Rectangle<i32, Logical>>,
    /// Where it stays, as long as the others have not drawn their new size
    /// (DISP-4).
    retenue: Option<Rectangle<i32, Logical>>,
    /// The configure it let pass without an answer: nobody waits for it.
    pub(crate) muette_depuis: Option<Serial>,
    /// The opacity its state gives it, its fade left out.
    presence: f32,
    /// What calls the eye to it (VIV-2), and what of it shows now.
    pub reperes: Reperes,
    pub reperes_vus: crate::reperes::Vus,
    /// Something of it still moves or fades.
    pub en_route: bool,
    /// Its last image is on its way out already.
    pub partie: bool,
    /// True while it carries the keyboard: the decor renders it active
    /// (REN-1).
    pub actif: bool,
    pub ouverte: Option<Instant>,
    /// It just opened: its next placing is its entrance.
    entre: bool,
    /// When the title band was last pressed (REN-2): a second press within
    /// the double click is the maximize gesture.
    pub barre_clic: Option<Instant>,
    /// The button of the mouse the title band took and has not seen again:
    /// its release stays ours, the client never hears of it.
    pub barre_tenue: Option<u32>,
    /// The tab a middle click is closing, and where it was pressed.
    pub onglet_au_milieu: Option<(Numero, Point<f64, Logical>)>,
    /// The strip of tabs it carries when it is grouped (REN-2 bis): the
    /// members of its group, in tab order, and whether the group is
    /// locked. Told again at every placing. Empty, the window stands alone
    /// and its band, when it has one, is a title band.
    pub onglets: Onglets,
    /// Its rank in the pile, among everything the plan places.
    pub hauteur: usize,
    /// Asked to go to sleep (DRI-5): what it leaves when it is gone.
    pub coucher: Option<crate::veille::Coucher>,
    /// The place it takes back when it shows itself (DRI-5).
    reveillee: Option<Numero>,
}

/// A window that goes elsewhere: where, the corner of its screen, and where
/// it was.
type Partant = (
    Numero,
    Rectangle<f64, Logical>,
    Point<f64, Logical>,
    Option<Rectangle<i32, Logical>>,
);

/// The size, the state and the told state of a configuration.
type Annonce = (Option<Size<i32, Logical>>, Etat, u8);

/// The border of a window.
pub struct Cadre {
    cotes: [Id; 4],
    couleur: Color32F,
    /// Advances when the color changes: it is what makes it redraw.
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
    pub fn paint(&mut self, CouleurAlpha([r, g, b, a]): CouleurAlpha, opacite: f32) {
        let couleur = Color32F::new(r * a, g * a, b * a, a) * opacite;
        if couleur != self.couleur {
            self.couleur = couleur;
            self.version.increment();
        }
    }

    /// The four sides around this box, in pixels of the screen.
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

fn to_rectangle(boite: &Rect) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (boite.x.round() as i32, boite.y.round() as i32).into(),
        (boite.l.round() as i32, boite.h.round() as i32).into(),
    )
}

/// The place of a tiled or maximized window, from the one it would have with
/// the border of everyone.
fn adjusted_box(boite: &Rect, commune: f64, bord: f64, pseudo: Option<(f64, f64)>) -> Rect {
    let entiere = boite.inset((-commune).into());
    let entiere = match pseudo {
        // Too big for its tile, it keeps its shape.
        Some((l, h)) if l > 0.0 && h > 0.0 => {
            let part = (entiere.l / l).min(entiere.h / h).min(1.0);
            Rect::around(entiere.center(), l * part, h * part)
        }
        _ => entiere,
    };
    entiere.inset(bord.into())
}

/// The height of the title bar a window in this state carries (REN-2). None
/// on a full screen — Hyprland leaves it the whole screen —, none when a rule
/// refuses it (`no_title_bar`), and none in a group: the band of a group is its strip of tabs ([`hauteur_onglets`],
/// REN-2 bis). A band taller than its window asks for nothing:
/// [`boite_sous_barre`], at the placing, keeps at least a pixel to the
/// client, and the band is simply not drawn then.
pub fn hauteur_barre(barre: &crate::reglages::Barre, etat: Etat, refusee: bool) -> u32 {
    if !barre.actif || barre.hauteur == 0 || refusee || etat == Etat::Pleine(Plein::Entier) {
        return 0;
    }
    barre.hauteur
}

/// The client box under a title bar of this height: the band takes the top.
/// None when the window is too small to keep a pixel under it: no band
/// either, the window keeps everything.
fn boite_sous_barre(boite: Rect, barre: u32) -> Option<Rect> {
    let barre = f64::from(barre);
    (boite.h > barre + 1.0).then(|| Rect::new(boite.x, boite.y + barre, boite.l, boite.h - barre))
}

/// Told of a window no rule lets move.
static IMMOBILES: LazyLock<Animations> = LazyLock::new(|| Animations {
    actives: false,
    ..Animations::default()
});

impl Suivie {
    /// Its place, where it is seen at this instant.
    pub fn place_now(&self, place: Place) -> Place {
        Place {
            boite: self.boite_vue.unwrap_or(place.boite),
            ..place
        }
    }

    /// True when it is seen at another box than the one the plan gives it.
    pub fn is_elsewhere(&self) -> bool {
        self.boite_vue.is_some()
    }

    /// True when its opacity lets what is behind it show, once it is there.
    pub fn is_translucent(&self) -> bool {
        self.presence < 1.0
    }

    /// The size its image now has, to stretch over the box of the moment.
    /// Until the client draws at the size it goes to, its last one; and of a
    /// client that keeps to a size of its own, the box itself: such an image
    /// is not stretched.
    pub fn drawn_size(&self, vue: Size<i32, Logical>) -> Size<i32, Logical> {
        let Some(but) = self.place.map(|place| place.boite.size) else {
            return vue;
        };
        let dessinee = match self.fenetre.toplevel() {
            Some(_) => self.fenetre.geometry().size,
            None => self.fenetre.bbox().size,
        };
        let attend = self.fenetre.toplevel().is_none_or(|toplevel| {
            let prise = toplevel.with_committed_state(|etat| etat.and_then(|etat| etat.size));
            prise != Some(but)
        });
        if dessinee == but {
            but
        } else if attend && dessinee.w > 0 && dessinee.h > 0 {
            dessinee
        } else {
            vue
        }
    }

    /// How far it has faded in.
    pub fn veil(&self) -> f32 {
        if self.presence > 0.0 {
            self.opacite / self.presence
        } else {
            1.0
        }
    }

    /// Brings it to this instant. True, some way remains.
    pub fn live(&mut self, reglages: &Reglages, maintenant: Instant) -> bool {
        let animations = &reglages.animations;
        let animations = match self.jugement.sans_animation {
            true => &*IMMOBILES,
            false => animations,
        };
        let Some(vie) = &mut self.vie else {
            return false;
        };
        let moment = vie.advance(animations, maintenant);
        self.boite_vue = moment.boite.or(self.retenue);
        self.presence = moment.presence;
        self.opacite = moment.presence * moment.voile;
        self.teinte = moment.bordure;
        if let Some(couleur) = self.teinte.plain() {
            self.cadre.paint(couleur, self.opacite);
        }
        if let Some(couleur) = moment.ombre.plain() {
            self.teinte_ombre = couleur;
        }
        let anime = animations.actives && !animations.still();
        let lenteur = anime.then(|| animations.slowness());
        let reperes = &reglages.decor.reperes;
        let (vus, marquee) = self.reperes.advance(reperes, lenteur, maintenant);
        self.reperes_vus = vus;
        let seen = self.place.is_some_and(|p| !p.cachee && !p.masquee);
        let marquee = marquee
            && self
                .place
                .is_some_and(|p| p.etat != Etat::Pleine(Plein::Entier));
        self.en_route = seen && (moment.en_route || marquee);
        self.en_route
    }

    /// Its class and its title of the moment.
    pub fn names(&self) -> (String, String) {
        // The X11 windows carry their names on the window itself.
        if let Some(x11) = self.fenetre.x11_surface() {
            return (x11.class(), x11.title());
        }
        let noms = self.surface().as_ref().and_then(|surface| {
            with_states(surface, |etats| {
                let donnees = etats.data_map.get::<XdgToplevelSurfaceData>()?;
                let donnees = donnees.lock().ok()?;
                Some((donnees.app_id.clone(), donnees.title.clone()))
            })
        });
        let (classe, titre) = noms.unwrap_or_default();
        (classe.unwrap_or_default(), titre.unwrap_or_default())
    }

    /// What designates it its whole life, in hexadecimal.
    pub fn identity(&self) -> String {
        format!("{:x}", 0x1800_0000 + self.numero.0 - 1)
    }

    /// Its address as the events tell it: the one of `clients`, bare.
    pub fn event_address(&self) -> String {
        let adresse = crate::hl::Cible::address(self.numero.0);
        adresse.trim_start_matches("0x").to_owned()
    }

    /// The state we tell the client: 1 maximized, 2 full screen, 3 both.
    pub fn reported(&self, etat: Etat) -> u8 {
        let feint = self.feint.filter(|(quand, _)| *quand == etat);
        feint.map_or_else(|| fullscreen_level(etat), |(_, dit)| dit)
    }

    /// The surface it draws on, Wayland client or X11 one.
    pub fn surface(&self) -> Option<std::borrow::Cow<'_, WlSurface>> {
        use smithay::wayland::seat::WaylandFocus as _;
        self.fenetre.wl_surface()
    }

    /// A dialog, which opens onto its window.
    fn parent_surface(&self) -> Option<WlSurface> {
        self.fenetre.toplevel()?.parent()
    }

    /// True with a parent: it is a dialog, and floats onto it.
    fn has_parent(&self) -> bool {
        if self.parent_surface().is_some() {
            return true;
        }
        self.fenetre
            .x11_surface()
            .and_then(|surface| surface.is_transient_for())
            .is_some()
    }

    /// True for a window that depends on another one.
    pub fn is_dialog(&self) -> bool {
        self.has_parent()
    }

    /// Asks the client to close. It may refuse, or ask a question first.
    pub fn ask_close(&self) {
        if let Some(surface) = self.fenetre.toplevel() {
            surface.send_close();
        } else if let Some(x11) = self.fenetre.x11_surface() {
            let _ = x11.close();
        }
    }

    /// The minimum and the maximum the client announces; zero, none.
    fn size_limits(&self) -> [Size<i32, Logical>; 2] {
        if let Some(x11) = self.fenetre.x11_surface() {
            return [
                x11.min_size().unwrap_or_default(),
                x11.max_size().unwrap_or_default(),
            ];
        }
        self.surface()
            .as_ref()
            .map_or_else(Default::default, |surface| {
                with_states(surface, |etats| {
                    let mut etat = etats.cached_state.get::<SurfaceCachedState>();
                    [etat.current().min_size, etat.current().max_size]
                })
            })
    }

    /// Brings a size between its limits: those of the rules, else those of the
    /// client.
    fn clamp_size(
        &self,
        (l, h): (f64, f64),
        mini: Option<(f64, f64)>,
        maxi: Option<(f64, f64)>,
    ) -> (f64, f64) {
        let [petite, grande] = self.size_limits();
        let ou = |borne: i32, defaut: f64| if borne > 0 { f64::from(borne) } else { defaut };
        let mini = mini.unwrap_or((ou(petite.w, 1.0), ou(petite.h, 1.0)));
        let maxi = maxi.unwrap_or((ou(grande.w, f64::MAX), ou(grande.h, f64::MAX)));
        let entre = |n: f64, mini: f64, maxi: f64| n.min(maxi).max(mini).max(1.0);
        (entre(l, mini.0, maxi.0), entre(h, mini.1, maxi.1))
    }

    /// A window that has only one size floats, unless a rule tiles it.
    fn has_fixed_size(&self) -> bool {
        let [petite, grande] = self.size_limits();
        petite == grande && !petite.is_empty()
    }

    /// How it will cover its screen: a rule says it, or it asks for it and
    /// nothing forbids it.
    fn wanted_fullscreen(&self, jugement: &Jugement) -> Option<Plein> {
        let demande = self.demande.filter(|plein| !jugement.rejects(*plein));
        jugement.fullscreen().or(demande)
    }

    /// Floating, by its rules or its own demands: it is what decides the
    /// source of the blur, the way the new optimizations of Hyprland do
    /// (REN-1).
    pub(crate) fn will_float(&self) -> bool {
        let voulu = self.jugement.flotte;
        voulu.unwrap_or_else(|| self.floats_alone())
    }

    /// Floating by itself, and not by a rule: it enters no group alone.
    fn floats_alone(&self) -> bool {
        self.has_parent() || self.has_fixed_size()
    }

    fn shows_content(&self) -> bool {
        self.surface().as_ref().is_some_and(|surface| {
            with_renderer_surface_state(surface, |etat| etat.buffer().is_some()).unwrap_or(false)
        })
    }

    /// Tells the client its state and its size. A free floating one chooses.
    /// Tells it its state and its size. Returns the configure that gives it
    /// another size, if one left.
    fn tell_state(&mut self, etat: Etat, taille: Option<Size<i32, Logical>>) -> Option<Serial> {
        let dit = self.reported(etat);
        let dite = Some((taille, etat, dit));
        let avant = std::mem::replace(&mut self.dite, dite);
        if avant == dite {
            return None;
        }
        let Some(toplevel) = self.fenetre.toplevel() else {
            // An X11 window learns the states by its atoms; the size follows
            // at the next configure `place` sends.
            if let Some(x11) = self.fenetre.x11_surface() {
                let plein = dit & 2 != 0;
                let maximise = dit & 1 != 0;
                if x11.is_fullscreen() != plein {
                    let _ = x11.set_fullscreen(plein);
                }
                if x11.is_maximized() != maximise {
                    let _ = x11.set_maximized(maximise);
                }
            }
            return None;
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
        if !toplevel.is_initial_configure_sent() {
            return None;
        }
        let serie = toplevel.send_pending_configure()?;
        let grandit = taille.is_some() && avant.is_none_or(|(avant, ..)| avant != taille);
        grandit.then_some(serie)
    }
}

/// 0, or 1 maximized, or 2 full screen.
pub fn fullscreen_level(etat: Etat) -> u8 {
    match etat {
        Etat::Pleine(Plein::Entier) => 2,
        Etat::Pleine(Plein::Maximise) => 1,
        _ => 0,
    }
}

/// The visible windows, from the highest to the lowest.
pub fn visible_windows<'a>(
    espace: &'a Space<Window>,
    fenetres: &'a [Suivie],
) -> impl Iterator<Item = (&'a Suivie, Place)> {
    espace.elements().rev().filter_map(|fenetre| {
        let suivie = fenetres.iter().find(|f| f.fenetre == *fenetre)?;
        Some((suivie, suivie.place?))
    })
}

impl Kinesis {
    pub fn by_surface(&self, surface: &WlSurface) -> Option<&Suivie> {
        self.fenetres
            .iter()
            .find(|f| f.surface().is_some_and(|s| s.as_ref() == surface))
    }

    pub fn by_number(&mut self, numero: Numero) -> Option<&mut Suivie> {
        self.fenetres.iter_mut().find(|f| f.numero == numero)
    }

    /// The parent of a dialog, whatever the shell: its number.
    pub fn parent_of(&self, suivie: &Suivie) -> Option<Numero> {
        if let Some(x11) = suivie.fenetre.x11_surface() {
            let fenetre = x11.is_transient_for()?;
            return self
                .fenetres
                .iter()
                .find(|f| {
                    f.fenetre
                        .x11_surface()
                        .is_some_and(|s| s.window_id() == fenetre)
                })
                .map(|f| f.numero);
        }
        let parent = suivie.parent_surface()?;
        self.by_surface(&parent).map(|f| f.numero)
    }

    /// The active window, the one that has or will have the keyboard.
    pub fn active_window(&self) -> Option<&Suivie> {
        let active = self.monde.active()?;
        self.fenetres.iter().find(|f| f.numero == active)
    }

    /// The first window that asks to be seen.
    pub fn urgent_window(&self) -> Option<&Suivie> {
        let urgente = |f: &&Suivie| f.reperes.urgente.is_some();
        self.fenetres.iter().find(urgente)
    }

    /// Starts tracking a window that has said nothing of itself yet.
    pub fn track(&mut self, fenetre: Window) {
        self.prochain += 1;
        let x11 = fenetre.x11_surface().filter(|x11| x11.pid().is_none());
        let pid_x11 = x11.and_then(|x11| x11.get_client_pid().ok());
        let pid_x11 = pid_x11.filter(|pid| *pid > 0);
        self.fenetres.push(Suivie {
            numero: Numero(self.prochain),
            fenetre,
            place: None,
            imposee: false,
            naturelle: (0.0, 0.0),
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
            x11_boite: None,
            pid_x11,
            bord: 0,
            opacite: 1.0,
            actif: false,
            ouverte: None,
            teinte: Teinte::new(CouleurAlpha([0.0; 4]).into()),
            teinte_ombre: CouleurAlpha([0.0; 4]),
            vie: None,
            boite_vue: None,
            retenue: None,
            muette_depuis: None,
            presence: 1.0,
            reperes: Reperes::default(),
            reperes_vus: crate::reperes::Vus::default(),
            en_route: false,
            partie: false,
            entre: false,
            barre_clic: None,
            barre_tenue: None,
            onglet_au_milieu: None,
            onglets: Onglets::default(),
            hauteur: 0,
            coucher: None,
            reveillee: None,
        });
    }

    /// A screen, the way the rules see it.
    pub(crate) fn screen_view(&self, numero: u32) -> EcranVu {
        let ecran = self.monde.screen(numero);
        let nombres = |visibles| ecran.map_or((0, 0), |ecran| ecran.counts(visibles));
        let (rangees, flottantes) = nombres(false);
        EcranVu {
            numero,
            nom: self.screen_name(numero).map(str::to_owned),
            rangees,
            flottantes,
            visibles: nombres(true),
            plein: ecran
                .and_then(|ecran| ecran.fullscreen())
                .map(|(_, plein)| plein),
            moniteur: self.monitor_name_of(numero),
        }
    }

    /// The settings this screen will have when one more window is there.
    pub(crate) fn upcoming_rules(&self, numero: u32, flottante: bool) -> Reglage {
        let mut vu = self.screen_view(numero);
        if flottante {
            vu.flottantes += 1;
            vu.visibles.1 += 1;
        } else {
            vu.rangees += 1;
            vu.plein = None;
            vu.visibles = (vu.rangees, vu.flottantes);
        }
        self.rules_of_screen(&vu)
    }

    /// What the configuration makes of a screen, and the layout somebody
    /// chose for it.
    fn rules_of_screen(&self, vu: &regles::EcranVu) -> Reglage {
        let mut reglage = self.configuration.regles.resolve(vu, self.monde.rules());
        if let Some(choisi) = self.rangements_choisis.get(&vu.numero) {
            reglage.rangement = *choisi;
        }
        reglage
    }

    /// Gives each screen the settings its rules make for it.
    pub(crate) fn apply_screen_rules(&mut self) {
        let numeros: Vec<_> = self.monde.screens().map(|(numero, ..)| numero).collect();
        let mut a_lancer = Vec::new();
        for numero in numeros {
            let vu = self.screen_view(numero);
            let regles = &self.configuration.regles;
            if self.connus.insert(numero)
                && vu.rangees + vu.flottantes == 0
                && let Some(commande) = regles.launch_command(&vu)
            {
                a_lancer.push(Action::Lancer(commande, Vec::new()));
            }
            let reglage = self.rules_of_screen(&vu);
            let sien = (reglage != *self.monde.rules()).then_some(reglage);
            self.monde.customize(numero, sien);
        }
        for action in a_lancer {
            self.perform(&action);
        }
    }

    /// What the rules make of a window, in its present state.
    fn judge(&self, suivie: &Suivie) -> Jugement {
        let (classe, titre) = suivie.names();
        let etat = suivie.place.map(|place| place.etat);
        let ecran = self
            .monde
            .screen_of(suivie.numero)
            .unwrap_or(self.monde.active_screen());
        let mut vu = self.screen_view(ecran);
        if let Some(place) = self.monde.number_of(suivie.numero) {
            vu.numero = place;
            vu.nom = self.screen_name(place).map(str::to_owned);
        }
        let profil = Profil {
            classe,
            titre,
            classe_initiale: suivie.initiale.0.clone(),
            titre_initial: suivie.initiale.1.clone(),
            flotte: match etat {
                // On the free plan, a window not placed yet will float.
                None => suivie.will_float() || self.free_screen(ecran),
                Some(_) => self.is_floating(suivie.numero),
            },
            epinglee: self.monde.is_pinned(suivie.numero),
            active: self.monde.active() == Some(suivie.numero),
            xwayland: suivie.fenetre.is_x11(),
            plein: etat.map_or(0, fullscreen_level),
            dit: etat.map_or(0, |etat| suivie.reported(etat)),
            etiquettes: suivie.etiquettes.clone(),
            ecran: vu,
            groupee: !self.monde.group_of_anywhere(suivie.numero).is_empty(),
        };
        self.configuration.regles.judge(&profil, &suivie.propres)
    }

    /// True if this window floats, even under a full screen.
    pub fn is_floating(&self, numero: Numero) -> bool {
        self.monde.floating_box(numero).is_some() || self.monde.is_pinned(numero)
    }

    /// True when this screen serves the free plan (DRI-1): every window
    /// opens floating there, at a box of its own.
    pub fn free_screen(&self, numero: u32) -> bool {
        self.monde.rules_for(numero).rangement == Rangement::Libre
    }

    /// What this window needs at least of a tile: what its rules say, else
    /// what its client announces, under its title band or its tabs.
    fn announced_minimum(&self, suivie: &Suivie) -> Option<(f64, f64)> {
        let reglages = &self.configuration.reglages;
        if !reglages.fenetres.minimums_tenus {
            return None;
        }
        let regle = suivie.jugement.mini.as_ref();
        let (l, h) = match regle.and_then(|paire| self.compute_pair(paire, None)) {
            Some(regle) => regle,
            None => {
                let [petite, _] = suivie.size_limits();
                (f64::from(petite.w), f64::from(petite.h))
            }
        };
        if l <= 1.0 && h <= 1.0 {
            return None;
        }
        let membres = self.monde.group_of_anywhere(suivie.numero);
        let bande = if membres.is_empty() {
            let refusee = suivie.jugement.sans_barre;
            hauteur_barre(&reglages.decor.barre, Etat::Rangee, refusee)
        } else {
            hauteur_onglets(&reglages.groupes.bande, membres.len(), Etat::Rangee)
        };
        Some((l.max(1.0), h.max(1.0) + f64::from(bande)))
    }

    /// The tiles hold to what the windows need (DISP-3).
    fn tell_minimums(&mut self) {
        let annonces = self.fenetres.iter();
        let annonces = annonces.filter_map(|s| Some((s.numero, self.announced_minimum(s)?)));
        let annonces = annonces.collect();
        self.monde.set_minimums(annonces);
    }

    /// Makes the windows follow their rules.
    fn judge_windows(&mut self) {
        for rang in 0..self.fenetres.len() {
            let suivie = &self.fenetres[rang];
            if suivie.propres.is_empty() && self.configuration.regles.is_empty() {
                self.fenetres[rang].jugement = Jugement::default();
                continue;
            }
            let jugement = self.judge(suivie);
            let suivie = &mut self.fenetres[rang];
            if jugement.sans_clavier != suivie.jugement.sans_clavier && suivie.place.is_some() {
                let muette = jugement.sans_clavier.then_some(true);
                self.monde.silence(suivie.numero, muette);
            }
            suivie.jugement = jugement;
        }
    }

    /// Where the mouse is, seen from the active screen.
    pub fn mouse_on_screen(&self) -> PointDuPlan {
        // The view stops centered on the active screen, unless another
        // output shows it: the mouse is not over it then, its middle stands
        // for it.
        let rang = self.focused_output();
        let vue = self.sorties[rang].vue().to_f64();
        let souris = if rang == self.mouse_output() {
            self.mouse_or_center()
        } else {
            vue.downscale(2.0).to_point()
        };
        let marge = self.monde.plan().margin(vue.into());
        let derive = self.drift_of(rang);
        PointDuPlan {
            x: souris.x + marge.x + derive.x,
            y: souris.y + marge.y + derive.y,
        }
    }

    /// A window says its name, or changes it.
    pub fn rename(&mut self, surface: &WlSurface) {
        let dite = {
            let Some(suivie) = self
                .fenetres
                .iter()
                .find(|f| f.surface().is_some_and(|s| s.as_ref() == surface))
                .filter(|suivie| suivie.place.is_some())
            else {
                return;
            };
            let noms = suivie.names();
            (noms != suivie.annonces).then_some((suivie.numero, suivie.event_address(), noms))
        };
        self.announce_rename(dite);
    }

    /// The same, for a window that came through Xwayland: its names live on
    /// the X window itself.
    pub fn rename_x11(&mut self, surface: &smithay::xwayland::X11Surface) {
        let dite = {
            let Some(suivie) = self
                .fenetres
                .iter()
                .find(|f| f.fenetre.x11_surface().is_some_and(|s| s == surface))
                .filter(|suivie| suivie.place.is_some())
            else {
                return;
            };
            let noms = suivie.names();
            (noms != suivie.annonces).then_some((suivie.numero, suivie.event_address(), noms))
        };
        self.announce_rename(dite);
    }

    /// Tells everyone of a rename, and lets the rules look at the new names.
    fn announce_rename(&mut self, dite: Option<(Numero, String, (String, String))>) {
        let Some((numero, adresse, (classe, titre))) = dite else {
            if !self.configuration.regles.is_empty() {
                self.arrange();
            }
            return;
        };
        if let Some(suivie) = self.fenetres.iter_mut().find(|f| f.numero == numero) {
            suivie.annonces = (classe.clone(), titre.clone());
        }
        self.emit_event("windowtitle", &adresse);
        self.emit_event("windowtitlev2", &format!("{adresse},{titre}"));
        self.sync_foreign_window(numero);
        if Some(numero) == self.monde.active() {
            self.emit_event("activewindow", &format!("{classe},{titre}"));
            self.emit_event("activewindowv2", &adresse);
        }
        if !self.configuration.regles.is_empty() {
            self.arrange();
        }
    }

    /// The number where this window will open, and whether to stay here.
    fn destination(&mut self, jugement: &Jugement) -> (u32, bool) {
        let ici = self.active_number();
        let (la, silencieux) = match &jugement.ecran {
            Some((lieu, silencieux)) => (self.screen_number(lieu), *silencieux),
            None => (ici, false),
        };
        let muette = jugement.sans_activation || jugement.sans_clavier;
        (la, la != ici && (silencieux || muette))
    }

    /// Offers a window from the start the place it will have: it draws itself
    /// this way only once.
    pub fn preconfigure(&mut self, surface: &WlSurface) {
        let Some(rang) = self
            .fenetres
            .iter()
            .position(|f| f.surface().is_some_and(|s| s.as_ref() == surface))
        else {
            return;
        };
        let pid = surface.client().and_then(|client| {
            let droits = client.get_credentials(&self.affichage).ok()?;
            u32::try_from(droits.pid).ok()
        });
        let propres = pid.map_or_else(Vec::new, |pid| self.launch_rules(pid));
        let suivie = &mut self.fenetres[rang];
        suivie.initiale = suivie.names();
        suivie.propres = propres;
        let jugement = self.judge(&self.fenetres[rang]);
        self.fenetres[rang].jugement = jugement.clone();

        // A program woken up gets the place its window had (DRI-5).
        let reveillee = self.sleeper_for(rang);
        self.fenetres[rang].reveillee = reveillee;
        if let Some((etat, taille)) = reveillee.and_then(|numero| self.place_kept(numero)) {
            let suivie = &mut self.fenetres[rang];
            suivie.feint = jugement.reported().map(|dit| (etat, dit));
            suivie.tell_state(etat, Some(taille));
            if let Some(toplevel) = suivie.fenetre.toplevel() {
                toplevel.send_configure();
            }
            return;
        }

        // Its first size already holds to what it announced.
        self.tell_minimums();
        let (ecran, _) = self.destination(&jugement);
        let ecran = self.monde.host(ecran);
        let suivie = &self.fenetres[rang];
        let souris = self.mouse_on_screen();
        // Its own size is not known yet.
        let calcul = |paire: &Option<regles::Paire>| self.compute_pair(paire.as_ref()?, None);
        // On the free plan every window floats (DRI-1).
        let flottera = self.free_screen(ecran)
            || suivie.will_float()
            || self
                .oversized(rang, ecran, calcul(&jugement.maxi))
                .is_some();
        let (etat, taille) = if flottera {
            let taille = calcul(&jugement.taille);
            let taille = taille.map(|taille| {
                suivie.clamp_size(taille, calcul(&jugement.mini), calcul(&jugement.maxi))
            });
            (
                Etat::Flottante,
                taille.map(|(l, h)| Rect::new(0.0, 0.0, l, h)),
            )
        } else {
            let reglage = self.upcoming_rules(ecran, false);
            let boite = self
                .monde
                .preview_open(ecran, &reglage, suivie.numero, souris);
            let commune = reglage.bordure;
            let bord = jugement.border().unwrap_or(commune);
            let muette = jugement.sans_activation || jugement.sans_clavier;
            match suivie.wanted_fullscreen(&jugement).filter(|_| !muette) {
                Some(Plein::Entier) => {
                    let plan = self.monde.plan();
                    let entier = Rect::new(0.0, 0.0, plan.largeur, plan.hauteur);
                    (Etat::Pleine(Plein::Entier), Some(entier))
                }
                Some(plein) => {
                    let barre = hauteur_barre(
                        &self.configuration.reglages.decor.barre,
                        Etat::Pleine(plein),
                        jugement.sans_barre,
                    );
                    (
                        Etat::Pleine(plein),
                        boite.map(|boite| {
                            let coupee = adjusted_box(&boite, commune, bord, None);
                            if barre > 0 {
                                boite_sous_barre(coupee, barre).unwrap_or(coupee)
                            } else {
                                coupee
                            }
                        }),
                    )
                }
                None => {
                    let pseudo = calcul(&jugement.taille).filter(|_| jugement.pseudo);
                    let barre = hauteur_barre(
                        &self.configuration.reglages.decor.barre,
                        Etat::Rangee,
                        jugement.sans_barre,
                    );
                    (
                        Etat::Rangee,
                        boite.map(|boite| {
                            let coupee = adjusted_box(&boite, commune, bord, pseudo);
                            if barre > 0 {
                                boite_sous_barre(coupee, barre).unwrap_or(coupee)
                            } else {
                                coupee
                            }
                        }),
                    )
                }
            }
        };
        let suivie = &mut self.fenetres[rang];
        suivie.feint = jugement.reported().map(|dit| (etat, dit));
        suivie.tell_state(etat, taille.map(|boite| to_rectangle(&boite).size));
        if let Some(toplevel) = suivie.fenetre.toplevel() {
            toplevel.send_configure();
        }
    }

    /// Computes two values of a rule. `fenetre` is the place the window would
    /// have without them, if we know it.
    fn compute_pair(&self, paire: &regles::Paire, fenetre: Option<Rect>) -> Option<(f64, f64)> {
        let plan = self.monde.plan();
        let souris = self.mouse_on_screen();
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
        let calculee = |mot: &String| regles::evaluate(mot, &valeur).map(f64::round);
        Some((calculee(&paire[0])?, calculee(&paire[1])?))
    }

    /// If the tile it would share goes past its maximum, a window floats.
    /// Here is then the share it would have had.
    fn oversized(&self, rang: usize, ecran: u32, maxi: Option<(f64, f64)>) -> Option<(f64, f64)> {
        let suivie = &self.fenetres[rang];
        let [_, grande] = suivie.size_limits();
        let borne = |borne: i32| {
            if borne > 0 {
                f64::from(borne)
            } else {
                f64::MAX
            }
        };
        let (l, h) = maxi.unwrap_or((borne(grande.w), borne(grande.h)));
        let reglage = self.upcoming_rules(ecran, false);
        let souris = self.mouse_on_screen();
        let (tuile, part) = self
            .monde
            .preview_share(ecran, &reglage, suivie.numero, souris);
        (tuile.l > l || tuile.h > h).then_some((part.l, part.h))
    }

    /// A window that just showed itself takes back the place of the one that
    /// slept there (DRI-5). False, there is no such place.
    fn reopen_window(&mut self, rang: usize) -> bool {
        let suivie = &self.fenetres[rang];
        // An X11 window is never offered its place before.
        let reveillee = match suivie.reveillee {
            None if suivie.fenetre.is_x11() => self.sleeper_for(rang),
            reveillee => reveillee,
        };
        let Some(numero) = reveillee else {
            return false;
        };
        let Some(veille) = self.veilleuses.iter().position(|v| v.numero == numero) else {
            return false;
        };
        self.veilleuses.remove(veille);
        // The plan has never ceased to hold a window of this number.
        self.fenetres[rang].numero = numero;
        let jugement = self.judge(&self.fenetres[rang]);
        let suivie = &mut self.fenetres[rang];
        suivie.reveillee = None;
        suivie.jugement = jugement;
        suivie.imposee = true;
        suivie.ouverte = Some(Instant::now());
        suivie.entre = true;
        suivie.partie = false;
        let (classe, titre) = suivie.names();
        suivie.annonces = (classe.clone(), titre.clone());
        let adresse = suivie.event_address();
        self.recentes.push(numero);
        let ici = self.monde.active_screen();
        let nom = match self.monde.workspace_of(numero) {
            Some(Err(nom)) => nom,
            Some(Ok(ecran)) => self.describe_screen(ecran).address(),
            None => self.describe_screen(ici).address(),
        };
        self.emit_event("windowtitle", &adresse);
        self.emit_event("windowtitlev2", &format!("{adresse},{titre}"));
        self.emit_event("openwindow", &format!("{adresse},{nom},{classe},{titre}"));
        self.sync_foreign_window(numero);
        self.arrange();
        self.announce_scale(self.monde.screen_of(numero).unwrap_or(ici));
        true
    }

    /// What one sees of the active screen, counted from its corner.
    pub(crate) fn seen_of_screen(&self) -> Vue {
        let rang = self.focused_output();
        Vue {
            cadre: self.seen_from(rang, self.drift_of(rang)),
            pixel: 1.0 / self.plane_factor(rang),
        }
    }

    /// What this output shows of a screen it looks at from there.
    fn seen_from(&self, rang: usize, derive: PointDuPlan) -> Rect {
        let vue = self.sorties[rang].vue().to_f64();
        let marge = self.monde.plan().margin(vue.into());
        Rect::new(marge.x + derive.x, marge.y + derive.y, vue.w, vue.h)
    }

    /// Where this box goes on the free plan, one seeing this much of it: the
    /// place the settings want, beside what it would cover.
    fn settle(
        &self,
        (ecran, numero): (u32, Numero),
        boite: Rect,
        vue: Rect,
        voisine: Option<Rect>,
    ) -> Rect {
        let placement = self.configuration.reglages.libre.placement;
        let (l, h) = (boite.l, boite.h);
        let voulue = match placement {
            Placement::Centre => None,
            Placement::Vide => {
                if let Some(libre) = self.monde.first_free(ecran, boite, numero, vue) {
                    return libre;
                }
                None
            }
            Placement::Pres | Placement::Ilot => {
                voisine.map(|voisine| Rect::new(voisine.x, voisine.y, l, h))
            }
            Placement::Souris => (ecran == self.monde.active_screen())
                .then(|| Rect::around(self.mouse_on_screen(), l, h).clamped_to(&vue)),
            Placement::Derniere => {
                let suivie = self.fenetres.iter().find(|f| f.numero == numero);
                let classe = suivie.map(|suivie| suivie.names().0);
                let place = classe.and_then(|classe| self.dernieres.get(&classe));
                let boite = place.map(|(x, y)| Rect::new(*x, *y, l, h));
                // Not where nobody would see it.
                boite.filter(|boite| vue.contains(boite.center()))
            }
        };
        let voulue = voulue.unwrap_or(boite);
        let libre = self.monde.free_spot(ecran, voulue, numero, Some(vue));
        // Beside the others is the next screen, where there is one: over them
        // then, a step aside.
        if !self.monde.goes_past_edges(ecran) && libre.clamped_to(&vue) != libre {
            return self.monde.cascaded(ecran, voulue, numero);
        }
        libre
    }

    /// A window of the free plan closes: its program will have the next one
    /// there, if the settings want it.
    fn note_last_place(&mut self, numero: Numero) {
        let libre = self
            .monde
            .screen_of(numero)
            .filter(|e| self.free_screen(*e));
        if let Some(boite) = libre.and_then(|_| self.monde.floating_box(numero))
            && let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero)
        {
            self.dernieres.insert(suivie.names().0, (boite.x, boite.y));
        }
    }

    /// Opens a window that just showed itself, the way its rules want.
    fn open_window(&mut self, rang: usize, voulue: (f64, f64)) {
        let jugement = self.judge(&self.fenetres[rang]);
        let (voulu, ailleurs) = self.destination(&jugement);
        let ecran = self.monde.host(voulu);
        // Another place of a plane than the one the view is at.
        let lieu = self.monde.place(voulu).filter(|_| {
            voulu != self.active_number()
                && (0..self.sorties.len()).all(|rang| self.shown_number(rang) != voulu)
        });
        let suivie = &self.fenetres[rang];
        let numero = suivie.numero;
        let parent = self.parent_of(suivie).filter(|_| jugement.ecran.is_none());
        let souris = self.mouse_on_screen();
        let plan = self.monde.plan();
        // On the free plan every window floats, at the size it asks for
        // (DRI-1): there is no tile to share.
        let mut flotte = self.fenetres[rang].will_float() || self.free_screen(ecran);
        let milieu = self.monde.center();
        let naturelle = Rect::around(milieu, voulue.0, voulue.1);
        let calcul =
            |paire: &Option<regles::Paire>| self.compute_pair(paire.as_ref()?, Some(naturelle));
        let taille = calcul(&jugement.taille);
        let (mini, maxi) = (calcul(&jugement.mini), calcul(&jugement.maxi));
        let mut depart = voulue;
        if !flotte && let Some(place) = self.oversized(rang, ecran, maxi) {
            (flotte, depart) = (true, place);
        }
        let d_office = self.free_screen(ecran)
            && !self.fenetres[rang].will_float()
            && self.oversized(rang, ecran, maxi).is_none();
        let finale = self.fenetres[rang].clamp_size(taille.unwrap_or(depart), mini, maxi);
        let voulu = Rect::around(milieu, finale.0, finale.1);
        let position = jugement.position.as_ref();
        let position = position.and_then(|paire| self.compute_pair(paire, Some(voulu)));
        let imposee = flotte && (taille.is_some() || finale != voulue);
        let ancre = if jugement.epingle {
            jugement.ancre.or(Some(Ancre::Vue))
        } else {
            jugement.ancre
        };
        let epinglee = flotte && ancre.is_some();
        let decalage = self.pin_shift(ecran);
        let plein = self.fenetres[rang].wanted_fullscreen(&jugement);
        // Like in Hyprland: covering the screen without having the keyboard
        // would get in the way.
        let muette = jugement.sans_activation || jugement.sans_clavier;
        let plein = plein.filter(|_| !epinglee && !muette);

        let ici = self.monde.active_screen();
        // On the free plan it opens in front of the eyes, wherever they are;
        // next to its parent, if it has one.
        let sans_bord = self.monde.is_boundless(ecran);
        // A special workspace shown there takes it, and is not on the plane.
        let special = sans_bord && self.monde.shown_special(ecran).is_some();
        let derive = Some(lieu.unwrap_or_else(|| self.drift_on(ecran))).filter(|derive| {
            let libre = parent.is_none() || jugement.centre || position.is_some();
            (ecran == ici || sans_bord) && libre && !special && *derive != PointDuPlan::default()
        });
        let vue = self.seen_from(
            self.output_for(ecran),
            lieu.unwrap_or_else(|| self.drift_on(ecran)),
        );
        let voisine = self.monde.active();
        let voisine = voisine.filter(|active| self.monde.screen_of(*active) == Some(ecran));
        let ilot = voisine.and_then(|active| self.monde.island_of(active));
        let ilot = ilot
            .filter(|_| self.configuration.reglages.libre.placement == Placement::Ilot)
            .map(|(nom, _)| nom);
        let voisine = voisine.and_then(|active| self.monde.floating_box(active));
        // Nobody said where: it goes beside those it would cover.
        let a_cote = (sans_bord || self.free_screen(ecran))
            && !special
            && parent.is_none()
            && position.is_none()
            && !jugement.centre
            && !epinglee
            && plein.is_none();
        self.monde.prepare(ecran);
        let reglage = self.upcoming_rules(ecran, flotte);
        let sien = (reglage != *self.monde.rules()).then_some(reglage);
        self.monde.customize(ecran, sien);
        let barree = jugement
            .groupe
            .iter()
            .any(|regle| matches!(regle, regles::GroupeRegle::Refusee));
        let entre = !barree && !epinglee && plein.is_none() && !self.fenetres[rang].floats_alone();
        let gestes = |monde: &mut Monde| {
            match parent {
                _ if !flotte => monde.open(numero, souris, !barree),
                // Into the floating group that has the keyboard, like in
                // Hyprland; a window that floats by itself stays apart.
                None if entre && monde.join_active_group(numero) => return,
                Some(parent) => monde.open_dialog(numero, parent, finale),
                None => monde.open_floating(numero, finale),
            }
            if let Some(boite) = monde.floating_box(numero)
                && (imposee || position.is_some() || jugement.centre)
            {
                let milieu = match parent {
                    Some(_) if !jugement.centre => boite.center(),
                    _ => milieu,
                };
                let mut boite = Rect::around(milieu, finale.0, finale.1);
                if let Some((x, y)) = position {
                    (boite.x, boite.y) = (x, y);
                }
                // Too big, it is its beginning that gets out: Hyprland does
                // this.
                boite.x = boite.x.max(0.0).min(plan.largeur - boite.l);
                boite.y = boite.y.max(0.0).min(plan.hauteur - boite.h);
                monde.set_floating_box(numero, boite);
            }
            if let Some(derive) = derive
                && let Some(boite) = monde.floating_box(numero)
            {
                monde.set_floating_box(numero, boite.translate(derive.x, derive.y));
            }
            if d_office {
                monde.set_matter_of_course(numero, true);
            }
            if epinglee && monde.active() == Some(numero) {
                monde.anchor(ancre, PointDuPlan::default());
                if ancre == Some(Ancre::Vue) {
                    monde.shift_pinned(numero, decalage);
                }
            } else if plein.is_some() {
                monde.cover(numero, plein);
            }
            if jugement.sans_clavier {
                monde.silence(numero, Some(true));
            } else if jugement.sans_activation && !ailleurs {
                monde.silence(numero, Some(false));
            }
        };
        if ailleurs {
            self.monde.on_screen(ecran, gestes);
        } else {
            if ecran != self.monde.active_screen() {
                self.monde.goto(ecran);
            }
            let avant = self.monde.active();
            gestes(&mut self.monde);
            if let Some(avant) = avant.filter(|_| muette && ecran == ici) {
                self.monde.focus_hovered(avant);
            }
        }
        // A tab has the place of its group.
        let seule = self.monde.group_of_anywhere(numero).len() < 2;
        if a_cote
            && seule
            && let Some(boite) = self.monde.floating_box(numero)
        {
            let boite = self.settle((ecran, numero), boite, vue, voisine);
            self.monde.set_floating_box(numero, boite);
            if let Some(ilot) = ilot {
                self.monde.join_island(&ilot, numero);
            }
        }
        let etat = match plein {
            Some(plein) => Etat::Pleine(plein),
            None if flotte => Etat::Flottante,
            None => Etat::Rangee,
        };
        if jugement.groupe.contains(&regles::GroupeRegle::Poser)
            && !flotte
            && self.monde.group_of_anywhere(numero).is_empty()
        {
            // A `group` rule: it opens as a group of its own, locked if the
            // rule says so.
            if self.monde.toggle_group(numero, souris) {
                let adresse = self.adresse_de(numero);
                self.emit_event("togglegroup", &format!("1,{adresse}"));
            }
            if jugement.groupe.contains(&regles::GroupeRegle::Verrouillee) {
                self.monde.lock_group(numero, true);
            }
        }
        let dits = {
            let suivie = &mut self.fenetres[rang];
            suivie.imposee = imposee;
            suivie.naturelle = voulue;
            suivie.feint = jugement.reported().map(|dit| (etat, dit));
            suivie.pseudo = jugement.pseudo.then(|| taille.unwrap_or_default());
            let premiere = suivie.ouverte.is_none();
            suivie.ouverte = Some(Instant::now());
            suivie.entre = true;
            suivie.partie = false;
            suivie.jugement = jugement;
            if premiere {
                let (classe, titre) = suivie.names();
                suivie.annonces = (classe.clone(), titre.clone());
                Some((suivie.event_address(), classe, titre))
            } else {
                // Shown again: it had already announced itself.
                None
            }
        };
        self.recentes.push(numero);
        if let Some((adresse, classe, titre)) = dits {
            let nom = match self.monde.workspace_of(numero) {
                Some(Ok(n)) => {
                    let place = self.monde.number_of(numero);
                    self.describe_screen(place.unwrap_or(n)).address()
                }
                Some(Err(nom)) => nom,
                None => self.describe_screen(ecran).address(),
            };
            self.emit_event("windowtitle", &adresse);
            self.emit_event("windowtitlev2", &format!("{adresse},{titre}"));
            self.emit_event("openwindow", &format!("{adresse},{nom},{classe},{titre}"));
        }
        if self
            .monde
            .groups_of(self.monde.screen_of(numero).unwrap_or(ecran))
            .iter()
            .any(|(_, membres, ..)| membres.contains(&numero) && membres.len() > 1)
        {
            // It opened into the group of the focused one: the tab shown
            // until now leaves the keyboard, then the newcomer takes it.
            self.dire_active_partie();
        }
        self.sync_foreign_window(numero);
        self.arrange();
        // Its monitor tells it its scale: it renders itself at the density
        // of the screen it opened on.
        let ecran = self.monde.screen_of(numero).unwrap_or(ecran);
        self.announce_scale(ecran);
    }

    /// A window just changed its image: it opens at the first one, and closes
    /// again if it has none left.
    pub fn window_committed(&mut self, surface: &WlSurface) {
        let Some(suivie) = self.by_surface(surface) else {
            return;
        };
        suivie.fenetre.on_commit();
        // A window of X11 is opened by its map, not by its first image: the
        // pixels of an X11 client may come later, one repaint at a time.
        let (numero, montre) = (
            suivie.numero,
            suivie.shows_content()
                || suivie
                    .fenetre
                    .x11_surface()
                    .is_some_and(|surface| surface.is_mapped()),
        );
        let taille = suivie.fenetre.geometry().size;
        let voulue = (f64::from(taille.w), f64::from(taille.h));
        match suivie.place {
            None if montre && !taille.is_empty() => {
                let rang = self.fenetres.iter().position(|f| f.numero == numero);
                if let Some(rang) = rang
                    && !self.reopen_window(rang)
                {
                    self.open_window(rang, voulue);
                }
            }
            Some(_) if !montre => {
                self.leave_image(numero);
                self.note_last_place(numero);
                self.recentes.retain(|recente| *recente != numero);
                self.monde.close(numero);
                self.arrange();
            }
            Some(place)
                if place.etat == Etat::Flottante
                    && !suivie.imposee
                    && place.boite.size != taille =>
            {
                self.monde.set_size(numero, voulue);
                self.arrange();
            }
            // It may announce another minimum at any time.
            Some(_) => {
                let suivie = self.fenetres.iter().find(|f| f.numero == numero);
                let annonce = suivie.and_then(|suivie| self.announced_minimum(suivie));
                if annonce != self.monde.minimum_of(numero) {
                    self.arrange();
                }
            }
            None => {}
        }
    }

    /// Forgets a destroyed window.
    pub fn forget_window(&mut self, surface: &WlSurface) {
        self.keep_last_image(surface);
        let Some(rang) = self
            .fenetres
            .iter()
            .position(|f| f.surface().is_some_and(|s| s.as_ref() == surface))
        else {
            return;
        };
        self.leave_image(self.fenetres[rang].numero);
        self.note_last_place(self.fenetres[rang].numero);
        let suivie = self.fenetres.remove(rang);
        if suivie.ouverte.is_some() {
            self.emit_event("closewindow", &suivie.event_address());
        }
        self.forget_foreign_window(suivie.numero);
        self.espace.unmap_elem(&suivie.fenetre);
        self.monde.close(suivie.numero);
        self.recentes.retain(|recente| *recente != suivie.numero);
        self.arrange();
    }

    /// Puts everything in accord with the plan: places, keyboard and view.
    pub fn arrange(&mut self) {
        if self.en_visee {
            return;
        }
        let actif = self.active_number();
        if actif != self.dernier {
            self.precedent = std::mem::replace(&mut self.dernier, actif);
        }
        if !self.configuration.regles.is_empty() || !self.rangements_choisis.is_empty() {
            self.apply_screen_rules();
        }
        self.judge_windows();
        self.tell_minimums();
        self.fit_screens();
        if self.prise.is_none() && self.ilot_tenu.is_none() {
            self.monde.gather_strays();
        }
        self.place();
        let active = self.active_window().map(|suivie| suivie.fenetre.clone());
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
        self.grant_keyboard();
        let active = self.monde.active();
        if let Some(active) = active
            && self.recentes.first() != Some(&active)
        {
            self.recentes.retain(|recente| *recente != active);
            self.recentes.insert(0, active);
        }
        let nouvelle = active.is_some() && active != self.menee;
        self.menee = active.or(self.menee);
        let de_la_main = std::mem::take(&mut self.de_la_main);
        self.follow_active_screen();
        if self.unroll_globes() {
            // The windows go with their screen to its other side.
            self.place();
        }
        self.forget_drifts();
        if nouvelle {
            self.show_active(de_la_main);
        }
        // The reduced motion of the accessibility (A11Y-1): the cameras pose
        // themselves on their screen this very image — no glide, no
        // in-between place.
        self.aim_cameras(self.configuration.reglages.animations.still());
        self.report_changes();
        self.remember_session();
        self.redraw();
    }

    /// The keyboard goes to the active window, to the lock or to a layer that
    /// wants it before, unless an open menu holds it. An interactive layer
    /// that took it by itself (on demand, clicked) keeps it: a rearrangement
    /// is not an activation; only a deliberate activation from elsewhere — a
    /// window being activated, its end — takes it back from it.
    pub fn grant_keyboard(&mut self) {
        // The session lock wins over everything — a layer holding the
        // keyboard yields it the moment the session locks, or hyprlock
        // would sit there with no keys to read.
        if self.verrouille {
            self.clavier_de_couche = None;
        }
        let exclusive = self.keyboard_layer();
        let mut tenue = None;
        if exclusive.is_none()
            && let Some((surface, active)) = self.clavier_de_couche.take()
            && (self.is_menu(&surface) || self.layer_wants_keyboard(&surface))
            && self.monde.active() == active
        {
            tenue = Some(surface.clone());
            self.clavier_de_couche = Some((surface, active));
        }
        let surface = if self.verrouille {
            // While locked, only the lock holds the keyboard. When its
            // client is gone, no one holds it: no window, no layer, may
            // take it back.
            self.locked_surface()
        } else {
            exclusive.or(tenue).or_else(|| {
                self.active_window()
                    .and_then(|suivie| suivie.surface().map(|s| s.into_owned()))
            })
        };
        if let Some(clavier) = self.siege.get_keyboard()
            && (!clavier.is_grabbed() || self.siege.input_method().keyboard_grabbed())
            && clavier.current_focus() != surface
        {
            // Under the grab of an input method, the focus still moves: the
            // method must know where the keys are meant for, or it would
            // write into a window that lost the keyboard. Its grab forwards
            // the change. The grabs of the menus keep theirs.
            clavier.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    /// What the view will show once placed in front of this window.
    pub fn view_frame(&self, suivie: &Suivie) -> Rectangle<i32, Logical> {
        if let Some(rang) = self.output_of_pinned(suivie.numero) {
            let coin = self.view_of(rang).to_i32_round();
            return Rectangle::new(coin, self.sorties[rang].vue());
        }
        let ecran = self.monde.screen_of(suivie.numero);
        let vue = ecran.map_or(self.view_size(), |numero| self.view_size_of(numero));
        let coin = ecran.map_or_else(
            || self.view().to_i32_round(),
            |numero| self.corner_of(numero),
        );
        Rectangle::new(coin, vue)
    }

    /// Places the windows where the plan wants them.
    pub fn place(&mut self) {
        // At the logical pixel: a pinned one keeps this way its distance to
        // the view.
        let vue = self.pin_origin_on(0);
        let mut poses = self.monde.placements(vue);
        // Each pinned one is counted from the view of its own monitor.
        let mut verres = BTreeMap::new();
        for posee in &mut poses {
            let pose = &mut posee.pose;
            if let Some(rang) = self.output_of_pinned(pose.fenetre) {
                let sienne = self.pin_origin_on(rang);
                pose.boite = pose.boite.translate(sienne.x - vue.x, sienne.y - vue.y);
                let cadre = Rectangle::new(self.view_of(rang), self.sorties[rang].vue().to_f64());
                verres.insert(pose.fenetre, cadre);
            } else if let Some(ecran) = posee.ecran
                && self.monde.is_boundless(ecran)
                && (matches!(pose.etat, Etat::Pleine(_))
                    || self.monde.special_of(pose.fenetre).is_some())
            {
                // What covers the plane without an edge covers the view, and
                // a special workspace opens in front of it.
                let derive = self.drift_on(ecran);
                pose.boite = pose.boite.translate(derive.x, derive.y);
            }
        }
        let derives: BTreeMap<_, _> = self
            .monde
            .screens()
            .map(|(numero, ..)| (numero, self.drift_on(numero)))
            .collect();
        let passages = self.monocle_passages(&poses);
        let active = self.monde.active();
        let teintes = self.configuration.reglages.fenetres.clone();
        let groupes = self.configuration.reglages.groupes.clone();
        let maintenant = Instant::now();
        // What the hand holds, or changes the size of, follows it.
        let en_main = self.prise.as_ref().filter(|prise| prise.partie);
        let en_main = en_main.map(|prise| (prise.numero, prise.sorte));
        // Found by their number once for all: a plane may hold hundreds.
        let posees: BTreeSet<_> = poses.iter().map(|p| p.pose.fenetre).collect();
        let rangs = self.fenetres.iter().enumerate();
        let rangs: BTreeMap<_, _> = rangs.map(|(rang, f)| (f.numero, rang)).collect();
        for suivie in &mut self.fenetres {
            if suivie.place.is_some() && !posees.contains(&suivie.numero) {
                suivie.place = None;
                self.espace.unmap_elem(&suivie.fenetre);
            }
        }
        for veilleuse in &mut self.veilleuses {
            veilleuse.place = None;
        }
        let echelle = self.sorties[0].echelle();
        let vue = self.view_size().to_f64();
        let sans_case = Rectangle::new(self.view(), vue);
        // While the view glides to its screen, what the hand carries there
        // stays under the mouse (QUO-12).
        let portee = self.carried();
        let sous = self.mouse_output();
        let but = self.target_of(sous);
        let glissement = (self.view_of(sous) - Point::from((but.x, but.y))).to_i32_round();
        let principal = self.main_screen();
        // Who has another size to draw, and who goes elsewhere.
        let (mut dites, mut partants) = (Vec::new(), Vec::new());
        // From the lowest to the highest: the order in which we place them is
        // the one of the pile. From 1: an image may be left under the lowest.
        for (hauteur, posee) in (1..).zip(&poses) {
            let pose = &posee.pose;
            let rang = rangs.get(&pose.fenetre);
            let Some(suivie) = rang.and_then(|rang| self.fenetres.get_mut(*rang)) else {
                // A sleeping window (DRI-5): its image alone is placed.
                let mut veilleuses = self.veilleuses.iter_mut();
                if let Some(veilleuse) = veilleuses.find(|v| v.numero == pose.fenetre) {
                    let regles = posee
                        .ecran
                        .map_or(self.monde.rules(), |n| self.monde.rules_for(n));
                    veilleuse.bord = match pose.etat {
                        Etat::Pleine(Plein::Entier) => 0,
                        _ => regles.bordure.round() as i32,
                    };
                    veilleuse.hauteur = hauteur;
                    veilleuse.place = Some(Place {
                        boite: to_rectangle(&pose.boite),
                        etat: pose.etat,
                        barre: 0,
                        cachee: pose.cachee,
                        masquee: pose.masquee,
                        epinglee: self.monde.anchor_of(pose.fenetre) == Some(Ancre::Vue),
                    });
                    let teinte = if active == Some(veilleuse.numero) {
                        &teintes.active
                    } else {
                        &teintes.inactive
                    };
                    veilleuse.cadre.paint(teinte.couleurs[0], 1.0);
                    veilleuse.render_label(echelle);
                }
                continue;
            };
            suivie.hauteur = hauteur;
            let commune = posee
                .ecran
                .map_or(self.monde.rules(), |n| self.monde.rules_for(n));
            let commune = commune.bordure;
            let bord = suivie.jugement.border().unwrap_or(commune);
            suivie.bord = bord.round() as i32;
            // The band over the tile (REN-2, REN-2 bis): the strip of tabs
            // of the group when the window is grouped — every member of the
            // group carries it, the way they all tell the tile — the title
            // band of the settings otherwise.
            let membres = self.monde.group_of_anywhere(pose.fenetre);
            let groupee = !membres.is_empty();
            let barre = if membres.is_empty() {
                hauteur_barre(
                    &self.configuration.reglages.decor.barre,
                    pose.etat,
                    suivie.jugement.sans_barre,
                )
            } else {
                hauteur_onglets(&groupes.bande, membres.len(), pose.etat)
            };
            let boite = match pose.etat {
                Etat::Rangee => {
                    if suivie.pseudo == Some((0.0, 0.0)) {
                        // Small enough for it to be seen.
                        let marge = 2.0 * commune - 10.0;
                        suivie.pseudo = Some((pose.boite.l + marge, pose.boite.h + marge));
                    }
                    adjusted_box(&pose.boite, commune, bord, suivie.pseudo)
                }
                Etat::Pleine(Plein::Maximise) => adjusted_box(&pose.boite, commune, bord, None),
                _ => pose.boite,
            };
            let (boite, barre) = if barre > 0 {
                boite_sous_barre(boite, barre).map_or((boite, 0), |coupee| (coupee, barre))
            } else {
                (boite, 0)
            };
            // The strip of tabs stands only where the band does: too small a
            // tile gives the band up, and the tabs with it.
            suivie.onglets = if barre > 0 && !membres.is_empty() {
                Onglets {
                    verrou: self.monde.group_lock_anywhere(pose.fenetre),
                    membres,
                    bande: groupes.bande,
                }
            } else {
                Onglets::default()
            };
            let mut boite = to_rectangle(&boite);
            if portee == Some(suivie.numero) && posee.ecran == Some(principal) {
                boite.loc += glissement;
            }
            let place = Place {
                boite,
                etat: pose.etat,
                barre,
                cachee: pose.cachee,
                masquee: pose.masquee,
                epinglee: self.monde.anchor_of(pose.fenetre) == Some(Ancre::Vue),
            };
            let avant = suivie.place.replace(place);
            let rangee = self.monde.island_of(pose.fenetre);
            let rangee = rangee.is_some_and(|(_, rangee)| rangee);
            if groupee || rangee || avant.is_some_and(|avant| avant.etat != place.etat) {
                // It floats at the size we chose for it, or its group, or the
                // island that tiles it.
                suivie.imposee = true;
            }
            let libre = place.etat == Etat::Flottante && !suivie.imposee;
            let dite = suivie.tell_state(place.etat, (!libre).then_some(place.boite.size));
            let tenue = en_main
                .is_some_and(|(numero, sorte)| numero == suivie.numero || sorte == Prise::Coin);
            let (jugement, est_active) = (&suivie.jugement, Some(suivie.numero) == active);
            let verrou = groupee && self.monde.group_lock_anywhere(pose.fenetre);
            let du_groupe = match (est_active, verrou) {
                (true, false) => &groupes.active,
                (false, false) => &groupes.inactive,
                (true, true) => &groupes.active_verrouillee,
                (false, true) => &groupes.inactive_verrouillee,
            };
            let bordure = match (est_active, &jugement.teintes[..]) {
                (true, [active, ..]) => (*active).into(),
                (false, [_, inactive]) => (*inactive).into(),
                _ if groupee => du_groupe.clone(),
                (true, _) => teintes.active.clone(),
                (false, _) => teintes.inactive.clone(),
            };
            // The opacity of a rule wins; else the decor of the settings
            // says so (REN-1), like Hyprland's active_opacity.
            let decor = &self.configuration.reglages.decor;
            let presence = match (place.etat, jugement.opacite) {
                (Etat::Pleine(_), Some([_, _, pleine])) => pleine,
                (_, Some([active, inactive, _])) => {
                    if est_active {
                        active
                    } else {
                        inactive
                    }
                }
                (Etat::Pleine(_), None) => decor.opacite_pleine,
                _ if est_active => decor.opacite_active,
                _ => decor.opacite_inactive,
            };
            let ombre = match decor.ombre.couleur_inactive {
                Some(inactive) if !est_active => inactive,
                _ => decor.ombre.couleur,
            };
            // Where its screen stands on the plane: it travels within it.
            let case = posee.ecran.and_then(|n| self.monde.cell_of(n));
            let verre = verres.get(&pose.fenetre).copied();
            let ecran = case.map_or(verre.unwrap_or(sans_case), |case| {
                let coin = self.monde.plan().frame_of(case, vue.into());
                Rectangle::new((coin.x, coin.y).into(), vue)
            });
            // Without a screen, that corner is the one of the view, which moves
            // on its own.
            let coin = case.map_or_else(Point::default, |_| ecran.loc);
            let animations = &self.configuration.reglages.animations;
            let boite = place.boite.to_f64();
            let seen = !place.cachee && !place.masquee;
            let avant = avant.filter(|avant| !avant.cachee && !avant.masquee);
            match &mut suivie.vie {
                Some(vie) if !std::mem::take(&mut suivie.entre) => {
                    let voyage = if tenue || place.epinglee || !seen || avant.is_none() {
                        Voyage::Aucun
                    } else if libre && avant.is_some_and(|a| a.boite.size != place.boite.size) {
                        Voyage::Taille
                    } else {
                        Voyage::Anime
                    };
                    if voyage == Voyage::Anime && vie.stays(coin) && !vie.goes_to(boite, coin) {
                        if let Some(serie) = dite.filter(|_| suivie.muette_depuis.is_none()) {
                            dites.push((suivie.numero, serie));
                        }
                        let ici = suivie.retenue.or(avant.map(|avant| avant.boite));
                        partants.push((suivie.numero, boite, coin, ici));
                    } else {
                        suivie.retenue = None;
                        vie.move_to(boite, coin, voyage, animations, maintenant);
                    }
                    if let Some(passage) = passages.get(&suivie.numero) {
                        vie.relay(passage.origin(boite), maintenant);
                    }
                    vie.dress(presence, bordure, ombre.into(), animations, maintenant);
                    if est_active && !suivie.actif {
                        vie.focus(maintenant);
                        suivie.reperes.crochets = Some(maintenant);
                    }
                }
                vie => {
                    suivie.entre = false;
                    let entree = Entree {
                        boite,
                        ecran,
                        coin,
                        presence,
                        bordure,
                        ombre: ombre.into(),
                        style: suivie.jugement.animation.as_deref(),
                        animee: seen && !suivie.jugement.sans_animation,
                    };
                    suivie.reperes.onde = entree.animee.then_some(maintenant);
                    *vie = Some(Vie::open(entree, animations, maintenant));
                }
            }
            suivie.actif = est_active;
            if est_active {
                suivie.reperes.urgente = None;
            }
            suivie.live(&self.configuration.reglages, maintenant);
            if place.cachee || place.masquee {
                self.espace.unmap_elem(&suivie.fenetre);
            } else {
                self.espace
                    .map_element(suivie.fenetre.clone(), place.boite.loc, false);
                // An X11 window is told its box itself: the plan drives its
                // place, the client never moves itself. X11 knows one screen,
                // no plane: outside of it, the mouse is lost. Every one of
                // our screens is that screen.
                let ecran = posee.ecran.unwrap_or(self.monde.active_screen());
                let case = self.monde.cell_of(ecran).unwrap_or_default();
                let coin = self.monde.plan().frame_of(case, vue.into());
                // It is told where the view shows it, not where the plane
                // holds it.
                let derive = derives.get(&ecran).copied().unwrap_or_default();
                let mut boite = place.boite;
                boite.loc -= Point::from((coin.x + derive.x, coin.y + derive.y)).to_i32_round();
                if suivie.x11_boite != Some(boite)
                    && let Some(x11) = suivie.fenetre.x11_surface().cloned()
                    && x11.configure(boite).is_ok()
                {
                    suivie.x11_boite = Some(boite);
                }
            }
        }
        self.await_windows(dites);
        self.drop_awaited();
        self.send_off(partants, maintenant);
        self.follow_monocle();
    }

    /// Those that go elsewhere leave together: at once, or when the last one
    /// has drawn its new size (DISP-4).
    fn send_off(&mut self, partants: Vec<Partant>, maintenant: Instant) {
        let attend = self.transaction.is_some();
        let reglages = &self.configuration.reglages;
        for (numero, boite, coin, ici) in partants {
            let Some(suivie) = self.fenetres.iter_mut().find(|f| f.numero == numero) else {
                continue;
            };
            suivie.retenue = ici.filter(|_| attend);
            match (suivie.retenue, &mut suivie.vie) {
                (Some(ici), _) => self.espace.relocate_element(&suivie.fenetre, ici.loc),
                (None, Some(vie)) => {
                    let animations = &reglages.animations;
                    vie.move_to(boite, coin, Voyage::Anime, animations, maintenant);
                }
                _ => {}
            }
            suivie.live(reglages, maintenant);
        }
    }

    /// The cell of the active screen.
    pub fn active_cell(&self) -> Case {
        self.monde
            .cell_of(self.monde.active_screen())
            .unwrap_or_default()
    }

    /// Makes the active one float, or tiles it. A window that never floated
    /// takes a comfortable size, not the one of its tile.
    pub fn toggle_float(&mut self) {
        let plan = self.monde.plan();
        let taille = ((plan.largeur * 0.6).round(), (plan.hauteur * 0.65).round());
        self.monde.toggle_float(taille, self.mouse_on_screen());
        self.arrange();
    }

    /// The windows of this group, once out of it, float at the size they
    /// asked for.
    pub fn note_group_sizes(&mut self, numero: Numero) {
        for membre in self.monde.group_of_anywhere(numero) {
            if let Some(suivie) = self.fenetres.iter().find(|f| f.numero == membre) {
                self.monde.note_size(membre, suivie.naturelle);
            }
        }
    }

    /// The active one now floats at the size we give it, no longer its own.
    pub fn impose_size(&mut self) {
        if let Some(active) = self.monde.active()
            && let Some(suivie) = self.by_number(active)
        {
            suivie.imposee = true;
        }
    }

    /// The same, for all these.
    pub(crate) fn impose_sizes(&mut self, fenetres: &[Numero]) {
        for suivie in &mut self.fenetres {
            suivie.imposee |= fenetres.contains(&suivie.numero);
        }
    }

    /// The top left corner of the view, once placed in front of the active
    /// screen.
    pub fn view_origin(&self) -> Point<i32, Logical> {
        let vue = self.sorties[self.focused_output()].vue().to_f64();
        let but = self.monde.plan().frame_of(self.active_cell(), vue.into());
        let derive = self.drift_on(self.monde.active_screen());
        Point::<f64, Logical>::from((but.x + derive.x, but.y + derive.y)).to_i32_round()
    }

    /// A client asks to cover the screen, or to stop doing it.
    pub fn request_fullscreen(&mut self, surface: &WlSurface, plein: Option<Plein>) {
        let Some(suivie) = self
            .fenetres
            .iter_mut()
            .find(|f| f.surface().is_some_and(|s| s.as_ref() == surface))
        else {
            return;
        };
        if suivie.place.is_none() {
            suivie.demande = plein;
        } else if !plein.is_some_and(|plein| suivie.jugement.rejects(plein)) {
            let numero = suivie.numero;
            self.monde.cover(numero, plein);
            self.arrange();
        }
    }

    pub fn visible_windows(&self) -> impl Iterator<Item = (&Suivie, Place)> {
        visible_windows(&self.espace, &self.fenetres)
    }

    /// What the mouse touches at this point of the plane: a window, and the
    /// surface that receives the gesture, with its position. Out of its place,
    /// a window receives nothing; its menus, yes — and a menu over the title
    /// band wins over the band itself, the way `hyprbars` leaves the popups
    /// their clicks (REN-2).
    pub fn beneath(&self, point: Point<f64, Logical>) -> Option<Dessous> {
        let fenetre = self.window_beneath(point);
        // A sleeping window (DRI-5) has no surface: nobody hears of the
        // gesture but us.
        let sur = fenetre.as_ref().map(|(_, hauteur)| *hauteur);
        if let Some(veilleuse) = self.sleeper_beneath(point, sur) {
            return Some(Dessous {
                numero: veilleuse.numero,
                surface: None,
                bande: false,
            });
        }
        fenetre.map(|(dessous, _)| dessous)
    }

    /// The window under this point, and its rank in the pile.
    fn window_beneath(&self, point: Point<f64, Logical>) -> Option<(Dessous, usize)> {
        self.window_beneath_but(point, None)
    }

    /// The same, seen through this one.
    pub fn window_beneath_but(
        &self,
        point: Point<f64, Logical>,
        sauf: Option<Numero>,
    ) -> Option<(Dessous, usize)> {
        let mut fenetres = self.visible_windows();
        let mut fenetres = fenetres.by_ref().filter(|(f, _)| Some(f.numero) != sauf);
        fenetres.find_map(|(suivie, place)| {
            let bord = suivie.bord;
            let coin = self.corner_at(suivie, &place, point);
            let origine = place.boite.loc - suivie.fenetre.geometry().loc;
            let relatif = point - origine.to_f64();
            let sous = |sorte| suivie.fenetre.surface_under(relatif, sorte);
            let dans = coin == Coin::Aucun && place.boite.to_f64().contains(point);
            let surface =
                sous(WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE).or_else(|| {
                    dans.then(|| sous(WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE))
                        .flatten()
                });
            // The title band, right above the client (REN-2): ours, when no
            // surface of the window stands over it.
            let bande = place.barre > 0
                && surface.is_none()
                && Rectangle::new(
                    place.boite.loc - Point::from((0, place.barre as i32)),
                    Size::from((place.boite.size.w, place.barre as i32)),
                )
                .to_f64()
                .contains(point);
            let mut avec_bord = place.boite;
            avec_bord.loc -= (bord, bord).into();
            avec_bord.size += (2 * bord, 2 * bord).into();
            // What the corner cut away shows what is behind: so does the mouse.
            let cadre = coin != Coin::Coupe && (bande || avec_bord.to_f64().contains(point));
            (surface.is_some() || cadre).then(|| {
                let dessous = Dessous {
                    numero: suivie.numero,
                    surface: surface.map(|(surface, d)| (surface, (d + origine).to_f64())),
                    bande,
                };
                (dessous, suivie.hauteur)
            })
        })
    }

    /// The edge of a window this point of the plane takes, to resize it
    /// (`windows.resize_on_border`): its border and a little around, never
    /// what a window shows. A floating window lends its edges over the ones
    /// below; between tiles, the first one answers.
    pub fn edge_beneath(&self, point: Point<f64, Logical>) -> Option<(Numero, Bords)> {
        let reglages = &self.configuration.reglages;
        if !reglages.fenetres.bords_tirables || self.verrouille {
            return None;
        }
        // The bar, a panel or a menu over the edge keeps its clicks.
        if self.bar_beneath(point).is_some()
            || self.menu_beneath(point).is_some()
            || self.is_map_at(point - self.mouse_view())
        {
            return None;
        }
        let portee = f64::from(reglages.fenetres.portee_des_bords);
        let arrondis = f64::from(crate::decor::rayon_contenu(&reglages.decor, 1.0));
        let mut tuile = None;
        for (suivie, place) in self.visible_windows() {
            let mut boite = place.boite.to_f64();
            let relatif = point - (boite.loc - suivie.fenetre.geometry().loc.to_f64());
            let menu = WindowSurfaceType::POPUP | WindowSurfaceType::SUBSURFACE;
            if suivie.fenetre.surface_under(relatif, menu).is_some() {
                return None;
            }
            // The band and the window under it have their edges together.
            boite.loc.y -= f64::from(place.barre);
            boite.size.h += f64::from(place.barre);
            let coupe = self.corner_at(suivie, &place, point) != Coin::Aucun;
            if boite.contains(point) && !coupe {
                return None;
            }
            if matches!(place.etat, Etat::Pleine(_)) {
                continue;
            }
            let bord = f64::from(suivie.bord);
            let coin = arrondis + bord + COIN_DES_BORDS;
            let Some(bords) = Bords::at(boite, point, bord + portee, coin) else {
                continue;
            };
            if place.etat == Etat::Flottante {
                return Some((suivie.numero, bords));
            }
            tuile.get_or_insert((suivie.numero, bords));
        }
        tuile
    }

    /// What the round corners of this window leave at this point (QUO-11).
    fn corner_at(&self, suivie: &Suivie, place: &Place, point: Point<f64, Logical>) -> Coin {
        let decor = &self.configuration.reglages.decor;
        let rayon = f64::from(crate::decor::rayon_contenu(decor, 1.0));
        if rayon == 0.0 || place.etat == Etat::Pleine(Plein::Entier) {
            return Coin::Aucun;
        }
        // The band and the window under it have their corners together.
        let mut boite = place.boite.to_f64();
        boite.loc.y -= f64::from(place.barre);
        boite.size.h += f64::from(place.barre);
        // How far past the center of the nearest corner, on each axis.
        let depasse =
            |x: f64, debut: f64, long: f64| (debut + rayon - x).max(x - debut - long + rayon);
        let dx = depasse(point.x, boite.loc.x, boite.size.w);
        let dy = depasse(point.y, boite.loc.y, boite.size.h);
        if dx <= 0.0 || dy <= 0.0 {
            return Coin::Aucun;
        }
        let puissance = f64::from(decor.puissance_arrondis.clamp(1.0, 10.0));
        let loin = (dx.powf(puissance) + dy.powf(puissance)).powf(1.0 / puissance);
        if loin <= rayon {
            Coin::Aucun
        } else if loin <= rayon + f64::from(suivie.bord) {
            Coin::Bordure
        } else {
            Coin::Coupe
        }
    }

    /// True if the first configure of this window remains to be sent.
    pub fn awaits_configure(&self, surface: &WlSurface) -> bool {
        self.by_surface(surface).is_some()
            && !with_states(surface, |etats| {
                let donnees = etats.data_map.get::<XdgToplevelSurfaceData>()?;
                Some(donnees.lock().ok()?.initial_configure_sent)
            })
            .unwrap_or(true)
    }

    /// What the mouse touches at this point, layers included: those of the
    /// top (bar, assistant) first, then the windows, then those of the bottom
    /// — like in Hyprland. A layer that wants nothing under this point (its
    /// input region is empty there) lets through. The point and the places are
    /// those of the plane; the layers count from the corner of the view.
    pub fn pick_at(&self, point: Point<f64, Logical>) -> Option<Viser> {
        // The candidates of the input method are over everything (QUO-8).
        if let Some((surface, boite)) = self.candidates()
            && let Some((surface, loc)) =
                under_from_surface_tree(&surface, point, boite.loc, WindowSurfaceType::ALL)
        {
            return Some(Viser::Menu(surface, loc.to_f64()));
        }
        if let Some(barre) = self.bar_beneath(point) {
            return Some(barre);
        }
        if let Some((surface, loc)) = self.menu_beneath(point) {
            return Some(Viser::Menu(surface, loc));
        }
        if self.is_map_at(point - self.mouse_view()) {
            return Some(Viser::Carte);
        }
        if let Some(dessous) = self.beneath(point) {
            return Some(Viser::Fenetre(dessous));
        }
        self.layer_beneath(point, [WlrLayer::Bottom, WlrLayer::Background])
    }

    /// True where the plane itself shows: no window, no menu, no layer over
    /// them. What draws the background does not count.
    pub fn only_plane_at(&self, point: Point<f64, Logical>) -> bool {
        match self.pick_at(point) {
            None => true,
            Some(Viser::Couche(..)) => self.bar_beneath(point).is_none(),
            Some(_) => false,
        }
    }

    /// The layer over the windows at this point of the plane.
    pub fn bar_beneath(&self, point: Point<f64, Logical>) -> Option<Viser> {
        self.layer_beneath(point, [WlrLayer::Overlay, WlrLayer::Top])
    }

    fn layer_beneath(&self, point: Point<f64, Logical>, niveaux: [WlrLayer; 2]) -> Option<Viser> {
        let carte = layer_map_for_output(&self.sorties[self.mouse_output()].poignee);
        // A layer is fixed on the screen, however far the plane is.
        let sur_ecran = self.on_glass(point - self.mouse_view());
        niveaux.into_iter().find_map(|niveau| {
            let couche = carte.layer_under(niveau, sur_ecran)?;
            let place = carte.layer_geometry(couche)?;
            let relatif = sur_ecran - place.loc.to_f64();
            let sorte = WindowSurfaceType::POPUP
                | WindowSurfaceType::SUBSURFACE
                | WindowSurfaceType::TOPLEVEL;
            let (surface, loc) = couche.surface_under(relatif, sorte)?;
            let origine = point - sur_ecran;
            Some(Viser::Couche(surface, (loc + place.loc).to_f64() + origine))
        })
    }
}

/// What the mouse can touch under a point: a desktop layer, or a window.
pub enum Viser {
    /// A layer: its surface that receives the gesture, and its position on
    /// the plane.
    Couche(WlSurface, Point<f64, Logical>),
    /// A menu of an X11 program (QUO-21) or the candidates of the input
    /// method, and where it starts on the plane.
    Menu(WlSurface, Point<f64, Logical>),
    /// The map of the plane (DISP-11): no client is there.
    Carte,
    /// A window, with what it touches.
    Fenetre(Dessous),
}

/// Where a point falls in a round corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coin {
    /// Not in a corner, or inside its arc.
    Aucun,
    /// On the arc of the border.
    Bordure,
    /// Past it: nothing of the window is there.
    Coupe,
}

/// How far from a corner an edge pulls both ways, past the rounding and the
/// border: the ten pixels of Hyprland.
const COIN_DES_BORDS: f64 = 10.0;

/// The edges of a window a hand holds: one, or the two of a corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bords {
    pub gauche: bool,
    pub droite: bool,
    pub haut: bool,
    pub bas: bool,
}

impl Bords {
    /// The edges of this box a point takes, from this far outside, and this
    /// close to a corner. None: it is too far.
    fn at(
        boite: Rectangle<f64, Logical>,
        point: Point<f64, Logical>,
        portee: f64,
        coin: f64,
    ) -> Option<Self> {
        let (gauche, haut) = (boite.loc.x, boite.loc.y);
        let (droite, bas) = (gauche + boite.size.w, haut + boite.size.h);
        let dedans = point.x >= gauche - portee
            && point.x < droite + portee
            && point.y >= haut - portee
            && point.y < bas + portee;
        if !dedans {
            return None;
        }
        // On a window smaller than its corners, the closest side wins.
        let coin_x = coin.min(boite.size.w / 2.0);
        let coin_y = coin.min(boite.size.h / 2.0);
        let sur_le_cote = point.x < gauche || point.x >= droite;
        let sur_le_bout = point.y < haut || point.y >= bas;
        // In the arc of a round corner, a point stands inside of the box.
        let arc = !sur_le_cote && !sur_le_bout;
        let marge = |tenu: bool, coin: f64| if tenu || arc { coin } else { 0.0 };
        let (x, y) = (marge(sur_le_bout, coin_x), marge(sur_le_cote, coin_y));
        Some(Self {
            gauche: point.x < gauche + x,
            droite: point.x >= droite - x,
            haut: point.y < haut + y,
            bas: point.y >= bas - y,
        })
    }

    /// The cursor that says where these edges go.
    pub fn cursor(self) -> CursorIcon {
        match (self.gauche, self.droite, self.haut, self.bas) {
            (true, _, true, _) => CursorIcon::NwResize,
            (_, true, true, _) => CursorIcon::NeResize,
            (true, _, _, true) => CursorIcon::SwResize,
            (_, true, _, true) => CursorIcon::SeResize,
            (true, ..) => CursorIcon::WResize,
            (_, true, ..) => CursorIcon::EResize,
            (_, _, true, _) => CursorIcon::NResize,
            _ => CursorIcon::SResize,
        }
    }

    /// The corner that moves, and the part of the mouse that counts on each
    /// axis.
    pub fn pull(self) -> (kinesis_core::tuiles::Coin, (f64, f64)) {
        let part = |bouge: bool| if bouge { 1.0 } else { 0.0 };
        (
            kinesis_core::tuiles::Coin {
                gauche: self.gauche,
                haut: self.haut,
            },
            (
                part(self.gauche || self.droite),
                part(self.haut || self.bas),
            ),
        )
    }
}

/// What lies under a point.
pub struct Dessous {
    pub numero: Numero,
    pub surface: Option<(WlSurface, Point<f64, Logical>)>,
    /// The title band of the window (REN-2): the point is on the band, not
    /// on the client nor on one of its menus.
    pub bande: bool,
}

#[cfg(test)]
mod essais_des_bords {
    use super::*;

    fn at(x: f64, y: f64) -> Option<Bords> {
        let boite = Rectangle::new((100.0, 100.0).into(), (400.0, 300.0).into());
        Bords::at(boite, (x, y).into(), 17.0, 12.0)
    }

    #[test]
    fn an_edge_pulls_one_way_a_corner_both() {
        let curseur = |x, y| at(x, y).map(Bords::cursor);
        assert_eq!(curseur(95.0, 250.0), Some(CursorIcon::WResize));
        assert_eq!(curseur(505.0, 250.0), Some(CursorIcon::EResize));
        assert_eq!(curseur(300.0, 95.0), Some(CursorIcon::NResize));
        assert_eq!(curseur(300.0, 405.0), Some(CursorIcon::SResize));
        assert_eq!(curseur(95.0, 95.0), Some(CursorIcon::NwResize));
        assert_eq!(curseur(505.0, 395.0), Some(CursorIcon::SeResize));
        assert_eq!(curseur(105.0, 405.0), Some(CursorIcon::SwResize));
        assert_eq!(curseur(495.0, 95.0), Some(CursorIcon::NeResize));
        assert_eq!(curseur(80.0, 250.0), None);
        assert_eq!(at(505.0, 250.0).unwrap().pull().1, (1.0, 0.0));
        assert_eq!(at(505.0, 405.0).unwrap().pull().1, (1.0, 1.0));
    }
}
