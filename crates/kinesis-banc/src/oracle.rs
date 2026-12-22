//! Hyprland, confined and driven.
//!
//! It runs inside `bwrap`, in the window of another compositor. It has neither
//! the display card, nor the D-Bus buses, nor the network, nor the home
//! directory: it cannot touch the user's session.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::isolement::{SESSION, confine};
use crate::trace::{Adresses, keep_fields};
use crate::{Action, Etape, Fenetre, Scenario, Taille, Trace};

/// With neither event nor change for this long, Hyprland is done.
const CALME: Duration = Duration::from_millis(80);
const PATIENCE: Duration = Duration::from_secs(5);

/// The oracle's screen, whatever window contains it.
const ECRAN: &str =
    r#"hl.monitor({ output = "", mode = "1280x800@60", position = "0x0", scale = 1 })"#;

/// What every scenario assumes: no animation, no announcement.
const SOCLE: &str = r#"
hl.config({
  animations = { enabled = false },
  misc = { disable_hyprland_logo = true, disable_splash_rendering = true, enable_anr_dialog = false },
  ecosystem = { no_update_news = true, no_donation_nag = true },
  xwayland = { enabled = false },
})
"#;

/// A Hyprland launched for comparison, stopped and wiped when dropped.
pub struct Oracle {
    dossier: PathBuf,
    /// The directory of Hyprland's sockets, kept open: its path is too long
    /// for a socket, so we go through `/proc/self/fd`.
    instance: Option<File>,
    hyprland: Child,
    evenements: Arc<Mutex<Vec<String>>>,
    fenetres: BTreeMap<String, Fenetre>,
    adresses: Adresses,
}

impl Oracle {
    /// True if Hyprland and `bwrap` are installed.
    pub fn available() -> bool {
        ["Hyprland", "bwrap"]
            .iter()
            .all(|nom| Path::new("/usr/bin").join(nom).exists())
    }

    /// Starts Hyprland inside the compositor listening on `hote`. Everything
    /// it writes goes into `dossier`, created here and deleted at the end.
    pub fn launch(hote: &Path, dossier: &Path, configuration: &str) -> Result<Self> {
        fs::create_dir(dossier).with_context(|| format!("création de {}", dossier.display()))?;
        fs::set_permissions(dossier, fs::Permissions::from_mode(0o700))?;
        fs::write(
            dossier.join("hyprland.lua"),
            format!("{ECRAN}{SOCLE}{configuration}"),
        )?;
        let journal = File::create(dossier.join("journal"))?;
        let hyprland = confine(hote, dossier)
            .args(["Hyprland", "--config", &format!("{SESSION}/hyprland.lua")])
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
        oracle.wait_for_response()?;
        oracle.listen()?;
        oracle.wait_for_quiet()?;
        // Hyprland first took the size of its own window: we state ours again,
        // and again if the window gives it its own size back in the meantime.
        let limite = Instant::now() + PATIENCE;
        loop {
            oracle.request(&format!("eval {ECRAN}"))?;
            let etat = oracle.wait_for_quiet()?;
            let ecran = &etat["ecrans"][0];
            if (&ecran["width"], &ecran["height"]) == (&json!(1280), &json!(800)) {
                break;
            }
            if Instant::now() > limite {
                bail!("l'écran d'Hyprland n'a pas la taille voulue : {ecran}");
            }
        }
        oracle.drain_events();
        Ok(oracle)
    }

    fn wait_for_response(&mut self) -> Result<()> {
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
                let pret = self.request("j/monitors");
                if pret.is_ok_and(|ecrans| ecrans.contains("WAYLAND-1")) {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bail!("Hyprland ne répond pas")
    }

    /// Connects to one of its sockets, even though its path is too long.
    pub fn connect(&self, socket: &str) -> Result<UnixStream> {
        let instance = self.instance.as_ref().context("Hyprland n'est pas prêt")?;
        let chemin = format!("/proc/self/fd/{}/{socket}", instance.as_raw_fd());
        Ok(UnixStream::connect(chemin)?)
    }

    /// Sends a request, like `hyprctl`.
    pub fn request(&self, requete: &str) -> Result<String> {
        let mut flux = self.connect(".socket.sock")?;
        flux.set_read_timeout(Some(PATIENCE))?;
        flux.write_all(requete.as_bytes())?;
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse)?;
        Ok(reponse)
    }

    /// Sends a request, and reads its reply as JSON.
    pub fn json(&self, requete: &str) -> Result<Value> {
        let reponse = self.request(&format!("j/{requete}"))?;
        serde_json::from_str(&reponse).with_context(|| format!("réponse à {requete} : {reponse}"))
    }

    /// The version of Hyprland, for example `0.57.2`.
    pub fn version(&self) -> Result<String> {
        let version = self.json("version")?;
        Ok(version["version"].as_str().unwrap_or("?").to_owned())
    }

    /// The Wayland socket Hyprland offers to its windows.
    pub fn socket(&self) -> PathBuf {
        self.dossier.join("wayland-1")
    }

    /// False as soon as Hyprland has exited.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.hyprland.try_wait(), Ok(None))
    }

    fn listen(&self) -> Result<()> {
        let flux = BufReader::new(self.connect(".socket2.sock")?);
        let evenements = self.evenements.clone();
        // The thread stops when Hyprland closes the socket.
        std::thread::spawn(move || {
            for ligne in flux.lines().map_while(Result::ok) {
                let mut evenements = evenements.lock().unwrap_or_else(PoisonError::into_inner);
                evenements.push(ligne);
            }
        });
        Ok(())
    }

    /// Everything it has said since last time.
    pub fn drain_events(&self) -> Vec<String> {
        let mut evenements = self
            .evenements
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *evenements)
    }

    fn state(&self) -> Result<Value> {
        let ecrans = self.json("monitors")?;
        let ecrans: Vec<_> = ecrans
            .as_array()
            .into_iter()
            .flatten()
            .map(|ecran| {
                keep_fields(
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

    /// Waits until nothing moves anymore, and returns the state.
    fn wait_for_quiet(&self) -> Result<Value> {
        let limite = Instant::now() + PATIENCE;
        let releve = || {
            let evenements = self
                .evenements
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len();
            Ok::<_, anyhow::Error>((self.state()?, evenements))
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

    /// Plays one action, and records its effect.
    pub fn play(&mut self, ligne: &str, action: &Action) -> Result<Etape> {
        let reponse = match action {
            Action::Ouvrir(nom) | Action::OuvrirFixe(nom) => {
                let taille = match action {
                    Action::OuvrirFixe(_) => Taille::Fixe(400, 300),
                    _ => Taille::Suivie(400, 300),
                };
                let fenetre = Fenetre::open(&self.socket(), nom, taille)?;
                self.fenetres.insert(nom.clone(), fenetre);
                String::new()
            }
            Action::Fermer(nom) => {
                let fenetre = self.fenetres.remove(nom);
                drop(fenetre.with_context(|| format!("aucune fenêtre « {nom} »"))?);
                String::new()
            }
            Action::Faire(commande) => self.request(&format!("dispatch {commande}"))?,
            Action::Regler(lua) => self.request(&format!("eval {lua}"))?,
        };
        let mut etat = self.wait_for_quiet()?;
        let evenements = self.drain_events();
        // The events first: they tell the opening order.
        let evenements = evenements
            .iter()
            .map(|ligne| self.adresses.event(ligne))
            .collect();
        self.adresses.state(&mut etat);
        Ok(Etape {
            action: ligne.to_owned(),
            reponse,
            evenements,
            etat,
        })
    }

    /// Plays a whole scenario.
    pub fn run(&mut self, scenario: &Scenario) -> Result<Trace> {
        let version = self.version()?;
        let etapes = scenario
            .actions
            .iter()
            .map(|(ligne, action)| self.play(ligne, action).with_context(|| ligne.clone()))
            .collect::<Result<_>>()?;
        Ok(Trace { version, etapes })
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        self.fenetres.clear();
        let _ = self.request("dispatch hl.dsp.exit()");
        let limite = Instant::now() + Duration::from_secs(1);
        while Instant::now() < limite && matches!(self.hyprland.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // bwrap takes Hyprland down with it.
        let _ = self.hyprland.kill();
        let _ = self.hyprland.wait();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}
