//! Sharing an image with another: the host session, or the screen.

use anyhow::{Result, ensure};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::egl::ffi::egl as ffi;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::utils::{Physical, Size};

/// Shares a texture out of this process.
pub fn export(
    moteur: &mut GlesRenderer,
    texture: &GlesTexture,
    taille: Size<i32, Physical>,
) -> Result<Dmabuf> {
    let affichage = moteur.egl_context().display().clone();
    let contexte = moteur.egl_context().get_context_handle();
    let brut = affichage.get_display_handle();
    let numero = texture.tex_id();
    // SAFETY: the texture lives in this context, made current by
    // `with_context`; the EGL image is only released after the export.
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
