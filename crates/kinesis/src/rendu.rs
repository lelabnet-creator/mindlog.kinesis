//! Le rendu : le fond, les fenêtres, la capture.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::gles::element::PixelShaderElement;
use smithay::backend::renderer::gles::{
    GlesRenderer, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::desktop::space::{SpaceRenderElements, space_render_elements};
use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle, Size, Transform};

use crate::etat::Kinesis;
use crate::{curseur, reglages};

/// Ce qu'on voit si le fond venait à manquer.
const VIDE: [f32; 4] = [0.05, 0.06, 0.07, 1.0];

smithay::backend::renderer::element::render_elements! {
    Element<=GlesRenderer>;
    Fenetre=SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>,
    Fond=PixelShaderElement,
    Curseur=curseur::Element,
}

/// Le fond de l'espace, dessiné par un shader attaché au plan.
pub struct Fond {
    element: PixelShaderElement,
    dessine: Option<(Point<i32, Logical>, Size<i32, Logical>)>,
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
        vue: Point<i32, Logical>,
        taille: Size<i32, Logical>,
        echelle: f64,
        ecart: f64,
        teintes: &reglages::Fond,
    ) {
        if self.dessine == Some((vue, taille)) {
            return;
        }
        self.dessine = Some((vue, taille));
        let cadre = [taille.w as f32, taille.h as f32];
        let ecart = ecart as f32;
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
        let vue = self.vue();
        self.espace.map_output(&self.sortie, vue);
        let plan = self.plan();
        let echelle = self.sortie.current_scale().fractional_scale();
        self.fond.suivre(
            vue,
            self.taille_vue(),
            echelle,
            plan.ecart,
            &self.reglages.fond,
        );
    }

    /// Rend et montre une image.
    pub fn image(&mut self) -> Result<()> {
        let en_route = self.avancer();
        self.cadrer();

        // L'image entière à chaque fois : la session réelle (DRM) tiendra l'âge de
        // ses tampons.
        let (espace, sortie, fond, suivi) =
            (&self.espace, &self.sortie, &self.fond, &mut self.degats);
        let curseur = &mut self.curseur;
        let echelle = sortie.current_scale().fractional_scale();
        let change = self.surface.dessiner(|moteur, tampon| {
            let mut elements = elements(moteur, espace, sortie, fond)?;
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
        if en_route {
            self.redessiner();
        }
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
        let echelle = self.sortie.current_scale().fractional_scale();
        let tampon_taille = (taille.w, taille.h).into();

        let moteur = self.surface.moteur();
        let mut texture: GlesTexture = moteur.create_buffer(Fourcc::Abgr8888, tampon_taille)?;
        let elements = elements(moteur, &self.espace, &self.sortie, &self.fond)?;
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

/// Ce qui compose l'image, du plus proche au plus lointain.
fn elements(
    moteur: &mut GlesRenderer,
    espace: &smithay::desktop::Space<smithay::desktop::Window>,
    sortie: &Output,
    fond: &Fond,
) -> Result<Vec<Element>> {
    let fenetres =
        space_render_elements(moteur, [espace], sortie, 1.0).context("sortie sans mode")?;
    Ok(fenetres
        .into_iter()
        .map(Element::from)
        .chain([Element::from(fond.element.clone())])
        .collect())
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
