//! The session that comes back (DRI-6), played in Kinesis itself with
//! programs of its own: stopped or killed, it starts again with its windows
//! in their place. No duel: Hyprland has no such thing.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Taille};
use kinesis_ipc::Demande;

use crate::banc::{Banc, wait_for};

/// The time a change takes to reach the disk, and some more.
pub const ECRITURE: Duration = Duration::from_millis(1500);

pub fn ouvre(banc: &Banc, quoi: &str) {
    // The folder of a killed Kinesis stays: the one that answers is ours.
    let mut instances = fs::read_dir(banc.dossier.join("hypr")).unwrap().flatten();
    let mut flux = instances
        .find_map(|i| UnixStream::connect(i.path().join(".socket.sock")).ok())
        .unwrap();
    flux.write_all(format!("dispatch {quoi}").as_bytes())
        .unwrap();
    flux.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    assert_eq!(reponse, "ok", "{quoi}");
}

/// Programs of their own, that Kinesis can start again.
fn client(nom: &str) {
    let dossier = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let socket = Path::new(&dossier).join(std::env::var("WAYLAND_DISPLAY").unwrap());
    let fenetre = Fenetre::open(&socket, nom, Taille::Suivie(400, 300)).unwrap();
    let depart = Instant::now();
    while !fenetre.is_closed() && depart.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_un() {
    client("un");
}

#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_deux() {
    client("deux");
}

#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_trois() {
    client("trois");
}

/// One program, two windows: the second time, they come the other way round.
#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_paire() {
    let dossier = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let socket = Path::new(&dossier).join(std::env::var("WAYLAND_DISPLAY").unwrap());
    let deja = Path::new(&dossier).join("paire");
    let mut noms = ["gauche", "droite"];
    if deja.exists() {
        noms.reverse();
    }
    fs::write(deja, "").unwrap();
    let fenetres = noms.map(|nom| {
        let fenetre = Fenetre::open(&socket, nom, Taille::Suivie(400, 300)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fenetre
    });
    let depart = Instant::now();
    while !fenetres.iter().all(Fenetre::is_closed) && depart.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn shown(banc: &Banc, nom: &str) -> bool {
    let etat = banc.state();
    etat.fenetres.iter().any(|f| f.application == nom)
}

pub fn launch(banc: &Banc, nom: &str) {
    launch_test(banc, &format!("reprise::client_{nom}"));
    wait_for("le programme s'affiche", || shown(banc, nom));
}

pub fn launch_test(banc: &Banc, essai: &str) {
    let programme = std::env::current_exe().unwrap();
    banc.request(&Demande::Lancer(vec![
        programme.to_string_lossy().into_owned(),
        "--ignored".into(),
        essai.into(),
    ]));
}

const NOMS: [&str; 3] = ["un", "deux", "trois"];

/// Three windows spread out: a tile, a floating one, one on screen 3 where
/// the view is.
fn spread(banc: &Banc) {
    for nom in NOMS {
        launch(banc, nom);
    }
    ouvre(banc, r#"hl.dsp.focus({ window = "class:deux" })"#);
    ouvre(banc, "hl.dsp.window.float()");
    ouvre(banc, "hl.dsp.window.resize({ x = 420, y = 260 })");
    ouvre(
        banc,
        "hl.dsp.window.move({ relative = true, x = -70, y = 40 })",
    );
    ouvre(banc, r#"hl.dsp.focus({ window = "class:trois" })"#);
    ouvre(banc, "hl.dsp.window.move({ workspace = 3 })");
    wait_for("la vue est posée", || !banc.state().en_mouvement);
}

/// Everything one finds again: the windows, the active one, the view.
pub fn look(banc: &Banc) -> String {
    let etat = banc.state();
    let mut fenetres: Vec<_> = etat
        .fenetres
        .iter()
        .map(|f| {
            format!(
                "{} {:?} {:?} {:?} {}",
                f.application, f.position, f.taille, f.etat, f.active
            )
        })
        .collect();
    fenetres.sort();
    format!(
        "{} {:?} {} {fenetres:#?}",
        etat.numero, etat.camera, etat.zoom
    )
}

fn all_back(banc: &Banc) {
    wait_for("les fenêtres reviennent", || {
        NOMS.iter().all(|nom| shown(banc, nom))
    });
}

#[test]
fn a_killed_session_comes_back_as_it_was() {
    let mut banc = Banc::new();
    spread(&banc);
    let avant = look(&banc);
    std::thread::sleep(ECRITURE);
    banc.restart(true);
    all_back(&banc);
    assert_eq!(look(&banc), avant);
    assert!(banc.state().veilleuses.is_empty());

    // It went down again right after: this session is not to be trusted.
    banc.restart(true);
    std::thread::sleep(ECRITURE);
    let etat = banc.state();
    assert!(etat.fenetres.is_empty(), "{:?}", etat.fenetres);
    assert!(etat.veilleuses.is_empty(), "{:?}", etat.veilleuses);
}

#[test]
fn a_session_left_comes_back_with_its_layout_and_its_sleepers() {
    let mut banc = Banc::new();
    spread(&banc);
    ouvre(&banc, r#"hl.dsp.layout({ name = "free" })"#);
    ouvre(
        &banc,
        r#"kinesis.dsp.window.sleep({ window = "class:un" })"#,
    );
    wait_for("elle dort", || banc.state().veilleuses.len() == 1);
    let avant = look(&banc);
    let place = |banc: &Banc| {
        let v = &banc.state().veilleuses[0];
        (v.application.clone(), v.position, v.taille)
    };
    let image = place(&banc);
    // Left at once: the last change is written on the way out.
    banc.restart(false);
    wait_for("les fenêtres reviennent", || {
        shown(&banc, "deux") && shown(&banc, "trois")
    });
    assert_eq!(look(&banc), avant);
    assert_eq!(place(&banc), image);

    // Left properly, even at once, it is trusted again.
    banc.restart(false);
    wait_for("les fenêtres reviennent", || {
        shown(&banc, "deux") && shown(&banc, "trois")
    });
    assert_eq!(look(&banc), avant);
}

/// DISP-2: the layout chosen for a screen outlives the session, and so do
/// the ones put away.
#[test]
fn a_session_comes_back_with_the_layouts_put_away() {
    let mut banc = Banc::new();
    for nom in ["un", "deux", "trois"] {
        launch(&banc, nom);
    }
    ouvre(
        &banc,
        "hl.dsp.window.resize({ relative = true, x = -90, y = 40 })",
    );
    let dwindle = look(&banc);
    ouvre(
        &banc,
        r#"kinesis.dsp.workspace.layout({ name = "master" })"#,
    );
    let master = look(&banc);
    assert_ne!(master, dwindle);
    banc.restart(false);
    wait_for("les fenêtres reviennent", || {
        ["un", "deux", "trois"].iter().all(|nom| shown(&banc, nom))
    });
    assert_eq!(look(&banc), master);
    ouvre(
        &banc,
        r#"kinesis.dsp.workspace.layout({ name = "default" })"#,
    );
    wait_for("dwindle revient", || look(&banc) == dwindle);
}

#[test]
fn a_session_can_start_empty() {
    let configuration = include_str!("../../../../kinesis.lua");
    let configuration = configuration.replace("restore = true", "restore = false");
    let mut banc = Banc::with_config("1280x800", &configuration);
    launch(&banc, "un");
    std::thread::sleep(ECRITURE);
    banc.restart(false);
    std::thread::sleep(ECRITURE);
    let etat = banc.state();
    assert!(etat.fenetres.is_empty() && etat.veilleuses.is_empty());
}

/// A widget stays at its point of the plan, and the two windows of one
/// program each find their own place, whatever the order they open in
/// (QUO-12).
#[test]
fn a_widget_and_a_program_with_two_windows_come_back() {
    let mut banc = Banc::new();
    launch_test(&banc, "reprise::client_paire");
    let deux = |banc: &Banc| shown(banc, "gauche") && shown(banc, "droite");
    wait_for("les deux fenêtres", || deux(&banc));
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:droite" })"#);
    ouvre(&banc, "hl.dsp.window.float()");
    ouvre(&banc, "hl.dsp.window.resize({ x = 420, y = 260 })");
    launch(&banc, "un");
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:un" })"#);
    ouvre(&banc, r#"kinesis.dsp.window.anchor({ to = "plane" })"#);
    ouvre(&banc, "hl.dsp.focus({ workspace = 2 })");
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    let avant = look(&banc);
    std::thread::sleep(ECRITURE);
    banc.restart(true);
    wait_for("les fenêtres reviennent", || {
        deux(&banc) && shown(&banc, "un")
    });
    assert_eq!(look(&banc), avant);
    // The widget is still one: it stays there when the view comes to it.
    let place = banc.place("un");
    ouvre(&banc, "hl.dsp.focus({ workspace = 1 })");
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    assert_eq!(banc.place("un"), place);
}
