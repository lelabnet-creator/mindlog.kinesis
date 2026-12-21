//! Le rendu : le fond, les fenêtres, la capture.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use kinesis_core::{Etat, Plan, Plein};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::gles::element::PixelShaderElement;
use smithay::backend::renderer::gles::{
    GlesRenderer, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::desktop::{PopupManager, Space, Window};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};

use crate::annonce::{self, Annonce};
use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie, visibles};
use crate::{curseur, reglages};
use smithay::desktop::LayerSurface as Couche;

/// Ce qu'on voit si le fond venait à manquer.
const VIDE: [f32; 4] = [0.05, 0.06, 0.07, 1.0];

smithay::backend::renderer::element::render_elements! {
    Element<=GlesRenderer>;
    Menu=WaylandSurfaceRenderElement<GlesRenderer>,
    Fenetre=CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    Bordure=SolidColorRenderElement,
    Fond=PixelShaderElement,
    Curseur=curseur::Element,
    Annonce=MemoryRenderBufferRenderElement<GlesRenderer>,
}

/// Le fond de l'espace, dessiné par un shader attaché au plan.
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

    /// Fait redessiner le fond à la prochaine image.
    pub fn oublier(&mut self) {
        self.dessine = None;
    }

    /// Suit la vue. L'élément n'est touché que si elle a bougé : sans cela,
    /// chaque lettre tapée ferait redessiner tout le fond.
    fn suivre(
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
    /// Cale la vue et le fond sur la caméra.
    fn cadrer(&mut self) {
        let vue = self.vue().to_i32_round();
        self.espace.map_output(&self.sortie, vue);
        if self.monde.epingle() {
            self.poser();
        }
        let plan = self.monde.plan();
        let (largeur, echelle) = (self.surface.taille().w, self.echelle());
        if let Some(annonce) = self.annonce.as_mut().or(self.avis.as_mut()) {
            annonce.dessiner(largeur, echelle);
        }
        self.fond.suivre(
            self.vue_au_pixel(),
            self.taille_vue(),
            self.echelle(),
            plan,
            &self.configuration.reglages.fond,
        );
    }

    /// Rend et montre une image.
    pub fn image(&mut self) -> Result<()> {
        let en_route = self.avancer();
        self.cadrer();

        // L'image entière à chaque fois : la session réelle (DRM) tiendra l'âge de
        // ses tampons.
        let scene = Scene {
            espace: &self.espace,
            fenetres: &self.fenetres,
            fond: &self.fond,
            annonce: self
                .annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(Annonce::dessin),
            couches: self.les_couches(),
            vue: self.vue_au_pixel(),
            echelle: self.echelle(),
        };
        let suivi = &mut self.degats;
        let curseur = &mut self.curseur;
        let echelle = scene.echelle;
        let change = self.surface.dessiner(|moteur, tampon| {
            let mut elements = scene.elements(moteur);
            if let Some(curseur) = curseur {
                let dessus = curseur.elements(moteur, echelle)?;
                elements.splice(0..0, dessus.into_iter().map(Element::from));
            }
            let rendu = suivi
                .render_output(moteur, tampon, 0, &elements, VIDE)
                .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
            Ok(rendu.damage.is_some().then_some(rendu.sync))
        })?;
        self.images += u64::from(change);

        let temps = self.demarrage.elapsed();
        for fenetre in self.espace.elements() {
            fenetre.send_frame(&self.sortie, temps, Some(Duration::ZERO), |_, _| {
                Some(self.sortie.clone())
            });
        }
        for (couche, _, _) in &scene.couches {
            couche.send_frame(&self.sortie, temps, Some(Duration::ZERO), |_, _| {
                Some(self.sortie.clone())
            });
        }
        if en_route {
            self.redessiner();
        } else {
            self.recaler_la_souris();
        }
        self.pousser_la_vue();
        Ok(())
    }

    /// Écrit la vue en PNG. Rendue à part, hors de la fenêtre hôte : la
    /// capture marche même quand celle-ci est cachée.
    pub fn capturer(&mut self, fichier: &Path) -> Result<()> {
        if self.avancer() {
            self.redessiner();
        }
        self.cadrer();
        let taille = self.surface.taille();
        let echelle = self.echelle();
        let tampon_taille = (taille.w, taille.h).into();

        let scene = Scene {
            espace: &self.espace,
            fenetres: &self.fenetres,
            fond: &self.fond,
            annonce: self
                .annonce
                .as_ref()
                .or(self.avis.as_ref())
                .and_then(Annonce::dessin),
            couches: self.les_couches(),
            vue: self.vue_au_pixel(),
            echelle,
        };
        let moteur = self.surface.moteur();
        let mut texture: GlesTexture = moteur.create_buffer(Fourcc::Abgr8888, tampon_taille)?;
        let elements = scene.elements(moteur);
        let mut suivi = OutputDamageTracker::new(taille, echelle, Transform::Normal);
        let pixels = {
            let mut tampon = moteur.bind(&mut texture)?;
            suivi
                .render_output(moteur, &mut tampon, 0, &elements, VIDE)
                .map_err(|erreur| anyhow!("rendu : {erreur}"))?;
            let copie = moteur.copy_framebuffer(
                &tampon,
                Rectangle::from_size(tampon_taille),
                Fourcc::Abgr8888,
            )?;
            moteur.map_texture(&copie)?.to_vec()
        };
        ecrire_png(fichier, taille.w as u32, taille.h as u32, pixels)
    }
}

/// Ce qu'il y a à dessiner, vu d'ici.
struct Scene<'a> {
    espace: &'a Space<Window>,
    fenetres: &'a [Suivie],
    fond: &'a Fond,
    annonce: Option<&'a annonce::Dessin>,
    /// Les couches du bureau, fixes devant la vue.
    couches: Vec<(Couche, u8, Rectangle<i32, Logical>)>,
    vue: Point<i32, Physical>,
    echelle: f64,
}

impl Scene<'_> {
    /// Ce qui compose l'image, du plus proche au plus lointain.
    fn elements(&self, moteur: &mut GlesRenderer) -> Vec<Element> {
        let mut elements = Vec::new();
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
        // Les couches du haut (barre, dock, menus) passent au-dessus des
        // fenêtres ; celles du bas (fond, écran de veille) en dessous, comme
        // chez Hyprland. La liste va du premier plan au fond : une couche est
        // fixe à l'écran, sans l'écart de la vue.
        for (couche, _, place) in self.couches.iter().filter(|(_, niveau, _)| *niveau >= 2) {
            self.couche_en_elements(moteur, couche, place, &mut elements);
        }
        for (suivie, place) in visibles(self.espace, self.fenetres) {
            self.fenetre(moteur, suivie, place, &mut elements);
        }
        for (couche, _, place) in self.couches.iter().filter(|(_, niveau, _)| *niveau < 2) {
            self.couche_en_elements(moteur, couche, place, &mut elements);
        }
        elements.push(Element::from(self.fond.element.clone()));
        elements
    }

    /// Une couche en éléments de rendu, fixe à l'écran : sans l'écart de la
    /// vue.
    fn couche_en_elements(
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

    fn fenetre(
        &self,
        moteur: &mut GlesRenderer,
        suivie: &Suivie,
        place: Place,
        elements: &mut Vec<Element>,
    ) {
        let Some(surface) = suivie.surface() else {
            return;
        };
        let echelle = Scale::from(self.echelle);
        // La taille s'arrondit seule, comme celle de l'image que rend le client :
        // chacun de ses pixels tombe sur un pixel de l'écran.
        let vue = if place.epinglee {
            let vue: Point<f64, Logical> = self.vue.to_f64().to_logical(echelle);
            vue.to_i32_round::<i32>().to_physical_precise_round(echelle)
        } else {
            self.vue
        };
        let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(echelle);
        let boite = Rectangle::new(
            coin - vue,
            place.boite.size.to_physical_precise_round(echelle),
        );
        // L'ombre qu'un client dessine lui-même déborde de sa géométrie.
        let marge: Point<i32, Logical> = suivie.fenetre.geometry().loc;
        let origine = boite.loc - marge.to_physical_precise_round(echelle);

        for (menu, decalage) in PopupManager::popups_for_surface(surface) {
            let decalage =
                (marge + decalage - menu.geometry().loc).to_physical_precise_round(echelle);
            elements.extend(render_elements_from_surface_tree::<_, Element>(
                moteur,
                menu.wl_surface(),
                origine + decalage,
                echelle,
                suivie.opacite,
                Kind::Unspecified,
            ));
        }
        // Un client plus grand que sa tuile ne déborde pas sur ses voisines.
        let arbre: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            render_elements_from_surface_tree(
                moteur,
                surface,
                origine,
                echelle,
                suivie.opacite,
                Kind::Unspecified,
            );
        elements.extend(
            arbre
                .into_iter()
                .filter_map(|element| CropRenderElement::from_element(element, echelle, boite))
                .map(Element::from),
        );
        if suivie.bord == 0 || place.etat == Etat::Pleine(Plein::Entier) {
            return;
        }
        // Une bordure ne disparaît pas sous un pixel.
        let bord = (f64::from(suivie.bord) * self.echelle).round().max(1.0) as i32;
        elements.extend(suivie.cadre.elements(boite, bord).map(Element::from));
    }
}

fn ecrire_png(fichier: &Path, largeur: u32, hauteur: u32, mut pixels: Vec<u8>) -> Result<()> {
    // L'écran est opaque : la transparence du tampon n'a pas de sens ici.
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
