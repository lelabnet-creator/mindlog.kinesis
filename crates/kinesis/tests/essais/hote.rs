//! Kinesis in a window (`hote.rs`), a client of another Kinesis that plays
//! the session of the user: what the keyboard already held when it arrives.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};
use kinesis_ipc::{Demande, Etat, Reponse};

use crate::banc::{Banc, wait_for};

const ALT: u32 = 56;
const SUPER: u32 = 125;
const GAUCHE: u32 = 0x110;

/// The Kinesis in the window, stopped at the end.
struct Emboitee {
    dossier: PathBuf,
    kinesis: Child,
}

impl Emboitee {
    /// Opens it on the screen of this bench, `suite` added to the
    /// configuration everyone gets.
    fn open(banc: &Banc, suite: &str) -> Self {
        let dossier = banc.dossier.join("dedans");
        fs::create_dir(&dossier).unwrap();
        let configuration = dossier.join("kinesis.lua");
        let texte = include_str!("../../../../kinesis.lua");
        fs::write(&configuration, format!("{texte}\n{suite}\n")).unwrap();
        let kinesis = Command::new(env!("CARGO_BIN_EXE_kinesis"))
            .env("XDG_RUNTIME_DIR", &dossier)
            .env("KINESIS_CONFIG", &configuration)
            .env("KINESIS_SANS_X11", "1")
            .env("WAYLAND_DISPLAY", banc.dossier.join("wayland-1"))
            .env_remove("DISPLAY")
            .stderr(fs::File::create(dossier.join("journal")).unwrap())
            .spawn()
            .unwrap();
        let dedans = Self { dossier, kinesis };
        wait_for("Kinesis en fenêtre répond", || dedans.state().is_some());
        wait_for("sa fenêtre est affichée", || {
            let etat = banc.state();
            etat.fenetres.iter().any(|f| f.application == "kinesis")
        });
        dedans
    }

    fn state(&self) -> Option<Etat> {
        let socket = self.dossier.join("kinesis-wayland-1.sock");
        match kinesis_ipc::request(&socket, &Demande::Etat) {
            Ok(Reponse::Etat(etat)) => Some(etat),
            _ => None,
        }
    }
}

impl Drop for Emboitee {
    fn drop(&mut self) {
        let _ = self.kinesis.kill();
        let _ = self.kinesis.wait();
    }
}

/// The mouse goes to the middle of this window, and the keyboard with it.
fn go_to(banc: &Banc, nom: &str) -> (f64, f64) {
    let [x, y, l, h] = banc.place(nom);
    let milieu = (f64::from(x + l / 2), f64::from(y + h / 2));
    banc.move_mouse(milieu.0, milieu.1);
    wait_for("le clavier a suivi la souris", || {
        banc.active().as_deref() == Some(nom)
    });
    milieu
}

#[test]
fn a_modifier_held_before_the_window_counts_and_plays_nothing() {
    let banc = Banc::with_config("1280x800", "kinesis.config({ mouse = { follow = true } })");
    let tapes = banc.dossier.join("tapes");
    let suite = format!(
        r#"hl.config({{ general = {{ layout = "free" }} }})
hl.bind("Super_L", hl.dsp.exec_cmd("echo tape >> {}"), {{ release = true }})"#,
        tapes.display()
    );
    let dedans = Emboitee::open(&banc, &suite);
    let _a = Fenetre::open(
        &dedans.dossier.join("wayland-1"),
        "a",
        Taille::Suivie(400, 300),
    )
    .unwrap();
    wait_for("a est affichée", || {
        dedans.state().is_some_and(|etat| etat.fenetres.len() == 1)
    });
    let _autre = banc.tile("autre");

    // ALT goes down on the other window, then the mouse comes: the drag
    // leads the view all the same.
    go_to(&banc, "autre");
    banc.key(ALT, true);
    let (x, y) = go_to(&banc, "kinesis");
    banc.button(GAUCHE, true);
    for pas in 1..=10 {
        let part = f64::from(pas) / 10.0;
        banc.move_mouse(x - 200.0 * part, y - 90.0 * part);
    }
    // A stopped hand gives no momentum.
    std::thread::sleep(Duration::from_millis(120));
    banc.button(GAUCHE, false);
    banc.key(ALT, false);
    wait_for("la vue menée", || {
        let camera = dedans.state().unwrap().camera;
        (camera.0 - 200.0).abs() < 1.0 && (camera.1 - 90.0).abs() < 1.0
    });

    // Once let go, ALT no longer counts: the same drag leads nothing.
    let (x, y) = go_to(&banc, "kinesis");
    banc.button(GAUCHE, true);
    banc.move_mouse(x + 60.0, y + 60.0);
    banc.button(GAUCHE, false);

    // SUPER pressed on the other window and let go here opens nothing; a
    // whole tap does.
    go_to(&banc, "autre");
    banc.key(SUPER, true);
    go_to(&banc, "kinesis");
    banc.key(SUPER, false);
    banc.press_keys(&[SUPER]);
    let tapes = || fs::read_to_string(&tapes).unwrap_or_default();
    wait_for("la tape entière joue", || !tapes().is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(tapes(), "tape\n", "la tape venue d'ailleurs a joué");
    let camera = dedans.state().unwrap().camera;
    assert!((camera.0 - 200.0).abs() < 1.0, "la vue a suivi sans ALT");
}
