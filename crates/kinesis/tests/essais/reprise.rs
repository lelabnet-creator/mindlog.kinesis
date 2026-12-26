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
const ECRITURE: Duration = Duration::from_millis(1500);

fn ouvre(banc: &Banc, quoi: &str) {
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

fn shown(banc: &Banc, nom: &str) -> bool {
    let etat = banc.state();
    etat.fenetres.iter().any(|f| f.application == nom)
}

fn launch(banc: &Banc, nom: &str) {
    let programme = std::env::current_exe().unwrap();
    banc.request(&Demande::Lancer(vec![
        programme.to_string_lossy().into_owned(),
        "--ignored".into(),
        format!("reprise::client_{nom}"),
    ]));
    wait_for("le programme s'affiche", || shown(banc, nom));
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
fn look(banc: &Banc) -> String {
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
    ouvre(&banc, r#"hl.dsp.layout({ name = "libre" })"#);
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

#[test]
fn a_session_can_start_empty() {
    let configuration = include_str!("../../../../kinesis.lua");
    let configuration = configuration.replace("reprendre = true", "reprendre = false");
    let mut banc = Banc::with_config("1280x800", &configuration);
    launch(&banc, "un");
    std::thread::sleep(ECRITURE);
    banc.restart(false);
    std::thread::sleep(ECRITURE);
    let etat = banc.state();
    assert!(etat.fenetres.is_empty() && etat.veilleuses.is_empty());
}
