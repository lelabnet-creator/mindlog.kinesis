//! Le premier programme de la machine virtuelle d'essai (`cargo xtask vm`).
//!
//! Il monte les dossiers prêtés par l'hôte, lance Kinesis comme session
//! complète, relaie son pilotage, puis éteint la machine quand il s'arrête.
//! Sur demande, il laisse la place à systemd, et Kinesis tourne alors en
//! simple utilisateur, sous logind, comme sur une vraie machine.

mod dalle;
mod pave;
mod souris;

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rustix::mount::{MountFlags, mount};
use rustix::system::RebootCommand;

/// `MODULE_INIT_COMPRESSED_FILE` : le noyau décompresse lui-même.
const COMPRESSE: i32 = 4;

const SESSION: &str = "/run/session";

/// Le dossier de session de l'utilisateur d'essai, sous systemd.
const SESSION_LOGIND: &str = "/run/user/1000";

fn main() {
    if std::process::id() != 1 {
        // Lancé par systemd, il ne fait plus que relayer.
        if std::env::args().nth(1).as_deref() == Some("relais") {
            if let Err(erreur) = relayer(SESSION_LOGIND) {
                eprintln!("amorce : relais du pilotage : {erreur:#}");
            }
            return;
        }
        // Launched by the session: the fingers of a touchpad.
        if std::env::args().nth(1).as_deref() == Some("pave") {
            if let Err(erreur) = pave::play(std::env::args().skip(2)) {
                eprintln!("amorce : pavé tactile : {erreur:#}");
            }
            return;
        }
        // The fingers of a touchscreen.
        if std::env::args().nth(1).as_deref() == Some("dalle") {
            if let Err(erreur) = dalle::play(std::env::args().skip(2)) {
                eprintln!("amorce : écran tactile : {erreur:#}");
            }
            return;
        }
        // A mouse, as the real libinput reads it.
        if std::env::args().nth(1).as_deref() == Some("souris") {
            let sortie = std::env::args().nth(2).unwrap_or_default();
            if let Err(erreur) = souris::play(&sortie, std::env::args().skip(3)) {
                eprintln!("amorce : souris : {erreur:#}");
            }
            return;
        }
        eprintln!("kinesis-amorce ne se lance que dans la machine virtuelle d'essai");
        std::process::exit(2);
    }
    if let Err(erreur) = demarrer() {
        eprintln!("amorce : {erreur:#}");
    }
    rustix::fs::sync();
    let _ = rustix::system::reboot(RebootCommand::PowerOff);
    // Sortir ferait paniquer le noyau.
    loop {
        std::thread::park();
    }
}

fn demarrer() -> Result<()> {
    let rien = MountFlags::empty();
    monter("proc", "/proc", "proc", rien, "")?;
    monter("sysfs", "/sys", "sysfs", rien, "")?;
    monter("devtmpfs", "/dev", "devtmpfs", rien, "")?;
    monter("devpts", "/dev/pts", "devpts", rien, "ptmxmode=0666")?;
    monter("tmpfs", "/dev/shm", "tmpfs", rien, "")?;
    monter("tmpfs", "/run", "tmpfs", rien, "")?;
    monter("tmpfs", "/tmp", "tmpfs", rien, "")?;

    let mut modules: Vec<_> = fs::read_dir("/modules")?
        .map(|entree| entree.map(|entree| entree.path()))
        .collect::<Result<_, _>>()?;
    modules.sort();
    for module in modules {
        rustix::system::finit_module(File::open(&module)?, c"", COMPRESSE)
            .with_context(|| format!("module {}", module.display()))?;
    }
    // Le réveil de l'ACPI S3 (« deep ») reste bloqué dans le noyau de la
    // machine : la veille passe en s2idle, le chemin noyau — gel des
    // tâches, suspension des périphériques — reste le vrai.
    let _ = fs::write("/sys/power/mem_sleep", "s2idle");
    let partage = "trans=virtio,version=9p2000.L,msize=512000";
    let fige = format!("{partage},cache=loose");
    monter("usr", "/usr", "9p", MountFlags::RDONLY, &fige)?;
    monter("polices", "/etc/fonts", "9p", MountFlags::RDONLY, &fige)?;
    monter("kinesis", "/kinesis", "9p", MountFlags::RDONLY, &fige)?;
    monter("echange", "/echange", "9p", rien, partage)?;

    fs::write("/etc/passwd", "root:x:0:0:root:/root:/usr/bin/bash\n")?;
    fs::write("/etc/group", "root:x:0:\n")?;
    // The linker cache handed over by the host, and the stamp that tells
    // systemd's ldconfig.service the system is up to date: the guest's /etc
    // is a fresh tmpfs on every boot, and without them the service would
    // rebuild the cache over 9p at every start — 19 s measured with two
    // machines booting together. The cache is the host's own, for the very
    // /usr this machine mounts.
    let _ = fs::copy("/echange/ld.so.cache", "/etc/ld.so.cache");
    let _ = File::create("/etc/.updated");
    fs::create_dir_all("/root")?;
    fs::create_dir(SESSION)?;
    fs::set_permissions(SESSION, fs::Permissions::from_mode(0o700))?;
    for nom in ["bin", "sbin"] {
        symlink("usr/bin", format!("/{nom}"))?;
    }
    // The kernel hands over as variables the options it does not know.
    let carte = std::env::var("KINESIS_CARTE").unwrap_or_else(|_| "virtio-gpu".into());
    Command::new("/usr/bin/modprobe")
        .args(["-a", &carte, "virtio_input", "uinput"])
        .status()
        .context("modprobe")?;
    attendre(Path::new("/dev/dri/card0"))?;

    if std::env::var_os("KINESIS_LOGIND").is_some() {
        return systemd();
    }
    std::thread::spawn(|| {
        if let Err(erreur) = relayer(SESSION) {
            eprintln!("amorce : relais du pilotage : {erreur:#}");
        }
    });
    let (programme, arguments) = session()?;
    let statut = Command::new(&programme)
        .args(&arguments)
        .current_dir("/root")
        .env_clear()
        .envs([("HOME", "/root"), ("XDG_RUNTIME_DIR", SESSION)])
        .envs(ENVIRONNEMENT)
        .status()
        .with_context(|| format!("lancement de {programme}"))?;
    println!("amorce : {programme} s'est arrêté ({statut})");
    Ok(())
}

/// The program the machine runs as its session: Kinesis when the arguments
/// file starts with one of its own options, otherwise the program named
/// first, with the rest for arguments. The measures (P5) name Hyprland
/// there; every other boot keeps Kinesis.
fn session() -> Result<(String, Vec<String>)> {
    let arguments = arguments()?;
    match arguments.first() {
        Some(premier) if premier.starts_with("--") => {
            Ok(("/kinesis/kinesis".to_owned(), arguments))
        }
        Some(premier) => Ok((premier.clone(), arguments[1..].to_vec())),
        None => Ok(("/kinesis/kinesis".to_owned(), Vec::new())),
    }
}

/// Ce que Kinesis et ses programmes trouvent toujours.
const ENVIRONNEMENT: [(&str, &str); 6] = [
    ("PATH", "/usr/bin"),
    ("SHELL", "/usr/bin/bash"),
    ("LANG", "C.UTF-8"),
    ("KINESIS_CONFIG", "/echange/kinesis.lua"),
    ("KINESIS_TERMINAL", "kitty --config NONE"),
    // La carte de la machine n'est pas celle de l'hôte.
    (
        "__EGL_VENDOR_LIBRARY_FILENAMES",
        "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
    ),
];

/// Laisse la place à systemd, qui lancera Kinesis pour un simple utilisateur.
fn systemd() -> Result<()> {
    let unites = Path::new("/etc/systemd/system");
    for dossier in ["/etc/pam.d", "/etc/systemd/system", "/home/essai", "/var"] {
        fs::create_dir_all(dossier)?;
    }
    // The account of polkitd is written by hand: its sysusers entry is a
    // `u!` one, created on a first boot only, and this machine never has
    // one — /etc/machine-id exists before systemd-sysusers runs. Without
    // it, polkit.service fails with 217/USER, and logind refuses the
    // change of virtual consoles (AccessDenied), which strands the rescue
    // console of tty2.
    fs::write(
        "/etc/passwd",
        "root:x:0:0:root:/root:/usr/bin/bash\n\
         essai:x:1000:1000:essai:/home/essai:/usr/bin/bash\n\
         polkitd:x:102:102:User for polkitd:/:/usr/bin/nologin\n",
    )?;
    fs::write("/etc/group", "root:x:0:\nessai:x:1000:\npolkitd:x:102:\n")?;
    std::os::unix::fs::chown("/home/essai", Some(1000), Some(1000))?;
    fs::write("/etc/machine-id", "0123456789abcdef0123456789abcdef\n")?;
    fs::write("/etc/hostname", "essai\n")?;
    fs::write(
        "/etc/pam.d/kinesis",
        "auth required pam_permit.so\naccount required pam_permit.so\nsession required pam_systemd.so\n",
    )?;
    // Without it the manager of the user does not start, and nobody could
    // tell its services where the session is.
    fs::write(
        "/etc/pam.d/systemd-user",
        "account required pam_permit.so\nsession required pam_systemd.so\n",
    )?;
    let (programme, arguments_de_session) = session()?;
    let service = nom_de_service(&programme);
    fs::write(
        Path::new("/etc/pam.d").join(&service),
        "auth required pam_permit.so\naccount required pam_permit.so\nsession required pam_systemd.so\n",
    )?;
    symlink(
        "/usr/lib/systemd/system/dbus-broker.service",
        unites.join("dbus.service"),
    )?;
    // The authorization manager runs from the start, as on a real machine:
    // logind asks it for the change of virtual consoles, and its dbus
    // activation at the first switch is late and fragile here. Its lines
    // stay in the journal: the strict device policy of its unit refuses
    // them on the machine console.
    symlink(
        "/usr/lib/systemd/system/polkit.service",
        unites.join("polkit.service"),
    )?;

    let arguments: String = arguments_de_session
        .iter()
        .map(|argument| format!(" \"{argument}\""))
        .collect();
    let environnement: String = ENVIRONNEMENT
        .iter()
        .map(|(nom, valeur)| format!("Environment=\"{nom}={valeur}\"\n"))
        .collect();
    // The crash loop of SÛR-1 is counted over two minutes here: a restart
    // of the session takes seconds on this machine — more when the host is
    // busy — and a window sized for a fast one would never gather the
    // three failures that stop the loop.
    fs::write(
        unites.join(format!("{service}.service")),
        format!(
            "[Unit]\n\
             After=systemd-logind.service dbus.socket systemd-udev-settle.service polkit.service\n\
             Wants=systemd-logind.service dbus.socket systemd-journald.service polkit.service relais.service secours.service\n\
             Conflicts=getty@tty1.service\n\
             SuccessAction=poweroff-force\n\
             StartLimitIntervalSec=120\n\
             StartLimitBurst=3\n\
             [Service]\n\
             User=essai\nPAMName=kinesis\nWorkingDirectory=/home/essai\n\
             TTYPath=/dev/tty1\nStandardInput=tty-force\n\
             StandardOutput=append:/dev/ttyS0\nStandardError=append:/dev/ttyS0\n\
             Environment=XDG_SEAT=seat0 XDG_VTNR=1 XDG_SESSION_TYPE=wayland XDG_SESSION_CLASS=user\n\
             Environment=XDG_STATE_HOME=/home/essai/.local/state\n\
             {environnement}\
             Restart=on-failure\n\
             RestartSec=250ms\n\
             ExecStart={programme}{arguments}\n"
        ),
    )?;
    fs::write(
        unites.join("relais.service"),
        "[Unit]\n\
         StartLimitIntervalSec=0\n\
         [Service]\n\
         StandardError=append:/dev/ttyS0\n\
         Restart=always\n\
         RestartSec=2s\n\
         ExecStart=/init relais\n",
    )?;
    // La console de secours (SÛR-1) : un shell texte sur tty2, hors du
    // chemin de Kinesis. Quand la limite de redémarrage arrête le service,
    // la machine reste à lui : l'utilisateur bascule avec ctrl+alt+F2 et
    // repart (journalctl, systemctl start kinesis…).
    fs::write(
        unites.join("secours.service"),
        "[Unit]\n\
         Description=console de secours sur tty2\n\
         StartLimitIntervalSec=0\n\
         [Service]\n\
         Environment=HOME=/root SHELL=/usr/bin/bash\n\
         StandardError=append:/dev/ttyS0\n\
         ExecStart=-/usr/bin/agetty -n -l /usr/bin/bash --noclear tty2 38400,vt100\n\
         Restart=always\n\
         RestartSec=2s\n",
    )?;
    // Le bouton d'allumage ne fait rien : il sert à réveiller la machine de
    // sa veille, pas à l'éteindre.
    fs::write(
        Path::new("/etc/systemd/logind.conf"),
        "[Login]\nHandlePowerKey=ignore\n",
    )?;
    preparer()?;
    let erreur = Command::new("/usr/lib/systemd/systemd")
        .arg(format!("--unit={service}.service"))
        .arg("--show-status=false")
        .env_clear()
        .env("PATH", "/usr/bin")
        .exec();
    Err(erreur).context("systemd")
}

/// A test may shape the machine before its system starts (QUO-18): programs
/// put in `/usr` or taken away from it, as an installation does. It writes in
/// memory, over the `/usr` of the host, which stays read-only.
fn preparer() -> Result<()> {
    let script = Path::new("/echange/preparer");
    if !script.exists() {
        return Ok(());
    }
    for dossier in ["/run/usr/dessus", "/run/usr/travail"] {
        fs::create_dir_all(dossier)?;
    }
    // Loaded before the mount hides the modules of the host for a moment.
    let _ = Command::new("/usr/bin/modprobe").arg("overlay").status();
    monter(
        "overlay",
        "/usr",
        "overlay",
        MountFlags::empty(),
        "lowerdir=/usr,upperdir=/run/usr/dessus,workdir=/run/usr/travail",
    )?;
    let statut = Command::new("/usr/bin/bash")
        .arg("-e")
        .arg(script)
        .env_clear()
        .env("PATH", "/usr/bin")
        .status()
        .context("préparation")?;
    anyhow::ensure!(statut.success(), "la préparation a échoué ({statut})");
    Ok(())
}

/// Les arguments de Kinesis, un par ligne.
fn arguments() -> Result<Vec<String>> {
    let texte = fs::read_to_string("/echange/arguments").context("arguments de Kinesis")?;
    Ok(texte.lines().map(str::to_owned).collect())
}

/// The name of the systemd unit that runs this session program: `kinesis`
/// keeps its own, every other program gets the one of its file.
fn nom_de_service(programme: &str) -> String {
    Path::new(programme)
        .file_name()
        .and_then(|nom| nom.to_str())
        .map(|nom| nom.to_lowercase())
        .unwrap_or_else(|| "kinesis".to_owned())
}

fn monter(
    source: &str,
    cible: &str,
    genre: &str,
    options: MountFlags,
    donnees: &str,
) -> Result<()> {
    fs::create_dir_all(cible)?;
    let donnees = std::ffi::CString::new(donnees)?;
    mount(source, cible, genre, options, donnees.as_c_str())
        .with_context(|| format!("montage de {cible}"))
}

fn attendre(chemin: &Path) -> Result<()> {
    let limite = Instant::now() + Duration::from_secs(5);
    while !chemin.exists() {
        anyhow::ensure!(Instant::now() < limite, "{} absent", chemin.display());
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Rejoint Kinesis, ou répond une erreur explicite à la demande s'il reste
/// muet — Kinesis plante, ou systemd ne l'a pas encore relancé (SÛR-1). Le
/// relais ne meurt pas sur un service arrêté : chaque demande reçoit sa
/// réponse, l'ordre des lignes entre l'hôte et la machine tient, et le
/// diagnostic ne passe jamais sous silence.
fn brancher(socket: &Path, mut port: &File) -> Option<UnixStream> {
    for _ in 0..500 {
        match UnixStream::connect(socket) {
            Ok(flux) => return Some(flux),
            // Le fichier existe un instant avant que Kinesis n'écoute.
            Err(erreur) if erreur.kind() == ErrorKind::ConnectionRefused => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(erreur) => {
                eprintln!("amorce : {erreur}");
                return None;
            }
        }
    }
    // La même forme qu'une réponse de Kinesis : « Erreur ».
    let erreur = "{\"error\":\"Kinesis ne répond pas\"}\n";
    let _ = port.write_all(erreur.as_bytes());
    None
}

/// Relaie les demandes de l'hôte, une par ligne, au socket de Kinesis.
fn relayer(session: &str) -> Result<()> {
    // Le noyau numérote les ports à sa guise ; la machine n'en a qu'un.
    let port = &fs::read_dir("/sys/class/virtio-ports")?
        .next()
        .context("aucun port")??
        .file_name();
    let port = &Path::new("/dev").join(port);
    // Un port ne s'ouvre qu'une fois : la même poignée lit et écrit.
    let port = OpenOptions::new().read(true).write(true).open(port)?;
    let mut lecture = BufReader::new(&port);
    loop {
        let mut demande = String::new();
        if lecture.read_line(&mut demande)? == 0 {
            // « Fin de fichier » tant que l'hôte n'est pas relié.
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let Some(socket) = attendre_la_session(Path::new(session)) else {
            // La session n'est pas là, et n'est pas près d'y être : la même
            // forme qu'une réponse de Kinesis, « Erreur », plutôt qu'une
            // demande perdue.
            let erreur = "{\"error\":\"Kinesis ne répond pas\"}\n";
            let _ = (&port).write_all(erreur.as_bytes());
            continue;
        };
        let Some(mut flux) = brancher(&socket, &port) else {
            // La demande a déjà reçu sa réponse (une erreur explicite) : la
            // suivante sera pour un autre Kinesis.
            continue;
        };
        flux.write_all(demande.as_bytes())?;
        let mut reponse = String::new();
        BufReader::new(flux).read_line(&mut reponse)?;
        (&port).write_all(reponse.as_bytes())?;
    }
}

/// Attend le socket de la session, sans laisse courte : la machine peut
/// être lente à amener Kinesis debout, et une demande lue ici ne doit pas
/// se perdre avec un relais qui mourrait en attendant. Rien quand l'attente
/// s'épuise, et que l'erreur explicite doit répondre à la place.
///
/// Tant que l'utilisateur n'a pas de session, l'écran de connexion répond,
/// sous son propre compte.
fn attendre_la_session(session: &Path) -> Option<PathBuf> {
    const NOM: &str = "kinesis-wayland-1.sock";
    let limite = Instant::now() + Duration::from_secs(20);
    loop {
        let sienne = session.join(NOM);
        if sienne.exists() {
            return Some(sienne);
        }
        if session == Path::new(SESSION_LOGIND) {
            let autres = fs::read_dir("/run/user").into_iter().flatten().flatten();
            let mut autres = autres.map(|dossier| dossier.path().join(NOM));
            if let Some(autre) = autres.find(|socket| socket.exists()) {
                return Some(autre);
            }
        }
        if Instant::now() >= limite {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
