//! The permissions (SEC-2): the doors of the sensitive protocols.
//!
//! Hyprland 0.57 gates the same protocols (`src/managers/permissions/`,
//! `ecosystem:enforce_permissions`): off by default, so everything is
//! allowed — the defaults here follow. Kinesis cannot answer its "ask"
//! dialogs, so its own settings know two answers only, "tout_droit" and
//! "refuser", one per protocol family: `permissions` in `kinesis.lua`
//! (see `reglages::Permissions`).
//!
//! The decision is taken once per connection, when the client is inserted:
//! the doors of that moment travel with it in its data (`etat::Client`),
//! the way the security contexts already do. A client that was there before
//! a change of settings keeps the doors it was given; the next clients read
//! the new ones. Hyprland reads its own config rules once per launch
//! (`isFirstLaunch` in its permission manager): the same steadiness.
//!
//! How a refusal is worded, protocol by protocol — each one gets the door
//! the library can give it:
//!
//! - `zwlr_screencopy_manager_v1` is served by hand (PRO-2), so its refusal
//!   is ours to word: the manager stands in the open (Hyprland shows its
//!   managers too), and the bind of a refused client is answered by a
//!   protocol error of ours — the client dies cleanly (QUA-3), told why,
//!   and the journal names it at once.
//!
//! - the managers Smithay serves (the virtual keyboards and pointers of
//!   PRO-1, the `ext-image-copy-capture` family of PRO-2) are refused by
//!   invisibility: the client filter of their globals — the very door the
//!   security contexts use. A refused client sees no protocol at all, and
//!   behaves as on a compositor that lacks it; no client is killed for
//!   asking what never stood there. A client that binds one anyway, by
//!   forging the name it cannot have seen, dies of the protocol error the
//!   library gives to any unknown global (QUA-3).
//!
//! - `hyprland_input_capture_manager_v1` is served since ENT-3 — the
//!   InputCapture portal of hyprdesk binds it, the way xdph does. Its door
//!   works like the others: a refused client does not see the global, and
//!   a bind forced through dies of the protocol error any unknown global
//!   brings.
//!
//! The journal (who, what, why): each client keeps the pid the system told
//! at its connection (SO_PEERCRED, like the IPC of `hyprctl` does), and a
//! death of protocol fault is journaled with it (`etat::Client`'s
//! `ClientData`), qualified by the door the client tried to force
//! (`refusal_of`). The refusal we word ourselves (the wlr screencopy) is
//! journaled at the very bind.

use smithay::reexports::wayland_server::Client as ClientWayland;
use std::os::unix::net::UnixStream;

use crate::reglages::Permissions;

/// The manager globals a refused client must not reach, named by their
/// Wayland interface, with the line the journal tells for it. The protocol
/// error a forced bind brings names the interface, and this table says why.
const DOORS: &[(&str, &str)] = &[
    (
        "zwp_virtual_keyboard_manager_v1",
        "le clavier virtuel refusé à ce client (SEC-2)",
    ),
    (
        "zwlr_virtual_pointer_manager_v1",
        "le pointeur virtuel refusé à ce client (SEC-2)",
    ),
    (
        "zwlr_screencopy_manager_v1",
        "la capture d'écran (wlr) refusée à ce client (SEC-2)",
    ),
    (
        "ext_image_copy_capture_manager_v1",
        "la capture d'image (ext) refusée à ce client (SEC-2)",
    ),
    (
        "ext_output_image_capture_source_manager_v1",
        "la source d'écran de la capture (ext) refusée à ce client (SEC-2)",
    ),
    (
        "ext_foreign_toplevel_image_capture_source_manager_v1",
        "la source de fenêtre de la capture (ext) refusée à ce client (SEC-2)",
    ),
    (
        "hyprland_input_capture_manager_v1",
        "la capture d'entrées refusée à ce client (SEC-2)",
    ),
];

/// The pid of the process at the other end of this socket, told by the
/// system (SO_PEERCRED). Zero when it cannot be told: the journal then says
/// so by that same zero.
pub fn pid_of(flux: &UnixStream) -> i64 {
    rustix::net::sockopt::socket_peercred(flux)
        .map(|cred| i64::from(cred.pid.as_raw_pid()))
        .unwrap_or(0)
}

/// The doors of this client, read at its connection. The guests that carry
/// no data of ours — Xwayland, spawned with the data of the library — keep
/// every door open: they are the session's own.
pub fn doors_of(client: &ClientWayland) -> Permissions {
    client
        .get_data::<crate::etat::Client>()
        .map(|donnees| donnees.permissions)
        .unwrap_or_default()
}

/// The client filter of the virtual keyboard manager (PRO-1): the refused
/// clients see no global at all.
pub fn keyboard_filter()
-> impl for<'c> Fn(&'c ClientWayland) -> bool + Send + Sync + Clone + 'static {
    |client| doors_of(client).clavier_virtuel.granted()
}

/// The client filter of the virtual pointer manager (PRO-1).
pub fn pointer_filter() -> impl for<'c> Fn(&'c ClientWayland) -> bool + Send + Sync + Clone + 'static
{
    |client| doors_of(client).pointeur_virtuel.granted()
}

/// The client filter of the ext capture family (PRO-2): the copy manager
/// and the two source managers hide together.
pub fn capture_filter() -> impl for<'c> Fn(&'c ClientWayland) -> bool + Send + Sync + Clone + 'static
{
    |client| doors_of(client).capture.granted()
}

/// The client filter of the capture of the inputs (ENT-3).
pub fn capture_entrees_filter()
-> impl for<'c> Fn(&'c ClientWayland) -> bool + Send + Sync + Clone + 'static {
    |client| doors_of(client).entrees.granted()
}

/// The refusal told by a protocol fault, when the fault is the bind of a
/// door this client may not force: the subject of the refusal. None for any
/// other fault — an ordinary bug of the client, not a refusal of ours.
pub fn refusal_of(faute: &str) -> Option<&'static str> {
    let interface = faute
        .strip_prefix("Invalid binding of ")?
        .split(' ')
        .next()?;
    DOORS
        .iter()
        .find(|(nom, _)| *nom == interface)
        .map(|(_, sujet)| *sujet)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The message the library gives to a bind of a hidden global, and the
    /// refusal it names: here the capture of the inputs.
    #[test]
    fn the_forced_binds_say_what_door_was_forced() {
        let faute = "Invalid binding of hyprland_input_capture_manager_v1 version 2 for global 7.";
        let sujet = refusal_of(faute).expect("le refus n'a pas été reconnu");
        assert!(sujet.contains("capture d'entrées"), "{sujet}");
        for interface in [
            "zwp_virtual_keyboard_manager_v1",
            "zwlr_virtual_pointer_manager_v1",
            "ext_image_copy_capture_manager_v1",
            "zwlr_screencopy_manager_v1",
        ] {
            let faute = format!("Invalid binding of {interface} version 1 for global 12.");
            assert!(refusal_of(&faute).is_some(), "{interface} hors des portes");
        }
    }

    /// The faults of the clients that forced nothing are not refusals.
    #[test]
    fn an_ordinary_fault_is_no_refusal() {
        assert!(refusal_of("ce cadre a déjà reçu sa copie").is_none());
        assert!(refusal_of("").is_none());
        assert!(
            refusal_of("Invalid binding of wl_something_else version 1 for global 3.").is_none()
        );
    }
}
