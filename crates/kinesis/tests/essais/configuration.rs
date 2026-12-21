//! La configuration Lua, relue pendant que Kinesis tourne.

use std::fs;
use std::time::{Duration, Instant};

use crate::banc::{Banc, attendre};

const ROUGE: &str = "kinesis.config({ fond = { haut = '#ff0000', bas = '#ff0000' } })\n";

fn est_rouge(banc: &Banc) -> bool {
    // Entre le bord et la première tuile.
    banc.capture().pixel(8, 700)[0] > 200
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

/// Comme Hyprland : au démarrage, une faute n'emporte pas le reste. Ensuite, la
/// dernière version juste l'emporte sur une fautive.
#[test]
fn une_faute_au_demarrage_laisse_le_reste() {
    let faute = "hl.config({ general = { gaps_in = 'x', zz = 1 } })\n";
    let banc = Banc::avec("1280x800", &format!("{faute}{ROUGE}"));
    let dit = |attendu: &str| {
        let erreur = banc.etat().erreur;
        erreur.is_some_and(|erreur| erreur.contains(attendu))
    };
    assert!(est_rouge(&banc));
    assert!(dit("kinesis.lua:1: hl.config : ") && dit("(et 1 de plus"));

    let fichier = banc.dossier.join("kinesis.lua");
    let bleu = ROUGE.replace("#ff0000", "#0000ff");
    // Toujours fautive : elle remplace pourtant celle du démarrage.
    fs::write(&fichier, format!("hl.env({{}})\n{bleu}")).unwrap();
    attendre("le fond est bleu", || !est_rouge(&banc));
    assert!(dit("kinesis.lua:1: hl.env : "));

    fs::write(&fichier, ROUGE).unwrap();
    attendre("le fond est rouge", || est_rouge(&banc));
    assert_eq!(banc.etat().erreur, None);

    fs::write(&fichier, format!("{bleu}{faute}")).unwrap();
    attendre("la faute est dite", || dit("kinesis.lua:2: hl.config : "));
    assert!(est_rouge(&banc), "la dernière version juste reste");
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

/// Le critère de LUA-3 : pendant qu'une configuration tourne sans fin, Kinesis
/// continue de répondre et de dessiner.
#[test]
fn une_boucle_sans_fin_ne_fige_pas_l_affichage() {
    let banc = Banc::new();
    let _fenetre = banc.tuile("a");
    let fichier = banc.dossier.join("kinesis.lua");
    fs::write(&fichier, "while true do end").unwrap();
    let depart = Instant::now();
    let mut attentes = Vec::new();
    while banc.etat().erreur.is_none() {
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
    // La plus récente l'emporte, même si l'autre tourne encore.
    fs::write(&fichier, "while true do end").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    fs::write(&fichier, ROUGE).unwrap();
    let depart = Instant::now();
    attendre("la suivante s'applique", || est_rouge(&banc));
    assert!(depart.elapsed() < Duration::from_secs(1));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(banc.etat().erreur, None);
    assert!(est_rouge(&banc));
}

/// Relue sur un autre fil, elle voit quand même le bureau.
#[test]
fn elle_voit_les_fenetres_en_se_relisant() {
    let banc = Banc::new();
    let _fenetre = banc.tuile("a");
    let texte = format!(
        "if #hl.get_windows() == 1 and hl.get_active_window().class == 'a' then {ROUGE} end"
    );
    fs::write(banc.dossier.join("kinesis.lua"), texte).unwrap();
    attendre("elle a vu la fenêtre", || est_rouge(&banc));
}

#[test]
fn un_raccourci_sans_fin_est_coupe_et_dit_ou() {
    let banc = Banc::avec(
        "1280x800",
        "hl.bind('F1', function()\n while true do end\nend)\nhl.bind('F2', hl.dsp.window.float())",
    );
    let _fenetre = banc.tuile("a");
    let avant = banc.place("a");
    banc.touches(&[59]);
    attendre("la boucle est dite", || {
        let erreur = banc.etat().erreur;
        erreur.is_some_and(|erreur| erreur.contains(":2: la configuration tourne sans fin"))
    });
    banc.touches(&[60]);
    attendre("les autres raccourcis vivent", || banc.place("a") != avant);
}
