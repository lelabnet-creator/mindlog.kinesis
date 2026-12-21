//! Le premier programme de la machine virtuelle d'essai (`cargo xtask vm`).
//!
//! Il monte les dossiers prêtés par l'hôte, lance Kinesis comme session
//! complète, relaie son pilotage, puis éteint la machine quand il s'arrête.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rustix::mount::{MountFlags, mount};
use rustix::system::RebootCommand;

/// `MODULE_INIT_COMPRESSED_FILE` : le noyau décompresse lui-même.
const COMPRESSE: i32 = 4;

const SESSION: &str = "/run/session";

fn main() {
    if std::process::id() != 1 {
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
    let partage = "trans=virtio,version=9p2000.L,msize=512000";
    let fige = format!("{partage},cache=loose");
    monter("usr", "/usr", "9p", MountFlags::RDONLY, &fige)?;
    monter("polices", "/etc/fonts", "9p", MountFlags::RDONLY, &fige)?;
    monter("kinesis", "/kinesis", "9p", MountFlags::RDONLY, &fige)?;
    monter("echange", "/echange", "9p", rien, partage)?;

    fs::write("/etc/passwd", "root:x:0:0:root:/root:/usr/bin/bash\n")?;
    fs::write("/etc/group", "root:x:0:\n")?;
    fs::create_dir_all("/root")?;
    fs::create_dir(SESSION)?;
    fs::set_permissions(SESSION, fs::Permissions::from_mode(0o700))?;
    for nom in ["bin", "sbin"] {
        symlink("usr/bin", format!("/{nom}"))?;
    }
    Command::new("/usr/bin/modprobe")
        .args(["-a", "virtio-gpu", "virtio_input"])
        .status()
        .context("modprobe")?;
    attendre(Path::new("/dev/dri/card0"))?;

    std::thread::spawn(|| {
        if let Err(erreur) = relayer() {
            eprintln!("amorce : relais du pilotage : {erreur:#}");
        }
    });
    let statut = Command::new("/kinesis/kinesis")
        .args(arguments()?)
        .current_dir("/root")
        .env_clear()
        .envs([
            ("HOME", "/root"),
            ("PATH", "/usr/bin"),
            ("SHELL", "/usr/bin/bash"),
            ("LANG", "C.UTF-8"),
            ("XDG_RUNTIME_DIR", SESSION),
            ("KINESIS_REGLAGES", "/echange/reglages.toml"),
            ("KINESIS_TERMINAL", "kitty --config NONE"),
            // La carte de la machine n'est pas celle de l'hôte.
            (
                "__EGL_VENDOR_LIBRARY_FILENAMES",
                "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
            ),
        ])
        .status()
        .context("lancement de Kinesis")?;
    println!("amorce : Kinesis s'est arrêté ({statut})");
    Ok(())
}

/// Les arguments de Kinesis, un par ligne.
fn arguments() -> Result<Vec<String>> {
    let texte = fs::read_to_string("/echange/arguments").context("arguments de Kinesis")?;
    Ok(texte.lines().map(str::to_owned).collect())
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

/// Relaie les demandes de l'hôte, une par ligne, au socket de Kinesis.
fn relayer() -> Result<()> {
    // Le noyau numérote les ports à sa guise ; la machine n'en a qu'un.
    let port = &fs::read_dir("/sys/class/virtio-ports")?
        .next()
        .context("aucun port")??
        .file_name();
    let port = &Path::new("/dev").join(port);
    // Un port ne s'ouvre qu'une fois : la même poignée lit et écrit.
    let port = OpenOptions::new().read(true).write(true).open(port)?;
    let mut lecture = BufReader::new(&port);
    let socket = Path::new(SESSION).join("kinesis-wayland-1.sock");
    loop {
        let mut demande = String::new();
        if lecture.read_line(&mut demande)? == 0 {
            // « Fin de fichier » tant que l'hôte n'est pas relié.
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        attendre(&socket)?;
        let mut flux = UnixStream::connect(&socket)?;
        flux.write_all(demande.as_bytes())?;
        let mut reponse = String::new();
        BufReader::new(flux).read_line(&mut reponse)?;
        (&port).write_all(reponse.as_bytes())?;
    }
}
