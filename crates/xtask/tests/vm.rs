//! Kinesis in the test virtual machine: sole master of the screen, the
//! keyboard and the mouse. Keys and the mouse there are the hardware's.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_ipc::{Demande, Etat, Reponse};
use xtask::bac::workspace_root;
use xtask::vm::{Machine, Materiel};

/// Asks the machine for its state and unwraps the answer.
fn state(machine: &Machine) -> Etat {
    match machine.request(&Demande::Etat).unwrap() {
        Reponse::Etat(etat) => etat,
        autre => panic!("état attendu, reçu {autre:?}"),
    }
}

/// Waits until `condition` holds, failing with the machine console after 8 s.
fn wait_for(machine: &Machine, quoi: &str, condition: impl Fn() -> bool) {
    let limite = Instant::now() + Duration::from_secs(8);
    while !condition() {
        let journal = machine.console_log();
        assert!(Instant::now() < limite, "trop long : {quoi}\n{journal}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_png(fichier: &Path) -> (u32, usize, Vec<u8>) {
    let source = BufReader::new(File::open(fichier).unwrap());
    let mut lecteur = png::Decoder::new(source).read_info().unwrap();
    let mut pixels = vec![0; lecteur.output_buffer_size().unwrap()];
    let info = lecteur.next_frame(&mut pixels).unwrap();
    (info.width, info.color_type.samples(), pixels)
}

/// How many pixels of the screen differ from what Kinesis says it shows,
/// outside of the cursor, which the capture does not contain.
fn mismatches(machine: &Machine) -> usize {
    let photo = machine.exchange().join("photo.png");
    // The two only compare if nothing drew itself in between: a terminal may
    // still be writing its last line.
    wait_for(machine, "une image qui ne change plus", || {
        let images = state(machine).images;
        std::thread::sleep(Duration::from_millis(100));
        machine.screenshot(&photo).unwrap();
        let demande = Demande::Capture("/echange/capture.png".into());
        assert_eq!(machine.request(&demande).unwrap(), Reponse::Fait);
        state(machine).images == images
    });
    let (largeur, pas, ecran) = read_png(&photo);
    let (_, pas_capture, capture) = read_png(&machine.exchange().join("capture.png"));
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
    // All inside a square the size of the cursor?
    let etendue = |axe: fn(&(u32, u32)) -> u32| {
        let valeurs = ecarts.iter().map(axe);
        valeurs.clone().max().unwrap_or(0) - valeurs.min().unwrap_or(0)
    };
    if etendue(|p| p.0) < 32 && etendue(|p| p.1) < 32 {
        return 0;
    }
    ecarts.len()
}

/// Types a word on the machine's keyboard.
fn type_text(machine: &Machine, texte: &str) {
    for lettre in texte.chars() {
        let nom = match lettre {
            ' ' => "spc".into(),
            '/' => "slash".into(),
            '\n' => "ret".into(),
            autre => autre.to_string(),
        };
        for enfoncee in [true, false] {
            machine.press_key(&nom, enfoncee).unwrap();
        }
    }
}

/// Starts the session, and checks the screen shows Kinesis's image.
fn session(partage: bool, logind: bool) -> Option<Machine> {
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return None;
    }
    let materiel = Materiel {
        fenetre: false,
        partage,
        logind,
    };
    let depart = Instant::now();
    let machine = Machine::start(&workspace_root(), &["--session"], materiel).unwrap();
    println!("logind {logind} : ouverte en {:?}", depart.elapsed());
    wait_for(&machine, "première image", || state(&machine).images > 0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(mismatches(&machine), 0);
    // `copie` is colored in the log: only its value is readable as is.
    let journal = machine.console_log();
    let ligne = journal.lines().find(|ligne| ligne.contains("prêtes"));
    assert!(
        ligne.unwrap().contains(&(!partage).to_string()),
        "{journal}"
    );
    Some(machine)
}

#[test]
fn a_card_without_sharing_receives_a_copy() {
    drop(session(false, false));
}

#[test]
fn kinesis_is_the_session() {
    let Some(machine) = session(true, false) else {
        return;
    };

    // At rest, nothing is drawn.
    let avant = state(&machine).images;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(state(&machine).images, avant);

    // The hardware's keyboard and mouse: a window, a screen, a drag.
    let terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let terminal = terminal.split(' ').map(str::to_owned).collect();
    machine.request(&Demande::Lancer(terminal)).unwrap();
    wait_for(&machine, "le terminal s'ouvre", || {
        state(&machine).fenetres.iter().any(|f| f.active)
    });
    wait_for(&machine, "la frappe arrive au terminal", || {
        // The terminal takes a moment to be ready: we try again.
        type_text(&machine, "touch /echange/bonjour\n");
        std::thread::sleep(Duration::from_millis(200));
        machine.exchange().join("bonjour").exists()
    });
    assert_eq!(mismatches(&machine), 0);

    for enfoncee in [true, false] {
        machine.press_key("alt", enfoncee).unwrap();
        machine.press_key("2", enfoncee).unwrap();
    }
    wait_for(&machine, "l'écran 2", || {
        state(&machine).ecran == (1, 0) && !state(&machine).en_mouvement
    });

    let depart = state(&machine).camera.0;
    machine.move_mouse(0.2, 0.5).unwrap();
    machine.press_key("alt", true).unwrap();
    // The keyboard and the mouse are two devices: nothing orders two events
    // that close together.
    std::thread::sleep(Duration::from_millis(100));
    machine.press_button(true).unwrap();
    machine.move_mouse(0.4, 0.5).unwrap();
    let voulue = depart - 0.2 * 1280.0;
    wait_for(&machine, "la vue suit la souris", || {
        let camera = state(&machine).camera.0;
        let suivie = (camera - voulue).abs() < 1.5;
        if !suivie {
            println!("caméra en {camera}, attendue en {voulue}");
        }
        suivie
    });
    machine.press_button(false).unwrap();
    machine.press_key("alt", false).unwrap();
}

#[test]
fn logind_lends_the_screen_to_a_plain_user() {
    let Some(machine) = session(true, true) else {
        return;
    };
    assert!(
        machine
            .console_log()
            .contains("session accordée par logind")
    );

    // Ctrl + Alt + F2: another console takes the screen.
    let console = |touche: &str| {
        for (nom, enfoncee) in [
            ("ctrl", true),
            ("alt", true),
            (touche, true),
            (touche, false),
            ("alt", false),
            ("ctrl", false),
        ] {
            machine.press_key(nom, enfoncee).unwrap();
        }
    };
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();
    for tour in 1..=2 {
        console("f2");
        wait_for(&machine, "l'autre console", || dit("écran repris") == tour);
        let images = state(&machine).images;
        machine
            .request(&Demande::Ecran {
                colonne: 1,
                ligne: 0,
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            state(&machine).images,
            images,
            "rien ne se dessine en coulisse"
        );
        assert_ne!(
            mismatches(&machine),
            0,
            "l'écran devrait montrer la console"
        );

        // Back: the kernel takes care of it, then Kinesis takes everything
        // again.
        console("f1");
        wait_for(&machine, "le retour", || dit("écran rendu") == tour);
        wait_for(&machine, "la vue finit sa course", || {
            state(&machine).images > images && !state(&machine).en_mouvement
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(mismatches(&machine), 0);
        // The keyboard came back too.
        for enfoncee in [true, false] {
            machine.press_key("alt", enfoncee).unwrap();
            machine.press_key("1", enfoncee).unwrap();
        }
        wait_for(&machine, "l'écran 1", || {
            state(&machine).ecran == (0, 0) && !state(&machine).en_mouvement
        });
    }
}
