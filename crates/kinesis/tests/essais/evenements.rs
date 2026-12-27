//! The events of Hyprland's socket: the same scenario, played by it and by
//! Kinesis, gives the same sequence, in v1 and in v2.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kinesis_banc::{Action, Adresses, Fenetre, Oracle, Scenario, Taille};

use crate::banc::{Banc, wait_for};

/// With no event nor change during this time, everything is settled.
const CALME: Duration = Duration::from_millis(80);
const PATIENCE: Duration = Duration::from_secs(5);

const CONFIG: &str = r#"
hl.define_submap("essai", function()
  hl.bind("Escape", hl.dsp.submap("reset"))
end)
"#;

/// What remains to be read from an events socket.
struct Sujet {
    evenements: Arc<Mutex<Vec<String>>>,
}

impl Sujet {
    /// Listens to this socket.
    fn listen(socket: &Path) -> Self {
        Self::from_stream(UnixStream::connect(socket).unwrap())
    }

    /// Listens to this stream already connected, if its path is too long to
    /// be connected to.
    fn from_stream(flux: UnixStream) -> Self {
        let evenements = Arc::new(Mutex::new(Vec::new()));
        let garde = evenements.clone();
        let lecteur = BufReader::new(flux);
        // The thread stops when the socket closes.
        std::thread::spawn(move || {
            for ligne in lecteur.lines().map_while(Result::ok) {
                let mut evenements = garde.lock().unwrap_or_else(PoisonError::into_inner);
                evenements.push(ligne);
            }
        });
        Self { evenements }
    }

    /// Whether this event was said since the last time.
    fn heard(&self, nom: &str) -> bool {
        let evenements = self
            .evenements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        evenements
            .iter()
            .any(|ligne| ligne.split(">>").next() == Some(nom))
    }

    /// Everything that was said since the last time.
    fn drain(&self) -> Vec<String> {
        let mut evenements = self
            .evenements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *evenements)
    }
}

/// Kinesis's request socket, as `hyprctl` uses it.
struct Instance(PathBuf);

impl Instance {
    /// Kinesis's one, in the bench's folder.
    fn from_kinesis(dossier: &Path) -> Self {
        let mut instances = fs::read_dir(dossier.join("hypr")).unwrap().flatten();
        let instance = instances
            .find(|instance| {
                instance
                    .file_name()
                    .to_string_lossy()
                    .starts_with("kinesis")
            })
            .unwrap();
        Self(instance.path())
    }

    fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    fn events_socket(&self) -> PathBuf {
        self.0.join(".socket2.sock")
    }
}

/// Waits until nothing moves anymore, and returns what was said since.
fn wait_until_quiet(lui: &Sujet, nous: &Sujet, banc: &Banc) -> (Vec<String>, Vec<String>) {
    let releve = || {
        (
            lui.evenements.lock().unwrap().len(),
            nous.evenements.lock().unwrap().len(),
            serde_json::to_value(banc.state()).unwrap(),
        )
    };
    let mut avant = releve();
    let limite = Instant::now() + PATIENCE;
    loop {
        std::thread::sleep(CALME);
        let maintenant = releve();
        if maintenant == avant {
            return (lui.drain(), nous.drain());
        }
        assert!(Instant::now() < limite, "le scénario ne se tait pas");
        avant = maintenant;
    }
}

/// The sequences, told with the same window names, must be equal. The
/// monitors do not carry the same name in the two compositors: told the
/// same way, like the addresses.
fn compare(quand: &str, siennes: Vec<String>, notres: Vec<String>) {
    let mut pour_lui = Adresses::default();
    let mut pour_nous = Adresses::default();
    let siennes: Vec<_> = siennes
        .iter()
        .map(|ligne| pour_lui.event(&normalize(ligne, "WAYLAND-1")))
        .collect();
    let notres: Vec<_> = notres
        .iter()
        .map(|ligne| pour_nous.event(&normalize(ligne, "KINESIS-0")))
        .collect();
    assert_eq!(siennes, notres, "{quand} : les suites diffèrent");
}

/// The name of a monitor becomes the same word on both sides: the events
/// tell it, and the two compositors do not call theirs the same. Kinesis
/// nested in the bench answers to the output the bench lent it; Hyprland
/// named its own WAYLAND-1.
fn normalize(ligne: &str, moniteur: &str) -> String {
    ligne
        .split(',')
        .map(|valeur| {
            if valeur == moniteur || valeur.starts_with("KINESIS-") {
                "MONITEUR"
            } else {
                valeur
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn same_sequences_as_the_oracle() {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : événements non comparés");
        return;
    }
    // One pair of compositors per scenario: the addresses of a closed
    // window may serve again at Hyprland's, and would color the next one.
    for nom in [
        "evenements",
        "tuiles",
        "espaces",
        "groupes",
        "groupes_flottants",
    ] {
        duel(nom);
    }
}

/// Plays this scenario in both compositors at once, and compares what they
/// said after each gesture.
fn duel(nom: &str) {
    let texte = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../essais/scenarios/{nom}.txt")),
    )
    .unwrap();
    let scenario = Scenario::parse(&texte).unwrap();
    let hote = Banc::new();
    let mut oracle = Oracle::launch(
        &hote.dossier.join("wayland-1"),
        &hote.dossier.join("oracle"),
        CONFIG,
    )
    .unwrap();
    let ecoute_lui = Sujet::from_stream(oracle.connect(".socket2.sock").unwrap());
    // The startup does not count: both have one.
    oracle.drain_events();

    let banc = Banc::with_config("1280x800", CONFIG);
    let nous = Instance::from_kinesis(&banc.dossier);
    let ecoute_nous = Sujet::listen(&nous.events_socket());
    wait_until_quiet(&ecoute_lui, &ecoute_nous, &banc);
    oracle.drain_events();
    ecoute_nous.drain();

    let mut siennes = Vec::new();
    let mut notres_fenetres = Vec::new();
    for (ligne, action) in &scenario.actions {
        match action {
            Action::Ouvrir(nom) | Action::OuvrirFixe(nom) => {
                let sienne =
                    Fenetre::open(&oracle.socket(), nom, Taille::Suivie(400, 300)).unwrap();
                let notre = Fenetre::open(
                    &banc.dossier.join("wayland-1"),
                    nom,
                    Taille::Suivie(400, 300),
                )
                .unwrap();
                siennes.push((nom.clone(), sienne));
                notres_fenetres.push((nom.clone(), notre));
                wait_for("la fenêtre est là", || {
                    oracle
                        .request("clients")
                        .unwrap()
                        .matches("Window ")
                        .count()
                        == siennes.len()
                });
                wait_for("la fenêtre est là", || {
                    nous.request("clients").matches("Window ").count() == siennes.len()
                });
            }
            Action::Fermer(nom) => {
                let rang = siennes.iter().position(|(autre, _)| autre == nom).unwrap();
                drop(siennes.remove(rang).1);
                let rang = notres_fenetres
                    .iter()
                    .position(|(autre, _)| autre == nom)
                    .unwrap();
                drop(notres_fenetres.remove(rang).1);
                wait_for("la fenêtre est partie", || {
                    oracle
                        .request("clients")
                        .unwrap()
                        .matches("Window ")
                        .count()
                        == siennes.len()
                });
                wait_for("la fenêtre est partie", || {
                    nous.request("clients").matches("Window ").count() == siennes.len()
                });
            }
            Action::Faire(commande) => {
                assert_eq!(
                    oracle.request(&format!("dispatch {commande}")).unwrap(),
                    "ok",
                    "{commande}"
                );
                assert_eq!(
                    nous.request(&format!("dispatch {commande}")),
                    "ok",
                    "{commande}"
                );
            }
            Action::Regler(lua) => {
                oracle.request(&format!("eval {lua}")).unwrap();
                nous.request(&format!("eval {lua}"));
            }
        }
        // The reload answers before it is done, on both sides, and Kinesis
        // reads its file in a thread: silence proves nothing until it is told.
        if ligne.contains("reload_config") {
            wait_for("la configuration relue", || {
                ecoute_lui.heard("configreloaded") && ecoute_nous.heard("configreloaded")
            });
        }
        let (siennes_dites, notres_dites) = wait_until_quiet(&ecoute_lui, &ecoute_nous, &banc);
        compare(ligne, siennes_dites, notres_dites);
    }
    assert!(oracle.is_alive());
}
