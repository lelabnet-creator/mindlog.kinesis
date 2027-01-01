//! The card, opened through Vulkan.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::future::Future;
use std::pin::pin;
use std::task::{Context as Tache, Poll, Waker};

use anyhow::{Context, Result, bail};
use ash::{ext, khr, vk};
use smithay::backend::drm::DrmNode;
use tracing::info;
use wgpu::hal::api::Vulkan;

use crate::barrieres::Semaphores;

/// What the card must know beyond what wgpu asks: fences that travel as file
/// descriptors.
const BARRIERES: &CStr = khr::external_semaphore_fd::NAME;
/// Buffers that leave for another driver, and come back.
const ETRANGERS: &CStr = ext::queue_family_foreign::NAME;

/// A card, and what draws on it.
pub struct Carte {
    pub appareil: wgpu::Device,
    pub file: wgpu::Queue,
    /// The node clients draw through, if the card says it.
    pub node: Option<DrmNode>,
    /// Its name, for the journal.
    pub nom: String,
    pub(crate) brut: Brut,
    pub(crate) semaphores: Semaphores,
}

/// The Vulkan under wgpu. These handles live as long as the device, which
/// [`Carte`] holds.
pub(crate) struct Brut {
    pub appareil: ash::Device,
    pub physique: vk::PhysicalDevice,
    pub instance: ash::Instance,
    pub famille: u32,
    /// Who holds a shared buffer while we do not.
    pub dehors: u32,
    pub memoire: khr::external_memory_fd::Device,
    pub semaphore: khr::external_semaphore_fd::Device,
    pub modificateurs: ext::image_drm_format_modifier::Device,
}

impl Carte {
    /// Opens the card of this node, or the first one able to share its
    /// buffers.
    pub fn open(noeud: Option<DrmNode>) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            flags: wgpu::InstanceFlags::empty().with_env(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adaptateurs = at_once(instance.enumerate_adapters(wgpu::Backends::VULKAN))?;
        let mut refus = Vec::new();
        for adaptateur in &adaptateurs {
            let nom = adaptateur.get_info().name;
            if noeud.is_some_and(|noeud| !is_card(adaptateur, noeud)) {
                continue;
            }
            match Self::open_adapter(adaptateur, nom.clone()) {
                Ok(carte) => {
                    info!(carte = nom, "wgpu sur Vulkan");
                    return Ok(carte);
                }
                Err(erreur) => refus.push(format!("{nom} : {erreur:#}")),
            }
        }
        if refus.is_empty() {
            bail!("aucune carte Vulkan pour cet écran");
        }
        bail!("aucune carte Vulkan utilisable ({})", refus.join(" ; "))
    }

    fn open_adapter(adaptateur: &wgpu::Adapter, nom: String) -> Result<Self> {
        let voulu = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        if !adaptateur.features().contains(voulu) {
            bail!("ne partage pas ses tampons (dmabuf)");
        }
        let description = wgpu::DeviceDescriptor {
            label: Some("kinesis"),
            required_features: voulu,
            required_limits: adaptateur.limits(),
            // By default wgpu takes large blocks at once: a game would use
            // them, a desktop leaves them to others.
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        // SAFETY: the callback only adds extensions the card was just asked
        // about, and the device is handed to the adapter it was born of.
        let ((appareil, file), etranger) = unsafe {
            let hal = adaptateur.as_hal::<Vulkan>().context("pas Vulkan")?;
            let capacites = hal.physical_device_capabilities();
            if !capacites.supports_extension(BARRIERES) {
                bail!("ne partage pas ses barrières (sync_file)");
            }
            let etranger = capacites.supports_extension(ETRANGERS);
            let ouvert = hal.open_with_callback(
                description.required_features,
                &description.required_limits,
                &description.memory_hints,
                Some(Box::new(move |demande| {
                    demande.extensions.push(BARRIERES);
                    if etranger {
                        demande.extensions.push(ETRANGERS);
                    }
                })),
            )?;
            drop(hal);
            (
                adaptateur.create_device_from_hal::<Vulkan>(ouvert, &description)?,
                etranger,
            )
        };
        let brut = Brut::new(&appareil, etranger)?;
        Ok(Self {
            appareil,
            file,
            node: render_node(adaptateur),
            nom,
            brut,
            semaphores: Semaphores::default(),
        })
    }
}

impl Brut {
    fn new(appareil: &wgpu::Device, etranger: bool) -> Result<Self> {
        // SAFETY: the handles are only copied; nothing here destroys them.
        let hal = unsafe { appareil.as_hal::<Vulkan>() }.context("pas Vulkan")?;
        let instance = hal.shared_instance().raw_instance();
        let brut = hal.raw_device();
        Ok(Self {
            memoire: khr::external_memory_fd::Device::new(instance, brut),
            semaphore: khr::external_semaphore_fd::Device::new(instance, brut),
            modificateurs: ext::image_drm_format_modifier::Device::new(instance, brut),
            physique: hal.raw_physical_device(),
            famille: hal.queue_family_index(),
            dehors: if etranger {
                vk::QUEUE_FAMILY_FOREIGN_EXT
            } else {
                vk::QUEUE_FAMILY_EXTERNAL
            },
            appareil: brut.clone(),
            instance: instance.clone(),
        })
    }
}

/// The nodes of a card, as the kernel numbers them: the one that draws, and
/// the one that shows.
fn nodes_of(adaptateur: &wgpu::Adapter) -> [Option<(i64, i64)>; 2] {
    // SAFETY: only reads the properties of a card the instance enumerated.
    unsafe {
        let Some(hal) = adaptateur.as_hal::<Vulkan>() else {
            return [None, None];
        };
        if !hal
            .physical_device_capabilities()
            .supports_extension(ext::physical_device_drm::NAME)
        {
            return [None, None];
        }
        let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut toutes = vk::PhysicalDeviceProperties2::default().push_next(&mut drm);
        hal.shared_instance()
            .raw_instance()
            .get_physical_device_properties2(hal.raw_physical_device(), &mut toutes);
        [
            (drm.has_render != 0).then_some((drm.render_major, drm.render_minor)),
            (drm.has_primary != 0).then_some((drm.primary_major, drm.primary_minor)),
        ]
    }
}

/// True for the card that owns this node.
fn is_card(adaptateur: &wgpu::Adapter, noeud: DrmNode) -> bool {
    let ici = (i64::from(noeud.major()), i64::from(noeud.minor()));
    nodes_of(adaptateur).contains(&Some(ici))
}

/// The node clients draw through.
fn render_node(adaptateur: &wgpu::Adapter) -> Option<DrmNode> {
    let (majeur, mineur) = nodes_of(adaptateur)[0]?;
    let numero = rustix::fs::makedev(majeur.try_into().ok()?, mineur.try_into().ok()?);
    DrmNode::from_dev_id(numero).ok()
}

/// What wgpu promises is ready at once outside a browser: nothing to wait
/// for, so no executor.
pub(crate) fn at_once<T>(promesse: impl Future<Output = T>) -> Result<T> {
    match pin!(promesse).poll(&mut Tache::from_waker(Waker::noop())) {
        Poll::Ready(valeur) => Ok(valeur),
        Poll::Pending => bail!("wgpu fait attendre"),
    }
}
