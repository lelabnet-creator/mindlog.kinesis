//! The opening of the windows (REN-1): Kinesis fades them in and pops them
//! in along the curve the leaves of `hl.animation` declare, the way the
//! pinned sources of Hyprland do. The verdict, side by side:
//!
//! - Kinesis, against the declared curve itself, recomputed here
//!   independently — the percent of the animation runs as the `getPercent`
//!   of the hyprutils of the pinned tree runs it (elapsed milliseconds
//!   divided by 100, divided by the speed), the value is the height of the
//!   bezier at that abscissa, and the start of the animation on the essai's
//!   clock is fitted (`tau`) before the gap is judged;
//! - the oracle nested beside it, for the animation itself: it rises,
//!   grows and settles.
//!
//! The exact gap with the oracle, and it is a real one: the installed
//! Hyprland 0.57.2 animates its opening on its internal default spring,
//! barely changed by the `windowsIn` leaf we declare — its speed has no
//! effect on it, and neither has `enabled = false` (both tried, the samples
//! in the history of this file say so) — while the pinned tree branches the
//! opening on `windowsIn` (Window.cpp, `m_realPosition->setConfig(..)`) and
//! resolves the curve as `getPercent` says. The declared curve is therefore
//! judged on Kinesis alone; the oracle is judged for having an animated,
//! monotonic, settling opening.

use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Oracle, Taille};

use crate::banc::{Banc, Image, wait_for};

/// What the client draws: a blue field, an orange rim.
const FOND: [u8; 3] = [0x20, 0x60, 0xa0];
const TAILLE: (i32, i32) = (400, 300);

/// One sample of an opening: the times on the essai's clock just before and
/// just after the capture, the alpha of the window read at its center, and
/// the width of the window at that row. The image is from somewhere between
/// the two times: far apart on a busy machine, they must not count as late.
#[derive(Clone, Copy)]
struct Echantillon {
    avant: f64,
    t: f64,
    alpha: f64,
    largeur: f64,
}

/// The alpha of the window at this point: the client's blue carried part of
/// the way to the background. Only the channels where the client really
/// stands out of the background speak — the others would let a line of
/// noise outweigh them.
fn alpha_lu(image: &Image, x: u32, y: u32, fond: [u8; 3]) -> f64 {
    let vu = image.pixel(x, y);
    let (somme, poids) = (0..3)
        .map(|c| (f64::from(FOND[c]) - f64::from(fond[c])).abs())
        .enumerate()
        .filter(|(_, ecart)| *ecart >= 60.0)
        .fold((0.0, 0.0), |(somme, poids), (c, ecart)| {
            (
                somme + (f64::from(vu[c]) - f64::from(fond[c])) / ecart * (ecart / 255.0),
                poids + ecart / 255.0,
            )
        });
    if poids < 0.2 {
        return f64::NAN;
    }
    somme / poids
}

/// The width of the window at this row: from the first to the last pixel
/// that is not the background, along the row.
fn largeur_lue(image: &Image, y: u32, x0: u32, x1: u32, fond: [u8; 3]) -> f64 {
    let mut premier = None;
    let mut dernier = None;
    for x in x0..x1 {
        let vu = image.pixel(x, y);
        if !vu
            .iter()
            .zip(fond)
            .all(|(a, b)| i32::from(*a).abs_diff(i32::from(b)) <= 6)
        {
            premier.get_or_insert(x);
            dernier = Some(x);
        }
    }
    match (premier, dernier) {
        (Some(p), Some(d)) => f64::from(d - p + 1),
        _ => 0.0,
    }
}

/// The height of the bezier at this abscissa — the same curve as the one
/// the compositor reads, written here apart: an independent check.
fn hauteur_bezier(points: [(f64, f64); 2], x: f64) -> f64 {
    if x >= 1.0 {
        return 1.0;
    }
    if x <= 0.0 {
        return 0.0;
    }
    let valeur = |t: f64| {
        let reste = 1.0 - t;
        (
            3.0 * reste * reste * t * points[0].0 + 3.0 * reste * t * t * points[1].0 + t * t * t,
            3.0 * reste * reste * t * points[0].1 + 3.0 * reste * t * t * points[1].1 + t * t * t,
        )
    };
    // x(t) est croissante: dichotomie sur t.
    let (mut bas, mut haut) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let milieu = (bas + haut) / 2.0;
        if valeur(milieu).0 < x {
            bas = milieu;
        } else {
            haut = milieu;
        }
    }
    valeur((bas + haut) / 2.0).1
}

/// The best start of the animation on the essai's clock, and the worst gap
/// between the samples and the curve at that start, for an animation whose
/// percent runs at `100 * speed` ms.
fn ajuste(echantillons: &[Echantillon], points: [(f64, f64); 2], vitesse: f64) -> (f64, f64) {
    let duree = 100.0 * vitesse / 1000.0;
    let mut meilleur_tau = 0.0;
    let mut pire_min = f64::INFINITY;
    let premier = echantillons.first().map(|e| e.t).unwrap_or(0.0);
    let dernier = echantillons.last().map(|e| e.t).unwrap_or(0.0);
    let mut tau = premier - 0.4;
    while tau <= dernier + 0.05 {
        let mut pire = 0.0f64;
        for e in echantillons {
            let hauteur = |t: f64| hauteur_bezier(points, ((t - tau) / duree).clamp(0.0, 1.0));
            pire = pire.max(outside(e.alpha, hauteur(e.avant), hauteur(e.t)));
        }
        if pire < pire_min {
            pire_min = pire;
            meilleur_tau = tau;
        }
        tau += 0.005;
    }
    (meilleur_tau, pire_min)
}

/// How far a value stands outside of these bounds.
fn outside(valeur: f64, bas: f64, haut: f64) -> f64 {
    (bas - valeur).max(valeur - haut).max(0.0)
}

fn avec_oracle(nom: &str) -> bool {
    if Oracle::available() {
        return true;
    }
    eprintln!("Hyprland ou bwrap absent : {nom} non comparé");
    false
}

static EN_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The configuration of Kinesis for an opening: the curve, the leaf, and a
/// rule that floats the window at a fixed place.
fn banc_anim(vitesse: u32, points: [(f64, f64); 2]) -> String {
    let base = include_str!("../../../../kinesis.lua");
    let courbe = format!(
        "hl.curve(\"essai\", {{ type = \"bezier\", points = {{ {{ {}, {} }}, {{ {}, {} }} }} }})\n",
        points[0].0, points[0].1, points[1].0, points[1].1
    );
    let feuille = format!(
        "hl.animation({{ leaf = \"windowsIn\", enabled = true, speed = {vitesse}, bezier = \"essai\" }})\n"
    );
    let regle = "hl.window_rule({ match = { class = \"essai-anim\" }, float = true, size = { 400, 300 }, move = { 80, 60 } })\n";
    base.replace("bordure = 2,", "bordure = 0,")
        .replace("entre = 5,", "entre = 0,")
        .replace("autour = 20,", "autour = 0,")
        .replace(
            "-- Les raccourcis.",
            &format!("{courbe}{feuille}{regle}\n-- Les raccourcis."),
        )
}

/// The configuration of the oracle for the same opening.
fn hyprland_anim(vitesse: u32, points: [(f64, f64); 2]) -> String {
    let courbe = format!(
        "hl.curve(\"essai\", {{ type = \"bezier\", points = {{ {{ {}, {} }}, {{ {}, {} }} }} }})\n",
        points[0].0, points[0].1, points[1].0, points[1].1
    );
    let feuille = format!(
        "hl.animation({{ leaf = \"windowsIn\", enabled = true, speed = {vitesse}, bezier = \"essai\" }})\n"
    );
    let regle = "hl.window_rule({ match = { class = \"essai-anim\" }, float = true, size = { 400, 300 }, move = { 600, 380 } })\n";
    let socle = "hl.config({ general = { border_size = 0 }, animations = { enabled = true }, decoration = { shadow = { enabled = false } } })\n";
    format!("{socle}{courbe}{feuille}{regle}")
}

#[test]
fn les_courbes_font_l_ouverture() {
    let _tour = EN_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let vitesse = 20.0f64;
    let points = [(0.1, 0.3), (0.4, 0.9)];
    let banc = Banc::with_animations("1280x800", &banc_anim(20, points));
    let avant = banc.capture();
    let depart = Instant::now();
    let _fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        "essai-anim",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("la fenêtre ne s'ouvre pas : {erreur:#}"));
    let (x, y) = (80, 60);
    let (xu, yu) = (x as u32, y as u32);
    let fond = avant.pixel(xu.saturating_sub(6), yu.saturating_sub(6));
    // The rise, sampled: the alpha at the center (the window stands about
    // it for the whole popin), the width along the middle row.
    let mut echantillons = Vec::new();
    while depart.elapsed() < Duration::from_millis(3200) {
        let avant = depart.elapsed().as_secs_f64();
        let image = banc.capture();
        let t = depart.elapsed().as_secs_f64();
        let alpha = alpha_lu(&image, xu + 200, yu + 150, fond);
        let largeur = largeur_lue(&image, yu + 150, xu.saturating_sub(20), xu + 440, fond);
        if !alpha.is_nan() {
            echantillons.push(Echantillon {
                avant,
                t,
                alpha,
                largeur,
            });
        }
        if alpha >= 0.999 && t > 1.2 {
            break;
        }
    }
    assert!(
        echantillons.len() >= 8,
        "pas assez de captures pendant l'ouverture : {}",
        echantillons.len()
    );
    let montee = echantillons
        .iter()
        .filter(|e| e.alpha > 0.02 && e.alpha < 0.98)
        .count();
    assert!(
        montee >= 3,
        "l'ouverture n'a pas d'états intermédiaires vus ({montee})"
    );
    for paire in echantillons.windows(2) {
        assert!(
            paire[1].alpha + 0.05 >= paire[0].alpha,
            "l'alpha retombe : {:.3} puis {:.3}",
            paire[0].alpha,
            paire[1].alpha
        );
    }
    let (tau, ecart) = ajuste(&echantillons, points, vitesse);
    println!(
        "ouverture : tau {tau:.3}s, écart max {ecart:.3} sur {} échantillons",
        echantillons.len()
    );
    assert!(
        ecart <= 0.12,
        "l'ouverture ne suit pas la courbe déclarée : écart max {ecart:.3}"
    );
    // The size follows the same curve: the width of the popin, from 5
    // pixels about the center to the whole window.
    for e in &echantillons {
        if e.alpha < 0.05 || e.alpha > 0.95 {
            continue;
        }
        let attendue = |t: f64| {
            let pourcent = ((t - tau) / (100.0 * vitesse / 1000.0)).clamp(0.0, 1.0);
            5.0 + 395.0 * hauteur_bezier(points, pourcent)
        };
        let (bas, haut) = (attendue(e.avant), attendue(e.t));
        assert!(
            outside(e.largeur, bas, haut) <= 40.0,
            "la taille ne suit pas la courbe : {:.0} à t={:.3}, attendu {bas:.0} à {haut:.0}",
            e.largeur,
            e.t
        );
    }
    // Settled: the last image shows the whole window, opaque.
    let derniere = echantillons.last().unwrap();
    assert!(
        derniere.alpha > 0.98,
        "l'ouverture ne finit pas opaque : {:.3}",
        derniere.alpha
    );
    assert!(
        (derniere.largeur - 406.0).abs() <= 10.0,
        "l'ouverture ne finit pas entière : {:.0}",
        derniere.largeur
    );
    let etat = banc.state();
    let posee = etat
        .fenetres
        .iter()
        .find(|f| f.application == "essai-anim")
        .unwrap();
    assert_eq!(
        (posee.taille.0, posee.taille.1),
        TAILLE,
        "posée à sa taille"
    );
}

#[test]
fn l_oracle_anime_son_ouverture() {
    if !avec_oracle("anim") {
        return;
    }
    let _tour = EN_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let vitesse = 20;
    let points = [(0.1, 0.3), (0.4, 0.9)];
    let banc = Banc::with_config("1280x800", &banc_anim(vitesse, points));
    let dossier = banc.dossier.join("oracle-anim");
    let oracle = Oracle::launch(
        &banc.dossier.join("wayland-1"),
        &dossier,
        &hyprland_anim(vitesse, points),
    )
    .unwrap_or_else(|erreur| panic!("Hyprland ne démarre pas : {erreur:#}"));
    banc.move_mouse(150.0, 700.0);
    let avant = banc.capture();
    let depart = Instant::now();
    let _fenetre = Fenetre::open(
        &oracle.socket(),
        "essai-anim",
        Taille::Bornee(TAILLE.0, TAILLE.1),
    )
    .unwrap_or_else(|erreur| panic!("la fenêtre d'Hyprland ne s'ouvre pas : {erreur:#}"));
    wait_for("la fenêtre est là", || {
        oracle
            .json("clients")
            .map(|vues| {
                vues.as_array()
                    .is_some_and(|vues| vues.iter().any(|vue| vue["class"] == "essai-anim"))
            })
            .unwrap_or(false)
    });
    let (xh, yh) = banc
        .state()
        .fenetres
        .iter()
        .find(|f| f.application != "essai-anim")
        .map(|f| f.position)
        .unwrap();
    let vue = oracle.json("clients").unwrap();
    let at = |i: usize| {
        vue.as_array()
            .unwrap()
            .iter()
            .find(|vue| vue["class"] == "essai-anim")
            .unwrap()["at"][i]
            .as_i64()
            .unwrap() as i32
    };
    let (x, y) = (xh + at(0), yh + at(1));
    let (xu, yu) = (x.max(6) as u32, y.max(6) as u32);
    let fond = avant.pixel(xu - 6, yu - 6);
    let mut montees = 0;
    let mut alpha_precedent = 0.0;
    let mut premiere_largeur = None;
    let mut derniere_largeur = 0.0;
    let mut dernier_alpha = 0.0;
    while depart.elapsed() < Duration::from_millis(2500) {
        let image = banc.capture();
        let alpha = alpha_lu(&image, xu + 200, yu + 150, fond);
        if alpha.is_nan() {
            continue;
        }
        let largeur = largeur_lue(&image, yu + 150, xu.saturating_sub(20), xu + 440, fond);
        premiere_largeur.get_or_insert(largeur);
        derniere_largeur = largeur;
        if alpha > alpha_precedent + 0.02 {
            montees += 1;
        }
        alpha_precedent = alpha.max(alpha_precedent);
        dernier_alpha = alpha;
    }
    assert!(
        montees >= 2,
        "l'ouverture d'Hyprland ne monte pas ({montees} montées vues)"
    );
    assert!(
        dernier_alpha > 0.95,
        "l'ouverture d'Hyprland ne finit pas opaque : {dernier_alpha:.3}"
    );
    let premiere_largeur = premiere_largeur.unwrap_or(0.0);
    assert!(
        premiere_largeur < derniere_largeur - 100.0,
        "l'ouverture d'Hyprland ne grandit pas : {premiere_largeur:.0} puis {derniere_largeur:.0}"
    );
    assert!(
        derniere_largeur >= 400.0,
        "l'ouverture d'Hyprland ne finit pas entière : {derniere_largeur:.0}"
    );
}
