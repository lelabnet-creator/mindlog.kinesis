//! What the session tells the programs it does not launch itself (QUO-16).
//!
//! The portals, and whatever D-Bus or systemd starts for the user, are not
//! children of Kinesis: they only know the screen if the session bus and the
//! manager of the user were told. Hyprland does the same at its start.
//!
//! That manager is shared by every session of the user. When another
//! compositor still lives there — Kinesis tried from a second console — its
//! programs must keep finding it: nothing is touched, and the journal says
//! so. What Kinesis told systemd, it takes back when it leaves.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use tracing::{info, warn};
use zbus::blocking::{Connection, Proxy};

use crate::etat::Kinesis;

const SYSTEMD: (&str, &str, &str) = (
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1",
    "org.freedesktop.systemd1.Manager",
);

/// How long a silent bus may hold the start of the session.
const PATIENCE: Duration = Duration::from_secs(3);

/// Taken from the environment of Kinesis as they are, and never taken back.
const HERITEES: [&str; 3] = ["PATH", "XDG_DATA_DIRS", "QT_QPA_PLATFORMTHEME"];

impl Kinesis {
    /// The variables that lead a program to this session.
    pub fn session_environment(&self) -> HashMap<String, String> {
        let mut variables = HashMap::from([
            (
                "WAYLAND_DISPLAY".to_owned(),
                self.socket_wayland.to_string_lossy().into_owned(),
            ),
            ("XDG_CURRENT_DESKTOP".to_owned(), "kinesis".to_owned()),
            ("XDG_SESSION_TYPE".to_owned(), "wayland".to_owned()),
            (
                kinesis_ipc::VARIABLE.to_owned(),
                self.socket_ipc.to_string_lossy().into_owned(),
            ),
        ]);
        if let Some(maison) = &self.maison {
            let signature = maison.signature().to_string_lossy().into_owned();
            variables.insert("HYPRLAND_INSTANCE_SIGNATURE".to_owned(), signature);
        }
        if let Some(ecran) = self.ecran_x11 {
            variables.insert("DISPLAY".to_owned(), format!(":{ecran}"));
        }
        variables
    }

    /// Tells the session bus and systemd where this session is.
    pub fn publish_environment(&mut self) {
        let variables = self.session_environment();
        let (envoi, reception) = mpsc::channel();
        let dites = variables.clone();
        std::thread::spawn(move || {
            let _ = envoi.send(publish(dites));
        });
        match reception.recv_timeout(PATIENCE) {
            Ok(Ok(true)) => {
                info!("environnement de la session publié");
                self.publiees = variables.into_keys().collect();
            }
            Ok(Ok(false)) => warn!(
                "une autre session vit déjà chez cet utilisateur : son environnement reste, \
                 les portails de celle-ci ne la trouveront pas"
            ),
            Ok(Err(erreur)) => warn!("environnement non publié : {erreur:#}"),
            Err(_) => warn!("environnement non publié : le bus de session ne répond pas"),
        }
    }

    /// Takes back what systemd was told.
    pub fn withdraw_environment(&mut self) {
        let publiees = std::mem::take(&mut self.publiees);
        if publiees.is_empty() {
            return;
        }
        let (envoi, reception) = mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(systemd) = manager() {
                let _ = systemd.call_method("UnsetEnvironment", &(publiees,));
            }
            let _ = envoi.send(());
        });
        let _ = reception.recv_timeout(PATIENCE);
    }
}

fn manager() -> Result<Proxy<'static>> {
    let bus = Connection::session()?;
    Ok(Proxy::new(&bus, SYSTEMD.0, SYSTEMD.1, SYSTEMD.2)?)
}

/// False when another session holds the place.
fn publish(mut variables: HashMap<String, String>) -> Result<bool> {
    let bus = Connection::session()?;
    // Without systemd on this bus, the bus alone starts the services.
    let systemd = Proxy::new(&bus, SYSTEMD.0, SYSTEMD.1, SYSTEMD.2)?;
    let connues = systemd.get_property::<Vec<String>>("Environment").ok();
    if let Some(connues) = &connues
        && another_lives(connues, &variables["WAYLAND_DISPLAY"])
    {
        return Ok(false);
    }
    for nom in HERITEES {
        if let Ok(valeur) = std::env::var(nom) {
            variables.insert(nom.to_owned(), valeur);
        }
    }
    if connues.is_some() {
        let lignes: Vec<_> = variables.iter().map(|(n, v)| format!("{n}={v}")).collect();
        systemd.call_method("SetEnvironment", &(lignes,))?;
    }
    let bus = Proxy::new(
        &bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )?;
    bus.call_method("UpdateActivationEnvironment", &(variables,))?;
    Ok(true)
}

/// True when the compositor this environment leads to still answers, and is
/// not this one.
fn another_lives(connues: &[String], notre: &str) -> bool {
    let valeur = |nom: &str| {
        let mut connues = connues.iter().filter_map(|ligne| ligne.split_once('='));
        connues.find(|(autre, _)| *autre == nom).map(|(_, v)| v)
    };
    let Some(autre) = valeur("WAYLAND_DISPLAY").filter(|autre| *autre != notre) else {
        return false;
    };
    let dossier = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    UnixStream::connect(PathBuf::from(dossier).join(autre)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_session_leaves_its_place() {
        let connues = ["WAYLAND_DISPLAY=wayland-mort".to_owned()];
        assert!(!another_lives(&connues, "wayland-1"));
        assert!(!another_lives(&[], "wayland-1"));
    }

    #[test]
    fn a_living_one_keeps_it() {
        let socket = std::env::temp_dir().join(format!("kinesis-env-{}", std::process::id()));
        let _ecoute = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        // An absolute path wins over the runtime directory when joined.
        let connues = [format!("WAYLAND_DISPLAY={}", socket.display())];
        assert!(another_lives(&connues, "wayland-1"));
        assert!(!another_lives(&connues, &socket.to_string_lossy()));
        std::fs::remove_file(&socket).unwrap();
    }
}
