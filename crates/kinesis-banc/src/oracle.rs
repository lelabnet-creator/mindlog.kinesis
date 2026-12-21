//! Hyprland, enfermé et piloté.
//!
//! Il tourne dans `bwrap`, dans la fenêtre d'un autre compositeur. Il n'a ni la
//! carte d'affichage, ni les bus D-Bus, ni le réseau, ni le dossier personnel :
//! il ne peut pas toucher à la session de l'utilisateur.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::trace::{Adresses, garder};
use crate::{Action, Etape, Fenetre, Scenario, Taille, Trace};

/// Où Hyprland voit son dossier de session et le compositeur hôte.
const SESSION: &str = "/run/oracle";
const HOTE: &str = "/run/hote";

/// Sans événement ni changement pendant ce temps, Hyprland a fini.
const CALME: Duration = Duration::from_millis(80);
const PATIENCE: Duration = Duration::from_secs(5);

/// L'écran de l'oracle, quelle que soit la fenêtre qui le contient.
const ECRAN: &str =
    r#"hl.monitor({ output = "", mode = "1280x800@60", position = "0x0", scale = 1 })"#;

/// Ce que tout scénario suppose : pas d'animation, pas d'annonce.
const SOCLE: &str = r#"
hl.config({
  animations = { enabled = false },
  misc = { disable_hyprland_logo = true, disable_splash_rendering = true, enable_anr_dialog = false },
  ecosystem = { no_update_news = true, no_donation_nag = true },
  xwayland = { enabled = false },
})
"#;

/// Un Hyprland lancé pour comparer, arrêté et effacé quand on le lâche.
pub struct Oracle {
    dossier: PathBuf,
    /// Le dossier des sockets d'Hyprland, gardé ouvert : son chemin est trop
    /// long pour un socket, on y passe par `/proc/self/fd`.
    instance: Option<File>,
    hyprland: Child,
    evenements: Arc<Mutex<Vec<String>>>,
    fenetres: BTreeMap<String, Fenetre>,
    adresses: Adresses,
}

impl Oracle {
    /// Vrai si Hyprland et `bwrap` sont installés.
    pub fn disponible() -> bool {
        ["Hyprland", "bwrap"]
            .iter()
            .all(|nom| Path::new("/usr/bin").join(nom).exists())
    }

    /// Lance Hyprland dans le compositeur qui écoute sur `hote`. Tout ce qu'il
    /// écrit va dans `dossier`, créé ici et effacé à la fin.
    pub fn lancer(hote: &Path, dossier: &Path, configuration: &str) -> Result<Self> {
        fs::create_dir(dossier).with_context(|| format!("création de {}", dossier.display()))?;
        fs::set_permissions(dossier, fs::Permissions::from_mode(0o700))?;
        fs::write(
            dossier.join("hyprland.lua"),
            format!("{ECRAN}{SOCLE}{configuration}"),
        )?;
        let journal = File::create(dossier.join("journal"))?;
        let hyprland = enfermer(hote, dossier)
            .stdin(Stdio::null())
            .stdout(journal.try_clone()?)
            .stderr(journal)
            .spawn()
            .context("lancement de bwrap")?;
        let mut oracle = Self {
            dossier: dossier.to_owned(),
            instance: None,
            hyprland,
            evenements: Arc::default(),
            fenetres: BTreeMap::new(),
            adresses: Adresses::default(),
        };
        oracle.attendre_reponse()?;
        oracle.ecouter()?;
        oracle.attendre_calme()?;
        // Hyprland a d'abord pris la taille de sa fenêtre : on redit la nôtre.
        oracle.demander(&format!("eval {ECRAN}"))?;
        let etat = oracle.attendre_calme()?;
        let ecran = &etat["ecrans"][0];
        if (&ecran["width"], &ecran["height"]) != (&json!(1280), &json!(800)) {
            bail!("l'écran d'Hyprland n'a pas la taille voulue : {ecran}");
        }
        oracle.recolter();
        Ok(oracle)
    }

    fn attendre_reponse(&mut self) -> Result<()> {
        let limite = Instant::now() + PATIENCE;
        while Instant::now() < limite {
            if let Some(statut) = self.hyprland.try_wait()? {
                let journal = fs::read_to_string(self.dossier.join("journal"))?;
                let debut = journal.len().saturating_sub(800);
                let fin = journal.get(debut..).unwrap_or(&journal);
                bail!("Hyprland s'est arrêté ({statut}) :\n{fin}");
            }
            if let Ok(mut instances) = fs::read_dir(self.dossier.join("hypr"))
                && let Some(Ok(instance)) = instances.next()
            {
                self.instance = Some(File::open(instance.path())?);
                let pret = self.demander("j/monitors");
                if pret.is_ok_and(|ecrans| ecrans.contains("WAYLAND-1")) {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bail!("Hyprland ne répond pas")
    }

    fn relier(&self, socket: &str) -> Result<UnixStream> {
        let instance = self.instance.as_ref().context("Hyprland n'est pas prêt")?;
        let chemin = format!("/proc/self/fd/{}/{socket}", instance.as_raw_fd());
        Ok(UnixStream::connect(chemin)?)
    }

    /// Envoie une requête, comme `hyprctl`.
    pub fn demander(&self, requete: &str) -> Result<String> {
        let mut flux = self.relier(".socket.sock")?;
        flux.set_read_timeout(Some(PATIENCE))?;
        flux.write_all(requete.as_bytes())?;
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse)?;
        Ok(reponse)
    }

    fn json(&self, requete: &str) -> Result<Value> {
        let reponse = self.demander(&format!("j/{requete}"))?;
        serde_json::from_str(&reponse).with_context(|| format!("réponse à {requete} : {reponse}"))
    }

    /// La version d'Hyprland, par exemple `0.57.2`.
    pub fn version(&self) -> Result<String> {
        let version = self.json("version")?;
        Ok(version["version"].as_str().unwrap_or("?").to_owned())
    }

    /// Le socket Wayland qu'Hyprland offre à ses fenêtres.
    pub fn socket(&self) -> PathBuf {
        self.dossier.join("wayland-1")
    }

    /// Faux dès qu'Hyprland s'est arrêté.
    pub fn vivant(&mut self) -> bool {
        matches!(self.hyprland.try_wait(), Ok(None))
    }

    fn ecouter(&self) -> Result<()> {
        let flux = BufReader::new(self.relier(".socket2.sock")?);
        let evenements = self.evenements.clone();
        // Le fil s'arrête quand Hyprland ferme le socket.
        std::thread::spawn(move || {
            for ligne in flux.lines().map_while(Result::ok) {
                let mut evenements = evenements.lock().unwrap_or_else(PoisonError::into_inner);
                evenements.push(ligne);
            }
        });
        Ok(())
    }

    fn recolter(&self) -> Vec<String> {
        let mut evenements = self
            .evenements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *evenements)
    }

    fn etat(&self) -> Result<Value> {
        let ecrans = self.json("monitors")?;
        let ecrans: Vec<_> = ecrans
            .as_array()
            .into_iter()
            .flatten()
            .map(|ecran| {
                garder(
                    ecran,
                    &[
                        "id",
                        "name",
                        "x",
                        "y",
                        "width",
                        "height",
                        "scale",
                        "focused",
                        "reserved",
                        "activeWorkspace",
                        "specialWorkspace",
                    ],
                )
            })
            .collect();
        Ok(json!({
            "ecrans": ecrans,
            "espaces": self.json("workspaces")?,
            "fenetres": self.json("clients")?,
            "active": self.json("activewindow")?.get("address"),
        }))
    }

    /// Attend que plus rien ne bouge, et rend l'état.
    fn attendre_calme(&self) -> Result<Value> {
        let limite = Instant::now() + PATIENCE;
        let releve = || {
            let evenements = self
                .evenements
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len();
            Ok::<_, anyhow::Error>((self.etat()?, evenements))
        };
        let mut avant = releve()?;
        while Instant::now() < limite {
            std::thread::sleep(CALME);
            let apres = releve()?;
            if apres == avant {
                return Ok(apres.0);
            }
            avant = apres;
        }
        bail!("Hyprland ne se calme pas")
    }

    /// Joue une action, et note son effet.
    pub fn jouer(&mut self, ligne: &str, action: &Action) -> Result<Etape> {
        let reponse = match action {
            Action::Ouvrir(nom) => {
                let fenetre = Fenetre::ouvrir(&self.socket(), nom, Taille::Suivie(400, 300))?;
                self.fenetres.insert(nom.clone(), fenetre);
                String::new()
            }
            Action::Fermer(nom) => {
                let fenetre = self.fenetres.remove(nom);
                drop(fenetre.with_context(|| format!("aucune fenêtre « {nom} »"))?);
                String::new()
            }
            Action::Faire(commande) => self.demander(&format!("dispatch {commande}"))?,
            Action::Regler(lua) => self.demander(&format!("eval {lua}"))?,
        };
        let mut etat = self.attendre_calme()?;
        let evenements = self.recolter();
        // Les événements d'abord : ils disent l'ordre d'ouverture.
        let evenements = evenements
            .iter()
            .map(|ligne| self.adresses.evenement(ligne))
            .collect();
        self.adresses.etat(&mut etat);
        Ok(Etape {
            action: ligne.to_owned(),
            reponse,
            evenements,
            etat,
        })
    }

    /// Joue tout un scénario.
    pub fn derouler(&mut self, scenario: &Scenario) -> Result<Trace> {
        let version = self.version()?;
        let etapes = scenario
            .actions
            .iter()
            .map(|(ligne, action)| self.jouer(ligne, action).with_context(|| ligne.clone()))
            .collect::<Result<_>>()?;
        Ok(Trace { version, etapes })
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        self.fenetres.clear();
        let _ = self.demander("dispatch hl.dsp.exit()");
        let limite = Instant::now() + Duration::from_secs(1);
        while Instant::now() < limite && matches!(self.hyprland.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // bwrap emporte Hyprland avec lui.
        let _ = self.hyprland.kill();
        let _ = self.hyprland.wait();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

fn enfermer(hote: &Path, dossier: &Path) -> Command {
    let mut commande = Command::new("bwrap");
    commande
        .args(["--die-with-parent", "--new-session", "--clearenv"])
        .args(["--unshare-pid", "--unshare-net", "--unshare-ipc"])
        .args(["--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc"])
        .args(["--symlink", "usr/bin", "/bin"])
        .args(["--symlink", "usr/lib", "/lib"])
        .args(["--symlink", "usr/lib", "/lib64"])
        .args(["--proc", "/proc", "--dev", "/dev"])
        .args(["--ro-bind", "/sys", "/sys"])
        .args(["--tmpfs", "/tmp", "--dir", "/tmp/maison"]);
    // De quoi dessiner, jamais de quoi prendre l'écran (`/dev/dri/card*`).
    let rendu = (128..136).map(|n| format!("/dev/dri/renderD{n}"));
    let nvidia = ["nvidia0", "nvidiactl", "nvidia-modeset", "nvidia-uvm"];
    for noeud in rendu.chain(nvidia.map(|nom| format!("/dev/{nom}"))) {
        commande.args(["--dev-bind-try", &noeud, &noeud]);
    }
    commande.arg("--bind").arg(dossier).arg(SESSION);
    commande.arg("--bind").arg(hote).arg(HOTE);
    for (nom, valeur) in [
        ("HOME", "/tmp/maison"),
        ("PATH", "/usr/bin"),
        ("XDG_RUNTIME_DIR", SESSION),
        ("WAYLAND_DISPLAY", HOTE),
        ("HYPRLAND_NO_CRASHREPORTER", "1"),
        ("HYPRLAND_NO_SD_NOTIFY", "1"),
        ("HYPRLAND_NO_SD_TARGET", "1"),
        ("HYPRLAND_NO_SD_VARS", "1"),
    ] {
        commande.args(["--setenv", nom, valeur]);
    }
    commande.args(["Hyprland", "--config", &format!("{SESSION}/hyprland.lua")]);
    commande
}
