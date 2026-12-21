//! Kinesis vu de l'extérieur : ses clients, ses captures, son pilotage.

mod banc;

use std::fs;
use std::time::Duration;

use banc::{Banc, VUE, attendre};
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
fn les_fleches_menent_a_l_ecran_voisin() {
    let banc = Banc::new();
    let _fenetre = banc.fenetre("essai", (400, 300));
    // Alt + droite.
    banc.demander(&Demande::Touches(vec![56, 106]));
    assert!(banc.etat().en_mouvement);
    attendre("la vue est arrivée", || !banc.etat().en_mouvement);
    let etat = banc.etat();
    assert_eq!(etat.ecran, (1, 0));
    assert_eq!(etat.camera, (f64::from(VUE.0) + 120.0, 0.0));
    // La fenêtre est restée à sa place : on ne la voit plus d'ici.
    let milieu = |image: banc::Image| image.pixel(VUE.0 as u32 / 2, VUE.1 as u32 / 2);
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
    let fichier = banc.dossier.join("reglages.toml");
    let reglages = fs::read_to_string(&fichier).unwrap();
    let rouge = reglages.replace("haut = \"#101214\"", "haut = \"#ff0000\"");
    assert_ne!(rouge, reglages);
    fs::write(&fichier, &rouge).unwrap();
    attendre("le fond est rouge", || {
        banc.capture().pixel(20, 60)[0] > 200
    });
    // Une faute est refusée, et les derniers bons réglages restent.
    fs::write(&fichier, rouge.replace("raideur = 13.0", "raideur = vite")).unwrap();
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
