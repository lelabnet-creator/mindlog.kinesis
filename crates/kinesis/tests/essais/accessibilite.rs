//! The accessibility (A11Y-1): the screen magnifier, the reduced motion, and
//! what the focus is told through.
//!
//! The verdicts, side by side:
//!
//! - the lens: at 200 %, every pixel of the screen is exactly the doubled
//!   pixel of the view — compared against the capture of the same scene at
//!   one, so the whole content is judged, not a few points; the point under
//!   the pointer stays under it, and the pointer keeps the center of the
//!   screen while it moves — the moves of the mouse address the view through
//!   the lens;
//! - the reduced motion: a window that opens stands at once at its place,
//!   fully drawn, and the camera poses itself on its screen without an
//!   in-between image. The control runs the same scenes with the opening at
//!   speed 100 — ten seconds, more than any load can spend — so the
//!   intermediate state is certain there, and the exactness of the reduced
//!   ones means something. The borders and the shadows are off in both: the
//!   tile is judged at its own width, to the pixel;
//! - the focus: a client of the `wlr-foreign-toplevel` protocol sees the
//!   `Activated` state follow the keyboard — the announcement the desktop
//!   and the assistive stacks read beside the AT-SPI path of the
//!   applications (told in the ticket: Orca itself speaks AT-SPI to the
//!   applications over the session bus, which the bench has none; its
//!   literal criterion is played at the workstation).

use std::os::unix::net::UnixStream;
use std::path::Path;

use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1, zwlr_foreign_toplevel_manager_v1,
};

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, Image, wait_for};

/// The evdev code of the keys the essais play.
const Z: u32 = 44;
const MAJ: u32 = 42;
const GAUCHE: u32 = 105;

/// Above this row of the screen, the essais of the lens read nothing: the
/// notice of the level is drawn there.
const BANDEAU: u32 = 64;

/// The plain configuration of the bench, the borders and the shadows off:
/// what the essais measure then belongs to the windows alone, to the pixel.
fn kinesis_lua() -> String {
    format!(
        "{}\nhl.config({{ general = {{ border_size = 0 }} }})\n\
         hl.config({{ decoration = {{ shadow = {{ enabled = false }} }} }})",
        include_str!("../../../../kinesis.lua")
    )
}

/// The level of the lens, read on the IPC state.
fn lentille(banc: &Banc) -> f64 {
    banc.state().zoom
}

/// What the screen shows at this point of the view: through a lens of this
/// factor, held about this anchor of the view of 1280×800 at scale one.
/// The square the lens shows is clamped to stay inside the frame — the same
/// computation the compositor does, written here apart.
fn vu_a_travers(facteur: f64, ancre: (f64, f64), ecran: (f64, f64)) -> (u32, u32) {
    let (largeur, hauteur) = (1280.0, 800.0);
    let largeur_source = ((largeur / facteur).round() as i32).max(1);
    let hauteur_source = ((hauteur / facteur).round() as i32).max(1);
    let x = ((ancre.0 - f64::from(largeur_source) / 2.0).round() as i32)
        .clamp(0, 1280 - largeur_source);
    let y =
        ((ancre.1 - f64::from(hauteur_source) / 2.0).round() as i32).clamp(0, 800 - hauteur_source);
    (
        (f64::from(x) + ecran.0 / facteur).round() as u32,
        (f64::from(y) + ecran.1 / facteur).round() as u32,
    )
}

/// True when these two captures differ somewhere along this row: the notice
/// of the level is drawn where the plain view had none.
fn la_ligne_change(avant: &Image, apres: &Image, y: u32) -> bool {
    (0..avant.largeur).any(|x| avant.pixel(x, y) != apres.pixel(x, y))
}

/// The two colors the plain window of the bench draws: its fill, and the
/// rim it carries itself, four pixels thick.
const REMPLISSAGE: [u8; 3] = [0x20, 0x60, 0xa0];
const LISERE: [u8; 3] = [0xff, 0xa0, 0x40];

/// The lens: grossed up about the pointer, at the pixel, and the pointer
/// stays the center while it moves.
#[test]
fn the_lens_magnifies_the_pixel_and_keeps_the_pointer_centered() {
    let banc = Banc::new();
    let _motif = Fenetre::open_patterned(
        &banc.dossier.join("wayland-1"),
        "essai",
        Taille::Suivie(400, 300),
    )
    .unwrap();
    wait_for("la fenêtre est affichée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "essai")
    });
    // The pointer at the center: the lens will hold it there. The window is
    // tiled beside, not under it.
    banc.move_mouse(640.0, 400.0);
    let a_un = banc.capture();

    // Two steps of the shortcut: 150 %, then 200 %.
    banc.alt(&[Z]);
    wait_for("la loupe à 150", || lentille(&banc) == 1.5);
    banc.alt(&[Z]);
    wait_for("la loupe à 200", || lentille(&banc) == 2.0);
    let a_deux = banc.capture();

    // The whole screen is the square of the view held about the pointer,
    // stretched twice: every even point of the screen carries exactly the
    // pixel of the view, and its three neighbours carry it again — one
    // source pixel, four pixels of the screen, none blended.
    for y in (BANDEAU..798).step_by(2) {
        for x in (0..1278).step_by(2) {
            let (vx, vy) = vu_a_travers(2.0, (640.0, 400.0), (f64::from(x), f64::from(y)));
            let source = a_un.pixel(vx, vy);
            for point in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                assert_eq!(
                    a_deux.pixel(point.0, point.1),
                    source,
                    "au point {}×{}, la vue {}×{} est attendue",
                    point.0,
                    point.1,
                    vx,
                    vy
                );
            }
        }
    }
    // The point under the pointer did not move: the lens is held about it.
    assert_eq!(
        a_deux.pixel(640, 400),
        a_un.pixel(640, 400),
        "le point sous le pointeur a bougé"
    );

    // The pointer moves, the lens follows: what it addresses through the
    // magnified image lands under it again, at the center of the screen.
    // Here it points into the window: (100, 100) of the screen is the point
    // (370, 250) of the view, inside the tiled one.
    let [x, y, largeur, hauteur] = banc.place("essai");
    assert!(
        (f64::from(x)..f64::from(x + largeur)).contains(&370.0)
            && (f64::from(y)..f64::from(y + hauteur)).contains(&250.0),
        "le point visé (370,250) n'est pas dans la fenêtre ({x},{y},{largeur},{hauteur})"
    );
    banc.move_mouse(100.0, 100.0);
    let a_trois = banc.capture();
    assert_eq!(
        vu_a_travers(2.0, (640.0, 400.0), (100.0, 100.0)),
        (370, 250),
        "le mouvement de la souris ne passe pas par la loupe"
    );
    assert_eq!(
        vu_a_travers(2.0, (370.0, 250.0), (640.0, 400.0)),
        (370, 250),
        "le pointeur n'est plus le centre après son mouvement"
    );
    assert_eq!(
        a_trois.pixel(640, 400),
        a_un.pixel(370, 250),
        "le contenu sous le pointeur n'est pas celui de la vue"
    );

    // Two steps back: 150 %, then closed — and the notice of the closing is
    // told at the top of the plain view.
    banc.press_keys(&[56, MAJ, Z]);
    wait_for("la loupe à 150", || lentille(&banc) == 1.5);
    banc.press_keys(&[56, MAJ, Z]);
    wait_for("la loupe fermée", || lentille(&banc) == 1.0);
    let a_fin = banc.capture();
    assert!(
        la_ligne_change(&a_un, &a_fin, 16),
        "l'avis de fermeture de la loupe n'est pas annoncé"
    );
    assert_eq!(
        a_fin.pixel(640, 400),
        a_un.pixel(640, 400),
        "la vue n'est pas revenue à ce qu'elle était"
    );
}

/// The steps of the lens are the ones the settings declare, and nothing
/// grows above the last one.
#[test]
fn the_lens_walks_the_declared_steps_and_stays_there() {
    let banc = Banc::new();
    assert_eq!(lentille(&banc), 1.0);
    for voulu in [1.5, 2.0, 3.0] {
        banc.alt(&[Z]);
        wait_for("l'étape suivante", || lentille(&banc) == voulu);
    }
    // Above the last step, nothing grows anymore.
    banc.alt(&[Z]);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(lentille(&banc), 3.0, "la loupe a dépassé sa dernière étape");
    for voulu in [2.0, 1.5, 1.0] {
        banc.press_keys(&[56, MAJ, Z]);
        wait_for("l'étape en moins", || lentille(&banc) == voulu);
    }
}

/// The magnifier opens by the words of Hyprland: `cursor.zoom_factor` says
/// the level its lens stands at.
#[test]
fn the_zoom_factor_of_hyprland_opens_the_lens() {
    let configuration = format!(
        "{}\nhl.config({{ cursor = {{ zoom_factor = 2 }} }})",
        kinesis_lua()
    );
    let banc = Banc::with_config("1280x800", &configuration);
    assert_eq!(
        lentille(&banc),
        2.0,
        "cursor.zoom_factor n'ouvre pas la loupe"
    );
}

/// The reduced motion (A11Y-1): a window that opens stands at once at its
/// place, fully drawn, and the camera poses itself on its screen without an
/// in-between image.
#[test]
fn the_reduced_motion_poses_windows_and_camera_at_once() {
    let reduites = format!(
        "{}\nkinesis.config({{ animations = {{ mouvement_reduit = true }} }})",
        kinesis_lua()
    );
    let banc = Banc::with_animations("1280x800", &reduites);
    let _tuile = banc.tile("essai");
    // No movement left: the window is placed, the camera rests.
    assert!(
        !banc.state().en_mouvement,
        "une fenêtre ouverte laisse le mouvement aller"
    );
    let image = banc.capture();
    let [x, y, largeur, hauteur] = banc.place("essai");
    // The tile, complete and opaque at its first image: its own rim at both
    // ends of the middle row, its pure fill inside — none blended with the
    // background, as an opening would leave it. The exact colors are asked:
    // the dots of the background would pass a threshold.
    let milieu = u32::try_from(y + hauteur / 2).unwrap();
    let fin = u32::try_from(x + largeur - 1).unwrap();
    assert_eq!(
        image.pixel(u32::try_from(x).unwrap(), milieu),
        LISERE,
        "le bord de la tuile n'est pas à sa place"
    );
    assert_eq!(image.pixel(fin, milieu), LISERE, "l'autre bord non plus");
    let centre = image.pixel(u32::try_from(x + largeur / 2).unwrap(), milieu);
    assert_eq!(
        centre, REMPLISSAGE,
        "la tuile ouvre fondue au lieu de posée : {centre:?}"
    );

    // The camera, now: another screen, and it is there this very image.
    banc.alt(&[3]);
    let etat = banc.state();
    assert!(!etat.en_mouvement, "la caméra glisse encore vers son écran");
    assert_eq!(etat.camera, (1400.0, 0.0), "la caméra n'est pas posée");
    assert_eq!(etat.ecran, (1, 0));
}

/// The control of the reduced motion: without it, the same opening is seen
/// in the middle of its ten seconds, and the camera glides.
#[test]
fn without_the_reduced_motion_the_opening_and_the_glide_go_on() {
    let lentes = format!(
        "{}\nhl.animation({{ leaf = \"windowsIn\", enabled = true, speed = 100 }})",
        kinesis_lua()
    );
    let banc = Banc::with_animations("1280x800", &lentes);
    let _tuile = banc.tile("essai");
    // In the middle of the opening: the tile is not at its own yet, and its
    // fill is not pure — a blend of the popin and the fade.
    let image = banc.capture();
    let [x, y, largeur, hauteur] = banc.place("essai");
    let milieu = u32::try_from(y + hauteur / 2).unwrap();
    // In the middle of the opening, the ends of the middle row are not the
    // window yet — the popin holds it small about the center — and the
    // center carries no pure fill: the fade blends it.
    let bord = image.pixel(u32::try_from(x).unwrap(), milieu);
    assert_ne!(
        bord, LISERE,
        "la tuile sans mouvement réduit est déjà posée entière ?"
    );
    let centre = image.pixel(u32::try_from(x + largeur / 2).unwrap(), milieu);
    assert_ne!(
        centre, REMPLISSAGE,
        "la tuile sans mouvement réduit ouvre sans fondu ?"
    );
    // The camera glides, and takes time about it.
    banc.alt(&[3]);
    assert!(
        banc.state().en_mouvement,
        "la caméra ne glisse plus vers son écran ?"
    );
    wait_for("la vue arrivée", || !banc.state().en_mouvement);
}

/// The focus is announced to the clients of the desktop: the
/// `wlr-foreign-toplevel` states follow the keyboard — the `Activated` of
/// the window that holds it, gone from the one that lost it. This is what
/// the shells read beside the AT-SPI path of Orca, which speaks to the
/// applications themselves.
#[test]
fn the_foreign_toplevel_states_follow_the_focus() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    let _b = banc.tile("b");
    assert_eq!(banc.active().as_deref(), Some("b"));
    let mut guetteur = Guetteur::open(&banc.dossier.join("wayland-1"));
    wait_for("les deux fenêtres vues", || {
        guetteur.roundtrip();
        guetteur.actives() == ["b"]
    });

    // Alt + gauche: the keyboard goes to a, and the state says so.
    banc.alt(&[GAUCHE]);
    wait_for("a active", || banc.active().as_deref() == Some("a"));
    wait_for("l'état activé de a dit", || {
        guetteur.roundtrip();
        guetteur.actives() == ["a"]
    });
    let b_tient = guetteur
        .etats_de("b")
        .unwrap_or_default()
        .contains(&zwlr_foreign_toplevel_handle_v1::State::Activated);
    assert!(!b_tient, "b garde l'état activé que le clavier a quitté");
}

/// A quiet client of the compositor, which only listens to the wlr foreign
/// toplevels: their titles, and their states, as they change.
struct Guetteur {
    file: EventQueue<Vue>,
    vue: Vue,
}

/// What the listener keeps: the manager alive, and the windows seen — their
/// handle, their title, their states.
struct Vue {
    _manager: zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
    fenetres: Vec<(
        zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        String,
        Vec<zwlr_foreign_toplevel_handle_v1::State>,
    )>,
}

impl Guetteur {
    fn open(socket: &Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) =
            wayland_client::globals::registry_queue_init::<Vue>(&connexion).unwrap();
        let poignee = file.handle();
        let manager: zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1 =
            objets.bind(&poignee, 1..=3, ()).unwrap();
        let mut guetteur = Self {
            file,
            vue: Vue {
                _manager: manager,
                fenetres: Vec::new(),
            },
        };
        guetteur.roundtrip();
        guetteur
    }

    /// Reads what came.
    fn roundtrip(&mut self) {
        self.file.roundtrip(&mut self.vue).unwrap();
    }

    /// The titles whose states carry `Activated`, in the order they came.
    fn actives(&self) -> Vec<String> {
        self.vue
            .fenetres
            .iter()
            .filter(|(_, _, etats)| {
                etats.contains(&zwlr_foreign_toplevel_handle_v1::State::Activated)
            })
            .map(|(_, titre, _)| titre.clone())
            .collect()
    }

    /// The states of this window.
    fn etats_de(&self, titre: &str) -> Option<&[zwlr_foreign_toplevel_handle_v1::State]> {
        self.vue
            .fenetres
            .iter()
            .find(|(_, nom, _)| nom == titre)
            .map(|(_, _, etats)| etats.as_slice())
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Vue {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, ()> for Vue {
    // Each `toplevel` event creates a handle: how its data is made.
    wayland_client::event_created_child!(
        Vue,
        zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        [
            zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (
                zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
                ()
            )
        ]
    );

    fn event(
        _: &mut Self,
        _: &zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        _: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, ()> for Vue {
    fn event(
        vue: &mut Self,
        poignee: &zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        evenement: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                match vue
                    .fenetres
                    .iter_mut()
                    .find(|(sienne, _, _)| sienne == poignee)
                {
                    Some((_, titre, _)) => *titre = title,
                    None => vue.fenetres.push((poignee.clone(), title, Vec::new())),
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state } => {
                // The states go in packets of four bytes, the words of the
                // protocol.
                let Some((_, _, etats)) = vue
                    .fenetres
                    .iter_mut()
                    .find(|(sienne, _, _)| sienne == poignee)
                else {
                    return;
                };
                etats.clear();
                for mot in state.as_chunks::<4>().0 {
                    let valeur = u32::from_ne_bytes(*mot);
                    if let Ok(etat) = zwlr_foreign_toplevel_handle_v1::State::try_from(valeur) {
                        etats.push(etat);
                    }
                }
            }
            _ => {}
        }
    }
}
