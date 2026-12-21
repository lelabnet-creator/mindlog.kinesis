//! Kinesis dans la machine virtuelle d'essai : seul maître de l'écran, du
//! clavier et de la souris. Les touches et la souris y sont celles du matériel.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_ipc::{Demande, Etat, Reponse};
use xtask::bac::racine;
use xtask::vm::{Machine, Materiel};

fn etat(machine: &Machine) -> Etat {
    match machine.demander(&Demande::Etat).unwrap() {
        Reponse::Etat(etat) => etat,
        autre => panic!("état attendu, reçu {autre:?}"),
    }
}

fn attendre(machine: &Machine, quoi: &str, condition: impl Fn() -> bool) {
    let limite = Instant::now() + Duration::from_secs(8);
    while !condition() {
        let journal = machine.journal();
        assert!(Instant::now() < limite, "trop long : {quoi}\n{journal}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn lire_png(fichier: &Path) -> (u32, usize, Vec<u8>) {
    let source = BufReader::new(File::open(fichier).unwrap());
    let mut lecteur = png::Decoder::new(source).read_info().unwrap();
    let mut pixels = vec![0; lecteur.output_buffer_size().unwrap()];
    let info = lecteur.next_frame(&mut pixels).unwrap();
    (info.width, info.color_type.samples(), pixels)
}

/// Combien de pixels de l'écran diffèrent de ce que Kinesis dit montrer, hors
/// du curseur, que la capture ne contient pas.
fn ecarts(machine: &Machine) -> usize {
    let photo = machine.echange().join("photo.png");
    machine.photographier(&photo).unwrap();
    let demande = Demande::Capture("/echange/capture.png".into());
    assert_eq!(machine.demander(&demande).unwrap(), Reponse::Fait);
    let (largeur, pas, ecran) = lire_png(&photo);
    let (_, pas_capture, capture) = lire_png(&machine.echange().join("capture.png"));
    fs::remove_file(&photo).unwrap();
    assert_eq!(ecran.len() / pas, capture.len() / pas_capture);
    let mut ecarts = Vec::new();
    for (rang, (a, b)) in ecran
        .chunks_exact(pas)
        .zip(capture.chunks_exact(pas_capture))
        .enumerate()
    {
        if a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 1) {
            ecarts.push((rang as u32 % largeur, rang as u32 / largeur));
        }
    }
    // Tous dans un carré de la taille du curseur ?
    let etendue = |axe: fn(&(u32, u32)) -> u32| {
        let valeurs = ecarts.iter().map(axe);
        valeurs.clone().max().unwrap_or(0) - valeurs.min().unwrap_or(0)
    };
    if etendue(|p| p.0) < 32 && etendue(|p| p.1) < 32 {
        return 0;
    }
    ecarts.len()
}

/// Frappe un mot au clavier de la machine.
fn frapper(machine: &Machine, texte: &str) {
    for lettre in texte.chars() {
        let nom = match lettre {
            ' ' => "spc".into(),
            '/' => "slash".into(),
            '\n' => "ret".into(),
            autre => autre.to_string(),
        };
        for enfoncee in [true, false] {
            machine.touche(&nom, enfoncee).unwrap();
        }
    }
}

/// Démarre la session, et vérifie que l'écran montre l'image de Kinesis.
fn session(partage: bool) -> Option<Machine> {
    if !Machine::possible() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return None;
    }
    let materiel = Materiel {
        fenetre: false,
        partage,
    };
    let machine = Machine::demarrer(&racine(), &["--session"], materiel).unwrap();
    attendre(&machine, "première image", || etat(&machine).images > 0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(ecarts(&machine), 0);
    // `copie` est coloré dans le journal : seule sa valeur est lisible telle quelle.
    let journal = machine.journal();
    let ligne = journal.lines().find(|ligne| ligne.contains("prêtes"));
    assert!(
        ligne.unwrap().contains(&(!partage).to_string()),
        "{journal}"
    );
    Some(machine)
}

#[test]
fn une_carte_sans_partage_recoit_une_copie() {
    drop(session(false));
}

#[test]
fn kinesis_est_la_session() {
    let Some(machine) = session(true) else {
        return;
    };

    // Au repos, rien n'est dessiné.
    let avant = etat(&machine).images;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(etat(&machine).images, avant);

    // Le clavier et la souris du matériel : une fenêtre, un écran, une glisse.
    let terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let terminal = terminal.split(' ').map(str::to_owned).collect();
    machine.demander(&Demande::Lancer(terminal)).unwrap();
    attendre(&machine, "le terminal s'ouvre", || {
        etat(&machine).fenetres.iter().any(|f| f.active)
    });
    attendre(&machine, "la frappe arrive au terminal", || {
        // Le terminal met un instant à être prêt : on recommence.
        frapper(&machine, "touch /echange/bonjour\n");
        std::thread::sleep(Duration::from_millis(200));
        machine.echange().join("bonjour").exists()
    });
    assert_eq!(ecarts(&machine), 0);

    for enfoncee in [true, false] {
        machine.touche("alt", enfoncee).unwrap();
        machine.touche("right", enfoncee).unwrap();
    }
    attendre(&machine, "l'écran de droite", || {
        etat(&machine).ecran == (1, 0) && !etat(&machine).en_mouvement
    });

    let depart = etat(&machine).camera.0;
    machine.souris(0.2, 0.5).unwrap();
    machine.touche("alt", true).unwrap();
    machine.bouton(true).unwrap();
    machine.souris(0.4, 0.5).unwrap();
    attendre(&machine, "la vue suit la souris", || {
        (etat(&machine).camera.0 - (depart - 0.2 * 1280.0)).abs() < 1.5
    });
    machine.bouton(false).unwrap();
    machine.touche("alt", false).unwrap();
}
