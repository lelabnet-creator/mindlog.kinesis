//! Le partage d'une image avec un autre : la session hôte, ou l'écran.

use anyhow::{Result, ensure};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::egl::ffi::egl as ffi;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::utils::{Physical, Size};

/// Partage une texture hors de ce processus.
pub fn exporter(
    moteur: &mut GlesRenderer,
    texture: &GlesTexture,
    taille: Size<i32, Physical>,
) -> Result<Dmabuf> {
    let affichage = moteur.egl_context().display().clone();
    let contexte = moteur.egl_context().get_context_handle();
    let brut = affichage.get_display_handle();
    let numero = texture.tex_id();
    // SAFETY: la texture vit dans ce contexte, rendu courant par
    // `with_context` ; l'image EGL n'est libérée qu'après l'export.
    #[allow(unsafe_code)]
    moteur.with_context(|_| unsafe {
        let image = ffi::CreateImageKHR(
            **brut,
            contexte,
            ffi::GL_TEXTURE_2D,
            numero as usize as *const _,
            std::ptr::null(),
        );
        ensure!(image != ffi::NO_IMAGE_KHR, "image EGL refusée");
        let partage = affichage.create_dmabuf_from_image(image, (taille.w, taille.h).into(), false);
        ffi::DestroyImageKHR(**brut, image);
        Ok(partage?)
    })?
}
