//! `cargo xtask glyphs`: draws the signs the built-in font of Kinesis lacks —
//! dashes, curly quotes, arrows — from the same family, Noto. The result is
//! kept in the repository: Kinesis reads no font of the machine.

use std::fs;
use std::path::Path;

use ab_glyph::{Font, FontVec, OutlinedGlyph, PxScale, ScaleFont, point};
use anyhow::{Context, Result};

/// The heights and widths of `noto-sans-mono-bitmap`, which these go with.
const CORPS: [(usize, usize); 4] = [(16, 7), (20, 9), (24, 11), (32, 14)];
/// The first one that has the sign draws it.
const POLICES: [&str; 3] = [
    "NotoSansMono-Regular.ttf",
    "NotoSansSymbols2-Regular.ttf",
    "NotoSansMath-Regular.ttf",
];

/// Draws every sign of `signes.txt` at every size, then the empty box that
/// stands for all the others.
pub fn draw(racine: &Path, polices: &Path) -> Result<()> {
    let polices = POLICES.map(|nom| {
        let chemin = polices.join(nom);
        let octets = fs::read(&chemin).with_context(|| chemin.display().to_string())?;
        FontVec::try_from_vec(octets).with_context(|| chemin.display().to_string())
    });
    let [mono, symboles, maths] = polices;
    let polices = [mono?, symboles?, maths?];
    let dossier = racine.join("crates/kinesis/polices");
    let signes = fs::read_to_string(dossier.join("signes.txt"))?;
    for (hauteur, largeur) in CORPS {
        let mut octets = Vec::new();
        for signe in signes.trim_end().chars() {
            let dessin = sign(&polices, signe, hauteur, largeur)
                .with_context(|| format!("aucune police n'a « {signe} »"))?;
            octets.extend(dessin);
        }
        octets.extend(empty_box(hauteur, largeur));
        fs::write(dossier.join(format!("signes-{hauteur}.bin")), octets)?;
    }
    Ok(())
}

fn sign(polices: &[FontVec], signe: char, hauteur: usize, largeur: usize) -> Option<Vec<u8>> {
    let rang = polices.iter().position(|p| p.glyph_id(signe).0 != 0)?;
    let police = &polices[rang];
    let (haut, large) = (hauteur as f32, largeur as f32);
    // All the letters stand on the line of the first font.
    let mono = polices[0].as_scaled(PxScale::from(haut));
    let ligne = mono.ascent().round();
    let outline = |echelle: f32, x: f32, y: f32| -> Option<OutlinedGlyph> {
        let glyphe = police.glyph_id(signe);
        police.outline_glyph(glyphe.with_scale_and_position(echelle, point(x, y)))
    };
    let mut trace = outline(haut, 0.0, ligne)?;
    let bornes = trace.px_bounds();
    // A point too far is only cut: rules and dashes touch their neighbors.
    let deborde = bornes.min.x < -1.0 || bornes.max.x > large + 1.0;
    if rang > 0 || deborde {
        // Made for a wider place: smaller, and in the middle of the capitals.
        let echelle = haut * (large / bornes.width()).min(1.0);
        let pose = outline(echelle, 0.0, ligne)?.px_bounds();
        let capitales = mono.outline_glyph(mono.scaled_glyph('H'))?.px_bounds();
        let x = (large - pose.width()) / 2.0 - pose.min.x;
        let y = ligne - capitales.height() / 2.0 - pose.height() / 2.0 - pose.min.y;
        trace = outline(echelle, x.round(), ligne + y.round())?;
    }
    let bornes = trace.px_bounds();
    let mut pixels = vec![0; hauteur * largeur];
    trace.draw(|x, y, force| {
        let (x, y) = (
            x as i32 + bornes.min.x as i32,
            y as i32 + bornes.min.y as i32,
        );
        let dedans = (0..largeur as i32).contains(&x) && (0..hauteur as i32).contains(&y);
        if dedans {
            pixels[y as usize * largeur + x as usize] = (force * 255.0).round() as u8;
        }
    });
    Some(pixels)
}

/// Neither a letter nor a question: the sign is unknown here.
fn empty_box(hauteur: usize, largeur: usize) -> Vec<u8> {
    let trait_ = (hauteur / 14).max(1);
    let (haut, bas) = (hauteur / 5, hauteur * 4 / 5);
    let (gauche, droite) = (1, largeur - 1);
    let point = |rang: usize| {
        let (x, y) = (rang % largeur, rang / largeur);
        let dedans = (gauche..droite).contains(&x) && (haut..bas).contains(&y);
        let creux = (gauche + trait_..droite - trait_).contains(&x)
            && (haut + trait_..bas - trait_).contains(&y);
        if dedans && !creux { 200 } else { 0 }
    };
    (0..hauteur * largeur).map(point).collect()
}
