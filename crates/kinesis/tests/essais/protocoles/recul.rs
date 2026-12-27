//! The semantic zoom of the plane (ZOO-1): every step says what it shows in
//! letters one can read, and one hundred is exactly the image of before.

use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster};

use super::reperes::ask;
use super::*;

const CONFIGURATION: &str = r#"
hl.config({ input = { follow_mouse = 0 } })
"#;

fn scale(banc: &Banc, niveau: &str) {
    assert_eq!(
        ask(banc, &format!("dispatch kinesis.dsp.scale({niveau})")),
        "ok"
    );
    wait_for("le plan est posé", || !banc.state().en_mouvement);
}

fn percent(banc: &Banc) -> i32 {
    (banc.state().recul * 100.0).round() as i32
}

/// Where this text stands on the image, letter for letter, light on dark:
/// the middle of it.
fn find(image: &Image, texte: &str) -> Option<(u32, u32)> {
    let (mut encre, mut vide) = (Vec::new(), Vec::new());
    let mut largeur = 0;
    for lettre in texte.chars() {
        let dessin = get_raster(lettre, FontWeight::Regular, RasterHeight::Size16)?;
        for (y, ligne) in dessin.rows().enumerate() {
            for (x, force) in ligne.iter().enumerate() {
                let point = (largeur + x as u32, y as u32);
                match force {
                    230.. => encre.push(point),
                    0 => vide.push(point),
                    _ => {}
                }
            }
        }
        largeur += dessin.width() as u32;
    }
    let clair = |x, y| image.pixel(x, y).iter().all(|c| *c > 170);
    let sombre = |x, y| image.pixel(x, y).iter().all(|c| *c < 120);
    for y in 0..800 - 16 {
        for x in 0..1280 - largeur {
            if encre.iter().all(|(dx, dy)| clair(x + dx, y + dy))
                && vide.iter().all(|(dx, dy)| sombre(x + dx, y + dy))
            {
                return Some((x + largeur / 2, y + 8));
            }
        }
    }
    None
}

#[test]
fn every_step_can_be_read_and_one_hundred_is_sharp() {
    let banc = Banc::with_config("1280x800", CONFIGURATION);
    let _un = banc.tile("premier");
    assert_eq!(ask(&banc, "dispatch hl.dsp.focus({ workspace = 2 })"), "ok");
    let _deux = [banc.tile("second"), banc.tile("troisieme")];
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    let photo = || {
        banc.capture();
        std::fs::read(banc.dossier.join("capture.png")).unwrap()
    };
    let nette = photo();
    for (niveau, lisibles) in [
        (75, &["2"][..]),
        (50, &["2", "second", "troisieme"]),
        (25, &["1", "2", "premier", "second", "troisieme"]),
        (10, &["1", "2", "premier", "troisi."]),
    ] {
        scale(&banc, "\"out\"");
        assert_eq!(percent(&banc), niveau);
        let image = banc.capture();
        for texte in lisibles {
            assert!(
                find(&image, texte).is_some(),
                "« {texte} » ne se lit pas à {niveau} %"
            );
        }
    }
    for niveau in [25, 50, 75, 100] {
        scale(&banc, "\"in\"");
        assert_eq!(percent(&banc), niveau);
    }
    assert!(photo() == nette, "le retour à 100 % n'est pas net");
    scale(&banc, "\"in\"");
    assert_eq!(percent(&banc), 150);
    assert!(photo() != nette);
    scale(&banc, "100");
    assert!(photo() == nette, "le retour de 150 % n'est pas net");
}

/// What the mouse touches is what it is over, at any step; from far away, a
/// click goes there.
#[test]
fn the_mouse_touches_what_it_sees() {
    let banc = Banc::with_config("1280x800", CONFIGURATION);
    let _un = banc.tile("premier");
    assert_eq!(ask(&banc, "dispatch hl.dsp.focus({ workspace = 2 })"), "ok");
    let _deux = [banc.tile("second"), banc.tile("troisieme")];
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    let click = |x: f64, y: f64| {
        banc.move_mouse(x, y);
        banc.button(272, true);
        banc.button(272, false);
    };

    // At 75 %, the two tiles share the middle of the screen; the click goes
    // in the window, and the level stays.
    scale(&banc, "75");
    click(600.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("second"));
    click(680.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("troisieme"));
    click(190.0, 400.0);
    assert_eq!(banc.active().as_deref(), Some("second"));
    assert_eq!(percent(&banc), 75);

    // From far away, on the title of the window of the other screen.
    scale(&banc, "25");
    let (x, y) = find(&banc.capture(), "premier").expect("le titre se lit");
    click(x.into(), y.into());
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    assert_eq!(banc.active().as_deref(), Some("premier"));
    assert_eq!((percent(&banc), banc.state().numero), (100, 1));
}

/// Closer than the screen can show, the corner under the mouse is the one
/// of the view; and a bar never changes size.
#[test]
fn closer_the_view_follows_the_mouse_and_the_bars_stay() {
    let banc = Banc::with_config("1280x800", CONFIGURATION);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.layer(40, [200, 40, 40]);
    let _tuile = banc.tile("essai");
    let avant = banc.capture();
    let barre = |image: &Image| {
        (0..800)
            .filter(|y| image.pixel(640, *y) == [200, 40, 40])
            .count()
    };
    assert_eq!(barre(&avant), 40);
    for niveau in ["50", "150"] {
        scale(&banc, niveau);
        assert_eq!(barre(&banc.capture()), 40, "à {niveau} %");
    }
    let [x, y, largeur, hauteur] = banc.place("essai");
    let (droite, bas) = (x + largeur, y + hauteur);
    // The last pixels of the window under the mouse, one and a half as
    // large.
    banc.move_mouse(f64::from(droite - 4), f64::from(bas - 4));
    let image = banc.capture();
    let (droite, bas) = (droite as u32, bas as u32);
    let proche = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 16);
    assert!(proche(
        image.pixel(droite - 4, bas - 4),
        avant.pixel(droite - 4, bas - 4)
    ));
    // And its border is one and a half as thick.
    let bord = |image: &Image| {
        (droite - 40..droite + 20)
            .filter(|x| proche(image.pixel(*x, bas - 40), avant.pixel(droite - 4, bas - 4)))
            .count()
    };
    let (large, mince) = (bord(&image), bord(&avant));
    assert!(large > mince, "bord de {large} pixels contre {mince}");
}

/// The atlas (ZOO-2): every screen at once, alive, and a window carried by
/// hand to another one, or to a free place.
#[test]
fn the_atlas_moves_a_window_to_another_screen() {
    let banc = Banc::with_config("1280x800", CONFIGURATION);
    let un = banc.tile("premier");
    assert_eq!(ask(&banc, "dispatch hl.dsp.focus({ workspace = 2 })"), "ok");
    let _deux = banc.tile("second");
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    let atlas = || {
        assert_eq!(ask(&banc, "dispatch kinesis.dsp.atlas()"), "ok");
        wait_for("le plan est posé", || !banc.state().en_mouvement);
    };
    let ou = |texte: &str| {
        let (x, y) = find(&banc.capture(), texte).unwrap_or_else(|| panic!("« {texte} »"));
        (f64::from(x), f64::from(y))
    };
    atlas();
    assert!(percent(&banc) <= 50);
    let (premier, second) = (ou("premier"), ou("second"));
    ou("1");
    ou("2");

    // Alive: a client of the other screen draws at its rhythm.
    un.animer();
    let images = un.images_vues(Duration::from_millis(500)).len();
    assert!(images > 5, "{images} images");
    // Carried, it follows the hand; released, it lives there.
    banc.move_mouse(premier.0, premier.1);
    banc.button(272, true);
    banc.move_mouse(premier.0 + 60.0, premier.1 + 40.0);
    let en_main = ou("premier");
    assert!((en_main.0 - premier.0 - 60.0).abs() <= 2.0, "{en_main:?}");
    assert!((en_main.1 - premier.1 - 40.0).abs() <= 2.0, "{en_main:?}");
    banc.move_mouse(second.0, second.1);
    banc.button(272, false);
    wait_for("le plan est posé", || !banc.state().en_mouvement);
    let [x, ..] = banc.place("premier");
    assert!((1400..2680).contains(&x), "{x}");
    assert!(percent(&banc) <= 50, "l'atlas s'est fermé");

    // Below, nothing: a screen is born there.
    let (depuis, pas) = (ou("premier"), 920.0 * f64::from(banc.state().recul as f32));
    banc.move_mouse(depuis.0, depuis.1);
    banc.button(272, true);
    banc.move_mouse(depuis.0, depuis.1 + pas / 2.0);
    banc.move_mouse(depuis.0, depuis.1 + pas);
    banc.button(272, false);
    wait_for("le plan est posé", || !banc.state().en_mouvement);
    let [x, y, ..] = banc.place("premier");
    assert!((1400..2680).contains(&x) && y > 800, "{x} {y}");

    // A plain click goes there, and closes the atlas.
    let (x, y) = ou("premier");
    banc.move_mouse(x, y);
    banc.button(272, true);
    banc.button(272, false);
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    assert_eq!(percent(&banc), 100);
    assert_eq!(banc.active().as_deref(), Some("premier"));
    assert_eq!(banc.state().camera, (1400.0, 920.0));
}
