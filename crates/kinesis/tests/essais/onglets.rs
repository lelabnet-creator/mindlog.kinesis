//! The strip of tabs of a group (REN-2 bis): the titles of the members in
//! their cells, the indicator of the visible one, the client beginning
//! under the band with its corners cut, and the click that shows the tab
//! taken — nothing lost along the way.
//!
//! The rule is the pixel copy of the bar of Hyprland (`group:groupbar`),
//! which the core draws with no plugin loaded — measured at the oracle
//! (Hyprland 0.57.2): a band of 21 logical pixels at the top of the tile,
//! one equal cell per member with the title centered in it, and the
//! indicator of 3 pixels at the bottom of the band telling the visible one,
//! yellow (`col.active`, alpha 0x66) against gray (`col.inactive`). The
//! band paints no background: the background shows through it, and through
//! the arcs the corners of the client cut at their top, the way they do at
//! the oracle. The essai judges it to us alone: the bench carries the strip
//! on whatever the settings make of the title bands (REN-2), and the duel
//! of the oracle does not read pixels.
//!
//! The bench lays a flat black background under it all: the blend of the
//! indicator (its alpha is 0x66) reads exactly, the way the decor essai
//! lays its own flat one.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, wait_for};

/// The settings of the bench, with the corners rounded: the arcs the client
/// cuts at its top, under the band, are part of what the oracle shows
/// (REN-2 bis), and the flat black background lets the blends read.
fn banc_onglets() -> Banc {
    let base = include_str!("../../../../kinesis.lua");
    let base = base
        .replace("rounding = 0,", "rounding = 8,")
        .replace("top = \"#101214\"", "top = \"#000000\"")
        .replace("bottom = \"#0a0c0e\"", "bottom = \"#000000\"")
        .replace("far_dots = \"#0e1214\"", "far_dots = \"#000000\"")
        .replace("near_dots = \"#181c1f\"", "near_dots = \"#000000\"")
        .replace("outline_strength = 0.30", "outline_strength = 0.0");
    Banc::with_config("1280x800", &base)
}

/// Opens a tiled window: it takes the size it is given.
fn tuilee(banc: &Banc, nom: &str) -> Fenetre {
    let fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        nom,
        Taille::Suivie(400, 300),
    )
    .unwrap();
    attendue(banc, nom);
    fenetre
}

/// The same, drawing the checkerboard: its field is told apart from the
/// plain one's at the pixel.
fn tuilee_damier(banc: &Banc, nom: &str) -> Fenetre {
    let fenetre = Fenetre::open_patterned(
        &banc.dossier.join("wayland-1"),
        nom,
        Taille::Suivie(400, 300),
    )
    .unwrap();
    attendue(banc, nom);
    fenetre
}

/// Waits for the tiled window to be placed.
fn attendue(banc: &Banc, nom: &str) {
    wait_for("la fenêtre est posée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == nom && f.etat == kinesis_ipc::EtatFenetre::Rangee)
    });
}

/// Kinesis's request socket, as `hyprctl` uses it.
struct Instance(PathBuf);

impl Instance {
    fn from_kinesis(dossier: &Path) -> Self {
        let mut instances = fs::read_dir(dossier.join("hypr")).unwrap().flatten();
        let instance = instances
            .find(|instance| {
                instance
                    .file_name()
                    .to_string_lossy()
                    .starts_with("kinesis")
            })
            .unwrap();
        Self(instance.path())
    }

    fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// The classes of the windows still there, in their order.
    fn classes(&self) -> Vec<String> {
        let reponse = self.request("j/clients");
        let fenetres: serde_json::Value = serde_json::from_str(&reponse).unwrap();
        fenetres
            .as_array()
            .unwrap()
            .iter()
            .filter(|fenetre| fenetre["mapped"].as_bool().unwrap_or(false))
            .map(|fenetre| fenetre["class"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    fn ouvre(&self, quoi: &str) {
        assert_eq!(
            self.request(&format!("dispatch {quoi}")),
            "ok",
            "{quoi} refuse"
        );
    }
}

/// The colors of the clients of the bench (banc): the plain one draws a
/// blue field with an orange rim, the patterned one a checkerboard.
const CLIENT: [u8; 3] = [0x20, 0x60, 0xa0];
const LICE: [u8; 3] = [0xff, 0xa0, 0x40];
const MOTIF: [u8; 3] = [0x90, 0x30, 0x20];
const MOTIF_AUTRE: [u8; 3] = [0xf0, 0xd0, 0x60];

/// The height of the band of tabs (REN-2 bis): the one the oracle takes.
const BANDE: i32 = 21;
/// The indicator: 3 pixels at the bottom of the band, above a gap of 2 the
/// band keeps below it, with one pixel kept clear on each side of a cell.
const INDICATEUR: i32 = 3;
const SOUS_INDICATEUR: i32 = 2;

/// The blend of the indicator over the flat black of the bench: its alpha
/// is 0x66, the yellow of the active tab and the olive of the others, the
/// defaults of the bar of Hyprland (`col.active`, `col.inactive`) — the
/// color times the 0.4 of the alpha, the black behind it.
const ACTIF: [u8; 3] = [102, 102, 0];
const INACTIF: [u8; 3] = [48, 48, 0];

/// Two pixels stand for the same one when none of their channels drifts by
/// more than this.
fn proche(a: [u8; 3], b: [u8; 3], tolerance: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| i32::from(*a).abs_diff(i32::from(b)) as i32 <= tolerance)
}

/// Keeps the capture beside the temporary files, to look at it when an
/// assertion fails, the way the barres essai keeps its own.
fn garder(image: &crate::banc::Image) {
    let chemin = std::env::temp_dir().join("kinesis-onglets.png");
    let mut sortie = std::io::Cursor::new(Vec::new());
    let mut ecrivain = png::Encoder::new(&mut sortie, image.largeur, image.hauteur);
    ecrivain.set_color(png::ColorType::Rgba);
    ecrivain.set_depth(png::BitDepth::Eight);
    {
        let mut entete = ecrivain.write_header().unwrap();
        entete.write_image_data(&image.pixels).unwrap();
    }
    std::fs::write(&chemin, sortie.into_inner()).unwrap();
}

/// The client box of the group: both members tell it, the band lies right
/// above it.
fn tuile(banc: &Banc) -> [i32; 4] {
    let fenetres = banc.state().fenetres;
    let a = fenetres
        .iter()
        .find(|f| f.application == "a")
        .unwrap_or_else(|| panic!("pas de fenêtre a : {fenetres:?}"));
    let b = fenetres
        .iter()
        .find(|f| f.application == "b")
        .unwrap_or_else(|| panic!("pas de fenêtre b : {fenetres:?}"));
    assert_eq!(a.position, b.position, "même tuile pour les deux membres");
    assert_eq!(a.taille, b.taille, "même tuile pour les deux membres");
    [a.position.0, a.position.1, a.taille.0, a.taille.1]
}

/// A press and its release, at this point of the view.
fn clic(banc: &Banc, x: f64, y: f64) {
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    banc.button(0x110, false);
}

/// The center of a cell of the strip: the rank counted from the left.
fn centre_cellule(t: [i32; 4], rang: usize, nombre: usize) -> (f64, f64) {
    let x = t[0] + (t[2] * (2 * rang as i32 + 1)) / (2 * nombre as i32);
    (f64::from(x), f64::from(t[1] - BANDE / 2))
}

/// The strip of the indicator, at the bottom of the band of this cell.
fn indicateur(t: [i32; 4], rang: usize, nombre: usize) -> [i32; 4] {
    let debut = t[0] + (t[2] * rang as i32) / nombre as i32;
    let fin = t[0] + (t[2] * (rang as i32 + 1)) / nombre as i32;
    [
        debut + 1,
        t[1] - SOUS_INDICATEUR - INDICATEUR,
        fin - debut - 2,
        INDICATEUR,
    ]
}

/// Opens two windows and tabs them: one tile, a visible, b behind it — the
/// way the groups essai makes its own. The windows live as long as the
/// vector: dropped, a client closes its window.
fn groupe(banc: &Banc) -> (Instance, Vec<Fenetre>) {
    let kinesis = Instance::from_kinesis(&banc.dossier);
    let a = tuilee(banc, "a");
    let b = tuilee_damier(banc, "b");
    wait_for("les fenêtres", || kinesis.classes().len() == 2);
    kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
    kinesis.ouvre("hl.dsp.group.toggle()");
    kinesis.ouvre("hl.dsp.focus({ direction = \"right\" })");
    kinesis.ouvre("hl.dsp.window.move({ into_group = \"left\" })");
    // b came last: it is the visible tab, a waits behind it.
    wait_for("le groupe tient ses deux membres", || {
        let fenetres = banc.state().fenetres;
        fenetres.len() == 2
            && fenetres
                .iter()
                .all(|f| f.application == "a" || f.application == "b")
            && banc.active().as_deref() == Some("b")
    });
    (kinesis, vec![a, b])
}

/// The band carries the titles of both members and the indicator of the
/// visible one, paints no background, and the client begins under it, its
/// corners cut as usual.
#[test]
fn la_bande_des_onglets_se_rend() {
    let banc = banc_onglets();
    let _a = tuilee(&banc, "a");
    // The tile of a, alone — the group, one occupant, keeps the same one:
    // the strip of tabs takes its top when the group stands.
    let [x, y, l, h] = banc.place("a");
    let _b = tuilee_damier(&banc, "b");
    let kinesis = Instance::from_kinesis(&banc.dossier);
    kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
    kinesis.ouvre("hl.dsp.group.toggle()");
    kinesis.ouvre("hl.dsp.focus({ direction = \"right\" })");
    kinesis.ouvre("hl.dsp.window.move({ into_group = \"left\" })");
    wait_for("le groupe tient ses deux membres", || {
        let fenetres = banc.state().fenetres;
        fenetres.len() == 2 && banc.active().as_deref() == Some("b")
    });
    let t = tuile(&banc);
    // The client begins under the band of 21: the tile gave its whole
    // height; the group gives all but the band.
    assert_eq!(
        (t[0], t[1], t[2], t[3]),
        (x, y + BANDE, l, h - BANDE),
        "la bande prend le haut de la tuile : {t:?} contre la tuile d'avant"
    );

    // The tiles change together, once b has drawn its new size (DISP-4).
    wait_for("le groupe est en place", || !banc.state().en_attente);
    banc.move_mouse(f64::from(t[0] + t[2] / 2), f64::from(t[1] + t[3] / 2));
    let image = banc.capture();
    garder(&image);
    let haut_bande = t[1] - BANDE;
    // No background painted: the flat black of the bench shows through the
    // band, away from the titles and the indicator.
    let vide = image.pixel((t[0] + t[2] / 8) as u32, (haut_bande + BANDE / 2) as u32);
    assert!(
        proche(vide, [0, 0, 0], 4),
        "la bande montre {vide:?}, le fond noir y attendu — un fond se peint ?"
    );
    // The title of each member, centered in its cell: the glyphs of the
    // bitmap font, clear on the black.
    let titre_vu = |rang: usize| {
        let debut = t[0] + (t[2] * rang as i32) / 2;
        let fin = t[0] + (t[2] * (rang as i32 + 1)) / 2;
        let mut clairs = 0;
        for yy in (haut_bande + 2)..(t[1] - INDICATEUR) {
            for xx in debut..fin {
                if image.pixel(xx as u32, yy as u32).iter().all(|c| *c > 150) {
                    clairs += 1;
                }
            }
        }
        clairs
    };
    assert!(
        titre_vu(0) > 5,
        "le titre de a ne se voit pas dans sa cellule"
    );
    assert!(
        titre_vu(1) > 5,
        "le titre de b ne se voit pas dans sa cellule"
    );
    // The indicator: the yellow of the visible tab (b, cell 1) against the
    // gray of the one waiting (a, cell 0), read at the pixel.
    let (ix, iy) = {
        let i = indicateur(t, 0, 2);
        (i[0] + i[2] / 2, i[1] + i[3] / 2)
    };
    let vu = image.pixel(ix as u32, iy as u32);
    assert!(
        proche(vu, INACTIF, 4),
        "l'indicateur de a (en attente) montre {vu:?}, l'olive {INACTIF:?} attendu"
    );
    let (ix, iy) = {
        let i = indicateur(t, 1, 2);
        (i[0] + i[2] / 2, i[1] + i[3] / 2)
    };
    let vu = image.pixel(ix as u32, iy as u32);
    assert!(
        proche(vu, ACTIF, 4),
        "l'indicateur de b (visible) montre {vu:?}, le jaune {ACTIF:?} attendu"
    );
    // The corners of the client cut as usual, arcs at the top too, the way
    // the oracle cuts them under its own bar: the checkerboard of b (the
    // visible one) begins at the arc, not before it.
    let vu = image.pixel((t[0] + 1) as u32, (t[1] + 1) as u32);
    assert!(
        proche(vu, [0, 0, 0], 12),
        "le coin du client montre {vu:?}, l'arc y attendu"
    );
    let vu = image.pixel((t[0] + 10) as u32, (t[1] + 2) as u32);
    assert!(
        proche(vu, MOTIF, 10) || proche(vu, MOTIF_AUTRE, 10),
        "le haut du client montre {vu:?}, le damier de b attendu"
    );
}

/// A click on the tab of the one waiting shows it: the field changes, the
/// keyboard goes with it, the indicator follows — and nothing is lost.
#[test]
fn le_clic_sur_un_ongle_montre_son_membre() {
    let banc = banc_onglets();
    let (kinesis, _fenetres) = groupe(&banc);
    let t = tuile(&banc);

    // The click on the tab of a, the one waiting: a takes the tile and the
    // keyboard. The capture waits for the client itself: shown again, a
    // redraws at the size of the tile, a frame or two later.
    let (x, y) = centre_cellule(t, 0, 2);
    clic(&banc, x, y);
    wait_for("a est montré par son onglet", || {
        banc.active().as_deref() == Some("a")
    });
    // The mouse away from the band, for the capture.
    banc.move_mouse(f64::from(t[0] + t[2] / 2), f64::from(t[1] + t[3] / 2));
    let mut image = banc.capture();
    wait_for("le champ de a dessiné sous la bande", || {
        image = banc.capture();
        proche(
            image.pixel((t[0] + t[2] / 2) as u32, (t[1] + t[3] / 2) as u32),
            CLIENT,
            8,
        )
    });
    garder(&image);
    // The client of a begins under the band: its rim at the top, then its
    // field.
    let vu = image.pixel((t[0] + 10) as u32, (t[1] + 2) as u32);
    assert!(
        proche(vu, LICE, 14),
        "la lice de a montre {vu:?}, {LICE:?} attendu"
    );
    let vu = image.pixel((t[0] + 10) as u32, (t[1] + 8) as u32);
    assert!(
        proche(vu, CLIENT, 8),
        "le champ de a montre {vu:?}, {CLIENT:?} attendu"
    );
    // The indicator flipped: the yellow under a's cell now, the gray under
    // b's.
    let (ix, iy) = {
        let i = indicateur(t, 0, 2);
        (i[0] + i[2] / 2, i[1] + i[3] / 2)
    };
    let vu = image.pixel(ix as u32, iy as u32);
    assert!(
        proche(vu, ACTIF, 4),
        "l'indicateur de a (visible) montre {vu:?}, le jaune {ACTIF:?} attendu"
    );
    let (ix, iy) = {
        let i = indicateur(t, 1, 2);
        (i[0] + i[2] / 2, i[1] + i[3] / 2)
    };
    let vu = image.pixel(ix as u32, iy as u32);
    assert!(
        proche(vu, INACTIF, 4),
        "l'indicateur de b (en attente) montre {vu:?}, l'olive {INACTIF:?} attendu"
    );

    // The click on the tab of b, back: the checkerboard shows again, the
    // keyboard follows, and both members still tell the same tile.
    let (x, y) = centre_cellule(t, 1, 2);
    clic(&banc, x, y);
    wait_for("b est montré par son onglet", || {
        banc.active().as_deref() == Some("b")
    });
    banc.move_mouse(f64::from(t[0] + t[2] / 2), f64::from(t[1] + t[3] / 2));
    let mut image = banc.capture();
    wait_for("le champ de b dessiné sous la bande", || {
        image = banc.capture();
        let vu = image.pixel((t[0] + t[2] / 2) as u32, (t[1] + t[3] / 2) as u32);
        proche(vu, MOTIF, 10) || proche(vu, MOTIF_AUTRE, 10)
    });
    assert_eq!(tuile(&banc), t, "la tuile n'a pas bougé");
    assert_eq!(
        kinesis.classes(),
        ["a", "b"],
        "rien n'est perdu au fil des clics"
    );
    // The visible tab does not move: a click on its own cell does nothing.
    let (x, y) = centre_cellule(t, 1, 2);
    clic(&banc, x, y);
    wait_for("b reste montré", || banc.active().as_deref() == Some("b"));
    assert_eq!(kinesis.classes(), ["a", "b"], "rien n'est perdu");
}
