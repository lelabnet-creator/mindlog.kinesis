//! The scenario of lot 1: three virtual screens, all from the keyboard.

use kinesis_ipc::EtatFenetre;

use crate::banc::{Banc, VUE, wait_for};

// The evdev codes of the keys.
const MAJ: u32 = 42;
const CTRL: u32 = 29;
const GAUCHE: u32 = 105;
const DROITE: u32 = 106;
const BAS: u32 = 108;
const F: u32 = 33;
const J: u32 = 36;
const M: u32 = 50;
const P: u32 = 25;
const V: u32 = 47;

/// The key of a digit.
const fn digit(numero: u32) -> u32 {
    numero + 1
}

/// The gap between the tiles and the edge, then the border: those of
/// `kinesis.lua`.
const BORD: i32 = 20 + 2;

#[test]
fn the_tiles_share_the_screen() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    let (l, h) = (VUE.0 - 2 * BORD, VUE.1 - 2 * BORD);
    assert_eq!(banc.place("a"), [BORD, BORD, l, h]);
    let _b = banc.tile("b");
    // Five pixels on each side of the split, and two borders.
    let moitie = VUE.0 / 2 - BORD - 5 - 2;
    assert_eq!(banc.place("a"), [BORD, BORD, moitie, h]);
    assert_eq!(banc.place("b"), [VUE.0 / 2 + 7, BORD, moitie, h]);
    // The client does draw the size it was given.
    let bleu = [0x20, 0x60, 0xa0];
    wait_for("la tuile est pleine", || {
        let image = banc.capture();
        image.pixel(BORD as u32 + 10, 400) == bleu
            && image.pixel((BORD + moitie) as u32 - 10, 400) == bleu
            && image.pixel(1250, 770) == bleu
    });
    // Alt + J stacks, Alt + Ctrl + down enlarges.
    banc.alt(&[J]);
    assert_eq!(banc.place("a"), [BORD, BORD, l, VUE.1 / 2 - BORD - 7]);
    banc.alt(&[CTRL, BAS]);
    assert_eq!(banc.place("a")[3], VUE.1 / 2 - BORD - 7 + 40);
}

#[test]
fn three_screens_without_the_mouse() {
    let banc = Banc::new();
    let _tuiles: Vec<_> = [("a", 1), ("b", 1), ("c", 2), ("d", 3)]
        .into_iter()
        .map(|(nom, ecran)| {
            banc.alt(&[digit(ecran)]);
            banc.tile(nom)
        })
        .collect();
    assert_eq!(banc.state().numero, 3);

    // To the left: d, c, b, a, from screen to screen.
    let mut suite = vec![banc.active().unwrap()];
    for _ in 0..3 {
        banc.alt(&[GAUCHE]);
        suite.push(banc.active().unwrap());
    }
    assert_eq!(suite, ["d", "c", "b", "a"]);
    assert_eq!(banc.state().ecran, (0, 0));
    wait_for("la vue est arrivée", || !banc.state().en_mouvement);
    assert_eq!(banc.state().camera, (0.0, 0.0));

    // Carry a window away: first next door, then to the neighbor's.
    banc.alt(&[DROITE]);
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.alt(&[MAJ, DROITE]);
    let ecran = |nom: &str| {
        let etat = banc.state();
        let fenetre = etat.fenetres.iter().find(|f| f.application == nom);
        fenetre.unwrap().ecran
    };
    assert_eq!((ecran("b"), banc.state().numero), (Some(2), 2));
    // It came in through the left.
    assert!(banc.place("b")[0] < banc.place("c")[0]);
    banc.alt(&[MAJ, digit(3)]);
    assert_eq!((ecran("b"), banc.state().numero), (Some(3), 3));
    assert_eq!(banc.active().as_deref(), Some("b"));
}

#[test]
fn leaving_a_state_gives_the_place_back() {
    let banc = Banc::new();
    let _tuiles = [banc.tile("a"), banc.tile("b")];
    let avant = banc.place("b");
    let etat = |nom: &str| {
        let etat = banc.state();
        etat.fenetres
            .iter()
            .find(|f| f.application == nom)
            .unwrap()
            .etat
    };
    banc.alt(&[F]);
    assert_eq!(banc.place("b"), [0, 0, VUE.0, VUE.1]);
    assert_eq!(etat("b"), EtatFenetre::PleinEcran);
    wait_for("le plein écran couvre tout", || {
        let image = banc.capture();
        let orange = [0xff, 0xa0, 0x40];
        image.pixel(0, 0) == orange && image.pixel(1279, 799) == orange
    });
    banc.alt(&[F]);
    assert_eq!(banc.place("b"), avant);
    banc.alt(&[M]);
    assert_eq!(etat("b"), EtatFenetre::Maximisee);
    banc.alt(&[M]);
    assert_eq!(banc.place("b"), avant);
    banc.alt(&[V]);
    assert_eq!(etat("b"), EtatFenetre::Flottante);
    assert_eq!(banc.place("a")[2], VUE.0 - 2 * BORD);
    banc.alt(&[V]);
    assert_eq!(banc.place("b"), avant);
}

#[test]
fn a_pinned_one_stays_on_screen() {
    let banc = Banc::new();
    let _epinglee = banc.window("epinglee", (300, 200));
    let avant = banc.place("epinglee");
    banc.alt(&[P]);
    banc.alt(&[digit(2)]);
    wait_for("la vue est arrivée", || !banc.state().en_mouvement);
    let milieu = banc.capture().pixel(640, 400);
    assert_eq!(milieu, [0x20, 0x60, 0xa0]);
    assert_eq!(banc.place("epinglee")[0], avant[0] + 1400);
}
