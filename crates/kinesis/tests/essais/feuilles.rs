//! Every leaf of the animations, side by side with Hyprland (QUO-10).
//!
//! The same configuration goes to Kinesis and to the real Hyprland, the same
//! windows, layers and menus open and close on both, and both are watched
//! image after image. Each leaf that moves runs in a straight line at its own
//! speed: at any instant, where a window stands and how much of it shows are
//! known, and the only unknown is when it started. Both must follow.

use std::f64::consts::{PI, TAU};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Oracle, Taille};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use crate::banc::{Banc, Image, wait_for};

/// How long the leaves of the boxes and those of the fades last, in seconds.
const VOYAGE: f64 = 0.8;
const FONDU: f64 = 1.4;
/// The window of the scenes, and its screen.
const BUT: [f64; 4] = [440.0, 200.0, 400.0, 300.0];
const ECRAN: (f64, f64) = (1280.0, 800.0);

const CONFIG: &str = r#"
hl.config({
  general = { gaps_in = 0, gaps_out = 0, border_size = 0 },
  decoration = { rounding = 0, shadow = { enabled = false }, blur = { enabled = false } },
  input = { follow_mouse = 0 },
  cursor = { invisible = true },
  animations = { enabled = true },
})
hl.curve("droite", { type = "bezier", points = { { 0, 0 }, { 1, 1 } } })
for _, leaf in ipairs({ "windowsIn", "windowsOut", "windowsMove", "layersIn", "layersOut" }) do
  hl.animation({ leaf = leaf, enabled = true, speed = 8, bezier = "droite" })
end
for _, leaf in ipairs({ "fade", "border" }) do
  hl.animation({ leaf = leaf, enabled = true, speed = 14, bezier = "droite" })
end
-- Hyprland darkens every window it opens, even without `dim_inactive`:
-- Kinesis darkens none.
hl.animation({ leaf = "fadeDim", enabled = false })
hl.window_rule({ match = { class = "essai.*" }, float = true, size = { 400, 300 }, move = { 440, 200 } })
hl.window_rule({ match = { class = "essai-moitie" }, animation = "popin 50%" })
hl.window_rule({ match = { class = "essai-gauche" }, animation = "slide left" })
hl.window_rule({ match = { class = "essai-proche" }, animation = "slide" })
hl.window_rule({ match = { class = "essai-gnome" }, animation = "gnome" })
hl.window_rule({ match = { class = "essai-muette" }, no_anim = true })
hl.layer_rule({ match = { namespace = "couche-glisse" }, animation = "slide" })
hl.layer_rule({ match = { namespace = "couche-moitie" }, animation = "popin 50%" })
hl.layer_rule({ match = { namespace = "couche-muette" }, no_anim = true })
"#;

/// One of the two compositors, and the bench that shows it.
struct Cote {
    nom: &'static str,
    banc: Banc,
    oracle: Option<Oracle>,
}

impl Cote {
    /// Kinesis under this configuration.
    fn ours() -> Self {
        Self {
            nom: "Kinesis",
            banc: Banc::with_animations("1280x800", CONFIG),
            oracle: None,
        }
    }

    /// Hyprland under the same one, over the whole of a still Kinesis.
    fn theirs() -> Option<Self> {
        if !Oracle::available() {
            eprintln!("Hyprland ou bwrap absent : les feuilles ne se comparent pas");
            return None;
        }
        let nu = "hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 0 }, \
                  decoration = { rounding = 0, shadow = { enabled = false } } })";
        let banc = Banc::with_config("1280x800", nu);
        let dossier = banc.dossier.join("oracle");
        let oracle = Oracle::launch(&banc.dossier.join("wayland-1"), &dossier, CONFIG).unwrap();
        // It complains of how it was started, over what we look at.
        oracle.request("dismissnotify").unwrap();
        Some(Self {
            nom: "Hyprland",
            banc,
            oracle: Some(oracle),
        })
    }

    fn socket(&self) -> PathBuf {
        match &self.oracle {
            Some(oracle) => oracle.socket(),
            None => self.banc.dossier.join("wayland-1"),
        }
    }

    fn ask(&self, demande: &str) -> String {
        if let Some(oracle) = &self.oracle {
            return oracle.request(demande).unwrap();
        }
        let mut instances = std::fs::read_dir(self.banc.dossier.join("hypr")).unwrap();
        let ici = instances.find_map(|instance| {
            let instance = instance.unwrap();
            let nom = instance.file_name().into_string().unwrap();
            nom.starts_with("kinesis").then(|| instance.path())
        });
        let mut flux = UnixStream::connect(ici.unwrap().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// Asks for something that must be granted.
    fn order(&self, demande: &str) {
        assert_eq!(self.ask(demande), "ok", "{} : {demande}", self.nom);
    }

    /// The screen once nothing moves on it any more.
    fn settled(&self) -> Image {
        let limite = Instant::now() + Duration::from_secs(10);
        let mut avant = self.banc.capture();
        let mut calmes = 0;
        while calmes < 4 {
            if Instant::now() > limite {
                if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
                    let ici = self.banc.dossier.join("capture.png");
                    let nom = format!("{}-{:?}", self.nom, std::thread::current().id());
                    let _ = std::fs::copy(&ici, Path::new(&ou).join(format!("{nom}-a.png")));
                    self.banc.capture();
                    let _ = std::fs::copy(&ici, Path::new(&ou).join(format!("{nom}-b.png")));
                }
                panic!("{} ne se pose pas", self.nom);
            }
            std::thread::sleep(Duration::from_millis(50));
            let image = self.banc.capture();
            calmes = if image.pixels == avant.pixels {
                calmes + 1
            } else {
                0
            };
            avant = image;
        }
        avant
    }

    /// Watches the screen for so long: each image between two instants.
    fn watch(&self, duree: f64) -> Vec<(f64, f64, Image)> {
        // The oracle draws in a window of the bench: what the bench shows of
        // it may be some frames old, more so on a busy machine.
        let retard = if self.oracle.is_some() { 0.05 } else { 0.0 };
        let depart = Instant::now();
        let mut vues = Vec::new();
        while depart.elapsed().as_secs_f64() < duree {
            let avant = depart.elapsed().as_secs_f64();
            let image = self.banc.capture();
            vues.push((avant - retard, depart.elapsed().as_secs_f64(), image));
            std::thread::sleep(Duration::from_millis(15));
        }
        vues
    }

    fn open(&self, classe: &str) -> Fenetre {
        Fenetre::open(&self.socket(), classe, Taille::Bornee(400, 300)).unwrap()
    }
}

/// What an image shows of the only thing that moves: its box, and how far it
/// has faded in, against what the screen shows without it.
fn seen(image: &Image, sans: &Image, plein: [u8; 3]) -> Option<([f64; 4], f64)> {
    let differe = |x: u32, y: u32| {
        let (ici, avant) = (image.pixel(x, y), sans.pixel(x, y));
        (0..3).any(|c| ici[c].abs_diff(avant[c]) > 10)
    };
    let (mut gauche, mut haut, mut droite, mut bas) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..image.hauteur {
        for x in 0..image.largeur {
            if differe(x, y) {
                gauche = gauche.min(x);
                haut = haut.min(y);
                droite = droite.max(x + 1);
                bas = bas.max(y + 1);
            }
        }
    }
    if droite == 0 {
        return None;
    }
    let milieu = (u32::midpoint(gauche, droite), u32::midpoint(haut, bas));
    let (ici, fond) = (
        image.pixel(milieu.0, milieu.1),
        sans.pixel(milieu.0, milieu.1),
    );
    // The channel that says the most.
    let canal = (0..3).max_by_key(|c| plein[*c].abs_diff(fond[*c])).unwrap();
    let part = |c: u8| f64::from(c) - f64::from(fond[canal]);
    let boite = [gauche, haut, droite - gauche, bas - haut].map(f64::from);
    Some((boite, part(ici[canal]) / part(plein[canal])))
}

/// The box part of the way, as much of it as the screen holds.
fn between(de: [f64; 4], vers: [f64; 4], part: f64) -> [f64; 4] {
    let [x, y, l, h] = std::array::from_fn(|i| de[i] + (vers[i] - de[i]) * part);
    let (gauche, haut) = (x.clamp(0.0, ECRAN.0), y.clamp(0.0, ECRAN.1));
    let (droite, bas) = ((x + l).clamp(0.0, ECRAN.0), (y + h).clamp(0.0, ECRAN.1));
    [gauche, haut, droite - gauche, bas - haut]
}

/// The worst of these gaps but for the last twentieth: a busy machine holds
/// an image back now and then.
fn most(mut ecarts: Vec<f64>) -> f64 {
    ecarts.sort_by(f64::total_cmp);
    let rang = (ecarts.len() * 19 / 20).min(ecarts.len().saturating_sub(1));
    ecarts.get(rang).copied().unwrap_or_default()
}

/// How far these images stand from a box that goes from `de` to `vers` while
/// it fades, the start chosen at best: in pixels, and in part of the fade.
fn gap(
    vues: &[(f64, f64, Image)],
    sans: &Image,
    plein: [u8; 3],
    (de, vers): ([f64; 4], [f64; 4]),
    (alpha_de, alpha_vers): (f64, f64),
) -> (f64, f64, usize) {
    let releves: Vec<_> = vues
        .iter()
        .filter_map(|(avant, apres, image)| Some((*avant, *apres, seen(image, sans, plein)?)))
        .collect();
    let part = |t: f64, depart: f64, duree: f64| ((t - depart) / duree).clamp(0.0, 1.0);
    let mut meilleur = (f64::MAX, (f64::MAX, f64::MAX));
    for rang in -60..200 {
        let depart = f64::from(rang) * 0.005;
        let (mut pixels, mut fondu) = (Vec::new(), Vec::new());
        for (avant, apres, (boite, alpha)) in &releves {
            // What is left of it at the edge of the screen says nothing sure.
            if boite[2].min(boite[3]) < 12.0 {
                continue;
            }
            let attendu = |t| {
                let part = part(t, depart, FONDU);
                alpha_de + (alpha_vers - alpha_de) * part
            };
            let (a, b) = (attendu(*avant), attendu(*apres));
            fondu.push((a.min(b) - alpha).max(alpha - a.max(b)).max(0.0));
            // Too pale, its edges are not read well.
            if *alpha < 0.2 {
                continue;
            }
            let (a, b) = (
                between(de, vers, part(*avant, depart, VOYAGE)),
                between(de, vers, part(*apres, depart, VOYAGE)),
            );
            // A line, or nothing yet: it has no edges to speak of.
            if a[2].min(a[3]).min(b[2]).min(b[3]) < 12.0 {
                continue;
            }
            let hors = |i: usize| (a[i].min(b[i]) - boite[i]).max(boite[i] - a[i].max(b[i]));
            pixels.push((0..4).map(hors).fold(0.0, f64::max));
        }
        let (pixels, fondu) = (most(pixels), most(fondu));
        let note = pixels / 100.0 + fondu;
        if note < meilleur.0 {
            meilleur = (note, (pixels, fondu));
        }
    }
    (meilleur.1.0, meilleur.1.1, releves.len())
}

/// The way of a box and its fade, both told.
struct Trajet {
    quoi: String,
    boites: ([f64; 4], [f64; 4]),
    alphas: (f64, f64),
}

/// The images follow the way told. Half a frame of the bench is worth some
/// pixels to the fastest of them.
fn assert_follows(
    cote: &Cote,
    vues: &[(f64, f64, Image)],
    sans: &Image,
    plein: [u8; 3],
    t: &Trajet,
) {
    let (pixels, fondu, nombre) = gap(vues, sans, plein, t.boites, t.alphas);
    println!(
        "{:8} {:28} {pixels:5.1} px, fondu {fondu:.3} sur {nombre} images",
        cote.nom, t.quoi
    );
    if (pixels > 16.0 || fondu > 0.05 || nombre < 10)
        && let Some(ou) = std::env::var_os("KINESIS_CAPTURES")
    {
        for (avant, _, image) in vues {
            println!("  {avant:.3} {:?}", seen(image, sans, plein));
        }
        println!("  captures : {}", Path::new(&ou).display());
    }
    assert!(nombre >= 10, "{} : {} ne se voit pas", cote.nom, t.quoi);
    assert!(
        pixels <= 16.0 && fondu <= 0.05,
        "{} : {} s'écarte de {pixels:.1} px et de {fondu:.3}",
        cote.nom,
        t.quoi
    );
}

/// Both compositors at once: each in its thread, on its own bench.
fn both(scene: impl Fn(&Cote) + Sync) {
    std::thread::scope(|portee| {
        let ours = portee.spawn(|| scene(&Cote::ours()));
        let theirs = portee.spawn(|| Cote::theirs().iter().for_each(&scene));
        for fil in [ours, theirs] {
            if let Err(cause) = fil.join() {
                std::panic::resume_unwind(cause);
            }
        }
    });
}

/// `windowsIn`, `windowsOut`, `fadeIn`, `fadeOut`, and each style.
#[test]
fn windows_come_and_go_like_hyprland() {
    let styles = [
        ("essai-simple", [637.5, 347.5, 5.0, 5.0]),
        ("essai-moitie", [540.0, 275.0, 200.0, 150.0]),
        ("essai-gauche", [40.0, 200.0, 400.0, 300.0]),
        ("essai-proche", [440.0, -300.0, 400.0, 300.0]),
        ("essai-gnome", [440.0, 350.0, 400.0, 0.0]),
    ];
    both(|cote| {
        let sans = cote.settled();
        for (classe, loin) in styles {
            let fenetre = cote.open(classe);
            let vues = cote.watch(FONDU + 0.3);
            let posee = cote.settled();
            let plein = posee.pixel(640, 350);
            assert_follows(
                cote,
                &vues,
                &sans,
                plein,
                &Trajet {
                    quoi: format!("{classe} s'ouvre"),
                    boites: (loin, BUT),
                    alphas: (0.0, 1.0),
                },
            );
            drop(fenetre);
            let vues = cote.watch(FONDU + 0.3);
            assert_follows(
                cote,
                &vues,
                &sans,
                plein,
                &Trajet {
                    quoi: format!("{classe} se ferme"),
                    boites: (BUT, loin),
                    alphas: (1.0, 0.0),
                },
            );
            let apres = cote.settled();
            assert!(seen(&apres, &sans, plein).is_none(), "{classe} reste là");
        }
        // The one told not to move is there, or gone, at the first image.
        let muette = cote.open("essai-muette");
        for present in [true, false] {
            for (_, _, image) in cote.watch(0.4) {
                if let Some((boite, alpha)) = seen(&image, &sans, posee_plein()) {
                    assert_eq!(boite, BUT, "{} : elle bouge", cote.nom);
                    assert!(alpha > 0.98, "{} : elle fond", cote.nom);
                }
            }
            let seen_now = seen(&cote.settled(), &sans, posee_plein()).is_some();
            assert_eq!(seen_now, present, "{} : essai-muette", cote.nom);
            if present {
                cote.order("dispatch hl.dsp.window.close({ window = 'class:essai-muette' })");
            }
        }
        drop(muette);
    });
}

/// The field a window of the bench draws.
fn posee_plein() -> [u8; 3] {
    [0x20, 0x60, 0xa0]
}

/// `windowsMove`: a window sent elsewhere travels there, and changes size on
/// the way.
#[test]
fn windows_travel_like_hyprland() {
    both(|cote| {
        let sans = cote.settled();
        let _fenetre =
            Fenetre::open(&cote.socket(), "essai-simple", Taille::Suivie(400, 300)).unwrap();
        cote.settled();
        for (commande, de, vers) in [
            (
                "hl.dsp.window.move({ x = 60, y = 480, window = 'class:essai-simple' })",
                BUT,
                [60.0, 480.0, 400.0, 300.0],
            ),
            (
                "hl.dsp.window.fullscreen({ mode = 'fullscreen' })",
                [60.0, 480.0, 400.0, 300.0],
                [0.0, 0.0, 1280.0, 800.0],
            ),
        ] {
            cote.order(&format!("dispatch {commande}"));
            let vues = cote.watch(VOYAGE + 0.3);
            assert_follows(
                cote,
                &vues,
                &sans,
                posee_plein(),
                &Trajet {
                    quoi: commande[..24].to_owned(),
                    boites: (de, vers),
                    alphas: (1.0, 1.0),
                },
            );
        }
    });
}

// The colors, in OkLab: what a border goes through.

fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let lineaire = |c: f64| {
        let c = c / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b] = [r, g, b].map(lineaire);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// How far these pixels stand from colors that turn from one into the other
/// in this many seconds, the start chosen at best.
fn color_gap(releves: &[(f64, f64, [u8; 3])], de: [u8; 3], vers: [u8; 3], duree: f64) -> f64 {
    let lab = |c: [u8; 3]| oklab(c.map(f64::from));
    let (de, vers) = (lab(de), lab(vers));
    (-60..200)
        .map(|rang| {
            let depart = f64::from(rang) * 0.005;
            let part = |t: f64| ((t - depart) / duree).clamp(0.0, 1.0);
            let ecarts = releves.iter().map(|(avant, apres, vu)| {
                let vu = lab(*vu);
                (0..3).fold(0.0f64, |pire, c| {
                    let attendu = |t| de[c] + (vers[c] - de[c]) * part(t);
                    let (a, b) = (attendu(*avant), attendu(*apres));
                    pire.max(a.min(b) - vu[c]).max(vu[c] - a.max(b))
                })
            });
            most(ecarts.collect())
        })
        .fold(f64::MAX, f64::min)
}

const ROUGE: [u8; 3] = [0xff, 0x20, 0x20];
const BLEU: [u8; 3] = [0x20, 0x40, 0xff];

/// `border`, `fadeShadow` and `fadeSwitch`: what changes with the keyboard.
#[test]
fn colors_change_like_hyprland() {
    both(|cote| {
        cote.order(
            "eval hl.config({ general = { border_size = 10, col = { active_border = 'rgb(ff2020)', \
             inactive_border = 'rgb(2040ff)' } }, decoration = { \
             shadow = { enabled = true, range = 40, render_power = 1, color = 'rgb(ff2020)', \
             color_inactive = 'rgb(2040ff)' } } })",
        );
        cote.order("eval hl.window_rule({ match = { class = 'essai-bas' }, move = { 860, 480 } })");
        let _haut = cote.open("essai-simple");
        cote.settled();
        let _bas = cote.open("essai-bas");
        cote.settled();
        // The keyboard goes to `active`: the screen before, during and after.
        let focus = |active: &str| {
            let avant = cote.settled();
            cote.order(&format!(
                "dispatch hl.dsp.focus({{ window = 'class:{active}' }})"
            ));
            let vues = cote.watch(FONDU + 0.3);
            (avant, vues, cote.settled())
        };
        let follow = |vues: &[(f64, f64, Image)], x, y| -> Vec<_> {
            let releves = vues.iter().map(|(a, b, image)| (*a, *b, image.pixel(x, y)));
            releves.collect()
        };
        for (active, de, vers) in [("essai-simple", BLEU, ROUGE), ("essai-bas", ROUGE, BLEU)] {
            let (avant, vues, apres) = focus(active);
            // The border: its two colors, and every one between them.
            let ecart = color_gap(&follow(&vues, 436, 350), de, vers, FONDU);
            println!("{:8} border vers {active} : {ecart:.3}", cote.nom);
            assert!(ecart < 0.03, "{} : border s'écarte de {ecart:.3}", cote.nom);
            // The shadow: it takes its time as well.
            let ombre = |image: &Image| image.pixel(420, 350)[0];
            let (de, vers) = (ombre(&avant), ombre(&apres));
            assert!(de.abs_diff(vers) > 15, "{} : ombre figée", cote.nom);
            let milieu = vues.iter().any(|(_, _, image)| {
                ombre(image).abs_diff(de) > 5 && ombre(image).abs_diff(vers) > 5
            });
            assert!(milieu, "{} : l'ombre change d'un coup", cote.nom);
        }
        // Without the keyboard, one now lets see through it.
        cote.order("eval hl.config({ decoration = { inactive_opacity = 0.4 } })");
        let (avant, vues, apres) = focus("essai-simple");
        println!("{:8} bordure pâle {:?}", cote.nom, avant.pixel(436, 350));
        let (de, vers) = (avant.pixel(640, 350), apres.pixel(640, 350));
        assert!(de[2].abs_diff(vers[2]) > 40, "{} : opacité figée", cote.nom);
        let ecart = straight_gap(&follow(&vues, 640, 350), de, vers, FONDU);
        println!("{:8} fadeSwitch : {ecart:.3}", cote.nom);
        assert!(
            ecart < 0.05,
            "{} : fadeSwitch s'écarte de {ecart:.3}",
            cote.nom
        );
    });
}

/// The same as [`color_gap`], for what changes in a straight line.
fn straight_gap(releves: &[(f64, f64, [u8; 3])], de: [u8; 3], vers: [u8; 3], duree: f64) -> f64 {
    let canal = (0..3).max_by_key(|c| de[*c].abs_diff(vers[*c])).unwrap();
    let (de, vers) = (f64::from(de[canal]), f64::from(vers[canal]));
    (-60..200)
        .map(|rang| {
            let depart = f64::from(rang) * 0.005;
            let part = |t: f64| ((t - depart) / duree).clamp(0.0, 1.0);
            let ecarts = releves.iter().map(|(avant, apres, vu)| {
                let vu = (f64::from(vu[canal]) - de) / (vers - de);
                (part(*avant) - vu).max(vu - part(*apres)).max(0.0)
            });
            most(ecarts.collect())
        })
        .fold(f64::MAX, f64::min)
}

/// A gradient border, still, then turning along `borderangle`.
#[test]
fn borders_turn_like_hyprland() {
    let tour = 3.0;
    both(|cote| {
        cote.order(
            "eval hl.config({ general = { border_size = 10, col = { active_border = { colors = \
             { 'rgb(ff2020)', 'rgb(2040ff)' }, angle = 0 } } } })",
        );
        let _fenetre = cote.open("essai-simple");
        let posee = cote.settled();
        // Lying flat: red on the left, blue on the right, OkLab between.
        let lab = |c: [u8; 3]| oklab(c.map(f64::from));
        for x in (440..840).step_by(40) {
            let part = f64::from(x - 430) / 420.0;
            let vu = lab(posee.pixel(x, 195));
            for (vu, (rouge, bleu)) in vu.iter().zip(lab(ROUGE).iter().zip(lab(BLEU))) {
                let ecart = (vu - (rouge + (bleu - rouge) * part)).abs();
                assert!(ecart < 0.03, "{} : dégradé en {x} : {ecart:.3}", cote.nom);
            }
        }
        cote.order(
            "eval hl.animation({ leaf = 'borderangle', enabled = true, speed = 30, \
             bezier = 'droite', style = 'loop' })",
        );
        let _deux = cote.open("essai-gauche");
        std::thread::sleep(Duration::from_millis(1600));
        // Where the middle of the top edge falls along the gradient, by the
        // angle of the moment (the one of Hyprland's program).
        let attendu = |t: f64, depart: f64| {
            let angle = ((t - depart) / tour).rem_euclid(1.0) * TAU;
            let (mut x, mut y) = (0.25, 5.0 / 320.0);
            let reste = if angle > 1.5 * PI {
                y = 1.0 - y;
                TAU - angle
            } else if angle > PI {
                (x, y) = (1.0 - x, 1.0 - y);
                angle - PI
            } else if angle > PI / 2.0 {
                x = 1.0 - x;
                PI - angle
            } else {
                angle
            };
            y * reste.sin() + x * (1.0 - reste.sin())
        };
        let vues = cote.watch(tour + 0.5);
        let releves: Vec<_> = vues
            .iter()
            .map(|(a, b, image)| ((a + b) / 2.0, lab(image.pixel(535, 195))))
            .collect();
        let ecart = (0..600)
            .map(|rang| {
                let depart = f64::from(rang) * tour / 600.0;
                let mut ecarts: Vec<_> = releves
                    .iter()
                    .map(|(t, vu)| {
                        let part = attendu(*t, depart);
                        let voulu =
                            |c: usize| lab(ROUGE)[c] + (lab(BLEU)[c] - lab(ROUGE)[c]) * part;
                        (0..3).map(|c| (vu[c] - voulu(c)).abs()).fold(0.0, f64::max)
                    })
                    .collect();
                // The angle jumps at each quarter: an image taken there may
                // stand on the other side.
                ecarts.sort_by(f64::total_cmp);
                ecarts[ecarts.len() * 9 / 10]
            })
            .fold(f64::MAX, f64::min);
        println!(
            "{:8} borderangle : {ecart:.3} sur {} images",
            cote.nom,
            releves.len()
        );
        assert!(
            ecart < 0.05,
            "{} : borderangle s'écarte de {ecart:.3}",
            cote.nom
        );
    });
}

/// `layersIn`, `layersOut`, `fadeLayersIn`, `fadeLayersOut`: a bar, whether
/// its program unmaps it, or dies.
#[test]
fn layers_come_and_go_like_hyprland() {
    let but = [0.0, 0.0, 1280.0, 100.0];
    both(|cote| {
        let sans = cote.settled();
        for (espace, loin, meurt) in [
            ("couche-simple", but, false),
            ("couche-glisse", [0.0, -100.0, 1280.0, 100.0], true),
            ("couche-moitie", [320.0, 25.0, 640.0, 50.0], false),
        ] {
            let mut barre = Client::open(&cote.socket());
            barre.lay_bar(espace);
            let vues = cote.watch(FONDU + 0.3);
            cote.settled();
            let t = |quoi: &str, boites, alphas| Trajet {
                quoi: format!("{espace} {quoi}"),
                boites,
                alphas,
            };
            let entree = t("entre", (loin, but), (0.0, 1.0));
            assert_follows(cote, &vues, &sans, TEINTE, &entree);
            if meurt {
                drop(barre);
            } else {
                barre.hide(espace == "couche-moitie" && cote.oracle.is_none());
            }
            let vues = cote.watch(FONDU + 0.3);
            let sortie = t("sort", (but, loin), (1.0, 0.0));
            assert_follows(cote, &vues, &sans, TEINTE, &sortie);
            assert!(seen(&cote.settled(), &sans, TEINTE).is_none());
        }
        let mut barre = Client::open(&cote.socket());
        barre.lay_bar("couche-muette");
        for (_, _, image) in cote.watch(0.4) {
            if let Some((boite, alpha)) = seen(&image, &sans, TEINTE) {
                assert!(boite == but && alpha > 0.98, "{} : elle bouge", cote.nom);
            }
        }
    });
}

/// The level says who covers whom, whatever the order of arrival; within a
/// level, the last one laid covers the others. A panel over the whole screen
/// must not hide the password card that opens after it.
#[test]
fn layers_stack_like_hyprland() {
    use zwlr_layer_shell_v1::Layer;
    const FEUILLE: [u8; 3] = [0x20, 0x60, 0xc0];
    const BANDE: [u8; 3] = [0x20, 0xa0, 0x40];
    both(|cote| {
        let mut client = Client::open(&cote.socket());
        let mut lay = |niveau, taille, teinte| {
            client.lay_layer("couche-muette", niveau, taille, teinte, false);
        };
        lay(Layer::Bottom, (1280, 800), FEUILLE);
        lay(Layer::Background, (1280, 800), TEINTE);
        let vue = cote.settled().pixel(640, 400);
        assert_eq!(vue, FEUILLE, "{} : le fond couvre le bas", cote.nom);
        lay(Layer::Top, (1280, 800), FEUILLE);
        lay(Layer::Overlay, (400, 300), TEINTE);
        lay(Layer::Top, (1280, 500), BANDE);
        let image = cote.settled();
        for (quoi, (x, y), teinte) in [
            ("la carte, au-dessus de tout", (640, 400), TEINTE),
            ("la dernière de son niveau", (100, 400), BANDE),
            ("la première, où rien ne la couvre", (100, 700), FEUILLE),
        ] {
            assert_eq!(image.pixel(x, y), teinte, "{} : {quoi}", cote.nom);
        }
    });
}

/// A layer that accepts the keyboard has it as soon as it shows, without a
/// click: what is typed for a password card must not go to the window behind.
/// It gives it back when it leaves.
#[test]
fn a_layer_takes_the_keyboard_like_hyprland() {
    use zwlr_layer_shell_v1::Layer;
    both(|cote| {
        let mut fenetre = Client::open(&cote.socket());
        fenetre.show_window();
        fenetre.wait_keyboard(true, cote.nom);
        let mut muette = Client::open(&cote.socket());
        muette.lay_layer("couche-muette", Layer::Overlay, (100, 100), TEINTE, false);
        let mut carte = Client::open(&cote.socket());
        carte.lay_layer("couche-muette", Layer::Overlay, (400, 300), TEINTE, true);
        carte.wait_keyboard(true, cote.nom);
        fenetre.wait_keyboard(false, cote.nom);
        muette.file.roundtrip(&mut muette.objets).unwrap();
        assert!(!muette.objets.clavier, "{} : la muette l'a eu", cote.nom);
        carte.hide(false);
        fenetre.wait_keyboard(true, cote.nom);
    });
}

/// `fadePopupsIn` and `fadePopupsOut`: a menu, out of its window.
#[test]
fn menus_fade_like_hyprland() {
    both(|cote| {
        let mut client = Client::open(&cote.socket());
        client.show_window();
        let sans = cote.settled();
        client.open_menu();
        let vues = cote.watch(FONDU + 0.3);
        let posee = cote.settled();
        let (lieu, _) = seen(&posee, &sans, TEINTE).unwrap();
        // It overflows its window: nothing cuts it.
        assert_eq!(lieu[2..], [200.0, 150.0], "{}", cote.nom);
        let t = |quoi: &str, alphas| Trajet {
            quoi: format!("menu {quoi}"),
            boites: (lieu, lieu),
            alphas,
        };
        assert_follows(cote, &vues, &sans, TEINTE, &t("s'ouvre", (0.0, 1.0)));
        client.close_menu();
        let vues = cote.watch(FONDU + 0.3);
        assert_follows(cote, &vues, &sans, TEINTE, &t("se ferme", (1.0, 0.0)));
    });
}

/// The keyboard given to a window that closes halfway, a window reopened over
/// the image of the one before: nothing stays, nothing is lost.
#[test]
fn a_closing_interrupts_an_opening() {
    let cote = Cote::ours();
    let sans = cote.settled();
    for _ in 0..3 {
        let fenetre = cote.open("essai-moitie");
        std::thread::sleep(Duration::from_millis(500));
        let milieu = seen(&cote.banc.capture(), &sans, posee_plein()).unwrap();
        assert!(milieu.1 < 0.7, "déjà ouverte : {milieu:?}");
        drop(fenetre);
        let vues = cote.watch(0.5);
        // It leaves from where it was, and never shows itself whole.
        let plus = vues
            .iter()
            .filter_map(|(_, _, i)| seen(i, &sans, posee_plein()));
        let plus = plus.map(|(_, alpha)| alpha).fold(0.0, f64::max);
        assert!(plus <= milieu.1 + 0.1, "elle ressurgit : {plus:.2}");
        assert!(plus > 0.1, "elle disparaît d'un coup");
    }
    let apres = cote.settled();
    assert!(seen(&apres, &sans, posee_plein()).is_none());
    // The reduced motion leaves nothing to see but the ends.
    cote.order("eval kinesis.config({ animations = { reduced_motion = true } })");
    let fenetre = cote.open("essai-moitie");
    wait_for("elle est là d'un coup", || {
        seen(&cote.banc.capture(), &sans, posee_plein()).is_some()
    });
    let vue = seen(&cote.banc.capture(), &sans, posee_plein()).unwrap();
    assert_eq!(vue.0, BUT);
    drop(fenetre);
    for (_, _, image) in cote.watch(0.4) {
        let vue = seen(&image, &sans, posee_plein());
        assert!(vue.is_none_or(|(boite, alpha)| boite == BUT && alpha > 0.98));
    }
}

/// What the client of the layers and of the menus draws.
const TEINTE: [u8; 3] = [0xe0, 0xc0, 0x20];

/// A client that lays a bar, or opens a menu.
struct Client {
    file: EventQueue<Objets>,
    objets: Objets,
}

struct Objets {
    poignee: QueueHandle<Objets>,
    compositeur: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    base: xdg_wm_base::XdgWmBase,
    coquille: zwlr_layer_shell_v1::ZwlrLayerShellV1,
    /// The last surface shown, and the shell of the window.
    surface: Option<wl_surface::WlSurface>,
    fenetre: Option<xdg_surface::XdgSurface>,
    barre: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
    menu: Option<(xdg_popup::XdgPopup, xdg_surface::XdgSurface)>,
    configuree: bool,
    /// True while one of our surfaces holds the keyboard.
    clavier: bool,
}

impl Client {
    fn open(socket: &Path) -> Self {
        let connexion = Connection::from_socket(UnixStream::connect(socket).unwrap()).unwrap();
        let (globales, file) = registry_queue_init::<Objets>(&connexion).unwrap();
        let poignee = file.handle();
        let siege: wl_seat::WlSeat = globales.bind(&poignee, 1..=5, ()).unwrap();
        siege.get_keyboard(&poignee, ());
        let objets = Objets {
            compositeur: globales.bind(&poignee, 4..=6, ()).unwrap(),
            shm: globales.bind(&poignee, 1..=1, ()).unwrap(),
            base: globales.bind(&poignee, 1..=5, ()).unwrap(),
            coquille: globales.bind(&poignee, 1..=4, ()).unwrap(),
            surface: None,
            fenetre: None,
            barre: None,
            menu: None,
            configuree: false,
            clavier: false,
            poignee,
        };
        Self { file, objets }
    }

    /// Commits, waits for the configure, then draws.
    fn show(&mut self, surface: wl_surface::WlSurface, (l, h): (i32, i32), teinte: [u8; 3]) {
        self.objets.configuree = false;
        surface.commit();
        let limite = Instant::now() + Duration::from_secs(5);
        while !self.objets.configuree {
            assert!(Instant::now() < limite, "pas de configuration");
            self.file.roundtrip(&mut self.objets).unwrap();
        }
        let chemin = std::env::temp_dir().join(format!(
            "kinesis-feuille-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let mut fichier = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&chemin)
            .unwrap();
        let pixel = [teinte[2], teinte[1], teinte[0], 255];
        fichier.write_all(&pixel.repeat((l * h) as usize)).unwrap();
        std::fs::remove_file(&chemin).unwrap();
        let Objets { shm, poignee, .. } = &self.objets;
        let reserve = shm.create_pool(fichier.as_fd(), l * h * 4, poignee, ());
        let format = wl_shm::Format::Argb8888;
        let tampon = reserve.create_buffer(0, l, h, l * 4, format, poignee, ());
        surface.attach(Some(&tampon), 0, 0);
        surface.damage(0, 0, l, h);
        surface.commit();
        self.objets.surface = Some(surface);
        self.file.roundtrip(&mut self.objets).unwrap();
    }

    fn lay_bar(&mut self, espace: &str) {
        let Objets {
            poignee,
            coquille,
            compositeur,
            ..
        } = &self.objets;
        let surface = compositeur.create_surface(poignee, ());
        let niveau = zwlr_layer_shell_v1::Layer::Top;
        let couche = coquille.get_layer_surface(&surface, None, niveau, espace.into(), poignee, ());
        use zwlr_layer_surface_v1::Anchor;
        couche.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
        couche.set_size(0, 100);
        couche.set_exclusive_zone(-1);
        self.objets.barre = Some(couche);
        self.show(surface, (1280, 100), TEINTE);
    }

    /// A layer of this level and size: over the whole width from the top, or
    /// in the middle of the screen when it is narrower.
    fn lay_layer(
        &mut self,
        espace: &str,
        niveau: zwlr_layer_shell_v1::Layer,
        (l, h): (i32, i32),
        teinte: [u8; 3],
        clavier: bool,
    ) {
        use zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity};
        let Objets {
            poignee,
            coquille,
            compositeur,
            ..
        } = &self.objets;
        let surface = compositeur.create_surface(poignee, ());
        let couche = coquille.get_layer_surface(&surface, None, niveau, espace.into(), poignee, ());
        if l == 1280 {
            couche.set_anchor(Anchor::Top);
        }
        couche.set_size(l as u32, h as u32);
        couche.set_exclusive_zone(-1);
        if clavier {
            couche.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        }
        self.objets.barre = Some(couche);
        self.show(surface, (l, h), teinte);
    }

    /// Waits until our surfaces hold the keyboard, or no longer do.
    fn wait_keyboard(&mut self, voulu: bool, nom: &str) {
        wait_for(&format!("{nom} : clavier tenu = {voulu}"), || {
            self.file.roundtrip(&mut self.objets).unwrap();
            self.objets.clavier == voulu
        });
    }

    fn show_window(&mut self) {
        let Objets {
            poignee,
            base,
            compositeur,
            ..
        } = &self.objets;
        let surface = compositeur.create_surface(poignee, ());
        let xdg = base.get_xdg_surface(&surface, poignee, ());
        let toplevel = xdg.get_toplevel(poignee, ());
        toplevel.set_app_id("essai-simple".into());
        self.objets.fenetre = Some(xdg);
        self.show(surface, (400, 300), [0x10, 0x20, 0x30]);
    }

    /// A menu from the bottom right corner of the window, outwards.
    fn open_menu(&mut self) {
        let Objets {
            poignee,
            base,
            compositeur,
            fenetre,
            ..
        } = &self.objets;
        let place = base.create_positioner(poignee, ());
        place.set_size(200, 150);
        place.set_anchor_rect(300, 200, 10, 10);
        place.set_anchor(xdg_positioner::Anchor::BottomRight);
        place.set_gravity(xdg_positioner::Gravity::BottomRight);
        let surface = compositeur.create_surface(poignee, ());
        let xdg = base.get_xdg_surface(&surface, poignee, ());
        let menu = xdg.get_popup(fenetre.as_ref(), &place, poignee, ());
        self.objets.menu = Some((menu, xdg));
        self.show(surface, (200, 150), TEINTE);
    }

    fn close_menu(&mut self) {
        let (menu, xdg) = self.objets.menu.take().unwrap();
        menu.destroy();
        xdg.destroy();
        self.objets.surface.take().unwrap().destroy();
        self.file.roundtrip(&mut self.objets).unwrap();
    }

    /// Puts the bar away: by its role first, the way GTK does, or by its
    /// image alone.
    fn hide(&mut self, image_seule: bool) {
        let surface = self.objets.surface.as_ref().unwrap();
        if !image_seule {
            self.objets.barre.take().unwrap().destroy();
        }
        surface.attach(None, 0, 0);
        surface.commit();
        self.file.roundtrip(&mut self.objets).unwrap();
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Objets {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Objets {
    fn event(
        objets: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            xdg.ack_configure(serial);
            objets.configuree = true;
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for Objets {
    fn event(
        objets: &mut Self,
        couche: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        evenement: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = evenement {
            couche.ack_configure(serial);
            objets.configuree = true;
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Objets {
    fn event(
        objets: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        evenement: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_keyboard::Event::Enter { .. } => objets.clavier = true,
            wl_keyboard::Event::Leave { .. } => objets.clavier = false,
            _ => {}
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Objets {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
        }
    }
}

delegate_noop!(Objets: ignore wl_compositor::WlCompositor);
delegate_noop!(Objets: ignore wl_seat::WlSeat);
delegate_noop!(Objets: ignore wl_surface::WlSurface);
delegate_noop!(Objets: ignore wl_shm::WlShm);
delegate_noop!(Objets: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Objets: ignore wl_buffer::WlBuffer);
delegate_noop!(Objets: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(Objets: ignore xdg_positioner::XdgPositioner);
delegate_noop!(Objets: ignore xdg_popup::XdgPopup);
delegate_noop!(Objets: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
