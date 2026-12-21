//! La machine virtuelle d'essai : Kinesis y est la session, seul maître de
//! l'écran et du clavier.
//!
//! Rien à installer ni à télécharger : elle démarre sur le noyau de l'hôte,
//! et lit ses programmes en lecture seule. Son disque est en mémoire.

mod archive;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use kinesis_ipc::{Demande, Reponse};
use serde_json::{Value, json};

use archive::Archive;

/// Les modules du noyau pour lire les dossiers de l'hôte, dans l'ordre.
const MODULES: [&str; 4] = [
    "fs/netfs/netfs",
    "net/9p/9pnet",
    "net/9p/9pnet_virtio",
    "fs/9p/9p",
];

/// Ce qu'il faut au premier programme avant que `/usr` soit monté.
const BIBLIOTHEQUES: [&str; 3] = ["ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1"];

/// Comment montrer la machine, et ce que sait faire sa carte d'affichage.
#[derive(Clone, Copy, Debug)]
pub struct Materiel {
    /// La machine a une fenêtre dans la session en cours.
    pub fenetre: bool,
    /// L'écran lit les textures là où elles sont ; sinon il faut les copier.
    pub partage: bool,
    /// La machine démarre systemd, et Kinesis y est un simple utilisateur.
    pub logind: bool,
}

/// Une machine en marche, arrêtée et effacée quand on la lâche.
pub struct Machine {
    qemu: Child,
    dossier: PathBuf,
}

impl Machine {
    /// Vrai si l'hôte sait faire tourner la machine.
    pub fn possible() -> bool {
        Path::new("/usr/bin/qemu-system-x86_64").exists()
            && fs::File::options()
                .read(true)
                .write(true)
                .open("/dev/kvm")
                .is_ok()
    }

    /// Démarre la machine et lance Kinesis avec ces arguments.
    pub fn demarrer(racine: &Path, arguments: &[&str], materiel: Materiel) -> Result<Self> {
        let statut = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "kinesis", "-p", "kinesis-amorce"])
            .current_dir(racine)
            .status()?;
        ensure!(statut.success(), "la compilation a échoué");
        let programmes = racine.join("target/debug");

        static RANG: AtomicU32 = AtomicU32::new(0);
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let dossier =
            std::env::temp_dir().join(format!("kinesis-vm-{}-{rang}", std::process::id()));
        fs::create_dir(&dossier).with_context(|| format!("création de {}", dossier.display()))?;
        let echange = dossier.join("echange");
        fs::create_dir(&echange)?;
        fs::copy(racine.join("reglages.toml"), echange.join("reglages.toml"))?;
        fs::write(echange.join("arguments"), arguments.join("\n"))?;
        let noyau = noyau()?;
        amorce(&noyau, &programmes.join("kinesis-amorce"), &dossier)?;

        let mut qemu = Command::new("qemu-system-x86_64");
        qemu.args(["-nodefaults", "-no-user-config", "-no-reboot"])
            .args(["-machine", "q35,accel=kvm", "-cpu", "host"])
            .args(["-smp", "4", "-m", "2G", "-nic", "none"])
            // Une mémoire que l'écran de la machine peut lire directement.
            .args([
                "-object",
                "memory-backend-memfd,id=memoire,size=2G,share=on",
            ])
            .args(["-machine", "memory-backend=memoire"])
            .arg("-kernel")
            .arg(noyau.join("vmlinuz"))
            .arg("-initrd")
            .arg(dossier.join("amorce.cpio"))
            .arg("-append")
            .arg(format!(
                "console=ttyS0 quiet panic=-1 rdinit=/init{}",
                if materiel.logind {
                    " KINESIS_LOGIND=1"
                } else {
                    ""
                }
            ))
            .arg("-device")
            .arg(format!(
                "virtio-gpu-pci,xres=1280,yres=800,blob={}",
                materiel.partage
            ))
            .args(["-device", "virtio-keyboard-pci"])
            .args(["-device", "virtio-tablet-pci"])
            .args(["-device", "virtio-serial-pci"])
            .args(["-device", "virtserialport,chardev=pilotage"])
            .args([
                "-display",
                if materiel.fenetre {
                    "gtk,show-cursor=off"
                } else {
                    "none"
                },
            ]);
        for (nom, chemin, option) in [
            ("usr", Path::new("/usr"), ",readonly=on"),
            ("polices", Path::new("/etc/fonts"), ",readonly=on"),
            ("kinesis", &programmes, ",readonly=on"),
            ("echange", &echange, ""),
        ] {
            let chemin = chemin.display();
            qemu.arg("-virtfs").arg(format!(
                "local,path={chemin},mount_tag={nom},security_model=none,multidevs=remap{option}"
            ));
        }
        let socket = |nom| dossier.join(nom).display().to_string();
        qemu.arg("-chardev")
            .arg(format!(
                "socket,id=pilotage,path={},server=on,wait=off",
                socket("pilotage")
            ))
            .arg("-qmp")
            .arg(format!("unix:{},server=on,wait=off", socket("qmp")))
            .arg("-serial")
            .arg(format!("file:{}", socket("journal")));
        let qemu = qemu
            .stdin(Stdio::null())
            .spawn()
            .context("lancement de QEMU")?;
        let mut machine = Self { qemu, dossier };
        machine.attendre()?;
        Ok(machine)
    }

    fn attendre(&mut self) -> Result<()> {
        const PATIENCE: Duration = Duration::from_secs(20);
        let limite = Instant::now() + PATIENCE;
        while !self.socket().exists() && self.en_marche() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(5));
        }
        // Une seule question, posée une fois : le port de la machine les met en
        // file, et une réponse arrivée après l'abandon décalerait les suivantes.
        kinesis_ipc::patienter(&self.socket(), &Demande::Etat, PATIENCE)
            .with_context(|| format!("Kinesis ne répond pas :\n{}", self.journal()))?;
        Ok(())
    }

    pub fn en_marche(&mut self) -> bool {
        matches!(self.qemu.try_wait(), Ok(None))
    }

    /// Où parler à Kinesis, comme s'il tournait ici.
    pub fn socket(&self) -> PathBuf {
        self.dossier.join("pilotage")
    }

    pub fn demander(&self, demande: &Demande) -> std::io::Result<Reponse> {
        kinesis_ipc::demander(&self.socket(), demande)
    }

    /// Le dossier partagé, vu dans la machine comme `/echange`.
    pub fn echange(&self) -> PathBuf {
        self.dossier.join("echange")
    }

    /// Ce que la machine a écrit sur sa console.
    pub fn journal(&self) -> String {
        let journal = fs::read(self.dossier.join("journal")).unwrap_or_default();
        String::from_utf8_lossy(&journal).into_owned()
    }

    /// Photographie l'écran de la machine, tel que sa carte l'affiche.
    pub fn photographier(&self, fichier: &Path) -> Result<()> {
        self.commander(
            "screendump",
            &json!({ "filename": fichier, "format": "png" }),
        )
    }

    /// Enfonce ou relâche une touche du clavier de la machine (nom QEMU).
    pub fn touche(&self, nom: &str, enfoncee: bool) -> Result<()> {
        let touche = json!({ "down": enfoncee, "key": { "type": "qcode", "data": nom } });
        self.evenements(&[json!({ "type": "key", "data": touche })])
    }

    /// Mène la souris de la machine à ce point de son écran, de 0 à 1.
    pub fn souris(&self, x: f64, y: f64) -> Result<()> {
        let axe = |axe: &str, valeur: f64| {
            let valeur = (valeur * 32767.0).round() as i64;
            json!({ "type": "abs", "data": { "axis": axe, "value": valeur } })
        };
        self.evenements(&[axe("x", x), axe("y", y)])
    }

    /// Enfonce ou relâche le bouton gauche.
    pub fn bouton(&self, enfonce: bool) -> Result<()> {
        let bouton = json!({ "down": enfonce, "button": "left" });
        self.evenements(&[json!({ "type": "btn", "data": bouton })])
    }

    fn evenements(&self, evenements: &[Value]) -> Result<()> {
        self.commander("input-send-event", &json!({ "events": evenements }))
    }

    /// Envoie une commande à QEMU (protocole QMP).
    fn commander(&self, commande: &str, arguments: &Value) -> Result<()> {
        let mut flux = UnixStream::connect(self.dossier.join("qmp"))?;
        flux.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut lignes = BufReader::new(flux.try_clone()?).lines();
        lignes.next().context("QEMU ne dit rien")??;
        for demande in [
            json!({ "execute": "qmp_capabilities" }),
            json!({ "execute": commande, "arguments": arguments }),
        ] {
            writeln!(flux, "{demande}")?;
            loop {
                let ligne = lignes.next().context("QEMU s'est tu")??;
                let reponse: Value = serde_json::from_str(&ligne)?;
                if let Some(erreur) = reponse.get("error") {
                    bail!("{commande} : {erreur}");
                }
                // Le reste, ce sont des événements.
                if reponse.get("return").is_some() {
                    break;
                }
            }
        }
        Ok(())
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.qemu.kill();
        let _ = self.qemu.wait();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Le dossier des modules du noyau en marche, qui contient aussi son image.
fn noyau() -> Result<PathBuf> {
    let version = fs::read_to_string("/proc/sys/kernel/osrelease")?;
    let dossier = Path::new("/usr/lib/modules").join(version.trim());
    ensure!(
        dossier.join("vmlinuz").exists(),
        "noyau absent de {} : redémarrer après une mise à jour du système",
        dossier.display()
    );
    Ok(dossier)
}

/// Écrit l'archive de démarrage : le premier programme et de quoi lire `/usr`.
fn amorce(noyau: &Path, programme: &Path, dossier: &Path) -> Result<()> {
    let mut archive = Archive::default();
    for dossier in ["usr", "usr/lib", "modules", "etc", "dev"] {
        archive.dossier(dossier);
    }
    archive.lien("lib64", "usr/lib");
    archive.lien("lib", "usr/lib");
    archive.fichier("init", &fs::read(programme)?);
    for nom in BIBLIOTHEQUES {
        archive.fichier(
            &format!("usr/lib/{nom}"),
            &fs::read(format!("/usr/lib/{nom}"))?,
        );
    }
    for (rang, module) in MODULES.iter().enumerate() {
        let chemin = noyau.join(format!("kernel/{module}.ko.zst"));
        let contenu = fs::read(&chemin).with_context(|| chemin.display().to_string())?;
        archive.fichier(&format!("modules/{rang}.ko.zst"), &contenu);
    }
    fs::write(dossier.join("amorce.cpio"), archive.finir())?;
    Ok(())
}

/// `cargo xtask vm` : ouvre la machine dans une fenêtre jusqu'à son arrêt.
pub fn ouvrir(racine: &Path, programmes: &[String]) -> Result<()> {
    if !Machine::possible() {
        bail!("il faut QEMU et l'accès à /dev/kvm");
    }
    let mut arguments = vec!["--session"];
    let defaut = ["kitty --config NONE".to_owned()];
    let programmes = if programmes.is_empty() {
        &defaut
    } else {
        programmes
    };
    for programme in programmes {
        arguments.extend(["--lancer", programme]);
    }
    ctrlc::set_handler(|| {}).context("interception de Ctrl-C")?;
    let materiel = Materiel {
        fenetre: true,
        partage: true,
        logind: true,
    };
    let depart = Instant::now();
    let mut machine = Machine::demarrer(racine, &arguments, materiel)?;
    eprintln!("machine ouverte en {} ms", depart.elapsed().as_millis());
    let repere = crate::bac::repere(racine);
    fs::write(&repere, machine.socket().as_os_str().as_encoded_bytes())?;
    while machine.en_marche() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(repere);
    Ok(())
}
