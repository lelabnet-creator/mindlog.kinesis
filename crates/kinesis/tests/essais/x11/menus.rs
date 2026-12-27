//! The X11 windows nobody manages (QUO-21): menus, tooltips, launchers. The
//! program places them itself, against the screen it believes it is on.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, GrabMode, PropMode,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::{atome_de, display_of, disponible};
use crate::banc::{Banc, wait_for};

const GAUCHE: u32 = 272;
const ROUGE: [u8; 3] = [255, 0, 0];
const VERT: [u8; 3] = [0, 255, 0];
const BLEU: [u8; 3] = [0, 0, 255];

/// An X11 program: one connection, as many windows as it wants.
struct Programme {
    connexion: RustConnection,
    racine: u32,
}

impl Programme {
    fn open(banc: &Banc) -> Self {
        let display = format!(":{}", display_of(banc));
        let (connexion, ecran) = x11rb::connect(Some(&display)).unwrap();
        let racine = connexion.setup().roots[ecran].root;
        Self { connexion, racine }
    }

    /// A window of one color, not shown yet; `libre` is nobody's to manage.
    fn window(&self, libre: bool, teinte: [u8; 3], boite: [i16; 4]) -> u32 {
        let fenetre = self.connexion.generate_id().unwrap();
        let [r, v, b] = teinte.map(u32::from);
        let aspect = CreateWindowAux::new()
            .background_pixel(r << 16 | v << 8 | b)
            .override_redirect(u32::from(libre))
            .event_mask(
                EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::STRUCTURE_NOTIFY,
            );
        self.connexion
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                fenetre,
                self.racine,
                boite[0],
                boite[1],
                boite[2] as u16,
                boite[3] as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &aspect,
            )
            .unwrap();
        fenetre
    }

    fn main_window(&self) -> u32 {
        let fenetre = self.window(false, VERT, [0, 0, 300, 200]);
        self.connexion
            .change_property8(
                PropMode::REPLACE,
                fenetre,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"X11\0X11\0",
            )
            .unwrap();
        self.show(fenetre);
        fenetre
    }

    fn set_kind(&self, fenetre: u32, sorte: &str) {
        let (nom, valeur) = ("_NET_WM_WINDOW_TYPE", atome_de(&self.connexion, sorte));
        let nom = atome_de(&self.connexion, nom);
        self.connexion
            .change_property32(PropMode::REPLACE, fenetre, nom, AtomEnum::ATOM, &[valeur])
            .unwrap();
    }

    fn show(&self, fenetre: u32) {
        self.connexion.map_window(fenetre).unwrap();
        self.connexion.flush().unwrap();
    }

    fn hide(&self, fenetre: u32) {
        self.connexion.unmap_window(fenetre).unwrap();
        self.connexion.flush().unwrap();
    }

    fn move_to(&self, fenetre: u32, aspect: &ConfigureWindowAux) {
        self.connexion.configure_window(fenetre, aspect).unwrap();
        self.connexion.flush().unwrap();
    }

    /// Where X11 believes this window is.
    fn believed(&self, fenetre: u32) -> [i32; 4] {
        let taille = self.connexion.get_geometry(fenetre).unwrap();
        let taille = taille.reply().unwrap();
        let coin = self
            .connexion
            .translate_coordinates(fenetre, self.racine, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        let (l, h) = (i32::from(taille.width), i32::from(taille.height));
        [i32::from(coin.dst_x), i32::from(coin.dst_y), l, h]
    }

    /// What was pressed since the last call: the window, and where in it.
    fn presses(&self) -> Vec<(u32, (i16, i16))> {
        self.events()
            .into_iter()
            .filter_map(|evenement| match evenement {
                Event::ButtonPress(p) => Some((p.event, (p.event_x, p.event_y))),
                _ => None,
            })
            .collect()
    }

    fn events(&self) -> Vec<Event> {
        std::iter::from_fn(|| self.connexion.poll_for_event().unwrap()).collect()
    }
}

fn is_seen(banc: &Banc, point: (u32, u32), teinte: [u8; 3]) -> bool {
    let vu = banc.capture().pixel(point.0, point.1);
    (0..3).all(|i| vu[i].abs_diff(teinte[i]) < 8)
}

fn go_to_screen_2(banc: &Banc) {
    banc.press_keys(&[56, 3]);
    wait_for("l'écran 2", || {
        banc.state().numero == 2 && !banc.state().en_mouvement
    });
}

/// The bench on this screen, with an X11 window that fills it.
fn scene(ecran: u32) -> (Banc, Programme, u32) {
    let banc = Banc::sized_with_x11("1280x800", "");
    if ecran == 2 {
        go_to_screen_2(&banc);
    }
    let programme = Programme::open(&banc);
    let mere = programme.main_window();
    wait_for("la fenêtre X11", || {
        banc.active().as_deref() == Some("X11")
    });
    wait_for("son image", || is_seen(&banc, (640, 400), VERT));
    (banc, programme, mere)
}

fn click(banc: &Banc, x: f64, y: f64) {
    banc.move_mouse(x - 1.0, y);
    banc.move_mouse(x, y);
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
}

#[test]
fn an_x11_menu_opens_is_clicked_and_closes() {
    menu_on(1);
}

/// The second screen is beyond the one Xwayland knows.
#[test]
fn an_x11_menu_lives_on_the_second_screen() {
    menu_on(2);
}

fn menu_on(ecran: u32) {
    if !disponible() {
        return;
    }
    let (banc, programme, mere) = scene(ecran);
    let menu = programme.window(true, ROUGE, [300, 200, 200, 150]);
    programme.set_kind(menu, "_NET_WM_WINDOW_TYPE_POPUP_MENU");
    // Opened twice: the toolkits keep their menus from one time to the next.
    for _ in 0..2 {
        programme.show(menu);
        wait_for("le menu à sa place", || is_seen(&banc, (302, 202), ROUGE));
        assert!(is_seen(&banc, (498, 348), ROUGE));
        assert!(is_seen(&banc, (297, 197), VERT));
        assert!(is_seen(&banc, (503, 353), VERT));

        programme.presses();
        click(&banc, 350.0, 260.0);
        let mut presses = Vec::new();
        wait_for("le clic sur le menu", || {
            presses.extend(programme.presses());
            !presses.is_empty()
        });
        assert_eq!(presses, [(menu, (50, 60))]);
        // The menu is not a window of the plan: the one below stays active.
        assert_eq!(banc.active().as_deref(), Some("X11"));
        assert_eq!(banc.state().fenetres.len(), 1);

        programme.hide(menu);
        wait_for("le menu fermé", || is_seen(&banc, (302, 202), VERT));
        click(&banc, 350.0, 260.0);
        let mut presses = Vec::new();
        wait_for("le clic sur la fenêtre", || {
            presses.extend(programme.presses());
            !presses.is_empty()
        });
        assert_eq!(presses[0].0, mere);
    }
}

/// A submenu goes over its menu, a tooltip follows the mouse, and what is
/// destroyed without a word leaves nothing behind.
#[test]
fn x11_menus_stack_move_and_vanish() {
    if !disponible() {
        return;
    }
    let (banc, programme, _) = scene(2);
    let menu = programme.window(true, ROUGE, [300, 200, 200, 150]);
    let suite = programme.window(true, BLEU, [450, 250, 200, 150]);
    programme.show(menu);
    wait_for("le menu", || is_seen(&banc, (460, 260), ROUGE));
    programme.show(suite);
    wait_for("le sous-menu dessus", || is_seen(&banc, (460, 260), BLEU));
    programme.move_to(suite, &ConfigureWindowAux::new().x(700).y(500));
    wait_for("le sous-menu parti", || {
        is_seen(&banc, (702, 502), BLEU) && is_seen(&banc, (460, 260), ROUGE)
    });
    // Another place of the plan, and back: they stay with their window.
    banc.press_keys(&[56, 2]);
    wait_for("l'écran 1, sans menu", || {
        !banc.state().en_mouvement
            && !is_seen(&banc, (702, 502), BLEU)
            && !is_seen(&banc, (310, 210), ROUGE)
    });
    banc.press_keys(&[56, 3]);
    wait_for("l'écran 2, avec eux", || {
        is_seen(&banc, (702, 502), BLEU) && is_seen(&banc, (310, 210), ROUGE)
    });
    programme.connexion.destroy_window(suite).unwrap();
    programme.connexion.destroy_window(menu).unwrap();
    programme.connexion.flush().unwrap();
    wait_for("plus rien", || {
        is_seen(&banc, (702, 502), VERT) && is_seen(&banc, (310, 210), VERT)
    });
}

/// A launcher like `dmenu`, over a Wayland window: it takes the keys, and
/// gives them back.
#[test]
fn an_x11_launcher_reads_the_keyboard() {
    if !disponible() {
        return;
    }
    let banc = Banc::sized_with_x11("1280x800", "");
    let programme = Programme::open(&banc);
    let _wayland = banc.tile("essai");
    let lanceur = programme.window(true, ROUGE, [0, 0, 1280, 30]);
    programme.show(lanceur);
    wait_for("le lanceur", || is_seen(&banc, (640, 10), ROUGE));
    let libre = GrabMode::ASYNC;
    let pris = programme
        .connexion
        .grab_keyboard(true, programme.racine, x11rb::CURRENT_TIME, libre, libre)
        .unwrap()
        .reply()
        .unwrap();
    assert_eq!(u8::from(pris.status), 0);
    let mut touches = Vec::new();
    wait_for("une touche au lanceur", || {
        banc.key(30, true);
        banc.key(30, false);
        std::thread::sleep(Duration::from_millis(50));
        touches.extend(programme.events().into_iter().filter_map(|e| match e {
            Event::KeyPress(touche) => Some(touche.detail),
            _ => None,
        }));
        !touches.is_empty()
    });
    assert_eq!(touches[0], 38);
    programme.hide(lanceur);
    wait_for("le lanceur parti", || !is_seen(&banc, (640, 10), ROUGE));
    wait_for("le clavier rendu", || {
        banc.active().as_deref() == Some("essai")
    });
    std::thread::sleep(Duration::from_millis(100));
    programme.events();
    banc.key(30, true);
    banc.key(30, false);
    std::thread::sleep(Duration::from_millis(200));
    let restantes = programme.events();
    assert!(!restantes.iter().any(|e| matches!(e, Event::KeyPress(_))));
}

/// A tiled window that asks for another place keeps its own, on both sides:
/// or X11 would put its menus, and the mouse, elsewhere.
#[test]
fn a_tiled_x11_window_keeps_its_place() {
    if !disponible() {
        return;
    }
    let (banc, programme, mere) = scene(2);
    let avant = programme.believed(mere);
    programme.move_to(
        mere,
        &ConfigureWindowAux::new()
            .x(400)
            .y(300)
            .width(320)
            .height(240),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(programme.believed(mere), avant);

    // Floating, it goes where it asks.
    banc.press_keys(&[56, 47]);
    wait_for("elle flotte", || {
        banc.state().fenetres[0].etat == kinesis_ipc::EtatFenetre::Flottante
    });
    std::thread::sleep(Duration::from_millis(200));
    programme.move_to(
        mere,
        &ConfigureWindowAux::new()
            .x(400)
            .y(300)
            .width(320)
            .height(240),
    );
    wait_for("elle va où elle demande", || {
        let vue = banc.state().camera;
        let [x, y, l, h] = banc.place("X11");
        let ici = [x - vue.0 as i32, y - vue.1 as i32, l, h];
        ici == [400, 300, 320, 240] && programme.believed(mere) == ici
    });
}

/// A real Java program, with its own menus.
struct Java(Child);

impl Java {
    fn launch(banc: &Banc) -> Self {
        let source = banc.dossier.join("Essai.java");
        std::fs::write(&source, include_str!("Essai.java")).unwrap();
        let sortie = std::fs::File::create(banc.dossier.join("java")).unwrap();
        let programme = Command::new("java")
            .arg("-XX:-UsePerfData")
            .arg(format!("-Duser.home={}", banc.dossier.display()))
            .arg(format!("-Djava.io.tmpdir={}", banc.dossier.display()))
            .arg(source)
            .env("HOME", &banc.dossier)
            .env("DISPLAY", format!(":{}", display_of(banc)))
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(sortie)
            .spawn()
            .unwrap();
        Self(programme)
    }
}

impl Drop for Java {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The criterion of the ticket: the menu of a Java program opens under its
/// title, its line is chosen with the mouse, and it closes.
#[test]
fn a_java_program_opens_its_menus() {
    if !disponible() || !Path::new("/usr/bin/javac").exists() {
        eprintln!("menus de Java non essayés : le JDK ou Xwayland manque");
        return;
    }
    for ecran in [1, 2] {
        let banc = Banc::sized_with_x11("1280x800", "");
        if ecran == 2 {
            go_to_screen_2(&banc);
        }
        let _java = Java::launch(&banc);
        wait_for("la fenêtre de Java", || {
            banc.state().fenetres.iter().any(|f| f.titre == "pret")
        });
        wait_for("son contenu", || is_seen(&banc, (640, 600), VERT));
        let vue = banc.state().camera;
        let place = banc.state().fenetres[0].position;
        let coin = (f64::from(place.0) - vue.0, f64::from(place.1) - vue.1);
        let sous = |x: f64, y: f64| ((coin.0 + x) as u32, (coin.1 + y) as u32);
        // The bar of menus is 40 high, each line 60.
        click(&banc, coin.0 + 50.0, coin.1 + 20.0);
        wait_for("le menu de Java", || {
            is_seen(&banc, sous(150.0, 50.0), ROUGE)
        });
        // Right under the bar: Java believes in no frame, and cuts nothing.
        assert!(is_seen(&banc, sous(150.0, 43.0), ROUGE));
        assert!(!is_seen(&banc, sous(150.0, 37.0), ROUGE));
        click(&banc, coin.0 + 100.0, coin.1 + 130.0);
        wait_for("la seconde ligne choisie", || {
            std::fs::read_to_string(banc.dossier.join("java")).unwrap() == "seconde\n"
        });
        wait_for("le menu fermé", || is_seen(&banc, sous(150.0, 50.0), VERT));
    }
}
