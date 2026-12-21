//! La fenêtre hôte : Kinesis imbriqué dans une session existante.

use anyhow::{Context, Result};
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::winit::{self, WinitEvent, WinitEventLoop, WinitGraphicsBackend};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::winit::platform::wayland::WindowAttributesWayland;
use smithay::reexports::winit::{dpi::LogicalSize, window::WindowAttributes};
use smithay::utils::Transform;
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use tracing::{error, warn};

use crate::etat::Kinesis;

/// Ouvre la fenêtre et son contexte graphique.
pub fn ouvrir() -> Result<(WinitGraphicsBackend<GlesRenderer>, WinitEventLoop)> {
    let attributs = WindowAttributes::default()
        .with_title("Kinesis — bac à sable")
        .with_surface_size(LogicalSize::new(1440.0, 900.0))
        .with_platform_attributes(Box::new(
            WindowAttributesWayland::default().with_name("kinesis", ""),
        ));
    winit::init_from_attributes::<GlesRenderer>(attributs)
        .map_err(|erreur| anyhow::anyhow!("ouverture de la fenêtre : {erreur}"))
}

/// La sortie Wayland que voient les clients : la fenêtre hôte.
pub fn sortie(affichage: &DisplayHandle, surface: &WinitGraphicsBackend<GlesRenderer>) -> Output {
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
    let mode = Mode {
        size: surface.window_size(),
        refresh: 60_000,
    };
    sortie.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        Some(Scale::Fractional(surface.scale_factor())),
        Some((0, 0).into()),
    );
    sortie.set_preferred(mode);
    sortie
}

/// Le partage de textures entre clients et compositeur, sans copie.
pub fn dmabuf(
    affichage: &DisplayHandle,
    surface: &mut WinitGraphicsBackend<GlesRenderer>,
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

/// Relie les événements de la fenêtre au compositeur.
pub fn brancher(boucle: &EventLoop<'static, Kinesis>, evenements: WinitEventLoop) -> Result<()> {
    boucle
        .handle()
        .insert_source(evenements, |evenement, (), kinesis| match evenement {
            WinitEvent::Resized { size, scale_factor } => {
                let mode = Mode {
                    size,
                    refresh: 60_000,
                };
                kinesis.sortie.change_current_state(
                    Some(mode),
                    None,
                    Some(Scale::Fractional(scale_factor)),
                    None,
                );
                kinesis.sortie.set_preferred(mode);
                // Les cases suivent la taille de la vue : on reste sur la sienne.
                let origine = kinesis.plan().origine(kinesis.case);
                kinesis.camera[0].poser(origine.x, 0.0);
                kinesis.camera[1].poser(origine.y, 0.0);
                kinesis.redessiner();
            }
            WinitEvent::Input(evenement) => kinesis.entree(evenement),
            WinitEvent::Redraw => {
                if let Err(erreur) = kinesis.image() {
                    error!("image perdue : {erreur:#}");
                }
            }
            WinitEvent::CloseRequested => kinesis.arret.stop(),
            WinitEvent::Focus(_) => {}
        })
        .map_err(|erreur| erreur.error)?;
    Ok(())
}
