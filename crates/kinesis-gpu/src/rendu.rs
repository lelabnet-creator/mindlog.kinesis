//! The renderer: what Smithay asks of one, drawn by wgpu. An image is noted
//! down as it is asked for, and what is noted waits: the blur alone takes ten
//! images to make one, and a trip to the card costs more than drawing them.
//! Everything leaves at once, in a single hand-over with a single fence, when
//! an image others read is finished, when pixels come or go, or when someone
//! waits for one of them ([`Atelier`]).

use std::cell::OnceCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Range;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use smithay::backend::SwapBuffersError;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::backend::allocator::format::{FormatSet, get_bpp, has_alpha};
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::backend::renderer::gles::{Uniform, UniformName};
use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};
use smithay::backend::renderer::{
    Bind, Color32F, ContextId, DebugFlags, ExportMem, Frame, ImportDma, ImportDmaWl, ImportMem,
    ImportMemWl, Offscreen, Renderer, RendererSuper, Texture as _, TextureFilter, TextureMapping,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};
use smithay::wayland::compositor::SurfaceData;
use smithay::wayland::shm::{BufferAccessError, shm_format_to_fourcc, with_buffer_contents};
use tracing::error;

use crate::programmes::NOMBRES_AU_PLUS;
use crate::versements::{Place, Versements};
use crate::{Barriere, Carte, Emprunt, Partagee, Programme, format_of};

/// The formats pixels come in from memory: those GLES takes too.
const EN_MEMOIRE: &[Fourcc] = &[
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    Fourcc::Abgr2101010,
    Fourcc::Xbgr2101010,
    Fourcc::Abgr16161616f,
    Fourcc::Xbgr16161616f,
];

/// The size of `Pose` in `prelude.wgsl`.
const POSE: u64 = 96;

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("format {0} non géré")]
    Format(Fourcc),
    #[error("taille {0}x{1} impossible")]
    Taille(i32, i32),
    #[error("programme refusé : {0}")]
    Programme(String),
    #[error("nombre refusé par son programme : {0}")]
    Nombre(String),
    #[error("mémoire partagée : {0}")]
    Memoire(#[from] BufferAccessError),
    #[error("carte : {0:#}")]
    Carte(anyhow::Error),
}

impl From<anyhow::Error> for Erreur {
    fn from(erreur: anyhow::Error) -> Self {
        Self::Carte(erreur)
    }
}

impl From<Erreur> for SwapBuffersError {
    fn from(erreur: Erreur) -> Self {
        Self::TemporaryFailure(Box::new(erreur))
    }
}

/// An image on the card.
#[derive(Debug, Clone)]
pub struct Texture(Arc<Image>);

#[derive(Debug)]
struct Image {
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
    format: Fourcc,
    /// Its rows go from the bottom up.
    inverse: bool,
    partagee: Option<Partagee>,
    /// How the programs read it, for each pair of filters.
    liens: [OnceLock<wgpu::BindGroup>; 4],
}

impl smithay::backend::renderer::Texture for Texture {
    fn width(&self) -> u32 {
        self.0.texture.width()
    }

    fn height(&self) -> u32 {
        self.0.texture.height()
    }

    fn format(&self) -> Option<Fourcc> {
        Some(self.0.format)
    }
}

impl Texture {
    fn new(texture: wgpu::Texture, format: Fourcc, partagee: Option<Partagee>) -> Self {
        Self(Arc::new(Image {
            vue: texture.create_view(&Default::default()),
            texture,
            format,
            inverse: false,
            partagee,
            liens: Default::default(),
        }))
    }
}

/// An image being drawn into.
#[derive(Debug)]
pub struct Cible<'a> {
    texture: Texture,
    _tenue: PhantomData<&'a mut ()>,
}

impl smithay::backend::renderer::Texture for Cible<'_> {
    fn width(&self) -> u32 {
        self.texture.width()
    }

    fn height(&self) -> u32 {
        self.texture.height()
    }

    fn format(&self) -> Option<Fourcc> {
        self.texture.format()
    }
}

/// How the color of a quad meets what is under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Melange {
    Dessus,
    Remplace,
}

/// The renderer.
pub struct Rendu {
    carte: Arc<Carte>,
    atelier: Arc<Mutex<Atelier>>,
    contexte: ContextId<Texture>,
    uni: Programme,
    image: Programme,
    moules: HashMap<(usize, wgpu::TextureFormat, Melange), wgpu::RenderPipeline>,
    /// The layouts of the groups: the numbers, then a texture.
    groupes: [wgpu::BindGroupLayout; 2],
    filtres: [wgpu::Sampler; 4],
    /// What the numbers of one quad take, rounded up as the card wants.
    pas: usize,
    partages: HashMap<(WeakDmabuf, bool), Texture>,
    formats: [FormatSet; 2],
    reduction: TextureFilter,
    agrandissement: TextureFilter,
    seconde: Option<(Texture, TextureFilter)>,
    drapeaux: DebugFlags,
}

/// What is noted down and has not left for the card yet.
struct Atelier {
    carte: Arc<Carte>,
    etapes: Vec<Etape>,
    versements: Versements,
    nombres: Vec<u8>,
    morceaux: Vec<u8>,
    tampon_nombres: Reserve,
    tampon_morceaux: Reserve,
    groupe_nombres: wgpu::BindGroupLayout,
    lien_nombres: Option<wgpu::BindGroup>,
    /// The fences the next trip waits for.
    attendues: Vec<OwnedFd>,
    /// What those who hold an image waiting here will read.
    fin: Arc<Fin>,
}

/// The fence of a trip, once it left: none when it was done at once.
type Fin = OnceLock<Option<Barriere>>;

/// What the card does, in this order.
enum Etape {
    Dessin(Passe),
    /// New pixels in a texture.
    Versement {
        depuis: Place,
        pas: u32,
        vers: Texture,
        zone: Rectangle<i32, Buffer>,
    },
}

/// An image noted down.
struct Passe {
    cible: Texture,
    taille: Size<i32, Physical>,
    traits: Vec<Trait>,
    /// The textures it reads.
    images: Vec<Texture>,
}

/// The end of an image that may not have left yet: waiting for it sends it.
struct Promesse {
    atelier: Arc<Mutex<Atelier>>,
    fin: Arc<Fin>,
}

impl std::fmt::Debug for Promesse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Promesse").field(&self.fin).finish()
    }
}

impl Promesse {
    fn kept(&self) -> Option<&Barriere> {
        if self.fin.get().is_none() {
            lock(&self.atelier).send_or_tell();
        }
        self.fin.get().and_then(Option::as_ref)
    }
}

impl Fence for Promesse {
    fn is_signaled(&self) -> bool {
        self.kept().is_none_or(Fence::is_signaled)
    }

    fn wait(&self) -> Result<(), Interrupted> {
        self.kept().map_or(Ok(()), Fence::wait)
    }

    fn is_exportable(&self) -> bool {
        true
    }

    fn export(&self) -> Option<OwnedFd> {
        self.kept().and_then(Fence::export)
    }
}

fn lock(atelier: &Mutex<Atelier>) -> MutexGuard<'_, Atelier> {
    atelier.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Atelier {
    /// Sends all that waits; nothing, when nothing does.
    fn send(&mut self, suite: Option<(Vec<Texture>, wgpu::CommandBuffer)>) -> Result<(), Erreur> {
        if self.etapes.is_empty() && suite.is_none() {
            return Ok(());
        }
        let (autres, commande) = suite.unzip();
        let autres: Vec<Texture> = autres.unwrap_or_default();
        let fin = std::mem::take(&mut self.fin);
        let etapes = std::mem::take(&mut self.etapes);
        let partis = self.versements.close();
        let mut commandes = Vec::new();
        if !etapes.is_empty() {
            commandes.push(self.encode(&etapes));
        }
        self.nombres.clear();
        self.morceaux.clear();
        let mut images: Vec<&Texture> = Vec::new();
        for etape in &etapes {
            if let Etape::Dessin(passe) = etape {
                images.extend(passe.images.iter().chain([&passe.cible]));
            }
        }
        images.extend(&autres);
        commandes.extend(commande);
        let mut emprunts: Vec<Emprunt<'_>> = Vec::new();
        for tampon in images.iter().filter_map(|image| image.0.partagee.as_ref()) {
            if emprunts.iter().all(|un| un.tampon.image != tampon.image) {
                emprunts.push(Emprunt {
                    tampon,
                    apres: None,
                });
            }
        }
        let avant = std::mem::take(&mut self.attendues);
        let sortie = self.carte.submit_after(avant, emprunts, commandes);
        self.versements.recall(partis);
        // Lost or not, nobody is to wait for it any more.
        let (barriere, rendu) = match sortie {
            Ok(barriere) => (barriere.map(Barriere), Ok(())),
            Err(erreur) => (None, Err(erreur.into())),
        };
        let _ = fin.set(barriere);
        rendu
    }

    fn send_or_tell(&mut self) {
        if let Err(erreur) = self.send(None) {
            error!("image perdue : {erreur}");
        }
    }

    fn encode(&mut self, etapes: &[Etape]) -> wgpu::CommandBuffer {
        // The last numbers are read as a whole structure, however few.
        let fin = self.nombres.len() + NOMBRES_AU_PLUS as usize;
        self.nombres.resize(fin, 0);
        self.tampon_morceaux.write(&self.carte, &self.morceaux);
        let neuf = self.tampon_nombres.write(&self.carte, &self.nombres);
        let appareil = &self.carte.appareil;
        if neuf || self.lien_nombres.is_none() {
            let partie = |taille| {
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.tampon_nombres.tampon,
                    offset: 0,
                    size: std::num::NonZeroU64::new(taille),
                })
            };
            let parties = [partie(POSE), partie(NOMBRES_AU_PLUS)];
            self.lien_nombres = Some(bind_group(appareil, &self.groupe_nombres, parties));
        }
        let mut encodeur = appareil.create_command_encoder(&Default::default());
        for etape in etapes {
            let passe = match etape {
                Etape::Dessin(passe) => passe,
                Etape::Versement {
                    depuis,
                    pas,
                    vers,
                    zone,
                } => {
                    encodeur.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer: &depuis.tampon,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: depuis.debut,
                                bytes_per_row: Some(*pas),
                                rows_per_image: None,
                            },
                        },
                        corner(vers, *zone),
                        extent(zone.size),
                    );
                    continue;
                }
            };
            let mut dessin = encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &passe.cible.0.vue,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let (l, h) = (passe.taille.w as f32, passe.taille.h as f32);
            dessin.set_viewport(0.0, 0.0, l, h, 0.0, 1.0);
            dessin.set_vertex_buffer(0, self.tampon_morceaux.tampon.slice(..));
            let mut moule = None;
            for un in &passe.traits {
                if moule != Some(&un.moule) {
                    dessin.set_pipeline(&un.moule);
                    moule = Some(&un.moule);
                }
                dessin.set_bind_group(0, &self.lien_nombres, &[un.pose, un.nombres]);
                for (rang, texture) in un.textures.iter().enumerate() {
                    if texture.is_some() {
                        dessin.set_bind_group(1 + rang as u32, texture, &[]);
                    }
                }
                dessin.draw(0..4, un.morceaux.clone());
            }
        }
        encodeur.finish()
    }
}

impl std::fmt::Debug for Rendu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rendu")
            .field("carte", &self.carte.nom)
            .finish_non_exhaustive()
    }
}

/// A buffer written at every image, which grows when it must.
struct Reserve {
    tampon: wgpu::Buffer,
    usage: wgpu::BufferUsages,
}

impl Reserve {
    fn new(appareil: &wgpu::Device, usage: wgpu::BufferUsages, taille: u64) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        let tampon = appareil.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: taille,
            usage,
            mapped_at_creation: false,
        });
        Self { tampon, usage }
    }

    /// True when the buffer is a new one.
    fn write(&mut self, carte: &Carte, octets: &[u8]) -> bool {
        let voulue = octets.len() as u64;
        let grandie = voulue > self.tampon.size();
        if grandie {
            *self = Self::new(&carte.appareil, self.usage, voulue.next_power_of_two());
        }
        if !octets.is_empty() {
            carte.file.write_buffer(&self.tampon, 0, octets);
        }
        grandie
    }
}

fn filter_rank(reduction: TextureFilter, agrandissement: TextureFilter) -> usize {
    usize::from(reduction == TextureFilter::Linear)
        + 2 * usize::from(agrandissement == TextureFilter::Linear)
}

impl Rendu {
    pub fn new(carte: Carte) -> Result<Self, Erreur> {
        let carte = Arc::new(carte);
        let appareil = &carte.appareil;
        // By default wgpu stops the program at the first mistake: here, an
        // image is lost and the session goes on.
        appareil.on_uncaptured_error(Arc::new(|erreur: wgpu::Error| error!("wgpu : {erreur}")));
        let nombres = |binding, taille| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: std::num::NonZeroU64::new(taille),
            },
            count: None,
        };
        let lue = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let groupes = [
            [nombres(0, POSE), nombres(1, NOMBRES_AU_PLUS)],
            [
                lue(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                lue(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        ]
        .map(|entrees| {
            appareil.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &entrees,
            })
        });
        let filtres = std::array::from_fn(|rang| {
            let sorte = |lisse| {
                if lisse {
                    wgpu::FilterMode::Linear
                } else {
                    wgpu::FilterMode::Nearest
                }
            };
            appareil.create_sampler(&wgpu::SamplerDescriptor {
                min_filter: sorte(rang & 1 != 0),
                mag_filter: sorte(rang & 2 != 0),
                ..Default::default()
            })
        });
        let uni = Programme::new(appareil, UNI, &[], 0, None)?;
        let image = Programme::new(appareil, IMAGE, &[], 1, None)?;
        let pas = appareil.limits().min_uniform_buffer_offset_alignment as usize;
        let formats = [false, true].map(|cible| {
            let codes = EN_MEMOIRE.iter().copied();
            codes
                .flat_map(|code| {
                    let rangements = carte.modifiers(code, cible).into_iter();
                    rangements.map(move |(modifier, _)| Format { code, modifier })
                })
                .collect()
        });
        Ok(Self {
            atelier: Arc::new(Mutex::new(Atelier {
                etapes: Vec::new(),
                versements: Versements::default(),
                nombres: Vec::new(),
                morceaux: Vec::new(),
                tampon_nombres: Reserve::new(appareil, wgpu::BufferUsages::UNIFORM, 64 * 1024),
                tampon_morceaux: Reserve::new(appareil, wgpu::BufferUsages::VERTEX, 16 * 1024),
                groupe_nombres: groupes[0].clone(),
                lien_nombres: None,
                attendues: Vec::new(),
                fin: Arc::default(),
                carte: carte.clone(),
            })),
            pas,
            contexte: ContextId::new(),
            uni,
            image,
            moules: HashMap::new(),
            groupes,
            filtres,
            partages: HashMap::new(),
            formats,
            reduction: TextureFilter::Linear,
            agrandissement: TextureFilter::Linear,
            seconde: None,
            drapeaux: DebugFlags::empty(),
            carte,
        })
    }

    pub fn card(&self) -> &Carte {
        &self.carte
    }

    /// Sends what waits. To call before anything leaves for the clients: a
    /// buffer given back to one of them may be drawn over at once.
    pub fn flush(&mut self) {
        lock(&self.atelier).send_or_tell();
    }

    /// What the card draws into and others read.
    pub fn render_formats(&self) -> &FormatSet {
        &self.formats[1]
    }

    /// Compiles a program that reads no texture.
    pub fn pixel_program(
        &mut self,
        source: &str,
        nombres: &[UniformName<'_>],
    ) -> Result<Programme, Erreur> {
        Programme::new(&self.carte.appareil, source, nombres, 0, None)
    }

    /// Compiles a program that reads one, or two.
    pub fn texture_program(
        &mut self,
        source: &str,
        nombres: &[UniformName<'_>],
        seconde: Option<&str>,
    ) -> Result<Programme, Erreur> {
        let textures = 1 + usize::from(seconde.is_some());
        Programme::new(&self.carte.appareil, source, nombres, textures, seconde)
    }

    /// The second texture of the programs that read two.
    pub fn attach_second(&mut self, texture: &Texture, filtre: TextureFilter) {
        self.seconde = Some((texture.clone(), filtre));
    }

    /// A texture other programs can hold, in one of these layouts.
    pub fn create_shared(
        &mut self,
        format: Fourcc,
        taille: Size<i32, Physical>,
        modificateurs: &[Modifier],
    ) -> Result<(Texture, Dmabuf), Erreur> {
        let (largeur, hauteur) = sizes(taille.w, taille.h)?;
        let (partagee, tampon) =
            self.carte
                .create_shared((largeur, hauteur), format, modificateurs)?;
        let texture = Texture::new(partagee.texture.clone(), format, Some(partagee));
        Ok((texture, tampon))
    }

    fn create_texture(
        &self,
        format: Fourcc,
        (largeur, hauteur): (i32, i32),
        usage: wgpu::TextureUsages,
    ) -> Result<Texture, Erreur> {
        let (width, height) = sizes(largeur, hauteur)?;
        let plus = self.carte.appareil.limits().max_texture_dimension_2d;
        if width.max(height) > plus {
            return Err(Erreur::Taille(largeur, hauteur));
        }
        let genre = format_of(format).ok_or(Erreur::Format(format))?;
        let texture = self
            .carte
            .appareil
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: genre,
                usage: usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
        Ok(Texture::new(texture, format, None))
    }

    /// Puts pixels in this part of a texture. `octets` starts at the first
    /// pixel of the texture, `ligne` bytes to a row.
    fn upload(
        &self,
        texture: &Texture,
        octets: &[u8],
        ligne: usize,
        zone: Rectangle<i32, Buffer>,
    ) -> Result<(), Erreur> {
        let tout = Rectangle::from_size(texture.size());
        let Some(zone) = zone.intersection(tout).filter(|zone| !zone.is_empty()) else {
            return Ok(());
        };
        let un = get_bpp(texture.0.format).ok_or(Erreur::Format(texture.0.format))? / 8;
        let (x, y) = (zone.loc.x as usize, zone.loc.y as usize);
        let (l, h) = (zone.size.w as usize, zone.size.h as usize);
        let debut = y * ligne + x * un;
        let fin = debut + (h - 1) * ligne + l * un;
        let octets = octets
            .get(debut..fin)
            .ok_or(Erreur::Taille(zone.size.w, zone.size.h))?;
        let pas = (l * un).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let mut atelier = lock(&self.atelier);
        let rangees = (ligne, l * un, pas);
        let depuis = atelier
            .versements
            .put(&self.carte.appareil, octets, rangees)?;
        // In its place among the drawings: those of before read the pixels
        // of before.
        atelier.etapes.push(Etape::Versement {
            depuis,
            pas: pas as u32,
            vers: texture.clone(),
            zone,
        });
        Ok(())
    }

    fn import(&mut self, tampon: &Dmabuf, cible: bool) -> Result<Texture, Erreur> {
        let cle = (tampon.weak(), cible);
        if let Some(texture) = self.partages.get(&cle) {
            return Ok(texture.clone());
        }
        self.partages.retain(|(tampon, _), _| !tampon.is_gone());
        let partagee = self.carte.import(tampon, cible)?;
        let mut texture = Texture::new(
            partagee.texture.clone(),
            tampon.format().code,
            Some(partagee),
        );
        if let Some(image) = Arc::get_mut(&mut texture.0) {
            image.inverse = tampon.y_inverted();
        }
        self.partages.insert(cle, texture.clone());
        Ok(texture)
    }

    /// The program as this target and this blend want it, made once.
    fn pipeline(
        &mut self,
        programme: &Programme,
        format: wgpu::TextureFormat,
        melange: Melange,
    ) -> wgpu::RenderPipeline {
        let cle = (programme.0.rang, format, melange);
        if let Some(moule) = self.moules.get(&cle) {
            return moule.clone();
        }
        let appareil = &self.carte.appareil;
        let [nombres, image] = &self.groupes;
        let groupes = [Some(nombres), Some(image), Some(image)];
        let agencement = appareil.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &groupes[..=programme.0.textures],
            immediate_size: 0,
        });
        let moule = appareil.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&agencement),
            vertex: wgpu::VertexState {
                module: &programme.0.module,
                entry_point: Some("sommet"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &programme.0.module,
                entry_point: Some("point"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: match melange {
                        Melange::Dessus => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        Melange::Remplace => None,
                    },
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.moules.insert(cle, moule.clone());
        moule
    }

    fn link(&self, texture: &Texture, filtre: usize) -> wgpu::BindGroup {
        let faire = || {
            let entrees = [
                wgpu::BindingResource::TextureView(&texture.0.vue),
                wgpu::BindingResource::Sampler(&self.filtres[filtre]),
            ];
            bind_group(&self.carte.appareil, &self.groupes[1], entrees)
        };
        texture.0.liens[filtre].get_or_init(faire).clone()
    }

    /// Reads this part of an image back.
    fn read(
        &mut self,
        source: &Texture,
        zone: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<Copie, Erreur> {
        let genre = format_of(format).ok_or(Erreur::Format(format))?;
        let un = get_bpp(format).ok_or(Erreur::Format(format))? / 8;
        let tout = Rectangle::from_size(source.size());
        if zone.is_empty() || !tout.contains_rect(zone) {
            return Err(Erreur::Taille(zone.size.w, zone.size.h));
        }
        // In another order of colors, or without the transparency it does
        // not have: the card converts it.
        let sans_alpha = !has_alpha(source.0.format) && has_alpha(format);
        let (image, zone) = if source.0.texture.format() != genre || sans_alpha {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let mut autre = self.create_texture(format, (zone.size.w, zone.size.h), usage)?;
            let taille = Size::<i32, Physical>::from((zone.size.w, zone.size.h));
            let entier = Rectangle::from_size(taille);
            let programme = self.image.clone();
            let mut cible = self.bind(&mut autre)?;
            let mut trame = self.render(&mut cible, taille, Transform::Normal)?;
            let lue = zone.to_f64();
            trame.quad(
                (&programme, Melange::Remplace, &[]),
                Some(source),
                (lue, entier, source.size(), Transform::Normal),
                &[entier],
                (1.0, Color32F::TRANSPARENT),
            )?;
            let _ = trame.finish()?;
            (autre, Rectangle::from_size(zone.size))
        } else {
            (source.clone(), zone)
        };
        let (l, h) = (zone.size.w as usize, zone.size.h as usize);
        let pas = (l * un).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let tampon = self.carte.appareil.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (pas * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encodeur = self
            .carte
            .appareil
            .create_command_encoder(&Default::default());
        encodeur.copy_texture_to_buffer(
            corner(&image, zone),
            wgpu::TexelCopyBufferInfo {
                buffer: &tampon,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pas as u32),
                    rows_per_image: None,
                },
            },
            extent(zone.size),
        );
        lock(&self.atelier).send(Some((vec![image], encodeur.finish())))?;
        Ok(Copie {
            tampon,
            format,
            taille: zone.size,
            ligne: l * un,
            pas,
            octets: OnceCell::new(),
        })
    }
}

fn corner(texture: &Texture, zone: Rectangle<i32, Buffer>) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo {
        texture: &texture.0.texture,
        mip_level: 0,
        origin: wgpu::Origin3d {
            x: zone.loc.x as u32,
            y: zone.loc.y as u32,
            z: 0,
        },
        aspect: wgpu::TextureAspect::All,
    }
}

fn extent(taille: Size<i32, Buffer>) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: taille.w as u32,
        height: taille.h as u32,
        depth_or_array_layers: 1,
    }
}

fn bind_group(
    appareil: &wgpu::Device,
    agencement: &wgpu::BindGroupLayout,
    entrees: [wgpu::BindingResource<'_>; 2],
) -> wgpu::BindGroup {
    let [premiere, seconde] = entrees;
    appareil.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: agencement,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: premiere,
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: seconde,
            },
        ],
    })
}

fn sizes(largeur: i32, hauteur: i32) -> Result<(u32, u32), Erreur> {
    match (u32::try_from(largeur), u32::try_from(hauteur)) {
        (Ok(l), Ok(h)) if l > 0 && h > 0 => Ok((l, h)),
        _ => Err(Erreur::Taille(largeur, hauteur)),
    }
}

const UNI: &str = "
@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    return pose.couleur;
}
";

const IMAGE: &str = "
@fragment
fn point(s: Sommet) -> @location(0) vec4<f32> {
    return lire(s.v_coords) * pose.alpha;
}
";

impl RendererSuper for Rendu {
    type Error = Erreur;
    type TextureId = Texture;
    type Framebuffer<'a> = Cible<'a>;
    type Frame<'frame, 'buffer>
        = Trame<'frame, 'buffer>
    where
        'buffer: 'frame;
}

impl Renderer for Rendu {
    fn context_id(&self) -> ContextId<Texture> {
        self.contexte.clone()
    }

    fn downscale_filter(&mut self, filtre: TextureFilter) -> Result<(), Erreur> {
        self.reduction = filtre;
        Ok(())
    }

    fn upscale_filter(&mut self, filtre: TextureFilter) -> Result<(), Erreur> {
        self.agrandissement = filtre;
        Ok(())
    }

    fn set_debug_flags(&mut self, drapeaux: DebugFlags) {
        self.drapeaux = drapeaux;
    }

    fn debug_flags(&self) -> DebugFlags {
        self.drapeaux
    }

    fn render<'frame, 'buffer>(
        &'frame mut self,
        cible: &'frame mut Cible<'buffer>,
        taille: Size<i32, Physical>,
        transform: Transform,
    ) -> Result<Trame<'frame, 'buffer>, Erreur>
    where
        'buffer: 'frame,
    {
        // The size is the one of the target; a turned scene has its own.
        let scene = transform.transform_size(taille);
        let droite = Affine([
            2.0 / f64::from(scene.w),
            0.0,
            0.0,
            -2.0 / f64::from(scene.h),
            -1.0,
            1.0,
        ]);
        let tour = transform.matrix().to_cols_array().map(f64::from);
        Ok(Trame {
            vue: Affine(tour).after(droite),
            transform,
            scene,
            taille,
            traits: Vec::new(),
            nombres: Vec::new(),
            morceaux: Vec::new(),
            images: Vec::new(),
            cible,
            rendu: self,
        })
    }

    fn wait(&mut self, barriere: &SyncPoint) -> Result<(), Erreur> {
        if barriere.is_reached() {
            return Ok(());
        }
        match barriere.export() {
            Some(fd) => lock(&self.atelier).attendues.push(fd),
            None => {
                let _ = barriere.wait();
            }
        }
        Ok(())
    }

    fn cleanup_texture_cache(&mut self) -> Result<(), Erreur> {
        self.partages.retain(|(tampon, _), _| !tampon.is_gone());
        Ok(())
    }
}

/// From a place to another: the two columns, then the shift.
#[derive(Debug, Clone, Copy)]
struct Affine([f64; 6]);

impl Affine {
    /// This one, once the other is done.
    fn after(self, Self([a, b, c, d, x, y]): Self) -> Self {
        let Self([e, f, g, h, u, v]) = self;
        Self([
            e * a + g * b,
            f * a + h * b,
            e * c + g * d,
            f * c + h * d,
            e * x + g * y + u,
            f * x + h * y + v,
        ])
    }

    fn rows(self) -> [f32; 8] {
        let Self([a, b, c, d, x, y]) = self;
        [a, c, x, 0.0, b, d, y, 0.0].map(|un| un as f32)
    }
}

/// One call to the card.
struct Trait {
    moule: wgpu::RenderPipeline,
    textures: [Option<wgpu::BindGroup>; 2],
    pose: u32,
    nombres: u32,
    morceaux: Range<u32>,
}

/// An image being drawn.
pub struct Trame<'frame, 'buffer> {
    rendu: &'frame mut Rendu,
    cible: &'frame mut Cible<'buffer>,
    /// From the scene to the target.
    vue: Affine,
    transform: Transform,
    scene: Size<i32, Physical>,
    taille: Size<i32, Physical>,
    traits: Vec<Trait>,
    nombres: Vec<u8>,
    morceaux: Vec<u8>,
    /// The textures the image uses.
    images: Vec<Texture>,
}

impl std::fmt::Debug for Trame<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trame")
            .field("traits", &self.traits.len())
            .finish_non_exhaustive()
    }
}

/// What part of a texture shows, where, out of which size, and turned how.
type Lecture = (
    Rectangle<f64, Buffer>,
    Rectangle<i32, Physical>,
    Size<i32, Buffer>,
    Transform,
);

/// From a place of the quad to the texture: the same steps as Smithay's GLES
/// renderer, for the same pixels.
fn reading((src, dest, texture, transform): Lecture, inverse: bool) -> Affine {
    let tournee = transform.transform_size(src.size);
    let (w, h) = (tournee.w, tournee.h);
    let echelle = Affine([
        w / f64::from(dest.size.w),
        0.0,
        0.0,
        h / f64::from(dest.size.h),
        0.0,
        0.0,
    ]);
    let tour = Affine(transform.matrix().to_cols_array().map(f64::from));
    let (x, y) = match transform {
        Transform::Normal | Transform::Flipped90 => (0.0, 0.0),
        Transform::_90 => (0.0, w),
        Transform::_180 => (w, h),
        Transform::_270 => (h, 0.0),
        Transform::Flipped => (w, 0.0),
        Transform::Flipped180 => (0.0, h),
        Transform::Flipped270 => (h, w),
    };
    let coin = Affine([1.0, 0.0, 0.0, 1.0, x + src.loc.x, y + src.loc.y]);
    let part = Affine([
        1.0 / f64::from(texture.w),
        0.0,
        0.0,
        1.0 / f64::from(texture.h),
        0.0,
        0.0,
    ]);
    let lue = part.after(coin.after(tour.after(echelle)));
    if inverse {
        Affine([1.0, 0.0, 0.0, -1.0, 0.0, 1.0]).after(lue)
    } else {
        lue
    }
}

impl Trame<'_, '_> {
    /// Notes a quad down: the places of it that changed, drawn by a program.
    fn quad(
        &mut self,
        (programme, melange, nombres): (&Programme, Melange, &[Uniform<'_>]),
        texture: Option<&Texture>,
        lecture: Lecture,
        degats: &[Rectangle<i32, Physical>],
        (alpha, couleur): (f32, Color32F),
    ) -> Result<(), Erreur> {
        let (src, dest, ..) = lecture;
        if dest.is_empty() || (texture.is_some() && src.is_empty()) {
            return Ok(());
        }
        let debut = (self.morceaux.len() / 16) as u32;
        for degat in degats {
            let entier = Rectangle::from_size(dest.size);
            let Some(morceau) = degat.intersection(entier).filter(|un| !un.is_empty()) else {
                continue;
            };
            let (ou, taille) = (morceau.loc, morceau.size);
            for un in [ou.x, ou.y, taille.w, taille.h] {
                self.morceaux.extend((un as f32).to_ne_bytes());
            }
        }
        let morceaux = debut..(self.morceaux.len() / 16) as u32;
        if morceaux.is_empty() {
            return Ok(());
        }

        let coin = Affine([
            1.0,
            0.0,
            0.0,
            1.0,
            f64::from(dest.loc.x),
            f64::from(dest.loc.y),
        ]);
        let inverse = texture.is_some_and(|texture| texture.0.inverse);
        let sans_alpha = texture.is_some_and(|texture| !has_alpha(texture.0.format));
        let taille = lecture.2;
        let reste = [
            taille.w as f32,
            taille.h as f32,
            alpha,
            f32::from(u8::from(sans_alpha)),
        ];
        let pose = self.align();
        let pose_lignes = self.vue.after(coin).rows();
        let lue = reading(lecture, inverse).rows();
        for un in [&pose_lignes[..], &lue, &couleur.components(), &reste].concat() {
            self.nombres.extend(un.to_ne_bytes());
        }
        let place = self.align();
        programme.pack(nombres, &mut self.nombres)?;

        let format = self.cible.texture.0.texture.format();
        let moule = self.rendu.pipeline(programme, format, melange);
        let filtre = filter_rank(self.rendu.reduction, self.rendu.agrandissement);
        let mut textures = [None, None];
        if let Some(texture) = texture {
            textures[0] = Some(self.rendu.link(texture, filtre));
            self.images.push(texture.clone());
        }
        if programme.0.textures > 1 {
            let manque = || Erreur::Programme("sans sa seconde texture".to_owned());
            let (seconde, filtre) = self.rendu.seconde.clone().ok_or_else(manque)?;
            textures[1] = Some(self.rendu.link(&seconde, filter_rank(filtre, filtre)));
            self.images.push(seconde);
        }
        self.traits.push(Trait {
            moule,
            textures,
            pose,
            nombres: place,
            morceaux,
        });
        Ok(())
    }

    fn align(&mut self) -> u32 {
        let ici = self.nombres.len().next_multiple_of(self.rendu.pas);
        self.nombres.resize(ici, 0);
        ici as u32
    }

    /// Draws a texture, through a program of ours if there is one.
    #[allow(clippy::too_many_arguments)]
    pub fn render_texture_from_to(
        &mut self,
        texture: &Texture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        transform: Transform,
        alpha: f32,
        programme: Option<&Programme>,
        nombres: &[Uniform<'_>],
    ) -> Result<(), Erreur> {
        let lecture = (src, dst, texture.size(), transform);
        let couleur = (alpha, Color32F::TRANSPARENT);
        // Where nothing shows through, the card need not read what is under.
        let (mut dessus, mut remplace) = (degats.to_vec(), Vec::new());
        if programme.is_none() && !has_alpha(texture.0.format) && alpha == 1.0 {
            remplace = std::mem::take(&mut dessus);
        } else if alpha == 1.0 && !opaques.is_empty() {
            dessus = Rectangle::subtract_rects_many_in_place(dessus, opaques.iter().copied());
            remplace =
                Rectangle::subtract_rects_many(degats.iter().copied(), dessus.iter().copied());
        }
        let simple = self.rendu.image.clone();
        let programme = programme.unwrap_or(&simple);
        for (melange, places) in [(Melange::Dessus, dessus), (Melange::Remplace, remplace)] {
            if !places.is_empty() {
                let moyen = (programme, melange, nombres);
                self.quad(moyen, Some(texture), lecture, &places, couleur)?;
            }
        }
        Ok(())
    }

    /// Draws a program that reads no texture.
    #[allow(clippy::too_many_arguments)]
    pub fn render_pixel_shader_to(
        &mut self,
        programme: &Programme,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        taille: Size<i32, Buffer>,
        degats: Option<&[Rectangle<i32, Physical>]>,
        alpha: f32,
        nombres: &[Uniform<'_>],
    ) -> Result<(), Erreur> {
        let tout = [Rectangle::from_size(dst.size)];
        self.quad(
            (programme, Melange::Dessus, nombres),
            None,
            (src, dst, taille, Transform::Normal),
            degats.unwrap_or(&tout),
            (alpha, Color32F::TRANSPARENT),
        )
    }

    fn solid(
        &mut self,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        couleur: Color32F,
        melange: Melange,
    ) -> Result<(), Erreur> {
        let programme = self.rendu.uni.clone();
        let un = Rectangle::from_size((1.0, 1.0).into());
        let lecture = (un, dst, (1, 1).into(), Transform::Normal);
        let moyen = (&programme, melange, &[][..]);
        self.quad(moyen, None, lecture, degats, (1.0, couleur))
    }
}

impl Frame for Trame<'_, '_> {
    type Error = Erreur;
    type TextureId = Texture;

    fn context_id(&self) -> ContextId<Texture> {
        self.rendu.contexte.clone()
    }

    fn clear(
        &mut self,
        couleur: Color32F,
        places: &[Rectangle<i32, Physical>],
    ) -> Result<(), Erreur> {
        let tout = Rectangle::from_size(self.scene);
        self.solid(tout, places, couleur, Melange::Remplace)
    }

    fn draw_solid(
        &mut self,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        couleur: Color32F,
    ) -> Result<(), Erreur> {
        let melange = if couleur.is_opaque() {
            Melange::Remplace
        } else {
            Melange::Dessus
        };
        self.solid(dst, degats, couleur, melange)
    }

    fn render_texture_from_to(
        &mut self,
        texture: &Texture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        degats: &[Rectangle<i32, Physical>],
        opaques: &[Rectangle<i32, Physical>],
        transform: Transform,
        alpha: f32,
    ) -> Result<(), Erreur> {
        self.render_texture_from_to(
            texture,
            src,
            dst,
            degats,
            opaques,
            transform,
            alpha,
            None,
            &[],
        )
    }

    fn transformation(&self) -> Transform {
        self.transform
    }

    fn output_size(&self) -> Size<i32, Physical> {
        self.scene
    }

    fn wait(&mut self, barriere: &SyncPoint) -> Result<(), Erreur> {
        self.rendu.wait(barriere)
    }

    fn finish(mut self) -> Result<SyncPoint, Erreur> {
        if self.traits.is_empty() {
            return Ok(SyncPoint::signaled());
        }
        let mut atelier = lock(&self.rendu.atelier);
        // Its numbers go after those of the others.
        let debut = atelier.nombres.len().next_multiple_of(self.rendu.pas);
        atelier.nombres.resize(debut, 0);
        atelier.nombres.append(&mut self.nombres);
        let rang = (atelier.morceaux.len() / 16) as u32;
        atelier.morceaux.append(&mut self.morceaux);
        for un in &mut self.traits {
            un.pose += debut as u32;
            un.nombres += debut as u32;
            un.morceaux = un.morceaux.start + rang..un.morceaux.end + rang;
        }
        let fin = atelier.fin.clone();
        let cible = self.cible.texture.clone();
        let dehors = cible.0.partagee.is_some();
        atelier.etapes.push(Etape::Dessin(Passe {
            cible,
            taille: self.taille,
            traits: self.traits,
            images: self.images,
        }));
        // Others read it: it does not wait.
        if dehors {
            atelier.send(None)?;
        }
        drop(atelier);
        let atelier = self.rendu.atelier.clone();
        Ok(Promesse { atelier, fin }.into())
    }
}

impl Bind<Texture> for Rendu {
    fn bind<'a>(&mut self, texture: &'a mut Texture) -> Result<Cible<'a>, Erreur> {
        Ok(Cible {
            texture: texture.clone(),
            _tenue: PhantomData,
        })
    }
}

impl Bind<Dmabuf> for Rendu {
    fn bind<'a>(&mut self, tampon: &'a mut Dmabuf) -> Result<Cible<'a>, Erreur> {
        Ok(Cible {
            texture: self.import(tampon, true)?,
            _tenue: PhantomData,
        })
    }

    fn supported_formats(&self) -> Option<FormatSet> {
        Some(self.formats[1].clone())
    }
}

impl Offscreen<Texture> for Rendu {
    fn create_buffer(
        &mut self,
        format: Fourcc,
        taille: Size<i32, Buffer>,
    ) -> Result<Texture, Erreur> {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        self.create_texture(format, (taille.w, taille.h), usage)
    }
}

impl ImportMem for Rendu {
    fn import_memory(
        &mut self,
        octets: &[u8],
        format: Fourcc,
        taille: Size<i32, Buffer>,
        inverse: bool,
    ) -> Result<Texture, Erreur> {
        if !EN_MEMOIRE.contains(&format) {
            return Err(Erreur::Format(format));
        }
        let usage = wgpu::TextureUsages::COPY_DST;
        let mut texture = self.create_texture(format, (taille.w, taille.h), usage)?;
        if let Some(image) = Arc::get_mut(&mut texture.0) {
            image.inverse = inverse;
        }
        self.update_memory(&texture, octets, Rectangle::from_size(taille))?;
        Ok(texture)
    }

    fn update_memory(
        &mut self,
        texture: &Texture,
        octets: &[u8],
        zone: Rectangle<i32, Buffer>,
    ) -> Result<(), Erreur> {
        let un = get_bpp(texture.0.format).ok_or(Erreur::Format(texture.0.format))? / 8;
        self.upload(texture, octets, texture.width() as usize * un, zone)
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        Box::new(EN_MEMOIRE.iter().copied())
    }
}

impl ImportMemWl for Rendu {
    fn import_shm_buffer(
        &mut self,
        tampon: &WlBuffer,
        surface: Option<&SurfaceData>,
        degats: &[Rectangle<i32, Buffer>],
    ) -> Result<Texture, Erreur> {
        // The texture of a surface stays from one buffer to the next: only
        // what changed goes to the card.
        type Gardees = Mutex<HashMap<ContextId<Texture>, Texture>>;
        let gardees = surface.map(|surface| {
            surface
                .data_map
                .get_or_insert_threadsafe(Gardees::default)
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        });
        with_buffer_contents(tampon, |pointeur, longueur, donnees| {
            let refus = Erreur::Taille(donnees.width, donnees.height);
            let format = shm_format_to_fourcc(donnees.format)
                .filter(|format| EN_MEMOIRE.contains(format))
                .ok_or(Erreur::Format(Fourcc::Argb8888))?;
            let un = get_bpp(format).ok_or(Erreur::Format(format))? / 8;
            let (width, height) = sizes(donnees.width, donnees.height)?;
            let (Ok(debut), Ok(ligne)) = (
                usize::try_from(donnees.offset),
                usize::try_from(donnees.stride),
            ) else {
                return Err(refus);
            };
            let utiles = (height as usize - 1) * ligne + width as usize * un;
            if ligne < width as usize * un || debut + utiles > longueur {
                return Err(refus);
            }
            // SAFETY: the bounds were just checked, and the pool stays mapped
            // while this closure runs. The client may write meanwhile, which
            // shared memory allows: the pixels are torn, nothing else.
            #[allow(unsafe_code)]
            let octets = unsafe { std::slice::from_raw_parts(pointeur.add(debut), utiles) };

            let taille = Size::<i32, Buffer>::from((donnees.width, donnees.height));
            let tout = [Rectangle::from_size(taille)];
            let mut gardees = gardees;
            let gardee = gardees
                .as_ref()
                .and_then(|gardees| gardees.get(&self.contexte).cloned())
                .filter(|texture| texture.size() == taille && texture.0.format == format);
            let (texture, places) = match gardee {
                Some(texture) if degats.is_empty() => (texture, &tout[..]),
                Some(texture) => (texture, degats),
                None => {
                    let usage = wgpu::TextureUsages::COPY_DST;
                    let neuve = self.create_texture(format, (taille.w, taille.h), usage)?;
                    if let Some(gardees) = &mut gardees {
                        gardees.insert(self.contexte.clone(), neuve.clone());
                    }
                    (neuve, &tout[..])
                }
            };
            for place in places {
                self.upload(&texture, octets, ligne, *place)?;
            }
            Ok(texture)
        })?
    }
}

impl ImportDma for Rendu {
    fn dmabuf_formats(&self) -> FormatSet {
        self.formats[0].clone()
    }

    fn import_dmabuf(
        &mut self,
        tampon: &Dmabuf,
        _: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<Texture, Erreur> {
        self.import(tampon, false)
    }
}

impl ImportDmaWl for Rendu {}

/// Pixels on their way back from the card.
#[derive(Debug)]
pub struct Copie {
    tampon: wgpu::Buffer,
    format: Fourcc,
    taille: Size<i32, Buffer>,
    /// The bytes of a row, and from one row to the next on the card.
    ligne: usize,
    pas: usize,
    octets: OnceCell<Vec<u8>>,
}

impl smithay::backend::renderer::Texture for Copie {
    fn width(&self) -> u32 {
        self.taille.w as u32
    }

    fn height(&self) -> u32 {
        self.taille.h as u32
    }

    fn format(&self) -> Option<Fourcc> {
        Some(self.format)
    }
}

impl TextureMapping for Copie {
    fn flipped(&self) -> bool {
        false
    }
}

impl ExportMem for Rendu {
    type TextureMapping = Copie;

    fn copy_framebuffer(
        &mut self,
        cible: &Cible<'_>,
        zone: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<Copie, Erreur> {
        let texture = cible.texture.clone();
        self.read(&texture, zone, format)
    }

    fn copy_texture(
        &mut self,
        texture: &Texture,
        zone: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<Copie, Erreur> {
        self.read(texture, zone, format)
    }

    fn can_read_texture(&mut self, _: &Texture) -> Result<bool, Erreur> {
        Ok(true)
    }

    fn map_texture<'a>(&mut self, copie: &'a Copie) -> Result<&'a [u8], Erreur> {
        if let Some(octets) = copie.octets.get() {
            return Ok(octets);
        }
        let perdue = || Erreur::Carte(anyhow::anyhow!("image non relue"));
        copie
            .tampon
            .slice(..)
            .map_async(wgpu::MapMode::Read, |_| ());
        let attente = self
            .carte
            .appareil
            .poll(wgpu::PollType::wait_indefinitely());
        attente.map_err(|erreur| Erreur::Carte(erreur.into()))?;
        let octets = {
            let lus = copie
                .tampon
                .slice(..)
                .get_mapped_range()
                .map_err(|_| perdue())?;
            let lignes = lus.chunks(copie.pas).map(|ligne| &ligne[..copie.ligne]);
            lignes.collect::<Vec<_>>().concat()
        };
        copie.tampon.unmap();
        Ok(copie.octets.get_or_init(|| octets))
    }
}
