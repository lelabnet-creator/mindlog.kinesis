//! The Lua configuration, reread while Kinesis is running.

use std::fs;
use std::time::{Duration, Instant};

use crate::banc::{Banc, wait_for};

const ROUGE: &str = "kinesis.config({ background = { top = '#ff0000', bottom = '#ff0000' } })\n";

fn is_red(banc: &Banc) -> bool {
    // Between the edge and the first tile.
    banc.capture().pixel(8, 700)[0] > 200
}

#[test]
fn it_rereads_itself_in_under_100_ms() {
    let banc = Banc::new();
    let fichier = banc.dossier.join("kinesis.lua");
    let mut durees = Vec::new();
    for rang in 0..10u8 {
        let vert = 60 + rang * 15;
        let texte = format!(
            "kinesis.config({{ background = {{ top = '#00{vert:02x}00', bottom = '#00{vert:02x}00', parallax = 0 }} }})"
        );
        let depart = Instant::now();
        // Every other time, like the editors that replace the file.
        if rang % 2 == 0 {
            fs::write(&fichier, texte).unwrap();
        } else {
            let nouveau = banc.dossier.join("nouveau");
            fs::write(&nouveau, texte).unwrap();
            fs::rename(nouveau, &fichier).unwrap();
        }
        wait_for("la couleur change", || {
            banc.capture().pixel(20, 700)[1].abs_diff(vert) < 3
        });
        durees.push(depart.elapsed());
    }
    // Capture included. The median: another test may be occupying the machine.
    durees.sort();
    println!("{durees:?}");
    assert!(durees[5] < Duration::from_millis(100), "{durees:?}");
}

#[test]
fn a_fault_shows_up_and_changes_nothing() {
    let banc = Banc::new();
    let fichier = banc.dossier.join("kinesis.lua");
    fs::write(&fichier, ROUGE).unwrap();
    wait_for("le fond est rouge", || is_red(&banc));
    assert_eq!(banc.state().erreur, None);

    for (texte, attendu) in [
        (
            "\nkinesis.config({ motion = { stiffness = 'vite' } })",
            "kinesis.lua:2: motion.stiffness :",
        ),
        (
            "kinesis.config({ background = { top = '#0000ff' } })\nrien.du_tout()",
            "kinesis.lua:2:",
        ),
        ("kinesis.config({", "kinesis.lua:1:"),
        ("while true do end", "tourne sans fin"),
    ] {
        fs::write(&fichier, texte).unwrap();
        // Une patience plus grande que celle de `wait_for`: la course du
        // cas « tourne sans fin » demande à Kinesis plusieurs secondes de
        // son processeur avant de dire la faute, et le vérificateur sert
        // tous les paquets à la fois.
        let depart = Instant::now();
        while !banc
            .state()
            .erreur
            .is_some_and(|erreur| erreur.contains(attendu))
        {
            assert!(
                depart.elapsed() < Duration::from_secs(25),
                "trop long : la faute est dite ({attendu})"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(is_red(&banc), "l'ancienne configuration reste");
        // The banner is there: its dark background, over the red.
        let image = banc.capture();
        let sombres = (0..1280).filter(|x| image.pixel(*x, 22)[0] < 0x30).count();
        assert!(sombres > 300, "{sombres} pixels de bandeau");
    }
    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        fs::write(&fichier, "kinesis.config({ windows = { bordr = 3 } })").unwrap();
        wait_for("la faute change", || {
            banc.state()
                .erreur
                .is_some_and(|erreur| erreur.contains("bordr "))
        });
        banc.capture();
        fs::copy(
            banc.dossier.join("capture.png"),
            std::path::Path::new(&ou).join("faute.png"),
        )
        .unwrap();
    }

    fs::write(&fichier, ROUGE).unwrap();
    wait_for("le bandeau s'en va", || banc.state().erreur.is_none());
    assert!(banc.capture().pixel(640, 22)[0] > 200);
}

/// Like Hyprland: at startup, one fault does not carry the rest away. Then,
/// the last valid version wins over a faulty one.
#[test]
fn a_fault_at_startup_leaves_the_rest() {
    let faute = "hl.config({ general = { gaps_in = 'x', zz = 1 } })\n";
    let banc = Banc::with_config("1280x800", &format!("{faute}{ROUGE}"));
    let dit = |attendu: &str| {
        let erreur = banc.state().erreur;
        erreur.is_some_and(|erreur| erreur.contains(attendu))
    };
    assert!(is_red(&banc));
    assert!(dit("kinesis.lua:1: hl.config : ") && dit("(et 1 de plus"));

    let fichier = banc.dossier.join("kinesis.lua");
    let bleu = ROUGE.replace("#ff0000", "#0000ff");
    // Still faulty: it replaces the startup one all the same.
    fs::write(&fichier, format!("hl.env({{}})\n{bleu}")).unwrap();
    wait_for("le fond est bleu", || !is_red(&banc));
    assert!(dit("kinesis.lua:1: hl.env : "));

    fs::write(&fichier, ROUGE).unwrap();
    wait_for("le fond est rouge", || is_red(&banc));
    assert_eq!(banc.state().erreur, None);

    fs::write(&fichier, format!("{bleu}{faute}")).unwrap();
    wait_for("la faute est dite", || dit("kinesis.lua:2: hl.config : "));
    assert!(is_red(&banc), "la dernière version juste reste");
}

#[test]
fn its_modules_are_watched_too() {
    let banc = Banc::new();
    fs::create_dir(banc.dossier.join("morceaux")).unwrap();
    let module = banc.dossier.join("morceaux/fond.lua");
    // The module is faulty first: it must be watched all the same.
    fs::write(&module, "rien.du_tout()").unwrap();
    fs::write(banc.dossier.join("kinesis.lua"), "require('morceaux.fond')").unwrap();
    wait_for("la faute du module est dite", || {
        banc.state()
            .erreur
            .is_some_and(|erreur| erreur.contains("fond.lua:1:"))
    });
    fs::write(&module, ROUGE).unwrap();
    wait_for("le module corrigé s'applique", || is_red(&banc));
}

/// The criterion of LUA-3: while a configuration runs forever, Kinesis
/// keeps answering and drawing.
#[test]
fn an_endless_loop_does_not_freeze_the_display() {
    let banc = Banc::new();
    let _fenetre = banc.tile("a");
    let fichier = banc.dossier.join("kinesis.lua");
    fs::write(&fichier, "while true do end").unwrap();
    let depart = Instant::now();
    let mut attentes = Vec::new();
    while banc.state().erreur.is_none() {
        let demande = Instant::now();
        banc.capture();
        attentes.push(demande.elapsed());
        assert!(depart.elapsed() < Duration::from_secs(8));
    }
    attentes.sort();
    let (nombre, mediane, pire) = (
        attentes.len(),
        attentes[attentes.len() / 2],
        attentes.last(),
    );
    println!(
        "{nombre} images en {:?}, médiane {mediane:?}, pire {pire:?}",
        depart.elapsed()
    );
    assert!(
        depart.elapsed() > Duration::from_secs(1),
        "elle a bien tourné"
    );
    assert!(*pire.unwrap() < Duration::from_millis(200), "{pire:?}");
    // The most recent one wins, even if the other is still running.
    fs::write(&fichier, "while true do end").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    fs::write(&fichier, ROUGE).unwrap();
    let depart = Instant::now();
    wait_for("la suivante s'applique", || is_red(&banc));
    assert!(depart.elapsed() < Duration::from_secs(1));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(banc.state().erreur, None);
    assert!(is_red(&banc));
}

/// Reread on another thread, it still sees the desktop.
#[test]
fn it_sees_the_windows_while_rereading_itself() {
    let banc = Banc::new();
    let _fenetre = banc.tile("a");
    let texte = format!(
        "if #hl.get_windows() == 1 and hl.get_active_window().class == 'a' then {ROUGE} end"
    );
    fs::write(banc.dossier.join("kinesis.lua"), texte).unwrap();
    wait_for("elle a vu la fenêtre", || is_red(&banc));
}

#[test]
fn an_endless_shortcut_is_cut_and_tells_where() {
    let banc = Banc::with_config(
        "1280x800",
        "hl.bind('F1', function()\n while true do end\nend)\nhl.bind('F2', hl.dsp.window.float())",
    );
    let _fenetre = banc.tile("a");
    let avant = banc.place("a");
    banc.press_keys(&[59]);
    wait_for("la boucle est dite", || {
        let erreur = banc.state().erreur;
        erreur.is_some_and(|dit| {
            dit.contains("kinesis.lua, ligne 1\nDéclenchée par : raccourci F1\n")
                && dit.contains("Cause : trop longue")
                && dit.contains("kinesis.lua:2)")
        })
    });
    banc.press_keys(&[60]);
    wait_for("les autres raccourcis vivent", || banc.place("a") != avant);
}

/// What a program lays by `hyprctl eval` tells its name, not « eval », and
/// what called it.
#[test]
fn a_failing_function_tells_its_program_and_what_called_it() {
    let banc = Banc::new();
    let texte = "-- @source lecteur.lua (Panorama)\nhl.timer(function()\n error('non')\nend, { timeout = 20, type = 'repeat' })";
    assert_eq!(request(&banc, &format!("eval {texte}")), "ok");
    wait_for("la faute est située", || {
        banc.state().erreur.as_deref()
            == Some(
                "Fichier : lecteur.lua (Panorama), ligne 2\n\
                 Déclenchée par : minuterie, toutes les 20 ms\n\
                 Cause : lecteur.lua (Panorama):3: non",
            )
    });
}

/// Kinesis's own file reads the configuration of Hyprland, then says what is
/// ours alone (QUO-19): the first one never carries a word of the second.
#[test]
fn it_includes_the_configuration_of_hyprland() {
    let banc = Banc::new();
    let hypr = banc.dossier.join("hypr-utilisateur");
    fs::create_dir_all(hypr.join("morceaux")).unwrap();
    let principal = "require('morceaux.decor')\nhl.config({ general = { gaps_in = 3 } })\n";
    fs::write(hypr.join("hyprland.lua"), principal).unwrap();
    let decor = hypr.join("morceaux/decor.lua");
    let bordure = |taille: u8| format!("hl.config({{ general = {{ border_size = {taille} }} }})\n");
    fs::write(&decor, bordure(7)).unwrap();
    // A module of the same name as nothing over there, beside our own file.
    fs::write(banc.dossier.join("notre.lua"), ROUGE).unwrap();
    let ecrire = |fichier: &str| {
        let texte = format!(
            "kinesis.include('{}/{fichier}')\nrequire('notre')\n",
            hypr.display()
        );
        fs::write(banc.dossier.join("kinesis.lua"), texte).unwrap();
    };
    let lire = |cle: &str| request(&banc, &format!("getoption general:{cle}"));
    ecrire("hyprland.lua");
    wait_for("les deux fichiers sont lus", || {
        is_red(&banc) && lire("border_size").starts_with("int: 7")
    });
    assert_eq!(banc.state().erreur, None);
    assert!(lire("gaps_in").contains('3'), "{}", lire("gaps_in"));

    // hyprdesk rewrites a piece of it: it is reread.
    fs::write(&decor, bordure(4)).unwrap();
    wait_for("le morceau est relu", || {
        lire("border_size").starts_with("int: 4")
    });
    assert!(is_red(&banc));

    // A setting a tool changes goes to our base, not into its files.
    let reponse = request(&banc, "eval hl.config({ general = { border_size = 9 } })");
    assert_eq!(reponse, "ok");
    assert_eq!(fs::read_to_string(&decor).unwrap(), bordure(4));
    assert_eq!(
        fs::read_to_string(hypr.join("hyprland.lua")).unwrap(),
        principal
    );

    // Absent, it is said, and nothing changes.
    ecrire("ailleurs.lua");
    wait_for("la faute est dite", || {
        let erreur = banc.state().erreur;
        erreur.is_some_and(|erreur| erreur.contains("ailleurs.lua"))
    });
    assert!(is_red(&banc));
}

pub fn request(banc: &Banc, demande: &str) -> String {
    use std::io::{Read, Write};
    let mut instances = fs::read_dir(banc.dossier.join("hypr")).unwrap().flatten();
    let mut flux = instances
        .find_map(|i| std::os::unix::net::UnixStream::connect(i.path().join(".socket.sock")).ok())
        .unwrap();
    flux.write_all(demande.as_bytes()).unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}
