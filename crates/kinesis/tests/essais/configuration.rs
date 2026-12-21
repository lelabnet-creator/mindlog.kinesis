//! La configuration Lua, relue pendant que Kinesis tourne.

use std::fs;
use std::time::{Duration, Instant};

use crate::banc::{Banc, attendre};

const ROUGE: &str = "kinesis.config({ fond = { haut = '#ff0000', bas = '#ff0000' } })\n";

fn est_rouge(banc: &Banc) -> bool {
    banc.capture().pixel(20, 700)[0] > 200
}

#[test]
fn elle_se_relit_en_moins_de_100_ms() {
    let banc = Banc::new();
    let fichier = banc.dossier.join("kinesis.lua");
    let mut durees = Vec::new();
    for rang in 0..10u8 {
        let vert = 60 + rang * 15;
        let texte = format!(
            "kinesis.config({{ fond = {{ haut = '#00{vert:02x}00', bas = '#00{vert:02x}00', parallaxe = 0 }} }})"
        );
        let depart = Instant::now();
        // Une fois sur deux, comme les éditeurs qui remplacent le fichier.
        if rang % 2 == 0 {
            fs::write(&fichier, texte).unwrap();
        } else {
            let nouveau = banc.dossier.join("nouveau");
            fs::write(&nouveau, texte).unwrap();
            fs::rename(nouveau, &fichier).unwrap();
        }
        attendre("la couleur change", || {
            banc.capture().pixel(20, 700)[1].abs_diff(vert) < 3
        });
        durees.push(depart.elapsed());
    }
    // Capture comprise. La médiane : un autre essai peut occuper la machine.
    durees.sort();
    println!("{durees:?}");
    assert!(durees[5] < Duration::from_millis(100), "{durees:?}");
}

#[test]
fn une_faute_s_affiche_et_ne_change_rien() {
    let banc = Banc::new();
    let fichier = banc.dossier.join("kinesis.lua");
    fs::write(&fichier, ROUGE).unwrap();
    attendre("le fond est rouge", || est_rouge(&banc));
    assert_eq!(banc.etat().erreur, None);

    for (texte, attendu) in [
        (
            "\nkinesis.config({ mouvement = { raideur = 'vite' } })",
            "kinesis.lua:2: mouvement.raideur :",
        ),
        (
            "kinesis.config({ fond = { haut = '#0000ff' } })\nrien.du_tout()",
            "kinesis.lua:2:",
        ),
        ("kinesis.config({", "kinesis.lua:1:"),
        ("while true do end", "tourne sans fin"),
    ] {
        fs::write(&fichier, texte).unwrap();
        attendre("la faute est dite", || {
            banc.etat()
                .erreur
                .is_some_and(|erreur| erreur.contains(attendu))
        });
        assert!(est_rouge(&banc), "l'ancienne configuration reste");
        // Le bandeau est là : son fond sombre, sur le rouge.
        let image = banc.capture();
        let sombres = (0..1280).filter(|x| image.pixel(*x, 22)[0] < 0x30).count();
        assert!(sombres > 300, "{sombres} pixels de bandeau");
    }
    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        fs::write(&fichier, "kinesis.config({ fenetres = { bordur = 3 } })").unwrap();
        attendre("la faute change", || {
            banc.etat()
                .erreur
                .is_some_and(|erreur| erreur.contains("bordur "))
        });
        banc.capture();
        fs::copy(
            banc.dossier.join("capture.png"),
            std::path::Path::new(&ou).join("faute.png"),
        )
        .unwrap();
    }

    fs::write(&fichier, ROUGE).unwrap();
    attendre("le bandeau s'en va", || banc.etat().erreur.is_none());
    assert!(banc.capture().pixel(640, 22)[0] > 200);
}

#[test]
fn ses_modules_sont_suivis_aussi() {
    let banc = Banc::new();
    fs::create_dir(banc.dossier.join("morceaux")).unwrap();
    let module = banc.dossier.join("morceaux/fond.lua");
    // Le module est fautif d'abord : il faut le suivre quand même.
    fs::write(&module, "rien.du_tout()").unwrap();
    fs::write(banc.dossier.join("kinesis.lua"), "require('morceaux.fond')").unwrap();
    attendre("la faute du module est dite", || {
        banc.etat()
            .erreur
            .is_some_and(|erreur| erreur.contains("fond.lua:1:"))
    });
    fs::write(&module, ROUGE).unwrap();
    attendre("le module corrigé s'applique", || est_rouge(&banc));
}
