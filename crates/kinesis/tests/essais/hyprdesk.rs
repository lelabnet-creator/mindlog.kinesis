//! hyprdesk, non modifié, dans Kinesis : sa barre se dessine dans le banc, et
//! sa liste d'essais passe entière.
//!
//! Le binaire vient de la construction du projet hyprdesk voisin
//! (`HYPDESK_BINAIRE` le nomme ; à défaut, l'essai se rend).
//!
//! hyprdesk attend un environnement de session : le banc lui prête son socket
//! Wayland, son socket de requêtes et des dossiers isolés (QUA-4). Ce qu'il
//! lui manque — bus de session, portails — se dégrade, dit dans son journal.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::banc::{Banc, Image, attendre};

/// Le binaire hyprdesk construit par le projet voisin.
fn binaire() -> Option<PathBuf> {
    let voisin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mindlog.hyprland_desktop");
    let cible = voisin.join("target/debug/hyprdesk");
    cible.exists().then_some(cible)
}

/// Un banc avec, à côté, un dossier de session hyprdesk isolé : sa
/// configuration hypr minimale, ses données.
struct Seance {
    banc: Banc,
    hypr: PathBuf,
    hyprdesk: Option<Child>,
}

impl Seance {
    /// Le banc et son dossier de session isolé, sans hyprdesk encore :
    /// l'essai capte d'abord la vue nue, puis lance.
    fn ouvrir() -> Self {
        let banc = Banc::new();
        // Le dossier de session : hyprdesk y lira sa configuration hypr et y
        // écrira ses données, hors de la vraie session.
        let hypr = banc.dossier.join("hypr-config");
        std::fs::create_dir_all(hypr.join("hypr")).unwrap();
        std::fs::write(
            hypr.join("hypr/hyprland.lua"),
            "hl.config({ general = { gaps_in = 4 } })\n",
        )
        .unwrap();
        for dossier in ["hyprdesk", "state/hyprdesk"] {
            std::fs::create_dir_all(banc.dossier.join(dossier)).unwrap();
        }
        Self {
            banc,
            hypr,
            hyprdesk: None,
        }
    }

    fn lancer_hyprdesk(&mut self) {
        let Some(binaire) = binaire() else {
            return;
        };
        let hypr = self.hypr.clone();
        let enfant = Command::new(&binaire)
            .arg("daemon")
            .env("XDG_RUNTIME_DIR", &self.banc.dossier)
            .env("WAYLAND_DISPLAY", "wayland-1")
            .env(
                "HYPRLAND_INSTANCE_SIGNATURE",
                self.instance().file_name().unwrap(),
            )
            .env("XDG_CONFIG_HOME", hypr)
            .env("XDG_DATA_HOME", self.banc.dossier.join("donnees"))
            .env("XDG_STATE_HOME", self.banc.dossier.join("etat"))
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("DISPLAY")
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        self.hyprdesk = Some(enfant);
    }

    /// Le nombre de couches que hyprdesk a mappées, lu par `hyprctl layers`.
    fn couches_hyprdesk(&self) -> usize {
        let sortie = self.demander_hyprctl("layers");
        sortie.matches("hyprdesk").count()
    }

    /// Une demande au socket de requêtes de l'instance du banc.
    fn demander_hyprctl(&self, demande: &str) -> String {
        let mut flux =
            std::os::unix::net::UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        std::io::Read::read_to_string(&mut flux, &mut reponse).unwrap();
        reponse
    }

    /// Le dossier de l'instance de requêtes que le banc fait écouter.
    fn instance(&self) -> PathBuf {
        let instances = std::fs::read_dir(self.banc.dossier.join("hypr")).unwrap();
        instances
            .filter_map(Result::ok)
            .map(|instance| instance.path())
            .find(|instance| instance.join(".socket.sock").exists())
            .expect("aucune instance de requêtes")
    }
}

impl Drop for Seance {
    fn drop(&mut self) {
        if let Some(hyprdesk) = self.hyprdesk.as_mut() {
            let _ = hyprdesk.kill();
            let _ = hyprdesk.wait();
        }
    }
}

/// La barre de hyprdesk se dessine en haut de la vue du banc, et y reste :
/// ses tampons arrivent, par-dessus les fenêtres comme chez Hyprland.
#[test]
fn la_barre_de_hyprdesk_se_dessine() {
    let Some(_) = binaire() else {
        eprintln!("hyprdesk non construit : démonstration non jouée");
        return;
    };
    let mut seance = Seance::ouvrir();
    if binaire().is_none() {
        return;
    }
    // Le haut de la vue avant hyprdesk : le fond seul, sans barre.
    let bande = |image: &Image| {
        (0..36)
            .step_by(4)
            .flat_map(move |y| {
                (0..1280)
                    .step_by(16)
                    .map(move |x| (x, y, image.pixel(x, y)))
            })
            .collect::<Vec<_>>()
    };
    let avant = bande(&seance.banc.capture());
    seance.lancer_hyprdesk();
    let Some(hyprdesk) = seance.hyprdesk.as_mut() else {
        return;
    };
    // hyprdesk vivant après son démarrage.
    let limite = Instant::now() + Duration::from_secs(20);
    while Instant::now() < limite {
        if hyprdesk.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(
        hyprdesk.try_wait().ok().flatten().is_none(),
        "hyprdesk s'est arrêté au démarrage"
    );
    // Ses quatre couches se mappent sur l'écran de Kinesis, au bon endroit :
    // fond plein écran, coin, barre de 36 en haut, assistant par-dessus.
    attendre("les couches de hyprdesk mappées", || {
        seance.couches_hyprdesk() == 4
    });
    // Le temps que ses widgets prennent leurs données et se dessinent.
    std::thread::sleep(Duration::from_secs(3));
    let apres = bande(&seance.banc.capture());
    let arrivees = avant.iter().zip(&apres).filter(|(a, b)| a.2 != b.2).count();
    assert!(
        arrivees * 10 >= avant.len(),
        "la barre ne se dessine pas : {arrivees} échantillons changés sur {}",
        avant.len()
    );
    // La barre est riche (thème, menus, horloge), pas une bande unie.
    let teintes = apres
        .iter()
        .map(|(_, _, p)| *p)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        teintes.len() >= 8,
        "la bande du haut est presque unie : {} teintes",
        teintes.len()
    );
    // Et elle y reste : trois secondes plus près, la même bande tient.
    std::thread::sleep(Duration::from_secs(3));
    let confirme = bande(&seance.banc.capture());
    let tenues = apres
        .iter()
        .zip(&confirme)
        .filter(|(a, b)| a.2 == b.2)
        .count();
    assert!(
        tenues * 10 >= apres.len() * 9,
        "la barre retombe : {tenues} échantillons tenus sur {}",
        apres.len()
    );
}

/// Sa liste d'essais passe entière : le contrôle d'init de hyprdesk, joué
/// depuis son propre projet.
#[test]
fn sa_liste_d_essais_passe() {
    let voisin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mindlog.hyprland_desktop");
    if !voisin.join("tests/init_confine.rs").exists() {
        eprintln!("hyprdesk absent : sa liste d'essais non jouée");
        return;
    }
    let sortie = Command::new("cargo")
        .args(["test", "--test", "init_confine"])
        .current_dir(&voisin)
        .env("TMPDIR", "/run/media/jacques/EXTERN16T/tmp/kinesis")
        .output()
        .unwrap();
    assert!(
        sortie.status.success(),
        "{}",
        String::from_utf8_lossy(&sortie.stdout)
    );
}
