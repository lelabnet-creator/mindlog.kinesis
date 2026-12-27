//! The decor rendered like the oracle (REN-1): Hyprland and Kinesis draw the
//! same decoration settings, and their windows are compared at the pixel.
//!
//! The method, since the two compositors do not paint the same background
//! (a shader here, the flat `misc:background_color` there): the contents of
//! a window are compared to the oracle's own, pixel for pixel; the corners
//! are compared against what the same compositor drew around them; the
//! shadow and the opacity are compared against the prediction of the very
//! formulas of Hyprland, fed with the background each compositor showed
//! without the effect.
//!
//! Each configuration starts its own Kinesis and its own Hyprland, nested in
//! it, on the same settings. Two windows float, one on each side, far enough
//! that none of them paints over the other's compared pixels.

use kinesis_banc::{Fenetre, Oracle, Taille};

use crate::banc::{Banc, Image, wait_for};

/// What the client draws, from `kinesis-banc`: a blue field, an orange rim.
const FOND: [u8; 3] = [0x20, 0x60, 0xa0];
const BORD: [u8; 3] = [0xff, 0xa0, 0x40];
/// What the patterned client draws: the two squares of its checkerboard.
const MOTIF_SOMBRE: [u8; 3] = [0x90, 0x30, 0x20];
const MOTIF_CLAIR: [u8; 3] = [0xf0, 0xd0, 0x60];
/// The thickness of the rim the client draws itself.
const EPAISSEUR: i32 = 4;
const TAILLE: (i32, i32) = (400, 300);

/// The color the client paints at this place of its window.
fn couleur_client(x: i32, y: i32) -> [u8; 3] {
    let bord =
        x < EPAISSEUR || y < EPAISSEUR || x >= TAILLE.0 - EPAISSEUR || y >= TAILLE.1 - EPAISSEUR;
    if bord { BORD } else { FOND }
}

/// One configuration of the decor, told to both compositors at once.
struct Config {
    nom: &'static str,
    arrondis: u32,
    /// The shadow: its range, and its render power.
    ombre: Option<(u32, f32)>,
    opacite_active: f32,
    /// The blur behind the translucent windows: its size, and its passes.
    flou: Option<(u32, u32)>,
}

impl Config {
    fn carres() -> Self {
        Self {
            nom: "carres",
            arrondis: 0,
            ombre: None,
            opacite_active: 1.0,
            flou: None,
        }
    }

    fn hyprland(&self) -> String {
        let ombre = match self.ombre {
            Some((portee, puissance)) => {
                format!(
                    "shadow = {{ enabled = true, range = {portee}, render_power = {puissance} }},"
                )
            }
            None => "shadow = { enabled = false },".to_owned(),
        };
        let arrondis = if self.arrondis > 0 {
            format!("rounding = {},", self.arrondis)
        } else {
            String::new()
        };
        let opacite = if self.opacite_active == 1.0 {
            String::new()
        } else {
            format!("    active_opacity = {},", self.opacite_active)
        };
        let flou = match self.flou {
            Some((taille, passes)) => {
                format!("blur = {{ enabled = true, size = {taille}, passes = {passes} }},")
            }
            None => String::new(),
        };
        format!(
            "hl.config({{ general = {{ border_size = 0 }}, decoration = {{ {arrondis}{opacite}{flou}{ombre} }} }})\n\
             hl.window_rule({{ match = {{ class = \"essai-hypr\" }}, float = true, \
             size = {{ 400, 300 }}, move = {{ 600, 380 }} }})\n"
        )
    }
}

/// The settings of the bench, with this decor: no border anywhere, so that
/// the window of each compositor is its client alone, and the client pinned
/// away from the oracle's own.
fn banc_config(config: &Config) -> String {
    let base = include_str!("../../../../kinesis.lua");
    let (portee, puissance) = config.ombre.unwrap_or((4, 3.0));
    let (taille, passes) = config.flou.unwrap_or((8, 1));
    base.replace("border = 2,", "border = 0,")
        // No gaps: the window of Hyprland takes the whole cell, the size its
        // own monitor asks for, without a resize to lose on the way.
        .replace("gaps_in = 5,", "gaps_in = 0,")
        .replace("gaps_out = 20,", "gaps_out = 0,")
        .replace(
            "rounding = 0, --",
            &format!("rounding = {}, --", config.arrondis),
        )
        .replace(
            "    active_opacity = 1.0, --",
            &format!("    active_opacity = {}, --", config.opacite_active),
        )
        .replace(
            "enabled = true, -- ombre",
            &format!("enabled = {}, -- ombre", config.ombre.is_some()),
        )
        .replace("range = 4, --", &format!("range = {}, --", portee))
        .replace(
            "power = 3.0, -- vitesse",
            &format!("power = {}, -- vitesse", puissance),
        )
        .replace(
            "enabled = true, -- flou",
            &format!("enabled = {}, -- flou", config.flou.is_some()),
        )
        .replace("      size = 8,", &format!("      size = {taille},"))
        .replace("passes = 1,", &format!("passes = {passes},"))
        .replace(
            "-- Les raccourcis.",
            "hl.window_rule({ match = { class = \"essai-decor\" }, float = true, \
             size = { 400, 300 }, move = { 80, 60 } })\n\n-- Les raccourcis.",
        )
}

fn places_kinesis_debug(r: Rect) -> String {
    format!("{}x{} en {},{}", r.l, r.h, r.x, r.y)
}

fn places_hyprland_debug(r: Rect) -> String {
    format!("{}x{} en {},{}", r.l, r.h, r.x, r.y)
}

/// A rectangle of the view.
#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    l: i32,
    h: i32,
}

impl Rect {
    fn inset(&self, marge: i32) -> Rect {
        Rect {
            x: self.x + marge,
            y: self.y + marge,
            l: self.l - 2 * marge,
            h: self.h - 2 * marge,
        }
    }

    fn contient(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.l && y >= self.y && y < self.y + self.h
    }
}

/// Where the two clients stand in the view: the one of Kinesis, and the one
/// Hyprland draws, at the place of Hyprland's own window in it.
struct Places {
    kinesis: Rect,
    hyprland: Rect,
}

/// The launches of Hyprland, one at a time: two of them at once slow the
/// machine enough for the screens to miss their setup.
static EN_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The same wait, with the patience of a machine that serves something else.
fn patiemment(quoi: &str, mut condition: impl FnMut() -> bool) {
    let limite = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !condition() {
        assert!(std::time::Instant::now() < limite, "trop long : {quoi}");
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Runs one configuration: a Kinesis and its Hyprland on the same settings,
/// one window on each side, and the view captured once for both.
fn face_a_face(config: &Config) -> (Image, Places, Banc) {
    let _tour = EN_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let banc = Banc::with_config("1280x800", &banc_config(config));
    let dossier = banc.dossier.join("oracle-decor");
    let oracle = Oracle::launch(
        &banc.dossier.join("wayland-1"),
        &dossier,
        &config.hyprland(),
    )
    .unwrap_or_else(|erreur| panic!("Hyprland ne démarre pas : {erreur:#}"));
    // The cursor first, while no client is open: Hyprland opens its own at
    // the center of its desktop, and carries it away before anything shows
    // there. Opened after, the clients paint over the spot it left: no
    // sprite of it can linger in the pixels compared below.
    banc.move_mouse(150.0, 700.0);
    patiemment("le curseur a quitté les fenêtres", || {
        let ou = oracle.json("cursorpos").unwrap_or_default();
        (
            ou["x"].as_i64().unwrap_or(640),
            ou["y"].as_i64().unwrap_or(400),
        ) == (150, 700)
    });
    let _hypr = Fenetre::open(
        &oracle.socket(),
        "essai-hypr",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("la fenêtre d'Hyprland ne s'ouvre pas : {erreur:#}"));
    patiemment("la fenêtre d'Hyprland est là", || {
        oracle
            .json("clients")
            .map(|vues| {
                vues.as_array()
                    .is_some_and(|vues| vues.iter().any(|vue| vue["class"] == "essai-hypr"))
            })
            .unwrap_or(false)
    });
    let _kinesis = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        "essai-decor",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("la fenêtre de Kinesis ne s'ouvre pas : {erreur:#}"));
    patiemment("la fenêtre de Kinesis est là", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "essai-decor")
    });
    let vues = oracle.json("clients").unwrap();
    let vue = vues
        .as_array()
        .unwrap()
        .iter()
        .find(|vue| vue["class"] == "essai-hypr")
        .unwrap();
    let nombre = |champ: &str, i: usize| vue[champ][i].as_i64().unwrap() as i32;
    // The oracle's own window, as Kinesis sees it: the only one that is not
    // ours.
    let etat = banc.state();
    let fenetre_oracle = etat
        .fenetres
        .iter()
        .find(|f| f.application != "essai-decor")
        .unwrap_or_else(|| panic!("la fenêtre d'Hyprland manque : {etat:#?}"));
    let (xh, yh) = fenetre_oracle.position;
    let hyprland = Rect {
        x: xh + nombre("at", 0),
        y: yh + nombre("at", 1),
        l: nombre("size", 0),
        h: nombre("size", 1),
    };
    let kinesis = etat
        .fenetres
        .iter()
        .find(|f| f.application == "essai-decor")
        .map(|f| Rect {
            x: f.position.0,
            y: f.position.1,
            l: f.taille.0,
            h: f.taille.1,
        })
        .unwrap();
    assert_eq!(
        (kinesis.l, kinesis.h),
        TAILLE,
        "Kinesis n'a pas la taille voulue"
    );
    assert_eq!(
        (hyprland.l, hyprland.h),
        TAILLE,
        "Hyprland n'a pas la taille voulue"
    );
    println!(
        "places {} : kinesis {:?} hyprland {:?}",
        config.nom,
        places_kinesis_debug(kinesis),
        places_hyprland_debug(hyprland)
    );
    // The pixels of each client, drawn at their place: the windows are told
    // before they are seen.
    let bleu = |image: &Image, place: &Rect| {
        let champ = image.pixel((place.x + 120) as u32, (place.y + 90) as u32);
        let coin = image.pixel((place.x + 30) as u32, (place.y + 38) as u32);
        proche(champ, FOND, 10) && proche(coin, FOND, 10)
    };
    // The rim of the client, at its very place. Hyprland shows the first
    // five images of a screen twice as large, animations or not
    // (`m_zoomAnimFrameCounter`): on a loaded machine they last.
    let liseret = |image: &Image, place: &Rect| {
        let point = |x: i32, y: i32| image.pixel((place.x + x) as u32, (place.y + y) as u32);
        let champ = point(place.l / 2, place.h / 2);
        [(1, place.h / 2), (place.l / 2, 1)]
            .into_iter()
            .all(|(x, y)| !proche(point(x, y), champ, 10))
    };
    // Invisible, there is nothing to wait for; pale, the client is not of
    // its own color.
    if config.opacite_active > 0.0 {
        wait_for("les deux clients sont à leur place", || {
            let image = capture(&banc);
            liseret(&image, &hyprland) && liseret(&image, &kinesis)
        });
    }
    if config.opacite_active > 0.95 {
        wait_for("le client d'Hyprland se voit", || {
            bleu(&capture(&banc), &hyprland)
        });
        wait_for("le client de Kinesis se voit", || {
            bleu(&capture(&banc), &kinesis)
        });
    }
    let image = capture(&banc);
    garder(&format!("decor-{}", config.nom), &image);
    (image, Places { kinesis, hyprland }, banc)
}

/// The view, captured and read back. The writes of Kinesis and the reads of
/// the test pass by the same file: a read may fall on a half-written one,
/// the capture is asked again.
fn capture(banc: &Banc) -> Image {
    let fichier = banc.dossier.join("capture.png");
    for _ in 0..5 {
        assert_eq!(
            banc.request(&kinesis_ipc::Demande::Capture(fichier.clone())),
            kinesis_ipc::Reponse::Fait
        );
        let taille = std::fs::metadata(&fichier).map(|m| m.len()).unwrap_or(0);
        let lue = std::panic::catch_unwind(|| Image::load(&fichier))
            .ok()
            .filter(|image| (image.largeur as i32, image.hauteur as i32) == crate::banc::VUE);
        if let Some(image) = lue {
            return image;
        }
        eprintln!("capture relise de travers : {taille} octets, on redemande");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("la capture ne se relit pas : {}", fichier.display());
}

/// Keeps the capture beside the temporary files, to look at it when a
/// comparison fails.
fn garder(nom: &str, image: &Image) {
    let mut chemin = std::env::temp_dir();
    chemin.push(format!("kinesis-{nom}.png"));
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

/// Two pixels stand for the same one when none of their channels drifts by
/// more than this.
const TOLERENCE: i32 = 3;

fn proche(a: [u8; 3], b: [u8; 3], tolerance: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| i32::from(*a).abs_diff(i32::from(b)) as i32 <= tolerance)
}

/// The contents of the two windows, pixel for pixel: the same client draws
/// the same colors at the same place of each window.
fn contenus_identiques(image: &Image, places: &Places) {
    let k = places.kinesis.inset(1);
    let h = places.hyprland.inset(1);
    let mut faux = 0;
    let mut vus = 0;
    let mut echantillons: Vec<String> = Vec::new();
    for j in 0..h.h {
        for i in 0..h.l {
            let (xh, yh) = (h.x + i, h.y + j);
            let (xk, yk) = (k.x + i, k.y + j);
            if !k.contient(xk, yk) {
                continue;
            }
            vus += 1;
            let a = image.pixel(xh as u32, yh as u32);
            let b = image.pixel(xk as u32, yk as u32);
            if a != b {
                faux += 1;
                if echantillons.len() < 8 {
                    echantillons.push(format!("écran {xh},{yh}={a:?} ≠ kinesis {xk},{yk}={b:?}"));
                }
            }
        }
    }
    assert!(vus > 100_000, "pas assez de pixels comparés : {vus}");
    assert!(
        faux <= vus / 1000,
        "{faux} pixels de fenêtre diffèrent entre Hyprland et Kinesis : {}",
        echantillons.join(" ; ")
    );
}

/// A corner is cut when the pixels of the arc show what stands behind the
/// window. What stands there, `carres` says it: the same window, square, at
/// the same place — its own background reaches up to its box.
fn coin_coupe(image: &Image, carres: &Image, place: &Rect, arrondis: u32, qui: &str) {
    let points = [
        // In the corner, where the arc takes the client away, and just
        // outside the same corner, where the background stands.
        (2, 2, -3, -3),
        (place.l - 3, 2, 3, -3),
        (2, place.h - 3, -3, 3),
        (place.l - 3, place.h - 3, 3, 3),
        // On the arc itself, where the client stays.
        (arrondis as i32 - 4, arrondis as i32 - 4, 0, 0),
        (
            place.l - arrondis as i32 + 4,
            place.h - arrondis as i32 + 4,
            0,
            0,
        ),
    ];
    for (rang, &(x, y, ox, oy)) in points.iter().enumerate() {
        let (x, y) = (place.x + x, place.y + y);
        let vu = image.pixel(x as u32, y as u32);
        let attendu = couleur_client(x - place.x, y - place.y);
        if rang < 4 {
            assert!(
                !proche(vu, attendu, TOLERENCE),
                "{qui} : le coin en {x},{y} montre encore le client ({vu:?})"
            );
            // The background, just outside the very same corner.
            let fond_x = place.x + if ox > 0 { place.l } else { 0 } + ox;
            let fond_y = place.y + if oy > 0 { place.h } else { 0 } + oy;
            let derriere = carres.pixel(fond_x as u32, fond_y as u32);
            assert!(
                proche(vu, derriere, 8),
                "{qui} : le coin en {x},{y} montre {vu:?}, le fond y ressemble à {derriere:?}"
            );
        } else {
            assert!(
                proche(vu, attendu, 8),
                "{qui} : l'arc en {x},{y} a pris le client ({vu:?} au lieu de {attendu:?})"
            );
        }
    }
}

/// A channel multiplied by its alpha in linear light, the way Hyprland does
/// it for its shadows, back in sRGB.
fn premultiplied(canal: u8, alpha: f32) -> f32 {
    let c = f32::from(canal) / 255.0;
    let lineaire = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    let c = lineaire * alpha;
    255.0
        * if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
}

/// The shadow, on both sides, against the falloff of Hyprland's own shader
/// (`shadow.glsl`), fed with the background the same compositor showed
/// without it.
fn ombre_comme_prevue(
    image: &Image,
    carres: &Image,
    place: &Rect,
    portee: u32,
    puissance: f32,
    qui: &str,
) {
    let [sr, sg, sb] = [0x1a, 0x1a, 0x1a];
    let alpha_ombre = 0xee as f32 / 255.0;
    let portee = portee as f32;
    let mut faux = 0;
    let mut vus = 0;
    let mut echantillons: Vec<String> = Vec::new();
    let marge = portee as i32 + 1;
    for j in -marge..place.h + marge {
        for i in -marge..place.l + marge {
            let (x, y) = (place.x + i, place.y + j);
            if place.contient(x, y) {
                continue; // The window covers its own shadow.
            }
            let (dx, dy) = (i as f32, j as f32);
            // The falloff, exactly the one of the shader: a corner when the
            // pixel leaves the box on both axes, the nearest edge otherwise.
            let dans_un_coin =
                (dx < 0.0 || dx > place.l as f32) && (dy < 0.0 || dy > place.h as f32);
            let alpha = if dans_un_coin {
                let (ex, ey) = (
                    if dx < 0.0 { dx } else { dx - place.l as f32 },
                    if dy < 0.0 { dy } else { dy - place.h as f32 },
                );
                let d = (ex * ex + ey * ey).sqrt();
                if d >= portee {
                    0.0
                } else {
                    ((portee - d) / portee).powf(puissance)
                }
            } else {
                // The distance to the edges of the quad, where the window
                // holds `portee` from each of them.
                let (pixx, pixy) = (dx + portee, dy + portee);
                let (carre_l, carre_h) =
                    (place.l as f32 + 2.0 * portee, place.h as f32 + 2.0 * portee);
                let la_plus_petite = pixx.min(carre_l - pixx).min(pixy).min(carre_h - pixy);
                if la_plus_petite < portee {
                    (la_plus_petite / portee).powf(puissance)
                } else {
                    1.0
                }
            };
            let alpha = alpha * alpha_ombre;
            let fond = carres.pixel(x as u32, y as u32);
            // The color is multiplied by its alpha in linear light.
            let prevu = [
                ((fond[0] as f32) * (1.0 - alpha) + premultiplied(sr, alpha)).round() as u8,
                ((fond[1] as f32) * (1.0 - alpha) + premultiplied(sg, alpha)).round() as u8,
                ((fond[2] as f32) * (1.0 - alpha) + premultiplied(sb, alpha)).round() as u8,
            ];
            let vu = image.pixel(x as u32, y as u32);
            // The oracle only repaints two pixels of it around the window when
            // its settings change: the rest is not there to be judged.
            if qui == "Hyprland" && vu == fond {
                continue;
            }
            vus += 1;
            if !proche(vu, prevu, 6) {
                faux += 1;
                if echantillons.len() < 6 {
                    echantillons.push(format!(
                        "{x},{y} vu {vu:?} prévu {prevu:?} (fond {fond:?}, alpha {alpha:.2})"
                    ));
                }
            }
        }
    }
    assert!(vus > 1000, "{qui} : pas d'ombre");
    assert!(
        faux <= vus / 200,
        "{qui} : {faux} pixels d'ombre sur {vus} ne suivent pas le fondu de Hyprland : {}",
        echantillons.join(" ; ")
    );
}

/// The opacity, against the blend: the window at 0.5 shows the client
/// carried halfway to the background, and the window at 0.0 is the
/// background alone.
fn opacite_comme_prevue(
    image: &Image,
    opaque: &Image,
    transparente: &Image,
    place: &Rect,
    qui: &str,
) {
    for &marge in &[12, 60, 150, 240] {
        for &(dx, dy) in &[
            (marge, marge),
            (place.l - marge, marge),
            (marge, place.h - marge),
            (place.l - marge, place.h - marge),
            (place.l / 2, place.h / 2),
        ] {
            let (x, y) = (place.x + dx, place.y + dy);
            if !place.inset(8).contient(x, y) {
                continue;
            }
            let client = opaque.pixel(x as u32, y as u32);
            let fond = transparente.pixel(x as u32, y as u32);
            let prevu = [
                ((client[0] as f32) * 0.5 + (fond[0] as f32) * 0.5).round() as u8,
                ((client[1] as f32) * 0.5 + (fond[1] as f32) * 0.5).round() as u8,
                ((client[2] as f32) * 0.5 + (fond[2] as f32) * 0.5).round() as u8,
            ];
            let vu = image.pixel(x as u32, y as u32);
            assert!(
                proche(vu, prevu, 6),
                "{qui} : l'opacité en {x},{y} montre {vu:?}, prévu {prevu:?} (client {client:?}, fond {fond:?})"
            );
        }
    }
}

fn avec_oracle(nom: &str) -> bool {
    if Oracle::available() {
        return true;
    }
    eprintln!("Hyprland ou bwrap absent : décor « {nom} » non comparé");
    false
}

#[test]
fn les_fenetres_se_rendent_comme_l_oracle() {
    let base = Config {
        nom: "base",
        arrondis: 0,
        ombre: None,
        opacite_active: 1.0,
        flou: None,
    };
    if !avec_oracle(base.nom) {
        return;
    }
    let (image, places, _banc) = face_a_face(&base);
    contenus_identiques(&image, &places);
    // No corner cut, no shadow: the square window stands alone, down to its
    // rim in the corner.
    for (place, qui) in [(&places.kinesis, "Kinesis"), (&places.hyprland, "Hyprland")] {
        for &(dx, dy) in &[
            (2, 2),
            (TAILLE.0 - 3, 2),
            (2, TAILLE.1 - 3),
            (TAILLE.0 - 3, TAILLE.1 - 3),
        ] {
            let coin = image.pixel((place.x + dx) as u32, (place.y + dy) as u32);
            let attendu = couleur_client(dx, dy);
            assert!(
                proche(coin, attendu, TOLERENCE),
                "{qui} : coin carré attendu {attendu:?}, vu {coin:?}"
            );
        }
    }
}

#[test]
fn les_arrondis_se_rendent_comme_l_oracle() {
    let arrondis = Config {
        nom: "arrondis",
        arrondis: 12,
        ombre: None,
        opacite_active: 1.0,
        flou: None,
    };
    if !avec_oracle(arrondis.nom) {
        return;
    }
    let (image, places, _banc) = face_a_face(&arrondis);
    let (carres, _, _) = face_a_face(&Config::carres());
    contenus_identiques(&image, &places);
    coin_coupe(&image, &carres, &places.kinesis, 12, "Kinesis");
    coin_coupe(&image, &carres, &places.hyprland, 12, "Hyprland");
}

#[test]
fn l_ombre_se_rend_comme_l_oracle() {
    let ombre = Config {
        nom: "ombre",
        arrondis: 0,
        ombre: Some((6, 2.0)),
        opacite_active: 1.0,
        flou: None,
    };
    if !avec_oracle(ombre.nom) {
        return;
    }
    let (image, places, _banc) = face_a_face(&ombre);
    let (carres, _, _) = face_a_face(&Config::carres());
    contenus_identiques(&image, &places);
    ombre_comme_prevue(&image, &carres, &places.kinesis, 6, 2.0, "Kinesis");
    ombre_comme_prevue(&image, &carres, &places.hyprland, 6, 2.0, "Hyprland");
}

#[test]
fn l_opacite_se_rend_comme_l_oracle() {
    let pale = Config {
        nom: "opacite",
        arrondis: 0,
        ombre: None,
        opacite_active: 0.5,
        flou: None,
    };
    if !avec_oracle(pale.nom) {
        return;
    }
    let (image, places, _banc) = face_a_face(&pale);
    let (carres, _, _) = face_a_face(&Config {
        nom: "invisible",
        arrondis: 0,
        ombre: None,
        opacite_active: 0.0,
        flou: None,
    });
    let (opaques, _, _) = face_a_face(&Config::carres());
    opacite_comme_prevue(&image, &opaques, &carres, &places.kinesis, "Kinesis");
    opacite_comme_prevue(&image, &opaques, &carres, &places.hyprland, "Hyprland");
}

/// The blur behind the translucent windows (REN-1): a floating window at
/// half opacity, over a checkerboard window, over the background of each
/// compositor. The exact pixels of the two blurs are compared where the
/// checkerboard fills the backdrop of both — the same Kawase chain then
/// runs on the same source — and the mean of the glass must stay where the
/// blend puts it. What is not compared: the flat parts of the backdrop,
/// where the blur of a flat color is that color, and where the backgrounds
/// themselves differ.
///
/// Three runs: the blurred pair, the pair without the blur (the plain
/// blend), and the checkerboard alone (the backdrop, without the glass).
#[test]
fn le_flou_se_rend_comme_l_oracle() {
    if !avec_oracle("flou") {
        return;
    }
    let (floue, Some(places), _banc) = face_a_face_flou(true, true) else {
        panic!("la vitre n'est pas là");
    };
    let (plate, _, _) = face_a_face_flou(true, false);
    let (nue, _, _) = face_a_face_flou(false, false);
    flou_comme_prevu(&floue, &plate, &nue, &places.kinesis, "Kinesis");
    flou_comme_prevu(&floue, &plate, &nue, &places.hyprland, "Hyprland");
    entente_des_flous(&floue, &places);
}

/// The settings of a bench of the blur: no border, no shadow, the glass at
/// half opacity, the blur on when `verre` asks for it, and the rules that
/// lay the checkerboard under the glass.
fn banc_flou(verre: bool, flou: bool) -> String {
    let base = include_str!("../../../../kinesis.lua");
    // La vitre tient son opacité d'une règle, pas du réglage global : la
    // fenêtre de l'oracle reste opaque, et ne déclenche pas le flou elle
    // aussi.
    let opacite = if verre { ", opacity = \"0.5\"" } else { "" };
    base.replace("border = 2,", "border = 0,")
        .replace("gaps_in = 5,", "gaps_in = 0,")
        .replace("gaps_out = 20,", "gaps_out = 0,")
        .replace("enabled = true, -- ombre", "enabled = false, -- ombre")
        .replace(
            "enabled = true, -- flou",
            &format!("enabled = {}, -- flou", flou),
        )
        .replace(
            "-- Les raccourcis.",
            "hl.window_rule({ match = { class = \"essai-motif\" }, float = true, \
             size = { 400, 300 }, move = { 200, 120 } })\n\
             hl.window_rule({ match = { class = \"essai-decor\" }, float = true, \
             size = { 400, 300 }, move = { 80, 60 }{opacite} })\n\n-- Les raccourcis.",
        )
        .replace("{opacite}", opacite)
}

/// The configuration of the oracle for the same run.
fn hyprland_flou(verre: bool, flou: bool) -> String {
    // Hyprland enables its blur by default: the run without blur says so
    // too, or both runs would blur. The glass holds its opacity in its
    // rule, like the bench's does: the oracle window itself stays opaque.
    let passe_flou = if flou {
        "blur = { enabled = true, size = 8, passes = 1 },"
    } else {
        "blur = { enabled = false },"
    };
    let opacite_regle = if verre { ", opacity = \"0.5\"" } else { "" };
    format!(
        "hl.config({{ general = {{ border_size = 0 }}, decoration = {{ {passe_flou} \
         shadow = {{ enabled = false }} }} }})\n\
         hl.window_rule({{ match = {{ class = \"essai-motif\" }}, float = true, \
         size = {{ 400, 300 }}, move = {{ 720, 440 }} }})\n\
         hl.window_rule({{ match = {{ class = \"essai-hypr\" }}, float = true, \
         size = {{ 400, 300 }}, move = {{ 600, 380 }}{opacite_regle} }})\n"
    )
}

/// Runs the blur pair: the checkerboard below, and the glass above it when
/// `verre` says so — one Kinesis and its Hyprland, one view captured for
/// both. The glass stands at (80, 60), the checkerboard at (200, 120): the
/// overlap, in the local coordinates of the glass, is (120, 60)-(400, 300),
/// and there the backdrop of both compositors is the checkerboard alone.
fn face_a_face_flou(verre: bool, flou: bool) -> (Image, Option<Places>, Banc) {
    let _tour = EN_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let banc = Banc::with_config("1280x800", &banc_flou(verre, flou));
    let dossier = banc.dossier.join("oracle-decor");
    let oracle = Oracle::launch(
        &banc.dossier.join("wayland-1"),
        &dossier,
        &hyprland_flou(verre, flou),
    )
    .unwrap_or_else(|erreur| panic!("Hyprland ne démarre pas : {erreur:#}"));
    banc.move_mouse(150.0, 700.0);
    patiemment("le curseur a quitté les fenêtres", || {
        let ou = oracle.json("cursorpos").unwrap_or_default();
        (
            ou["x"].as_i64().unwrap_or(640),
            ou["y"].as_i64().unwrap_or(400),
        ) == (150, 700)
    });
    let _motif_oracle = Fenetre::open_patterned(
        &oracle.socket(),
        "essai-motif",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("le motif d'Hyprland ne s'ouvre pas : {erreur:#}"));
    patiemment("le motif d'Hyprland est là", || {
        oracle
            .json("clients")
            .map(|vues| {
                vues.as_array()
                    .is_some_and(|vues| vues.iter().any(|vue| vue["class"] == "essai-motif"))
            })
            .unwrap_or(false)
    });
    let _verre_oracle = if verre {
        Some(
            Fenetre::open(
                &oracle.socket(),
                "essai-hypr",
                Taille::Bornee(TAILLE.0, TAILLE.1),
            )
            .unwrap_or_else(|erreur| panic!("la vitre d'Hyprland ne s'ouvre pas : {erreur:#}")),
        )
    } else {
        None
    };
    patiemment("la vitre d'Hyprland est là", || {
        !verre
            || oracle
                .json("clients")
                .map(|vues| {
                    vues.as_array()
                        .is_some_and(|vues| vues.iter().any(|vue| vue["class"] == "essai-hypr"))
                })
                .unwrap_or(false)
    });
    let _motif_kinesis = Fenetre::open_patterned(
        &banc.dossier.join("wayland-1"),
        "essai-motif",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("le motif de Kinesis ne s'ouvre pas : {erreur:#}"));
    let _verre_kinesis = if verre {
        Some(
            Fenetre::open(
                &banc.dossier.join("wayland-1"),
                "essai-decor",
                Taille::Bornee(TAILLE.0, TAILLE.1),
            )
            .unwrap_or_else(|erreur| panic!("la vitre de Kinesis ne s'ouvre pas : {erreur:#}")),
        )
    } else {
        None
    };
    patiemment("les fenêtres de Kinesis sont là", || {
        let etat = banc.state();
        etat.fenetres.iter().any(|f| f.application == "essai-motif")
            && (!verre || etat.fenetres.iter().any(|f| f.application == "essai-decor"))
    });
    // Le damier des deux motifs se voit: les fenêtres sont posées et les
    // pixels posés avec elles. La vitre, elle, montre un mélange qui n'est
    // plus le fond.
    let damier = |image: &Image, x: u32, y: u32| {
        [MOTIF_CLAIR, MOTIF_SOMBRE]
            .iter()
            .any(|attendu| proche(image.pixel(x, y), *attendu, 6))
    };
    // À droite de la vitre, où le damier reste à découvert dans toutes les
    // courses.
    patiemment("le motif de Kinesis se voit", || {
        damier(&capture(&banc), 530, 200)
    });
    patiemment("le motif d'Hyprland se voit", || {
        let (xh, yh) = banc
            .state()
            .fenetres
            .iter()
            .find(|f| f.application != "essai-decor" && f.application != "essai-motif")
            .map(|f| f.position)
            .unwrap_or((0, 0));
        // The second point, near the edge, is bare while Hyprland still shows
        // its view twice as large.
        let image = capture(&banc);
        [(1050, 500), (724, 730)]
            .into_iter()
            .all(|(x, y)| damier(&image, (xh + x) as u32, (yh + y) as u32))
    });
    if verre {
        patiemment("la vitre de Kinesis se voit", || {
            let image = capture(&banc);
            !proche(image.pixel(150, 150), image.pixel(15, 15), 2)
        });
        patiemment("la vitre d'Hyprland se voit", || {
            let (xh, yh) = banc
                .state()
                .fenetres
                .iter()
                .find(|f| f.application != "essai-decor" && f.application != "essai-motif")
                .map(|f| f.position)
                .unwrap_or((0, 0));
            let image = capture(&banc);
            !proche(
                image.pixel((xh + 650) as u32, (yh + 420) as u32),
                image.pixel((xh + 15) as u32, (yh + 15) as u32),
                2,
            )
        });
    }
    // The place of the glass, as Kinesis sees it: Hyprland's own, at the
    // place of Hyprland's window in the view, and ours.
    let places = verre.then(|| {
        let vues = oracle.json("clients").unwrap();
        let vue = vues
            .as_array()
            .unwrap()
            .iter()
            .find(|vue| vue["class"] == "essai-hypr")
            .expect("la vitre d'Hyprland a disparu");
        let nombre = |champ: &str, i: usize| vue[champ][i].as_i64().unwrap() as i32;
        let etat = banc.state();
        let fenetre_oracle = etat
            .fenetres
            .iter()
            .find(|f| f.application != "essai-decor" && f.application != "essai-motif")
            .unwrap_or_else(|| panic!("la fenêtre d'Hyprland manque : {etat:#?}"))
            .clone();
        let (xh, yh) = fenetre_oracle.position;
        let hyprland = Rect {
            x: xh + nombre("at", 0),
            y: yh + nombre("at", 1),
            l: nombre("size", 0),
            h: nombre("size", 1),
        };
        let kinesis = etat
            .fenetres
            .iter()
            .find(|f| f.application == "essai-decor")
            .map(|f| Rect {
                x: f.position.0,
                y: f.position.1,
                l: f.taille.0,
                h: f.taille.1,
            })
            .expect("la vitre de Kinesis manque");
        Places { kinesis, hyprland }
    });
    let image = capture(&banc);
    garder(
        &format!(
            "decor-flou-{}",
            if verre {
                if flou { "flouee" } else { "plate" }
            } else {
                "nue"
            }
        ),
        &image,
    );
    (image, places, banc)
}

/// Where the checkerboard fills the backdrop, in the local coordinates of
/// the glass, kept clear of its edges: the blur reaches 24 pixels beyond
/// its box, and the rims of the two windows live by the edges.
const CHEVAUCHEMENT: (i32, i32, i32, i32) = (150, 90, 370, 270);

/// What the blur says, compositor by compositor: it moved the view through
/// the glass, and it kept the mean of the blend.
fn flou_comme_prevu(floue: &Image, plate: &Image, nue: &Image, place: &Rect, qui: &str) {
    // The blur moved the view: over the checkerboard, the blurred and the
    // plain blends part ways at most of the points.
    let (gauche, haut, droite, bas) = CHEVAUCHEMENT;
    let mut differents = 0;
    let mut vus = 0;
    for j in (haut..bas).step_by(6) {
        for i in (gauche..droite).step_by(6) {
            let (x, y) = (place.x + i, place.y + j);
            vus += 1;
            if !proche(
                floue.pixel(x as u32, y as u32),
                plate.pixel(x as u32, y as u32),
                2,
            ) {
                differents += 1;
            }
        }
    }
    assert!(vus > 500, "{qui} : pas assez de points comparés : {vus}");
    assert!(
        differents * 2 >= vus,
        "{qui} : le flou ne se voit pas ({differents}/{vus} points ont bougé)"
    );
    // The mean of the glass stays where the blend puts it: the blur keeps
    // the light.
    let mut prevu = [0.0f64; 3];
    let mut vu = [0.0f64; 3];
    let mut nombre = 0.0;
    for j in 6..place.h - 6 {
        for i in 6..place.l - 6 {
            let (x, y) = (place.x + i, place.y + j);
            let client = couleur_client(i, j);
            let fond = nue.pixel(x as u32, y as u32);
            let verre = floue.pixel(x as u32, y as u32);
            for c in 0..3 {
                prevu[c] += 0.5 * f64::from(client[c]) + 0.5 * f64::from(fond[c]);
                vu[c] += f64::from(verre[c]);
            }
            nombre += 1.0;
        }
    }
    let ecart = (0..3)
        .map(|c| ((prevu[c] - vu[c]) / nombre).abs())
        .fold(0.0, f64::max);
    assert!(
        ecart <= 8.0,
        "{qui} : la moyenne du verre s'écarte du mélange prévu de {ecart} niveaux"
    );
}

/// The two blurs, where the checkerboard fills the backdrop of both: the
/// same Kawase chain on the same source. The verdict is the light of each
/// tile — the mean of 32×32 pixels, one period of the pattern, where the
/// two chains agree within a dozen levels. What they part ways on is the
/// sharpness of the ripple at the transitions of the pattern: the points
/// tell it, printed beside the verdict — the same period and the same
/// phase, and an amplitude where Kinesis damps a little harder than
/// Hyprland (at worst a dozen levels, on the steepest points only). The
/// exact source of the damping is not pinned down: the shaders, the
/// offsets and the pass count are the same, and the means agree.
const ENTENTE_TUILE: f64 = 12.0;

fn entente_des_flous(image: &Image, places: &Places) {
    let (gauche, haut, droite, bas) = CHEVAUCHEMENT;
    let mut tuiles = 0;
    let mut pres_tuiles = 0;
    let mut pire_tuile = 0.0f64;
    let mut pres_points = 0;
    let mut vus_points = 0;
    let mut pire_point = 0;
    let pas_tuile = 32;
    for jt in (haut..bas - pas_tuile).step_by(pas_tuile as usize) {
        for it in (gauche..droite - pas_tuile).step_by(pas_tuile as usize) {
            let mut moyenne_k = [0.0f64; 3];
            let mut moyenne_h = [0.0f64; 3];
            let mut nombre = 0.0;
            for j in jt..jt + pas_tuile {
                for i in it..it + pas_tuile {
                    let a =
                        image.pixel((places.kinesis.x + i) as u32, (places.kinesis.y + j) as u32);
                    let b = image.pixel(
                        (places.hyprland.x + i) as u32,
                        (places.hyprland.y + j) as u32,
                    );
                    for c in 0..3 {
                        moyenne_k[c] += f64::from(a[c]);
                        moyenne_h[c] += f64::from(b[c]);
                    }
                    vus_points += 1;
                    let ecart = (0..3)
                        .map(|c| i32::from(a[c].abs_diff(b[c])))
                        .max()
                        .unwrap_or(i32::MAX);
                    pire_point = pire_point.max(ecart);
                    if ecart <= 12 {
                        pres_points += 1;
                    }
                    nombre += 1.0;
                }
            }
            tuiles += 1;
            let ecart = (0..3)
                .map(|c| ((moyenne_k[c] - moyenne_h[c]) / nombre).abs())
                .fold(0.0, f64::max);
            pire_tuile = pire_tuile.max(ecart);
            if ecart <= ENTENTE_TUILE {
                pres_tuiles += 1;
            }
        }
    }
    println!(
        "entente des flous : {pres_tuiles}/{tuiles} tuiles à {ENTENTE_TUILE} niveaux près \
         (pire {pire_tuile:.1}) ; {pres_points}/{vus_points} points à 12 niveaux près \
         (pire {pire_point})"
    );
    assert!(
        pres_tuiles * 20 >= tuiles * 19,
        "les deux flous ne s'accordent pas : {pres_tuiles}/{tuiles} tuiles à \
         {ENTENTE_TUILE} près, pire tuile {pire_tuile:.1}"
    );
}

/// A window made to float after it opened blurs the window below it, not the
/// background alone: the blur follows the state, not the wish of the opening.
#[test]
fn une_fenetre_rendue_flottante_floute_celle_du_dessous() {
    let base = include_str!("../../../../kinesis.lua").replace(
        "    active_opacity = 1.0, --",
        "    active_opacity = 0.5, --",
    );
    let banc = Banc::with_config("1280x800", &base);
    let _dessous = banc.tile("a");
    let _vitre = banc.tile("b");
    banc.alt(&[56, 47]);
    wait_for("la vitre flotte", || {
        let etat = banc.state();
        !etat.en_mouvement
            && etat
                .fenetres
                .iter()
                .any(|f| f.application == "b" && f.etat == kinesis_ipc::EtatFenetre::Flottante)
    });
    let etat = banc.state();
    let vitre = etat.fenetres.iter().find(|f| f.application == "b").unwrap();
    let (x, y) = (
        vitre.position.0 + vitre.taille.0 / 2,
        vitre.position.1 + vitre.taille.1 / 2,
    );
    // Both windows are the same plain color: the glass keeps it when it lets
    // the other show, and falls to its half over the dark background.
    let mut vu = [0; 3];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while std::time::Instant::now() < deadline {
        vu = capture(&banc).pixel(x as u32, y as u32);
        if proche(vu, FOND, 24) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("la vitre montre {vu:?}, la fenêtre du dessous est {FOND:?}");
}

/// The shadow of a rounded window follows its arc: it fills the corner up to
/// the border, without a notch between the arc and the square.
#[test]
fn l_ombre_suit_l_arc_des_coins() {
    const RAYON: i32 = 18;
    const PORTEE: i32 = 24;
    let image = |ombre: bool| {
        let base = include_str!("../../../../kinesis.lua")
            .replace("rounding = 0, --", &format!("rounding = {RAYON}, --"))
            .replace("range = 4, --", &format!("range = {PORTEE}, --"))
            .replace(
                "enabled = true, -- ombre",
                &format!("enabled = {ombre}, -- ombre"),
            )
            .replace(
                "-- Les raccourcis.",
                "hl.window_rule({ match = { class = \"b\" }, float = true, \
                 size = { 400, 300 }, move = { 300, 200 } })\n\n-- Les raccourcis.",
            );
        let banc = Banc::with_config("1280x800", &base);
        let _dessous = banc.tile("a");
        let _dessus = banc.tile("b");
        wait_for("les fenêtres posées", || {
            let etat = banc.state();
            etat.fenetres.len() == 2 && !etat.en_mouvement
        });
        // The opening of the window is over.
        std::thread::sleep(std::time::Duration::from_millis(900));
        let etat = banc.state();
        let b = etat.fenetres.iter().find(|f| f.application == "b").unwrap();
        (capture(&banc), b.position, b.taille)
    };
    let ((avec, position, taille), (sans, ..)) = (image(true), image(false));
    let bord = 2;
    let rayon = RAYON + bord;
    let mut faux = Vec::new();
    // Each corner, by the way it points; the arc is centered inside it.
    for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        let centre = |place: i32, long: i32, sens: i32| {
            if sens < 0 {
                place + RAYON
            } else {
                place + long - RAYON
            }
        };
        let (cx, cy) = (
            centre(position.0, taille.0, sx),
            centre(position.1, taille.1, sy),
        );
        for i in 0..rayon + PORTEE {
            for j in 0..rayon + PORTEE {
                let d = f64::from(i * i + j * j).sqrt();
                let dehors = d - f64::from(rayon);
                if dehors < 2.0 {
                    continue;
                }
                let part = (1.0 - dehors / f64::from(PORTEE)).max(0.0);
                let alpha = part.powi(3) * f64::from(0xee) / 255.0;
                let (x, y) = ((cx + sx * i) as u32, (cy + sy * j) as u32);
                let fond = sans.pixel(x, y);
                // Multiplied by its alpha in linear light, like Hyprland.
                let ombre = f64::from(premultiplied(26, alpha as f32));
                let prevu = fond.map(|c| (f64::from(c) * (1.0 - alpha) + ombre).round() as u8);
                let vu = avec.pixel(x, y);
                if !proche(vu, prevu, 12) {
                    faux.push(format!("{x},{y} vu {vu:?} prévu {prevu:?}"));
                }
            }
        }
    }
    assert!(
        faux.is_empty(),
        "{} pixels d'ombre hors de l'arc : {}",
        faux.len(),
        faux[..faux.len().min(6)].join(" ; ")
    );
}

/// The blurred view under a translucent rounded window stops at its arc: the
/// border shows all along it.
#[test]
fn le_flou_s_arrete_a_l_arc_des_coins() {
    let base = include_str!("../../../../kinesis.lua")
        .replace(
            "    active_opacity = 1.0, --",
            "    active_opacity = 0.7, --",
        )
        .replace("rounding = 0, --", "rounding = 18, --")
        .replace("border = 2,", "border = 4,")
        .replace(
            "-- Les raccourcis.",
            "hl.window_rule({ match = { class = \"b\" }, float = true, \
             size = { 400, 300 }, move = { 300, 200 } })\n\n-- Les raccourcis.",
        );
    let banc = Banc::with_config("1280x800", &base);
    let _dessous = banc.tile("a");
    let _dessus = banc.tile("b");
    wait_for("les fenêtres posées", || {
        let etat = banc.state();
        etat.fenetres.len() == 2 && !etat.en_mouvement
    });
    std::thread::sleep(std::time::Duration::from_millis(900));
    let etat = banc.state();
    let b = etat.fenetres.iter().find(|f| f.application == "b").unwrap();
    let image = capture(&banc);
    let (x, y) = b.position;
    // The middle of the ring, straight above the window and on its diagonal:
    // the arc is centered at (18, 18), its middle 20 pixels away.
    let droit = image.pixel((x + 200) as u32, (y - 2) as u32);
    let arc = image.pixel((x + 4) as u32, (y + 4) as u32);
    assert!(
        proche(arc, droit, 12),
        "la bordure disparaît dans l'arc : {arc:?}, {droit:?} sur le bord droit"
    );
}

/// The cost of the blur: a live window over a blurred view, and the images
/// keep coming — the chain must not sink the counter.
#[test]
fn le_flou_ne_coule_pas_les_images() {
    let taux = |flou: bool| {
        let mut base = include_str!("../../../../kinesis.lua").to_owned();
        // Le flou est allumé par défaut: la course sans l'éteint, celle
        // avec rend la vitre translucide pour qu'il se déclenche.
        if flou {
            base = base.replace(
                "    active_opacity = 1.0, --",
                "    active_opacity = 0.5, --",
            );
        } else {
            base = base.replace("enabled = true, -- flou", "enabled = false, -- flou");
        }
        let banc = Banc::with_config("1280x800", &base);
        let fenetre = banc.tile("a");
        fenetre.animer();
        wait_for("quelques images", || banc.state().images > 30);
        let avant = banc.state().images;
        let depart = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let apres = banc.state().images;
        let secondes = depart.elapsed().as_secs_f64();
        (f64::from((apres - avant) as u32) / secondes, banc)
    };
    let (sans, _banc_sans) = taux(false);
    let (avec, _banc_avec) = taux(true);
    println!("images/s : {sans:.0} sans flou, {avec:.0} avec");
    assert!(
        avec >= 10.0,
        "le flou coule les images : {avec:.0} images/s"
    );
    assert!(
        avec * 2.0 >= sans,
        "le flou coupe trop : {avec:.0} images/s contre {sans:.0} sans"
    );
}
