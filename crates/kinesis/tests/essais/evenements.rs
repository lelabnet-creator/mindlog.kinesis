//! Les événements du socket d'Hyprland : le même scénario, joué par lui et par
//! Kinesis, donne la même suite, en v1 et en v2.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kinesis_banc::{Action, Adresses, Fenetre, Oracle, Scenario, Taille};

use crate::banc::{Banc, attendre};

/// Sans événement ni changement pendant ce temps, tout est posé.
const CALME: Duration = Duration::from_millis(80);
const PATIENCE: Duration = Duration::from_secs(5);

const CONFIG: &str = r#"
hl.define_submap("essai", function()
  hl.bind("Escape", hl.dsp.submap("reset"))
end)
"#;

/// Ce qui reste à lire d'un socket d'événements.
struct Sujet {
    evenements: Arc<Mutex<Vec<String>>>,
}

impl Sujet {
    /// Écoute ce socket.
    fn ecouter(socket: &Path) -> Self {
        Self::du_flux(UnixStream::connect(socket).unwrap())
    }

    /// Écoute ce flux déjà relié, si son chemin est trop long pour l'être.
    fn du_flux(flux: UnixStream) -> Self {
        let evenements = Arc::new(Mutex::new(Vec::new()));
        let garde = evenements.clone();
        let lecteur = BufReader::new(flux);
        // Le fil s'arrête quand le socket se ferme.
        std::thread::spawn(move || {
            for ligne in lecteur.lines().map_while(Result::ok) {
                let mut evenements = garde.lock().unwrap_or_else(PoisonError::into_inner);
                evenements.push(ligne);
            }
        });
        Self { evenements }
    }

    /// Tout ce qui a été dit depuis la dernière fois.
    fn recolter(&self) -> Vec<String> {
        let mut evenements = self
            .evenements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *evenements)
    }
}

/// Le socket de requêtes de Kinesis, comme `hyprctl` l'emploie.
struct Instance(PathBuf);

impl Instance {
    /// Celui de Kinesis, dans le dossier du banc.
    fn de_kinesis(dossier: &Path) -> Self {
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

    fn demander(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    fn socket_d_evenements(&self) -> PathBuf {
        self.0.join(".socket2.sock")
    }
}

/// Attend que plus rien ne bouge, et rend ce qui a été dit depuis.
fn se_taire(lui: &Sujet, nous: &Sujet, banc: &Banc) -> (Vec<String>, Vec<String>) {
    let releve = || {
        (
            lui.evenements.lock().unwrap().len(),
            nous.evenements.lock().unwrap().len(),
            serde_json::to_value(banc.etat()).unwrap(),
        )
    };
    let mut avant = releve();
    let limite = Instant::now() + PATIENCE;
    loop {
        std::thread::sleep(CALME);
        let maintenant = releve();
        if maintenant == avant {
            return (lui.recolter(), nous.recolter());
        }
        assert!(Instant::now() < limite, "le scénario ne se tait pas");
        avant = maintenant;
    }
}

/// Les suites, dites avec les mêmes noms de fenêtres, doivent être égales.
fn comparer(quand: &str, siennes: Vec<String>, notres: Vec<String>) {
    let mut pour_lui = Adresses::default();
    let mut pour_nous = Adresses::default();
    let siennes: Vec<_> = siennes
        .iter()
        .map(|ligne| pour_lui.evenement(ligne))
        .collect();
    let notres: Vec<_> = notres
        .iter()
        .map(|ligne| pour_nous.evenement(ligne))
        .collect();
    assert_eq!(siennes, notres, "{quand} : les suites diffèrent");
}

#[test]
fn memes_suites_que_l_oracle() {
    if !Oracle::disponible() {
        eprintln!("Hyprland ou bwrap absent : événements non comparés");
        return;
    }
    let hote = Banc::new();
    let mut oracle = Oracle::lancer(
        &hote.dossier.join("wayland-1"),
        &hote.dossier.join("oracle"),
        CONFIG,
    )
    .unwrap();
    let ecoute_lui = Sujet::du_flux(oracle.relier(".socket2.sock").unwrap());
    // Le démarrage ne compte pas : les deux en ont un.
    oracle.recolter();

    let banc = Banc::avec("1280x800", CONFIG);
    let nous = Instance::de_kinesis(&banc.dossier);
    let ecoute_nous = Sujet::ecouter(&nous.socket_d_evenements());
    se_taire(&ecoute_lui, &ecoute_nous, &banc);
    oracle.recolter();
    ecoute_nous.recolter();

    // Le scénario dédié, puis les tuiles du lot 1 : tout ce que les deux
    // savent faire. Les espaces spéciaux attendent FEN-3 : « espaces » n'y
    // entre pas.
    for nom in ["evenements", "tuiles"] {
        let texte = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../essais/scenarios/{nom}.txt")),
        )
        .unwrap();
        let scenario = Scenario::lire(&texte).unwrap();
        let mut siennes = Vec::new();
        let mut notres_fenetres = Vec::new();
        for (ligne, action) in &scenario.actions {
            match action {
                Action::Ouvrir(nom) | Action::OuvrirFixe(nom) => {
                    let sienne =
                        Fenetre::ouvrir(&oracle.socket(), nom, Taille::Suivie(400, 300)).unwrap();
                    let notre = Fenetre::ouvrir(
                        &banc.dossier.join("wayland-1"),
                        nom,
                        Taille::Suivie(400, 300),
                    )
                    .unwrap();
                    siennes.push((nom.clone(), sienne));
                    notres_fenetres.push((nom.clone(), notre));
                    attendre("la fenêtre est là", || {
                        oracle
                            .demander("clients")
                            .unwrap()
                            .matches("Window ")
                            .count()
                            == siennes.len()
                    });
                    attendre("la fenêtre est là", || {
                        nous.demander("clients").matches("Window ").count() == siennes.len()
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
                    attendre("la fenêtre est partie", || {
                        oracle
                            .demander("clients")
                            .unwrap()
                            .matches("Window ")
                            .count()
                            == siennes.len()
                    });
                    attendre("la fenêtre est partie", || {
                        nous.demander("clients").matches("Window ").count() == siennes.len()
                    });
                }
                Action::Faire(commande) => {
                    assert_eq!(
                        oracle.demander(&format!("dispatch {commande}")).unwrap(),
                        "ok",
                        "{commande}"
                    );
                    assert_eq!(
                        nous.demander(&format!("dispatch {commande}")),
                        "ok",
                        "{commande}"
                    );
                }
                Action::Regler(lua) => {
                    oracle.demander(&format!("eval {lua}")).unwrap();
                    nous.demander(&format!("eval {lua}"));
                }
            }
            let (siennes_dites, notres_dites) = se_taire(&ecoute_lui, &ecoute_nous, &banc);
            comparer(ligne, siennes_dites, notres_dites);
        }
    }
    assert!(oracle.vivant());
}
