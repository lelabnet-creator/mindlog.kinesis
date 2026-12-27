//! The windows that ask for the keyboard, and what calls the eye to a window
//! (VIV-2).

use std::io::Read;

use kinesis_banc::{Fenetre, Oracle, Taille};

use super::*;
use crate::banc::Image;

const CALME: &str = r##"
hl.config({
  input = { follow_mouse = 0 },
  general = { gaps_in = 30, gaps_out = 60, border_size = 0 },
  decoration = { shadow = { enabled = false } },
})
kinesis.config({ background = {
  top = "#000000", bottom = "#000000", far_dots = "#000000",
  near_dots = "#000000", outline_strength = 0,
} })
"##;

/// One request on the socket of `hyprctl`.
pub(super) fn ask(banc: &Banc, demande: &str) -> String {
    let instances = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
    let mut prises = instances.map(|un| un.unwrap().path().join(".socket.sock"));
    let prise = prises
        .find(|prise| prise.exists() && prise.to_string_lossy().contains("kinesis"))
        .unwrap();
    let mut flux = UnixStream::connect(prise).unwrap();
    flux.write_all(demande.as_bytes()).unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}

/// The title of the active window, in an answer to `activewindow`.
fn title(reponse: &str) -> String {
    let ligne = reponse
        .lines()
        .find_map(|l| l.trim().strip_prefix("title: "));
    ligne.unwrap_or(reponse).to_owned()
}

/// `a` has the keyboard, `c` asks for it: who has it, then after
/// `urgent_or_last`, then after it once more. `agi`: the user had just acted
/// in the client that asked for the token.
fn ask_then_go(socket: &Path, agi: bool, demander: &dyn Fn(&str) -> String) -> [String; 3] {
    let ouvrir = |nom| {
        let fenetre = Fenetre::open(socket, nom, Taille::Suivie(400, 300)).unwrap();
        wait_for("la fenêtre a le clavier", || {
            title(&demander("activewindow")) == nom
        });
        fenetre
    };
    let _a = ouvrir("a");
    let c = ouvrir("c");
    let _b = ouvrir("b");
    demander("dispatch hl.dsp.focus({ window = \"title:a\" })");
    assert_eq!(title(&demander("activewindow")), "a");
    let mut sujet = Sujet::open(socket);
    if agi {
        sujet.take_keyboard();
    }
    let jeton = sujet.activation_token();
    // Its layer goes with the client.
    drop(sujet);
    wait_for("la couche est partie", || {
        !demander("layers").contains("namespace: essai")
    });
    std::thread::sleep(Duration::from_millis(200));
    c.activate(&jeton);
    std::thread::sleep(Duration::from_millis(400));
    let demandee = title(&demander("activewindow"));
    let aller = || {
        demander("dispatch hl.dsp.focus({ urgent_or_last = true })");
        title(&demander("activewindow"))
    };
    [demandee, aller(), aller()]
}

impl Sujet {
    /// Opens a layer that holds the keyboard, and waits for it.
    fn take_keyboard(&mut self) {
        let Self { file, etat } = self;
        etat.clavier_client = Some(etat.siege.get_keyboard(&etat.poignee, ()));
        file.roundtrip(etat).unwrap();
        let exclusif = zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive;
        self.add_layer(20, [0; 3], Some(exclusif));
        wait_for("la couche a le clavier", || {
            self.roundtrip();
            self.etat.serie_clavier.is_some()
        });
    }
}

/// By the settings, by a rule, or neither: the keyboard goes where Hyprland
/// sends it.
#[test]
fn asking_for_the_keyboard_ends_as_in_hyprland() {
    let base = "hl.config({ input = { follow_mouse = 0 }, animations = { enabled = false } })\n";
    let accorde = "hl.config({ misc = { focus_on_activate = true } })";
    let cas = [
        ("", true, "a"),
        (accorde, true, "c"),
        // Nobody did anything in the client that asked for the token.
        (accorde, false, "a"),
        (
            "hl.window_rule({ match = { title = \"c\" }, focus_on_activate = true })",
            true,
            "c",
        ),
        (
            "hl.config({ misc = { focus_on_activate = true } })
             hl.window_rule({ match = { title = \"c\" }, suppress_event = \"activatefocus\" })",
            true,
            "a",
        ),
    ];
    for (reglage, agi, attendue) in cas {
        let configuration = format!("{base}{reglage}");
        let hote = Banc::new();
        let oracle = Oracle::launch(
            &hote.dossier.join("wayland-1"),
            &hote.dossier.join("oracle"),
            &configuration,
        )
        .unwrap();
        let lui = ask_then_go(&oracle.socket(), agi, &|quoi| oracle.request(quoi).unwrap());
        let banc = Banc::with_config("1280x800", &configuration);
        let nous = ask_then_go(&banc.dossier.join("wayland-1"), agi, &|quoi| {
            ask(&banc, quoi)
        });
        assert_eq!(nous, lui, "{reglage}");
        assert_eq!(nous[0], attendue, "{reglage}");
    }
}

/// The window that asked is told urgent, until it has the keyboard.
#[test]
fn an_urgent_window_says_so() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let _a = banc.window("a", (400, 300));
    let c = banc.window("c", (400, 300));
    ask(&banc, "dispatch hl.dsp.focus({ window = \"title:a\" })");
    let instances = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
    let prise = instances
        .map(|un| un.unwrap().path().join(".socket2.sock"))
        .find(|prise| prise.exists())
        .unwrap();
    let mut evenements = UnixStream::connect(prise).unwrap();
    evenements.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let urgente = "eval local w = hl.get_urgent_window(); \
                   error(tostring(w and w.title) .. \" \" .. tostring(hl.get_active_workspace().has_urgent))";
    assert!(ask(&banc, urgente).contains("nil false"));
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    c.activate(&sujet.activation_token());
    wait_for("c est urgente", || ask(&banc, urgente).contains("c true"));
    let mut dits = String::new();
    let _ = evenements.read_to_string(&mut dits);
    let adresse = dits.lines().find_map(|l| l.strip_prefix("urgent>>"));
    let clients = ask(&banc, "clients");
    let ligne = clients.lines().find(|l| l.contains("-> c:")).unwrap();
    assert!(ligne.contains(adresse.unwrap()), "{dits} {clients}");
    ask(&banc, "dispatch hl.dsp.focus({ window = \"title:c\" })");
    assert!(ask(&banc, urgente).contains("nil false"));
}

/// How far from black the strip of this many pixels is, on the left of the
/// window: its brightest pixel, and the distance it stands at.
fn beside(image: &Image, place: [i32; 4]) -> [u8; 3] {
    let [x, y, _, h] = place;
    let milieu = (y + h / 2) as u32;
    (1..50)
        .map(|loin| image.pixel((x - loin) as u32, milieu))
        .max_by_key(|p| p.iter().map(|c| u32::from(*c)).sum::<u32>())
        .unwrap()
}

/// The glow stays around the window until it has the keyboard, and costs
/// nothing; its switch puts it out.
#[test]
fn a_glow_waits_around_an_urgent_window() {
    let banc = Banc::with_config("1280x800", CALME);
    let c = banc.window("c", (400, 300));
    let _a = banc.window("a", (400, 300));
    let place = banc.place("c");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let jeton = sujet.activation_token();
    drop(sujet);
    wait_for("les fenêtres sont posées", || banc.place("c") == place);
    assert_eq!(beside(&banc.capture(), place), [0; 3]);
    c.activate(&jeton);
    wait_for("la lueur est là", || {
        beside(&banc.capture(), place)[0] > 0x80
    });
    let [r, v, b] = beside(&banc.capture(), place);
    assert!(r > v && v > b, "{r} {v} {b}");
    // The window itself is untouched, and nothing is drawn while it waits.
    let [x, y, l, h] = place;
    let milieu = |image: &Image| image.pixel((x + l / 2) as u32, (y + h / 2) as u32);
    assert_eq!(milieu(&banc.capture()), [0x20, 0x60, 0xa0]);
    let images = banc.state().images;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(banc.state().images, images);

    let lueur = |oui: bool| {
        let ordre = format!(
            "eval kinesis.config({{ decoration = {{ highlights = {{ glow = {oui} }} }} }})"
        );
        assert_eq!(ask(&banc, &ordre), "ok");
        banc.capture()
    };
    assert_eq!(beside(&lueur(false), place), [0; 3]);
    assert!(beside(&lueur(true), place)[0] > 0x80);
    ask(&banc, "dispatch hl.dsp.focus({ window = \"title:c\" })");
    assert_eq!(beside(&banc.capture(), place), [0; 3]);
}

/// The brackets hold the corners alone, the wave goes all around, and each
/// has its switch; both are gone soon after.
#[test]
fn brackets_and_a_wave_pass_then_nothing_moves() {
    let sans = |quoi: &str| {
        format!("kinesis.config({{ decoration = {{ highlights = {{ {quoi} = false }} }} }})")
    };
    let immobile = "hl.animation({ leaf = \"global\", enabled = false })";
    // The brightest pixel beside the middle of the window, and beside its
    // corner, while the marks run.
    let releve = |banc: &Banc, nom: &str| {
        let [x, y, l, h] = banc.place(nom);
        let mut vus = [0u8; 2];
        let limite = Instant::now() + Duration::from_millis(1100);
        while Instant::now() < limite {
            let image = banc.capture();
            vus[0] = vus[0].max(beside(&image, [x, y, l, h])[1]);
            vus[1] = vus[1].max(beside(&image, [x, y, l, 12])[1]);
        }
        assert_eq!(beside(&banc.capture(), [x, y, l, h]), [0; 3]);
        let images = banc.state().images;
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(banc.state().images, images);
        vus.map(|vu| vu > 0x40)
    };
    let banc = Banc::with_animations("1280x800", &format!("{CALME}{immobile}"));
    let tous =
        "eval kinesis.config({ decoration = { highlights = { brackets = true, ripple = true } } })";
    assert_eq!(ask(&banc, tous), "ok");
    let _a = banc.window("a", (400, 300));
    assert_eq!(releve(&banc, "a"), [true, true], "onde");
    let _b = banc.window("b", (400, 300));
    releve(&banc, "b");
    let focus = |nom: &str| {
        ask(
            &banc,
            &format!("dispatch hl.dsp.focus({{ window = \"title:{nom}\" }})"),
        );
    };
    focus("a");
    assert_eq!(releve(&banc, "a"), [false, true], "crochets");
    assert_eq!(ask(&banc, &format!("eval {}", sans("brackets"))), "ok");
    focus("b");
    assert_eq!(releve(&banc, "b"), [false, false], "crochets éteints");
    assert_eq!(ask(&banc, &format!("eval {}", sans("ripple"))), "ok");
    let _c = banc.window("c", (400, 300));
    assert_eq!(releve(&banc, "c"), [false, false], "onde éteinte");
}
