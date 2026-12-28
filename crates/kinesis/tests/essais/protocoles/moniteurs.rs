//! Two monitors, one mouse (QUO-23): it walks from one to the other, and each
//! one carries its layers and its lock.

use std::os::fd::AsFd;

use kinesis_ipc::{Demande, EtatFenetre, Reponse};
use wayland_client::protocol::{wl_output, wl_shm};

use super::{Dit, Sujet, flat_fill};
use crate::banc::{Banc, Image, wait_for};

const BORDEAUX: [u8; 3] = [120, 20, 40];
const BLEU: [u8; 3] = [20, 40, 120];

/// Two monitors, the second one twice as dense: 640x400 in its own words.
fn dense_second(config: &str) -> Banc {
    let banc = Banc::with_config_and_screens("1280x800", 2, config);
    let demande = Demande::EcranRegler {
        ecran: 2,
        echelle: Some(2.0),
        transform: None,
    };
    assert_eq!(banc.request(&demande), Reponse::Fait);
    banc
}

fn push(banc: &Banc, dx: f64, dy: f64) {
    assert_eq!(banc.request(&Demande::Pousser { dx, dy }), Reponse::Fait);
}

fn dispatch(banc: &Banc, geste: &str) -> String {
    hyprctl(banc, &format!("dispatch {geste}"))
}

pub fn hyprctl(banc: &Banc, demande: &str) -> String {
    use std::io::{Read, Write};
    let mut instances = std::fs::read_dir(banc.dossier.join("hypr"))
        .unwrap()
        .flatten();
    let instance = instances
        .find(|i| i.file_name().to_string_lossy().starts_with("kinesis"))
        .unwrap();
    let socket = instance.path().join(".socket.sock");
    let mut flux = std::os::unix::net::UnixStream::connect(socket).unwrap();
    flux.write_all(demande.as_bytes()).unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse.trim().to_owned()
}

fn capture(banc: &Banc, ecran: u32) -> Image {
    let fichier = banc.dossier.join(format!("capture-{ecran}.png"));
    let demande = Demande::CaptureEcran {
        ecran,
        fichier: fichier.clone(),
    };
    assert_eq!(banc.request(&demande), Reponse::Fait);
    Image::load(&fichier)
}

/// The second monitor, as this client knows it.
pub fn second_output(sujet: &Sujet) -> wl_output::WlOutput {
    let globaux = sujet.etat.objets.contents().clone_list();
    let mut noms: Vec<_> = globaux
        .iter()
        .filter(|g| g.interface == "wl_output")
        .map(|g| g.name)
        .collect();
    noms.sort_unstable();
    let registre = sujet.etat.objets.registry();
    registre.bind(noms[1], 4, &sujet.etat.poignee, ())
}

#[test]
fn the_mouse_walks_from_a_monitor_to_the_other() {
    let banc = dense_second("");
    let _a = banc.tile("a");
    assert_eq!(dispatch(&banc, "hl.dsp.focus({ monitor = '+1' })"), "ok");
    let _b = banc.tile("b");
    // The keyboard led the mouse to the middle of the monitor.
    assert_eq!(hyprctl(&banc, "cursorpos"), "1600, 200");
    assert_eq!(dispatch(&banc, "hl.dsp.focus({ monitor = '-1' })"), "ok");
    assert_eq!(hyprctl(&banc, "cursorpos"), "640, 400");
    assert_eq!(banc.active().as_deref(), Some("a"));

    // Over the edge, it is on the other monitor, and the focus follows.
    push(&banc, 700.0, -300.0);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1340, 100");
    assert_eq!(banc.active().as_deref(), Some("b"));
    // The far edges hold it; the way back leads to the first.
    push(&banc, 5000.0, 5000.0);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1919, 399");
    push(&banc, -700.0, 0.0);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1219, 399");
    assert_eq!(banc.active().as_deref(), Some("a"));
    // Lower than the second monitor, there is nowhere to go.
    push(&banc, 0.0, 200.0);
    push(&banc, 300.0, 0.0);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1279, 599");
    assert_eq!(banc.active().as_deref(), Some("a"));
}

#[test]
fn the_keyboard_leaves_the_mouse_when_asked() {
    let banc =
        Banc::with_config_and_screens("1280x800", 2, "hl.config({ cursor = { no_warps = true } })");
    banc.move_mouse(300.0, 200.0);
    assert_eq!(dispatch(&banc, "hl.dsp.focus({ monitor = '+1' })"), "ok");
    assert_eq!(hyprctl(&banc, "cursorpos"), "300, 200");
    assert_eq!(banc.state().numero, 2);
}

#[test]
fn a_window_in_hand_goes_to_the_other_monitor() {
    let banc = dense_second(
        "hl.bind(\"ALT + mouse:272\", hl.dsp.window.drag(), { mouse = true })\n\
         hl.window_rule({ match = { class = \"portee\" }, float = true })",
    );
    let _portee = banc.window("portee", (300, 200));
    let place = || {
        let etat = banc.state();
        let f = etat.fenetres.iter().find(|f| f.application == "portee");
        let f = f.unwrap();
        (f.position, f.ecran, f.etat)
    };
    let ((x, y), ..) = place();
    let sous = |i: i32| f64::from(i) + 40.0;
    // The view of the first monitor starts at the corner of the plane.
    banc.move_mouse(sous(x), sous(y));
    banc.key(56, true);
    banc.button(272, true);
    push(&banc, 60.0, 0.0);
    push(&banc, 1300.0 - sous(x) - 60.0, 100.0 - sous(y));
    push(&banc, 80.0, 50.0);
    banc.button(272, false);
    banc.key(56, false);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1380, 150");
    let ((x, y), ecran, etat) = place();
    assert_eq!((ecran, etat), (Some(2), EtatFenetre::Flottante));
    // Still under the mouse, by the same point.
    banc.request(&Demande::Pousser { dx: 0.0, dy: 0.0 });
    let vu = capture(&banc, 2);
    assert_eq!((vu.largeur, vu.hauteur), (1280, 800));
    let clients: serde_json::Value = serde_json::from_str(&hyprctl(&banc, "j/clients")).unwrap();
    println!("fenêtre en {x}, {y} ; dite {}", clients[0]["at"]);
    assert_eq!(clients[0]["at"], serde_json::json!([1340, 110]));
    assert_eq!(banc.active().as_deref(), Some("portee"));
}

#[test]
fn each_monitor_carries_its_layers() {
    let banc =
        dense_second("hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 0 } })");
    let _a = banc.tile("a");
    assert_eq!(dispatch(&banc, "hl.dsp.focus({ monitor = '+1' })"), "ok");
    let _b = banc.tile("b");
    let socket = banc.dossier.join("wayland-1");
    let mut barre = Sujet::open(&socket);
    barre.etat.sortie = second_output(&barre);
    barre.on_demand_layer(40, BORDEAUX);
    // As wide as its monitor.
    assert!(barre.etat.dits.iter().any(|dit| matches!(
        dit,
        Dit::CoucheConfigure {
            largeur: 640,
            hauteur: 40,
            ..
        }
    )));
    wait_for("la tuile s'écarte sur le second", || {
        banc.place("b")[2..] == [640, 360]
    });
    assert_eq!(banc.place("a")[2..], [1280, 800]);
    assert_eq!(capture(&banc, 2).pixel(600, 20), BORDEAUX);
    assert_ne!(capture(&banc, 1).pixel(600, 20), BORDEAUX);
    let couches: serde_json::Value = serde_json::from_str(&hyprctl(&banc, "j/layers")).unwrap();
    let dessus = |ecran: &str| couches[ecran]["levels"]["2"].as_array().unwrap().len();
    assert_eq!((dessus("KINESIS-1"), dessus("KINESIS-2")), (0, 1));

    // It takes the click on its monitor, and nothing at the same place of
    // the other.
    banc.move_mouse(1290.0, 20.0);
    banc.button(272, true);
    banc.button(272, false);
    barre.roundtrip();
    assert!(barre.etat.dits.contains(&Dit::ClavierEntree));

    // The monitor leaves: its bar with it, and the mouse comes back.
    let retirer = Demande::EcranRetirer { ecran: 2 };
    assert_eq!(banc.request(&retirer), Reponse::Fait);
    assert_eq!(hyprctl(&banc, "cursorpos"), "640, 400");
    assert_eq!(banc.place("a")[3], 800);
    let _c = banc.tile("c");
}

#[test]
fn each_monitor_shows_its_lock() {
    let banc = dense_second("");
    let _a = banc.tile("a");
    let socket = banc.dossier.join("wayland-1");
    let mut verrou = Sujet::open(&socket);
    verrou.lock();
    let _premiere = verrou.etat.surface_verrou.take();
    // The second monitor is black until its own surface comes.
    assert_eq!(capture(&banc, 2).pixel(640, 400), [0, 0, 0]);
    let sortie = second_output(&verrou);
    let Sujet { file, etat } = &mut verrou;
    let surface = etat.compositeur.create_surface(&etat.poignee, ());
    let tenue = etat.verrou.as_ref().unwrap();
    let seconde = tenue.get_lock_surface(&surface, &sortie, &etat.poignee, ());
    file.roundtrip(etat).unwrap();
    assert!(etat.dits.contains(&Dit::VerrouConfigure {
        largeur: 640,
        hauteur: 400,
    }));
    seconde.ack_configure(etat.serie_verrou.unwrap());
    let (fichier, taille, _) = flat_fill(640, 400, BLEU);
    let reserve = etat
        .shm
        .create_pool(fichier.as_fd(), taille as i32, &etat.poignee, ());
    let format = wl_shm::Format::Xrgb8888;
    let tampon = reserve.create_buffer(0, 640, 400, 640 * 4, format, &etat.poignee, ());
    surface.attach(Some(&tampon), 0, 0);
    surface.commit();
    file.roundtrip(etat).unwrap();
    assert_eq!(capture(&banc, 1).pixel(640, 400), [20, 60, 20]);
    assert_eq!(capture(&banc, 2).pixel(1200, 700), BLEU);

    // The mouse passes from one to the other, and each click finds its own.
    let clics = |verrou: &mut Sujet| {
        banc.button(272, true);
        banc.button(272, false);
        verrou.roundtrip();
        let dits = verrou.etat.dits.iter();
        dits.filter(|dit| matches!(dit, Dit::Clic)).count()
    };
    banc.move_mouse(100.0, 100.0);
    let avant = clics(&mut verrou);
    push(&banc, 1300.0, 0.0);
    assert_eq!(hyprctl(&banc, "cursorpos"), "1400, 100");
    verrou.roundtrip();
    let entree = |dit: &Dit| matches!(dit, Dit::PointeurEntre { .. });
    let entrees = verrou.etat.dits.iter().filter(|dit| entree(dit)).count();
    assert!(entrees >= 2, "{entrees} entrée");
    assert!(clics(&mut verrou) > avant);
    verrou.unlock();
    assert_ne!(capture(&banc, 2).pixel(1200, 700), BLEU);
}
