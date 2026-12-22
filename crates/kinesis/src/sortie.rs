//! The output: what clients know of the screen.

use anyhow::{Context, Result};
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::ImportDma;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::Transform;
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use tracing::warn;

use crate::etat::Kinesis;
use crate::surface::Surface;

/// The Wayland output clients see: the host window.
pub fn create_output(affichage: &DisplayHandle, surface: &Surface) -> Output {
    let sortie = Output::new(
        "KINESIS-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Kinesis".into(),
            model: "Bac à sable".into(),
            serial_number: "0".into(),
        },
    );
    let _ = sortie.create_global::<Kinesis>(affichage);
    let mode = output_mode(surface);
    sortie.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Fractional(surface.scale())),
        Some((0, 0).into()),
    );
    sortie.set_preferred(mode);
    sortie
}

/// The sharing of textures between clients and compositor, without a copy.
pub fn dmabuf(
    affichage: &DisplayHandle,
    surface: &mut Surface,
) -> Result<(DmabufState, DmabufGlobal)> {
    let formats = surface.renderer().dmabuf_formats();
    let noeud = EGLDevice::device_for_display(surface.renderer().egl_context().display())
        .and_then(|carte| carte.try_get_render_node());
    let mut etat = DmabufState::new();
    let global = if let Ok(Some(noeud)) = noeud {
        let retour = DmabufFeedbackBuilder::new(noeud.dev_id(), formats)
            .build()
            .context("formats dmabuf")?;
        etat.create_global_with_default_feedback::<Kinesis>(affichage, &retour)
    } else {
        warn!("carte graphique non identifiée : dmabuf en version 3");
        etat.create_global::<Kinesis>(affichage, formats)
    };
    Ok((etat, global))
}

impl Kinesis {
    /// Follows a new size of the surface.
    pub fn resize_output(&mut self) {
        let mode = output_mode(&self.surface);
        let echelle = Scale::Fractional(self.surface.scale());
        self.sortie
            .change_current_state(Some(mode), None, Some(echelle), None);
        self.sortie.set_preferred(mode);
        // The cells follow the size of the view: we stay on its own.
        self.remeasure();
        let but = self.view_target();
        self.camera[0].poser(but.x, 0.0);
        self.camera[1].poser(but.y, 0.0);
        self.redraw();
    }
}

fn output_mode(surface: &Surface) -> Mode {
    Mode {
        size: surface.size(),
        refresh: surface.refresh_rate(),
    }
}
