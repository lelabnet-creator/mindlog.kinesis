//! What the layouts cost the processor, from 1 to 1000 windows.
//!
//! `cargo run --release -p kinesis-core --example mesures`: a table in
//! Markdown, kept in `docs/mesures-dispositions.md`. Nothing is drawn here:
//! the render and its card are measured apart, by `cargo xtask measure`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use kinesis_core::tuiles::{Rangement, Regles};
use kinesis_core::{Choix, Ecran, Fenetre, GesteIlot, Marges, Point, Rect, Sens, Vue};
use kinesis_motion::Ressort;

const ZONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const NOMBRES: [u64; 6] = [1, 10, 50, 100, 500, 1000];
const RANGEMENTS: [Rangement; 5] = [
    Rangement::Dwindle,
    Rangement::Maitre,
    Rangement::Defilant,
    Rangement::Monocle,
    Rangement::Libre,
];

/// The median of many runs, each on a state of its own.
fn median<T>(mut prepare: impl FnMut() -> T, mut geste: impl FnMut(&mut T)) -> Duration {
    let mut durees: Vec<Duration> = (0..101)
        .map(|_| {
            let mut etat = prepare();
            let depart = Instant::now();
            geste(&mut etat);
            let duree = depart.elapsed();
            black_box(&etat);
            duree
        })
        .collect();
    durees.sort_unstable();
    durees[durees.len() / 2]
}

/// A point that changes with each window, the same at every run.
fn point(rang: u64) -> Point {
    let part = |n: u64| ((rang + 1) * n % 997) as f64 / 997.0;
    Point {
        x: ZONE.l * part(619),
        y: ZONE.h * part(383),
    }
}

fn screen(nombre: u64, regles: &Regles) -> Ecran {
    let mut ecran = Ecran::new(ZONE, Marges::default(), regles);
    for fenetre in 0..nombre {
        ecran.open(Fenetre(fenetre), point(fenetre), regles, true);
    }
    ecran
}

/// What the hand asks of a crowded free plan: whether an index of the boxes
/// would pay (DISP-11).
fn crowd() {
    println!("\n| Libre, fenêtres | Traîner | Guides |");
    println!("|---:|---:|---:|");
    let micro = |duree: Duration| format!("{:.1}", duree.as_secs_f64() * 1e6);
    let regles = Regles {
        rangement: Rangement::Libre,
        ..Regles::default()
    };
    for nombre in NOMBRES {
        let ecran = screen(nombre, &regles);
        let vue = Vue {
            cadre: ZONE,
            pixel: 1.0,
        };
        let trainer = median(
            || ecran.clone(),
            |ecran| {
                black_box(ecran.drag((3.0, 2.0), (0.0, 0.0), Some(&vue), &regles));
            },
        );
        let guides = median(
            || ecran.clone(),
            |ecran| {
                black_box(ecran.guides(&vue, false, &regles));
            },
        );
        println!("| {nombre} | {} | {} |", micro(trainer), micro(guides));
    }
}

/// All the windows of the free plan in one island, loose or tiled.
fn islands() {
    println!("\n| Îlot | Fenêtres | Places | Traîner | Redimensionner | Ranger |");
    println!("|---|---:|---:|---:|---:|---:|");
    let micro = |duree: Duration| format!("{:.1}", duree.as_secs_f64() * 1e6);
    let regles = Regles {
        rangement: Rangement::Libre,
        ..Regles::default()
    };
    let ranger = |rangement| GesteIlot::Ranger(None, Some(rangement));
    for rangement in [None, Some(Rangement::Dwindle), Some(Rangement::Monocle)] {
        for nombre in NOMBRES {
            let mut ecran = screen(nombre, &regles);
            let tout = Choix::Vues(Rect::new(-1e6, -1e6, 2e6, 2e6));
            let creer = GesteIlot::Creer("tout".into(), tout);
            ecran.island(&creer, &regles).unwrap();
            if let Some(rangement) = rangement {
                ecran.island(&ranger(rangement), &regles).unwrap();
            }
            let places = median(
                || ecran.clone(),
                |ecran| {
                    black_box(ecran.placements(&regles));
                },
            );
            let trainer = median(
                || ecran.clone(),
                |ecran| {
                    ecran.drag_island("tout", (3.0, 2.0), (0.0, 0.0), None, &regles);
                },
            );
            let tirer = GesteIlot::Agrandir(None, (12.0, 8.0));
            let tirer = median(
                || ecran.clone(),
                |ecran| ecran.island(&tirer, &regles).unwrap(),
            );
            let changer = median(
                || ecran.clone(),
                |ecran| ecran.island(&ranger(Rangement::Maitre), &regles).unwrap(),
            );
            let nom = rangement.map_or("sans", Rangement::name);
            println!(
                "| {nom} | {nombre} | {} | {} | {} | {} |",
                micro(places),
                micro(trainer),
                micro(tirer),
                micro(changer),
            );
        }
    }
}

fn main() {
    println!("| Layout | Fenêtres | Ouvrir | Places | Voisine | Redimensionner | Changer |");
    println!("|---|---:|---:|---:|---:|---:|---:|");
    let micro = |duree: Duration| format!("{:.1}", duree.as_secs_f64() * 1e6);
    for rangement in RANGEMENTS {
        let regles = Regles {
            rangement,
            ..Regles::default()
        };
        let autre = Regles {
            rangement: if rangement == Rangement::Maitre {
                Rangement::Dwindle
            } else {
                Rangement::Maitre
            },
            ..Regles::default()
        };
        for nombre in NOMBRES {
            let ecran = screen(nombre, &regles);
            let neuve = Fenetre(nombre);
            let ouvrir = median(
                || ecran.clone(),
                |ecran| ecran.open(neuve, point(nombre), &regles, true),
            );
            let places = median(
                || ecran.clone(),
                |ecran| {
                    black_box(ecran.placements(&regles));
                },
            );
            let voisine = median(
                || ecran.clone(),
                |ecran| {
                    black_box(ecran.neighbor(Sens::Gauche));
                },
            );
            let tirer = median(
                || ecran.clone(),
                |ecran| ecran.resize((12.0, 8.0), None, &regles),
            );
            let changer = median(
                || ecran.clone(),
                |ecran| ecran.relayout(ZONE, Marges::default(), &autre),
            );
            println!(
                "| {rangement:?} | {nombre} | {} | {} | {} | {} | {} |",
                micro(ouvrir),
                micro(places),
                micro(voisine),
                micro(tirer),
                micro(changer),
            );
        }
    }
    islands();
    crowd();
    println!("\n| Ressorts | Une image |\n|---:|---:|");
    for nombre in NOMBRES {
        // Position and size: four springs for each window.
        let ressorts = vec![Ressort::immobile(0.0, 250.0); nombre as usize * 4];
        let image = median(
            || {
                let mut ressorts = ressorts.clone();
                for ressort in &mut ressorts {
                    ressort.cible = 400.0;
                }
                ressorts
            },
            |ressorts| {
                for ressort in ressorts {
                    ressort.avancer(1.0 / 144.0);
                }
            },
        );
        println!("| {} | {} |", nombre * 4, micro(image));
    }
}
