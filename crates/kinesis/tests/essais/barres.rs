//! The title bars (REN-2): the band seen at the pixel — its background, its
//! title, its buttons, the client beginning under it — and the gestures: a
//! click on a button, a drag of the band, a double click covering and
//! bringing back.
//!
//! The bench carries the band on, the window floats at a place the rules
//! fix, and the pixels are read where the settings put them: the same
//! layout the drawing follows, the gestures aim at.

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, wait_for};

/// The settings of the bench, with the bars on: the floating window lands
/// at (80, 60), 400 by 300, the way the rule of the decor essai lays its
/// own.
fn banc_barres() -> Banc {
    let base = include_str!("../../../../kinesis.lua");
    let base = base
        .replace("enabled = false, -- barres", "enabled = true, -- barres")
        .replace(
            "-- Les raccourcis.",
            "hl.window_rule({ match = { class = \"essai-barre\" }, float = true, \
             size = { 400, 300 }, move = { 80, 60 } })\n\n-- Les raccourcis.",
        );
    Banc::with_config("1280x800", &base)
}

/// The client of the bench draws this: a blue field, an orange rim of 4.
const CLIENT: [u8; 3] = [0x20, 0x60, 0xa0];
const LICE: [u8; 3] = [0xff, 0xa0, 0x40];
/// The colors of the settings (kinesis.lua): the band, and its two buttons.
const FOND_BARRE: [u8; 3] = [0x33, 0x33, 0x33];
const ALPHA_BARRE: f32 = 0x88 as f32 / 255.0;
const FERMER: [u8; 3] = [0xff, 0x40, 0x40];
const MAXIMISER: [u8; 3] = [0xee, 0xee, 0x11];

/// Keeps the capture beside the temporary files, to look at it when a
/// comparison fails, the way the decor essai keeps its own.
fn garder(image: &crate::banc::Image) {
    let chemin = std::env::temp_dir().join("kinesis-barres.png");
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

/// The settings of the bar, as kinesis.lua carries them.
const HAUTEUR: i32 = 15;
const COTE: i32 = 10;
const MARGE: i32 = 7;
const PAS: i32 = 5;
const LARGEUR: i32 = 400;

/// The band of a window of the bench, read from its place: y runs from the
/// top of the band to the top of the client, x over the client alone — the
/// border of everyone stays outside.
fn bande(place: [i32; 4]) -> [i32; 4] {
    [place[0], place[1] - HAUTEUR, place[2], HAUTEUR]
}

/// The button of the band, counted from the right edge the way hyprbars
/// lays its own: the close one first, then the maximize one.
fn bouton(rang: i32, b: [i32; 4]) -> [i32; 4] {
    let decalage = MARGE + rang * (COTE + PAS);
    [
        b[0] + b[2] - decalage - COTE,
        b[1] + (HAUTEUR - COTE) / 2,
        COTE,
        COTE,
    ]
}

/// The center of a square.
fn centre(c: [i32; 4]) -> (f64, f64) {
    (f64::from(c[0] + c[2] / 2), f64::from(c[1] + c[3] / 2))
}

/// The color `dessus` shows when the band lies over it: the band is
/// translucent, the client shows through at its alpha.
fn voile(dessous: [u8; 3]) -> [u8; 3] {
    let melange = |d: u8, b: u8| {
        (f32::from(b) * ALPHA_BARRE + f32::from(d) * (1.0 - ALPHA_BARRE)).round() as u8
    };
    [
        melange(dessous[0], FOND_BARRE[0]),
        melange(dessous[1], FOND_BARRE[1]),
        melange(dessous[2], FOND_BARRE[2]),
    ]
}

/// Two pixels stand for the same one when none of their channels drifts by
/// more than this.
fn proche(a: [u8; 3], b: [u8; 3], tolerance: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| i32::from(*a).abs_diff(i32::from(b)) as i32 <= tolerance)
}

/// True when some pixel of this square of the image shows this color: the
/// shape of the button follows a circle, the exact pixel depends on the
/// rounding, but the color must be there.
fn contient(image: &crate::banc::Image, c: [i32; 4], couleur: [u8; 3], tolerance: i32) -> bool {
    for y in c[1]..c[1] + c[3] {
        for x in c[0]..c[0] + c[2] {
            if proche(image.pixel(x as u32, y as u32), couleur, tolerance) {
                return true;
            }
        }
    }
    false
}

/// Opens the floating window of the bench and waits for it, the client
/// smaller than its box by the band.
fn fenetre(banc: &Banc) -> Fenetre {
    let fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        "essai-barre",
        Taille::Bornee(400, 300),
    )
    .unwrap();
    wait_for("la fenêtre à barre est posée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "essai-barre" && f.taille == (LARGEUR, 300 - HAUTEUR))
    });
    fenetre
}

/// A press and its release, at this point of the view.
fn clic(banc: &Banc, x: f64, y: f64) {
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    banc.button(0x110, false);
}

/// The band carries what the settings put there, and the client begins
/// under it: the pixels of the band lie over the background, the pixels of
/// the client follow the pattern of the bench client, shifted by the whole
/// band.
#[test]
fn la_bande_se_rend_et_le_client_commence_dessous() {
    let banc = banc_barres();
    let _fenetre = fenetre(&banc);
    let place = banc.place("essai-barre");
    let b = bande(place);
    let image = banc.capture();
    garder(&image);
    // The band, over the background: the reference color is read at the
    // same height, outside of the window — the background is a gradient,
    // and the same line carries the same color.
    let fond = image.pixel(30, (b[1] + HAUTEUR / 2) as u32);
    let attendu = voile(fond);
    for x in [b[0] + 20, b[0] + 200, b[0] + 330] {
        let vu = image.pixel(x as u32, (b[1] + HAUTEUR / 2) as u32);
        assert!(
            proche(vu, attendu, 12),
            "la bande en {x} montre {vu:?}, le voile du fond y promet {attendu:?}"
        );
    }
    // The client begins under the band: its own rim stands at the first
    // pixels the band lets through, its field follows.
    let haut_client = b[1] + HAUTEUR;
    // The band hides nothing of the client: the rim is there at once.
    let lice_y = haut_client;
    let vu = image.pixel(100, lice_y as u32);
    assert!(
        proche(vu, LICE, 8),
        "la lice du client en {lice_y} montre {vu:?}, {LICE:?} attendu"
    );
    // The field, after the rim.
    let champ_y = haut_client + 6;
    let vu = image.pixel(100, champ_y as u32);
    assert!(
        proche(vu, CLIENT, 8),
        "le champ du client en {champ_y} montre {vu:?}, {CLIENT:?} attendu"
    );
    // The buttons, from the right: the close one, a red circle carrying a
    // black cross; the maximize one, a yellow circle carrying a square.
    let fermer = bouton(0, b);
    assert!(
        contient(&image, fermer, FERMER, 12),
        "le bouton fermer en {fermer:?} ne montre pas {FERMER:?}"
    );
    let (fx, fy) = centre(fermer);
    let vu = image.pixel(fx as u32, fy as u32);
    assert!(
        proche(vu, [0, 0, 0], 20),
        "la croix du bouton fermer montre {vu:?}, du noir attendu"
    );
    let maximiser = bouton(1, b);
    let (mx, my) = centre(maximiser);
    let vu = image.pixel(mx as u32, my as u32);
    assert!(
        proche(vu, MAXIMISER, 12),
        "le bouton maximiser montre {vu:?}, {MAXIMISER:?} attendu"
    );
    assert!(
        contient(&image, maximiser, [0, 0, 0], 12),
        "le carré du bouton maximiser ne se voit pas en {maximiser:?}"
    );
    // The title, centered: the pixels of the glyphs stand well over the
    // band, between the paddings and the buttons.
    let pas_boutons = PAS * 3 + 2 * COTE;
    let gauche = b[0] + MARGE + pas_boutons;
    let droite = b[0] + b[2] - MARGE - pas_boutons;
    let mut claires = 0;
    for y in b[1]..b[1] + HAUTEUR {
        for x in gauche..droite {
            if image.pixel(x as u32, y as u32).iter().all(|c| *c > 150) {
                claires += 1;
            }
        }
    }
    assert!(
        claires > 30,
        "le titre ne se voit pas : {claires} pixels clairs dans la bande"
    );
}

/// A click on the close button closes the window, and nothing of the click
/// reaches a client — the window is gone.
#[test]
fn le_clic_sur_fermer_ferme() {
    let banc = banc_barres();
    let _fenetre = fenetre(&banc);
    let b = bande(banc.place("essai-barre"));
    let (x, y) = centre(bouton(0, b));
    clic(&banc, x, y);
    wait_for("la fenêtre fermée par son bouton", || {
        !banc
            .state()
            .fenetres
            .iter()
            .any(|f| f.application == "essai-barre")
    });
}

/// The maximize button covers the window, maximized; a second click brings
/// it back to its place.
#[test]
fn le_clic_sur_maximiser_couvre_et_rend() {
    let banc = banc_barres();
    let _fenetre = fenetre(&banc);
    let b = bande(banc.place("essai-barre"));
    let (x, y) = centre(bouton(1, b));
    clic(&banc, x, y);
    wait_for("la fenêtre couverte par son bouton", || {
        banc.state().fenetres.iter().any(|f| {
            f.application == "essai-barre" && f.etat == kinesis_ipc::EtatFenetre::Maximisee
        })
    });
    // The band of the maximized window stands elsewhere: the click reads
    // its place again.
    let b = bande(banc.place("essai-barre"));
    let (x, y) = centre(bouton(1, b));
    clic(&banc, x, y);
    wait_for("la fenêtre rendue par son bouton", || {
        banc.state().fenetres.iter().any(|f| {
            f.application == "essai-barre"
                && f.etat == kinesis_ipc::EtatFenetre::Flottante
                && f.taille == (LARGEUR, 300 - HAUTEUR)
        })
    });
}

/// The band drags a floating window: pressed in the band, the window goes
/// with the mouse, by the whole of the move.
#[test]
fn le_glisser_de_la_bande_deplace() {
    let banc = banc_barres();
    let _fenetre = fenetre(&banc);
    let avant = banc.place("essai-barre");
    let b = bande(avant);
    // In the band, away from the buttons and the title: the empty left end.
    banc.move_mouse((b[0] + 30) as f64, (b[1] + HAUTEUR / 2) as f64);
    banc.button(0x110, true);
    banc.move_mouse((b[0] + 130) as f64, (b[1] + HAUTEUR / 2 + 50) as f64);
    banc.button(0x110, false);
    let apres = banc.place("essai-barre");
    assert_eq!(
        (apres[0] - avant[0], apres[1] - avant[1]),
        (100, 50),
        "la fenêtre n'a pas suivi la bande"
    );
    // Released, it stays there.
    wait_for("la fenêtre reste où la bande l'a laissée", || {
        banc.place("essai-barre") == apres
    });
}

/// A double click on the band covers the window maximized, a second double
/// click brings it back — the command of the example of hyprbars
/// (`fullscreen 1`).
#[test]
fn le_double_clic_couvre_et_rend() {
    let banc = banc_barres();
    let _fenetre = fenetre(&banc);
    let maximisee = || {
        banc.state().fenetres.iter().any(|f| {
            f.application == "essai-barre" && f.etat == kinesis_ipc::EtatFenetre::Maximisee
        })
    };
    let flottante = || {
        banc.state().fenetres.iter().any(|f| {
            f.application == "essai-barre"
                && f.etat == kinesis_ipc::EtatFenetre::Flottante
                && f.taille == (LARGEUR, 300 - HAUTEUR)
        })
    };
    // Two pairs of presses, close enough for the double click. The round
    // trips of the bench are quick; should one pair fall apart under load,
    // the pair is asked again — the window is still floating then.
    for _ in 0..3 {
        let b = bande(banc.place("essai-barre"));
        let point = (f64::from(b[0] + 40), f64::from(b[1] + HAUTEUR / 2));
        clic(&banc, point.0, point.1);
        clic(&banc, point.0, point.1);
        if maximisee() {
            break;
        }
    }
    assert!(maximisee(), "le double clic n'a pas couvert la fenêtre");
    // On the band of the maximized window, the same again: back.
    for _ in 0..3 {
        let b = bande(banc.place("essai-barre"));
        let point = (f64::from(b[0] + 40), f64::from(b[1] + HAUTEUR / 2));
        clic(&banc, point.0, point.1);
        clic(&banc, point.0, point.1);
        if flottante() {
            break;
        }
    }
    assert!(flottante(), "le double clic n'a pas rendu la fenêtre");
}

/// A tiled window carries its band as well: the tile loses its top to the
/// band, the client begins under it.
#[test]
fn la_bande_d_une_tuilee_se_rend() {
    let banc = banc_barres();
    let _fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        "essai-tuile",
        Taille::Suivie(400, 300),
    )
    .unwrap();
    wait_for("la tuile est posée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "essai-tuile" && f.etat == kinesis_ipc::EtatFenetre::Rangee)
    });
    let place = banc.place("essai-tuile");
    let b = bande(place);
    let image = banc.capture();
    // The band, over the background — the reference read at the same line.
    let fond = image.pixel(30, (b[1] + HAUTEUR / 2) as u32);
    let attendu = voile(fond);
    let vu = image.pixel((b[0] + 20) as u32, (b[1] + HAUTEUR / 2) as u32);
    assert!(
        proche(vu, attendu, 12),
        "la bande de la tuilée montre {vu:?}, le voile du fond y promet {attendu:?}"
    );
    // The client, under the band: its rim, then its field.
    let haut_client = b[1] + HAUTEUR;
    let lice_y = haut_client + 3;
    let vu = image.pixel((place[0] + 10) as u32, lice_y as u32);
    assert!(
        proche(vu, LICE, 8),
        "la lice de la tuilée en {lice_y} montre {vu:?}, {LICE:?} attendu"
    );
    let champ_y = haut_client + 8;
    let vu = image.pixel((place[0] + 10) as u32, champ_y as u32);
    assert!(
        proche(vu, CLIENT, 8),
        "le champ de la tuilée en {champ_y} montre {vu:?}, {CLIENT:?} attendu"
    );
}

/// The bench with these settings laid over the ones of the bars.
fn banc_regle(suite: &str) -> Banc {
    let base = include_str!("../../../../kinesis.lua").replace(
        "-- Les raccourcis.",
        "hl.window_rule({ match = { class = \"essai-barre\" }, float = true, \
         size = { 400, 300 }, move = { 80, 60 } })\n\n-- Les raccourcis.",
    );
    Banc::with_config("1280x800", &format!("{base}\n{suite}"))
}

/// Pulled by an edge, a window grows one way only; by a corner, both. The
/// client hears nothing of it, and the title band counts as the window.
#[test]
fn an_edge_resizes_the_window() {
    let banc = banc_regle(
        "hl.config({ general = { resize_on_border = true } })\n\
         kinesis.config({ decoration = { title_bar = { enabled = true } } })",
    );
    let _fenetre = fenetre(&banc);
    let tirer = |de: (i32, i32), a: (i32, i32)| {
        banc.move_mouse(f64::from(de.0), f64::from(de.1));
        banc.button(0x110, true);
        banc.move_mouse(f64::from(a.0), f64::from(a.1));
        banc.button(0x110, false);
        banc.place("essai-barre")
    };
    let [x, y, l, h] = banc.place("essai-barre");
    let (droite, bas) = (x + l, y + h);
    // The right edge: down as well, only the width follows.
    let vu = tirer((droite + 6, y + 100), (droite + 56, y + 140));
    assert_eq!(vu, [x, y, l + 50, h], "bord droit");
    // The bottom right corner.
    let vu = tirer((droite + 56, bas + 6), (droite + 76, bas + 36));
    assert_eq!(vu, [x, y, l + 70, h + 30], "coin bas droit");
    // The left edge: the right one stays where it is.
    let vu = tirer((x - 6, y + 100), (x - 26, y + 100));
    assert_eq!(vu, [x - 20, y, l + 90, h + 30], "bord gauche");
    // The top edge stands over the band.
    let vu = tirer((x + 100, y - HAUTEUR - 6), (x + 100, y - HAUTEUR - 16));
    assert_eq!(vu, [x - 20, y - 10, l + 90, h + 40], "bord haut");
    // Too far, it is the desktop.
    let vu = tirer((droite + 120, y + 100), (droite + 160, y + 100));
    assert_eq!(vu, [x - 20, y - 10, l + 90, h + 40], "hors de portée");
}

/// Hyprland leaves the edges alone unless told otherwise: so do we.
#[test]
fn the_edges_hold_unless_asked() {
    let banc = banc_regle("kinesis.config({ decoration = { title_bar = { enabled = true } } })");
    let _fenetre = fenetre(&banc);
    let avant = banc.place("essai-barre");
    let (x, y) = (
        f64::from(avant[0] + avant[2] + 6),
        f64::from(avant[1] + 100),
    );
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    banc.move_mouse(x + 50.0, y);
    banc.button(0x110, false);
    assert_eq!(banc.place("essai-barre"), avant);
}

/// The bar of macOS: the buttons at the left, minimizing runs what the
/// desktop gave, and the green one takes the whole screen.
#[test]
fn the_buttons_stand_at_the_left() {
    let temoin = std::env::temp_dir().join(format!("kinesis-reduire-{}", std::process::id()));
    let _ = std::fs::remove_file(&temoin);
    let banc = banc_regle(&format!(
        "kinesis.config({{ decoration = {{ title_bar = {{ enabled = true, \
         buttons = {{ 'close', 'minimize', 'fullscreen' }}, buttons_side = 'left', \
         button_style = 'lights', minimize_command = 'touch {}' }} }} }})",
        temoin.display()
    ));
    let _fenetre = fenetre(&banc);
    let b = bande(banc.place("essai-barre"));
    let gauche = |rang: i32| {
        let x = b[0] + MARGE + rang * (COTE + PAS);
        [x, b[1] + (HAUTEUR - COTE) / 2, COTE, COTE]
    };
    let image = banc.capture();
    garder(&image);
    for (rang, couleur) in [[0xff, 0x5f, 0x57], [0xfe, 0xbc, 0x2e], [0x28, 0xc8, 0x40]]
        .into_iter()
        .enumerate()
    {
        assert!(
            contient(&image, gauche(rang as i32), couleur, 12),
            "le feu {rang} ne se voit pas"
        );
    }
    let (x, y) = centre(gauche(1));
    clic(&banc, x, y);
    wait_for("la commande de réduction lancée", || temoin.exists());
    let _ = std::fs::remove_file(&temoin);
    let (x, y) = centre(gauche(2));
    clic(&banc, x, y);
    wait_for("la fenêtre en plein écran", || {
        banc.state().fenetres.iter().any(|f| {
            f.application == "essai-barre" && f.etat == kinesis_ipc::EtatFenetre::PleinEcran
        })
    });
}

/// `no_title_bar` takes the band away from the windows a tag names, and
/// gives it back: how the desktop keeps the bars to its own screens.
#[test]
fn a_rule_takes_the_band_away() {
    let banc = banc_regle(
        "kinesis.config({ decoration = { title_bar = { enabled = true } } })\n\
         hl.window_rule({ match = { tag = 'nue' }, no_title_bar = true })",
    );
    let _fenetre = fenetre(&banc);
    let hauteur = |voulue: i32| {
        wait_for("la hauteur du client", || {
            banc.place("essai-barre")[3] == voulue
        });
    };
    let etiqueter = |mot: &str| {
        let dit = crate::configuration::request(
            &banc,
            &format!("dispatch hl.dsp.window.tag({{ tag = '{mot}' }})"),
        );
        assert_eq!(dit.trim(), "ok");
    };
    hauteur(300 - HAUTEUR);
    etiqueter("+nue");
    hauteur(300);
    etiqueter("-nue");
    hauteur(300 - HAUTEUR);
}

/// With round corners, the band has the ones of the top: it does not reach
/// down over the client, which keeps its first pixels up to its own corners.
#[test]
fn the_band_hides_nothing_of_a_round_window() {
    let banc = banc_regle(
        "kinesis.config({ decoration = { rounding = 12, \
         title_bar = { enabled = true, background_color = '#333333ff' } } })",
    );
    let _fenetre = fenetre(&banc);
    let place = banc.place("essai-barre");
    let image = banc.capture();
    garder(&image);
    let (gauche, haut) = (place[0], place[1]);
    let droite = gauche + place[2] - 1;
    for x in [gauche + 1, gauche + 200, droite - 1] {
        let vu = image.pixel(x as u32, haut as u32);
        assert!(proche(vu, LICE, 8), "le client en {x} montre {vu:?}");
        let vu = image.pixel(x as u32, (haut - 1) as u32);
        assert!(proche(vu, FOND_BARRE, 8), "la bande en {x} montre {vu:?}");
    }
    // The corners of the window stay round: at the top, at the bottom.
    for y in [haut - HAUTEUR, haut + place[3] - 1] {
        let vu = image.pixel(gauche as u32, y as u32);
        assert!(
            !proche(vu, FOND_BARRE, 8) && !proche(vu, LICE, 8),
            "le coin en {y} montre {vu:?}"
        );
    }
}

/// The desktop lays its own bar while it wants one, and gives back the
/// settings of before: a whole group read by `kinesis.get_config` goes back in
/// through `kinesis.config`.
#[test]
fn a_bar_is_laid_then_given_back() {
    let banc = banc_regle("");
    let _fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        "essai-barre",
        Taille::Bornee(400, 300),
    )
    .unwrap();
    let hauteur = |voulue: i32| {
        wait_for("la hauteur du client", || {
            banc.state()
                .fenetres
                .iter()
                .any(|f| f.application == "essai-barre" && f.taille == (LARGEUR, voulue))
        });
    };
    let evaluer = |lua: &str| {
        let dit = crate::configuration::request(&banc, &format!("eval {lua}"));
        assert_eq!(dit.trim(), "ok");
    };
    hauteur(300);
    evaluer(
        "avant = kinesis.get_config('decoration.title_bar') \
         assert(avant.button_style == 'disc') \
         kinesis.config({ decoration = { title_bar = { enabled = true, height = 34, \
         button_style = 'symbol', title_align = 'left', button_size = 32, \
         buttons = { 'close', 'maximize', 'minimize' }, minimize_command = 'true' } } })",
    );
    hauteur(300 - 34);
    garder(&banc.capture());
    evaluer("kinesis.config({ decoration = { title_bar = avant } })");
    hauteur(300);
    evaluer("assert(kinesis.get_config('decoration.title_bar.height') == 15)");
}
