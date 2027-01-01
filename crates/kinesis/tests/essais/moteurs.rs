//! The two renderers draw the same image (DISP-6): each scene is played twice,
//! once on GLES and once on wgpu, and the two captures are compared.
//!
//! Nothing of the scenes moves with the clock: what differs between the two
//! comes from the renderer alone.

use std::path::Path;

use kinesis_banc::{Fenetre, Taille};

use crate::banc::{Banc, Image, wait_for};
use crate::protocoles::reperes::ask;

const VARIABLE: &str = "KINESIS_RENDU";

/// How far a color may be from its twin: each renderer rounds in its own
/// way, a pass at a time, and the blur has up to ten of them.
const TOLERANCE: usize = 2;
/// The grain of the blur is a hash: the last bit of a place changes it
/// whole. It moves a color by its strength at most, `noise` below, and that
/// for one pixel in ten thousand.
const GRAIN: usize = 5;
const PARMI: usize = 10_000;

/// The shipped configuration, with the decor that draws the most.
fn configuration() -> String {
    format!(
        "{}\nhl.config({{
            general = {{
                border_size = 3, gaps_in = 12, gaps_out = 24,
                col = {{ active_border = {{
                    colors = {{ \"rgba(33ccffee)\", \"rgba(ff5599ee)\" }}, angle = 45 }} }},
            }},
            decoration = {{
                rounding = 14, rounding_power = 2.4,
                active_opacity = 0.7, inactive_opacity = 0.85,
                blur = {{ enabled = true, size = 6, passes = 3, noise = 0.02,
                    contrast = 1.1, brightness = 0.9, vibrancy = 0.3 }},
                shadow = {{ enabled = true, range = 24, render_power = 3 }},
            }},
        }})\n",
        include_str!("../../../../kinesis.lua")
    )
}

fn settled(banc: &Banc) {
    wait_for("la vue est posée", || !banc.state().en_mouvement);
}

fn dispatch(banc: &Banc, quoi: &str) {
    assert_eq!(ask(banc, &format!("dispatch {quoi}")), "ok", "{quoi}");
}

/// A scene: what to do, and the windows to keep until the capture.
type Scene = fn(&Banc) -> Vec<Fenetre>;

/// Tiles, and a window over them: shadow, border, corners, blur.
fn stacked(banc: &Banc) -> Vec<Fenetre> {
    let damier = Fenetre::open_patterned(
        &banc.dossier.join("wayland-1"),
        "damier",
        Taille::Suivie(400, 300),
    );
    wait_for("le damier est là", || !banc.state().fenetres.is_empty());
    vec![
        damier.unwrap(),
        banc.tile("tuile"),
        banc.window("flottante", (500, 360)),
    ]
}

/// A group and its band of tabs, with their titles.
fn grouped(banc: &Banc) -> Vec<Fenetre> {
    let fenetres = vec![banc.tile("premier"), banc.tile("second")];
    dispatch(banc, "hl.dsp.focus({ direction = \"left\" })");
    dispatch(banc, "hl.dsp.group.toggle()");
    dispatch(banc, "hl.dsp.focus({ direction = \"right\" })");
    dispatch(banc, "hl.dsp.window.move({ into_group = \"left\" })");
    fenetres
}

/// The atlas: the screens seen from afar, on the plane or on their ball.
fn from_afar(banc: &Banc) -> Vec<Fenetre> {
    let fenetres = stacked(banc);
    settled(banc);
    dispatch(banc, "kinesis.dsp.atlas()");
    fenetres
}

/// The zoom, which draws everything again from closer.
fn up_close(banc: &Banc) -> Vec<Fenetre> {
    let fenetres = stacked(banc);
    settled(banc);
    dispatch(banc, "kinesis.dsp.zoom_in()");
    fenetres
}

fn play(moteur: &str, taille: &str, configuration: &str, scene: Scene) -> (Image, String) {
    let banc = Banc::with_variables(taille, configuration, &[(VARIABLE, moteur)]);
    banc.move_mouse(5.0, 5.0);
    let fenetres = scene(&banc);
    settled(&banc);
    // The last buffer of each client may still be on its way.
    let mut image = banc.capture();
    wait_for("l'image ne change plus", || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        let suite = banc.capture();
        let pareille = suite.pixels == image.pixels;
        image = suite;
        pareille
    });
    drop(fenetres);
    (image, banc.journal())
}

/// No Vulkan here: nothing to compare.
fn without_vulkan(journal: &str) -> bool {
    let absent = journal.contains("wgpu indisponible");
    assert!(absent || journal.contains("rendu par wgpu"), "{journal}");
    if absent {
        eprintln!("sans Vulkan sur cette machine : comparaison sautée");
    }
    absent
}

fn compare(nom: &str, taille: &str, configuration: &str, scene: Scene) {
    let ((gles, autre), (wgpu, journal)) = std::thread::scope(|fils| {
        let gles = fils.spawn(|| play("gles", taille, configuration, scene));
        let wgpu = play("wgpu", taille, configuration, scene);
        (gles.join().unwrap(), wgpu)
    });
    if without_vulkan(&journal) {
        return;
    }
    assert!(!journal.contains("ERROR"), "{journal}");
    assert_eq!((gles.largeur, gles.hauteur), (wgpu.largeur, wgpu.hauteur));
    let couleurs: std::collections::HashSet<_> = gles.pixels.as_chunks::<4>().0.iter().collect();
    assert!(couleurs.len() > 50, "{nom} : rien à comparer");
    let mut ecarts = [0_usize; 256];
    let paires = gles.pixels.as_chunks::<4>().0.iter();
    for (a, b) in paires.zip(wgpu.pixels.as_chunks::<4>().0) {
        let pire = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
        ecarts[usize::from(pire.unwrap_or(0))] += 1;
    }
    let compte: Vec<_> = (1..256).filter(|&un| ecarts[un] > 0).collect();
    let dits: Vec<_> = compte.iter().map(|&un| (un, ecarts[un])).collect();
    eprintln!(
        "{nom} : {} pixels, même carte {}, écarts {dits:?}",
        gles.pixels.len() / 4,
        same_card(&autre, &journal)
    );
    if let Ok(dossier) = std::env::var("KINESIS_ESSAI_IMAGES") {
        save(&gles, &Path::new(&dossier).join(format!("{nom}-gles.png")));
        save(&wgpu, &Path::new(&dossier).join(format!("{nom}-wgpu.png")));
    }
    let pire = compte.last().copied().unwrap_or(0);
    let grains: usize = ecarts[TOLERANCE + 1..].iter().sum();
    // With several cards, each renderer may have taken its own, and cards do
    // not filter alike: what the reference images tolerate, then.
    let assez = if same_card(&autre, &journal) {
        pire <= GRAIN && grains <= gles.pixels.len() / 4 / PARMI
    } else {
        ecarts[4..].iter().sum::<usize>() <= gles.pixels.len() / 4 / 1000
    };
    assert!(assez, "{nom} : écarts {dits:?}");
}

/// True when both renderers drew on the same card.
fn same_card(gles: &str, wgpu: &str) -> bool {
    let carte = |journal: &str, moteur: &str| {
        let suite = journal.split_once(&format!("rendu par {moteur} sur "))?.1;
        Some(suite.lines().next()?.to_owned())
    };
    let sienne = carte(wgpu, "wgpu");
    sienne.is_some() && sienne == carte(gles, "gles")
}

fn save(image: &Image, vers: &Path) {
    let fichier = std::fs::File::create(vers).unwrap();
    let mut png = png::Encoder::new(fichier, image.largeur, image.hauteur);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut ecrit = png.write_header().unwrap();
    ecrit.write_image_data(&image.pixels).unwrap();
}

#[test]
fn a_decorated_desktop_is_the_same() {
    compare("bureau", "1280x800", &configuration(), stacked);
}

#[test]
fn a_fractional_scale_is_the_same() {
    compare("echelle", "1600x1000@1.5", &configuration(), stacked);
}

#[test]
fn tabs_and_their_titles_are_the_same() {
    compare("onglets", "1280x800", &configuration(), grouped);
}

#[test]
fn a_closer_view_is_the_same() {
    compare("zoom", "1280x800", &configuration(), up_close);
}

#[test]
fn the_atlas_is_the_same() {
    compare("atlas", "1280x800", &configuration(), from_afar);
}

#[test]
fn the_globe_is_the_same() {
    let configuration = format!(
        "{}\nhl.workspace_rule({{ workspace = \"m[KINESIS-1]\", layout = \"dwindle\",
            workspaces = 3, universe = \"globe\" }})\n",
        configuration()
    );
    compare("globe", "1280x800", &configuration, from_afar);
}

/// The setting alone is enough, and the session starts on what it says.
#[test]
fn the_setting_chooses_the_renderer() {
    let configuration =
        include_str!("../../../../kinesis.lua").replace("backend = \"gles\"", "backend = \"wgpu\"");
    let banc = Banc::with_variables("800x600", &configuration, &[(VARIABLE, "")]);
    let _tuile = banc.tile("tuile");
    settled(&banc);
    let image = banc.capture();
    if without_vulkan(&banc.journal()) {
        return;
    }
    let [x, y, l, h] = banc.place("tuile").map(|un| un as u32);
    assert_eq!(image.pixel(x + l / 2, y + h / 2), [0x20, 0x60, 0xa0]);
}

/// Without Vulkan, the session starts all the same, on GLES, and says so.
#[test]
fn without_vulkan_gles_draws() {
    let sans = [(VARIABLE, "wgpu"), ("VK_DRIVER_FILES", "/dev/null")];
    let banc = Banc::with_variables("800x600", include_str!("../../../../kinesis.lua"), &sans);
    let _tuile = banc.tile("tuile");
    settled(&banc);
    let image = banc.capture();
    let journal = banc.journal();
    assert!(journal.contains("wgpu indisponible"), "{journal}");
    let [x, y, l, h] = banc.place("tuile").map(|un| un as u32);
    assert_eq!(image.pixel(x + l / 2, y + h / 2), [0x20, 0x60, 0xa0]);
}

/// The two renderers under the same load, for docs/WGPU.md. `cargo test
/// --release -p kinesis --test essais moteurs::measures -- --ignored
/// --nocapture`, alone on the machine.
#[test]
#[ignore = "une mesure, pas un essai"]
fn measures() {
    let nombres: Vec<usize> = std::env::var("KINESIS_MESURES").map_or_else(
        |_| vec![1, 10, 50, 100],
        |texte| texte.split(',').filter_map(|un| un.parse().ok()).collect(),
    );
    for nombre in nombres {
        for moteur in ["gles", "wgpu"] {
            measure(moteur, nombre);
        }
    }
}

fn measure(moteur: &str, nombre: usize) {
    use std::time::{Duration, Instant};
    let depart = Instant::now();
    let journal = ("RUST_LOG", "warn,kinesis=info,kinesis::temps=trace");
    let variables = [(VARIABLE, moteur), journal];
    let banc = Banc::with_variables("2560x1440", &configuration(), &variables);
    let depart = depart.elapsed();
    let dossier = banc.dossier.join("wayland-1");
    let fenetres: Vec<_> = (0..nombre)
        .map(|rang| Fenetre::open(&dossier, &format!("f{rang}"), Taille::Suivie(400, 300)).unwrap())
        .collect();
    wait_for("toutes les fenêtres", || {
        banc.state().fenetres.len() == nombre
    });
    settled(&banc);
    std::thread::sleep(Duration::from_secs(1));
    let coups = || {
        let texte = std::fs::read_to_string(format!("/proc/{}/stat", banc.pid())).unwrap();
        let champs: Vec<_> = texte.rsplit(')').next().unwrap().split(' ').collect();
        champs[12].parse::<u64>().unwrap() + champs[13].parse::<u64>().unwrap()
    };
    let (avant, images) = (coups(), banc.state().images);
    std::thread::sleep(Duration::from_secs(3));
    let (repos, oisives) = (coups() - avant, banc.state().images - images);
    for fenetre in &fenetres {
        fenetre.animer();
    }
    std::thread::sleep(Duration::from_secs(1));
    let deja = banc.journal().lines().count();
    std::thread::sleep(Duration::from_secs(4));
    let texte = banc.journal();
    let mut temps: [Vec<u32>; 2] = Default::default();
    for ligne in texte.lines().skip(deja) {
        let Some((_, suite)) = ligne.split_once("kinesis::temps: image ") else {
            continue;
        };
        for (liste, valeur) in temps.iter_mut().zip(suite.split(' ')) {
            liste.extend(valeur.parse::<u32>());
        }
    }
    let [processeur, carte] = temps.map(|mut liste| {
        liste.sort_unstable();
        let a = |part: usize| liste.get(liste.len() * part / 100).copied().unwrap_or(0);
        (liste.len(), a(50), a(99))
    });
    let pss = std::fs::read_to_string(format!("/proc/{}/smaps_rollup", banc.pid())).unwrap();
    let pss = pss.lines().find(|ligne| ligne.starts_with("Pss:")).unwrap();
    let pss: u32 = pss.split_whitespace().nth(1).unwrap().parse().unwrap();
    println!(
        "| {nombre} | {moteur} | {} / {} | {} / {} | {} | {} | {} | {repos} ({oisives}) |",
        processeur.1,
        processeur.2,
        carte.1,
        carte.2,
        processeur.0,
        pss / 1024,
        depart.as_millis(),
    );
}
