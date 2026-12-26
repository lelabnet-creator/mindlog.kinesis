//! The presentation wish of a surface (`wp_tearing_control_v1`, AFF-5).
//!
//! A client that says its content suits an asynchronous page flip — a game
//! that would rather tear than wait a whole scan — declares it here, per
//! surface. The hint is double-buffered: it applies when the surface
//! commits, and destroying the controller reverts it at the next commit,
//! the way the protocol says. Smithay does not serve this protocol yet
//! (no `src/wayland/tearing_control` at the pinned revision), so the
//! global, the controllers and the cached state are written here from the
//! protocol description — the same shape Smithay gives `wp_content_type_v1`,
//! the other one-controller-per-surface state of a commit.
//!
//! The wish alone shows nothing: the display goes asynchronous only when
//! the window stands as the whole image of a screen (the direct path of
//! AFF-4) and the settings allow tearing (`general.allow_tearing`, or the
//! window rule `immediate`). See `rendu.rs` for the decision.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use smithay::reexports::wayland_protocols::wp::tearing_control::v1::server::{
    wp_tearing_control_manager_v1, wp_tearing_control_v1,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
    protocol::wl_surface::WlSurface,
};
use smithay::wayland::compositor::{Cacheable, with_states};
use smithay::wayland::{Dispatch2, GlobalData, GlobalDispatch2};

use crate::etat::Kinesis;

/// The data of the `wp_tearing_control_manager_v1` global: kept alive so
/// its global stays advertised.
#[derive(Debug)]
pub struct TearingState {
    _global: smithay::reexports::wayland_server::backend::GlobalId,
}

/// The wish a client laid on its surface, applied at its commit. A surface
/// that never told anything stays vsync-locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceHint {
    hint: wp_tearing_control_v1::PresentationHint,
}

impl Default for SurfaceHint {
    fn default() -> Self {
        Self {
            hint: wp_tearing_control_v1::PresentationHint::Vsync,
        }
    }
}

impl Cacheable for SurfaceHint {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

/// The surface data: the protocol gives one controller per surface, the
/// second one is a fault (`tearing_control_exists`). Dies with the map of
/// its surface, nothing to release.
#[derive(Debug)]
struct SurfaceData {
    attached: AtomicBool,
}

impl SurfaceData {
    /// Takes the slot, false when another controller holds it already.
    fn take(&self) -> bool {
        self.attached.swap(true, Ordering::AcqRel)
    }
}

/// The user data of a `wp_tearing_control_v1`: the surface it extends.
/// None when the surface died: the controller stays inert.
#[derive(Debug)]
pub(crate) struct ControlData(Mutex<Option<WlSurface>>);

impl ControlData {
    fn surface(&self) -> Option<WlSurface> {
        self.0.lock().unwrap().clone()
    }
}

impl GlobalDispatch2<wp_tearing_control_manager_v1::WpTearingControlManagerV1, Kinesis>
    for GlobalData
{
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        _: &Client,
        resource: New<wp_tearing_control_manager_v1::WpTearingControlManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        data_init.init(resource, GlobalData);
    }
}

impl Dispatch2<wp_tearing_control_manager_v1::WpTearingControlManagerV1, Kinesis> for GlobalData {
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        manager: &wp_tearing_control_manager_v1::WpTearingControlManagerV1,
        request: wp_tearing_control_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            wp_tearing_control_manager_v1::Request::GetTearingControl { id, surface } => {
                let taken = with_states(&surface, |states| {
                    states
                        .data_map
                        .insert_if_missing_threadsafe(|| SurfaceData {
                            attached: AtomicBool::new(false),
                        });
                    states.data_map.get::<SurfaceData>().unwrap().take()
                });
                if taken {
                    manager.post_error(
                        wp_tearing_control_manager_v1::Error::TearingControlExists,
                        "the surface already has a tearing control object",
                    );
                } else {
                    data_init.init(id, ControlData(Mutex::new(Some(surface))));
                }
            }
            wp_tearing_control_manager_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl Dispatch2<wp_tearing_control_v1::WpTearingControlV1, Kinesis> for ControlData {
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        _: &wp_tearing_control_v1::WpTearingControlV1,
        request: wp_tearing_control_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        let Some(surface) = self.surface() else {
            return;
        };
        match request {
            // Double-buffered: the wish applies when the surface commits.
            // A value we do not know is of a version we do not speak: left
            // where it is, the commit will say what stands.
            wp_tearing_control_v1::Request::SetPresentationHint {
                hint: WEnum::Value(hint),
            } => {
                with_states(&surface, |states| {
                    states.cached_state.get::<SurfaceHint>().pending().hint = hint;
                });
            }
            wp_tearing_control_v1::Request::SetPresentationHint {
                hint: WEnum::Unknown(_),
            } => {}
            // The controller dies: the wish reverts to vsync, applied at the
            // next commit, like the protocol says.
            wp_tearing_control_v1::Request::Destroy => {
                with_states(&surface, |states| {
                    states.cached_state.get::<SurfaceHint>().pending().hint =
                        wp_tearing_control_v1::PresentationHint::Vsync;
                });
            }
            _ => unreachable!(),
        }
    }
}

impl TearingState {
    /// Lays the global down, version 1.
    pub fn new<D>(display: &DisplayHandle) -> Self
    where
        D: GlobalDispatch<wp_tearing_control_manager_v1::WpTearingControlManagerV1, GlobalData>
            + Dispatch<wp_tearing_control_manager_v1::WpTearingControlManagerV1, GlobalData>
            + Dispatch<wp_tearing_control_v1::WpTearingControlV1, ControlData>
            + 'static,
    {
        let _global = display
            .create_global::<D, wp_tearing_control_manager_v1::WpTearingControlManagerV1, _>(
                1, GlobalData,
            );
        Self { _global }
    }
}

/// True when this surface's client says its content suits an asynchronous
/// page flip — the wish it committed, not the one it may hold pending.
pub fn wants_async(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states.cached_state.get::<SurfaceHint>().current().hint
            == wp_tearing_control_v1::PresentationHint::Async
    })
}
