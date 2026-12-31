//! The blur a rule asks for behind a layer (QUO-20): the glass of the bar,
//! of the menus and of the launcher of hyprdesk, compared with Hyprland's.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::path::Path;
use std::time::Duration;

use kinesis_banc::{Fenetre, Oracle, Taille};
use kinesis_ipc::{Configurer, Declaration, Demande, Espece, Reponse};
use serde_json::json;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_shm_pool};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use super::{Sujet, unnamed_path};
use crate::banc::{Banc, Image};

const LARGEUR: u32 = 1280;
const HAUTEUR: u32 = 200;
/// The three bands of the glass, away from their edges: half opaque, under
/// the `ignore_alpha` of the rule, and empty.
const BANDES: [(u32, u32); 3] = [(96, 384), (480, 800), (896, 1184)];
/// The opacity of each band.
const OPACITES: [u8; 3] = [127, 26, 0];
const TUILE: usize = 32;

/// Lays a black glass over the top of the screen, in this namespace.
fn lay_glass(sujet: &mut Sujet, espace: &str) {
    let Sujet { file, etat } = sujet;
    let manager: zwlr_layer_shell_v1::ZwlrLayerShellV1 = etat.bind_global(1..=4);
    let surface = etat.compositeur.create_surface(&etat.poignee, ());
    let couche = manager.get_layer_surface(
        &surface,
        Some(&etat.sortie),
        zwlr_layer_shell_v1::Layer::Top,
        espace.into(),
        &etat.poignee,
        (),
    );
    use zwlr_layer_surface_v1::Anchor;
    couche.set_anchor(Anchor::Top.union(Anchor::Left).union(Anchor::Right));
    couche.set_size(0, HAUTEUR);
    couche.set_exclusive_zone(-1);
    surface.commit();
    file.roundtrip(etat).unwrap();
    couche.ack_configure(etat.serie_couche.expect("pas de configuration"));
    let mut pixels = Vec::new();
    for _ in 0..HAUTEUR {
        for x in 0..LARGEUR {
            let opacite = OPACITES[(x * 3 / LARGEUR) as usize];
            pixels.extend_from_slice(&[0, 0, 0, opacite]);
        }
    }
    let chemin = unnamed_path();
    let mut fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)
        .unwrap();
    fichier.write_all(&pixels).unwrap();
    std::fs::remove_file(&chemin).unwrap();
    let reserve: wl_shm_pool::WlShmPool =
        etat.shm
            .create_pool(fichier.as_fd(), pixels.len() as i32, &etat.poignee, ());
    let tampon: wl_buffer::WlBuffer = reserve.create_buffer(
        0,
        LARGEUR as i32,
        HAUTEUR as i32,
        LARGEUR as i32 * 4,
        wl_shm::Format::Argb8888,
        &etat.poignee,
        (),
    );
    surface.attach(Some(&tampon), 0, 0);
    surface.commit();
    etat.dessins.push(tampon);
    file.roundtrip(etat).unwrap();
}

/// The checkerboard behind, and the rule of the glass.
fn rules(regle: &str) -> String {
    format!(
        "hl.window_rule({{ match = {{ class = \"essai-motif\" }}, float = true, \
         size = {{ 1240, 500 }}, move = {{ 20, 20 }} }})\n{regle}\n"
    )
}

/// Kinesis without margins nor shadow, with these lines more.
fn bench(suite: &str) -> Banc {
    let base = include_str!("../../../../../kinesis.lua")
        .replace("border = 2,", "border = 0,")
        .replace("gaps_in = 5,", "gaps_in = 0,")
        .replace("gaps_out = 20,", "gaps_out = 0,")
        .replace("enabled = true, -- ombre", "enabled = false, -- ombre");
    Banc::with_config("1280x800", &format!("{base}\n{suite}"))
}

/// The checkerboard under the glass, in the compositor of this socket.
fn stage(socket: &Path) -> (Fenetre, Sujet) {
    let motif = Fenetre::open_patterned(socket, "essai-motif", Taille::Bornee(1240, 500)).unwrap();
    let mut verre = Sujet::open(socket);
    lay_glass(&mut verre, "hyprdesk-bar");
    (motif, verre)
}

/// What the bench shows once it no longer changes.
fn settled(banc: &Banc) -> Image {
    let limite = std::time::Instant::now() + Duration::from_secs(10);
    let mut avant = banc.capture();
    loop {
        std::thread::sleep(Duration::from_millis(400));
        let apres = banc.capture();
        if apres.pixels == avant.pixels || std::time::Instant::now() > limite {
            return apres;
        }
        avant = apres;
    }
}

/// The glass on Kinesis, with this rule.
fn on_kinesis(regle: &str) -> Image {
    let banc = bench(&rules(regle));
    banc.move_mouse(640.0, 700.0);
    let _scene = stage(&banc.dossier.join("wayland-1"));
    settled(&banc)
}

/// The same on Hyprland, whose window covers the whole view of a bench.
fn on_hyprland(regle: &str) -> Image {
    let banc = bench("");
    let configuration = format!(
        "hl.config({{ general = {{ border_size = 0 }}, decoration = {{ \
         blur = {{ enabled = true, size = 8, passes = 1 }}, \
         shadow = {{ enabled = false }} }} }})\n{}",
        rules(regle)
    );
    let dossier = banc.dossier.join("oracle");
    let oracle = Oracle::launch(&banc.dossier.join("wayland-1"), &dossier, &configuration)
        .unwrap_or_else(|erreur| panic!("Hyprland ne démarre pas : {erreur:#}"));
    banc.move_mouse(640.0, 700.0);
    let _scene = stage(&oracle.socket());
    settled(&banc)
}

/// The mean step between neighboring points of a band: high on the sharp
/// checkerboard, low once blurred.
fn sharpness(image: &Image, (gauche, droite): (u32, u32)) -> f64 {
    let (mut somme, mut nombre) = (0.0, 0.0);
    for y in 64..160 {
        for x in gauche..droite {
            let (a, b) = (image.pixel(x, y), image.pixel(x + 1, y));
            somme += f64::from(a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1])));
            nombre += 1.0;
        }
    }
    somme / nombre
}

/// The widest difference of light between the tiles of two images.
fn widest_gap(a: &Image, b: &Image, (gauche, droite): (u32, u32)) -> f64 {
    let moyenne = |image: &Image, x0: u32, y0: u32, c: usize| {
        let mut somme = 0.0;
        for y in y0..y0 + TUILE as u32 {
            for x in x0..x0 + TUILE as u32 {
                somme += f64::from(image.pixel(x, y)[c]);
            }
        }
        somme / (TUILE * TUILE) as f64
    };
    let mut pire = 0.0f64;
    for y in (64..160).step_by(TUILE) {
        for x in (gauche..droite).step_by(TUILE) {
            for c in 0..3 {
                pire = pire.max((moyenne(a, x, y, c) - moyenne(b, x, y, c)).abs());
            }
        }
    }
    pire
}

const HYPRDESK: &str = "hl.layer_rule({ name = 'hyprdesk-bar-blur', \
     match = { namespace = '^hyprdesk-bar$' }, blur = true, ignore_alpha = 0.2 })";

#[test]
fn the_glass_of_hyprdesk_blurs_like_under_hyprland() {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : flou des couches non comparé");
        return;
    }
    let (kinesis, hyprland, nue) = std::thread::scope(|fils| {
        let hyprland = fils.spawn(|| on_hyprland(HYPRDESK));
        let nue = fils.spawn(|| on_kinesis(""));
        (
            on_kinesis(HYPRDESK),
            hyprland.join().unwrap(),
            nue.join().unwrap(),
        )
    });
    for (rang, bande) in BANDES.into_iter().enumerate() {
        let (k, h, n) = (
            sharpness(&kinesis, bande),
            sharpness(&hyprland, bande),
            sharpness(&nue, bande),
        );
        let ecart = widest_gap(&kinesis, &hyprland, bande);
        println!(
            "bande {rang} : pas {k:.2} ici, {h:.2} chez Hyprland, {n:.2} sans règle ; tuiles à {ecart:.1}"
        );
        assert!(ecart <= 6.0, "bande {rang} : {ecart:.1} niveaux d'écart");
        if rang == 0 {
            assert!(k < n * 0.7 && h < n * 0.7, "la vitre floute : {k} {h} {n}");
        } else {
            // Too thin for `ignore_alpha`: what is behind stays sharp.
            assert!(
                (k - n).abs() < 0.05,
                "bande {rang} floutée : {k} contre {n}"
            );
            assert!(
                (h - n).abs() < 0.3,
                "Hyprland, bande {rang} : {h} contre {n}"
            );
        }
    }
}

#[test]
fn the_rules_of_a_layer_are_read_like_hyprland_does() {
    let images: Vec<Image> = std::thread::scope(|fils| {
        [
            // Without `ignore_alpha`, the whole box blurs, empty parts too.
            "hl.layer_rule({ match = { namespace = 'hyprdesk-.*' }, blur = true })".to_owned(),
            // Another namespace, and a rule that was put out.
            "hl.layer_rule({ match = { namespace = 'autre' }, blur = true })\n\
             local r = hl.layer_rule({ match = { namespace = 'hyprdesk-bar' }, blur = true })\n\
             r:set_enabled(false)"
                .to_owned(),
            // The background alone behind the glass.
            "hl.layer_rule({ match = { namespace = 'hyprdesk-bar' }, blur = true, xray = true })"
                .to_owned(),
        ]
        .map(|regle| fils.spawn(move || on_kinesis(&regle)))
        .into_iter()
        .map(|fil| fil.join().unwrap())
        .collect()
    });
    let net = sharpness(&images[1], BANDES[2]);
    assert!(net > 1.0, "le damier est net sans règle : {net}");
    let vide = sharpness(&images[0], BANDES[2]);
    assert!(
        vide < net * 0.7,
        "toute la boîte est floutée : {vide} contre {net}"
    );
    // The background of Kinesis is dark, the checkerboard is not.
    let clarte = |image: &Image| image.pixel(1000, 100).into_iter().max().unwrap();
    let (perce, damier) = (clarte(&images[2]), clarte(&images[1]));
    assert!(damier > 100, "le damier n'est pas là : {damier}");
    assert!(perce < 60, "le damier transparaît malgré xray : {perce}");
}

/// The glass blurs by a rule of the database, after a restart too, until it
/// is forgotten (QUO-25).
#[test]
fn a_layer_rule_needs_no_lua() {
    let mut banc = bench(&rules(""));
    banc.move_mouse(640.0, 700.0);
    let nettete = |banc: &Banc| {
        let _scene = stage(&banc.dossier.join("wayland-1"));
        sharpness(&settled(banc), BANDES[0])
    };
    let declarer = |banc: &Banc, valeur| {
        let demande = Demande::Configurer(Configurer {
            motif: String::new(),
            changements: vec![Declaration {
                espece: Espece::LayerRule,
                nom: "vitre".into(),
                valeur,
            }],
            ..Configurer::default()
        });
        let reponse = banc.request(&demande);
        assert!(matches!(reponse, Reponse::Configure { .. }), "{reponse:?}");
    };
    let nue = nettete(&banc);
    let regle = json!({ "match": { "namespace": "^hyprdesk-bar$" }, "blur": true });
    declarer(&banc, Some(regle));
    let vitre = nettete(&banc);
    assert!(vitre < nue * 0.7, "la vitre floute : {vitre} contre {nue}");
    banc.restart(true);
    banc.move_mouse(640.0, 700.0);
    let apres = nettete(&banc);
    assert!(
        apres < nue * 0.7,
        "elle floute encore : {apres} contre {nue}"
    );
    declarer(&banc, None);
    let oubliee = nettete(&banc);
    assert!((oubliee - nue).abs() < 0.05, "{oubliee} contre {nue}");
}

/// How many images each screen composes during this time.
fn composed(banc: &Banc, duree: Duration) -> Vec<u64> {
    let compte = || -> Vec<u64> {
        let rendus = banc.state().rendus;
        rendus.iter().map(|une| une.composees).collect()
    };
    let avant = compte();
    std::thread::sleep(duree);
    let apres = compte();
    apres.iter().zip(avant).map(|(b, a)| b - a).collect()
}

/// The glass of one screen, while a window draws on the other: nothing
/// changes behind it, nothing is drawn for it.
#[test]
fn a_still_glass_costs_nothing() {
    let base = include_str!("../../../../../kinesis.lua");
    let aller = "hl.bind('SUPER + F1', hl.dsp.focus({ monitor = 'KINESIS-2' }))";
    let configuration = format!("{base}\n{HYPRDESK}\n{aller}\n");
    let banc = Banc::with_config_and_screens("1280x800", 2, &configuration);
    let mut verre = Sujet::open(&banc.dossier.join("wayland-1"));
    lay_glass(&mut verre, "hyprdesk-bar");
    banc.press_keys(&[125, 59]);
    let fenetre = banc.tile("ailleurs");
    fenetre.animer();
    std::thread::sleep(Duration::from_millis(500));
    let images = composed(&banc, Duration::from_millis(500));
    assert!(images[1] >= 10, "la fenêtre ne dessine pas : {images:?}");
    assert_eq!(images[0], 0, "le verre se redessine seul : {images:?}");
}

/// A window nobody sees draws for nothing: it has its turn once a second, and
/// its rhythm back as soon as it shows.
#[test]
fn a_window_nobody_sees_draws_once_a_second() {
    let base = include_str!("../../../../../kinesis.lua");
    let aller = "hl.bind('SUPER + F1', hl.dsp.focus({ workspace = 2 }))\n\
                 hl.bind('SUPER + F2', hl.dsp.focus({ workspace = 1 }))";
    let banc = Banc::with_config("1280x800", &format!("{base}\n{aller}\n"));
    let fenetre = banc.tile("a");
    fenetre.animer();
    let tours = |attente: u64| {
        std::thread::sleep(Duration::from_millis(attente));
        fenetre.images_vues(Duration::from_secs(2)).len()
    };
    assert!(tours(300) > 40, "la fenêtre visible n'a pas son rythme");
    banc.press_keys(&[125, 59]);
    let ailleurs = tours(800);
    assert!(
        (1..=3).contains(&ailleurs),
        "sur un autre espace : {ailleurs}"
    );
    banc.press_keys(&[125, 60]);
    assert!(tours(800) > 40, "revenue, elle n'a pas repris son rythme");

    let mut verrou = Sujet::open(&banc.dossier.join("wayland-1"));
    verrou.lock();
    let dessous = tours(300);
    assert!((1..=3).contains(&dessous), "sous le verrou : {dessous}");
    verrou.unlock();
    assert!(
        tours(300) > 40,
        "déverrouillée, elle n'a pas repris son rythme"
    );
}

/// Every image drawn where it changed is the one a whole drawing gives:
/// under the glass, through translucent windows with corners, shadows and
/// bands, while they move, change size, open and leave.
#[test]
fn an_image_drawn_in_part_is_the_whole_one() {
    let banc = Banc::with_environment(&[], |dossier| {
        let base = include_str!("../../../../../kinesis.lua")
            .replace(
                "    active_opacity = 1.0, --",
                "    active_opacity = 0.7, --",
            )
            .replace("enabled = false, -- barres", "enabled = true, -- barres");
        let regles = "hl.window_rule({ match = { class = 'flotte' }, float = true, \
                      size = { 400, 300 }, move = { 500, 300 } })\n\
                      hl.config({ animations = { enabled = false } })";
        let configuration = format!("{base}\n{HYPRDESK}\n{regles}\n");
        std::fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
        let verifiees = dossier.join("verifiees");
        std::fs::create_dir(&verifiees).unwrap();
        let verifiees = verifiees.to_str().unwrap().to_owned();
        vec![("KINESIS_VERIFIER_IMAGES".into(), verifiees)]
    });
    let mut verre = Sujet::open(&banc.dossier.join("wayland-1"));
    lay_glass(&mut verre, "hyprdesk-bar");
    let socket = banc.dossier.join("wayland-1");
    let motif = Fenetre::open_patterned(&socket, "motif", Taille::Suivie(400, 300)).unwrap();
    motif.animer();
    let flotte = banc.tile("flotte");
    let avant = banc.place("flotte");
    // By its band, from under the screen up under the glass, then back.
    let (x, y) = (f64::from(avant[0] + 60), f64::from(avant[1] - 6));
    banc.move_mouse(x, y);
    banc.button(0x110, true);
    let trajet = (0..40).chain((10..40).rev());
    for pas in trajet.map(f64::from) {
        banc.move_mouse(x - 11.0 * pas, y - 7.0 * pas);
        std::thread::sleep(Duration::from_millis(17));
    }
    banc.button(0x110, false);
    assert_ne!(banc.place("flotte"), avant, "la fenêtre n'a pas bougé");
    let autre = banc.tile("b");
    autre.animer();
    std::thread::sleep(Duration::from_millis(200));
    drop(flotte);
    std::thread::sleep(Duration::from_millis(200));
    drop(verre);
    std::thread::sleep(Duration::from_millis(200));
    let journal = banc.journal();
    assert!(journal.contains("images comparées"), "rien n'a été comparé");
    let fausses: Vec<_> = journal
        .lines()
        .filter(|l| l.contains("image partielle fausse"))
        .collect();
    assert!(
        fausses.is_empty(),
        "{} fausses : {:#?}",
        fausses.len(),
        &fausses[..1]
    );
}
