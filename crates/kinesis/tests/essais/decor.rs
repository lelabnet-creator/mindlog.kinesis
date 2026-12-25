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
}

impl Config {
    fn carres() -> Self {
        Self {
            nom: "carres",
            arrondis: 0,
            ombre: None,
            opacite_active: 1.0,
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
            format!("active_opacity = {},", self.opacite_active)
        };
        format!(
            "hl.config({{ general = {{ border_size = 0 }}, decoration = {{ {arrondis}{opacite}{ombre} }} }})\n\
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
    base.replace("bordure = 2,", "bordure = 0,")
        // No gaps: the window of Hyprland takes the whole cell, the size its
        // own monitor asks for, without a resize to lose on the way.
        .replace("entre = 5,", "entre = 0,")
        .replace("autour = 20,", "autour = 0,")
        .replace(
            "arrondis = 0, --",
            &format!("arrondis = {}, --", config.arrondis),
        )
        .replace(
            "opacite_active = 1.0, --",
            &format!("opacite_active = {}, --", config.opacite_active),
        )
        .replace(
            "actif = true, -- ombre",
            &format!("actif = {}, -- ombre", config.ombre.is_some()),
        )
        .replace("portee = 4, --", &format!("portee = {}, --", portee))
        .replace(
            "puissance = 3.0, -- vitesse",
            &format!("puissance = {}, -- vitesse", puissance),
        )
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
    // Invisible or pale, the windows do not show the plain client: the
    // wait is only for the full one.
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

/// The shadow. Kinesis, against the falloff of Hyprland's own shader
/// (`shadow.glsl`), fed with the background the same compositor showed
/// without it. Hyprland, existence and direction only: nested in Kinesis,
/// its shadow pass comes out of its own framebuffer composited with a matte,
/// and the pixels then drift past the ceiling of the blend of its own color
/// — an artifact of the bench, not of the falloff, which is the code of
/// reference here.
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
    let mut demis = 0;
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
            let prevu = [
                ((fond[0] as f32) * (1.0 - alpha) + sr as f32 * alpha).round() as u8,
                ((fond[1] as f32) * (1.0 - alpha) + sg as f32 * alpha).round() as u8,
                ((fond[2] as f32) * (1.0 - alpha) + sb as f32 * alpha).round() as u8,
            ];
            let vu = image.pixel(x as u32, y as u32);
            if qui == "Kinesis" {
                vus += 1;
                if !proche(vu, prevu, 6) {
                    faux += 1;
                    if echantillons.len() < 6 {
                        echantillons.push(format!(
                            "{x},{y} vu {vu:?} prévu {prevu:?} (fond {fond:?}, alpha {alpha:.2})"
                        ));
                    }
                }
            } else {
                // Existence and direction: the ring moved towards the color
                // of the shadow, where the falloff says it should. (On this
                // background the shadow color is lighter than the one of the
                // desktop: the ring gets brighter, not darker.)
                if alpha > 0.3 {
                    vus += 1;
                    let vers = (0..3)
                        .all(|c| (vu[c].abs_diff(sr) as i32) <= (fond[c].abs_diff(sr) as i32) + 1);
                    let bouge = (0..3).any(|c| {
                        i32::from(fond[c]) - i32::from(vu[c]) <= -2
                            || i32::from(fond[c]) - i32::from(vu[c]) >= 2
                    });
                    if !(vers && bouge) {
                        demis += 1;
                    }
                }
            }
        }
    }
    if qui == "Kinesis" {
        assert!(
            faux <= vus / 20,
            "{qui} : {faux} pixels d'ombre sur {vus} ne suivent pas le fondu de Hyprland : {}",
            echantillons.join(" ; ")
        );
    } else {
        assert!(
            vus > 1000 && demis <= vus / 4,
            "{qui} : l'ombre ne s'assombrit pas comme elle doit ({demis} sur {vus})"
        );
    }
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
    });
    let (opaques, _, _) = face_a_face(&Config::carres());
    opacite_comme_prevue(&image, &opaques, &carres, &places.kinesis, "Kinesis");
    opacite_comme_prevue(&image, &opaques, &carres, &places.hyprland, "Hyprland");
}
