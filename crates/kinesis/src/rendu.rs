//! Rendering: the background, the windows, the capture.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::moteur::{Cible, Moteur, Texture};
use crate::moteur::{Peinte, Peinture};
use crate::nuance;
use crate::traces::Traces;
use anyhow::{Context, Result, anyhow};
use kinesis_core::{Fenetre as Numero, Plan};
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
use smithay::backend::renderer::gles::{Uniform, UniformName, UniformType};
use smithay::backend::renderer::utils::{CommitCounter, DamageSnapshot};
use smithay::backend::renderer::{
    Bind, Color32F, ExportMem, Offscreen, Renderer as _, TextureFilter,
};
use smithay::desktop::PopupManager;
use smithay::desktop::utils::send_frames_surface_tree;
use smithay::desktop::{Space, Window};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback;
use smithay::reexports::wayland_server::Resource as _;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{
    Buffer as Tampon, Clock, Logical, Monotonic, Physical, Point, Rectangle, Scale, Size, Transform,
};
use smithay::wayland::seat::WaylandFocus as _;

use crate::annonce::{self, Annonce};
use crate::couches::CoucheMontree;
use crate::departs::{Depart, Plan as PlanDepart, paint, surface_veil};
use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie, visible_windows};
use crate::flou::Dessus;
use crate::memoire::{self, Lieu, Usage};
use crate::regles::Cm;
use crate::veille::Veilleuse;
use crate::{curseur, reglages};
use kinesis_core::Plein;
use smithay::reexports::wayland_protocols::wp::content_type::v1::server::wp_content_type_v1;
use smithay::wayland::commit_timing::CommitTimerBarrierStateUserData;
use smithay::wayland::compositor::{CompositorHandler, with_states};
use smithay::wayland::content_type::ContentTypeSurfaceCachedState;
use smithay::wayland::fifo::FifoBarrierCachedState;
use smithay::wayland::presentation::{PresentationFeedbackCachedState, Refresh};
use tracing::{error, info};

/// True when this window commits as game or video content (`AFF-5`): what
/// its client owns up to by `wp_content_type_v1`, the way Hyprland's
/// `getContentType` reads it for the vrr mode 3.
fn contenu_vrr(suivie: &Suivie) -> bool {
    suivie.surface().is_some_and(|surface| {
        with_states(surface.as_ref(), |etats| {
            matches!(
                etats
                    .cached_state
                    .get::<ContentTypeSurfaceCachedState>()
                    .current()
                    .content_type(),
                wp_content_type_v1::Type::Game | wp_content_type_v1::Type::Video
            )
        })
    })
}

/// The HDR image this window claims (AFF-6): what its client declared by
/// the color-management protocol, the image description of its surface
/// telling the transfer function and the colorimetry of its content. None
/// can be claimed at the pinned smithay revision — it serves no
/// color-management, so no client can set an image description; when a
/// smithay revision serves it, this reads the surface's
/// `wp_image_description` and says whether it carries a HDR transfer
/// function. PARITE.md carries the gap.
fn image_hdr(_suivie: &Suivie) -> Option<bool> {
    None
}

/// What is seen if the background ever fails.
pub(crate) const VIDE: [f32; 4] = [0.05, 0.06, 0.07, 1.0];

/// What is seen while the session is locked: a plain black, which hides the
/// whole desktop — also the one of a lock whose client died, when no surface
/// of the lock is left to show.
const NOIR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub(crate) Element<=Moteur>;
    Menu=WaylandSurfaceRenderElement<Moteur>,
    Fenetre=CropRenderElement<WaylandSurfaceRenderElement<Moteur>>,
    Bordure=SolidColorRenderElement,
    Fond=Peinture,
    /// The quads of the decor (REN-1): a shadow, a border ring.
    Ombre=crate::decor::Quad,
    /// The contents of a window, with its corners cut.
    Decore=Peinte,
    /// A texture drawn as it is: the blurred view under a translucent
    /// window, or the whole of a window while it opens (REN-1).
    Flou=TextureRenderElement<Texture>,
    /// A texture kept from one image to the next.
    Calque=crate::memoire::Calque,
    Curseur=curseur::Element,
    Annonce=MemoryRenderBufferRenderElement<Moteur>,
}

/// Where a background was drawn from: the corner, the size, the scale, and
/// whether it outlines the screens.
type Regard = (Point<i32, Physical>, Size<i32, Logical>, f64, bool);

/// The background of the space, drawn by a shader tied to the plane.
pub struct Fond {
    element: Peinture,
    dessine: Option<Regard>,
}

impl Fond {
    pub fn new(moteur: &mut Moteur) -> Result<Self> {
        let programme = moteur
            .pixel_program(&nuance!(
                "fond",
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
                ]
            ))
            .context("shader du fond")?;
        let element = Peinture::new(programme);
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
        (plan, contours): (Plan, bool),
        teintes: &reglages::Fond,
        parallaxe: f32,
    ) {
        let regard = Some((vue, taille, echelle, contours));
        if self.dessine == regard {
            return;
        }
        self.dessine = regard;
        let cadre = [plan.largeur as f32, plan.hauteur as f32];
        let ecart = plan.ecart as f32;
        let vue = vue.to_f64().to_logical(echelle);
        self.element.resize(Rectangle::from_size(taille));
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
            Uniform::new(
                "contour_force",
                if contours { teintes.force_contour } else { 0.0 },
            ),
            Uniform::new("parallaxe", parallaxe),
        ]);
    }
}

impl Kinesis {
    /// Aligns the main view and its background on the camera.
    fn frame_main(&mut self) {
        let vue = self.view().to_i32_round();
        self.espace.map_output(&self.sorties[0].poignee, vue);
        let (largeur, echelle) = (self.sorties[0].vue_pixels().w, self.scale());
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
        // A plane without an edge has no screens to outline.
        let contours = !self.monde.is_boundless(self.screen_on(rang));
        let plan = (self.monde.plan(), contours);
        let reglages = &self.configuration.reglages;
        let (teintes, parallaxe) = (&reglages.fond, reglages.parallax());
        let recul = self.stepped_back(rang);
        let (vue, echelle) = recul.map_or((vue, echelle), |recul| recul.fond);
        let une = &self.sorties[rang];
        self.fond[rang].follow(vue, une.vue(), echelle, plan, teintes, parallaxe);
    }

    /// Renders and shows an image: one per output, each one from its own
    /// view, into its own buffer. An output with one fullscreen window
    /// covering it whole skips the drawing: the screen reads the window's
    /// own buffer (AFF-4), and the counters of compositions freeze.
    ///
    /// Only these outputs draw: the others wait for their scan.
    pub fn render_frame(&mut self, rangs: &[usize]) -> Result<()> {
        let en_route = self.advance();
        if self.monde.has_pinned() || (en_route && self.carried().is_some()) {
            self.place();
        }
        self.frame_main();
        let sous = self.mouse_output();
        let candidats = self.candidates();
        // The damage of each output, for the captures waiting on it.
        let mut dommages: Vec<Option<Vec<Rectangle<i32, Physical>>>> =
            vec![None; self.sorties.len()];
        // The outputs an image left for, one bit each.
        let mut partis = 0u32;

        for &rang in rangs {
            self.frame_output(rang);
            let principale = rang == 0;
            let echelle = self.sorties[rang].echelle();
            let vue = self.camera_of(rang);
            // The lens of the accessibility stands (A11Y-1): the whole view
            // is magnified about the pointer — or drawn again smaller, at
            // the dezoom (DRI-2) — and the screen may read nothing but that
            // image — no window goes as it is.
            let sous_souris = rang == sous;
            let loupe = sous_souris && self.zoom.actif();
            let recul = self.stepped_back(rang);
            let zoome = loupe || recul.is_some();
            let taille_vue = self.sorties[rang].vue_pixels();
            let recadrage = loupe.then(|| self.recadrage_zoom(taille_vue));
            if zoome {
                // A magnified frame is damaged whole: the lens moved, or the
                // clients moved under it, and the crop changes what every
                // pixel shows. Hyprland damages its zoomed frames whole too.
                self.sorties[rang].degats =
                    OutputDamageTracker::from_output(&self.sorties[rang].poignee);
            }
            // AFF-4: the one window that could take this output whole. A
            // color table the drawing applies asks for a drawing (QUO-27).
            let teinte = self.rendus[rang].teinte.is_some();
            let candidat = self.candidat_direct(rang).filter(|_| !teinte);
            self.rendus[rang].candidat = candidat.is_some();
            // AFF-5: what the decision asks of this output — the variable
            // refresh rate from the rules and the settings, the asynchronous
            // flip of the whole-screening window. In a session the vrr rides
            // the next frame; at the bench, without a screen, only the wish
            // is said.
            let vrr = self.vrr_voulu(self.sorties[rang].rang);
            self.rendus[rang].vrr_voulu = vrr;
            self.rendus[rang].vrr_arme = match self.surface.screen(rang) {
                Some(ecran) => ecran.regler_vrr(vrr),
                None => false,
            };
            // AFF-6: what the decision asks of this output beside the vrr —
            // the HDR metadata from the cm rule of the screen, the bit
            // depth of the image from its bitdepth rule. In a session the
            // metadata rides the screen where its connector takes it, and
            // the image goes to ten bits where the display engine takes
            // them; at the bench, without a screen, only the wish is said.
            let hdr = self.hdr_voulu(self.sorties[rang].rang);
            self.rendus[rang].hdr_voulu = hdr;
            self.rendus[rang].hdr_arme = match self.surface.screen(rang) {
                Some(ecran) => ecran.regler_hdr(hdr),
                None => false,
            };
            let dix_bits = self.dix_bits_voulu(self.sorties[rang].rang);
            self.rendus[rang].dix_bits_voulu = dix_bits;
            match self.surface.screen(rang) {
                Some(ecran) => {
                    ecran.regler_profondeur(dix_bits);
                    self.rendus[rang].profondeur = ecran.profondeur();
                }
                None => {
                    self.rendus[rang].profondeur = 8;
                    if let Some(hote) = self.surface.host() {
                        hote.demander_profondeur(dix_bits);
                    }
                }
            }
            let dechirure = candidat
                .as_ref()
                .is_some_and(|candidat| self.dechirure_voulue(candidat.numero));
            // The cursor this output would draw: a flip may only go direct
            // when the screen already carries this very cursor — the last
            // composed frame put it there.
            let signature = if sous_souris {
                self.curseur.as_ref().and_then(|c| c.signature(echelle))
            } else {
                None
            };
            // The session first: the screen may read the client's buffer as
            // is, and Kinesis draws nothing.
            let mut direct = false;
            if !zoome
                && let Some(candidat) = &candidat
                && let crate::direct::Lisible::Ecran(partage) = &candidat.lisible
                && let Some(ecran) = self.surface.screen(rang)
                && ecran.curseur_montre() == signature
            {
                match ecran.flip_direct(&partage.dmabuf, partage.garder.clone(), dechirure) {
                    Ok(async_flip) => {
                        direct = true;
                        partis |= 1 << rang;
                        self.rendus[rang].directs += 1;
                        // The frame left from the client's buffer, torn or
                        // not: the decision of the instant is what the
                        // state says.
                        self.rendus[rang].dechirure = async_flip;
                        // The client committed: its whole image is the
                        // damage a capture waiting on this output waits for.
                        dommages[rang] =
                            Some(vec![Rectangle::from_size(self.sorties[rang].vue_pixels())]);
                    }
                    // Said once per buffer: the refusal is remembered, and
                    // the card will refuse it again.
                    Err(erreur) => info!("affichage direct refusé : {erreur:#} ; composition"),
                }
            }
            if direct {
                continue;
            }
            // AFF-5, in memory: the honest analogue of the asynchronous
            // flip is the decision alone, the bench has no display engine
            // to ask the rhythm of.
            self.rendus[rang].dechirure = dechirure && self.surface.en_memoire();
            let traces = self.traces(rang, recul.as_ref());
            let scene = Scene {
                espace: &self.espace,
                fenetres: &self.fenetres,
                veilleuses: &self.veilleuses,
                departs: self
                    .departs
                    .iter()
                    .filter(|d| d.shows_on(self.sorties[rang].rang))
                    .collect(),
                fond: &self.fond[rang],
                lieu: Lieu {
                    sortie: self.sorties[rang].rang,
                    usage: Usage::Ecran,
                },
                habillage: self.habillage.as_ref(),
                decor: recul
                    .as_ref()
                    .map_or(&self.configuration.reglages.decor, |recul| &recul.decor),
                recul: recul.as_ref(),
                animations: &self.configuration.reglages.animations,
                annonce: if principale {
                    self.annonce
                        .as_ref()
                        .or(self.avis.as_ref())
                        .and_then(Annonce::drawing)
                } else {
                    None
                },
                traces: &traces,
                couches: self.layers_of(rang),
                candidats: candidats.clone(),
                verrouille: self.verrouille,
                surface_verrou: self.lock_surface_of(rang),
                plein: Rectangle::from_size(taille_vue),
                vue,
                echelle,
            };
            // AFF-4, in memory: the bench has no display engine, and the
            // honest analogue of the direct path is presenting the window's
            // own image as the whole output, without composing the scene.
            let present = candidat.is_some() && self.surface.en_memoire() && !zoome;
            let transform = self.sorties[rang].transform();
            let numero = candidat.as_ref().map(|c| c.numero);
            let place_direct = candidat.as_ref().map(|c| c.place);
            let suivi = &mut self.sorties[rang].degats;
            let curseur = &mut self.curseur;
            let mut peindre = |moteur: &mut Moteur, tampon: &mut Cible<'_>, age| {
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
                        if let Some(recadrage) = recadrage {
                            // The magnified view: the scene and its cursor
                            // into a texture, the square of the lens over
                            // the whole screen (A11Y-1).
                            crate::zoom::elements_grossis(
                                moteur,
                                &scene,
                                curseur.as_mut(),
                                taille_vue,
                                echelle,
                                recadrage,
                            )?
                        } else {
                            let mut elements = scene.elements(moteur);
                            if sous_souris && let Some(curseur) = curseur {
                                let dessus = curseur.elements(moteur, echelle)?;
                                elements.splice(0..0, dessus.into_iter().map(Element::from));
                            }
                            elements
                        }
                    }
                };
                // The lens shows the pixels of the view, not a blend of
                // their neighbours: nearest sampling, on both senses — the
                // stretch above one, and the shrinking of the dezoom, where
                // a blend would smear two pixels of the view into one (the
                // point of a magnifier for low vision, at 200 % one source
                // pixel becomes exactly four; at 50 % two share one pixel
                // of the screen and one is taken whole) (A11Y-1, DRI-2).
                // Hyprland blends by default and says `zoom_disable_aa` for
                // this; Kinesis takes the pixels as its default, and holds
                // no setting for the blend yet (PAR-1 will keep the écart).
                let loupe = recadrage.is_some();
                if loupe {
                    moteur.upscale_filter(TextureFilter::Nearest)?;
                    moteur.downscale_filter(TextureFilter::Nearest)?;
                }
                let rendu = suivi
                    .render_output(moteur, tampon, age, &elements, VIDE)
                    .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
                if loupe {
                    moteur.upscale_filter(TextureFilter::Linear)?;
                    moteur.downscale_filter(TextureFilter::Linear)?;
                }
                dommages[rang] = rendu.damage.cloned();
                let fini = rendu.damage.is_some().then_some(rendu.sync);
                if let Some(dossier) = checked_images()
                    && let Some(habillage) = scene.habillage
                    && !present
                    && !loupe
                {
                    habillage.without_memory(|| {
                        let mut neufs = scene.elements(moteur);
                        if sous_souris && let Some(curseur) = curseur.as_mut() {
                            let dessus = curseur.elements(moteur, echelle)?;
                            neufs.splice(0..0, dessus.into_iter().map(Element::from));
                        }
                        check_image(
                            moteur,
                            tampon,
                            &neufs,
                            (taille_vue, echelle, transform),
                            dossier,
                        )
                    })?;
                }
                Ok(fini)
            };
            let teinte = self.rendus[rang].teinte.as_mut();
            let change = self.surface.draw(rang, |moteur, tampon, age| match teinte {
                Some(teinte) => teinte.through(moteur, tampon, peindre),
                None => peindre(moteur, tampon, age),
            });
            // A screen that fails does not take the others with it.
            let change = match change {
                Ok(change) => change,
                Err(erreur) => {
                    error!(rang, "image perdue : {erreur:#}");
                    continue;
                }
            };
            if change {
                partis |= 1 << rang;
                if present {
                    self.rendus[rang].directs += 1;
                } else {
                    self.rendus[rang].composees += 1;
                    self.images += 1;
                    // The screen now carries this cursor. A frame composed
                    // only to bring it there is followed by one that puts
                    // the direct path back (AFF-4).
                    if let Some(ecran) = self.surface.screen(rang) {
                        let avant = ecran.curseur_montre();
                        ecran.note_curseur(signature);
                        if candidat.is_some() && signature != avant {
                            self.redraw_on(1 << rang);
                        }
                    }
                }
            }
        }
        if let Some(habillage) = &self.habillage {
            for &rang in rangs {
                habillage.tidy(self.sorties[rang].rang);
            }
        }
        // A capture waiting for damage is served by the very image that
        // brought it: the damage is real, the copy is the image of then.
        for (rang, dommage) in dommages.iter().enumerate() {
            if let Some(dommage) = dommage {
                self.serve_waiting_captures(rang, dommage);
            }
        }

        // Only a scan sets the rhythm of an image that left. An output that had
        // nothing to show has none: its clients wait for the time of one, or
        // two that answer each other would run without end.
        let rangs: Vec<usize> = rangs
            .iter()
            .copied()
            .filter(|&rang| self.has_its_turn(rang, partis & 1 << rang != 0))
            .collect();
        let rangs = &rangs[..];
        let temps = self.demarrage.elapsed();
        // PRO-3: the committing clients learn what their frame became. An
        // update that was held for a fifo barrier or a commit timestamp and
        // just applied counts as new: it redraws.
        let delivres = self.tell_committing_clients(rangs);
        let a_delivrer = !delivres.is_empty();
        let affichage = self.affichage.clone();
        for client in delivres {
            let etat = self.client_compositor_state(&client);
            etat.blocker_cleared(self, &affichage);
        }
        // A client follows the rhythm of its own screen. One that nobody sees
        // draws for nothing: it goes on, but once a second.
        let mut caches = false;
        for &rang in rangs {
            let leur_tour = self.rendus[rang].tour_des_caches;
            let poignee = self.sorties[rang].poignee.clone();
            for fenetre in self.espace.elements() {
                if self.rank_shown(fenetre).is_some_and(|sien| sien != rang) {
                    continue;
                }
                let suivie = self.fenetres.iter().find(|une| une.fenetre == *fenetre);
                if !leur_tour && suivie.is_some_and(|une| self.is_hidden(une)) {
                    caches = true;
                    continue;
                }
                fenetre.send_frame(&poignee, temps, Some(Duration::ZERO), |_, _| {
                    Some(poignee.clone())
                });
            }
        }
        for &rang in rangs {
            let poignee = self.sorties[rang].poignee.clone();
            let leur_tour = std::mem::take(&mut self.rendus[rang].tour_des_caches);
            if self.verrouille && !leur_tour {
                caches = true;
                continue;
            }
            for couche in smithay::desktop::layer_map_for_output(&poignee).layers() {
                couche.send_frame(&poignee, temps, Some(Duration::ZERO), |_, _| {
                    Some(poignee.clone())
                });
            }
        }
        // The lock draws its next images like anyone: without its turn, the
        // password would be read but never shown (QUO-3).
        // So does the candidate window.
        let verrou = self.surfaces_verrou.iter().filter(|s| s.alive());
        let candidats = self.candidates().map(|(surface, _)| surface);
        let surfaces = verrou.map(|s| s.wl_surface().clone()).chain(candidats);
        for surface in surfaces.filter(|_| !rangs.is_empty()) {
            let poignee = self.sorties[0].poignee.clone();
            send_frames_surface_tree(&surface, &poignee, temps, Some(Duration::ZERO), |_, _| {
                Some(poignee.clone())
            });
        }
        if caches {
            self.wait_for_hidden();
        }
        if a_delivrer {
            self.redraw_on(rangs.iter().fold(0, |bits, rang| bits | 1 << rang));
        }
        if en_route {
            // What moves asks for one image a scan; where it does not show,
            // for one look at the time of a scan.
            for rang in 0..self.sorties.len().min(32) {
                if partis & 1 << rang != 0 || self.surface.en_memoire() {
                    self.redraw_on(1 << rang);
                } else {
                    self.redraw_later(rang, self.scan_time(rang));
                }
            }
        }
        if !en_route && !a_delivrer {
            self.refresh_pointer_focus();
        }
        self.publish_view();
        Ok(())
    }

    /// True for a window no image shows: under the lock or a full screen, or
    /// out of all the views. Not when in doubt: one on its way, another view
    /// of the plane, a menu that goes beyond, or a client that records it.
    pub(crate) fn is_hidden(&self, suivie: &Suivie) -> bool {
        let Some(place) = suivie
            .place
            .filter(|_| !self.captures.shares_window(suivie.numero))
        else {
            return false;
        };
        if self.verrouille || place.cachee || place.masquee {
            return true;
        }
        let ailleurs = |rang| self.stepped_back(rang).is_some();
        let menu = |surface: &WlSurface| PopupManager::popups_for_surface(surface).next().is_some();
        if suivie.en_route
            || suivie.is_elsewhere()
            || self.zoom.actif()
            || (0..self.sorties.len()).any(ailleurs)
            || suivie.surface().is_some_and(|surface| menu(&surface))
        {
            return false;
        }
        (0..self.sorties.len()).all(|rang| {
            let une = &self.sorties[rang];
            let boite = crate::direct::rect_ecran(&place, self.camera_of(rang), une.echelle());
            !boite.overlaps(Rectangle::from_size(une.vue_pixels()))
        })
    }

    /// Gives their turn to the clients nobody sees, in a second: without any,
    /// some would stop for good.
    pub(crate) fn wait_for_hidden(&mut self) {
        if std::mem::replace(&mut self.caches_attendus, true) {
            return;
        }
        let minuterie = Timer::from_duration(Duration::from_secs(1));
        let posee = self.boucle.insert_source(minuterie, |_, (), kinesis| {
            kinesis.caches_attendus = false;
            for rendus in &mut kinesis.rendus {
                rendus.tour_des_caches = true;
            }
            kinesis.redraw();
            TimeoutAction::Drop
        });
        self.caches_attendus = posee.is_ok();
    }

    /// The time between two scans of this output.
    fn scan_time(&self, rang: usize) -> Duration {
        let cadence = f64::from(self.surface.refresh_rate(rang).max(1000));
        Duration::from_secs_f64(1000.0 / cadence)
    }

    /// True if the clients of this output may draw their next image: one left
    /// for the screen, or the time of a scan went by without any. Otherwise it
    /// comes back at that time.
    fn has_its_turn(&mut self, rang: usize, partie: bool) -> bool {
        let maintenant = Instant::now();
        let rappel = &mut self.rendus[rang].rappel;
        let ecoule = rappel.map(|avant| maintenant - avant);
        let duree = self.scan_time(rang);
        // In memory, the timer of the images is the scan.
        let reste = ecoule.and_then(|ecoule| duree.mul_f32(0.9).checked_sub(ecoule));
        match reste.filter(|_| !partie && !self.surface.en_memoire()) {
            Some(reste) => {
                self.redraw_later(rang, reste);
                false
            }
            None => {
                self.rendus[rang].rappel = Some(maintenant);
                true
            }
        }
    }

    /// Asks for an image of this output, in this time. One wait at a time.
    fn redraw_later(&mut self, rang: usize, attente: Duration) {
        if std::mem::replace(&mut self.rendus[rang].plus_tard, true) {
            return;
        }
        let sortie = self.sorties[rang].rang;
        let minuterie = Timer::from_duration(attente);
        let posee = self.boucle.insert_source(minuterie, move |_, (), kinesis| {
            if let Some(rang) = kinesis.sorties.iter().position(|une| une.rang == sortie) {
                kinesis.rendus[rang].plus_tard = false;
                kinesis.redraw_on(1 << rang);
            }
            TimeoutAction::Drop
        });
        if posee.is_err() {
            self.rendus[rang].plus_tard = false;
            self.redraw_on(1 << rang);
        }
    }

    /// The variable refresh rate the decision asks of this screen (AFF-5),
    /// Hyprland's `ensureVRR`: the rule of the screen wins over the global
    /// setting; `0` never asks, `1` always asks — unless the fullscreen
    /// window of the screen says no — and `2` or `3` on a fullscreen
    /// window alone, in game or video content for the third.
    fn vrr_voulu(&self, numero: u32) -> bool {
        match self.vrr_mode(numero) {
            0 => false,
            1 => self
                .entiere(numero)
                .is_none_or(|suivie| !suivie.jugement.sans_vrr),
            _ => match self.entiere(numero) {
                Some(suivie) => {
                    !suivie.jugement.sans_vrr && (self.vrr_mode(numero) != 3 || contenu_vrr(suivie))
                }
                None => false,
            },
        }
    }

    /// The vrr mode this screen runs at: the rule of its monitor (`hl.monitor`,
    /// AFF-2) wins, then the rule of the screen, then the global setting; and
    /// `-1` in a rule is Hyprland's “unset” — the setting alone says.
    fn vrr_mode(&self, numero: u32) -> i8 {
        let commun = self.configuration.reglages.affichage.vrr.min(3) as i8;
        let vu = self.screen_view(numero);
        self.regle_moniteur(numero)
            .and_then(|regle| regle.vrr)
            .or_else(|| {
                self.configuration
                    .regles
                    .vrr_of(&vu)
                    .filter(|&mode| mode >= 0)
            })
            .unwrap_or(commun)
    }

    /// The HDR the decision asks of this screen (AFF-6), Hyprland's
    /// `configuredHDR`: the `cm` rule of the screen saying `hdr` or
    /// `hdredid`. The `render.cm_auto_hdr` part — a fullscreen window whose
    /// client claims an HDR image — waits for the claim the color-management
    /// protocol would carry, which no client can make at the pinned smithay
    /// revision: the hook stands in `image_hdr`, and PARITE.md carries the
    /// gap.
    fn hdr_voulu(&self, numero: u32) -> bool {
        let par_regle = self.cm_mode(numero).is_some_and(|mode| mode.is_hdr());
        par_regle
            || (self.configuration.reglages.affichage.auto_hdr != 0
                && self
                    .entiere(numero)
                    .is_some_and(|suivie| image_hdr(suivie) == Some(true)))
    }

    /// The rule of the configuration for this output (AFF-2): `hl.monitor`
    /// named it, or names none and this one reads the fallback. The rank is
    /// the one of the outputs, the way the decisions walk them.
    fn regle_moniteur(&self, rang: u32) -> Option<&crate::hl::RegleMoniteur> {
        let nom = self.sortie_de_rang(rang).map(crate::sortie::Sortie::nom)?;
        self.configuration.regle_moniteur(&nom)
    }

    /// The color mode this screen runs at (AFF-6), Hyprland's monitor rule
    /// `cm`: the rule of its monitor first, then the rule of the screen;
    /// `auto` — the behavior without any rule — says nothing.
    fn cm_mode(&self, numero: u32) -> Option<Cm> {
        if let Some(mode) = self.regle_moniteur(numero).and_then(|regle| regle.couleur)
            && mode != Cm::Auto
        {
            return Some(mode);
        }
        let vu = self.screen_view(numero);
        self.configuration
            .regles
            .cm_of(&vu)
            .filter(|mode| *mode != Cm::Auto)
    }

    /// True when the decision asks ten bits per channel of this screen
    /// (AFF-6), Hyprland's `bitdepth = 10`: the rule of its monitor
    /// (`hl.monitor`) first, then the rule of the screen.
    fn dix_bits_voulu(&self, numero: u32) -> bool {
        if let Some(dix) = self.regle_moniteur(numero).and_then(|regle| regle.dix_bits) {
            return dix;
        }
        let vu = self.screen_view(numero);
        self.configuration.regles.dix_bits_of(&vu) == Some(true)
    }

    /// The window that takes this screen whole (AFF-5): the fullscreen one
    /// the screen keeps, the way Hyprland reads the vrr off it. A window
    /// only maximized is not one.
    fn entiere(&self, numero: u32) -> Option<&Suivie> {
        let (fenetre, plein) = self.monde.screen(numero)?.fullscreen()?;
        (plein == Plein::Entier)
            .then(|| self.fenetres.iter().find(|f| f.numero == fenetre))
            .flatten()
    }

    /// The asynchronous flip the whole-screening window may ask for
    /// (AFF-5): the settings allow tearing first — without the master
    /// switch, every frame waits for its scan, whatever the clients say —
    /// and then the window wants it. The `immediate` rule wins over the
    /// wish its client laid by `tearing-control`, the way Hyprland's
    /// `canBeTorn` reads it.
    fn dechirure_voulue(&self, numero: kinesis_core::Fenetre) -> bool {
        if !self.configuration.reglages.affichage.tearing_autorise {
            return false;
        }
        let Some(suivie) = self.fenetres.iter().find(|f| f.numero == numero) else {
            return false;
        };
        match suivie.jugement.immediat {
            Some(oui) => oui,
            None => suivie
                .surface()
                .is_some_and(|surface| crate::tearing::wants_async(surface.as_ref())),
        }
    }

    /// The side of a shown frame the committing clients read (PRO-3): the
    /// fifo barrier of the update just presented signals, so a client that
    /// held its next update for it may go on; the commit timers whose
    /// deadline is past release, so the update they held applies; the
    /// presentation feedbacks carry when the frame reached the screen, at
    /// which rhythm, and the count of the frame. The time speaks the
    /// monotonic clock, counted from the start of Kinesis. Returns the
    /// clients of the updates that just got applied.
    fn tell_committing_clients(
        &mut self,
        rangs: &[usize],
    ) -> Vec<smithay::reexports::wayland_server::Client> {
        // The hour the presentation clients read: the monotonic clock of the
        // system, the one they measured their requests with — not the
        // origin of Kinesis that the frame callbacks use.
        let monotone = {
            let ts = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
        };
        let serie = self.serie_presentation.wrapping_add(1);
        self.serie_presentation = serie;
        let mut delivres: Vec<smithay::reexports::wayland_server::Client> = Vec::new();
        for (rang, surface) in self.presented_surfaces() {
            // The others wait for the scan of their own screen, or for the
            // turn of those nobody sees.
            let cachee = |une| self.is_hidden(une) && !self.rendus[rang].tour_des_caches;
            if !rangs.contains(&rang) || self.by_surface(&surface).is_some_and(cachee) {
                continue;
            }
            let sortie = &self.sorties[rang].poignee;
            // The rhythm of the screen, in a duration: millihertz to
            // nanoseconds.
            let cadence = f64::from(self.surface.refresh_rate(rang));
            let refresh = Duration::from_nanos((1_000_000_000_000.0 / cadence) as u64);
            // Only a signaled barrier or a released timer means a held
            // update just applied: the rest of the frame tells the clients
            // nothing their commit handlers would need.
            let delivre = with_states(&surface, |etats| {
                // The fifo: the barrier of the shown update signals.
                let fifo = etats
                    .cached_state
                    .get::<FifoBarrierCachedState>()
                    .current()
                    .barrier
                    .take();
                let mut tenu = fifo.is_some();
                if let Some(barriere) = fifo {
                    barriere.signal();
                }
                // The commit timers: the deadlines past release.
                if let Some(horloges) = etats.data_map.get::<CommitTimerBarrierStateUserData>() {
                    tenu |= horloges
                        .lock()
                        .unwrap()
                        .signal_until(Clock::<Monotonic>::new().now());
                }
                tenu
            });
            // The presentation feedback of this commit, then.
            let avis = with_states(&surface, |etats| {
                std::mem::take(
                    &mut etats
                        .cached_state
                        .get::<PresentationFeedbackCachedState>()
                        .current()
                        .callbacks,
                )
            });
            for feedback in avis {
                feedback.presented(
                    sortie,
                    monotone,
                    Refresh::fixed(refresh),
                    serie,
                    wp_presentation_feedback::Kind::Vsync,
                );
            }
            if delivre
                && let Some(client) = surface.client()
                && delivres.iter().all(|connu| connu.id() != client.id())
            {
                delivres.push(client);
            }
        }
        delivres
    }

    /// The surfaces whose image was just presented: those of the windows,
    /// of the layers and of the lock — the same ones the frame callbacks go to
    /// — each with the rank of its output.
    pub(crate) fn presented_surfaces(
        &self,
    ) -> Vec<(
        usize,
        smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    )> {
        let mut surfaces: Vec<_> = self
            .espace
            .elements()
            .filter_map(|fenetre| {
                let rang = self.rank_shown(fenetre).unwrap_or(0);
                Some((rang, fenetre.wl_surface()?.into_owned()))
            })
            .collect();
        surfaces.extend(
            (0..self.sorties.len())
                .flat_map(|rang| self.layers_of(rang).into_iter().map(move |m| (rang, m)))
                .map(|(rang, montree)| (rang, montree.couche.wl_surface().clone())),
        );
        surfaces.extend(
            self.surfaces_verrou
                .iter()
                .filter(|surface| surface.alive())
                .map(|surface| {
                    let sienne = |une: &crate::sortie::Sortie| une.rang == surface.sortie;
                    let rang = self.sorties.iter().position(sienne);
                    (rang.unwrap_or(0), surface.wl_surface().clone())
                }),
        );
        surfaces
    }

    /// The rank of the output that shows this window; none for one that
    /// follows no screen, a menu of X11.
    fn rank_shown(&self, fenetre: &smithay::desktop::Window) -> Option<usize> {
        let suivie = self.fenetres.iter().find(|s| s.fenetre == *fenetre)?;
        Some(self.window_output(suivie.numero))
    }

    /// A commit timestamp came due (PRO-3): the updates it held apply, and
    /// the image says again what the clients committed. Called by the timer
    /// laid down at the commit; the deadlines past release — the other ones
    /// still wait for their hour.
    pub(crate) fn commit_timer_echu(&mut self) {
        let maintenant = Clock::<Monotonic>::new().now();
        let mut delivres: Vec<smithay::reexports::wayland_server::Client> = Vec::new();
        for (_, surface) in self.presented_surfaces() {
            let tire = with_states(&surface, |etats| {
                etats
                    .data_map
                    .get::<CommitTimerBarrierStateUserData>()
                    .is_some_and(|horloges| horloges.lock().unwrap().signal_until(maintenant))
            });
            if tire && let Some(client) = surface.client() {
                delivres.push(client);
            }
        }
        if delivres.is_empty() {
            return;
        }
        let affichage = self.affichage.clone();
        for client in delivres {
            let etat = self.client_compositor_state(&client);
            etat.blocker_cleared(self, &affichage);
        }
        self.redraw();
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
        let couches = self.layers_of(rang);
        let recul = self.stepped_back(rang);
        let sous_souris = rang == self.mouse_output();
        let annonce = if rang == 0 {
            self.annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(Annonce::drawing)
        } else {
            None
        };
        let une = &self.sorties[rang];
        let (taille, echelle, transform) = (une.vue_pixels(), une.echelle(), une.transform());
        let traces = self.traces(rang, recul.as_ref());
        let scene = Scene::de_capture(
            &self.espace,
            &self.fenetres,
            &self.veilleuses,
            &self.departs,
            &self.fond[rang],
            self.sorties[rang].rang,
            self.habillage.as_ref(),
            recul
                .as_ref()
                .map_or(&self.configuration.reglages.decor, |recul| &recul.decor),
            recul.as_ref(),
            &self.configuration.reglages.animations,
            annonce,
            &traces,
            couches,
            self.candidates(),
            self.verrouille,
            self.lock_surface_of(rang),
            taille,
            vue,
            echelle,
        );
        // The screen shows the magnified view when the lens stands (A11Y-1):
        // a capture of the output under the mouse reads the same image.
        let recadrage = (sous_souris && self.zoom.actif()).then(|| self.recadrage_zoom(taille));
        // The image of the panel: a client that shows it turns it back.
        let panneau = une.taille();
        let moteur = self.surface.renderer();
        let mut texture: Texture =
            moteur.create_buffer(Fourcc::Abgr8888, (panneau.w, panneau.h).into())?;
        let pixels = {
            let mut tampon = moteur.bind(&mut texture)?;
            let dessine = (curseur && sous_souris)
                .then_some(self.curseur.as_mut())
                .flatten();
            rendre_capture(
                &scene,
                dessine,
                taille,
                echelle,
                transform,
                moteur,
                &mut tampon,
                recadrage,
            )?;
            let copie = moteur.copy_framebuffer(
                &tampon,
                Rectangle::from_size((panneau.w, panneau.h).into()),
                Fourcc::Abgr8888,
            )?;
            moteur.map_texture(&copie)?.to_vec()
        };
        let taille = Size::<i32, Tampon>::from((panneau.w, panneau.h));
        Ok((taille, pixels))
    }
}

impl Kinesis {
    /// The output whose scale a captured window is drawn at.
    pub(crate) fn window_output(&self, numero: Numero) -> usize {
        let ecran = self.monde.screen_of(numero);
        ecran.map_or(0, |ecran| self.monitor_rank_of(ecran))
    }

    /// The size of the capture of this window: its own content, at the scale
    /// of its screen. None when it shows nothing.
    pub fn window_capture_size(&self, numero: Numero) -> Option<Size<i32, Physical>> {
        let suivie = self.fenetres.iter().find(|une| une.numero == numero)?;
        suivie.place.as_ref()?;
        let echelle = self.sorties[self.window_output(numero)].echelle();
        let taille = suivie.fenetre.geometry().size;
        let taille = taille.to_physical_precise_round(echelle);
        (taille.w > 0 && taille.h > 0).then_some(taille)
    }

    /// Draws this window alone into this target, with its menus, and the
    /// mouse when it stands over it: nothing of what covers it.
    pub fn window_into<T>(&mut self, numero: Numero, curseur: bool, cible: &mut T) -> Result<()>
    where
        Moteur: Bind<T>,
    {
        let taille = self
            .window_capture_size(numero)
            .context("fenêtre de capture partie")?;
        let rang = self.window_output(numero);
        let echelle = self.sorties[rang].echelle();
        let camera = self.camera_of(rang).to_f64().to_logical(echelle);
        let suivie = self.fenetres.iter().find(|une| une.numero == numero);
        let suivie = suivie.context("fenêtre de capture partie")?;
        let coin = suivie.place.as_ref().map(|place| place.boite.loc.to_f64());
        let sous_souris = rang == self.mouse_output();
        let moteur = self.surface.renderer();
        let mut elements = crate::direct::contenu_seul(moteur, suivie, echelle);
        if sous_souris
            && curseur
            && let Some(coin) = coin
            && let Some(dessine) = self.curseur.as_mut()
        {
            let sur_vue = dessine.position;
            let dedans = sur_vue - (coin - camera);
            let boite = suivie.fenetre.geometry().size.to_f64();
            if Rectangle::from_size(boite).contains(dedans) {
                dessine.position = dedans;
                let dessus = dessine.elements(moteur, echelle);
                dessine.position = sur_vue;
                elements.splice(0..0, dessus?.into_iter().map(Element::from));
            }
        }
        let mut cadre = moteur.bind(cible)?;
        let mut suivi = OutputDamageTracker::new(taille, echelle, Transform::Normal);
        let rendu = suivi
            .render_output(moteur, &mut cadre, 0, &elements, Color32F::BLACK)
            .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
        rendu.sync.wait()?;
        Ok(())
    }

    /// The same, as RGBA pixels.
    pub fn window_pixels(
        &mut self,
        numero: Numero,
        curseur: bool,
    ) -> Result<(Size<i32, Tampon>, Vec<u8>)> {
        let taille = self
            .window_capture_size(numero)
            .context("fenêtre de capture partie")?;
        let taille = Size::<i32, Tampon>::from((taille.w, taille.h));
        let moteur = self.surface.renderer();
        let mut texture: Texture = moteur.create_buffer(Fourcc::Abgr8888, taille)?;
        self.window_into(numero, curseur, &mut texture)?;
        let moteur = self.surface.renderer();
        let cadre = moteur.bind(&mut texture)?;
        let copie =
            moteur.copy_framebuffer(&cadre, Rectangle::from_size(taille), Fourcc::Abgr8888)?;
        Ok((taille, moteur.map_texture(&copie)?.to_vec()))
    }
}

/// What there is to draw, seen from here.
pub(crate) struct Scene<'a> {
    espace: &'a Space<Window>,
    fenetres: &'a [Suivie],
    /// The sleeping windows, drawn among the others (DRI-5).
    veilleuses: &'a [Veilleuse],
    /// What is on its way out (QUO-10).
    departs: Vec<&'a Depart>,
    fond: &'a Fond,
    /// Where what it draws apart is kept.
    lieu: Lieu,
    /// The programs of the decor, and its settings (REN-1). None, the
    /// programs refused to compile: the plain path for every window.
    habillage: Option<&'a crate::decor::Habillage>,
    decor: &'a reglages::Decor,
    /// The plane seen from farther, or closer (ZOO-1).
    recul: Option<&'a crate::recul::VueReculee>,
    /// The declared animations (REN-1): what the menus fade in along.
    animations: &'a reglages::Animations,
    annonce: Option<&'a annonce::Dessin>,
    /// What is about to happen, over the windows.
    traces: &'a Traces,
    /// The desktop layers, fixed in front of the view.
    couches: Vec<CoucheMontree>,
    /// The candidate window of the input method, on the plane (QUO-8).
    candidats: Option<(WlSurface, Rectangle<i32, Logical>)>,
    /// True while the session is locked: the lock's surfaces cover
    /// everything, or the plain black of a lock whose client is gone.
    verrouille: bool,
    /// The surface of the lock on this output.
    surface_verrou: Option<WlSurface>,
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
        veilleuses: &'a [Veilleuse],
        departs: &'a [Depart],
        fond: &'a Fond,
        sortie: u32,
        habillage: Option<&'a crate::decor::Habillage>,
        decor: &'a reglages::Decor,
        recul: Option<&'a crate::recul::VueReculee>,
        animations: &'a reglages::Animations,
        annonce: Option<&'a annonce::Dessin>,
        traces: &'a Traces,
        couches: Vec<CoucheMontree>,
        candidats: Option<(WlSurface, Rectangle<i32, Logical>)>,
        verrouille: bool,
        surface_verrou: Option<WlSurface>,
        taille: Size<i32, Physical>,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> Self {
        Self {
            espace,
            fenetres,
            veilleuses,
            departs: departs
                .iter()
                .filter(|depart| depart.shows_on(sortie))
                .collect(),
            fond,
            lieu: Lieu {
                sortie,
                usage: Usage::Capture,
            },
            habillage,
            decor,
            recul,
            animations,
            annonce,
            traces,
            couches,
            candidats,
            verrouille,
            surface_verrou,
            plein: Rectangle::from_size(taille),
            vue,
            echelle,
        }
    }
}

impl Scene<'_> {
    /// What composes the image, from the closest to the farthest. The lens
    /// of the magnifier draws them apart first, into its texture (A11Y-1).
    pub(crate) fn elements(&self, moteur: &mut Moteur) -> Vec<Element> {
        let mut elements = Vec::new();
        if self.verrouille {
            // The lock hides the whole session: its surfaces on top, and
            // below them the plain black — so that nothing of the desktop,
            // not even through a transparent lock surface, may show. A lock
            // whose client is gone has no living surface left: black only.
            if let Some(surface) = &self.surface_verrou {
                elements.extend(render_elements_from_surface_tree::<_, Element>(
                    moteur,
                    surface,
                    Point::<i32, Physical>::from((0, 0)),
                    Scale::from(self.echelle),
                    1.0,
                    Kind::Unspecified,
                ));
            }
            elements.push(Element::from(SolidColorRenderElement::new(
                memoire::identity((0, "verrou", 0), Vec::new()),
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
        if let Some(recul) = self.recul {
            self.layers_in_order(moteur, &mut elements, true);
            self.stepped_back_elements(moteur, recul, &mut elements);
            self.layers_in_order(moteur, &mut elements, false);
            elements.push(Element::from(self.fond.element.clone()));
            return elements;
        }
        // The candidates of the input method, over everything (QUO-8).
        if let Some((surface, boite)) = &self.candidats {
            let fois = Scale::from(self.echelle);
            let coin: Point<i32, Physical> = boite.loc.to_physical_precise_round(fois);
            elements.extend(render_elements_from_surface_tree::<_, Element>(
                moteur,
                surface,
                coin - self.vue,
                fois,
                1.0,
                Kind::Unspecified,
            ));
        }
        // The top layers (bar, dock, menus) go above the windows; the bottom
        // ones (background, screensaver) below, the way Hyprland does. The
        // list goes from the foreground to the background: a layer is fixed on
        // the screen, without the offset of the view.
        self.departed_menus(moteur, &mut elements);
        self.layers_in_order(moteur, &mut elements, true);
        self.x11_menu_elements(moteur, &mut elements);
        if let Some(habillage) = self.habillage {
            for pastille in &self.traces.pastilles {
                let (vue, echelle) = (self.vue, self.echelle);
                elements.extend(pastille.pieces(moteur, habillage, vue, echelle, echelle));
            }
        }
        let carte = self.traces.carte.as_ref();
        elements.extend(carte.and_then(|c| c.element(moteur, self.lieu.sortie, self.echelle)));
        self.trace_elements(&mut elements);
        self.windows_in_order(moteur, &mut elements, |scene, moteur, rang, visibles| {
            // Each window is told what stands under it, for the blur that
            // shows them through (REN-1).
            let (suivie, place) = visibles[rang];
            let mut pieces = Vec::new();
            scene.window_elements(moteur, suivie, place, &visibles[rang + 1..], &mut pieces);
            pieces
        });
        self.island_elements(&mut elements);
        self.layers_in_order(moteur, &mut elements, false);
        elements.push(Element::from(self.fond.element.clone()));
        elements
    }

    /// The plane at the scale of its zoom, between the layers (ZOO-1): the
    /// titles, the windows in one image, the cards of the screens.
    fn stepped_back_elements(
        &self,
        moteur: &mut Moteur,
        recul: &crate::recul::VueReculee,
        elements: &mut Vec<Element>,
    ) {
        let ecran = (self.plein.size, self.echelle);
        let globe = recul.globe.as_ref();
        // On a globe, all of it goes flat into one image, then on the ball.
        let mut a_plat = Vec::new();
        // The flat image counts in pixels: a scale would stretch the texts.
        let (taille, echelle) = globe.map_or(ecran, |globe| (globe.size(), 1.0));
        let textes = globe.map_or(self.echelle, |globe| globe.textes);
        if let Some(habillage) = self.habillage {
            for pastille in self.traces.pastilles.iter().filter(|p| p.sur.is_some()) {
                let (vue, loin) = (recul.vue, recul.echelle);
                a_plat.extend(pastille.pieces(moteur, habillage, vue, loin, textes));
            }
        }
        a_plat.extend(recul.labels(moteur, textes));
        let plan = recul.flatten(moteur, taille, echelle, |moteur, vue, grande, echelle| {
            let scene = Scene {
                departs: self.departs.clone(),
                annonce: None,
                recul: None,
                couches: Vec::new(),
                candidats: None,
                surface_verrou: None,
                lieu: Lieu {
                    usage: Usage::Recul,
                    ..self.lieu
                },
                plein: Rectangle::from_size(grande),
                vue,
                echelle,
                ..*self
            };
            let mut pieces = Vec::new();
            // The window in the hand, over the others, where the hand is.
            if let Some((numero, chemin)) = recul.portee
                && let Some((suivie, place)) = visible_windows(self.espace, self.fenetres)
                    .find(|(suivie, _)| suivie.numero == numero)
            {
                let mut place = suivie.place_now(place);
                place.boite.loc += chemin;
                scene.window_elements(moteur, suivie, place, &[], &mut pieces);
            }
            scene.x11_menu_elements(moteur, &mut pieces);
            scene.trace_elements(&mut pieces);
            scene.windows_in_order(moteur, &mut pieces, |scene, moteur, rang, visibles| {
                let (suivie, place) = visibles[rang];
                let mut pieces = Vec::new();
                if recul.portee.is_some_and(|(n, _)| n == suivie.numero) {
                    return pieces;
                }
                scene.window_elements(moteur, suivie, place, &[], &mut pieces);
                pieces
            });
            scene.island_elements(&mut pieces);
            pieces
        });
        a_plat.extend(plan);
        a_plat.extend(recul.cards());
        match (globe, self.habillage) {
            (Some(globe), Some(habillage)) => {
                elements.extend(globe.roll(moteur, &habillage.globe, &a_plat, ecran.0, ecran.1));
            }
            _ => elements.extend(a_plat),
        }
    }

    /// What is about to happen, over the windows.
    fn trace_elements(&self, elements: &mut Vec<Element>) {
        if let Some(habillage) = self.habillage {
            let guides = self.traces.guides.iter().enumerate();
            elements.extend(guides.map(|(rang, ligne)| {
                Element::Ombre(ligne.piece(rang, habillage, self.vue, self.echelle))
            }));
            elements.extend(self.traces.boites.iter().flat_map(|trace| {
                let pieces = trace.pieces(habillage, self.decor, self.vue, self.echelle);
                pieces.into_iter().map(Element::Ombre)
            }));
        }
    }

    /// The frames of the islands, under every window.
    fn island_elements(&self, elements: &mut Vec<Element>) {
        if let Some(habillage) = self.habillage {
            elements.extend(self.traces.ilots.iter().flat_map(|trace| {
                let pieces = trace.pieces(habillage, self.decor, self.vue, self.echelle);
                pieces.into_iter().map(Element::Ombre)
            }));
        }
    }

    /// The menus that fade out.
    fn departed_menus(&self, moteur: &Moteur, elements: &mut Vec<Element>) {
        for depart in self.departs.iter().rev() {
            if matches!(depart.plan, PlanDepart::Menu { .. }) {
                elements.push(depart.element(moteur, self.vue, self.echelle, depart.alpha));
            }
        }
    }

    /// The layers in front of the windows, or behind them, each with the
    /// blur under it; the ones that leave stand over those of their level.
    fn layers_in_order(&self, moteur: &mut Moteur, elements: &mut Vec<Element>, haute: bool) {
        for depart in self.departs.iter().rev() {
            let PlanDepart::Couche(niveau) = depart.plan else {
                continue;
            };
            if (niveau >= 2) != haute {
                continue;
            }
            elements.push(depart.element(moteur, self.vue, self.echelle, depart.alpha));
            if let Some(flou) = depart.flou {
                let masque = vec![depart.element(moteur, self.vue, self.echelle, 1.0)];
                let boite = depart.frame(self.echelle);
                let alpha = depart.alpha;
                elements
                    .extend(self.blur_behind(moteur, None, 0, haute, flou, boite, masque, alpha));
            }
        }
        for (rang, montree) in self.couches.iter().enumerate() {
            if (montree.niveau >= 2) == haute {
                self.layer_elements(moteur, montree, elements);
                elements.extend(self.blur_under_layer(moteur, rang));
            }
        }
    }

    /// The menus of the X11 programs, over all the windows (QUO-21).
    fn x11_menu_elements(&self, moteur: &mut Moteur, elements: &mut Vec<Element>) {
        let fois = Scale::from(self.echelle);
        for (x11, boite) in crate::menus_x11::menus(self.espace) {
            if let Some(surface) = x11.wl_surface() {
                let coin: Point<i32, Physical> = boite.loc.to_physical_precise_round(fois);
                elements.extend(render_elements_from_surface_tree::<_, Element>(
                    moteur,
                    &surface,
                    coin - self.vue,
                    fois,
                    self.veil(&surface),
                    Kind::Unspecified,
                ));
            }
        }
    }

    /// How far a menu has faded in.
    fn veil(&self, surface: &WlSurface) -> f32 {
        surface_veil(surface, self.animations, std::time::Instant::now())
    }

    /// The windows, from the highest to the lowest, with the sleeping ones
    /// among them, each at its rank of the pile; `pieces` draws a window.
    fn windows_in_order<'b>(
        &'b self,
        moteur: &mut Moteur,
        elements: &mut Vec<Element>,
        pieces: impl Fn(&Self, &mut Moteur, usize, &[(&'b Suivie, Place)]) -> Vec<Element>,
    ) {
        // Each where it is seen now, and not where it goes (QUO-10).
        let visibles: Vec<_> = visible_windows(self.espace, self.fenetres)
            .map(|(suivie, place)| (suivie, suivie.place_now(place)))
            .collect();
        let hauteur = |depart: &&Depart| match depart.plan {
            PlanDepart::Fenetre { hauteur, .. } => Some(hauteur),
            _ => None,
        };
        let mut partis: Vec<_> = self
            .departs
            .iter()
            .copied()
            .filter(|d| hauteur(d).is_some())
            .collect();
        partis.sort_by_key(|depart| std::cmp::Reverse(hauteur(depart)));
        let mut partis = partis.into_iter().peekable();
        let mut veilleuses: Vec<_> = self.veilleuses.iter().collect();
        veilleuses.sort_by_key(|v| std::cmp::Reverse(v.hauteur));
        let mut veilleuses = veilleuses.into_iter().peekable();
        for (rang, (suivie, _)) in visibles.iter().enumerate() {
            while let Some(veilleuse) = veilleuses.next_if(|v| v.hauteur > suivie.hauteur) {
                elements.extend(veilleuse.elements(moteur, self.vue, self.echelle));
            }
            while let Some(depart) = partis.next_if(|d| hauteur(d) >= Some(suivie.hauteur)) {
                self.departed_window(moteur, depart, &visibles[rang..], elements);
            }
            elements.extend(pieces(self, moteur, rang, &visibles));
        }
        for depart in partis {
            self.departed_window(moteur, depart, &[], elements);
        }
        for veilleuse in veilleuses {
            elements.extend(veilleuse.elements(moteur, self.vue, self.echelle));
        }
    }

    /// A window that is gone, with the blur it let through.
    fn departed_window(
        &self,
        moteur: &mut Moteur,
        depart: &Depart,
        dessous: &[(&Suivie, Place)],
        elements: &mut Vec<Element>,
    ) {
        elements.push(depart.element(moteur, self.vue, self.echelle, depart.alpha));
        if let (Some(_), PlanDepart::Fenetre { etat, .. }) = (depart.flou, depart.plan) {
            let mut boite = depart.frame(self.echelle);
            boite.loc -= self.vue;
            // The blur lingers a little, the way Hyprland holds it.
            let alpha = depart.alpha.sqrt();
            elements.extend(self.flou_sous(moteur, None, etat, boite, dessous, alpha));
        }
    }

    /// A layer as rendering elements, fixed on the screen: without the offset
    /// of the view.
    fn layer_elements(
        &self,
        moteur: &mut Moteur,
        montree: &CoucheMontree,
        elements: &mut Vec<Element>,
    ) {
        let fois = Scale::from(self.echelle);
        let surface = montree.couche.wl_surface();
        let boite: Rectangle<i32, Physical> = montree.boite.to_physical_precise_round(fois);
        let menus =
            crate::direct::menus_elements(moteur, surface, boite.loc, self.echelle, |menu| {
                self.veil(menu)
            });
        elements.extend(menus);
        let arbre = |moteur: &mut Moteur, coin: Point<i32, Physical>, alpha| {
            render_elements_from_surface_tree::<_, Element>(
                moteur,
                surface,
                coin,
                fois,
                alpha,
                Kind::Unspecified,
            )
        };
        if montree.boite.size == montree.place.size {
            elements.extend(arbre(moteur, boite.loc, montree.voile));
            return;
        }
        // It grows or shrinks: its whole image is stretched.
        let pieces = arbre(moteur, Point::default(), 1.0);
        let source: Size<i32, Physical> = montree.place.size.to_physical_precise_round(fois);
        if let Some(texture) = paint(moteur, &pieces, source, self.echelle) {
            elements.push(Element::Flou(
                TextureRenderElement::from_texture_with_damage(
                    Id::new(),
                    moteur.context_id(),
                    boite.loc.to_f64(),
                    texture,
                    1,
                    Transform::Normal,
                    Some(montree.voile),
                    Some(Rectangle::from_size((source.w, source.h).into()).to_f64()),
                    Some((montree.boite.size.w.max(1), montree.boite.size.h.max(1)).into()),
                    None,
                    DamageSnapshot::empty(),
                    Kind::Unspecified,
                ),
            ));
        }
    }

    /// The blurred view for under a layer its rule blurs (QUO-20): what
    /// stands behind it, drawn again and blurred, where the layer is opaque
    /// enough for its `ignore_alpha`.
    fn blur_under_layer(&self, moteur: &mut Moteur, rang: usize) -> Option<Element> {
        let montree = &self.couches[rang];
        let fois = Scale::from(self.echelle);
        let boite: Rectangle<i32, Physical> = montree.boite.to_physical_precise_round(fois);
        let mut masque = Vec::new();
        if self.decor.flou.actif && montree.flou.actif && montree.flou.seuil.is_some() {
            self.layer_elements(moteur, montree, &mut masque);
        }
        let haute = montree.niveau >= 2;
        let voile = montree.voile;
        let dessus = Dessus::Couche(montree.couche.wl_surface().id());
        self.blur_behind(
            moteur,
            Some(dessus),
            rang + 1,
            haute,
            montree.flou,
            boite,
            masque,
            voile,
        )
    }

    /// What stands behind a layer, blurred, at this box: the layers from the
    /// rank `apres` on, and the windows when the layer is over them.
    #[allow(clippy::too_many_arguments)]
    fn blur_behind(
        &self,
        moteur: &mut Moteur,
        dessus: Option<Dessus>,
        apres: usize,
        haute: bool,
        sienne: crate::regles::FlouCouche,
        boite: Rectangle<i32, Physical>,
        masque: Vec<Element>,
        alpha: f32,
    ) -> Option<Element> {
        let habillage = self.habillage?;
        let flou = &self.decor.flou;
        if !flou.actif || !sienne.actif {
            return None;
        }
        let mut derriere = Vec::new();
        // `xray` sees the background alone, the way Hyprland takes its blur
        // computed ahead; the rule of the layer wins over the setting.
        if haute && !sienne.percer.unwrap_or(flou.xray) {
            let suivantes = self.couches[apres..].iter();
            for dessous in suivantes.filter(|dessous| dessous.niveau >= 2) {
                self.layer_elements(moteur, dessous, &mut derriere);
            }
            self.x11_menu_elements(moteur, &mut derriere);
            self.windows_in_order(moteur, &mut derriere, |scene, moteur, rang, visibles| {
                let (suivie, place) = visibles[rang];
                scene.pieces_simples(moteur, suivie, place)
            });
        }
        let apres = if haute { 0 } else { apres };
        let basses = self.couches[apres..].iter();
        for dessous in basses.filter(|dessous| dessous.niveau < 2) {
            self.layer_elements(moteur, dessous, &mut derriere);
        }
        derriere.push(Element::from(self.fond.element.clone()));
        let boite = boite.intersection(self.plein)?;
        let masque = sienne.seuil.map(|seuil| (&masque[..], seuil));
        crate::flou::piece(
            moteur,
            &habillage.flou,
            dessus.zip(habillage.kept(self.lieu)),
            flou,
            (&habillage.decoupe, 0.0, 2.0),
            &derriere,
            masque,
            boite,
            self.plein.size,
            self.echelle,
            alpha,
        )
    }

    /// The members of the group of this window, in tab order, as the strip
    /// of tabs reads their titles (REN-2 bis). Empty, it stands alone.
    fn membres_du_groupe<'a>(&'a self, suivie: &Suivie) -> Vec<&'a Suivie> {
        suivie
            .onglets
            .membres
            .iter()
            .filter_map(|numero| self.fenetres.iter().find(|f| f.numero == *numero))
            .collect()
    }

    fn window_elements(
        &self,
        moteur: &mut Moteur,
        suivie: &Suivie,
        place: Place,
        dessous: &[(&Suivie, Place)],
        elements: &mut Vec<Element>,
    ) {
        elements.extend(self.menus_over(moteur, suivie, place));
        if let Some(habillage) = self.habillage {
            let (decor, vue, echelle) = (self.decor, self.vue, self.echelle);
            let marques =
                crate::reperes::marks(&habillage.repere, decor, suivie, place, vue, echelle);
            elements.extend(marques.into_iter().map(Element::Ombre));
        }
        let mut pieces = self.pieces_sans_menus(moteur, suivie, place);
        // The blurred view for under the window, when the blur is on and the
        // window lets it show through: over its shadow, under its contents.
        if self.decor.flou.actif && suivie.is_translucent() {
            // The box the window is drawn over, band included (REN-2): the
            // translucent band lets the blurred view show through it as well.
            let mut boite = crate::decor::boite_dessinee(&place, self.echelle);
            boite.loc -= self.vue;
            let voile = suivie.veil();
            // The strength of the blurred view: the fade of the opening when
            // the blur ignores the opacity of the window, the fade times the
            // opacity when it does not — the `blurA` of Hyprland.
            let alpha = if self.decor.flou.ignore_opacite {
                voile
            } else {
                suivie.opacite
            };
            let dessus = Some(Dessus::Fenetre(suivie.numero.0));
            if !pieces.is_empty()
                && let Some(couvert) =
                    self.flou_sous(moteur, dessus, place.etat, boite, dessous, alpha)
            {
                // The shadow, drawn last in the list, stands first in the
                // draw: the blur goes in front of it, behind the rest.
                // The ring stays over it: it is a quad as well.
                let ombre = pieces
                    .last()
                    .is_some_and(|piece| matches!(piece, Element::Ombre(quad) if quad.portee));
                let rang = pieces.len() - usize::from(ombre);
                pieces.insert(rang, couvert);
            }
        }
        elements.extend(pieces);
    }

    /// A window as the scene draws it when nothing of the blur concerns it,
    /// its menus with it.
    fn pieces_simples(&self, moteur: &mut Moteur, suivie: &Suivie, place: Place) -> Vec<Element> {
        let mut pieces = self.menus_over(moteur, suivie, place);
        pieces.extend(self.pieces_sans_menus(moteur, suivie, place));
        pieces
    }

    /// The menus of a window, over it.
    fn menus_over(&self, moteur: &mut Moteur, suivie: &Suivie, place: Place) -> Vec<Element> {
        let Some(surface) = suivie.surface() else {
            return Vec::new();
        };
        let fois = Scale::from(self.echelle);
        let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
        crate::direct::menus_elements(moteur, &surface, coin - self.vue, self.echelle, |menu| {
            suivie.opacite * self.veil(menu)
        })
    }

    fn pieces_sans_menus(
        &self,
        moteur: &mut Moteur,
        suivie: &Suivie,
        place: Place,
    ) -> Vec<Element> {
        // The plane is larger than the view: a window out of it, its shadow
        // included, costs nothing.
        let mut boite = crate::decor::boite_dessinee(&place, self.echelle);
        boite.loc -= self.vue;
        let ombre = &self.decor.ombre;
        let decalage = ombre.decalage[0].abs().max(ombre.decalage[1].abs());
        let loin = f64::from(ombre.portee as i32 + decalage + suivie.bord + 2);
        let grandie = f64::from((ombre.echelle - 1.0).max(0.0)) / 2.0;
        let marge = |cote: i32| (loin * self.echelle + f64::from(cote) * grandie).ceil() as i32;
        let (large, haute) = (marge(boite.size.w), marge(boite.size.h));
        boite.loc -= Point::from((large, haute));
        boite.size += Size::from((2 * large, 2 * haute));
        if !boite.overlaps(self.plein) {
            return Vec::new();
        }
        crate::decor::window_pieces(
            moteur,
            self.habillage,
            Some(self.lieu),
            self.decor,
            suivie,
            place,
            &self.membres_du_groupe(suivie),
            self.vue,
            self.echelle,
        )
    }

    /// The blurred view for under this window: what stands behind it — the
    /// background, the layers under the windows, and the windows below —
    /// drawn again this very image, blurred, at the box of the window
    /// (REN-1).
    #[allow(clippy::too_many_arguments)]
    fn flou_sous(
        &self,
        moteur: &mut Moteur,
        dessus: Option<Dessus>,
        etat: kinesis_core::Etat,
        boite: Rectangle<i32, Physical>,
        dessous: &[(&Suivie, Place)],
        alpha: f32,
    ) -> Option<Element> {
        let habillage = self.habillage?;
        let flou = &self.decor.flou;
        // What stands behind, in the order of the scene — from the closest
        // to the farthest, so the painter that follows the list backwards
        // draws the background first and the windows below over it. The
        // windows below are what the backdrop scope of Hyprland captures;
        // the new optimizations tell the tiled windows apart — they take
        // the precomputed blur of the background alone, the floating ones
        // the live blur of everything under them.
        let mut derriere = Vec::new();
        let live = !flou.nouvelles_optimisations || etat == kinesis_core::Etat::Flottante;
        if live {
            for (autre, place_autre) in dessous {
                derriere.extend(self.pieces_simples(moteur, autre, *place_autre));
            }
        }
        for montree in self.couches.iter().filter(|montree| montree.niveau < 2) {
            self.layer_elements(moteur, montree, &mut derriere);
        }
        derriere.push(Element::from(self.fond.element.clone()));
        // Cut to the corners of the window; a full screen one has none.
        let rayon = if etat == kinesis_core::Etat::Pleine(Plein::Entier) {
            0.0
        } else {
            f64::from(crate::decor::rayon_contenu(self.decor, self.echelle))
        };
        crate::flou::piece(
            moteur,
            &habillage.flou,
            dessus.zip(habillage.kept(self.lieu)),
            flou,
            (
                &habillage.decoupe,
                rayon as f32,
                self.decor.puissance_arrondis,
            ),
            &derriere,
            None,
            boite,
            self.plein.size,
            self.echelle,
            alpha,
        )
    }
}

/// Renders a capture scene, a view of this size, into a target already
/// bound, the size of the panel: the whole image of the buffer, with the cursor composited on top when asked. A crop given,
/// the image is the magnified view instead — the lens of the accessibility
/// stands, and the screen shows nothing else (A11Y-1). The target may
/// be our own texture as well as a buffer handed over by a capture client.
/// The scene and the renderer come borrowed apart from the state: nothing
/// of the state may be reached through them here.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rendre_capture(
    scene: &Scene<'_>,
    curseur: Option<&mut curseur::Curseur>,
    taille: Size<i32, Physical>,
    echelle: f64,
    transform: Transform,
    moteur: &mut Moteur,
    tampon: &mut Cible<'_>,
    recadrage: Option<crate::zoom::Recadrage>,
) -> Result<()> {
    let elements = match recadrage {
        Some(recadrage) => {
            crate::zoom::elements_grossis(moteur, scene, curseur, taille, echelle, recadrage)?
        }
        None => {
            let mut elements = scene.elements(moteur);
            if let Some(curseur) = curseur {
                let dessus = curseur.elements(moteur, echelle)?;
                elements.splice(0..0, dessus.into_iter().map(Element::from));
            }
            elements
        }
    };
    let panneau = transform.transform_size(taille);
    let mut suivi = OutputDamageTracker::new(panneau, echelle, transform);
    // The lens shows the pixels, not a blend: nearest on both senses of the
    // sampling — the stretch above one, and the shrinking of the dezoom,
    // where a blend would smear two pixels of the view into one and read a
    // checkerboard as a flat grey (A11Y-1, DRI-2).
    let loupe = recadrage.is_some();
    if loupe {
        moteur.upscale_filter(TextureFilter::Nearest)?;
        moteur.downscale_filter(TextureFilter::Nearest)?;
    }
    let rendu = suivi
        .render_output(moteur, tampon, 0, &elements, VIDE)
        .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
    // The client reads the buffer as soon as it is told: the card is done.
    rendu.sync.wait()?;
    if loupe {
        moteur.upscale_filter(TextureFilter::Linear)?;
        moteur.downscale_filter(TextureFilter::Linear)?;
    }
    Ok(())
}

/// Where the images that differ from a whole redraw are written, when the
/// `KINESIS_VERIFIER_IMAGES` of the tests asks for the comparison.
fn checked_images() -> Option<&'static Path> {
    static DOSSIER: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
        let dossier = PathBuf::from(std::env::var_os("KINESIS_VERIFIER_IMAGES")?);
        info!(dossier = %dossier.display(), "images comparées à leur dessin entier");
        Some(dossier)
    });
    DOSSIER.as_deref()
}

/// Compares an image drawn where it changed with the same one drawn whole,
/// from nothing kept. A difference is a place that changed and was not told:
/// both images are written down.
fn check_image(
    moteur: &mut Moteur,
    partielle: &mut Cible<'_>,
    elements: &[Element],
    (vue, echelle, transform): (Size<i32, Physical>, f64, Transform),
    dossier: &Path,
) -> Result<()> {
    /// A fade goes on between the two drawings.
    const ECART: u8 = 12;
    let panneau = transform.transform_size(vue);
    let entier = Rectangle::from_size((panneau.w, panneau.h).into());
    let copie = moteur.copy_framebuffer(partielle, entier, Fourcc::Abgr8888)?;
    let partielle = moteur.map_texture(&copie)?.to_vec();
    let mut texture: Texture = moteur.create_buffer(Fourcc::Abgr8888, entier.size)?;
    let entiere = {
        let mut cible = moteur.bind(&mut texture)?;
        OutputDamageTracker::new(panneau, echelle, transform)
            .render_output(moteur, &mut cible, 0, elements, VIDE)
            .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
        let copie = moteur.copy_framebuffer(&cible, entier, Fourcc::Abgr8888)?;
        moteur.map_texture(&copie)?.to_vec()
    };
    let paires = partielle
        .as_chunks::<4>()
        .0
        .iter()
        .zip(entiere.as_chunks::<4>().0);
    let faux: Vec<_> = paires
        .enumerate()
        .filter(|(_, (a, b))| (0..3).any(|c| a[c].abs_diff(b[c]) > ECART))
        .map(|(rang, _)| (rang as i32 % panneau.w, rang as i32 / panneau.w))
        .collect();
    let Some(premier) = faux.first() else {
        return Ok(());
    };
    static RANG: AtomicU32 = AtomicU32::new(0);
    let rang = RANG.fetch_add(1, Ordering::Relaxed);
    error!(
        rang,
        pixels = faux.len(),
        ?premier,
        "image partielle fausse"
    );
    if rang < 20 {
        let nom = |sorte| dossier.join(format!("{}-{rang}-{sorte}.png", std::process::id()));
        let (l, h) = (panneau.w as u32, panneau.h as u32);
        write_png(&nom("partielle"), l, h, partielle)?;
        write_png(&nom("entiere"), l, h, entiere)?;
    }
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
