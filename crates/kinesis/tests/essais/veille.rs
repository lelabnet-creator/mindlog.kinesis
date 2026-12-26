//! The sleeping windows (DRI-5), played in Kinesis itself with a program of
//! its own: closed, it leaves its image; the image starts it again, in the
//! same place. No duel: Hyprland has no such thing.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Taille};
use kinesis_ipc::Demande;

use crate::banc::{Banc, wait_for};

const GAUCHE: u32 = 0x110;

fn dispatch(banc: &Banc, quoi: &str) -> String {
    let mut instances = fs::read_dir(banc.dossier.join("hypr")).unwrap().flatten();
    let maison: PathBuf = instances
        .find(|i| i.file_name().to_string_lossy().starts_with("kinesis"))
        .unwrap()
        .path();
    let mut flux = UnixStream::connect(maison.join(".socket.sock")).unwrap();
    flux.write_all(format!("dispatch {quoi}").as_bytes())
        .unwrap();
    flux.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}

fn ouvre(banc: &Banc, quoi: &str) {
    assert_eq!(dispatch(banc, quoi), "ok", "{quoi}");
}

/// A program of its own, that Kinesis can start again. It counts its starts.
#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn sleepy_client() {
    let dossier = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let dossier = Path::new(&dossier);
    let compte = dossier.join("departs");
    let mut departs = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(compte)
        .unwrap();
    departs.write_all(b"x").unwrap();
    let socket = dossier.join(std::env::var("WAYLAND_DISPLAY").unwrap());
    let fenetre = Fenetre::open(&socket, "dormeuse", Taille::Suivie(400, 300)).unwrap();
    // Like a real program, it ends with its window.
    let depart = Instant::now();
    while !fenetre.is_closed() && depart.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn departs(banc: &Banc) -> usize {
    fs::read(banc.dossier.join("departs")).map_or(0, |x| x.len())
}

fn launch_sleeper(banc: &Banc) {
    let programme = std::env::current_exe().unwrap();
    banc.request(&Demande::Lancer(vec![
        programme.to_string_lossy().into_owned(),
        "--ignored".into(),
        "veille::sleepy_client".into(),
    ]));
    wait_for("le programme s'affiche", || shown(banc));
}

fn shown(banc: &Banc) -> bool {
    let etat = banc.state();
    etat.fenetres.iter().any(|f| f.application == "dormeuse")
}

/// The place of the only sleeping window.
fn image_place(banc: &Banc) -> [i32; 4] {
    let etat = banc.state();
    let [v] = etat.veilleuses.as_slice() else {
        panic!("une fenêtre en veille attendue : {:?}", etat.veilleuses);
    };
    assert_eq!(v.application, "dormeuse");
    [v.position.0, v.position.1, v.taille.0, v.taille.1]
}

fn put_to_sleep(banc: &Banc) {
    ouvre(
        banc,
        r#"kinesis.dsp.window.sleep({ window = "class:dormeuse" })"#,
    );
    wait_for("la fenêtre laisse son image", || {
        !shown(banc) && banc.state().veilleuses.len() == 1
    });
}

fn click(banc: &Banc, [x, y, l, h]: [i32; 4]) {
    let camera = banc.state().camera;
    banc.move_mouse(
        f64::from(x + l / 2) - camera.0,
        f64::from(y + h / 2) - camera.1,
    );
    banc.button(GAUCHE, true);
    banc.button(GAUCHE, false);
}

#[test]
fn a_click_on_the_image_starts_the_program_again_in_its_place() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    launch_sleeper(&banc);
    let _c = banc.tile("c");
    let autour = || (banc.place("a"), banc.place("c"));
    let (avant, voisines) = (banc.place("dormeuse"), autour());
    let [x, y, l, h] = avant;
    let point = (x as u32 + 20, (y + h - 20) as u32);
    let vive = banc.capture().pixel(point.0, point.1);

    put_to_sleep(&banc);
    // Nothing moved around, and the image is there, darker.
    assert_eq!(image_place(&banc), avant);
    assert_eq!(autour(), voisines);
    let image = banc.capture().pixel(point.0, point.1);
    let clarte = |p: [u8; 3]| p.iter().map(|c| u32::from(*c)).sum::<u32>();
    assert_ne!(image, vive);
    assert!(clarte(image) < clarte(vive), "{image:?} pour {vive:?}");
    assert!(clarte(image) > 60, "la vignette se voit : {image:?}");
    assert_eq!(departs(&banc), 1);

    // Two clicks start it once.
    click(&banc, avant);
    click(&banc, avant);
    wait_for("le programme revient", || shown(&banc));
    assert_eq!(banc.place("dormeuse"), avant);
    assert_eq!(autour(), voisines);
    assert!(banc.state().veilleuses.is_empty());
    assert_eq!(banc.active().as_deref(), Some("dormeuse"));
    assert_eq!(banc.capture().pixel(point.0, point.1), vive);
    assert_eq!(departs(&banc), 2);
    assert!(l > 0);

    // It is a window again: it sleeps and closes like the first time.
    put_to_sleep(&banc);
    assert_eq!(image_place(&banc), avant);
}

#[test]
fn an_image_moves_like_a_window_and_wakes_up_where_it_went() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    launch_sleeper(&banc);
    ouvre(&banc, "hl.dsp.window.float()");
    ouvre(&banc, "hl.dsp.window.resize({ x = 420, y = 260 })");
    put_to_sleep(&banc);
    let avant = image_place(&banc);
    assert_eq!(avant[2..], [420, 260]);
    // A floating image stands over the tile: the click is for it.
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:a" })"#);
    click(&banc, avant);
    wait_for("le programme revient", || shown(&banc));
    assert_eq!(banc.place("dormeuse"), avant);

    // Asleep, it goes to another screen and wakes up there.
    put_to_sleep(&banc);
    ouvre(&banc, "hl.dsp.window.move({ workspace = 3 })");
    let la = image_place(&banc);
    assert_ne!(la[..2], avant[..2]);
    ouvre(&banc, "hl.dsp.focus({ workspace = 1 })");
    ouvre(
        &banc,
        r#"kinesis.dsp.window.wake({ window = "class:dormeuse" })"#,
    );
    wait_for("le programme revient", || shown(&banc));
    assert_eq!(banc.place("dormeuse"), la);
    let etat = banc.state();
    let f = etat.fenetres.iter().find(|f| f.application == "dormeuse");
    assert_eq!(f.unwrap().ecran, Some(3));
}

#[test]
fn closing_an_image_gives_its_place_to_the_others() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    let seule = banc.place("a");
    launch_sleeper(&banc);
    let partagee = banc.place("a");
    assert_ne!(partagee, seule);
    // Closed the ordinary way, a window leaves nothing.
    ouvre(
        &banc,
        r#"hl.dsp.window.close({ window = "class:dormeuse" })"#,
    );
    wait_for("elle est fermée", || !shown(&banc));
    assert!(banc.state().veilleuses.is_empty());
    assert_eq!(banc.place("a"), seule);

    launch_sleeper(&banc);
    put_to_sleep(&banc);
    assert_eq!(banc.place("a"), partagee);
    ouvre(&banc, "hl.dsp.window.close()");
    assert!(banc.state().veilleuses.is_empty());
    assert_eq!(banc.place("a"), seule);
    let dit = dispatch(
        &banc,
        r#"kinesis.dsp.window.wake({ window = "class:dormeuse" })"#,
    );
    assert_ne!(dit, "ok");
}
