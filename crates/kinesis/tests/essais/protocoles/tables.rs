//! The color tables of the screens (QUO-27): who may hold them, and what
//! becomes of them. What the screen shows of them is seen in the virtual
//! machine (`crates/xtask/tests/vm.rs`).

use std::os::fd::AsFd;

use kinesis_banc::Fenetre;
use kinesis_ipc::{Demande, Reponse, Table};
use wayland_client::DispatchError;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_output;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::ZwlrGammaControlV1;

use super::moniteurs::{hyprctl, second_output};
use super::*;

const TAILLE: u32 = 1024;

/// What applies the table of this screen, as Kinesis says it.
fn table(banc: &Banc, ecran: u32) -> Option<Table> {
    let etat = banc.state();
    etat.rendus.iter().find(|r| r.rang == ecran).unwrap().table
}

fn hold(sujet: &mut Sujet, sortie: &wl_output::WlOutput) -> ZwlrGammaControlV1 {
    let gestion: ZwlrGammaControlManagerV1 = sujet.etat.bind_global(1..=1);
    let tenue = gestion.get_gamma_control(sortie, &sujet.etat.poignee, ());
    sujet.roundtrip();
    tenue
}

fn open(banc: &Banc) -> (Sujet, ZwlrGammaControlV1) {
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let sortie = sujet.etat.sortie.clone();
    let tenue = hold(&mut sujet, &sortie);
    (sujet, tenue)
}

/// Red as it is, the two others halved, written at the end of the file.
fn lay(sujet: &Sujet, tenue: &ZwlrGammaControlV1, taille: u32) {
    let rampe = |plein: u32| (0..taille).map(move |rang| (rang * plein / (taille - 1)) as u16);
    let rampes = rampe(65535).chain(rampe(32767)).chain(rampe(32767));
    let octets: Vec<u8> = rampes.flat_map(u16::to_ne_bytes).collect();
    let chemin = unnamed_path();
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    let mut fichier = options.open(&chemin).unwrap();
    std::fs::remove_file(&chemin).unwrap();
    fichier.write_all(&octets).unwrap();
    tenue.set_gamma(fichier.as_fd());
    sujet.file.flush().unwrap();
}

/// A night light lays its table, changes it, and gives the colors back when
/// it goes. The captures keep the true ones all along.
#[test]
fn a_night_light_holds_the_colors_until_it_goes() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let _a = banc.tile("a");
    let avant = banc.capture().pixel(640, 400);
    let (mut sujet, tenue) = open(&banc);
    assert!(sujet.said(&|dit| *dit == Dit::GammaTaille(TAILLE)));
    assert_eq!(table(&banc, 1), None);
    for _ in 0..2 {
        lay(&sujet, &tenue, TAILLE);
        sujet.roundtrip();
        assert_eq!(table(&banc, 1), Some(Table::Dessin));
    }
    assert_eq!(banc.capture().pixel(640, 400), avant);

    // One at a time: the second is told no, and lays nothing.
    let (mut autre, refusee) = open(&banc);
    assert!(autre.said(&|dit| *dit == Dit::GammaEchec));
    lay(&autre, &refusee, TAILLE);
    refusee.destroy();
    autre.roundtrip();
    assert_eq!(table(&banc, 1), Some(Table::Dessin));

    // Given back in so many words, then by a program that dies.
    tenue.destroy();
    sujet.roundtrip();
    assert_eq!(table(&banc, 1), None);
    assert!(!sujet.said(&|dit| *dit == Dit::GammaEchec));
    let (sujet, tenue) = open(&banc);
    lay(&sujet, &tenue, TAILLE);
    wait_for("la table posée", || table(&banc, 1).is_some());
    drop(sujet);
    wait_for("les couleurs rendues", || table(&banc, 1).is_none());
    let (sujet, _tenue) = open(&banc);
    assert!(sujet.said(&|dit| *dit == Dit::GammaTaille(TAILLE)));
}

/// Another size than the one announced is a fault of the client, as under
/// Hyprland; so is a pipe it never fills. Neither stops Kinesis.
#[test]
fn a_faulty_table_costs_its_client_alone() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let faute = |sujet: &mut Sujet| {
        let Sujet { file, etat } = sujet;
        // Nothing more is written: Kinesis hangs up right after the fault, and
        // a write would tell of that instead.
        let erreur = loop {
            if let Err(erreur) = file.blocking_dispatch(etat) {
                break erreur;
            }
        };
        let DispatchError::Backend(WaylandError::Protocol(faute)) = erreur else {
            panic!("faute de protocole attendue, reçu {erreur:?}");
        };
        assert_eq!(faute.object_interface, "zwlr_gamma_control_v1");
        assert_eq!(faute.code, 1);
    };
    for taille in [TAILLE - 1, TAILLE + 1] {
        let (mut sujet, tenue) = open(&banc);
        lay(&sujet, &tenue, taille);
        faute(&mut sujet);
    }
    let (mut sujet, tenue) = open(&banc);
    let (lit, _ecrit) = std::io::pipe().unwrap();
    tenue.set_gamma(lit.as_fd());
    faute(&mut sujet);
    assert_eq!(table(&banc, 1), None);
    let (sujet, tenue) = open(&banc);
    lay(&sujet, &tenue, TAILLE);
    wait_for("la table suivante", || table(&banc, 1).is_some());
}

/// Each screen has its own; the one that leaves tells who held it.
#[test]
fn each_screen_has_its_own_table() {
    let banc = Banc::with_config_and_screens("1280x800", 2, CONFIG);
    let (mut sujet, _premiere) = open(&banc);
    let sortie = second_output(&sujet);
    let seconde = hold(&mut sujet, &sortie);
    lay(&sujet, &seconde, TAILLE);
    wait_for("la table du second", || table(&banc, 2).is_some());
    assert_eq!(table(&banc, 1), None);
    let demande = Demande::EcranRetirer { ecran: 2 };
    assert_eq!(banc.request(&demande), Reponse::Fait);
    wait_for("l'écran parti est dit", || {
        sujet.roundtrip();
        sujet.said(&|dit| *dit == Dit::GammaEchec)
    });
    // Its client may still speak: nothing listens to it.
    lay(&sujet, &seconde, TAILLE);
    sujet.roundtrip();
    assert_eq!(table(&banc, 1), None);
}

/// A window that covers the screen no longer goes as it is: its own buffer
/// would show the true colors.
#[test]
fn a_drawn_table_keeps_the_fullscreen_window_composed() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let fenetre: Fenetre = banc.tile("a");
    fenetre.animer();
    assert_eq!(hyprctl(&banc, "dispatch hl.dsp.window.fullscreen()"), "ok");
    let direct = || banc.state().rendus[0].eligible;
    wait_for("la fenêtre passe telle quelle", direct);
    let (mut sujet, tenue) = open(&banc);
    lay(&sujet, &tenue, TAILLE);
    wait_for("elle est dessinée", || !direct());
    let avant = banc.state().rendus[0];
    wait_for("à chaque image", || {
        banc.state().rendus[0].composees > avant.composees + 3
    });
    assert_eq!(banc.state().rendus[0].directs, avant.directs);
    tenue.destroy();
    sujet.roundtrip();
    wait_for("elle passe de nouveau telle quelle", direct);
}
