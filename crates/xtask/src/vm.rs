//! The test virtual machine: Kinesis is the session there, sole master of
//! the screen and the keyboard.
//!
//! Nothing to install or download: it boots on the host's kernel, and reads
//! its programs read-only. Its disk lives in memory.

mod archive;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use kinesis_ipc::{Demande, Reponse};
use serde_json::{Value, json};

use archive::Archive;

/// The kernel modules used to read the host's directories, in order.
const MODULES: [&str; 4] = [
    "fs/netfs/netfs",
    "net/9p/9pnet",
    "net/9p/9pnet_virtio",
    "fs/9p/9p",
];

/// What the first program needs before `/usr` is mounted.
const BIBLIOTHEQUES: [&str; 3] = ["ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1"];

/// How the machine is shown, and what its graphics card can do.
#[derive(Clone, Copy, Debug)]
pub struct Materiel {
    /// The machine has a window in the current session.
    pub fenetre: bool,
    /// The screen reads the textures where they are; otherwise they must be
    /// copied.
    pub partage: bool,
    /// The machine boots systemd, and Kinesis is a plain user there.
    pub logind: bool,
    /// How many screens can be plugged in the card; the first one is.
    pub ecrans: u32,
    /// The card is the one the kernel makes up (vkms), which has a color
    /// table, as the real ones do and QEMU's does not. Nothing can take a
    /// picture of its screen: the guest reads its fingerprint.
    pub table: bool,
}

/// The name of the graphics card, for QEMU.
const CARTE: &str = "carte";

/// A running machine, stopped and deleted when it is dropped.
pub struct Machine {
    qemu: Child,
    dossier: PathBuf,
    /// The instant QEMU was spawned: the start of every boot measure.
    depart: Instant,
}

impl Machine {
    /// True when the host can run the machine.
    pub fn available() -> bool {
        Path::new("/usr/bin/qemu-system-x86_64").exists()
            && fs::File::options()
                .read(true)
                .write(true)
                .open("/dev/kvm")
                .is_ok()
    }

    /// Starts the machine and runs Kinesis with these arguments.
    pub fn start(racine: &Path, arguments: &[&str], materiel: Materiel) -> Result<Self> {
        Self::start_with_memory(racine, arguments, materiel, "2G")
    }

    /// The same, with the guest memory sized for the campaign: twenty-one
    /// kitty instances under llvmpipe eat more than the 2G of the tests.
    pub fn start_with_memory(
        racine: &Path,
        arguments: &[&str],
        materiel: Materiel,
        memoire: &str,
    ) -> Result<Self> {
        let mut machine = Self::launch_with_memory(racine, arguments, materiel, memoire)?;
        machine.wait_until_ready()?;
        Ok(machine)
    }

    /// The same, on a system the caller shapes: `preparer` fills the exchange
    /// directory before the boot, and the script `preparer` it leaves there
    /// runs as root before systemd, over a `/usr` it may write in.
    pub fn start_prepared(
        racine: &Path,
        arguments: &[&str],
        materiel: Materiel,
        memoire: &str,
        preparer: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<Self> {
        let mut machine = Self::launch_prepared(racine, arguments, materiel, memoire, preparer)?;
        machine.wait_until_ready()?;
        Ok(machine)
    }

    /// Launches the machine and its session, without waiting for Kinesis to
    /// answer: the caller times the boot itself, or drives a session that
    /// is not Kinesis's (the measures name Hyprland there). The spawn
    /// instant, the start of every boot measure, is [`Machine::spawn_instant`].
    pub fn launch(racine: &Path, arguments: &[&str], materiel: Materiel) -> Result<Self> {
        Self::launch_with_memory(racine, arguments, materiel, "2G")
    }

    /// The same, with the guest memory sized for the campaign.
    pub fn launch_with_memory(
        racine: &Path,
        arguments: &[&str],
        materiel: Materiel,
        memoire: &str,
    ) -> Result<Self> {
        Self::launch_prepared(racine, arguments, materiel, memoire, |_| Ok(()))
    }

    fn launch_prepared(
        racine: &Path,
        arguments: &[&str],
        materiel: Materiel,
        memoire: &str,
        preparer: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<Self> {
        let statut = Command::new(env!("CARGO"))
            .args([
                "build",
                "--quiet",
                "-p",
                "kinesis",
                "-p",
                "kinesis-amorce",
                "-p",
                "hyprctl",
                "-p",
                "kinesis-banc",
            ])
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
        // The guest reads the host's /usr through a read-only mount: the
        // cache the host built for it is exactly the one it needs. Without
        // it, systemd's ldconfig.service would rebuild the cache over 9p on
        // every boot — the /etc of the machine is a fresh tmpfs each time —
        // which took 19 s measured, more than the patience of this very
        // function when two machines boot together.
        let _ = fs::copy("/etc/ld.so.cache", echange.join("ld.so.cache"));
        fs::copy(racine.join("kinesis.lua"), echange.join("kinesis.lua"))?;
        fs::copy(
            racine.join("session/kinesis-hyprdesk"),
            echange.join("kinesis-hyprdesk"),
        )?;
        fs::write(echange.join("arguments"), arguments.join("\n"))?;
        preparer(&echange)?;
        let noyau = kernel_dir()?;
        write_initrd(&noyau, &programmes.join("kinesis-amorce"), &dossier)?;

        let mut qemu = Command::new("qemu-system-x86_64");
        qemu.args(["-nodefaults", "-no-user-config", "-no-reboot"])
            .args(["-machine", "q35,accel=kvm", "-cpu", "host"])
            .args(["-smp", "4", "-m", memoire, "-nic", "none"])
            // Memory the machine's screen can read directly.
            .args([
                "-object",
                &format!("memory-backend-memfd,id=memoire,size={memoire},share=on"),
            ])
            .args(["-machine", "memory-backend=memoire"])
            .arg("-kernel")
            .arg(noyau.join("vmlinuz"))
            .arg("-initrd")
            .arg(dossier.join("amorce.cpio"))
            .arg("-append")
            .arg(format!(
                "console=ttyS0 quiet panic=-1 rdinit=/init{}{}",
                if materiel.logind {
                    " KINESIS_LOGIND=1"
                } else {
                    ""
                },
                if materiel.table {
                    " KINESIS_CARTE=vkms"
                } else {
                    ""
                }
            ));
        if !materiel.table {
            qemu.arg("-device").arg(format!(
                "virtio-gpu-pci,id={CARTE},max_outputs={},xres=1280,yres=800,blob={}",
                materiel.ecrans, materiel.partage
            ));
        }
        // Root ports of PCIe, where the devices plugged in at hot land
        // (`plug_device`): one each, for a keyboard and a pointer. The
        // kernel of the machine holds the hotplug driver built in.
        qemu.args(["-device", "pcie-root-port,id=port-clavier,chassis=1,slot=8"])
            .args(["-device", "pcie-root-port,id=port-souris,chassis=2,slot=9"])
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
        // The cable of each screen: whoever looks at it through this socket
        // says its size.
        if materiel.ecrans > 1 {
            for rang in 0..materiel.ecrans {
                let cable = dossier.join(format!("cable-{rang}"));
                qemu.arg("-vnc").arg(format!(
                    "unix:{},id=cable{rang},display={CARTE},head={rang}",
                    cable.display()
                ));
            }
        }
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
        let depart = Instant::now();
        let qemu = qemu
            .stdin(Stdio::null())
            .spawn()
            .context("lancement de QEMU")?;
        Ok(Self {
            qemu,
            dossier,
            depart,
        })
    }

    /// The instant QEMU was spawned: the start of every boot measure.
    pub fn spawn_instant(&self) -> Instant {
        self.depart
    }

    /// Waits for the machine's control socket, then checks Kinesis answers.
    fn wait_until_ready(&mut self) -> Result<()> {
        // Not a measure of the start: on a busy host, the login screen of
        // the full machine has taken more than 45 s to come.
        const PATIENCE: Duration = Duration::from_secs(120);
        let limite = Instant::now() + PATIENCE;
        while !self.socket().exists() && self.is_running() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(5));
        }
        // A single question, asked once: the machine's port queues them, and
        // an answer arriving after we gave up would shift the following ones.
        kinesis_ipc::request_with_timeout(&self.socket(), &Demande::Etat, PATIENCE)
            .with_context(|| format!("Kinesis ne répond pas :\n{}", self.console_log()))?;
        Ok(())
    }

    /// True while QEMU is still running.
    pub fn is_running(&mut self) -> bool {
        matches!(self.qemu.try_wait(), Ok(None))
    }

    /// Where to talk to Kinesis, as if it ran here.
    pub fn socket(&self) -> PathBuf {
        self.dossier.join("pilotage")
    }

    /// Sends a request to Kinesis in the machine. The patience is long, and
    /// it has to be: the machine's relay answers a request for a down
    /// session only after seconds of retries, and a loaded one answers in
    /// seconds still — a request given up on would be answered all the
    /// same, and its answer would land on the next request, shifting the
    /// whole exchange by one response from there on.
    pub fn request(&self, demande: &Demande) -> std::io::Result<Reponse> {
        kinesis_ipc::request_with_timeout(&self.socket(), demande, Duration::from_secs(45))
    }

    /// The shared directory, seen as `/echange` inside the machine.
    pub fn exchange(&self) -> PathBuf {
        self.dossier.join("echange")
    }

    /// What the machine wrote on its console.
    pub fn console_log(&self) -> String {
        let journal = fs::read(self.dossier.join("journal")).unwrap_or_default();
        String::from_utf8_lossy(&journal).into_owned()
    }

    /// Takes a picture of the machine's screen, as its card displays it.
    pub fn screenshot(&self, fichier: &Path) -> Result<()> {
        self.screenshot_format(fichier, "png")
    }

    /// Takes a picture of the machine's screen in raw PPM pixels: written
    /// faster than a PNG, for the tight polls of the measures.
    pub fn screenshot_ppm(&self, fichier: &Path) -> Result<()> {
        self.screenshot_format(fichier, "ppm")
    }

    /// Takes a picture of the machine's screen, in the format QEMU writes.
    fn screenshot_format(&self, fichier: &Path, format: &str) -> Result<()> {
        self.qmp_command(
            "screendump",
            &json!({ "filename": fichier, "format": format }),
        )
    }

    /// How QEMU sees the machine: `running`, `suspended`, …
    pub fn qmp_status(&self) -> Result<String> {
        self.qmp_command_value("query-status", &json!({}))
            .and_then(|reponse| {
                reponse
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .context("statut absent de la réponse")
            })
    }

    /// Wakes the machine up from a suspend-to-RAM it entered itself.
    pub fn wakeup(&self) -> Result<()> {
        self.qmp_command("system_wakeup", &json!({}))
    }

    /// Presses or releases a key of the machine's keyboard (QEMU name).
    /// Without a device of its own, the events land on the input device the
    /// machine plugged in last.
    pub fn press_key(&self, nom: &str, enfoncee: bool) -> Result<()> {
        let touche = json!({ "down": enfoncee, "key": { "type": "qcode", "data": nom } });
        self.send_events(&[json!({ "type": "key", "data": touche })])
    }

    /// Plugs a device in the machine while it runs: a keyboard, a tablet.
    /// The guest sees a new input, as a device plugged at hot does. The
    /// port is one of the root ports started for it.
    pub fn plug_device(&self, driver: &str, id: &str, port: &str) -> Result<()> {
        self.qmp_command(
            "device_add",
            &json!({ "driver": driver, "id": id, "bus": port }),
        )
    }

    /// Unplugs a device the machine runs with: the guest sees it go.
    pub fn unplug_device(&self, id: &str) -> Result<()> {
        self.qmp_command("device_del", &json!({ "id": id }))
    }

    /// Takes a picture of one screen of the card.
    pub fn screenshot_of(&self, rang: u32, fichier: &Path) -> Result<()> {
        self.qmp_command(
            "screendump",
            &json!({ "filename": fichier, "format": "png", "device": CARTE, "head": rang }),
        )
    }

    /// Plugs a screen of this size in the card, or changes it; none, its
    /// cable is pulled. It is the word of a remote screen to QEMU (RFB,
    /// `SetDesktopSize`), which the card passes on to the machine.
    pub fn plug_screen(&self, rang: u32, taille: Option<(u16, u16)>) -> Result<()> {
        let mut flux = UnixStream::connect(self.dossier.join(format!("cable-{rang}")))?;
        flux.set_read_timeout(Some(Duration::from_secs(5)))?;
        let lire = |combien: usize, flux: &mut UnixStream| -> Result<Vec<u8>> {
            let mut octets = vec![0; combien];
            flux.read_exact(&mut octets)?;
            Ok(octets)
        };
        lire(12, &mut flux)?;
        flux.write_all(b"RFB 003.008\n")?;
        let sortes = lire(1, &mut flux)?[0];
        lire(sortes.into(), &mut flux)?;
        // No password, on a socket of ours.
        flux.write_all(&[1])?;
        ensure!(lire(4, &mut flux)? == [0; 4], "écran distant refusé");
        flux.write_all(&[1])?;
        let accueil = lire(24, &mut flux)?;
        let nom = u32::from_be_bytes(accueil[20..24].try_into()?);
        lire(nom.try_into()?, &mut flux)?;
        let (largeur, hauteur) = taille.unwrap_or_default();
        let cotes = [largeur.to_be_bytes(), hauteur.to_be_bytes()].concat();
        let mut message = vec![251, 0];
        message.extend(&cotes);
        message.extend([1, 0]);
        message.extend([0; 8]);
        message.extend(&cotes);
        message.extend([0; 4]);
        flux.write_all(&message)?;
        // Gone too soon, the word would be lost with its author.
        std::thread::sleep(Duration::from_millis(300));
        Ok(())
    }

    /// Moves the machine's mouse to this point of its screen, from 0 to 1.
    pub fn move_mouse(&self, x: f64, y: f64) -> Result<()> {
        let axe = |axe: &str, valeur: f64| {
            let valeur = (valeur * 32767.0).round() as i64;
            json!({ "type": "abs", "data": { "axis": axe, "value": valeur } })
        };
        self.send_events(&[axe("x", x), axe("y", y)])
    }

    /// Presses or releases the left button.
    pub fn press_button(&self, enfonce: bool) -> Result<()> {
        let bouton = json!({ "down": enfonce, "button": "left" });
        self.send_events(&[json!({ "type": "btn", "data": bouton })])
    }

    /// Sends a batch of QEMU input events.
    fn send_events(&self, evenements: &[Value]) -> Result<()> {
        self.qmp_command("input-send-event", &json!({ "events": evenements }))
    }

    /// Sends a command to QEMU (QMP protocol), answering nothing.
    pub fn qmp_command(&self, commande: &str, arguments: &Value) -> Result<()> {
        self.qmp_command_value(commande, arguments).map(|_| ())
    }

    /// Sends a command to QEMU (QMP protocol), answering its `return` value.
    fn qmp_command_value(&self, commande: &str, arguments: &Value) -> Result<Value> {
        let mut flux = UnixStream::connect(self.dossier.join("qmp"))?;
        flux.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut lignes = BufReader::new(flux.try_clone()?).lines();
        lignes.next().context("QEMU ne dit rien")??;
        let mut reponse = Value::Null;
        for demande in [
            json!({ "execute": "qmp_capabilities" }),
            json!({ "execute": commande, "arguments": arguments }),
        ] {
            writeln!(flux, "{demande}")?;
            loop {
                let ligne = lignes.next().context("QEMU s'est tu")??;
                let rendu: Value = serde_json::from_str(&ligne)?;
                if let Some(erreur) = rendu.get("error") {
                    bail!("{commande} : {erreur}");
                }
                // The rest is made of events.
                if let Some(retour) = rendu.get("return") {
                    reponse = retour.clone();
                    break;
                }
            }
        }
        Ok(reponse)
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.qemu.kill();
        let _ = self.qemu.wait();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// The directory of the running kernel's modules, which also holds its image.
fn kernel_dir() -> Result<PathBuf> {
    let version = fs::read_to_string("/proc/sys/kernel/osrelease")?;
    let dossier = Path::new("/usr/lib/modules").join(version.trim());
    ensure!(
        dossier.join("vmlinuz").exists(),
        "noyau absent de {} : redémarrer après une mise à jour du système",
        dossier.display()
    );
    Ok(dossier)
}

/// Writes the boot archive: the first program and what it takes to read
/// `/usr`.
fn write_initrd(noyau: &Path, programme: &Path, dossier: &Path) -> Result<()> {
    let mut archive = Archive::default();
    for dossier in ["usr", "usr/lib", "modules", "etc", "dev"] {
        archive.add_directory(dossier);
    }
    archive.add_symlink("lib64", "usr/lib");
    archive.add_symlink("lib", "usr/lib");
    archive.add_file("init", &fs::read(programme)?);
    for nom in BIBLIOTHEQUES {
        archive.add_file(
            &format!("usr/lib/{nom}"),
            &fs::read(format!("/usr/lib/{nom}"))?,
        );
    }
    for (rang, module) in MODULES.iter().enumerate() {
        let chemin = noyau.join(format!("kernel/{module}.ko.zst"));
        let contenu = fs::read(&chemin).with_context(|| chemin.display().to_string())?;
        archive.add_file(&format!("modules/{rang}.ko.zst"), &contenu);
    }
    fs::write(dossier.join("amorce.cpio"), archive.finish())?;
    Ok(())
}

/// `cargo xtask vm`: opens the machine in a window until it stops.
pub fn open(racine: &Path, programmes: &[String]) -> Result<()> {
    if !Machine::available() {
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
        arguments.extend(["--exec", programme]);
    }
    ctrlc::set_handler(|| {}).context("interception de Ctrl-C")?;
    let materiel = Materiel {
        fenetre: true,
        partage: true,
        logind: true,
        ecrans: 1,
        table: false,
    };
    let depart = Instant::now();
    let mut machine = Machine::start(racine, &arguments, materiel)?;
    eprintln!("machine ouverte en {} ms", depart.elapsed().as_millis());
    let repere = crate::bac::pointer_file(racine);
    fs::write(&repere, machine.socket().as_os_str().as_encoded_bytes())?;
    while machine.is_running() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(repere);
    Ok(())
}
