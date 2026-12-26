//! TEMPORARY probe: where Hyprland's scrolling drops a new window.

use kinesis_banc::{Fenetre, Oracle, Taille};

use crate::banc::Banc;

#[test]
fn probe_scrolling_drop() {
    if !Oracle::available() {
        eprintln!("pas d'oracle");
        return;
    }
    let banc = Banc::new();
    let hote = banc.dossier.join("wayland-1");
    let lua = r#"hl.config({ general = { gaps_in = 0, gaps_out = 0, border_size = 0, layout = "scrolling" }, scrolling = { direction = "up", column_width = 0.5, fullscreen_on_one_column = false, focus_fit_method = 1, follow_focus = 1 } })"#;
    let oracle = Oracle::launch(&hote, &banc.dossier.join("oracle"), lua).unwrap();
    let mut vivantes = Vec::new();
    for nom in ["f1", "f2", "f3"] {
        vivantes.push(Fenetre::open(&oracle.socket(), nom, Taille::Suivie(400, 300)).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let etat = |oracle: &Oracle| {
        let mut lignes = Vec::new();
        for vue in oracle.json("clients").unwrap().as_array().unwrap() {
            lignes.push(format!(
                "{} at {:?}",
                vue["class"].as_str().unwrap(),
                [vue["at"][0].clone(), vue["at"][1].clone()]
            ));
        }
        lignes.join(" ; ")
    };
    println!("depart : {}", etat(&oracle));
    println!("curseur : {:?}", oracle.json("cursorpos").unwrap());
    // Ouvre une fenêtre, la ferme, et recommence sans bouger le curseur.
    for essai in 0..3 {
        let f = Fenetre::open(&oracle.socket(), "sonde", Taille::Suivie(400, 300)).unwrap();
        vivantes.push(f);
        std::thread::sleep(std::time::Duration::from_millis(200));
        println!("essai {essai} : {}", etat(&oracle));
        let derniere = vivantes.pop();
        drop(derniere);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let active = oracle.json("activewindow").unwrap();
        println!(
            "apres fermeture : {} ; active {}",
            etat(&oracle),
            active["class"].as_str().unwrap_or("?")
        );
    }
}
