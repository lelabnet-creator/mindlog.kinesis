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
//! in two textures the size of the view, shared by all the blurs of the
//! views of this size.
//!
//! The blurred view itself is kept ([`Vue`]), the size of its box. What
//! stands behind is followed like an output is: as long as nothing of it
//! changes, nothing is drawn, and the bar of a still desktop costs nothing.
//! When something changes, the chain runs again over what the change reaches
//! alone.

use std::cell::RefCell;
use std::collections::HashMap;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
use smithay::backend::renderer::gles::ffi;
use smithay::backend::renderer::gles::{
    GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer, Texture as _};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Size, Transform};

use crate::memoire::{Lieu, Suite, Toile};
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
    /// The two textures of the ping-pong, for each size of view.
    tampons: RefCell<HashMap<(i32, i32), [GlesTexture; 2]>>,
    /// The blurred views, kept from one image to the next.
    vues: RefCell<HashMap<(Dessus, Lieu), Vue>>,
}

/// What a blurred view stands under.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Dessus {
    Fenetre(u64),
    Couche(ObjectId),
}

/// What a blurred view was made of, beside what stands behind it.
#[derive(Debug, Clone, PartialEq)]
struct Regard {
    boite: Rectangle<i32, Physical>,
    plein: Size<i32, Physical>,
    echelle: f64,
    flou: reglages::Flou,
    seuil: Option<f32>,
}

/// The blurred view under one window or one layer.
struct Vue {
    regard: Regard,
    /// What stands behind, followed over the whole view.
    derriere: OutputDamageTracker,
    /// The end of the chain, the size of the box.
    floue: GlesTexture,
    /// The layer alone, and the blurred view where it is opaque enough.
    masque: Option<(Toile, GlesTexture)>,
    suite: Suite,
    /// How many images of its output did without it.
    absences: u32,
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
            tampons: RefCell::default(),
            vues: RefCell::default(),
        })
    }

    /// Forgets the views that no longer show, and the textures of the chain
    /// once none is left.
    pub fn tidy(&self, reste: impl Fn(&Lieu, &mut u32) -> bool) {
        let mut vues = self.vues.borrow_mut();
        vues.retain(|(_, lieu), vue| reste(lieu, &mut vue.absences));
        let mut tampons = self.tampons.borrow_mut();
        tampons.retain(|&(l, h), _| {
            vues.values()
                .any(|vue| (vue.regard.plein.w, vue.regard.plein.h) == (l, h))
        });
    }
}

/// The two textures of a chain, the size of the view.
fn chain_textures(moteur: &mut GlesRenderer, taille: (i32, i32)) -> Option<[GlesTexture; 2]> {
    let mut texture = || {
        let tampon: GlesTexture = moteur.create_buffer(Fourcc::Abgr8888, taille.into()).ok()?;
        // The passes read twice and half as large a zone as they write: the
        // coordinates leave 0..1, and must clamp instead of repeating — the
        // default of a bare texture — or the way up would read the other
        // side of the view.
        let nom = tampon.tex_id();
        let note = moteur.with_context(|gl| {
            #[allow(unsafe_code)]
            unsafe {
                gl.BindTexture(ffi::TEXTURE_2D, nom);
                for sens in [ffi::TEXTURE_WRAP_S, ffi::TEXTURE_WRAP_T] {
                    gl.TexParameteri(ffi::TEXTURE_2D, sens, ffi::CLAMP_TO_EDGE as i32);
                }
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            }
        });
        note.ok().map(|()| tampon)
    };
    Some([texture()?, texture()?])
}

impl Vue {
    fn new(moteur: &mut GlesRenderer, regard: Regard) -> Option<Self> {
        let taille = regard.boite.size;
        let mut texture = || {
            moteur
                .create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())
                .ok()
        };
        let floue = texture()?;
        let masque = match regard.seuil {
            Some(_) => {
                let visible = texture()?;
                Some((Toile::new(moteur, taille, regard.echelle)?, visible))
            }
            None => None,
        };
        Some(Self {
            derriere: OutputDamageTracker::new(regard.plein, regard.echelle, Transform::Normal),
            regard,
            floue,
            masque,
            suite: Suite::new(),
            absences: 0,
        })
    }

    /// The texture that shows.
    fn texture(&self) -> &GlesTexture {
        self.masque
            .as_ref()
            .map_or(&self.floue, |(_, visible)| visible)
    }

    /// Follows what stands behind, and the layer over it. Nothing is drawn
    /// where nothing changed.
    fn follow(
        &mut self,
        moteur: &mut GlesRenderer,
        passe: &Passe,
        derriere: &[Element],
        couche: &[Element],
    ) -> Option<()> {
        let boite = self.regard.boite;
        let portee = reach(&self.regard.flou);
        let (degats, _) = self.derriere.damage_output(1, derriere).ok()?;
        // Each change blurs its light as far as the chain reaches.
        let atteinte = degats
            .into_iter()
            .flatten()
            .filter_map(|change| widened(*change, portee).intersection(boite))
            .reduce(Rectangle::merge)
            .filter(|zone| !zone.is_empty());
        if let Some(zone) = atteinte {
            self.blur(moteur, passe, derriere, zone, portee)?;
        }
        let atteinte = atteinte.map(|zone| Rectangle::new(zone.loc - boite.loc, zone.size));
        let (Some((toile, visible)), Some(seuil)) = (&mut self.masque, self.regard.seuil) else {
            self.suite.repainted(atteinte);
            return Some(());
        };
        let couche: Vec<_> = couche
            .iter()
            .map(|piece| {
                let vers = Point::from((-boite.loc.x, -boite.loc.y));
                RelocateRenderElement::from_element(piece, vers, Relocate::Relative)
            })
            .collect();
        let mut places = toile.paint(moteur, &couche)?;
        places.extend(atteinte);
        if places.is_empty() {
            return Some(());
        }
        let nom = toile.texture.tex_id();
        moteur
            .with_context(|gl| {
                // The second unit holds the layer; Smithay draws from the
                // first one, and never touches this one.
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
        // One blend after the other over the same pixel would count twice.
        let places = Rectangle::subtract_rects_many(
            [Rectangle::from_size(boite.size)],
            Rectangle::subtract_rects_many([Rectangle::from_size(boite.size)], places),
        );
        draw_texture(
            moteur,
            &self.floue,
            visible,
            boite.size,
            &passe.masque,
            &[Uniform::new("couche", 1), Uniform::new("seuil", seuil)],
            &places,
        )?;
        self.suite.repainted(places);
        Some(())
    }

    /// Runs the chain again for this zone of the view.
    fn blur(
        &mut self,
        moteur: &mut GlesRenderer,
        passe: &Passe,
        derriere: &[Element],
        voulue: Rectangle<i32, Physical>,
        portee: i32,
    ) -> Option<()> {
        let Regard {
            boite,
            plein,
            echelle,
            flou,
            ..
        } = &self.regard;
        let tout = Rectangle::from_size(*plein);
        // The chain processes the reach of all its passes around the zone, so
        // the pixels beside it read ones written this very image.
        let zone = widened(voulue, portee).intersection(tout)?;
        let mut tampons = passe.tampons.borrow_mut();
        let cle = (plein.w, plein.h);
        let textures = match tampons.entry(cle) {
            std::collections::hash_map::Entry::Occupied(place) => place.into_mut(),
            std::collections::hash_map::Entry::Vacant(place) => {
                place.insert(chain_textures(moteur, cle)?)
            }
        };
        let mut courant = 0usize;
        // What stands behind, this very image, under the same view. The first
        // pass reads a little around the zone it is given.
        {
            let lue = widened(zone, 2 * flou.taille.max(1) as i32 + 2).intersection(tout)?;
            let mut liee = moteur.bind(&mut textures[courant]).ok()?;
            let mut image = moteur.render(&mut liee, *plein, Transform::Normal).ok()?;
            image.clear(VIDE.into(), &[lue]).ok()?;
            draw_render_elements::<GlesRenderer, _, _>(&mut image, *echelle, derriere, &[lue])
                .ok()?;
            let _ = image.finish().ok()?;
        }
        let mut suivante = |programme: &GlesTexProgram, uniforms: &[Uniform<'_>], places: &[_]| {
            let [premier, second] = &mut *textures;
            let (entree, sortie) = if courant == 0 {
                (&*premier, second)
            } else {
                (&*second, premier)
            };
            courant = 1 - courant;
            draw_texture(moteur, entree, sortie, *plein, programme, uniforms, places)
        };

        // The prepare: the contrast, and the brightness above one. Identity
        // otherwise — like Hyprland, whose pass then changes nothing.
        if flou.contraste != 1.0 || flou.luminosite > 1.0 {
            let uniforms = [
                Uniform::new("contraste", flou.contraste),
                Uniform::new("luminosite", flou.luminosite),
            ];
            suivante(&passe.prepare, &uniforms, &[zone])?;
        }
        // The way up: each pass reads twice as large a zone, and writes half
        // as large a one — the damage follows, the way Hyprland scales its
        // own per pass.
        let passes = flou.passes.clamp(1, PASSES_MAX);
        let rayon = flou.taille as f32;
        let (largeur, hauteur) = (plein.w as f32, plein.h as f32);
        for i in 1..=passes {
            let demi_pixel = [0.5 / (largeur / 2.0), 0.5 / (hauteur / 2.0)];
            let uniforms = [
                Uniform::new("rayon", rayon),
                Uniform::new("demi_pixel", demi_pixel),
                Uniform::new("passes", passes as i32),
                Uniform::new("vibrance", flou.vibrance),
                Uniform::new("vibrance_sombre", flou.vibrance_sombre),
            ];
            suivante(&passe.monte, &uniforms, &[ecaille(&zone, i)])?;
        }
        // The way down: each pass reads half as large a zone, and writes one
        // twice as large, until the whole zone holds the blurred view again.
        for i in (0..passes).rev() {
            let demi_pixel = [0.5 / (largeur * 2.0), 0.5 / (hauteur * 2.0)];
            let uniforms = [
                Uniform::new("rayon", rayon),
                Uniform::new("demi_pixel", demi_pixel),
            ];
            suivante(&passe.descende, &uniforms, &[ecaille(&zone, i)])?;
        }
        // The finish: the noise, and the brightness under one. It draws what
        // was asked alone, like the last pass of Hyprland.
        if flou.bruit != 0.0 || flou.luminosite < 1.0 {
            let uniforms = [
                Uniform::new("bruit", flou.bruit),
                Uniform::new("luminosite", flou.luminosite),
            ];
            suivante(&passe.fin, &uniforms, &[voulue])?;
        }
        // Out of the chain, into the texture of the box.
        let vers = Rectangle::new(voulue.loc - boite.loc, voulue.size);
        let mut liee = moteur.bind(&mut self.floue).ok()?;
        let taille = boite.size;
        let mut image = moteur.render(&mut liee, taille, Transform::Normal).ok()?;
        image.clear(Color32F::TRANSPARENT, &[vers]).ok()?;
        image
            .render_texture_from_to(
                &textures[courant],
                Rectangle::<f64, Buffer>::new(
                    (f64::from(voulue.loc.x), f64::from(voulue.loc.y)).into(),
                    (f64::from(voulue.size.w), f64::from(voulue.size.h)).into(),
                ),
                vers,
                &[Rectangle::from_size(vers.size)],
                &[],
                Transform::Normal,
                1.0,
                None,
                &[],
            )
            .ok()?;
        let _ = image.finish().ok()?;
        Some(())
    }
}

/// How far a pixel spreads through all the passes: the
/// `dualKawaseDamageRadius` of Hyprland.
fn reach(flou: &reglages::Flou) -> i32 {
    let passes = flou.passes.clamp(1, PASSES_MAX);
    2 * flou.taille.max(1) as i32 * ((1i32 << passes) - 1) + flou.taille as i32 + 1
}

fn widened(rect: Rectangle<i32, Physical>, marge: i32) -> Rectangle<i32, Physical> {
    Rectangle::new(
        rect.loc - Point::from((marge, marge)),
        rect.size + Size::from((2 * marge, 2 * marge)),
    )
}

/// The blurred view for under one translucent window: the piece that draws
/// it, at the box of the window. None when the blur is off, the window is
/// opaque, or the chain could not run — the window then shows the plain
/// view through it, the way an unblurred one does.
///
/// `dessus` says what it stands under, and where: its view is kept for the
/// next image. Without it, the view is made for this image alone.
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
    dessus: Option<(Dessus, Lieu)>,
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
    let vue = boite.intersection(Rectangle::from_size(plein))?;
    if vue.is_empty() {
        return None;
    }
    let regard = Regard {
        boite: vue,
        plein,
        echelle,
        flou: flou.clone(),
        seuil: masque.map(|(_, seuil)| seuil),
    };
    let gardee = dessus
        .as_ref()
        .and_then(|cle| passe.vues.borrow_mut().remove(cle));
    let mut une = match gardee.filter(|une| une.regard == regard) {
        Some(une) => une,
        None => Vue::new(moteur, regard)?,
    };
    // Failed halfway, it is worth nothing: the next image starts over.
    let couche = masque.map_or(&[][..], |(couche, _)| couche);
    une.follow(moteur, passe, derriere, couche)?;
    let coin = boite.loc - vue.loc;
    let decoupe = (rayon >= 1.0).then(|| {
        let uniforms = vec![
            Uniform::new("taille", [boite.size.w as f32, boite.size.h as f32]),
            Uniform::new("texture_taille", [vue.size.w as f32, vue.size.h as f32]),
            Uniform::new("origine", [coin.x as f32, coin.y as f32]),
            Uniform::new("rayon", rayon),
            Uniform::new("puissance", puissance.clamp(1.0, 10.0)),
        ];
        (decoupe.clone(), uniforms)
    });
    let texture = une.texture().clone();
    let piece = une.suite.show(&texture, vue, alpha, decoupe, Vec::new());
    if let Some(cle) = dessus {
        une.absences = 0;
        passe.vues.borrow_mut().insert(cle, une);
    }
    Some(Element::Calque(piece))
}

/// The region of a pass: the zone shrunk by the pass of its rank, about the
/// origin of the view — the reads of the pass never leave what its
/// neighbors wrote.
fn ecaille(zone: &Rectangle<i32, Physical>, rang: u32) -> Rectangle<i32, Physical> {
    let fois = 1.0 / (1u32 << rang) as f64;
    Rectangle::new(
        Point::new(
            (f64::from(zone.loc.x) * fois).floor() as i32,
            (f64::from(zone.loc.y) * fois).floor() as i32,
        ),
        Size::from((
            (f64::from(zone.size.w) * fois).ceil() as i32,
            (f64::from(zone.size.h) * fois).ceil() as i32,
        )),
    )
}

/// One pass: `entree` drawn by `programme` into another texture of the same
/// size, over `places` — the region this pass writes, the way Hyprland
/// scissors each pass to its own scaled damage. The image ends before the
/// next pass binds the other texture.
fn draw_texture(
    moteur: &mut GlesRenderer,
    entree: &GlesTexture,
    sortie: &mut GlesTexture,
    taille: Size<i32, Physical>,
    programme: &GlesTexProgram,
    uniforms: &[Uniform<'_>],
    places: &[Rectangle<i32, Physical>],
) -> Option<()> {
    let mut liee = moteur.bind(sortie).ok()?;
    let mut image = moteur.render(&mut liee, taille, Transform::Normal).ok()?;
    // The pass blends over what it writes on: nothing must stay there of the
    // pass before, where this one writes a hole.
    image.clear(Color32F::TRANSPARENT, places).ok()?;
    image
        .render_texture_from_to(
            entree,
            Rectangle::from_size(entree.size().to_f64()),
            Rectangle::from_size(taille),
            places,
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
    Some(())
}

/// The clear color behind the scene, the one of the main pass.
use crate::rendu::VIDE;
