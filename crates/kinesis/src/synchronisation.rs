//! Explicit synchronization: the `linux-drm-syncobj` protocol.
//!
//! A client drawing into a dmabuf hands two timeline points along with each
//! buffer (AFF-3): the acquire point, signaled by its GPU when the buffer is
//! ready, and the release point, we signal once the buffer can be reused.
//! Smithay serves the objects of the protocol, validates the commits and
//! keeps the points with the buffers; what the compositor itself owes is the
//! waiting, and this module is where it happens:
//!
//! - a committed buffer whose acquire point is not signaled yet holds its
//!   surface back: a blocker watches the point (an eventfd raised by the
//!   card) and the state of the surface stays at the previous one, instead
//!   of sampling a dmabuf the client is still writing. When the point
//!   fires, the held state applies and the image redraws;
//! - the release point is signaled by Smithay itself, when the buffer stops
//!   being the image of the surface (the next commit replaced it, or the
//!   surface died).
//!
//! The global is only laid down on a card that answers `syncobj_eventfd` —
//! the ioctl the watcher lives on, and the same test Mutter makes. Without
//! such a card, the protocol stays absent and the clients fall back to
//! implicit synchronization.
//!
//! The verdict AFF-3 asks for — Firefox, a Vulkan game and mpv without
//! tearing on NVIDIA — stays open: it takes a real session and eyes on the
//! screen. This module, and `tests/essais/synco.rs`, prove the protocol leg.

use std::fs::File;

use smithay::backend::drm::DrmDeviceFd;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource as _};
use smithay::utils::DeviceFd;
use smithay::wayland::compositor::{self, BufferAssignment, CompositorHandler, SurfaceAttributes};
use smithay::wayland::drm_syncobj::{
    DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState, supports_syncobj_eventfd,
};
use tracing::{info, warn};

use crate::etat::Kinesis;

/// The state of the protocol, and the card its timelines are imported on.
pub(crate) struct Syncobj {
    etat: Option<DrmSyncobjState>,
}

impl Syncobj {
    /// Lays the global down on a card that can watch the points: the screen's
    /// own card when Kinesis holds it, the first render node that answers
    /// otherwise. Without one, there is no global and the clients fall back
    /// to implicit synchronization.
    pub(crate) fn open(affichage: &DisplayHandle, carte: Option<DrmDeviceFd>) -> Self {
        let peripherique = carte.or_else(render_node);
        let etat = peripherique.filter(|peripherique| {
            let soutient = supports_syncobj_eventfd(peripherique);
            if !soutient {
                info!("carte sans syncobj_eventfd : pas de synchronisation explicite");
            }
            soutient
        });
        let etat =
            etat.map(|peripherique| DrmSyncobjState::new::<Kinesis>(affichage, peripherique));
        if etat.is_some() {
            info!("synchronisation explicite servie (linux-drm-syncobj)");
        }
        Self { etat }
    }
}

/// The first render node whose card watches timeline points.
fn render_node() -> Option<DrmDeviceFd> {
    let mut noeuds: Vec<_> = fs_entries("/dev/dri");
    noeuds.sort();
    noeuds
        .into_iter()
        .filter_map(|chemin| {
            let nom = chemin.file_name()?.as_encoded_bytes().to_vec();
            nom.starts_with(b"renderD").then_some(chemin)
        })
        .find_map(|chemin| {
            let fichier = File::open(&chemin).ok()?;
            let peripherique = DrmDeviceFd::new(DeviceFd::from(rustix::fd::OwnedFd::from(fichier)));
            supports_syncobj_eventfd(&peripherique).then_some(peripherique)
        })
}

/// The readable entries of this folder, when it exists.
fn fs_entries(dossier: &str) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dossier)
        .map(|entrees| entrees.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default()
}

impl DrmSyncobjHandler for Kinesis {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.syncobj.etat.as_mut()
    }
}

/// Watches a surface from its birth: a commit of this surface that carries a
/// buffer with explicit sync points waits for its acquire point.
pub(crate) fn surveille(surface: &WlSurface) {
    compositor::add_pre_commit_hook::<Kinesis, _>(surface, |kinesis, _, surface| {
        kinesis.holds_until_acquire(surface);
    });
}

impl Kinesis {
    /// Holds the commit of a surface until the acquire point of its buffer
    /// is signaled. Without points, or without a fresh buffer, the commit
    /// goes through at once; without a watchable card, Smithay's own
    /// validation already refused the points.
    fn holds_until_acquire(&mut self, surface: &WlSurface) {
        let acquisition = compositor::with_states(surface, |etats| {
            let mut garde = etats.cached_state.get::<DrmSyncobjCachedState>();
            let acquisition = garde.pending().acquire_point.clone()?;
            garde.pending().release_point.as_ref()?;
            // The points belong to the buffer of this commit: a commit that
            // carries none has nothing to wait for.
            let tampon_neuf = matches!(
                etats
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .pending()
                    .buffer,
                Some(BufferAssignment::NewBuffer(_))
            );
            tampon_neuf.then_some(acquisition)
        });
        let Some(acquisition) = acquisition else {
            return;
        };
        let Ok((bloqueur, source)) = acquisition.generate_blocker() else {
            warn!("point d'acquisition sans eventfd : le tampon part sans attente");
            return;
        };
        compositor::add_blocker(surface, bloqueur);
        // When the card raises the point, the held state applies and the
        // commit handler redraws. A client that never signals holds its own
        // window, never the compositor: the other surfaces go on.
        let boucle = self.boucle.clone();
        let surface = surface.clone();
        let _ = boucle.insert_source(source, move |_, (), kinesis| {
            if surface.is_alive() {
                let affichage = kinesis.affichage.clone();
                // Xwayland too: its windows draw on the card like the others.
                if let Ok(client) = affichage.get_client(surface.id()) {
                    let etat = kinesis.client_compositor_state(&client);
                    etat.blocker_cleared::<Kinesis>(kinesis, &affichage);
                }
            }
            Ok(())
        });
    }
}
