//! The colors and the wide formats (AFF-6): the windows a client sends in
//! ten bits or half-float, the decision the rules ask of a screen, and the
//! refusal of a format the GLES path cannot carry.
//!
//! The bench draws in memory, on an 8-bit image: what the captures prove
//! here is the acceptance of the wide buffers and the chain that carries
//! their pixels as they are, down to the rounding of an 8-bit channel. The
//! values of the pixels a HDR screen would read of them are elsewhere:
//! PARITE.md carries the rest, and the GLES tests of `surface.rs` prove
//! the ten bits and the floating lights of the chain itself.

use std::thread::sleep;
use std::time::Duration;

use kinesis_banc::{Fenetre, Format, Taille};
use kinesis_ipc::Rendus;

use crate::banc::{Banc, wait_for};

/// The color of the field the plain window draws, as (red, green, blue):
/// the same fractions of the channels at every depth the client sends.
const FOND: [u8; 3] = [0x20, 0x60, 0xa0];

/// The frames of the main output.
fn rendus(banc: &Banc) -> Rendus {
    let etat = banc.state();
    let rendus = etat
        .rendus
        .iter()
        .find(|r| r.rang == 1)
        .unwrap_or_else(|| panic!("pas de sortie principale : {:?}", etat.rendus));
    *rendus
}

/// A window of this format, shown, at its place of the view.
fn fenetre_large(banc: &Banc, nom: &str, format: Format) -> Fenetre {
    let fenetre = Fenetre::open_with(
        &banc.dossier.join("wayland-1"),
        nom,
        Taille::Bornee(200, 150),
        format,
    )
    .unwrap();
    wait_for("la fenêtre large est affichée", || {
        banc.state().fenetres.iter().any(|f| f.application == nom)
    });
    fenetre
}

/// True when every channel of this pixel is within this much of the one
/// expected: the rounding of an 8-bit channel, the way the card does it.
fn proche(lu: [u8; 3], attendu: [u8; 3], pres: u8) -> bool {
    lu.iter()
        .zip(attendu)
        .all(|(lu, attendu)| lu.abs_diff(attendu) <= pres)
}

/// A window written in ten bits: accepted, and its pixels carried as they
/// are — the same color the 8-bit window would show, no conversion asked
/// for and none made (AFF-6).
#[test]
fn a_ten_bit_window_is_accepted_and_shown() {
    let banc = Banc::new();
    let fenetre = fenetre_large(&banc, "dix", Format::DixBits);
    wait_for("la fenêtre dix bits se compose", || {
        rendus(&banc).composees > 0
    });
    sleep(Duration::from_millis(200));

    let image = banc.capture();
    let [x, y, largeur, hauteur] = banc.place("dix");
    let centre = image.pixel((x + largeur / 2) as u32, (y + hauteur / 2) as u32);
    assert!(
        proche(centre, FOND, 2),
        "les pixels dix bits dérivés : {centre:?} au lieu de {FOND:?}"
    );
    drop(fenetre);
}

/// The same window in half-float: accepted the same way, its pixels land
/// on the 8-bit image at their value (AFF-6).
#[test]
fn a_half_float_window_is_accepted_and_shown() {
    let banc = Banc::new();
    let _fenetre = fenetre_large(&banc, "flottant", Format::Flottant);
    wait_for("la fenêtre flottante se compose", || {
        rendus(&banc).composees > 0
    });
    sleep(Duration::from_millis(200));

    let image = banc.capture();
    let [x, y, largeur, hauteur] = banc.place("flottant");
    let centre = image.pixel((x + largeur / 2) as u32, (y + hauteur / 2) as u32);
    assert!(
        proche(centre, FOND, 2),
        "les pixels flottants dérivés : {centre:?} au lieu de {FOND:?}"
    );
}

/// The order of the ten bits the GLES path does not know (`Argb2101010`):
/// it is not served, the client is told so at its first buffer and dies
/// there, and Kinesis goes on composing — nothing falls, the way a faulty
/// client may cost nothing (QUA-3).
#[test]
fn an_impossible_format_is_refused_without_a_fall() {
    let banc = Banc::new();
    // A window that composes, beside the faulty one: its pixels stay the
    // proof that the session went on.
    let bonne = banc.tile("bonne");
    bonne.animer();
    wait_for("la bonne tuile se compose", || rendus(&banc).composees > 0);
    let avant = rendus(&banc).composees;

    let echec = Fenetre::open_with(
        &banc.dossier.join("wayland-1"),
        "mauvaise",
        Taille::Bornee(200, 150),
        Format::Argb2101010,
    );
    assert!(echec.is_err(), "le client au format impossible a survécu");
    wait_for("le refus dit", || banc.journal().contains("Argb2101010"));
    sleep(Duration::from_millis(300));
    assert!(
        rendus(&banc).composees > avant,
        "Kinesis ne compose plus après un format refusé"
    );
    // The tile beside it still shows its own colors: the refusal cost
    // nothing to the others.
    let image = banc.capture();
    let [x, y, largeur, hauteur] = banc.place("bonne");
    let centre = image.pixel((x + largeur / 2) as u32, (y + hauteur / 2) as u32);
    assert!(
        proche(centre, FOND, 2),
        "la tuile voisine dérivée après le refus : {centre:?}"
    );
}

/// The `cm` rule of the screen asks the HDR metadata: the wish is said in
/// the state, and stays one — the bench has no screen to carry it, the way
/// a vrr stays wanted and never armed there (AFF-5, AFF-6). `srgb` says
/// nothing.
#[test]
fn the_cm_rule_of_the_screen_asks_for_hdr() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.workspace_rule({ workspace = \"1\", cm = \"hdr\" })",
    );
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    let r = rendus(&banc);
    assert!(r.hdr_voulu, "la règle cm = hdr n'a pas porté");
    assert!(!r.hdr_arme, "l'HDR armé sans écran : le banc ne peut pas");
    assert_eq!(r.profondeur, 8);
    drop(banc);

    let banc = Banc::with_config(
        "1280x800",
        "hl.workspace_rule({ workspace = \"1\", cm = \"srgb\" })",
    );
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    assert!(!rendus(&banc).hdr_voulu, "la règle cm = srgb demande l'HDR");
}

/// The `bitdepth` rule of the screen asks ten bits per channel: the wish
/// is said in the state, the image of the bench stays 8-bit — no display
/// engine to take the wide format (AFF-6).
#[test]
fn the_bitdepth_rule_asks_for_ten_bits() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.workspace_rule({ workspace = \"1\", bitdepth = 10 })",
    );
    let _ = banc.tile("a");
    wait_for("la tuile se montre", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    let r = rendus(&banc);
    assert!(r.dix_bits_voulu, "la règle bitdepth = 10 n'a pas porté");
    assert_eq!(
        r.profondeur, 8,
        "l'image du banc en dix bits : il n'y a pas d'écran"
    );
}

/// `render.cm_auto_hdr` is taken: the configuration loads without fault,
/// and no window arms the HDR on its own — the claim the setting waits for
/// rides the color-management protocol, which no client can speak yet
/// (AFF-6, PARITE.md).
#[test]
fn cm_auto_hdr_is_taken_and_arms_nothing() {
    let banc = Banc::with_config("1280x800", "hl.config({ render = { cm_auto_hdr = 1 } })");
    let fenetre = banc.tile("a");
    fenetre.animer();
    wait_for("la tuile se compose", || rendus(&banc).composees > 0);
    sleep(Duration::from_millis(200));
    assert_eq!(
        banc.state().erreur,
        None,
        "le réglage render.cm_auto_hdr a été refusé"
    );
    assert!(
        !rendus(&banc).hdr_voulu,
        "l'HDR armé sans la déclaration d'aucun client"
    );
    assert!(!rendus(&banc).hdr_arme);
}
