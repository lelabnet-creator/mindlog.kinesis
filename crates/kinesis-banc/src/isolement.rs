//! De quoi lancer un vrai programme sans qu'il touche à cette machine : ni
//! D-Bus, ni réseau, ni dossier personnel, ni écran.

use std::path::Path;
use std::process::Command;

/// Où le programme voit son dossier de session et le compositeur hôte.
pub const SESSION: &str = "/run/oracle";
const HOTE: &str = "/run/hote";

/// Un programme à ajouter en argument, client du compositeur qui écoute sur
/// `hote`. Il voit `dossier` à la place de son `XDG_RUNTIME_DIR`.
pub fn enfermer(hote: &Path, dossier: &Path) -> Command {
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
    commande
}
