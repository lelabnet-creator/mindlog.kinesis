//! Kinesis vu de l'extérieur : ses clients, ses captures, son pilotage.

use std::fs;
use std::time::Duration;

use crate::banc::{Banc, Image, VUE, attendre};
use kinesis_ipc::{Demande, Reponse};

#[test]
fn la_vue_ressemble_a_la_reference() {
    let banc = Banc::new();
    let _fenetre = banc.fenetre("essai", (400, 300));
    let image = banc.capture();
    image.comparer("ecran", &banc.dossier.join("capture.png"));
}

#[test]
fn une_fenetre_s_ouvre_centree_et_active() {
    let banc = Banc::new();
    let _fenetre = banc.fenetre("essai", (400, 300));
    let etat = banc.etat();
    let fenetre = &etat.fenetres[0];
    assert_eq!(fenetre.position, ((VUE.0 - 400) / 2, (VUE.1 - 300) / 2));
    assert!(fenetre.active);
}

#[test]
fn un_chiffre_mene_a_son_ecran() {
    let banc = Banc::new();
    let _fenetre = banc.fenetre("essai", (400, 300));
    // Alt + 2 : l'écran n'existe pas encore, il se crée à droite.
    banc.alt(&[3]);
    assert!(banc.etat().en_mouvement);
    attendre("la vue est arrivée", || !banc.etat().en_mouvement);
    let etat = banc.etat();
    assert_eq!(etat.ecran, (1, 0));
    assert_eq!(etat.camera, (f64::from(VUE.0) + 120.0, 0.0));
    // La fenêtre est restée à sa place : on ne la voit plus d'ici.
    let milieu = |image: Image| image.pixel(VUE.0 as u32 / 2, VUE.1 as u32 / 2);
    assert_ne!(milieu(banc.capture()), [0x20, 0x60, 0xa0]);
    banc.demander(&Demande::Ecran {
        colonne: 0,
        ligne: 0,
    });
    attendre("la vue est revenue", || !banc.etat().en_mouvement);
    assert_eq!(milieu(banc.capture()), [0x20, 0x60, 0xa0]);
}

#[test]
fn rien_n_est_rendu_au_repos() {
    let banc = Banc::new();
    let _fenetre = banc.fenetre("essai", (400, 300));
    std::thread::sleep(Duration::from_millis(300));
    let avant = banc.etat().images;
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(banc.etat().images, avant);
}

#[test]
fn un_reglage_s_applique_sans_relancer() {
    let banc = Banc::new();
    let fichier = banc.dossier.join("kinesis.lua");
    let reglages = fs::read_to_string(&fichier).unwrap();
    let rouge = reglages.replace("haut = \"#101214\"", "haut = \"#ff0000\"");
    assert_ne!(rouge, reglages);
    fs::write(&fichier, &rouge).unwrap();
    attendre("le fond est rouge", || {
        banc.capture().pixel(20, 60)[0] > 200
    });
    // Une faute est refusée, et les derniers bons réglages restent.
    fs::write(
        &fichier,
        rouge.replace("raideur = 13.0", "raideur = 'vite'"),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(banc.capture().pixel(20, 60)[0] > 200);
}

#[test]
fn un_client_ferme_libere_sa_place() {
    let banc = Banc::new();
    let premiere = banc.fenetre("premiere", (300, 200));
    let _seconde = banc.fenetre("seconde", (300, 200));
    drop(premiere);
    attendre("la fenêtre a disparu", || banc.etat().fenetres.len() == 1);
    assert_eq!(banc.etat().fenetres[0].application, "seconde");
}

#[test]
fn une_demande_illisible_est_refusee() {
    use std::io::{Read, Write};
    let banc = Banc::new();
    let mut flux =
        std::os::unix::net::UnixStream::connect(banc.dossier.join("kinesis-wayland-1.sock"))
            .unwrap();
    flux.write_all(b"n'importe quoi\n").unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    assert!(
        matches!(serde_json::from_str(&reponse), Ok(Reponse::Erreur(_))),
        "{reponse}"
    );
    banc.etat();
}

/// Fait glisser la vue à la souris, Alt tenu, et rend l'écran d'arrivée.
fn glisser(banc: &Banc, distance: f64, pause: Duration) -> (i32, i32) {
    const ALT: u32 = 56;
    let souris = |x: f64, bouton| {
        assert_eq!(
            banc.demander(&Demande::Souris { x, y: 40.0, bouton }),
            Reponse::Fait
        );
    };
    let alt = |enfoncee| {
        banc.demander(&Demande::Touche {
            code: ALT,
            enfoncee,
        })
    };
    alt(true);
    souris(1200.0, None);
    souris(1200.0, Some(true));
    for pas in 1..=10 {
        std::thread::sleep(Duration::from_millis(8));
        souris(1200.0 - distance * f64::from(pas) / 10.0, None);
    }
    // La vue suit la souris au pixel près.
    assert!((banc.etat().camera.0 - distance).abs() < 0.5);
    std::thread::sleep(pause);
    souris(1200.0 - distance, Some(false));
    alt(false);
    attendre("la vue est posée", || !banc.etat().en_mouvement);
    banc.etat().ecran
}

#[test]
fn la_vue_glissee_s_aimante_sur_l_ecran_le_plus_proche() {
    // Les écrans sont espacés de 1400 pixels.
    let arretee = Duration::from_millis(150);
    assert_eq!(glisser(&Banc::new(), 600.0, arretee), (0, 0));
    assert_eq!(glisser(&Banc::new(), 800.0, arretee), (1, 0));
}

#[test]
fn l_elan_porte_la_vue_plus_loin() {
    // Même distance, trop courte à l'arrêt, mais lâchée en mouvement.
    assert_eq!(glisser(&Banc::new(), 600.0, Duration::ZERO), (1, 0));
}

#[test]
fn un_geste_arrete_la_vue_sans_saut() {
    const ALT: u32 = 56;
    let banc = Banc::new();
    let alt = |enfoncee| {
        banc.demander(&Demande::Touche {
            code: ALT,
            enfoncee,
        })
    };
    let souris = |x, bouton| banc.demander(&Demande::Souris { x, y: 40.0, bouton });
    souris(600.0, None);
    banc.demander(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    attendre("la vue est en chemin", || banc.etat().camera.0 > 300.0);
    alt(true);
    let avant = banc.etat().camera.0;
    souris(600.0, Some(true));
    let saisie = banc.etat().camera.0;
    // Au plus le chemin de deux images entre les deux relevés.
    assert!(
        saisie >= avant && saisie - avant < 200.0,
        "{avant} puis {saisie}"
    );
    assert!(saisie < 1400.0, "trop tard pour l'arrêter");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(banc.etat().camera.0, saisie, "tenue, elle ne bouge plus");
    souris(550.0, None);
    assert!((banc.etat().camera.0 - saisie - 50.0).abs() < 1e-6);
    std::thread::sleep(Duration::from_millis(100));
    souris(550.0, Some(false));
    alt(false);
    // Le départ se fait de là, sans revenir en arrière.
    let mut releves = vec![saisie + 50.0];
    while banc.etat().en_mouvement {
        releves.push(banc.etat().camera.0);
    }
    let sens = (banc.etat().camera.0 - releves[0]).signum();
    assert!(
        releves.windows(2).all(|r| (r[1] - r[0]) * sens >= 0.0),
        "{releves:?}"
    );
}

#[test]
fn un_clic_active_la_fenetre() {
    let banc = Banc::new();
    let _dessous = banc.fenetre("dessous", (600, 400));
    let _dessus = banc.fenetre("dessus", (200, 100));
    assert_eq!(banc.active().as_deref(), Some("dessus"));
    // Un point que seule la grande fenêtre couvre.
    for bouton in [None, Some(true), Some(false)] {
        banc.demander(&Demande::Souris {
            x: 360.0,
            y: 220.0,
            bouton,
        });
    }
    assert_eq!(banc.active().as_deref(), Some("dessous"));
}

#[test]
fn kinesis_s_ouvre_dans_kinesis() {
    let banc = Banc::new();
    banc.demander(&Demande::Lancer(vec![env!("CARGO_BIN_EXE_kinesis").into()]));
    attendre("la fenêtre imbriquée est affichée", || {
        let fenetres = banc.etat().fenetres;
        fenetres
            .iter()
            .any(|f| f.application == "kinesis" && f.taille.0 > 1)
    });
    let imbrique = banc.dossier.join("kinesis-wayland-2.sock");
    let demander = |demande| kinesis_ipc::demander(&imbrique, &demande).unwrap();
    // Ce que montre la fenêtre est ce que l'imbriqué dessine.
    fs::write(
        banc.dossier.join("kinesis.lua"),
        fs::read_to_string(banc.dossier.join("kinesis.lua"))
            .unwrap()
            .replace("haut = \"#101214\"", "haut = \"#00ff00\""),
    )
    .unwrap();
    attendre("l'image imbriquée arrive à l'écran", || {
        banc.capture().pixel(640, 200)[1] > 150
    });
    assert_eq!(demander(Demande::Quitter), Reponse::Fait);
    attendre("la fenêtre imbriquée est partie", || {
        banc.etat().fenetres.is_empty()
    });
}
