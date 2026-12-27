//! The text entry, seen by its clients: the text fields (`text-input`),
//! the input methods (`input-method`, like fcitx5), and the dead keys of
//! the keyboard.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_keyboard_grab_v2, zwp_input_method_manager_v2, zwp_input_method_v2,
    zwp_input_popup_surface_v2,
};

use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use crate::banc::{Banc, wait_for};

/// The keyboard of these tests: the international American layout, whose
/// apostrophe key is a dead acute. As evdev codes: the apostrophe at 40,
/// then « e » at 18.
const MORT_AIGU: u32 = 40;
const LETTRE_E: u32 = 18;

/// The configuration of the tests: the keyboard that composes, and no
/// shortcut that would steal a key.
const CONFIG: &str = r#"
hl.config({ input = { follow_mouse = 0, kb_layout = "us", kb_variant = "intl" } })
"#;

/// What Kinesis told this client, in order.
#[derive(Debug, PartialEq, Eq)]
enum Dit {
    /// The seat's keyboard entered a surface of this client.
    ClavierEntree,
    /// The seat's keyboard left.
    ClavierSorti,
    /// A raw key, as the client sees it on the seat: code, pressed.
    ToucheBrute(u32, bool),
    /// The text input entered the focused surface.
    ChampEntre,
    /// The text input left.
    ChampSorti,
    /// A preedit applied by a `done`.
    Preedit(String),
    /// A commit applied by a `done`.
    Commite(String),
    /// The input method was activated on a field.
    Active,
    /// The input method lost its field.
    Desactive,
    /// The input method was refused: the seat has its own already.
    Indisponible,
    /// The keyboard grab received its keymap.
    PriseRecue,
    /// A key seen by the keyboard grab: code, pressed.
    TouchePrise(u32, bool),
    /// The cursor of the text, seen from the candidate window.
    Curseur(i32, i32, i32, i32),
    /// The mouse entered the candidate window.
    SourisEntree,
    /// The candidate window may draw its next image.
    Image,
}

/// Presses and releases these keys, one after the other.
fn play(banc: &Banc, codes: &[u32]) {
    for code in codes {
        banc.key(*code, true);
        banc.key(*code, false);
    }
}

/// A client holding a text field, like a GTK or Chromium window would.
struct Champ {
    file: EventQueue<EtatChamp>,
    etat: EtatChamp,
}

/// Everything the field client keeps.
struct EtatChamp {
    poignee: QueueHandle<EtatChamp>,
    objets: GlobalList,
    compositeur: wl_compositor::WlCompositor,
    siege: wl_seat::WlSeat,
    shm: wl_shm::WlShm,
    /// The keyboard this client asked on the seat.
    clavier: Option<wl_keyboard::WlKeyboard>,
    /// The window of this client, drawn as a plain fill.
    fenetre: Option<(wl_surface::WlSurface, Option<xdg_surface::XdgSurface>)>,
    dessinee: bool,
    /// The text field, once asked on the seat.
    champ: Option<zwp_text_input_v3::ZwpTextInputV3>,
    /// The events of a batch, waiting for their `done`.
    lot: Vec<Dit>,
    dits: Vec<Dit>,
}

impl Champ {
    /// A client of the bench, with its window open and drawn.
    fn open(socket: &Path) -> Self {
        Self::connect(socket, |etat| {
            // A floating toplevel, which Kinesis activates on open.
            let poignee = &etat.poignee;
            let surface = etat.compositeur.create_surface(poignee, ());
            let base: xdg_wm_base::XdgWmBase = etat.objets.bind(poignee, 1..=6, ()).unwrap();
            let xdg = base.get_xdg_surface(&surface, poignee, ());
            let toplevel = xdg.get_toplevel(poignee, ());
            toplevel.set_app_id("champ".into());
            toplevel.set_title("champ".into());
            toplevel.set_min_size(400, 300);
            toplevel.set_max_size(400, 300);
            (surface, Some(xdg))
        })
    }

    /// The same field in a launcher: a layer at the top left of the view,
    /// that demands the keyboard.
    fn open_launcher(socket: &Path) -> Self {
        Self::connect(socket, |etat| {
            let poignee = &etat.poignee;
            let surface = etat.compositeur.create_surface(poignee, ());
            let coquille: zwlr_layer_shell_v1::ZwlrLayerShellV1 =
                etat.objets.bind(poignee, 1..=4, ()).unwrap();
            let niveau = zwlr_layer_shell_v1::Layer::Overlay;
            let nom = "lanceur".to_owned();
            let couche = coquille.get_layer_surface(&surface, None, niveau, nom, poignee, ());
            couche.set_size(400, 300);
            couche.set_anchor(
                zwlr_layer_surface_v1::Anchor::Top | zwlr_layer_surface_v1::Anchor::Left,
            );
            couche.set_keyboard_interactivity(
                zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
            );
            (surface, None)
        })
    }

    fn connect(
        socket: &Path,
        ouvre: impl FnOnce(&EtatChamp) -> (wl_surface::WlSurface, Option<xdg_surface::XdgSurface>),
    ) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) =
            wayland_client::globals::registry_queue_init::<EtatChamp>(&connexion).unwrap();
        let poignee = file.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ()).unwrap();
        let siege: wl_seat::WlSeat = objets.bind(&poignee, 1..=9, ()).unwrap();
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ()).unwrap();
        let mut etat = EtatChamp {
            poignee: poignee.clone(),
            objets,
            compositeur,
            siege,
            shm,
            clavier: None,
            fenetre: None,
            dessinee: false,
            champ: None,
            lot: Vec::new(),
            dits: Vec::new(),
        };
        let (surface, xdg) = ouvre(&etat);
        surface.commit();
        etat.fenetre = Some((surface, xdg));
        let mut champ = Self { file, etat };
        while !champ.etat.dessinee {
            champ.file.blocking_dispatch(&mut champ.etat).unwrap();
        }
        champ.roundtrip();
        champ
    }

    fn roundtrip(&mut self) {
        let Self { file, etat } = self;
        file.roundtrip(etat).unwrap();
    }

    fn said(&self, quoi: &dyn Fn(&Dit) -> bool) -> bool {
        self.etat.dits.iter().any(quoi)
    }

    /// Asks the text input on the seat, and waits for the keyboard.
    fn prepare(&mut self) {
        let manager: zwp_text_input_manager_v3::ZwpTextInputManagerV3 = self
            .etat
            .objets
            .bind(&self.etat.poignee, 1..=1, ())
            .unwrap();
        self.etat.champ = Some(manager.get_text_input(&self.etat.siege, &self.etat.poignee, ()));
        self.roundtrip();
        wait_for("le clavier au champ", || {
            self.roundtrip();
            self.said(&|dit| matches!(dit, Dit::ClavierEntree))
        });
    }

    /// Enables the field: the client declares that what is typed goes there.
    fn ouvre_le_champ(&mut self) {
        let champ = self.etat.champ.as_ref().unwrap();
        champ.enable();
        champ.commit();
        self.roundtrip();
    }

    /// The text cursor is here in the window.
    fn pose_le_curseur(&mut self, (x, y): (i32, i32)) {
        let champ = self.etat.champ.as_ref().unwrap();
        champ.set_cursor_rectangle(x, y, 2, 20);
        champ.commit();
        self.roundtrip();
    }

    /// True when this client received a commit with exactly this text.
    fn a_recu(&self, texte: &str) -> bool {
        self.said(&|dit| matches!(dit, Dit::Commite(t) if t == texte))
    }
}

impl Drop for Champ {
    fn drop(&mut self) {
        if let Some((surface, xdg)) = self.etat.fenetre.take() {
            if let Some(xdg) = xdg {
                xdg.destroy();
            }
            surface.destroy();
        }
    }
}

/// An input method, as fcitx5 connects: it declares itself on the seat,
/// takes the keyboard when it wants, and writes through the fields.
struct Methode {
    file: EventQueue<EtatMethode>,
    etat: EtatMethode,
}

/// Everything the input method keeps.
struct EtatMethode {
    poignee: QueueHandle<EtatMethode>,
    objets: GlobalList,
    siege: wl_seat::WlSeat,
    /// The input method, once declared.
    methode: Option<zwp_input_method_v2::ZwpInputMethodV2>,
    /// Its keyboard grab, once taken.
    prise: Option<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2>,
    /// The candidate window: its surface, and its role.
    candidats: Option<(
        wl_surface::WlSurface,
        zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
    )>,
    /// The serials of the `done` events, for the `commit` requests.
    serie: u32,
    dits: Vec<Dit>,
}

impl Methode {
    fn open(socket: &Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) =
            wayland_client::globals::registry_queue_init::<EtatMethode>(&connexion).unwrap();
        let poignee = file.handle();
        let siege: wl_seat::WlSeat = objets.bind(&poignee, 1..=9, ()).unwrap();
        let etat = EtatMethode {
            poignee: poignee.clone(),
            objets,
            siege,
            methode: None,
            prise: None,
            candidats: None,
            serie: 0,
            dits: Vec::new(),
        };
        let mut methode = Self { file, etat };
        methode.roundtrip();
        methode
    }

    fn roundtrip(&mut self) {
        let Self { file, etat } = self;
        file.roundtrip(etat).unwrap();
    }

    fn said(&self, quoi: &dyn Fn(&Dit) -> bool) -> bool {
        self.etat.dits.iter().any(quoi)
    }

    /// Declares this client as an input method of the seat.
    fn declare(&mut self) {
        let manager: zwp_input_method_manager_v2::ZwpInputMethodManagerV2 = self
            .etat
            .objets
            .bind(&self.etat.poignee, 1..=1, ())
            .unwrap();
        self.etat.methode =
            Some(manager.get_input_method(&self.etat.siege, &self.etat.poignee, ()));
        self.roundtrip();
    }

    /// Takes the keyboard: while the grab holds, the keys go to the method.
    fn prend_le_clavier(&mut self) {
        let methode = self.etat.methode.as_ref().unwrap();
        self.etat.prise = Some(methode.grab_keyboard(&self.etat.poignee, ()));
        self.roundtrip();
    }

    /// Shows the candidate window: red, of this size.
    fn montre(&mut self, taille: (i32, i32)) {
        let etat = &mut self.etat;
        let poignee = &etat.poignee;
        let shm: wl_shm::WlShm = etat.objets.bind(poignee, 1..=1, ()).unwrap();
        let (surface, _) = etat.candidats.get_or_insert_with(|| {
            let compositeur: wl_compositor::WlCompositor =
                etat.objets.bind(poignee, 4..=6, ()).unwrap();
            let surface = compositeur.create_surface(poignee, ());
            let methode = etat.methode.as_ref().unwrap();
            let role = methode.get_input_popup_surface(&surface, poignee, ());
            etat.siege.get_pointer(poignee, ());
            (surface, role)
        });
        let tampon = plain_buffer(&shm, poignee, taille, [0, 0, 255, 255]);
        surface.attach(Some(&tampon), 0, 0);
        surface.damage_buffer(0, 0, taille.0, taille.1);
        surface.frame(poignee, ());
        surface.commit();
        self.roundtrip();
    }

    /// Writes this text into the field of the focused surface, then applies
    /// it with a `commit` carrying the serial of the last `done`.
    fn ecrit(&mut self, texte: &str) {
        let methode = self.etat.methode.as_ref().unwrap();
        methode.commit_string(texte.into());
        methode.commit(self.etat.serie);
        self.roundtrip();
    }
}

/// A dead acute, then « e », into an enabled field: the client receives the
/// preedit of the dead key, then the « é » — and none of the raw keys.
#[test]
fn a_dead_key_composes_into_the_field() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut champ = Champ::open(&banc.dossier.join("wayland-1"));
    champ.prepare();
    champ.ouvre_le_champ();

    play(&banc, &[MORT_AIGU, LETTRE_E]);
    wait_for("la préédition du mort", || {
        champ.roundtrip();
        champ.said(&|dit| matches!(dit, Dit::Preedit(t) if t == "´"))
    });
    wait_for("le é écrit", || champ.a_recu("é"));
    // The eaten keys never reached the client: no raw key at all.
    assert!(
        !champ.said(&|dit| matches!(dit, Dit::ToucheBrute(..))),
        "le client a vu les touches que la saisie a mangées"
    );
}

/// The same sequence, on a surface whose field is not enabled: nothing new,
/// the keys flow raw as they always did.
#[test]
fn without_a_field_the_keys_still_flow() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut spectateur = Champ::open(&banc.dossier.join("wayland-1"));
    // The text input is bound, but no field is enabled in it.
    spectateur.prepare();

    play(&banc, &[MORT_AIGU, LETTRE_E]);
    for _ in 0..5 {
        spectateur.roundtrip();
    }
    // The client saw the keys themselves: the keyboard behaved as ever.
    assert!(
        spectateur.said(&|dit| matches!(dit, Dit::ToucheBrute(MORT_AIGU, true)))
            && spectateur.said(&|dit| matches!(dit, Dit::ToucheBrute(LETTRE_E, true))),
        "les touches brutes ne sont pas passées sans champ"
    );
    assert!(
        !spectateur.said(&|dit| matches!(dit, Dit::Commite(..))),
        "Kinesis a écrit sans champ activé"
    );
    assert!(
        !spectateur.said(&|dit| matches!(dit, Dit::Preedit(..))),
        "Kinesis a préédité sans champ activé"
    );
}

/// An input method writes through the field of the focused surface, and
/// Kinesis composes nothing itself while it is there.
#[test]
fn an_input_method_writes_through_the_field() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut champ = Champ::open(&banc.dossier.join("wayland-1"));
    champ.prepare();
    // The method declares itself while the surface holds the keyboard.
    let mut methode = Methode::open(&banc.dossier.join("wayland-1"));
    methode.declare();
    // Now the field opens: the method is activated on it.
    champ.ouvre_le_champ();
    wait_for("la méthode activée", || {
        methode.roundtrip();
        methode.said(&|dit| matches!(dit, Dit::Active))
    });
    // The method takes the keyboard: it receives its keymap.
    methode.prend_le_clavier();
    wait_for("la prise de clavier", || {
        methode.roundtrip();
        methode.said(&|dit| matches!(dit, Dit::PriseRecue))
    });

    // The keys go to the grab of the method, and Kinesis composes nothing.
    play(&banc, &[MORT_AIGU, LETTRE_E]);
    wait_for("les touches à la prise", || {
        methode.roundtrip();
        methode.said(&|dit| matches!(dit, Dit::TouchePrise(MORT_AIGU, true)))
            && methode.said(&|dit| matches!(dit, Dit::TouchePrise(LETTRE_E, true)))
    });
    for _ in 0..5 {
        champ.roundtrip();
    }
    assert!(
        !champ.said(&|dit| matches!(dit, Dit::ToucheBrute(..))),
        "les touches ont dépassé la prise de la méthode"
    );
    assert!(
        !champ.a_recu("é"),
        "Kinesis a composé pendant que la méthode était maîtresse"
    );

    // The method writes: the field receives exactly what it wrote.
    methode.ecrit("日本");
    wait_for("l'écriture de la méthode", || {
        champ.roundtrip();
        champ.a_recu("日本")
    });

    // The field blurs: the method is told.
    let flou = banc.window("flou", (400, 300));
    wait_for("la méthode désactivée", || {
        methode.roundtrip();
        methode.said(&|dit| matches!(dit, Dit::Desactive))
    });
    wait_for("le champ quitté", || {
        champ.roundtrip();
        champ.said(&|dit| matches!(dit, Dit::ChampSorti))
    });
    drop(flou);
}

/// The candidates of the input method stand under the text cursor, or above
/// it when there is no room below; the mouse reaches them without taking the
/// keyboard from the field; and they leave with it.
#[test]
fn the_candidates_stand_under_the_text_cursor() {
    const ROUGE: [u8; 3] = [255, 0, 0];
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut champ = Champ::open(&banc.dossier.join("wayland-1"));
    champ.prepare();
    let mut methode = Methode::open(&banc.dossier.join("wayland-1"));
    methode.declare();
    champ.ouvre_le_champ();
    champ.pose_le_curseur((100, 50));
    methode.montre((120, 60));
    let [x, y, ..] = banc.place("champ");
    // The four corners of the red, just inside; and just outside.
    let stands = |(gauche, haut): (i32, i32), (largeur, hauteur): (i32, i32)| {
        let image = banc.capture();
        let rouge = |x: i32, y: i32| image.pixel(x as u32, y as u32) == ROUGE;
        let (droite, bas) = (gauche + largeur, haut + hauteur);
        rouge(gauche, haut)
            && rouge(droite - 1, bas - 1)
            && !rouge(gauche - 1, haut)
            && !rouge(gauche, haut - 1)
            && !rouge(droite, bas - 1)
            && !rouge(droite - 1, bas)
    };
    wait_for("les candidats sous le curseur", || {
        stands((x + 100, y + 70), (120, 60))
    });
    wait_for("le curseur et l'image dits à la méthode", || {
        methode.roundtrip();
        methode.etat.dits.contains(&Dit::Curseur(0, -20, 2, 20))
            && methode.etat.dits.contains(&Dit::Image)
    });

    // The mouse picks a candidate: the keyboard stays with the field.
    banc.move_mouse(f64::from(x + 150), f64::from(y + 100));
    banc.button(272, true);
    banc.button(272, false);
    wait_for("la souris sur les candidats", || {
        methode.roundtrip();
        methode.etat.dits.contains(&Dit::SourisEntree)
    });
    champ.roundtrip();
    assert!(!champ.etat.dits.contains(&Dit::ClavierSorti));

    // The cursor goes down, and the window grows: above, there is room.
    champ.pose_le_curseur((100, 250));
    methode.montre((120, 400));
    wait_for("les candidats au-dessus", || {
        stands((x + 100, y + 250 - 400), (120, 400))
    });
    wait_for("le curseur vu du dessous", || {
        methode.roundtrip();
        methode.etat.dits.contains(&Dit::Curseur(0, 400, 2, 20))
    });

    // Another window takes the keyboard: nothing is left of them.
    let autre = banc.tile("autre");
    let point = ((x + 150) as u32, (y + 100) as u32);
    wait_for("les candidats partis", || {
        banc.capture().pixel(point.0, point.1) != ROUGE
    });
    // And they come back with it.
    drop(autre);
    wait_for("les candidats revenus", || {
        champ.roundtrip();
        methode.roundtrip();
        champ.ouvre_le_champ();
        banc.capture().pixel(point.0, point.1) == ROUGE
    });
}

/// The field of a launcher, on another screen of the plan: the candidates
/// follow the view, as the launcher does.
#[test]
fn the_candidates_of_a_launcher_stay_on_the_view() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let demande = kinesis_ipc::Demande::Ecran {
        colonne: 1,
        ligne: 0,
    };
    assert_eq!(banc.request(&demande), kinesis_ipc::Reponse::Fait);
    wait_for("l'écran voisin", || {
        let etat = banc.state();
        etat.ecran == (1, 0) && !etat.en_mouvement
    });
    let mut champ = Champ::open_launcher(&banc.dossier.join("wayland-1"));
    champ.prepare();
    let mut methode = Methode::open(&banc.dossier.join("wayland-1"));
    methode.declare();
    champ.ouvre_le_champ();
    champ.pose_le_curseur((100, 50));
    methode.montre((120, 60));
    wait_for("les candidats sur le lanceur", || {
        let image = banc.capture();
        image.pixel(100, 70) == [255, 0, 0]
            && image.pixel(219, 129) == [255, 0, 0]
            && image.pixel(99, 70) != [255, 0, 0]
            && image.pixel(100, 69) != [255, 0, 0]
    });
    banc.move_mouse(150.0, 100.0);
    wait_for("la souris sur les candidats", || {
        methode.roundtrip();
        methode.etat.dits.contains(&Dit::SourisEntree)
    });
}

/// A second input method on the seat is refused cleanly, and the first one
/// keeps writing.
#[test]
fn a_second_input_method_is_refused() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut champ = Champ::open(&banc.dossier.join("wayland-1"));
    champ.prepare();
    let mut premiere = Methode::open(&banc.dossier.join("wayland-1"));
    premiere.declare();
    // A racing method: the seat already has one.
    let mut seconde = Methode::open(&banc.dossier.join("wayland-1"));
    seconde.declare();
    wait_for("la seconde refusée", || {
        seconde.roundtrip();
        seconde.said(&|dit| matches!(dit, Dit::Indisponible))
    });
    // The first one still holds the seat: its field activates, it writes.
    champ.ouvre_le_champ();
    wait_for("la première activée", || {
        premiere.roundtrip();
        premiere.said(&|dit| matches!(dit, Dit::Active))
    });
    premiere.ecrit("日本");
    wait_for("l'écriture de la première", || {
        champ.roundtrip();
        champ.a_recu("日本")
    });
}

/// fcitx5, when it is installed and able to live in the bench, connects as
/// the input method of the seat, and an enabled field gives it the keys.
#[test]
fn fcitx5_connects_to_the_field() {
    let Some(fcitx5) = binary_path("fcitx5") else {
        eprintln!("écart : fcitx5 absent de la machine, la connexion réelle n'est pas jugée");
        return;
    };
    let Some(bus) = BusDeSession::new() else {
        eprintln!(
            "écart : pas de bus de session à donner à fcitx5, il ne peut pas s'asseoir au banc"
        );
        return;
    };
    let banc = Banc::with_config("1280x800", CONFIG);
    let mut champ = Champ::open(&banc.dossier.join("wayland-1"));
    champ.prepare();

    // fcitx5 as a client of the bench, with its own bus and its own home.
    let maison = banc.dossier.join("fcitx");
    std::fs::create_dir(&maison).unwrap();
    let Ok(processus) = Command::new(&fcitx5)
        .env("WAYLAND_DISPLAY", banc.dossier.join("wayland-1"))
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.adresse)
        .env("XDG_CONFIG_HOME", &maison)
        .env("HOME", &maison)
        // The libraries of the driving session must not leak into it: they
        // break the tools it calls.
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        eprintln!("écart : fcitx5 n'a pas pu être lancé au banc");
        return;
    };
    let mut fcitx5 = processus;
    std::thread::sleep(Duration::from_secs(2));
    if fcitx5.try_wait().unwrap().is_some() {
        eprintln!(
            "écart : fcitx5 ne tient pas au banc — binaire absent (un substitut le rend) ou environnement incomplet ; GTK, Qt et Electron avec saisie complète restent à juger au poste"
        );
        return;
    }

    // A racing method of ours is refused: fcitx5 holds the seat.
    let mut methode = Methode::open(&banc.dossier.join("wayland-1"));
    methode.declare();
    let limite = Instant::now() + Duration::from_secs(5);
    while !methode.said(&|dit| matches!(dit, Dit::Indisponible)) {
        assert!(
            Instant::now() < limite,
            "fcitx5 ne s'est pas déclaré input-method"
        );
        methode.roundtrip();
        std::thread::sleep(Duration::from_millis(20));
    }

    // On an enabled field, fcitx5 takes the keys: nothing flows raw anymore.
    champ.ouvre_le_champ();
    std::thread::sleep(Duration::from_millis(300));
    play(&banc, &[LETTRE_E]);
    for _ in 0..5 {
        champ.roundtrip();
    }
    assert!(
        !champ.said(&|dit| matches!(dit, Dit::ToucheBrute(LETTRE_E, true))),
        "fcitx5 n'a pas pris les touches du champ activé"
    );
    let _ = fcitx5.kill();
    eprintln!(
        "écart : fcitx5 branché au banc jusqu'à la prise des touches ; GTK, Qt et Electron avec saisie complète restent à juger au poste"
    );
}

/// The binary of this name, if the machine has it.
fn binary_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    path.to_string_lossy()
        .split(':')
        .map(|folder| Path::new(folder).join(name))
        .find(|path| path.is_file())
}

/// A session bus of our own, for the method alone. `None` without dbus.
struct BusDeSession {
    processus: Child,
    adresse: String,
}

impl BusDeSession {
    fn new() -> Option<Self> {
        let bus = binary_path("dbus-daemon")?;
        let mut processus = Command::new(bus)
            .args([
                "--session",
                "--nofork",
                "--print-address=1",
                "--print-pid=1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let sortie = processus.stdout.take()?;
        let mut lecteur = std::io::BufReader::new(sortie);
        let mut adresse = String::new();
        std::io::BufRead::read_line(&mut lecteur, &mut adresse).ok()?;
        let adresse = adresse.trim().to_owned();
        if adresse.is_empty() {
            let _ = processus.kill();
            let _ = processus.wait();
            return None;
        }
        Some(Self { processus, adresse })
    }
}

impl Drop for BusDeSession {
    fn drop(&mut self) {
        let _ = self.processus.kill();
        let _ = self.processus.wait();
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for EtatChamp {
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

impl Dispatch<wl_seat::WlSeat, ()> for EtatChamp {
    fn event(
        etat: &mut Self,
        siege: &wl_seat::WlSeat,
        evenement: wl_seat::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capacites),
        } = evenement
            && capacites.contains(wl_seat::Capability::Keyboard)
        {
            etat.clavier = Some(siege.get_keyboard(poignee, ()));
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for EtatChamp {
    fn event(
        etat: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        evenement: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_keyboard::Event::Enter { .. } => etat.dits.push(Dit::ClavierEntree),
            wl_keyboard::Event::Leave { .. } => etat.dits.push(Dit::ClavierSorti),
            wl_keyboard::Event::Key { key, state, .. } => {
                let WEnum::Value(state) = state else {
                    return;
                };
                etat.dits.push(Dit::ToucheBrute(
                    key,
                    state == wl_keyboard::KeyState::Pressed,
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for EtatChamp {
    fn event(
        _: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        _: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for EtatChamp {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
        }
    }
}

delegate_noop!(EtatChamp: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for EtatChamp {
    fn event(
        etat: &mut Self,
        couche: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        evenement: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = evenement {
            couche.ack_configure(serial);
            etat.dessine(poignee);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for EtatChamp {
    fn event(
        etat: &mut Self,
        surface: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            surface.ack_configure(serial);
            etat.dessine(poignee);
        }
    }
}

impl EtatChamp {
    /// Draws the window: a plain fill of tint, through shared memory.
    fn dessine(&mut self, poignee: &QueueHandle<Self>) {
        let tampon = plain_buffer(&self.shm, poignee, (400, 300), [40, 80, 160, 255]);
        if let Some((surface, _)) = &self.fenetre {
            surface.attach(Some(&tampon), 0, 0);
            surface.damage_buffer(0, 0, 400, 300);
            surface.commit();
        }
        self.dessinee = true;
    }
}

/// A buffer of one color, through shared memory.
fn plain_buffer<E>(
    shm: &wl_shm::WlShm,
    poignee: &QueueHandle<E>,
    (largeur, hauteur): (i32, i32),
    teinte: [u8; 4],
) -> wl_buffer::WlBuffer
where
    E: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
{
    let pixels = teinte.repeat((largeur * hauteur) as usize);
    let mut fichier = anonymous_file();
    fichier.write_all(&pixels).unwrap();
    let reserve = shm.create_pool(fichier.as_fd(), largeur * hauteur * 4, poignee, ());
    let format = wl_shm::Format::Argb8888;
    let tampon = reserve.create_buffer(0, largeur, hauteur, largeur * 4, format, poignee, ());
    reserve.destroy();
    tampon
}

/// An unnamed file, to share with the compositor.
fn anonymous_file() -> File {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let chemin = std::env::temp_dir().join(format!("kinesis-saisie-{}-{rang}", std::process::id()));
    let fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)
        .unwrap();
    // The descriptor stays, the name goes: the pixels are for the seat alone.
    std::fs::remove_file(&chemin).unwrap();
    fichier
}

impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for EtatChamp {
    fn event(
        _: &mut Self,
        _: &zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for EtatChamp {
    fn event(
        etat: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        evenement: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_text_input_v3::Event::Enter { .. } => etat.dits.push(Dit::ChampEntre),
            zwp_text_input_v3::Event::Leave { .. } => etat.dits.push(Dit::ChampSorti),
            zwp_text_input_v3::Event::PreeditString {
                text: Some(text), ..
            } => {
                // An empty preedit is the clearing of the one on display.
                if !text.is_empty() {
                    etat.lot.push(Dit::Preedit(text));
                }
            }
            zwp_text_input_v3::Event::CommitString { text: Some(text) } => {
                etat.lot.push(Dit::Commite(text))
            }
            zwp_text_input_v3::Event::Done { .. } => {
                etat.dits.append(&mut etat.lot);
            }
            _ => {}
        }
    }
}

delegate_noop!(EtatChamp: ignore wl_compositor::WlCompositor);
delegate_noop!(EtatChamp: ignore wl_shm::WlShm);
delegate_noop!(EtatChamp: ignore wl_shm_pool::WlShmPool);
delegate_noop!(EtatChamp: ignore wl_buffer::WlBuffer);
delegate_noop!(EtatChamp: ignore wl_surface::WlSurface);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for EtatMethode {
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

impl Dispatch<zwp_input_method_manager_v2::ZwpInputMethodManagerV2, ()> for EtatMethode {
    fn event(
        _: &mut Self,
        _: &zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
        _: zwp_input_method_manager_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_input_method_v2::ZwpInputMethodV2, ()> for EtatMethode {
    wayland_client::event_created_child!(
        EtatMethode,
        zwp_input_method_v2::ZwpInputMethodV2,
        [
            zwp_input_method_v2::REQ_GRAB_KEYBOARD_OPCODE => (
                zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
                ()
            ),
            zwp_input_method_v2::REQ_GET_INPUT_POPUP_SURFACE_OPCODE => (
                zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &zwp_input_method_v2::ZwpInputMethodV2,
        evenement: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_input_method_v2::Event::Activate => etat.dits.push(Dit::Active),
            zwp_input_method_v2::Event::Deactivate => etat.dits.push(Dit::Desactive),
            zwp_input_method_v2::Event::Unavailable => etat.dits.push(Dit::Indisponible),
            zwp_input_method_v2::Event::Done => etat.serie += 1,
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2, ()> for EtatMethode {
    fn event(
        etat: &mut Self,
        _: &zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
        evenement: zwp_input_method_keyboard_grab_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_input_method_keyboard_grab_v2::Event::Keymap { .. } => {
                etat.dits.push(Dit::PriseRecue)
            }
            zwp_input_method_keyboard_grab_v2::Event::Key { key, state, .. } => {
                let WEnum::Value(state) = state else {
                    return;
                };
                etat.dits.push(Dit::TouchePrise(
                    key,
                    state == wl_keyboard::KeyState::Pressed,
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2, ()> for EtatMethode {
    fn event(
        etat: &mut Self,
        _: &zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
        evenement: zwp_input_popup_surface_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_input_popup_surface_v2::Event::TextInputRectangle {
            x,
            y,
            width,
            height,
        } = evenement
        {
            etat.dits.push(Dit::Curseur(x, y, width, height));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for EtatMethode {
    fn event(
        etat: &mut Self,
        _: &wl_pointer::WlPointer,
        evenement: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(evenement, wl_pointer::Event::Enter { .. }) {
            etat.dits.push(Dit::SourisEntree);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for EtatMethode {
    fn event(
        etat: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        etat.dits.push(Dit::Image);
    }
}

delegate_noop!(EtatMethode: ignore wl_seat::WlSeat);
delegate_noop!(EtatMethode: ignore wl_compositor::WlCompositor);
delegate_noop!(EtatMethode: ignore wl_shm::WlShm);
delegate_noop!(EtatMethode: ignore wl_shm_pool::WlShmPool);
delegate_noop!(EtatMethode: ignore wl_buffer::WlBuffer);
delegate_noop!(EtatMethode: ignore wl_surface::WlSurface);
