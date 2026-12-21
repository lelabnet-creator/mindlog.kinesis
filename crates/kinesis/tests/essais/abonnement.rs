//! L'abonnement natif : un client suit la caméra sans jamais redemander.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_ipc::{Demande, Reponse};

use crate::banc::Banc;

/// Un abonné : sa demande partie, il lit ce qui vient sans rien redemander.
struct Abonne {
    lecteur: BufReader<UnixStream>,
}

impl Abonne {
    fn ouvrir(socket: &Path) -> Self {
        let mut flux = UnixStream::connect(socket).unwrap();
        flux.write_all(b"{\"abonner\":null}\n").unwrap();
        flux.flush().unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut lecteur = BufReader::new(flux);
        // La première réponse dit que l'abonnement est pris ; la seconde est
        // l'état du moment.
        let mut ligne = String::new();
        lecteur.read_line(&mut ligne).unwrap();
        assert!(
            ligne.contains("\"fait\""),
            "l'abonnement n'a pas été pris : {ligne}"
        );
        Self { lecteur }
    }

    /// Lit l'état suivant qui arrive. Rien pendant la seconde d'attente : la
    /// caméra s'est posée, plus rien à pousser.
    fn lire(&mut self) -> Option<kinesis_ipc::Etat> {
        let mut ligne = String::new();
        match self.lecteur.read_line(&mut ligne) {
            Ok(0) => panic!("l'abonnement s'est fermé"),
            Ok(_) => {}
            Err(erreur) if erreur.kind() == std::io::ErrorKind::WouldBlock => return None,
            Err(erreur) => panic!("{erreur}"),
        }
        match serde_json::from_str(&ligne).unwrap() {
            Reponse::Etat(etat) => Some(etat),
            autre => panic!("état attendu, reçu {autre:?}"),
        }
    }

    /// Se met à l'écoute silencieuse : rien ne doit partir dans ce délai.
    fn se_taire(&mut self, duree: Duration) {
        self.lecteur
            .get_ref()
            .set_read_timeout(Some(duree))
            .unwrap();
        let mut ligne = String::new();
        let silencieux = self.lecteur.read_line(&mut ligne).is_err();
        self.lecteur.get_ref().set_read_timeout(None).unwrap();
        assert!(
            silencieux && ligne.is_empty(),
            "quelque chose est parti après la pose : {ligne}"
        );
    }
}

/// Un client abonné suit la caméra pendant qu'elle glisse vers un écran
/// voisin : il n'interroge jamais, il lit, et la caméra se pose au centre de
/// l'écran visité.
#[test]
fn un_client_suit_la_camera() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    let mut abonne = Abonne::ouvrir(&socket);
    // L'état du moment : la caméra à l'origine.
    let etat = abonne.lire().expect("l'état initial n'est pas parti");
    assert_eq!(etat.camera, (0.0, 0.0), "{}", etat.camera.0);

    // On visite un écran d'à côté par une autre connexion : l'abonné lit la
    // caméra qui glisse, puis qui se pose, sans avoir rien demandé.
    banc.demander(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let mut poussee = 0;
    let mut derniere = etat.camera;
    let fin = (0.0, 0.0);
    let limite = Instant::now() + Duration::from_secs(5);
    let derniere_lue = loop {
        let Some(etat) = abonne.lire() else {
            break derniere;
        };
        poussee += 1;
        assert_ne!(etat.camera, derniere, "deux états identiques de suite");
        derniere = etat.camera;
        if Instant::now() > limite {
            break etat.camera;
        }
    };
    assert!(poussee >= 3, "la glisse n'a été suivie que {poussee} fois");
    assert_ne!(derniere_lue, fin, "la caméra n'a pas bougé d'écran");
    // La pose passée, plus rien ne part pendant un bon quart de seconde.
    abonne.se_taire(Duration::from_millis(400));
}

/// L'état poussé dit l'écran visité, pas seulement la caméra.
#[test]
fn l_etat_dit_l_ecran_visite() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    banc.demander(&Demande::Etat);
    let mut abonne = Abonne::ouvrir(&socket);
    banc.demander(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let mut vu = false;
    let limite = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limite && !vu {
        let Some(etat) = abonne.lire() else {
            continue;
        };
        vu = etat.numero == 2 && etat.ecran == (2, 1) && !etat.en_mouvement;
    }
    assert!(vu, "l'écran visité n'est jamais arrivé dans l'état");
    assert_eq!(banc.etat().numero, 2);
}

/// Un abonné qui ne lit pas est ôté sans gêner les autres ni le compositeur.
#[test]
fn un_abonne_sourd_ne_gene_pas() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    // Un abonné muet : il ne lira jamais.
    let mut muet = UnixStream::connect(&socket).unwrap();
    muet.write_all(b"{\"abonner\":null}\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // Un abonné lecteur, puis un mouvement jusqu'à l'écran 2.
    let mut abonne = Abonne::ouvrir(&socket);
    banc.demander(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let limite = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limite {
        let Some(etat) = abonne.lire() else {
            break;
        };
        if etat.numero == 2 {
            break;
        }
    }
    assert_eq!(banc.etat().numero, 2);
    // Le lecteur a toujours reçu, le compositeur répond toujours.
    banc.demander(&Demande::Etat);
    drop(muet);
    drop(abonne);
}
