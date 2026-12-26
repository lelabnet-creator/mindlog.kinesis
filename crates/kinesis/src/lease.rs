//! The DRM lease: the `drm-lease` protocol (PRO-3).
//!
//! A VR application asks the compositor to lend it a whole connector of the
//! card, with the CRTCs and planes to drive it. Kinesis only lays the global
//! down when it can name a card: the screen's own card in a session, the
//! first usable node of `/dev/dri` otherwise. Without one, the protocol
//! stays absent and the clients know the screen is not leasable.
//!
//! What the clients get today is the refusal, and it is honest: while the
//! bench renders in software — and while no connector of the card is ours to
//! lend — no lease may ever leave. No connector is advertised, so a lease
//! request is refused by the protocol itself (an empty lease is invalid) and
//! a client that insists is told so, while the compositor holds; the day a
//! connector is ours, `lease_request` is the second wall, and its refusal
//! answers `finished` without any lease.

use std::fs::File;
use std::os::fd::AsFd as _;

use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::drm_lease::{
    DrmLease, DrmLeaseBuilder, DrmLeaseHandler, DrmLeaseRequest, DrmLeaseState, LeaseRejected,
};
use tracing::info;

use crate::etat::Kinesis;

/// The DRM lease device: its global, and the card it speaks of.
pub struct Bail {
    etat: DrmLeaseState,
}

impl Bail {
    /// Lays the global down on this card, or on the first usable node of
    /// `/dev/dri`. Returns nothing when no card may be spoken of: the global
    /// stays absent.
    pub(crate) fn open(affichage: &DisplayHandle, carte: Option<DrmDeviceFd>) -> Option<Self> {
        let noeud = carte
            .and_then(|peripherique| DrmNode::from_file(peripherique.as_fd()).ok())
            .or_else(no_banc);
        let etat = noeud.and_then(
            |noeud| match DrmLeaseState::new::<Kinesis>(affichage, &noeud) {
                Ok(etat) => Some(etat),
                Err(erreur) => {
                    info!("pas de bail DRM : {erreur}");
                    None
                }
            },
        );
        if etat.is_some() {
            info!("bail DRM servi (drm-lease) : aucun connecteur à louer");
        }
        etat.map(|etat| Self { etat })
    }
}

/// The first node of `/dev/dri` a lease device may be built on: the card
/// nodes first — leasing speaks of connectors, a card thing — then the
/// render nodes, whose card is named beside them.
fn no_banc() -> Option<DrmNode> {
    let mut noeuds: Vec<_> = std::fs::read_dir("/dev/dri")
        .ok()?
        .filter_map(Result::ok)
        .map(|entree| entree.path())
        .collect();
    noeuds.sort();
    let cartes: Vec<&std::path::PathBuf> = noeuds
        .iter()
        .filter(|chemin| nom_commence(chemin, b"card"))
        .chain(
            noeuds
                .iter()
                .filter(|chemin| nom_commence(chemin, b"renderD")),
        )
        .collect();
    cartes.into_iter().find_map(|chemin| {
        let fichier = File::open(chemin).ok()?;
        DrmNode::from_file(fichier.as_fd()).ok()
    })
}

/// True when the file name of this path starts with these bytes.
fn nom_commence(chemin: &std::path::Path, debut: &[u8]) -> bool {
    chemin
        .file_name()
        .and_then(|nom| nom.as_encoded_bytes().first_chunk::<7>())
        .is_some_and(|nom| nom.starts_with(debut))
}

impl DrmLeaseHandler for Kinesis {
    fn drm_lease_state(&mut self, noeud: DrmNode) -> Option<&mut DrmLeaseState> {
        // One device only: the one this global was born with.
        self.leases
            .as_mut()
            .filter(|bail| bail.etat.node() == noeud)
            .map(|bail| &mut bail.etat)
    }

    fn lease_request(
        &mut self,
        _: DrmNode,
        _: DrmLeaseRequest,
    ) -> Result<DrmLeaseBuilder, LeaseRejected> {
        // Nothing is leasable yet: no connector of this card is ours to lend.
        // The client receives `finished`, without any lease.
        Err(LeaseRejected::with_cause(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "aucun connecteur à louer",
        )))
    }

    fn new_active_lease(&mut self, _: DrmNode, _: DrmLease) {}

    fn lease_destroyed(&mut self, _: DrmNode, _: u32) {}
}
