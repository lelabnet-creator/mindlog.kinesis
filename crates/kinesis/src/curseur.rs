//! The cursor, when no host session draws it for us.

use std::collections::HashMap;

use anyhow::Result;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::utils::{IsAlive, Logical, Physical, Point, Transform};
use smithay::wayland::compositor::with_states;
use xcursor::CursorTheme;
use xcursor::parser::parse_xcursor;

/// The size of the cursor, in pixels.
const TAILLE: u32 = 24;

smithay::backend::renderer::element::render_elements! {
    pub Element<=GlesRenderer>;
    Dessin=MemoryRenderBufferRenderElement<GlesRenderer>,
    Client=WaylandSurfaceRenderElement<GlesRenderer>,
}

pub struct Curseur {
    /// Its place on the view.
    pub position: Point<f64, Logical>,
    pub image: CursorImageStatus,
    theme: CursorTheme,
    taille: u32,
    dessins: HashMap<CursorIcon, (MemoryRenderBuffer, Point<i32, Physical>)>,
}

impl Curseur {
    pub fn new(position: Point<f64, Logical>) -> Self {
        let theme = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        Self {
            position,
            image: CursorImageStatus::default_named(),
            theme: CursorTheme::load(&theme),
            taille: TAILLE,
            dessins: HashMap::new(),
        }
    }

    /// Takes another theme, or the same one at another size.
    pub fn switch_theme(&mut self, theme: &str, taille: u32) {
        if !theme.is_empty() {
            self.theme = CursorTheme::load(theme);
        }
        self.taille = taille;
        self.dessins.clear();
    }

    /// What must be drawn, above everything else.
    pub fn elements(&mut self, moteur: &mut GlesRenderer, echelle: f64) -> Result<Vec<Element>> {
        if let CursorImageStatus::Surface(surface) = &self.image
            && !surface.alive()
        {
            self.image = CursorImageStatus::default_named();
        }
        let place = self.position.to_physical(echelle).to_i32_round();
        match &self.image {
            CursorImageStatus::Hidden => Ok(Vec::new()),
            CursorImageStatus::Surface(surface) => {
                let pointe = with_states(surface, |etats| {
                    let donnees = etats.data_map.get::<CursorImageSurfaceData>()?;
                    Some(donnees.lock().ok()?.hotspot)
                });
                let pointe = pointe.unwrap_or_default().to_f64();
                let coin = place - pointe.to_physical(echelle).to_i32_round();
                Ok(render_elements_from_surface_tree(
                    moteur,
                    surface,
                    coin,
                    echelle,
                    1.0,
                    Kind::Cursor,
                ))
            }
            CursorImageStatus::Named(icone) => {
                let (dessin, pointe) = self
                    .dessins
                    .entry(*icone)
                    .or_insert_with(|| load_icon(&self.theme, *icone, self.taille));
                let element = MemoryRenderBufferRenderElement::from_buffer(
                    moteur,
                    (place - *pointe).to_f64(),
                    dessin,
                    None,
                    None,
                    None,
                    Kind::Cursor,
                )?;
                Ok(vec![element.into()])
            }
        }
    }
}

/// The drawing of this icon in the theme; failing that, an arrow of ours.
fn load_icon(
    theme: &CursorTheme,
    icone: CursorIcon,
    taille: u32,
) -> (MemoryRenderBuffer, Point<i32, Physical>) {
    let noms = [icone.name()]
        .into_iter()
        .chain(icone.alt_names().iter().copied())
        .chain(["default", "left_ptr"]);
    let image = noms
        .filter_map(|nom| std::fs::read(theme.load_icon(nom)?).ok())
        .filter_map(|contenu| parse_xcursor(&contenu))
        .flatten()
        .min_by_key(|image| image.size.abs_diff(taille));
    let (pixels, taille, pointe) = image.map_or_else(
        || (fallback_arrow(), (FLECHE as i32, FLECHE as i32), (0, 0)),
        |image| {
            let taille = (image.width as i32, image.height as i32);
            let pointe = (image.xhot as i32, image.yhot as i32);
            (image.pixels_rgba, taille, pointe)
        },
    );
    // xcursor files store their pixels little-endian ARGB.
    let dessin = MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Argb8888,
        taille,
        1,
        Transform::Normal,
        None,
    );
    (dessin, pointe.into())
}

const FLECHE: usize = 16;

/// A white triangle outlined in black, if the system has no cursor at all.
fn fallback_arrow() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(FLECHE * FLECHE * 4);
    for y in 0..FLECHE {
        for x in 0..FLECHE {
            let dedans = x + y < FLECHE;
            let bord = x == 0 || y == 0 || x + y + 1 == FLECHE;
            let teinte = if dedans && !bord { 255 } else { 0 };
            pixels.extend_from_slice(&[teinte, teinte, teinte, if dedans { 255 } else { 0 }]);
        }
    }
    pixels
}
