//! The sharp zoom (DRI-2): the lens of the accessibility stands at the
//! scales under one as well, and samples at the nearest pixel on both
//! senses of the drawing — the stretch above one, the shrinking under it.
//!
//! The verdicts, side by side:
//!
//! - at 50 %, the whole frame is drawn again smaller, held about the
//!   pointer, and every pixel of it that shows the window is exactly one
//!   pixel of the view — compared against the capture of the same scene at
//!   one, and no blend is left anywhere in it to speak of: two pixels of
//!   the view share each pixel of the screen, one of them is taken whole.
//!   A blend would smear the two into one — a checkerboard in squares of
//!   two pixels would read as a flat grey, and the spread of its colors
//!   would fall to nothing; the checkerboard kept whole holds a spread
//!   that no mush reaches;
//! - the walk: the steps under one are walked down like the others — 150,
//!   75, 50, closed — and passed over going up: from the closed lens, the
//!   first step is the first above one. The point the pointer stands on
//!   stays under it at every level.

use crate::banc::{Banc, Image, wait_for};
use kinesis_banc::{Fenetre, Taille};

/// The evdev code of the keys the essais play.
const Z: u32 = 44;
const MAJ: u32 = 42;

/// Above this row of the frame, the essais read nothing: the notice of the
/// level is drawn there — inside the frame, shrunk with it at the dezoom.
const BANDEAU: i32 = 64;

/// The two colors the checkered window draws, in squares of two pixels: a
/// blend at half the scale would flatten every two-by-two of them into one
/// grey — the average, on which the spread of the region falls to nothing.
const CASE: [u8; 3] = [0x90, 0x30, 0x20];
const CASE_AUTRE: [u8; 3] = [0xf0, 0xd0, 0x60];

/// The plain configuration of the bench, the borders and the shadows off,
/// and the steps of the lens told with the two of the dezoom.
fn kinesis_lua() -> String {
    format!(
        "{}\nhl.config({{ general = {{ border_size = 0 }} }})\n\
         hl.config({{ decoration = {{ shadow = {{ enabled = false }} }} }})\n\
         kinesis.config({{ zoom = {{ etapes = {{ 50, 75, 150, 200, 300 }} }} }})",
        include_str!("../../../../kinesis.lua")
    )
}

/// The level of the lens, read on the IPC state.
fn lentille(banc: &Banc) -> f64 {
    banc.state().zoom
}

/// Where the reduced frame sits on the screen of the 1280×800 bench, at
/// this factor under one, the pointer standing at the center: the same
/// computation the compositor does, written here apart. `(x, y)` is the
/// corner of the drawn frame, `(w, h)` the size it takes.
fn place_reduit(facteur: f64) -> (i32, i32, i32, i32) {
    let (largeur, hauteur) = (1280.0, 800.0);
    let (ancre_x, ancre_y) = (640.0, 400.0);
    (
        (ancre_x * (1.0 - facteur)).round() as i32,
        (ancre_y * (1.0 - facteur)).round() as i32,
        (largeur * facteur).round() as i32,
        (hauteur * facteur).round() as i32,
    )
}

/// The pixel of the view a pixel of the drawn frame carries, at half: the
/// nearest sampling reads the view at the center of each pixel of the
/// screen, and at half that center falls on the very line between two
/// pixels of the view — the one nearer the corner is taken, the even one.
/// The same rule the compositor lives by, written here apart.
fn texel_a_moitie(s: i32, origine: i32) -> u32 {
    ((s - origine) * 2) as u32
}

/// The spread of one channel of these pixels: how far its values stand
/// apart around their mean. The checkerboard kept whole holds its two
/// colors; a blend flattened to one grey holds none, and the spread falls
/// to nothing.
fn ecart_type(image: &Image, boite: (u32, u32, u32, u32), canal: usize) -> f64 {
    let (x0, y0, x1, y1) = boite;
    let mut somme = 0.0;
    let mut carres = 0.0;
    let mut nombre = 0.0;
    for y in y0..y1 {
        for x in x0..x1 {
            let valeur = f64::from(image.pixel(x, y)[canal]);
            somme += valeur;
            carres += valeur * valeur;
            nombre += 1.0;
        }
    }
    let moyenne = somme / nombre;
    (carres / nombre - moyenne * moyenne).sqrt()
}

/// The square of the screen where the checkered window shows at this
/// factor: its interior mapped onto the drawn frame, held in a little, so
/// the uncertainty of the rounding keeps every pixel judged inside the
/// checkerboard alone. Under the bandeau: the notice of the level is drawn
/// in the frame — over the window — and shrinks with it.
fn boite_du_damier(banc: &Banc, facteur: f64) -> (u32, u32, u32, u32) {
    let [wx, wy, ww, wh] = banc.place("damier");
    let (ox, oy, _, _) = place_reduit(facteur);
    // A little held in: the window's rim of tiles is none, but the
    // rounding of the mapping is worth two pixels of margin.
    let marge = 16;
    let (vue_x0, vue_x1) = (f64::from(wx + marge), f64::from(wx + ww - marge));
    let vue_y0 = f64::from((wy + marge).max(BANDEAU + 8));
    let vue_y1 = f64::from(wy + wh - marge);
    // A point of the view lands on the screen at the same share of the
    // drawn frame; rounding out on both ends keeps the box inside.
    let x0 = (f64::from(ox) + vue_x0 * facteur).ceil() as i32;
    let x1 = (f64::from(ox) + vue_x1 * facteur).floor() as i32;
    let y0 = (f64::from(oy) + vue_y0 * facteur).ceil() as i32;
    let y1 = (f64::from(oy) + vue_y1 * facteur).floor() as i32;
    (
        u32::try_from(x0).unwrap(),
        u32::try_from(y0).unwrap(),
        u32::try_from(x1).unwrap(),
        u32::try_from(y1).unwrap(),
    )
}

/// What the capture of the reduced frame must hold: the checkerboard whole
/// inside the drawn frame — its two colors, and a spread of them no blend
/// reaches.
fn juge_la_reduite(banc: &Banc, reduite: &Image, facteur: f64, nom: &str) {
    // The checkerboard, whole: its two colors are the only ones of its
    // region — no grey of a blend between them — and the spread of the
    // region stands. The nearest sampling keeps a pixel whole where the
    // blend of the dezoom would smear two of the view into one: a
    // checkerboard in squares of two pixels would read as a flat grey,
    // here the average of the two colors, and the spread would fall under
    // two levels. At half, the squares are of one pixel: a checkerboard
    // still.
    let boite = boite_du_damier(banc, facteur);
    let mut entieres = 0;
    for y in boite.1..boite.3 {
        for x in boite.0..boite.2 {
            let pixel = reduite.pixel(x, y);
            assert!(
                pixel == CASE || pixel == CASE_AUTRE,
                "à {nom}, un pixel du damier est mélangé : {pixel:?} au point {x}×{y}"
            );
            if pixel == CASE {
                entieres += 1;
            }
        }
    }
    // Both colors are there: the pattern did not fall on one of them by
    // the choice of the sampling.
    let total = u64::from(boite.2 - boite.0) * u64::from(boite.3 - boite.1);
    assert!(
        u64::try_from(entieres).unwrap() < total,
        "à {nom}, le damier est tombé sur une seule couleur"
    );
    for canal in 0..3 {
        let ecart = ecart_type(reduite, boite, canal);
        assert!(
            ecart >= 15.0,
            "à {nom}, le damier est aplati : écart-type {ecart} au canal {canal}"
        );
    }
}

/// The criterion of the sharp zoom (DRI-2): a capture at 50 % of a still
/// window reads without a blur — at the pixel.
#[test]
fn the_frame_drawn_at_half_reads_at_the_pixel() {
    let banc = Banc::with_config("1280x800", &kinesis_lua());
    let _damier = Fenetre::open_checkered(
        &banc.dossier.join("wayland-1"),
        "damier",
        Taille::Suivie(400, 300),
    )
    .unwrap();
    wait_for("la fenêtre est affichée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "damier")
    });
    // The pointer at the center: the lens holds it there at every level.
    banc.move_mouse(640.0, 400.0);
    let a_un = banc.capture();
    // The checkerboard at one: pure colors, the pattern the dezoom will be
    // judged on.
    let boite = boite_du_damier(&banc, 1.0);
    for y in boite.1..boite.3 {
        for x in boite.0..boite.2 {
            let pixel = a_un.pixel(x, y);
            assert!(
                pixel == CASE || pixel == CASE_AUTRE,
                "le damier n'est pas entier à l'ouverture : {pixel:?}"
            );
        }
    }

    // Up to 150, then the walk down goes through the dezoom: 75, then 50.
    banc.alt(&[Z]);
    wait_for("la loupe à 150", || lentille(&banc) == 1.5);
    banc.press_keys(&[56, MAJ, Z]);
    wait_for("la loupe à 75", || lentille(&banc) == 0.75);
    let a_trois_quarts = banc.capture();
    juge_la_reduite(&banc, &a_trois_quarts, 0.75, "75 %");

    banc.press_keys(&[56, MAJ, Z]);
    wait_for("la loupe à 50", || lentille(&banc) == 0.5);
    let a_moitie = banc.capture();
    juge_la_reduite(&banc, &a_moitie, 0.5, "50 %");

    // At half, the identity of the pixels of the window: every pixel of the
    // drawn frame that shows the window carries exactly the pixel of the
    // view the nearest sampling reads — the one at twice the distance of
    // the corner. No blend anywhere: where a smear would put the average of
    // two, here stands one of them, whole. The window alone is judged: the
    // drawn dots of the background are a hair softer in the lens frame than
    // in the plain view — the antialiasing of their shader — and are not
    // the ticket's object; the rows under the bandeau are left out too: the
    // notice of the level is drawn over the window there, in the reduced
    // frame, and was not in `a_un`.
    let (ox, oy, _, _) = place_reduit(0.5);
    let boite = boite_du_damier(&banc, 0.5);
    for t in boite.1..boite.3 {
        for s in boite.0..boite.2 {
            let vu = a_un.pixel(texel_a_moitie(s as i32, ox), texel_a_moitie(t as i32, oy));
            assert_eq!(
                a_moitie.pixel(s, t),
                vu,
                "au point {s}×{t}, la vue {}×{} est attendue",
                texel_a_moitie(s as i32, ox),
                texel_a_moitie(t as i32, oy)
            );
        }
    }

    // The point under the pointer did not move: the reduced frame is held
    // so the pointer keeps its point.
    assert_eq!(
        a_moitie.pixel(640, 400),
        a_un.pixel(640, 400),
        "le point sous le pointeur a bougé à 50 %"
    );

    // One step down again: the lens closes — under the last step of the
    // dezoom, nothing stands — and the view is back, whole. The notice of
    // the closing is given its two seconds before the judge: it is drawn
    // over the plain view, and the judge reads the view alone.
    banc.press_keys(&[56, MAJ, Z]);
    wait_for("la loupe fermée", || lentille(&banc) == 1.0);
    std::thread::sleep(std::time::Duration::from_millis(2200));
    let a_fin = banc.capture();
    assert_eq!(
        a_fin.pixel(640, 400),
        a_un.pixel(640, 400),
        "la vue n'est pas revenue à ce qu'elle était"
    );
    let boite = boite_du_damier(&banc, 1.0);
    for y in boite.1..boite.3 {
        for x in boite.0..boite.2 {
            assert_eq!(
                a_fin.pixel(x, y),
                a_un.pixel(x, y),
                "la vue fermée ne se superpose pas à l'ouverture"
            );
        }
    }
}

/// The walk of the steps: the ones under one are walked down like the
/// others, and passed over going up — from the closed lens, the first step
/// is the first above one, not the first of the dezoom.
#[test]
fn the_lens_walks_through_the_dezoom_and_skips_it_upward() {
    let banc = Banc::with_config("1280x800", &kinesis_lua());
    assert_eq!(lentille(&banc), 1.0);
    // Upward: 150 at once, not 50.
    banc.alt(&[Z]);
    wait_for("la loupe à 150", || lentille(&banc) == 1.5);
    // Down, the walk goes through them: 75, 50, then closed — under the
    // last step of the dezoom, the lens closes.
    for voulu in [0.75, 0.5, 1.0] {
        banc.press_keys(&[56, MAJ, Z]);
        wait_for("l'étape en moins", || lentille(&banc) == voulu);
    }
    // From closed, up again: the dezoom steps are passed over.
    banc.alt(&[Z]);
    wait_for("la loupe à 150", || lentille(&banc) == 1.5);
}
