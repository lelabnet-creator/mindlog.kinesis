//! La sortie : ce que les clients savent de l'écran.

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

/// La sortie Wayland que voient les clients : la fenêtre hôte.
pub fn sortie(affichage: &DisplayHandle, surface: &Surface) -> Output {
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
    let mode = mode(surface);
    sortie.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Fractional(surface.echelle())),
        Some((0, 0).into()),
    );
    sortie.set_preferred(mode);
    sortie
}

/// Le partage de textures entre clients et compositeur, sans copie.
pub fn dmabuf(
    affichage: &DisplayHandle,
    surface: &mut Surface,
) -> Result<(DmabufState, DmabufGlobal)> {
    let formats = surface.moteur().dmabuf_formats();
    let noeud = EGLDevice::device_for_display(surface.moteur().egl_context().display())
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
    /// Suit une nouvelle taille de la surface.
    pub fn redimensionner(&mut self) {
        let mode = mode(&self.surface);
        let echelle = Scale::Fractional(self.surface.echelle());
        self.sortie
            .change_current_state(Some(mode), None, Some(echelle), None);
        self.sortie.set_preferred(mode);
        // Les cases suivent la taille de la vue : on reste sur la sienne.
        self.mesurer();
        let origine = self.origine();
        self.camera[0].poser(origine.x, 0.0);
        self.camera[1].poser(origine.y, 0.0);
        self.redessiner();
    }
}

fn mode(surface: &Surface) -> Mode {
    Mode {
        size: surface.taille(),
        refresh: surface.frequence(),
    }
}
