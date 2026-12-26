//! Counts the frames a compositor lets go, as a client of it sees them.
//!
//! `compteur SECONDES`: opens a test window on the session's Wayland,
//! offers its image again at every frame, and prints one JSON line at the
//! end: the number of frames seen, and the gaps between two of them, in
//! milliseconds. The frame-time measures (P5) read it inside the machine,
//! where no counter of the compositor's own crosses the border — Hyprland
//! has none its IPC says, Kinesis does but only for itself.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use kinesis_banc::{Fenetre, Taille};
use serde_json::json;

fn main() {
    if let Err(erreur) = compter() {
        eprintln!("compteur : {erreur:#}");
        std::process::exit(1);
    }
}

fn compter() -> Result<()> {
    let Some(secondes) = std::env::args()
        .nth(1)
        .and_then(|texte| texte.parse::<u64>().ok())
    else {
        bail!("durée attendue en secondes");
    };
    let affichage = std::env::var_os("WAYLAND_DISPLAY").context("WAYLAND_DISPLAY absent")?;
    let dossier = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
    let socket = Path::new(&dossier).join(affichage);
    let fenetre = Fenetre::open(&socket, "compteur", Taille::Suivie(200, 150))?;
    // The window offers its image again at every frame: the compositor
    // renders as long as the client asks, and the callbacks follow the
    // pace it actually keeps, under whatever load the session carries.
    fenetre.animer();
    let images = fenetre.images_vues(Duration::from_secs(secondes));
    let ecarts: Vec<u64> = images
        .windows(2)
        .map(|paire| (paire[1] - paire[0]).as_millis() as u64)
        .collect();
    println!(
        "{}",
        json!({ "secondes": secondes, "images": images.len(), "ecarts_ms": ecarts })
    );
    Ok(())
}
