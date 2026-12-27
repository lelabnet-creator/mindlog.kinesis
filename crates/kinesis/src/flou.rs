//! The blur behind the translucent windows (REN-1).
//!
//! Hyprland blurs what stands behind a translucent window with a dual
//! Kawase blur: the backdrop — what was drawn under the window, background,
//! layers and windows below — is copied into work buffers, prepared
//! (contrast, brightness), brought down and up `passes` times with the UV
//! scaling of `blur1.glsl` and `blur2.glsl` — the buffers keep the size of
//! the monitor, only the texture coordinates shrink and grow — and
//! finished (noise, brightness). The result is drawn under the window,
//! clipped to its box.
//!
//! Kinesis runs the same chain, with its own programs and the same
//! per-pass damage regions. The source is not a copy of the framebuffer:
//! it is the scene of what stands behind the window, drawn again — the
//! background shader, the layers under the windows, and the windows below —
//! which is what the backdrop scope of Hyprland captures. The chain lives
//! in two textures the size of the view, kept from one image to the next
//! and resized when the view changes; the pass that ends with the blurred
//! view hands its texture over as a rendering piece, and the slot refills
//! at the next image. Where Hyprland copies its framebuffer, Kinesis draws
//! its scene once more: more vertex work for the same pixels, and the
//! honest cost of the piecewise architecture — measured by the essais.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::element::TextureShaderElement;
use smithay::backend::renderer::gles::ffi;
use smithay::backend::renderer::gles::{
    GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Size, Transform};

use crate::reglages;
use crate::rendu::Element;

/// How many times the chain goes down and up at most: the clamp of Hyprland.
const PASSES_MAX: u32 = 8;

/// The programs and the textures of one chain of blur.
pub struct Passe {
    /// The contrast, and the brightness above one.
    pub prepare: GlesTexProgram,
    /// A pass of the way up: the zone read doubles.
    pub monte: GlesTexProgram,
    /// A pass of the way down: the zone read halves.
    pub descende: GlesTexProgram,
    /// The noise, and the brightness under one.
    pub fin: GlesTexProgram,
    /// What keeps the blurred view where a layer is opaque enough.
    pub masque: GlesTexProgram,
    /// The two textures of the ping-pong, the size of the view.
    tampons: std::cell::RefCell<Tampons>,
}

impl Passe {
    pub fn new(moteur: &mut GlesRenderer) -> Result<Self, GlesError> {
        let prepare = moteur.compile_custom_texture_shader(
            include_str!("../shaders/flou_prepare.frag"),
            &[
                UniformName::new("contraste", UniformType::_1f),
                UniformName::new("luminosite", UniformType::_1f),
            ],
        )?;
        let monte = moteur.compile_custom_texture_shader(
            include_str!("../shaders/flou_monte.frag"),
            &[
                UniformName::new("rayon", UniformType::_1f),
                UniformName::new("demi_pixel", UniformType::_2f),
                UniformName::new("passes", UniformType::_1i),
                UniformName::new("vibrance", UniformType::_1f),
                UniformName::new("vibrance_sombre", UniformType::_1f),
            ],
        )?;
        let descende = moteur.compile_custom_texture_shader(
            include_str!("../shaders/flou_descende.frag"),
            &[
                UniformName::new("rayon", UniformType::_1f),
                UniformName::new("demi_pixel", UniformType::_2f),
            ],
        )?;
        let fin = moteur.compile_custom_texture_shader(
            include_str!("../shaders/flou_fini.frag"),
            &[
                UniformName::new("bruit", UniformType::_1f),
                UniformName::new("luminosite", UniformType::_1f),
            ],
        )?;
        let masque = moteur.compile_custom_texture_shader(
            include_str!("../shaders/flou_masque.frag"),
            &[
                UniformName::new("couche", UniformType::_1i),
                UniformName::new("seuil", UniformType::_1f),
            ],
        )?;
        Ok(Self {
            masque,
            prepare,
            monte,
            descende,
            fin,
            tampons: std::cell::RefCell::default(),
        })
    }
}

/// The textures of the chain, kept from one image to the next: allocated at
/// the size of the view, and resized when the view changes.
#[derive(Default)]
struct Tampons {
    taille: Option<Size<i32, Buffer>>,
    jeu: [Option<GlesTexture>; 2],
    /// The layer whose opacity cuts the blurred view.
    couche: Option<GlesTexture>,
}

impl Tampons {
    /// The two textures of the chain, taken out of their slots: the passes
    /// own them while they run, and the caller puts back the one that does
    /// not become the blurred view. None, the allocation refused.
    fn textures(
        &mut self,
        taille: Size<i32, Buffer>,
        moteur: &mut GlesRenderer,
    ) -> Option<(GlesTexture, GlesTexture)> {
        if self.taille != Some(taille) {
            self.jeu = [None, None];
            self.couche = None;
            self.taille = Some(taille);
        }
        for creneau in &mut self.jeu {
            if creneau.is_none() {
                let tampon: GlesTexture = match moteur.create_buffer(Fourcc::Abgr8888, taille) {
                    Ok(tampon) => tampon,
                    Err(_) => continue,
                };
                // The passes read twice and half as large a zone as they
                // write: the coordinates leave 0..1, and must clamp instead
                // of repeating — the default of a bare texture — or the way
                // up would read the other side of the view.
                let nom = tampon.tex_id();
                let note = moteur.with_context(|gl| {
                    #[allow(unsafe_code)]
                    unsafe {
                        gl.BindTexture(ffi::TEXTURE_2D, nom);
                        gl.TexParameteri(
                            ffi::TEXTURE_2D,
                            ffi::TEXTURE_WRAP_S,
                            ffi::CLAMP_TO_EDGE as i32,
                        );
                        gl.TexParameteri(
                            ffi::TEXTURE_2D,
                            ffi::TEXTURE_WRAP_T,
                            ffi::CLAMP_TO_EDGE as i32,
                        );
                        gl.BindTexture(ffi::TEXTURE_2D, 0);
                    }
                });
                if note.is_err() {
                    continue;
                }
                *creneau = Some(tampon);
            }
        }
        Some((self.jeu[0].take()?, self.jeu[1].take()?))
    }
}

impl Tampons {
    /// The layer alone over nothing, the size of the view: its opacity is
    /// what the mask reads.
    fn layer_texture(
        &mut self,
        taille: Size<i32, Physical>,
        echelle: f64,
        elements: &[Element],
        moteur: &mut GlesRenderer,
    ) -> Option<GlesTexture> {
        let mut texture = match self.couche.take() {
            Some(texture) => texture,
            None => moteur
                .create_buffer(Fourcc::Abgr8888, Size::from((taille.w, taille.h)))
                .ok()?,
        };
        {
            let mut liee = moteur.bind(&mut texture).ok()?;
            OutputDamageTracker::new(taille, echelle, Transform::Normal)
                .render_output(moteur, &mut liee, 0, elements, Color32F::TRANSPARENT)
                .ok()?;
        }
        Some(texture)
    }
}

/// The blurred view for under one translucent window: the piece that draws
/// it, at the box of the window. None when the blur is off, the window is
/// opaque, or the chain could not run — the window then shows the plain
/// view through it, the way an unblurred one does.
///
/// `derriere` is what stands behind the windows on this view — the
/// background, and the layers under them — as the pieces the main pass
/// would draw. `boite` is the box of the window in pixels of the view, and
/// `alpha` the strength the blurred view carries: the fade of the window
/// when the blur ignores the opacity, the fade times the opacity when it
/// does not. `decoupe` cuts it to the corners of the window, by their radius
/// and their power. `masque`, a layer and an opacity: the blurred view
/// only stays where the layer is more opaque than that, the `ignore_alpha`
/// of its rule.
#[allow(clippy::too_many_arguments)]
pub(crate) fn piece(
    moteur: &mut GlesRenderer,
    passe: &Passe,
    flou: &reglages::Flou,
    (decoupe, rayon, puissance): (&GlesTexProgram, f32, f32),
    derriere: &[Element],
    masque: Option<(&[Element], f32)>,
    boite: Rectangle<i32, Physical>,
    plein: Size<i32, Physical>,
    echelle: f64,
    alpha: f32,
) -> Option<Element> {
    if !flou.actif || alpha <= 0.0 {
        return None;
    }
    let passes = flou.passes.clamp(1, PASSES_MAX);
    // How far the blur reaches beyond the box: the reach of all the passes
    // (the `dualKawaseDamageRadius` of Hyprland), which the chain processes
    // so the pixels beside the box read ones written this very image.
    let portee = 2 * flou.taille.max(1) as i32 * ((1i32 << passes) - 1) + flou.taille as i32 + 1;
    let taille_vue = Size::from((plein.w, plein.h));
    let tout = Rectangle::from_size(taille_vue);
    let zone = Rectangle::new(
        boite.loc - Point::from((portee, portee)),
        boite.size + Size::from((2 * portee, 2 * portee)),
    )
    .intersection(tout)?;
    if zone.size.w < 1 || zone.size.h < 1 {
        return None;
    }

    let mut tampons = passe.tampons.borrow_mut();
    let (premier, second) = tampons.textures(Size::from((plein.w, plein.h)), moteur)?;
    let mut textures = [Some(premier), Some(second)];
    let mut courant = 0usize;
    let couche = match masque {
        Some((elements, seuil)) => {
            let couche = tampons.layer_texture(taille_vue, echelle, elements, moteur)?;
            Some((couche, seuil))
        }
        None => None,
    };
    let resultat = (|| {
        // What stands behind, this very image, under the same view: the
        // whole of it, since the chain reads the zone and its neighbourhood.
        {
            let cible = textures[courant].as_mut()?;
            let mut liee = moteur.bind(cible).ok()?;
            let mut suivi = OutputDamageTracker::new(taille_vue, echelle, Transform::Normal);
            suivi
                .render_output(moteur, &mut liee, 0, derriere, VIDE)
                .ok()?;
        }

        // The prepare: the contrast, and the brightness above one. Identity
        // otherwise — like Hyprland, whose pass then changes nothing.
        if flou.contraste != 1.0 || flou.luminosite > 1.0 {
            passe_chaine(
                moteur,
                &mut textures,
                &mut courant,
                &passe.prepare,
                &[
                    Uniform::new("contraste", flou.contraste),
                    Uniform::new("luminosite", flou.luminosite),
                ],
                &[zone],
                taille_vue,
            )?;
        }

        // The way up: each pass reads twice as large a zone, and writes half
        // as large a one — the damage follows, the way Hyprland scales its
        // own per pass.
        let rayon = flou.taille as f32;
        for i in 1..=passes {
            let demi_pixel = [
                0.5 / (taille_vue.w as f32 / 2.0),
                0.5 / (taille_vue.h as f32 / 2.0),
            ];
            passe_chaine(
                moteur,
                &mut textures,
                &mut courant,
                &passe.monte,
                &[
                    Uniform::new("rayon", rayon),
                    Uniform::new("demi_pixel", demi_pixel),
                    Uniform::new("passes", passes as i32),
                    Uniform::new("vibrance", flou.vibrance),
                    Uniform::new("vibrance_sombre", flou.vibrance_sombre),
                ],
                &ecaille(&zone, i),
                taille_vue,
            )?;
        }

        // The way down: each pass reads half as large a zone, and writes one
        // twice as large, until the whole zone holds the blurred view again.
        for i in (0..passes).rev() {
            let demi_pixel = [
                0.5 / (taille_vue.w as f32 * 2.0),
                0.5 / (taille_vue.h as f32 * 2.0),
            ];
            passe_chaine(
                moteur,
                &mut textures,
                &mut courant,
                &passe.descende,
                &[
                    Uniform::new("rayon", rayon),
                    Uniform::new("demi_pixel", demi_pixel),
                ],
                &ecaille(&zone, i),
                taille_vue,
            )?;
        }

        // The finish: the noise, and the brightness under one. It draws the
        // box alone, like the last pass of Hyprland.
        if flou.bruit != 0.0 || flou.luminosite < 1.0 {
            passe_chaine(
                moteur,
                &mut textures,
                &mut courant,
                &passe.fin,
                &[
                    Uniform::new("bruit", flou.bruit),
                    Uniform::new("luminosite", flou.luminosite),
                ],
                &[boite.intersection(tout)?],
                taille_vue,
            )?;
        }
        if let Some((couche, seuil)) = &couche {
            let nom = couche.tex_id();
            moteur
                .with_context(|gl| {
                    // The second unit holds the layer; Smithay draws from
                    // the first one, and never touches this one.
                    #[allow(unsafe_code)]
                    unsafe {
                        gl.ActiveTexture(ffi::TEXTURE1);
                        gl.BindTexture(ffi::TEXTURE_2D, nom);
                        // Without mipmaps, the default filter would read an
                        // opaque black everywhere.
                        for filtre in [ffi::TEXTURE_MIN_FILTER, ffi::TEXTURE_MAG_FILTER] {
                            gl.TexParameteri(ffi::TEXTURE_2D, filtre, ffi::NEAREST as i32);
                        }
                        gl.ActiveTexture(ffi::TEXTURE0);
                    }
                })
                .ok()?;
            passe_chaine(
                moteur,
                &mut textures,
                &mut courant,
                &passe.masque,
                &[Uniform::new("couche", 1), Uniform::new("seuil", *seuil)],
                &[boite.intersection(tout)?],
                taille_vue,
            )?;
        }
        Some(())
    })()
    .is_some();

    if let Some((couche, _)) = couche {
        tampons.couche = Some(couche);
    }
    if !resultat {
        // Nothing of the chain shows: the textures go back, and the next
        // image starts from them again.
        tampons.jeu = [textures[courant].take(), textures[1 - courant].take()];
        return None;
    }
    // The blurred view leaves in its texture: the piece owns it, the slot
    // refills at the next image.
    let rendu = textures[courant].take();
    tampons.jeu = [textures[1 - courant].take(), None];
    let texture = rendu?;
    // The box of the window, from the blurred view: read where it stands,
    // drawn where it stands, at the scale one — `src` carries pixels, like
    // the cut of the corners does, and `size` the true logical size.
    let rendu =
        smithay::backend::renderer::element::texture::TextureRenderElement::from_texture_with_damage(
            smithay::backend::renderer::element::Id::new(),
            moteur.context_id(),
            boite.loc.to_f64(),
            texture,
            1,
            Transform::Normal,
            Some(alpha),
            Some(Rectangle::<f64, smithay::utils::Logical>::new(
                boite.loc.to_f64().to_logical(1.0),
                Size::<f64, smithay::utils::Logical>::from((boite.size.w as f64, boite.size.h as f64)),
            )),
            Some(Size::from((
                (f64::from(boite.size.w) / echelle).round() as i32,
                (f64::from(boite.size.h) / echelle).round() as i32,
            ))),
            None,
            smithay::backend::renderer::utils::DamageSnapshot::empty(),
            smithay::backend::renderer::element::Kind::Unspecified,
        );
    if rayon < 1.0 {
        return Some(Element::Flou(rendu));
    }
    Some(Element::Decore(TextureShaderElement::new(
        rendu,
        decoupe.clone(),
        vec![
            Uniform::new("taille", [boite.size.w as f32, boite.size.h as f32]),
            Uniform::new("texture_taille", [plein.w as f32, plein.h as f32]),
            Uniform::new("origine", [boite.loc.x as f32, boite.loc.y as f32]),
            Uniform::new("rayon", rayon),
            Uniform::new("puissance", puissance.clamp(1.0, 10.0)),
        ],
    )))
}

/// The region of a pass: the zone shrunk by the pass of its rank, about the
/// origin of the view — the reads of the pass never leave what its
/// neighbors wrote.
fn ecaille(zone: &Rectangle<i32, Physical>, rang: u32) -> Vec<Rectangle<i32, Physical>> {
    let fois = 1.0 / (1u32 << rang) as f64;
    vec![Rectangle::new(
        Point::new(
            (f64::from(zone.loc.x) * fois).floor() as i32,
            (f64::from(zone.loc.y) * fois).floor() as i32,
        ),
        Size::from((
            (f64::from(zone.size.w) * fois).ceil() as i32,
            (f64::from(zone.size.h) * fois).ceil() as i32,
        )),
    )]
}

/// One pass of the chain: `entree` drawn by `programme` into the other
/// texture, over `degats` — the region this pass writes, the way Hyprland
/// scissors each pass to its own scaled damage. The image ends before the
/// next pass binds the other texture.
#[allow(clippy::too_many_arguments)]
fn passe_chaine(
    moteur: &mut GlesRenderer,
    textures: &mut [Option<GlesTexture>; 2],
    courant: &mut usize,
    programme: &GlesTexProgram,
    uniforms: &[Uniform<'_>],
    degats: &[Rectangle<i32, Physical>],
    taille_vue: Size<i32, Physical>,
) -> Option<()> {
    let autre = 1 - *courant;
    let (gauche, droite) = textures.split_at_mut(1);
    let (entree, sortie) = if *courant == 0 {
        match (gauche[0].as_ref(), droite[0].as_mut()) {
            (Some(entree), Some(sortie)) => (entree, sortie),
            _ => return None,
        }
    } else {
        match (droite[0].as_ref(), gauche[0].as_mut()) {
            (Some(entree), Some(sortie)) => (entree, sortie),
            _ => return None,
        }
    };
    let mut liee = moteur.bind(sortie).ok()?;
    let mut image = moteur
        .render(&mut liee, taille_vue, Transform::Normal)
        .ok()?;
    // The pass blends over what it writes on: nothing must stay there of the
    // pass before, where this one writes a hole.
    image.clear(Color32F::TRANSPARENT, degats).ok()?;
    image
        .render_texture_from_to(
            entree,
            Rectangle::from_size(Size::<f64, Buffer>::from((
                taille_vue.w as f64,
                taille_vue.h as f64,
            ))),
            Rectangle::from_size(taille_vue),
            degats,
            &[],
            Transform::Normal,
            1.0,
            Some(programme),
            uniforms,
        )
        .ok()?;
    // The image ends here: the fence it returns is dropped — the next pass
    // binds the other texture, and the driver keeps the order.
    let _ = image.finish().ok()?;
    *courant = autre;
    Some(())
}

/// The clear color behind the scene, the one of the main pass.
use crate::rendu::VIDE;
