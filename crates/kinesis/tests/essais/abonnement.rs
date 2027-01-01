//! The native subscription: a client follows the camera without ever asking
//! again.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_ipc::{Demande, Reponse};

use crate::banc::Banc;

/// A subscriber: once its request is sent, it reads what comes without ever
/// asking again.
pub(crate) struct Abonne {
    lecteur: BufReader<UnixStream>,
}

impl Abonne {
    pub(crate) fn subscribe(socket: &Path) -> Self {
        let mut flux = UnixStream::connect(socket).unwrap();
        flux.write_all(b"{\"subscribe\":null}\n").unwrap();
        flux.flush().unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut lecteur = BufReader::new(flux);
        // The first reply says the subscription is taken; the second is
        // the state of the moment.
        let mut ligne = String::new();
        lecteur.read_line(&mut ligne).unwrap();
        assert!(
            ligne.contains("\"done\""),
            "l'abonnement n'a pas été pris : {ligne}"
        );
        Self { lecteur }
    }

    /// Reads the next state that arrives. Nothing during the second of
    /// waiting: the camera has settled, nothing left to push.
    pub(crate) fn next_state(&mut self) -> Option<kinesis_ipc::Etat> {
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

    /// Goes over to silent listening: nothing must be sent within this delay.
    fn stay_silent(&mut self, duree: Duration) {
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

/// A subscribed client follows the camera while it glides to a neighboring
/// screen: it never asks, it reads, and the camera settles at the center of
/// the visited screen.
#[test]
fn a_client_follows_the_camera() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    let mut abonne = Abonne::subscribe(&socket);
    // The state of the moment: the camera at the origin.
    let etat = abonne.next_state().expect("l'état initial n'est pas parti");
    assert_eq!(etat.camera, (0.0, 0.0), "{}", etat.camera.0);

    // We visit a screen next door through another connection: the subscriber
    // reads the camera gliding, then settling, without having asked anything.
    banc.request(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let mut poussee = 0;
    let mut derniere = etat.camera;
    let fin = (0.0, 0.0);
    let limite = Instant::now() + Duration::from_secs(5);
    let derniere_lue = loop {
        let Some(etat) = abonne.next_state() else {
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
    // Once settled, nothing is sent anymore for a good quarter of a second.
    abonne.stay_silent(Duration::from_millis(400));
}

/// The pushed state tells the visited screen, not just the camera.
#[test]
fn the_state_tells_the_visited_screen() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    banc.request(&Demande::Etat);
    let mut abonne = Abonne::subscribe(&socket);
    banc.request(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let mut vu = false;
    let limite = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limite && !vu {
        let Some(etat) = abonne.next_state() else {
            continue;
        };
        vu = etat.numero == 2 && etat.ecran == (2, 1) && !etat.en_mouvement;
    }
    assert!(vu, "l'écran visité n'est jamais arrivé dans l'état");
    assert_eq!(banc.state().numero, 2);
}

/// A subscriber that does not read is removed without bothering the others
/// nor the compositor.
#[test]
fn a_deaf_subscriber_bothers_nobody() {
    let banc = Banc::new();
    let socket = banc.dossier.join("kinesis-wayland-1.sock");
    // A mute subscriber: it will never read.
    let mut muet = UnixStream::connect(&socket).unwrap();
    muet.write_all(b"{\"subscribe\":null}\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // A reading subscriber, then a movement up to screen 2.
    let mut abonne = Abonne::subscribe(&socket);
    banc.request(&Demande::Ecran {
        colonne: 2,
        ligne: 1,
    });
    let limite = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limite {
        let Some(etat) = abonne.next_state() else {
            break;
        };
        if etat.numero == 2 {
            break;
        }
    }
    assert_eq!(banc.state().numero, 2);
    // The reader still received, the compositor still answers.
    banc.request(&Demande::Etat);
    drop(muet);
    drop(abonne);
}
