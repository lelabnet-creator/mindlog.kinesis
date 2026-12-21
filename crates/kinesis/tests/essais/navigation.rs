//! Le scénario du lot 1 : trois écrans virtuels, tout au clavier.

use kinesis_ipc::EtatFenetre;

use crate::banc::{Banc, VUE, attendre};

// Les codes evdev des touches.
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

/// La touche d'un chiffre.
const fn chiffre(numero: u32) -> u32 {
    numero + 1
}

/// L'écart entre les tuiles et le bord, puis la bordure : ceux de
/// `reglages.toml`.
const BORD: i32 = 20 + 2;

#[test]
fn les_tuiles_se_partagent_l_ecran() {
    let banc = Banc::new();
    let _a = banc.tuile("a");
    let (l, h) = (VUE.0 - 2 * BORD, VUE.1 - 2 * BORD);
    assert_eq!(banc.place("a"), [BORD, BORD, l, h]);
    let _b = banc.tuile("b");
    // Cinq pixels de chaque côté du partage, et deux bordures.
    let moitie = VUE.0 / 2 - BORD - 5 - 2;
    assert_eq!(banc.place("a"), [BORD, BORD, moitie, h]);
    assert_eq!(banc.place("b"), [VUE.0 / 2 + 7, BORD, moitie, h]);
    // Le client dessine bien la taille qu'on lui a donnée.
    let bleu = [0x20, 0x60, 0xa0];
    attendre("la tuile est pleine", || {
        let image = banc.capture();
        image.pixel(BORD as u32 + 10, 400) == bleu
            && image.pixel((BORD + moitie) as u32 - 10, 400) == bleu
            && image.pixel(1250, 770) == bleu
    });
    // Alt + J empile, Alt + Ctrl + bas agrandit.
    banc.alt(&[J]);
    assert_eq!(banc.place("a"), [BORD, BORD, l, VUE.1 / 2 - BORD - 7]);
    banc.alt(&[CTRL, BAS]);
    assert_eq!(banc.place("a")[3], VUE.1 / 2 - BORD - 7 + 40);
}

#[test]
fn trois_ecrans_sans_souris() {
    let banc = Banc::new();
    let _tuiles: Vec<_> = [("a", 1), ("b", 1), ("c", 2), ("d", 3)]
        .into_iter()
        .map(|(nom, ecran)| {
            banc.alt(&[chiffre(ecran)]);
            banc.tuile(nom)
        })
        .collect();
    assert_eq!(banc.etat().numero, 3);

    // Vers la gauche : d, c, b, a, d'écran en écran.
    let mut suite = vec![banc.active().unwrap()];
    for _ in 0..3 {
        banc.alt(&[GAUCHE]);
        suite.push(banc.active().unwrap());
    }
    assert_eq!(suite, ["d", "c", "b", "a"]);
    assert_eq!(banc.etat().ecran, (0, 0));
    attendre("la vue est arrivée", || !banc.etat().en_mouvement);
    assert_eq!(banc.etat().camera, (0.0, 0.0));

    // Emporter une fenêtre : d'abord à côté, puis chez le voisin.
    banc.alt(&[DROITE]);
    assert_eq!(banc.active().as_deref(), Some("b"));
    banc.alt(&[MAJ, DROITE]);
    let ecran = |nom: &str| {
        let etat = banc.etat();
        let fenetre = etat.fenetres.iter().find(|f| f.application == nom);
        fenetre.unwrap().ecran
    };
    assert_eq!((ecran("b"), banc.etat().numero), (Some(2), 2));
    // Elle est entrée par la gauche.
    assert!(banc.place("b")[0] < banc.place("c")[0]);
    banc.alt(&[MAJ, chiffre(3)]);
    assert_eq!((ecran("b"), banc.etat().numero), (Some(3), 3));
    assert_eq!(banc.active().as_deref(), Some("b"));
}

#[test]
fn quitter_un_etat_rend_la_place_d_avant() {
    let banc = Banc::new();
    let _tuiles = [banc.tuile("a"), banc.tuile("b")];
    let avant = banc.place("b");
    let etat = |nom: &str| {
        let etat = banc.etat();
        etat.fenetres
            .iter()
            .find(|f| f.application == nom)
            .unwrap()
            .etat
    };
    banc.alt(&[F]);
    assert_eq!(banc.place("b"), [0, 0, VUE.0, VUE.1]);
    assert_eq!(etat("b"), EtatFenetre::PleinEcran);
    attendre("le plein écran couvre tout", || {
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
fn une_epinglee_reste_a_l_ecran() {
    let banc = Banc::new();
    let _epinglee = banc.fenetre("epinglee", (300, 200));
    let avant = banc.place("epinglee");
    banc.alt(&[P]);
    banc.alt(&[chiffre(2)]);
    attendre("la vue est arrivée", || !banc.etat().en_mouvement);
    let milieu = banc.capture().pixel(640, 400);
    assert_eq!(milieu, [0x20, 0x60, 0xa0]);
    assert_eq!(banc.place("epinglee")[0], avant[0] + 1400);
}
