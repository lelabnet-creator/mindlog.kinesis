//! Rendering: the background, the windows, the capture.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use kinesis_core::Plan;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::gles::element::{PixelShaderElement, TextureShaderElement};
use smithay::backend::renderer::gles::{
    GlesRenderer, GlesTarget, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::desktop::{Space, Window};
use smithay::utils::{
    Buffer as Tampon, Logical, Physical, Point, Rectangle, Scale, Size, Transform,
};

use crate::annonce::{self, Annonce};
use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie, visible_windows};
use crate::{curseur, reglages};
use smithay::desktop::LayerSurface as Couche;
use smithay::wayland::session_lock::LockSurface;
use tracing::info;

/// What is seen if the background ever fails.
pub(crate) const VIDE: [f32; 4] = [0.05, 0.06, 0.07, 1.0];

/// What is seen while the session is locked: a plain black, which hides the
/// whole desktop — also the one of a lock whose client died, when no surface
/// of the lock is left to show.
const NOIR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub(crate) Element<=GlesRenderer>;
    Menu=WaylandSurfaceRenderElement<GlesRenderer>,
    Fenetre=CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    Bordure=SolidColorRenderElement,
    Fond=PixelShaderElement,
    /// The quads of the decor (REN-1): a shadow, a border ring.
    Ombre=crate::decor::Quad,
    /// The contents of a window, with its corners cut.
    Decore=TextureShaderElement,
    /// A texture drawn as it is: the blurred view under a translucent
    /// window, or the whole of a window while it opens (REN-1).
    Flou=TextureRenderElement<GlesTexture>,
    Curseur=curseur::Element,
    Annonce=MemoryRenderBufferRenderElement<GlesRenderer>,
}

/// The background of the space, drawn by a shader tied to the plane.
pub struct Fond {
    element: PixelShaderElement,
    dessine: Option<(Point<i32, Physical>, Size<i32, Logical>)>,
}

impl Fond {
    pub fn new(moteur: &mut GlesRenderer) -> Result<Self> {
        let programme = moteur
            .compile_custom_pixel_shader(
                include_str!("../shaders/fond.frag"),
                &[
                    UniformName::new("camera", UniformType::_2f),
                    UniformName::new("echelle", UniformType::_1f),
                    UniformName::new("pas", UniformType::_2f),
                    UniformName::new("cadre", UniformType::_2f),
                    UniformName::new("haut", UniformType::_3f),
                    UniformName::new("bas", UniformType::_3f),
                    UniformName::new("lointains", UniformType::_3f),
                    UniformName::new("proches", UniformType::_3f),
                    UniformName::new("contour_couleur", UniformType::_3f),
                    UniformName::new("contour_force", UniformType::_1f),
                    UniformName::new("parallaxe", UniformType::_1f),
                ],
            )
            .context("shader du fond")?;
        let element = PixelShaderElement::new(
            programme,
            Rectangle::default(),
            None,
            1.0,
            vec![],
            Kind::Unspecified,
        );
        Ok(Self {
            element,
            dessine: None,
        })
    }

    /// Has the background redrawn at the next image.
    pub fn invalidate(&mut self) {
        self.dessine = None;
    }

    /// Follows the view. The element is only touched if it moved: without
    /// this, every typed letter would redraw the whole background.
    fn follow(
        &mut self,
        vue: Point<i32, Physical>,
        taille: Size<i32, Logical>,
        echelle: f64,
        plan: Plan,
        teintes: &reglages::Fond,
    ) {
        if self.dessine == Some((vue, taille)) {
            return;
        }
        self.dessine = Some((vue, taille));
        let cadre = [plan.largeur as f32, plan.hauteur as f32];
        let ecart = plan.ecart as f32;
        let vue = vue.to_f64().to_logical(echelle);
        let entier = Rectangle::from_size(taille);
        self.element.resize(entier, Some(vec![entier]));
        self.element.update_uniforms(vec![
            Uniform::new("camera", [vue.x as f32, vue.y as f32]),
            Uniform::new("echelle", echelle as f32),
            Uniform::new("pas", [cadre[0] + ecart, cadre[1] + ecart]),
            Uniform::new("cadre", cadre),
            Uniform::new("haut", teintes.haut.0),
            Uniform::new("bas", teintes.bas.0),
            Uniform::new("lointains", teintes.points_lointains.0),
            Uniform::new("proches", teintes.points_proches.0),
            Uniform::new("contour_couleur", teintes.contour.0),
            Uniform::new("contour_force", teintes.force_contour),
            Uniform::new("parallaxe", teintes.parallaxe),
        ]);
    }
}

impl Kinesis {
    /// Aligns the main view and its background on the camera.
    fn frame_main(&mut self) {
        let vue = self.view().to_i32_round();
        self.espace.map_output(&self.sorties[0].poignee, vue);
        let (largeur, echelle) = (self.surface.size().w, self.scale());
        if let Some(annonce) = self.annonce.as_mut().or(self.avis.as_mut()) {
            annonce.render(largeur, echelle);
        }
    }

    /// Stands this output at its place of the plane, and its background at
    /// its own view.
    fn frame_output(&mut self, rang: usize) {
        let une = &self.sorties[rang];
        let poignee = une.poignee.clone();
        let echelle = une.echelle();
        let vue = self.camera_of(rang);
        let origine = vue.to_f64().to_logical(echelle).to_i32_round();
        self.espace.map_output(&poignee, origine);
        let plan = self.monde.plan();
        let teintes = &self.configuration.reglages.fond;
        self.fond[rang].follow(vue, une.vue(), echelle, plan, teintes);
    }

    /// Renders and shows an image: one per output, each one from its own
    /// view, into its own buffer. An output with one fullscreen window
    /// covering it whole skips the drawing: the screen reads the window's
    /// own buffer (AFF-4), and the counters of compositions freeze.
    pub fn render_frame(&mut self) -> Result<()> {
        let en_route = self.advance();
        if self.monde.has_pinned() {
            self.place();
        }
        self.frame_main();
        let couches = self.layers();
        // The damage of each output, for the captures waiting on it.
        let mut dommages: Vec<Option<Vec<Rectangle<i32, Physical>>>> =
            vec![None; self.sorties.len()];

        for rang in 0..self.sorties.len() {
            self.frame_output(rang);
            let principale = rang == 0;
            let echelle = self.sorties[rang].echelle();
            let vue = self.camera_of(rang);
            // AFF-4: the one window that could take this output whole.
            let candidat = self.candidat_direct(rang);
            self.rendus[rang].candidat = candidat.is_some();
            // The cursor this output would draw: a flip may only go direct
            // when the screen already carries this very cursor — the last
            // composed frame put it there.
            let signature = if principale {
                self.curseur.as_ref().and_then(|c| c.signature(echelle))
            } else {
                None
            };
            // The session first: the screen may read the client's buffer as
            // is, and Kinesis draws nothing.
            let mut direct = false;
            if let Some(candidat) = &candidat
                && let crate::direct::Lisible::Ecran(partage) = &candidat.lisible
                && let Some(ecran) = self.surface.screen()
                && ecran.curseur_montre() == signature
            {
                match ecran.flip_direct(&partage.dmabuf, partage.garder.clone()) {
                    Ok(()) => {
                        direct = true;
                        self.rendus[rang].directs += 1;
                        // The client committed: its whole image is the
                        // damage a capture waiting on this output waits for.
                        dommages[rang] =
                            Some(vec![Rectangle::from_size(self.sorties[rang].tampon())]);
                    }
                    // Said once per buffer: the refusal is remembered, and
                    // the card will refuse it again.
                    Err(erreur) => info!("affichage direct refusé : {erreur:#} ; composition"),
                }
            }
            if direct {
                continue;
            }
            // The whole image every time: the real session (DRM) will hold
            // the age of its buffers.
            let scene = Scene {
                espace: &self.espace,
                fenetres: &self.fenetres,
                fond: &self.fond[rang],
                habillage: self.habillage.as_ref(),
                decor: &self.configuration.reglages.decor,
                animations: &self.configuration.reglages.animations,
                annonce: if principale {
                    self.annonce
                        .as_ref()
                        .or(self.avis.as_ref())
                        .and_then(Annonce::drawing)
                } else {
                    None
                },
                couches: if principale {
                    couches.clone()
                } else {
                    Vec::new()
                },
                verrouille: self.verrouille,
                surfaces_verrou: &self.surfaces_verrou,
                plein: Rectangle::from_size(self.sorties[rang].tampon()),
                vue,
                echelle,
            };
            // AFF-4, in memory: the bench has no display engine, and the
            // honest analogue of the direct path is presenting the window's
            // own image as the whole output, without composing the scene.
            let present = candidat.is_some() && self.surface.en_memoire();
            let numero = candidat.as_ref().map(|c| c.numero);
            let place_direct = candidat.as_ref().map(|c| c.place);
            let suivi = &mut self.sorties[rang].degats;
            let curseur = &mut self.curseur;
            let change = self.surface.draw(rang, |moteur, tampon| {
                let elements = match (
                    present,
                    numero.and_then(|numero| self.fenetres.iter().find(|f| f.numero == numero)),
                ) {
                    (true, Some(suivie)) => {
                        let Some(place) = place_direct else {
                            return Ok(None);
                        };
                        crate::direct::fenetre_elements(moteur, suivie, place, vue, echelle)
                    }
                    _ => {
                        let mut elements = scene.elements(moteur);
                        if principale && let Some(curseur) = curseur {
                            let dessus = curseur.elements(moteur, echelle)?;
                            elements.splice(0..0, dessus.into_iter().map(Element::from));
                        }
                        elements
                    }
                };
                let rendu = suivi
                    .render_output(moteur, tampon, 0, &elements, VIDE)
                    .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
                dommages[rang] = rendu.damage.cloned();
                Ok(rendu.damage.is_some().then_some(rendu.sync))
            })?;
            if change {
                if present {
                    self.rendus[rang].directs += 1;
                } else {
                    self.rendus[rang].composees += 1;
                    self.images += 1;
                    // The screen now carries this cursor. A frame composed
                    // only to bring it there is followed by one that puts
                    // the direct path back (AFF-4).
                    if let Some(ecran) = self.surface.screen() {
                        let avant = ecran.curseur_montre();
                        ecran.note_curseur(signature);
                        if candidat.is_some() && signature != avant {
                            self.redraw();
                        }
                    }
                }
            }
        }
        // A capture waiting for damage is served by the very image that
        // brought it: the damage is real, the copy is the image of then.
        for (rang, dommage) in dommages.iter().enumerate() {
            if let Some(dommage) = dommage {
                self.serve_waiting_captures(rang, dommage);
            }
        }

        let temps = self.demarrage.elapsed();
        for une in &self.sorties {
            let poignee = une.poignee.clone();
            for fenetre in self.espace.elements() {
                fenetre.send_frame(&poignee, temps, Some(Duration::ZERO), |_, _| {
                    Some(poignee.clone())
                });
            }
        }
        for (couche, _, _) in &couches {
            let poignee = self.sorties[0].poignee.clone();
            couche.send_frame(&poignee, temps, Some(Duration::ZERO), |_, _| {
                Some(poignee.clone())
            });
        }
        if en_route {
            self.redraw();
        } else {
            self.refresh_pointer_focus();
        }
        self.publish_view();
        Ok(())
    }

    /// Writes the view as a PNG. Rendered apart, outside of the host window:
    /// the capture works even when the latter is hidden.
    pub fn capture(&mut self, fichier: &Path) -> Result<()> {
        self.capture_of(0, fichier)
    }

    /// Writes what this output shows as a PNG. Turned, the image has the
    /// turned dimensions.
    pub fn capture_of(&mut self, rang: usize, fichier: &Path) -> Result<()> {
        let (taille, pixels) = self.capture_pixels(rang, false)?;
        write_png(fichier, taille.w as u32, taille.h as u32, pixels)
    }

    /// The pixels of what this output shows, rendered apart, outside of the
    /// host window: the capture works even when the latter is hidden. RGBA,
    /// in the order of the buffer, at the size of the buffer. The cursor is
    /// composited onto the image when asked, the way a screencopy does.
    pub fn capture_pixels(
        &mut self,
        rang: usize,
        curseur: bool,
    ) -> Result<(Size<i32, Tampon>, Vec<u8>)> {
        if self.advance() {
            self.redraw();
        }
        if rang == 0 {
            self.frame_main();
        }
        self.frame_output(rang);
        // The pieces that a method would borrow `self` for, computed while
        // nothing else is borrowed: the scene takes the fields apart.
        let vue = self.camera_of(rang);
        let couches = if rang == 0 { self.layers() } else { Vec::new() };
        let annonce = if rang == 0 {
            self.annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(Annonce::drawing)
        } else {
            None
        };
        let une = &self.sorties[rang];
        let (taille, echelle, transform) = (une.tampon(), une.echelle(), une.transform());
        let scene = Scene::de_capture(
            &self.espace,
            &self.fenetres,
            &self.fond[rang],
            self.habillage.as_ref(),
            &self.configuration.reglages.decor,
            &self.configuration.reglages.animations,
            annonce,
            couches,
            self.verrouille,
            &self.surfaces_verrou,
            taille,
            vue,
            echelle,
        );
        let moteur = self.surface.renderer();
        let mut texture: GlesTexture =
            moteur.create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())?;
        let pixels = {
            let mut tampon = moteur.bind(&mut texture)?;
            let dessine = curseur.then_some(self.curseur.as_mut()).flatten();
            rendre_capture(
                &scene,
                dessine,
                rang,
                taille,
                echelle,
                transform,
                moteur,
                &mut tampon,
            )?;
            let copie = moteur.copy_framebuffer(
                &tampon,
                Rectangle::from_size((taille.w, taille.h).into()),
                Fourcc::Abgr8888,
            )?;
            moteur.map_texture(&copie)?.to_vec()
        };
        Ok((Size::<i32, Tampon>::from((taille.w, taille.h)), pixels))
    }
}

/// What there is to draw, seen from here.
pub(crate) struct Scene<'a> {
    espace: &'a Space<Window>,
    fenetres: &'a [Suivie],
    fond: &'a Fond,
    /// The programs of the decor, and its settings (REN-1). None, the
    /// programs refused to compile: the plain path for every window.
    habillage: Option<&'a crate::decor::Habillage>,
    decor: &'a reglages::Decor,
    /// The declared animations (REN-1): the opening of the windows.
    animations: &'a reglages::Animations,
    annonce: Option<&'a annonce::Dessin>,
    /// The desktop layers, fixed in front of the view.
    couches: Vec<(Couche, u8, Rectangle<i32, Logical>)>,
    /// True while the session is locked: the lock's surfaces cover
    /// everything, or the plain black of a lock whose client is gone.
    verrouille: bool,
    surfaces_verrou: &'a [LockSurface],
    /// The whole image, where the black of the lock is laid.
    plein: Rectangle<i32, Physical>,
    vue: Point<i32, Physical>,
    echelle: f64,
}

impl<'a> Scene<'a> {
    /// The scene of what an output shows, as a capture sees it: the whole
    /// image of its buffer. The fields come apart from the state, the way
    /// the caller borrows them, so that the renderer and the cursor stay
    /// free to be borrowed while the scene lives.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn de_capture(
        espace: &'a Space<Window>,
        fenetres: &'a [Suivie],
        fond: &'a Fond,
        habillage: Option<&'a crate::decor::Habillage>,
        decor: &'a reglages::Decor,
        animations: &'a reglages::Animations,
        annonce: Option<&'a annonce::Dessin>,
        couches: Vec<(Couche, u8, Rectangle<i32, Logical>)>,
        verrouille: bool,
        surfaces_verrou: &'a [LockSurface],
        taille: Size<i32, Physical>,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> Self {
        Self {
            espace,
            fenetres,
            fond,
            habillage,
            decor,
            animations,
            annonce,
            couches,
            verrouille,
            surfaces_verrou,
            plein: Rectangle::from_size(taille),
            vue,
            echelle,
        }
    }
}

impl Scene<'_> {
    /// What composes the image, from the closest to the farthest.
    fn elements(&self, moteur: &mut GlesRenderer) -> Vec<Element> {
        let mut elements = Vec::new();
        if self.verrouille {
            // The lock hides the whole session: its surfaces on top, and
            // below them the plain black — so that nothing of the desktop,
            // not even through a transparent lock surface, may show. A lock
            // whose client is gone has no living surface left: black only.
            for surface in self
                .surfaces_verrou
                .iter()
                .filter(|surface| surface.alive())
            {
                elements.extend(render_elements_from_surface_tree::<_, Element>(
                    moteur,
                    surface.wl_surface(),
                    Point::<i32, Physical>::from((0, 0)),
                    Scale::from(self.echelle),
                    1.0,
                    Kind::Unspecified,
                ));
            }
            elements.push(Element::from(SolidColorRenderElement::new(
                Id::new(),
                self.plein,
                CommitCounter::default(),
                NOIR,
                Kind::Unspecified,
            )));
            return elements;
        }
        if let Some((dessin, place)) = self.annonce
            && let Ok(annonce) = MemoryRenderBufferRenderElement::from_buffer(
                moteur,
                place.to_f64(),
                dessin,
                None,
                None,
                None,
                Kind::Unspecified,
            )
        {
            elements.push(Element::Annonce(annonce));
        }
        // The top layers (bar, dock, menus) go above the windows; the bottom
        // ones (background, screensaver) below, the way Hyprland does. The
        // list goes from the foreground to the background: a layer is fixed on
        // the screen, without the offset of the view.
        for (couche, _, place) in self.couches.iter().filter(|(_, niveau, _)| *niveau >= 2) {
            self.layer_elements(moteur, couche, place, &mut elements);
        }
        // The windows, from the highest to the lowest: each one is told what
        // stands under it, for the blur that shows them through (REN-1).
        let visibles: Vec<_> = visible_windows(self.espace, self.fenetres).collect();
        for (rang, (suivie, place)) in visibles.iter().enumerate() {
            self.window_elements(moteur, suivie, *place, &visibles[rang + 1..], &mut elements);
        }
        for (couche, _, place) in self.couches.iter().filter(|(_, niveau, _)| *niveau < 2) {
            self.layer_elements(moteur, couche, place, &mut elements);
        }
        elements.push(Element::from(self.fond.element.clone()));
        elements
    }

    /// A layer as rendering elements, fixed on the screen: without the offset
    /// of the view.
    fn layer_elements(
        &self,
        moteur: &mut GlesRenderer,
        couche: &Couche,
        place: &Rectangle<i32, Logical>,
        elements: &mut Vec<Element>,
    ) {
        elements.extend(render_elements_from_surface_tree::<_, Element>(
            moteur,
            couche.wl_surface(),
            place
                .loc
                .to_physical_precise_round(Scale::from(self.echelle)),
            Scale::from(self.echelle),
            1.0,
            Kind::Unspecified,
        ));
    }

    fn window_elements(
        &self,
        moteur: &mut GlesRenderer,
        suivie: &Suivie,
        place: Place,
        dessous: &[(&Suivie, Place)],
        elements: &mut Vec<Element>,
    ) {
        // A window whose opening still runs is drawn apart: the whole of it
        // at its goal, again at the box of the instant (REN-1).
        let maintenant = std::time::Instant::now();
        let recit = crate::animations::ouverture(self.animations);
        let animee = recit
            .as_ref()
            .zip(suivie.apparue)
            .and_then(|(recit, depuis)| {
                crate::decor::en_ouverture(
                    &place,
                    crate::animations::pas(depuis, recit, maintenant),
                    recit,
                    self.vue,
                    self.echelle,
                )
            });
        let mut pieces = match animee {
            Some(animee) => crate::decor::fenetre_en_ouverture(
                moteur,
                self.habillage,
                self.decor,
                suivie,
                place,
                self.vue,
                self.echelle,
                animee,
            ),
            None => crate::decor::fenetre_decoree(
                moteur,
                self.habillage,
                self.decor,
                suivie,
                place,
                self.vue,
                self.echelle,
            ),
        }
        .unwrap_or_else(|| {
            // A dressed window brings its own shadow, its corners and its
            // ring (REN-1); the others stay on the plain path.
            crate::direct::fenetre_elements(moteur, suivie, place, self.vue, self.echelle)
        });
        // The blurred view for under the window, when the blur is on and the
        // window lets it show through: over its shadow, under its contents.
        let pointe = animee.map_or(1.0, |animee| animee.pointe);
        if self.decor.flou.actif && suivie.opacite < 1.0 {
            let boite = animee.map_or_else(
                || crate::direct::rect_ecran(&place, self.vue, self.echelle),
                |animee| animee.boite,
            );
            if let Some(couvert) = self.flou_sous(moteur, suivie, boite, dessous, pointe)
                && !pieces.is_empty()
            {
                // The shadow, drawn last in the list, stands first in the
                // draw: the blur goes in front of it, behind the rest.
                let rang = pieces.len()
                    - pieces
                        .iter()
                        .rev()
                        .take_while(|piece| matches!(piece, Element::Ombre(_)))
                        .count();
                pieces.insert(rang, couvert);
            }
        }
        elements.extend(pieces);
    }

    /// The pieces of a window, as the scene draws it when nothing of the
    /// blur concerns it: its own decor, or the plain path.
    fn pieces_simples(
        &self,
        moteur: &mut GlesRenderer,
        suivie: &Suivie,
        place: Place,
    ) -> Vec<Element> {
        crate::decor::fenetre_decoree(
            moteur,
            self.habillage,
            self.decor,
            suivie,
            place,
            self.vue,
            self.echelle,
        )
        .unwrap_or_else(|| {
            crate::direct::fenetre_elements(moteur, suivie, place, self.vue, self.echelle)
        })
    }

    /// The blurred view for under this window: what stands behind it — the
    /// background, the layers under the windows, and the windows below —
    /// drawn again this very image, blurred, at the box of the window
    /// (REN-1).
    fn flou_sous(
        &self,
        moteur: &mut GlesRenderer,
        suivie: &Suivie,
        boite: Rectangle<i32, Physical>,
        dessous: &[(&Suivie, Place)],
        pointe: f32,
    ) -> Option<Element> {
        let habillage = self.habillage?;
        let flou = &self.decor.flou;
        // The strength of the blurred view: the fade of the opening when the
        // blur ignores the opacity of the window, the fade times the opacity
        // when it does not — the `blurA` of Hyprland.
        let alpha = if flou.ignore_opacite {
            pointe
        } else {
            suivie.opacite * pointe
        };
        // What stands behind, in the order of the scene — from the closest
        // to the farthest, so the painter that follows the list backwards
        // draws the background first and the windows below over it. The
        // windows below are what the backdrop scope of Hyprland captures;
        // the new optimizations tell the tiled windows apart — they take
        // the precomputed blur of the background alone, the floating ones
        // the live blur of everything under them.
        let mut derriere = Vec::new();
        let live = !flou.nouvelles_optimisations || suivie.will_float();
        if live {
            for (autre, place_autre) in dessous {
                derriere.extend(self.pieces_simples(moteur, autre, *place_autre));
            }
        }
        for (couche, _, lieu) in self.couches.iter().filter(|(_, niveau, _)| *niveau < 2) {
            self.layer_elements(moteur, couche, lieu, &mut derriere);
        }
        derriere.push(Element::from(self.fond.element.clone()));
        crate::flou::piece(
            moteur,
            &habillage.flou,
            flou,
            &derriere,
            boite,
            self.plein.size,
            self.echelle,
            alpha,
        )
    }
}

/// Renders a capture scene into a target already bound: the whole image of
/// the buffer, with the cursor composited on top when asked. The target may
/// be our own texture as well as a buffer handed over by a capture client.
/// The scene and the renderer come borrowed apart from the state: nothing
/// of the state may be reached through them here.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rendre_capture(
    scene: &Scene<'_>,
    curseur: Option<&mut curseur::Curseur>,
    rang: usize,
    taille: Size<i32, Physical>,
    echelle: f64,
    transform: Transform,
    moteur: &mut GlesRenderer,
    tampon: &mut GlesTarget<'_>,
) -> Result<()> {
    let mut elements = scene.elements(moteur);
    if rang == 0
        && let Some(curseur) = curseur
    {
        let dessus = curseur.elements(moteur, echelle)?;
        elements.splice(0..0, dessus.into_iter().map(Element::from));
    }
    let mut suivi = OutputDamageTracker::new(taille, echelle, transform);
    suivi
        .render_output(moteur, tampon, 0, &elements, VIDE)
        .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
    Ok(())
}

fn write_png(fichier: &Path, largeur: u32, hauteur: u32, mut pixels: Vec<u8>) -> Result<()> {
    // The screen is opaque: the transparency of the buffer makes no sense here.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let sortie =
        File::create(fichier).with_context(|| format!("création de {}", fichier.display()))?;
    let mut image = png::Encoder::new(BufWriter::new(sortie), largeur, hauteur);
    image.set_color(png::ColorType::Rgba);
    image.set_depth(png::BitDepth::Eight);
    image.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
