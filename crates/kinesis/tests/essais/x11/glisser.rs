//! Drags between X11 and Wayland, both ways (QUO-6). The X11 side speaks
//! XDND by its book, like the toolkits: it knows nothing of Kinesis.

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, GrabMode, PropMode,
    SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::{atome_de, client_x11, display_of, disponible};
use crate::banc::{Banc, wait_for};
use crate::protocoles::glisser::Client;

#[derive(Default)]
struct Vecu {
    /// What was dropped on the window.
    recu: Option<String>,
    /// The taker said it has everything.
    donne: bool,
    /// The window under the drag takes it.
    accepte: bool,
    /// Something is held over the window.
    survole: bool,
    /// It does not say where the drag is, as long as this holds.
    muet: bool,
    fini: bool,
}

/// A window that gives a text to whoever it is dragged to, and takes what is
/// dropped on it.
struct GlisseX11 {
    vecu: Arc<Mutex<Vecu>>,
    fil: Option<JoinHandle<()>>,
}

impl GlisseX11 {
    fn open(display: u32, classe: &str, donne: &str) -> Self {
        let vecu: Arc<Mutex<Vecu>> = Arc::default();
        let mut client = X11::open(display, classe, donne, vecu.clone());
        let fil = std::thread::spawn(move || {
            while !client.vecu.lock().unwrap().fini {
                match client.connexion.poll_for_event() {
                    Ok(Some(evenement)) => client.handle(evenement),
                    Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                    Err(_) => break,
                }
                client.speak_again();
                let _ = client.connexion.flush();
            }
        });
        let fil = Some(fil);
        Self { vecu, fil }
    }

    fn received(&self) -> Option<String> {
        self.vecu.lock().unwrap().recu.clone()
    }

    /// Holds back the place of the drag, or gives it.
    fn keep_quiet(&self, muet: bool) {
        self.vecu.lock().unwrap().muet = muet;
    }

    fn is_given(&self) -> bool {
        self.vecu.lock().unwrap().donne
    }

    fn is_accepted(&self) -> bool {
        self.vecu.lock().unwrap().accepte
    }

    fn is_offered(&self) -> bool {
        self.vecu.lock().unwrap().survole
    }
}

impl Drop for GlisseX11 {
    fn drop(&mut self) {
        self.vecu.lock().unwrap().fini = true;
        let _ = self.fil.take().unwrap().join();
    }
}

struct X11 {
    connexion: RustConnection,
    racine: u32,
    fenetre: u32,
    donne: String,
    vecu: Arc<Mutex<Vecu>>,
    /// The button is down on the window, or drags away from it.
    tenu: bool,
    parti: bool,
    /// The window under the drag, and whether it takes it.
    cible: Option<u32>,
    accepte: bool,
    /// The place it holds back, and the time of a release that waits for the
    /// answer to it.
    retenue: Option<[u32; 5]>,
    leve: Option<u32>,
    /// The one that drags over us.
    donneur: u32,
}

impl X11 {
    fn open(display: u32, classe: &str, donne: &str, vecu: Arc<Mutex<Vecu>>) -> Self {
        let (connexion, ecran) = x11rb::connect(Some(&format!(":{display}"))).unwrap();
        let racine = connexion.setup().roots[ecran].root;
        let fond = connexion.setup().roots[ecran].white_pixel;
        let fenetre = connexion.generate_id().unwrap();
        let aspect = CreateWindowAux::new().background_pixel(fond).event_mask(
            EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::STRUCTURE_NOTIFY,
        );
        connexion
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                fenetre,
                racine,
                0,
                0,
                300,
                200,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &aspect,
            )
            .unwrap();
        let classe = format!("{classe}\0{classe}\0");
        connexion
            .change_property8(
                PropMode::REPLACE,
                fenetre,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                classe.as_bytes(),
            )
            .unwrap();
        let connait = atome_de(&connexion, "XdndAware");
        connexion
            .change_property32(PropMode::REPLACE, fenetre, connait, AtomEnum::ATOM, &[5])
            .unwrap();
        connexion.map_window(fenetre).unwrap();
        connexion.flush().unwrap();
        Self {
            connexion,
            racine,
            fenetre,
            donne: donne.to_owned(),
            vecu,
            tenu: false,
            parti: false,
            cible: None,
            accepte: false,
            retenue: None,
            leve: None,
            donneur: 0,
        }
    }

    fn atom(&self, nom: &str) -> u32 {
        atome_de(&self.connexion, nom)
    }

    fn tell(&self, fenetre: u32, message: &str, donnees: [u32; 5]) {
        let message = ClientMessageEvent::new(32, fenetre, self.atom(message), donnees);
        let vide = EventMask::NO_EVENT;
        self.connexion
            .send_event(false, fenetre, vide, message)
            .unwrap();
    }

    /// The window under the pointer that knows XDND, from the root down.
    fn beneath(&self) -> Option<u32> {
        let connait = self.atom("XdndAware");
        let mut fenetre = self.racine;
        loop {
            let dessous = self.connexion.query_pointer(fenetre).ok()?.reply().ok()?;
            fenetre = Some(dessous.child).filter(|enfant| *enfant != x11rb::NONE)?;
            let version = self
                .connexion
                .get_property(false, fenetre, connait, AtomEnum::ANY, 0, 1);
            if version.ok()?.reply().ok()?.value_len > 0 {
                return Some(fenetre);
            }
        }
    }

    fn handle(&mut self, evenement: Event) {
        match evenement {
            Event::ButtonPress(_) => self.tenu = true,
            Event::MotionNotify(bouge) if self.tenu => {
                if !self.parti {
                    self.parti = true;
                    self.take_selection(bouge.time);
                }
                self.follow(bouge.time, (bouge.root_x, bouge.root_y));
            }
            Event::ButtonRelease(leve) if self.tenu => {
                self.tenu = false;
                if !std::mem::take(&mut self.parti) {
                    return;
                }
                let _ = self.connexion.ungrab_pointer(leve.time);
                if self.retenue.is_some() {
                    self.leve = Some(leve.time);
                    return;
                }
                self.release(leve.time);
            }
            Event::SelectionRequest(requete) => self.give(&requete),
            Event::SelectionNotify(recu) => {
                let lu = self.connexion.get_property(
                    true,
                    self.fenetre,
                    recu.property,
                    AtomEnum::ANY,
                    0,
                    8192,
                );
                let texte = String::from_utf8(lu.unwrap().reply().unwrap().value).unwrap();
                self.vecu.lock().unwrap().recu = Some(texte);
                let copie = self.atom("XdndActionCopy");
                let donnees = [self.fenetre, 1, copie, 0, 0];
                self.tell(self.donneur, "XdndFinished", donnees);
            }
            Event::ClientMessage(message) => self.hear(&message),
            _ => {}
        }
    }

    /// The button is up, and the window under the drag has answered.
    fn release(&mut self, temps: u32) {
        if let Some(cible) = self.cible.take() {
            let suite = if self.accepte {
                "XdndDrop"
            } else {
                "XdndLeave"
            };
            self.tell(cible, suite, [self.fenetre, 0, temps, 0, 0]);
        }
    }

    /// Says the place it held back, once it may.
    fn speak_again(&mut self) {
        if !self.vecu.lock().unwrap().muet
            && let Some(cible) = self.cible
            && let Some(donnees) = self.retenue.take()
        {
            self.tell(cible, "XdndPosition", donnees);
        }
    }

    fn take_selection(&self, temps: u32) {
        let selection = self.atom("XdndSelection");
        self.connexion
            .set_selection_owner(self.fenetre, selection, temps)
            .unwrap();
        let masque = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let (libre, rien) = (GrabMode::ASYNC, x11rb::NONE);
        self.connexion
            .grab_pointer(false, self.fenetre, masque, libre, libre, rien, rien, temps)
            .unwrap();
    }

    /// Tells the window under the pointer what comes over it.
    fn follow(&mut self, temps: u32, (x, y): (i16, i16)) {
        let dessous = self.beneath().filter(|cible| *cible != self.fenetre);
        if dessous != self.cible {
            if let Some(cible) = self.cible {
                self.tell(cible, "XdndLeave", [self.fenetre, 0, 0, 0, 0]);
            }
            self.accepte = false;
            self.vecu.lock().unwrap().accepte = false;
            self.cible = dessous;
            if let Some(cible) = dessous {
                let texte = self.atom("UTF8_STRING");
                self.tell(cible, "XdndEnter", [self.fenetre, 5 << 24, texte, 0, 0]);
            }
        }
        if let Some(cible) = dessous {
            let place = (x as u32) << 16 | (y as u32 & 0xffff);
            let copie = self.atom("XdndActionCopy");
            let donnees = [self.fenetre, 0, place, temps, copie];
            if self.vecu.lock().unwrap().muet {
                self.retenue = Some(donnees);
            } else {
                self.tell(cible, "XdndPosition", donnees);
            }
        }
    }

    fn give(&self, requete: &SelectionRequestEvent) {
        self.connexion
            .change_property8(
                PropMode::REPLACE,
                requete.requestor,
                requete.property,
                requete.target,
                self.donne.as_bytes(),
            )
            .unwrap();
        client_x11::envoi(&self.connexion, requete, requete.property);
    }

    fn hear(&mut self, message: &ClientMessageEvent) {
        let donnees = message.data.as_data32();
        let est = |nom| message.type_ == self.atom(nom);
        if est("XdndStatus") {
            self.accepte = donnees[1] & 1 == 1;
            self.vecu.lock().unwrap().accepte = self.accepte;
            if let Some(temps) = self.leve.take() {
                self.release(temps);
            }
        } else if est("XdndFinished") {
            self.vecu.lock().unwrap().donne = donnees[1] & 1 == 1;
        } else if est("XdndEnter") {
            self.donneur = donnees[0];
            self.vecu.lock().unwrap().survole = true;
        } else if est("XdndLeave") {
            self.vecu.lock().unwrap().survole = false;
        } else if est("XdndPosition") {
            let copie = self.atom("XdndActionCopy");
            self.tell(donnees[0], "XdndStatus", [self.fenetre, 1, 0, 0, copie]);
        } else if est("XdndDrop") {
            let (selection, texte) = (self.atom("XdndSelection"), self.atom("UTF8_STRING"));
            let ici = self.atom("RECU");
            self.connexion
                .convert_selection(self.fenetre, selection, texte, ici, donnees[2])
                .unwrap();
        }
    }
}

const GAUCHE: u32 = 272;

/// An X11 window that fills the screen, and a Wayland one that floats on it.
fn scene(ecran: u32, donne: &str) -> Option<(Banc, GlisseX11, Client)> {
    if !disponible() {
        return None;
    }
    let banc = Banc::sized_with_x11("1280x800", "");
    if ecran == 2 {
        banc.press_keys(&[56, 3]);
        wait_for("l'écran 2", || {
            banc.state().numero == 2 && !banc.state().en_mouvement
        });
    }
    let x11 = GlisseX11::open(display_of(&banc), "X11", donne);
    wait_for("la fenêtre X11", || {
        banc.active().as_deref() == Some("X11")
    });
    let wayland = Client::open(&banc.dossier.join("wayland-1"), "essai");
    wait_for("la fenêtre Wayland", || {
        banc.active().as_deref() == Some("essai") && !banc.state().en_mouvement
    });
    Some((banc, x11, wayland))
}

/// The middle of a window, on the view.
fn middle(banc: &Banc, nom: &str) -> (f64, f64) {
    let [x, y, l, h] = banc.place(nom);
    let vue = banc.state().camera;
    (f64::from(x + l / 2) - vue.0, f64::from(y + h / 2) - vue.1)
}

#[test]
fn an_x11_window_drags_to_a_wayland_one() {
    from_x11(1, false);
}

/// The second screen is beyond the one Xwayland knows.
#[test]
fn an_x11_window_drags_on_the_second_screen() {
    from_x11(2, false);
}

/// Dropped before the X11 side said where the drag is, the text still comes
/// (QUO-22).
#[test]
fn an_x11_window_drops_before_it_says_where() {
    from_x11(1, true);
}

fn from_x11(ecran: u32, muet: bool) {
    let Some((banc, x11, mut wayland)) = scene(ecran, "de X11, é") else {
        return;
    };
    x11.keep_quiet(muet);
    banc.move_mouse(60.0, 60.0);
    std::thread::sleep(Duration::from_millis(100));
    banc.button(GAUCHE, true);
    let (x, y) = middle(&banc, "essai");
    let mut pas = 0.0;
    wait_for("l'offre à la fenêtre Wayland", || {
        // The mouse never stops quite still. Once over the other window, it
        // stays there, until the X11 side knows it is accepted.
        pas = if pas > 20.0 && !wayland.is_offered() {
            0.0
        } else {
            pas + 1.0
        };
        banc.move_mouse(
            if pas < 3.0 {
                80.0 + pas
            } else {
                x + pas % 20.0
            },
            y,
        );
        std::thread::sleep(Duration::from_millis(20));
        wayland.turn();
        pas > 10.0 && wayland.is_offered() && (muet || x11.is_accepted())
    });
    banc.button(GAUCHE, false);
    let parle = muet.then(|| {
        let vecu = x11.vecu.clone();
        // Long enough for the Wayland window to ask for its text first.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            vecu.lock().unwrap().muet = false;
        })
    });
    let mut recu = None;
    wait_for("le texte lâché", || {
        recu = recu.take().or_else(|| wayland.received());
        recu.is_some()
    });
    assert_eq!(recu.as_deref(), Some("de X11, é"));
    wait_for("la fin dite à X11", || x11.is_given());
    if let Some(parle) = parle {
        parle.join().unwrap();
    }
}

#[test]
fn a_wayland_window_drags_to_an_x11_one() {
    to_x11(1);
}

#[test]
fn a_wayland_window_drags_on_the_second_screen() {
    to_x11(2);
}

fn to_x11(ecran: u32) {
    let Some((banc, x11, mut wayland)) = scene(ecran, "") else {
        return;
    };
    let (x, y) = middle(&banc, "essai");
    banc.move_mouse(x - 5.0, y);
    banc.move_mouse(x, y);
    banc.button(GAUCHE, true);
    wayland.turn();
    wayland.turn();
    wayland.drag("de Wayland, é");
    banc.move_mouse(x + 20.0, y);
    // Over it, then away: nothing is dropped. The X11 window may still have
    // no image to be touched by, and a hand never stops quite still.
    let mut pas = 0.0;
    wait_for("l'offre à la fenêtre X11", || {
        pas = 1.0 - pas;
        banc.move_mouse(60.0 + pas, 60.0);
        x11.is_offered()
    });
    banc.move_mouse(x, y);
    wait_for("l'offre retirée", || !x11.is_offered());
    banc.move_mouse(60.0, 60.0);
    wait_for("l'offre revenue", || x11.is_offered());
    std::thread::sleep(Duration::from_millis(100));
    banc.move_mouse(62.0, 60.0);
    std::thread::sleep(Duration::from_millis(100));
    banc.button(GAUCHE, false);
    wait_for("le texte lâché", || {
        wayland.turn();
        x11.received().is_some()
    });
    assert_eq!(x11.received().as_deref(), Some("de Wayland, é"));
    wait_for("la fin dite à Wayland", || {
        wayland.turn();
        wayland.is_given()
    });
    assert!(!wayland.is_refused());
}
