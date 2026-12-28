//! The text Kinesis writes itself, read back from the image: a sign the
//! built-in font lacks shows as itself, and an unknown one never as a
//! question (QUO-29).

use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster};

use crate::banc::{Banc, Image, wait_for};
use crate::protocoles::reperes::ask;

const LARGEUR: usize = 7;
const HAUTEUR: usize = 16;

/// The drawing of a letter at the smallest size, row after row.
fn letter(lettre: char) -> &'static [u8] {
    if let Some(dessin) = get_raster(lettre, FontWeight::Regular, RasterHeight::Size16) {
        return dessin.pixels();
    }
    let signes = include_str!("../../polices/signes.txt").trim_end().chars();
    let rang = signes.clone().position(|signe| signe == lettre);
    let rang = rang.unwrap_or(signes.count());
    &include_bytes!("../../polices/signes-16.bin")[rang * LARGEUR * HAUTEUR..][..LARGEUR * HAUTEUR]
}

/// Where this text stands on the image, letter for letter, light on dark:
/// the middle of it.
pub fn find(image: &Image, texte: &str) -> Option<(u32, u32)> {
    let (mut encre, mut vide) = (Vec::new(), Vec::new());
    for (colonne, lettre) in texte.chars().enumerate() {
        for (rang, force) in letter(lettre).iter().enumerate() {
            let (x, y) = (colonne * LARGEUR + rang % LARGEUR, rang / LARGEUR);
            match force {
                230.. => encre.push((x as u32, y as u32)),
                // A title bar is lower than its letters: what is beside may show
                // through their first and last rows.
                0 if (1..HAUTEUR - 1).contains(&(rang / LARGEUR)) => {
                    vide.push((x as u32, y as u32))
                }
                _ => {}
            }
        }
    }
    let largeur = (texte.chars().count() * LARGEUR) as u32;
    let clair = |x, y| image.pixel(x, y).iter().all(|c| *c > 170);
    let sombre = |x, y| image.pixel(x, y).iter().all(|c| *c < 120);
    for y in 0..image.hauteur - HAUTEUR as u32 {
        for x in 0..image.largeur - largeur {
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
fn a_notice_shows_the_arrow_it_was_given() {
    let banc = Banc::with_config("1280x800", "");
    let dire = |texte: &str| {
        assert_eq!(ask(&banc, &format!("notify 1 60000 0 {texte}")), "ok");
        banc.capture()
    };
    let image = dire("Alt + → : l’écran suivant — ✓");
    assert!(find(&image, "Alt + → : l’écran suivant — ✓").is_some());
    assert!(find(&image, "Alt + ? : l?écran suivant ? ?").is_none());
    // Of a sign it does not have, an empty box; what shows nothing, nothing.
    let image = dire("Note : 日 vue\u{fe0f}");
    assert!(find(&image, "Note : 日 vue").is_some());
    assert!(find(&image, "Note : ? vue").is_none());
}

#[test]
fn a_title_bar_shows_the_signs_of_its_title() {
    let base = include_str!("../../../../kinesis.lua");
    let base = base.replace("enabled = false, -- barres", "enabled = true, -- barres");
    let banc = Banc::with_config("1280x800", &base);
    let _une = banc.tile("L’été → l’hiver — Notes…");
    wait_for("la fenêtre est posée", || !banc.state().en_mouvement);
    wait_for("le titre se lit", || {
        find(&banc.capture(), "L’été → l’hiver — Notes…").is_some()
    });
}
