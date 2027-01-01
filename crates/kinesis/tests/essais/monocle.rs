//! What `monocle` adds to one window at a time (DISP-8): how one takes the
//! place of another, and the label that says where one is.

use std::collections::BTreeSet;
use std::time::Duration;

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, Image, wait_for};
use crate::reprise::ouvre;

const CONFIGURATION: &str = include_str!("../../../../kinesis.lua");
/// Where the label stands on a screen of 1280 by 800.
const BAS: [i32; 4] = [440, 738, 400, 34];

/// Three windows one over the other, `a` seen, the label long gone.
fn stacked(regle: &str) -> (Banc, [Fenetre; 3]) {
    let banc = Banc::with_animations(
        "1280x800",
        &format!(
            "{CONFIGURATION}\n\
             kinesis.config({{ windows = {{ layout = 'monocle' }}, decoration = {{ highlights = {{ \
             brackets = false, ripple = false }} }}, monocle = {{ indicator = false }} }})\n\
             hl.animation({{ leaf = 'global', enabled = true, speed = 0.1, bezier = 'default' }})\n\
             {regle}\n"
        ),
    );
    let socket = banc.dossier.join("wayland-1");
    let damier = Fenetre::open_checkered(&socket, "a", Taille::Suivie(400, 300)).unwrap();
    wait_for("le damier est là", || !banc.state().fenetres.is_empty());
    let fenetres = [damier, banc.tile("b"), banc.tile("c")];
    message(&banc, "focus 1");
    wait_for("a se voit", || banc.active().as_deref() == Some("a"));
    (banc, fenetres)
}

fn message(banc: &Banc, quoi: &str) {
    ouvre(banc, &format!(r#"hl.dsp.layout("{quoi}")"#));
}

/// The image once nothing moves any more.
fn at_rest(banc: &Banc) -> Image {
    let mut avant = banc.capture();
    loop {
        std::thread::sleep(Duration::from_millis(120));
        let apres = banc.capture();
        if count(&avant, &apres, [0, 0, 1280, 800], |a, b| a != b) == 0 {
            return apres;
        }
        avant = apres;
    }
}

fn count(
    a: &Image,
    b: &Image,
    [x, y, l, h]: [i32; 4],
    mut compte: impl FnMut([u8; 3], [u8; 3]) -> bool,
) -> usize {
    let points = (x..x + l).step_by(5);
    let points = points.flat_map(|x| (y..y + h).step_by(5).map(move |y| (x as u32, y as u32)));
    points
        .filter(|(x, y)| compte(a.pixel(*x, *y), b.pixel(*x, *y)))
        .count()
}

/// The new one appears over the old one: on the way, each pixel stands
/// between the two, and the background never shows through.
#[test]
fn a_window_fades_over_the_one_it_replaces() {
    let (banc, _fenetres) = stacked(
        "hl.animation({ leaf = 'monocle', enabled = true, speed = 30, bezier = 'linear' })",
    );
    let avant = at_rest(&banc);
    message(&banc, "cyclenext");
    std::thread::sleep(Duration::from_millis(900));
    let pendant = banc.capture();
    let apres = at_rest(&banc);
    assert_eq!(banc.active().as_deref(), Some("b"));
    let (mut differents, mut entre) = (0, 0);
    for x in (60..1220).step_by(9) {
        for y in (60..740).step_by(9) {
            let [a, m, b] = [&avant, &pendant, &apres].map(|image| image.pixel(x, y));
            for c in 0..3 {
                let (bas, haut) = (a[c].min(b[c]), a[c].max(b[c]));
                assert!(
                    m[c] + 3 >= bas && m[c] <= haut.saturating_add(3),
                    "{x},{y} : {a:?} {m:?} {b:?}"
                );
                if haut - bas > 20 {
                    differents += 1;
                    entre += usize::from(m[c] > bas + 2 && m[c] + 2 < haut);
                }
            }
        }
    }
    assert!(differents > 1000, "{differents}");
    assert!(entre * 10 > differents * 9, "{entre} sur {differents}");
}

/// Without a transition, it is there at once.
#[test]
fn a_transition_may_be_refused() {
    let (banc, _fenetres) = stacked(
        "kinesis.config({ monocle = { transition = 'none' } })\n\
         hl.animation({ leaf = 'monocle', enabled = true, speed = 100, bezier = 'linear' })",
    );
    let avant = at_rest(&banc);
    message(&banc, "cyclenext");
    let apres = at_rest(&banc);
    let partout = [60, 60, 1160, 680];
    assert!(count(&avant, &apres, partout, |a, b| a != b) > 1000);
    wait_for("rien ne reste en route", || !banc.state().en_mouvement);
}

/// It slides in from the side it stands on in the list: on the way, the far
/// side still shows the old one alone.
#[test]
fn a_window_slides_from_its_side() {
    let (banc, _fenetres) = stacked(
        "kinesis.config({ monocle = { transition = 'slide' } })\n\
         hl.animation({ leaf = 'monocle', enabled = true, speed = 40, bezier = 'linear' })",
    );
    let (gauche, droite) = ([30, 200, 40, 300], [1210, 200, 40, 300]);
    for (quoi, loin, pres) in [("cyclenext", gauche, droite), ("cycleprev", droite, gauche)] {
        message(&banc, "focus 1");
        let avant = at_rest(&banc);
        let mut couleurs = BTreeSet::new();
        count(&avant, &avant, [30, 30, 1220, 740], |a, _| {
            couleurs.insert(a)
        });
        message(&banc, quoi);
        std::thread::sleep(Duration::from_millis(1200));
        let pendant = banc.capture();
        let melees = |cote| count(&pendant, &pendant, cote, |a, _| !couleurs.contains(&a));
        assert_eq!(melees(loin), 0, "{quoi}");
        assert!(melees(pres) > 400, "{quoi} {}", melees(pres));
    }
}

/// The label shows when the window changes, and goes away by itself.
#[test]
fn the_label_says_which_window_shows() {
    let (banc, _fenetres) = stacked(
        "kinesis.config({ monocle = { indicator = true, indicator_timeout = 900 } })\n\
         hl.animation({ leaf = 'monocle', enabled = true, speed = 0.1, bezier = 'linear' })",
    );
    message(&banc, "focus 2");
    std::thread::sleep(Duration::from_millis(1200));
    let sans = at_rest(&banc);
    message(&banc, "focus 3");
    message(&banc, "focus 2");
    std::thread::sleep(Duration::from_millis(200));
    let avec = banc.capture();
    assert!(count(&sans, &avec, BAS, |a, b| a != b) > 100);
    // Nothing else of the screen tells it.
    assert_eq!(count(&sans, &avec, [60, 60, 1160, 600], |a, b| a != b), 0);
    wait_for("elle s'efface seule", || {
        count(&sans, &banc.capture(), BAS, |a, b| a != b) == 0
    });
}

/// Choosing `monocle` shows it too; alone, there is nothing to say.
#[test]
fn the_label_waits_for_a_second_window() {
    let (banc, fenetres) = stacked(
        "kinesis.config({ monocle = { indicator = true, indicator_timeout = 900 } })\n\
         hl.animation({ leaf = 'monocle', enabled = true, speed = 0.1, bezier = 'linear' })",
    );
    let choose = |nom: &str| ouvre(&banc, &format!(r#"hl.dsp.layout({{ name = "{nom}" }})"#));
    let choisi = |attendu: bool| {
        choose("dwindle");
        at_rest(&banc);
        choose("monocle");
        std::thread::sleep(Duration::from_millis(400));
        let avec = banc.capture();
        std::thread::sleep(Duration::from_millis(900));
        let change = count(&avec, &at_rest(&banc), BAS, |a, b| a != b);
        assert_eq!(change > 100, attendu, "{change}");
    };
    choisi(true);
    let [seule, b, c] = fenetres;
    drop((b, c));
    wait_for("il n'en reste qu'une", || banc.state().fenetres.len() == 1);
    choisi(false);
    drop(seule);
}

/// The settings reach the layout: the end of the list stops, and a window
/// that grows leaves its edges to the old one on the way.
#[test]
fn the_list_may_end_and_a_window_may_grow() {
    let (banc, _fenetres) = stacked(
        "kinesis.config({ monocle = { wrap = false, transition = 'scale' } })\n\
         hl.animation({ leaf = 'monocle', enabled = true, speed = 40, bezier = 'linear' })",
    );
    let avant = at_rest(&banc);
    message(&banc, "cycleprev");
    let apres = at_rest(&banc);
    assert_eq!(banc.active().as_deref(), Some("a"));
    assert_eq!(count(&avant, &apres, [0, 0, 1280, 800], |a, b| a != b), 0);
    message(&banc, "cyclenext");
    std::thread::sleep(Duration::from_millis(800));
    let pendant = banc.capture();
    let (bord, milieu) = ([24, 200, 12, 300], [400, 200, 400, 300]);
    assert_eq!(count(&avant, &pendant, bord, |a, b| a != b), 0);
    assert!(count(&avant, &pendant, milieu, |a, b| a != b) > 2000);
    assert_eq!(banc.active().as_deref(), Some("b"));
}
