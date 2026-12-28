//! The letters Kinesis writes itself: its announcements, the title bars, the
//! labels of the overview. The built-in font stops at the Latin letters; the
//! signs of `polices/` complete it (`cargo xtask glyphs` draws them), and an
//! empty box stands for what neither has.

use std::slice::ChunksExact;

use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster, get_raster_width};

const GRAISSE: FontWeight = FontWeight::Regular;
/// In the order of their drawings; the empty box comes after the last one.
const SIGNES: &str = include_str!("../polices/signes.txt");

/// The width of any letter.
pub fn width(corps: RasterHeight) -> usize {
    get_raster_width(GRAISSE, corps)
}

/// How strong each point of this letter is, one row after the other.
pub fn rows(lettre: char, corps: RasterHeight) -> ChunksExact<'static, u8> {
    // The font has a sign for the unreadable, with a question mark in it.
    if lettre != char::REPLACEMENT_CHARACTER
        && let Some(dessin) = get_raster(lettre, GRAISSE, corps)
    {
        return dessin.rows();
    }
    let signes: &[u8] = match corps {
        RasterHeight::Size16 => include_bytes!("../polices/signes-16.bin"),
        RasterHeight::Size20 => include_bytes!("../polices/signes-20.bin"),
        RasterHeight::Size24 => include_bytes!("../polices/signes-24.bin"),
        RasterHeight::Size32 => include_bytes!("../polices/signes-32.bin"),
    };
    let connus = SIGNES.trim_end().chars();
    let rang = (connus.clone().position(|connu| connu == lettre)).unwrap_or(connus.count());
    let largeur = width(corps);
    let taille = largeur * corps.val();
    signes[rang * taille..][..taille].chunks_exact(largeur)
}

/// What there is to draw of a text, one place for each letter: every space is
/// the plain one, and what only modifies its neighbor, or shows nothing, goes.
pub fn drawable(texte: &str) -> impl Iterator<Item = char> {
    texte.chars().filter_map(|lettre| match lettre {
        _ if lettre.is_whitespace() => Some(' '),
        _ if lettre.is_control() => None,
        '\u{ad}'
        | '\u{300}'..='\u{36f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{1f3fb}'..='\u{1f3ff}'
        | '\u{e0000}'..='\u{e01ef}' => None,
        _ => Some(lettre),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORPS: [RasterHeight; 4] = [
        RasterHeight::Size16,
        RasterHeight::Size20,
        RasterHeight::Size24,
        RasterHeight::Size32,
    ];

    fn points(lettre: char, corps: RasterHeight) -> Vec<u8> {
        rows(lettre, corps).flatten().copied().collect()
    }

    #[test]
    fn every_sign_has_its_own_drawing_at_every_size() {
        for corps in CORPS {
            let vide = points('日', corps);
            assert_eq!(vide.len(), width(corps) * corps.val());
            let mut vus = vec![vide, points('?', corps)];
            for signe in "→←↑↓—…’“”•✓€".chars() {
                let dessin = points(signe, corps);
                assert!(dessin.iter().any(|force| *force > 150), "{signe} est pâle");
                assert!(!vus.contains(&dessin), "{signe} ressemble à un autre");
                vus.push(dessin);
            }
        }
    }

    #[test]
    fn an_unknown_sign_is_a_box_and_never_a_question() {
        for corps in CORPS {
            let vide = points('日', corps);
            assert_ne!(vide, points('?', corps));
            assert_eq!(vide, points(char::REPLACEMENT_CHARACTER, corps));
            assert_eq!(vide, points('😸', corps));
        }
    }

    #[test]
    fn what_shows_nothing_takes_no_place() {
        let dit = |texte| drawable(texte).collect::<String>();
        assert_eq!(dit("Vu\u{202f}: 5\u{a0}€\tici"), "Vu : 5 € ici");
        assert_eq!(dit("⚠\u{fe0f} e\u{301}te\u{ad}int\u{1b}"), "⚠ eteint");
    }
}
