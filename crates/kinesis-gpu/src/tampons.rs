//! Buffers shared with other programs: those of the clients, which the card
//! reads, and those of the screens, which it draws.
#![allow(unsafe_code)]

use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail, ensure};
use ash::vk;
use rustix::fs::SeekFrom;
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Buffer as _, Fourcc, Modifier};
use wgpu::hal::api::Vulkan;
use wgpu::hal::vulkan::TextureMemory;

use crate::Carte;
use crate::carte::Brut;

const PARTAGE: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

/// A texture whose memory another program holds too.
#[derive(Debug, Clone)]
pub struct Partagee {
    pub texture: wgpu::Texture,
    /// The image under it, which changes hands around each drawing.
    pub(crate) image: vk::Image,
    /// Drawn by us, or read.
    pub(crate) cible: bool,
    /// Nobody drew in it yet: there is nothing in it to keep.
    pub(crate) neuve: Arc<AtomicBool>,
    /// The memory, where the kernel keeps the fences of those who give none.
    pub(crate) fd: Arc<OwnedFd>,
}

/// The wgpu format of these pixels. Those without transparency share the one
/// of their twin: their fourth channel holds nothing, the drawing ignores it.
pub fn format_of(format: Fourcc) -> Option<wgpu::TextureFormat> {
    Some(match format {
        Fourcc::Abgr8888 | Fourcc::Xbgr8888 => wgpu::TextureFormat::Rgba8Unorm,
        Fourcc::Argb8888 | Fourcc::Xrgb8888 => wgpu::TextureFormat::Bgra8Unorm,
        Fourcc::Abgr2101010 | Fourcc::Xbgr2101010 => wgpu::TextureFormat::Rgb10a2Unorm,
        Fourcc::Abgr16161616f | Fourcc::Xbgr16161616f => wgpu::TextureFormat::Rgba16Float,
        _ => return None,
    })
}

fn vulkan_format(format: wgpu::TextureFormat) -> Result<vk::Format> {
    Ok(match format {
        wgpu::TextureFormat::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        wgpu::TextureFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        wgpu::TextureFormat::Rgb10a2Unorm => vk::Format::A2B10G10R10_UNORM_PACK32,
        wgpu::TextureFormat::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        autre => bail!("format {autre:?} non partagé"),
    })
}

/// What an image is for: read only, or drawn then read back.
fn usages(cible: bool) -> (vk::ImageUsageFlags, wgpu::TextureUsages, wgpu::TextureUses) {
    if cible {
        (
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_SRC,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            wgpu::TextureUses::COLOR_TARGET
                | wgpu::TextureUses::RESOURCE
                | wgpu::TextureUses::COPY_SRC,
        )
    } else {
        (
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            wgpu::TextureUses::RESOURCE | wgpu::TextureUses::COPY_SRC,
        )
    }
}

fn features(cible: bool) -> vk::FormatFeatureFlags {
    let lue = vk::FormatFeatureFlags::SAMPLED_IMAGE | vk::FormatFeatureFlags::TRANSFER_SRC;
    if cible {
        lue | vk::FormatFeatureFlags::COLOR_ATTACHMENT
            | vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND
    } else {
        lue
    }
}

impl Carte {
    /// The layouts in memory the card reads for this format, or draws, with
    /// the number of planes each takes.
    pub fn modifiers(&self, format: Fourcc, cible: bool) -> Vec<(Modifier, u32)> {
        let Some(format) = format_of(format).and_then(|format| vulkan_format(format).ok()) else {
            return Vec::new();
        };
        self.brut
            .layouts(format)
            .into_iter()
            .filter(|un| {
                un.drm_format_modifier_tiling_features
                    .contains(features(cible))
            })
            .map(|un| {
                (
                    Modifier::from(un.drm_format_modifier),
                    un.drm_format_modifier_plane_count,
                )
            })
            .collect()
    }

    /// Reads the buffer of a client. Nothing is copied: the texture is its
    /// memory. `cible`: draws into it, rather than reading it.
    pub fn import(&self, tampon: &Dmabuf, cible: bool) -> Result<Partagee> {
        let code = tampon.format().code;
        let format = format_of(code).with_context(|| format!("format {code} non lu"))?;
        let modificateur = tampon.format().modifier;
        ensure!(
            modificateur != Modifier::Invalid,
            "rangement en mémoire non dit"
        );
        let taille = (tampon.width(), tampon.height());
        self.brut
            .check(taille, format, modificateur, cible)
            .with_context(|| format!("rangement {modificateur:?} en {code} non importable"))?;
        let attendus = self.modifiers(code, cible);
        let attendus = attendus.iter().find(|(lui, _)| *lui == modificateur);
        ensure!(
            attendus.is_some_and(|(_, plans)| *plans as usize == tampon.num_planes()),
            "{} plans pour le rangement {modificateur:?}",
            tampon.num_planes()
        );
        let plans: Vec<_> = tampon
            .offsets()
            .zip(tampon.strides())
            .map(|(debut, pas)| vk::SubresourceLayout {
                offset: debut.into(),
                row_pitch: pas.into(),
                ..Default::default()
            })
            .collect();
        // Several planes may live in several files; those of one file share
        // one memory, the only case the drivers of the cards produce.
        let fichiers = tampon.handles().map(rustix::fs::fstat);
        let fichiers: Vec<_> = fichiers.collect::<Result<_, _>>()?;
        ensure!(
            fichiers
                .windows(2)
                .all(|deux| deux[0].st_ino == deux[1].st_ino),
            "plans dans plusieurs mémoires"
        );
        let fd = tampon.handles().next().context("tampon sans plan")?;
        let fd = fd.try_clone_to_owned()?;
        let garde = Arc::new(fd.try_clone()?);

        let mut rangement = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(modificateur.into())
            .plane_layouts(&plans);
        let image = self
            .brut
            .create_image(taille, format, cible, &mut rangement)?;
        let memoire = self.brut.import_memory(&image, fd)?;
        self.wrap(image, memoire, taille, format, (cible, false, garde))
    }

    /// Makes a buffer other programs can read, a screen first of all, in one
    /// of these layouts: the card picks the best.
    pub fn create_shared(
        &self,
        taille: (u32, u32),
        format: Fourcc,
        modificateurs: &[Modifier],
    ) -> Result<(Partagee, Dmabuf)> {
        let genre = format_of(format).with_context(|| format!("format {format} non dessiné"))?;
        let sait = self.modifiers(format, true);
        // Some layouts stop at a size: the driver would still pick them.
        let convient = |un: &&Modifier| {
            sait.iter().any(|(lui, _)| lui == *un)
                && self.brut.check(taille, genre, **un, true).is_ok()
        };
        let communs: Vec<u64> = modificateurs
            .iter()
            .filter(convient)
            .map(|un| (*un).into())
            .collect();
        ensure!(!communs.is_empty(), "aucun rangement commun pour {format}");

        let mut liste =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&communs);
        let image = self.brut.create_image(taille, genre, true, &mut liste)?;
        let memoire = self.brut.export_memory(&image)?;
        let tampon = self
            .brut
            .describe(&image, &memoire, taille, format, &sait)?;
        let fd = tampon.handles().next().context("tampon sans plan")?;
        let garde = Arc::new(fd.try_clone_to_owned()?);
        let partagee = self.wrap(image, memoire, taille, genre, (true, true, garde))?;
        Ok((partagee, tampon))
    }

    /// Hands the image and its memory to wgpu, which will free them.
    fn wrap(
        &self,
        image: Image<'_>,
        memoire: Memoire<'_>,
        (largeur, hauteur): (u32, u32),
        format: wgpu::TextureFormat,
        (cible, neuve, fd): (bool, bool, Arc<OwnedFd>),
    ) -> Result<Partagee> {
        let (_, usages, emplois) = usages(cible);
        let etendue = wgpu::Extent3d {
            width: largeur,
            height: hauteur,
            depth_or_array_layers: 1,
        };
        let description = wgpu::hal::TextureDescriptor {
            label: Some("tampon partagé"),
            size: etendue,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: emplois,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
        };
        // SAFETY: the image was made on this device from this description,
        // and nothing else frees it nor its memory once `keep` gave them up.
        // The state told is the one `submit` puts it in before any drawing.
        unsafe {
            let hal = self.appareil.as_hal::<Vulkan>().context("pas Vulkan")?;
            let image = image.keep();
            let texture = hal.texture_from_raw(
                image,
                &description,
                None,
                TextureMemory::Dedicated(memoire.keep()),
            );
            drop(hal);
            let texture = self.appareil.create_texture_from_hal::<Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: description.label,
                    size: etendue,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: usages,
                    view_formats: &[],
                },
                if cible {
                    wgpu::TextureUses::COLOR_TARGET
                } else {
                    wgpu::TextureUses::RESOURCE
                },
            );
            Ok(Partagee {
                texture,
                image,
                cible,
                neuve: Arc::new(AtomicBool::new(neuve)),
                fd,
            })
        }
    }
}

/// An image wgpu does not hold yet: freed if something fails on the way.
struct Image<'a> {
    brut: &'a Brut,
    image: vk::Image,
}

impl Image<'_> {
    fn keep(self) -> vk::Image {
        let image = self.image;
        std::mem::forget(self);
        image
    }
}

impl Drop for Image<'_> {
    fn drop(&mut self) {
        // SAFETY: made by this device, and never handed to the card.
        unsafe { self.brut.appareil.destroy_image(self.image, None) };
    }
}

/// Its memory, likewise. Dropped after the image, whose argument precedes it.
struct Memoire<'a> {
    brut: &'a Brut,
    memoire: vk::DeviceMemory,
}

impl Memoire<'_> {
    fn keep(self) -> vk::DeviceMemory {
        let memoire = self.memoire;
        std::mem::forget(self);
        memoire
    }
}

impl Drop for Memoire<'_> {
    fn drop(&mut self) {
        // SAFETY: allocated by this device, and never handed to the card.
        unsafe { self.brut.appareil.free_memory(self.memoire, None) };
    }
}

impl Brut {
    fn layouts(&self, format: vk::Format) -> Vec<vk::DrmFormatModifierPropertiesEXT> {
        // SAFETY: asked twice, as Vulkan wants: how many, then which.
        unsafe {
            let mut combien = vk::DrmFormatModifierPropertiesListEXT::default();
            let mut question = vk::FormatProperties2::default().push_next(&mut combien);
            self.instance.get_physical_device_format_properties2(
                self.physique,
                format,
                &mut question,
            );
            let mut tous = vec![
                vk::DrmFormatModifierPropertiesEXT::default();
                combien.drm_format_modifier_count as usize
            ];
            let mut liste = vk::DrmFormatModifierPropertiesListEXT::default()
                .drm_format_modifier_properties(&mut tous);
            let mut question = vk::FormatProperties2::default().push_next(&mut liste);
            self.instance.get_physical_device_format_properties2(
                self.physique,
                format,
                &mut question,
            );
            tous
        }
    }

    /// Says whether the card takes in a buffer like this one. A client may
    /// announce anything: what the card never promised is refused here,
    /// rather than left to what the driver makes of it.
    fn check(
        &self,
        (largeur, hauteur): (u32, u32),
        format: wgpu::TextureFormat,
        modificateur: Modifier,
        cible: bool,
    ) -> Result<()> {
        let mut dehors = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(PARTAGE);
        let mut rangement = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modificateur.into())
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let question = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(vulkan_format(format)?)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(usages(cible).0)
            .push_next(&mut dehors)
            .push_next(&mut rangement);
        let mut partage = vk::ExternalImageFormatProperties::default();
        let mut reponse = vk::ImageFormatProperties2::default().push_next(&mut partage);
        // SAFETY: a question, whose answers live here.
        unsafe {
            self.instance.get_physical_device_image_format_properties2(
                self.physique,
                &question,
                &mut reponse,
            )?;
        }
        let plus_grande = reponse.image_format_properties.max_extent;
        ensure!(
            largeur > 0
                && hauteur > 0
                && largeur <= plus_grande.width
                && hauteur <= plus_grande.height,
            "taille {largeur}x{hauteur}"
        );
        let permis = partage.external_memory_properties.external_memory_features;
        ensure!(
            permis.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE),
            "la carte ne l'importe pas"
        );
        Ok(())
    }

    fn create_image<'a>(
        &self,
        (largeur, hauteur): (u32, u32),
        format: wgpu::TextureFormat,
        cible: bool,
        rangement: &'a mut (impl vk::ExtendsImageCreateInfo + 'a),
    ) -> Result<Image<'_>> {
        let mut dehors = vk::ExternalMemoryImageCreateInfo::default().handle_types(PARTAGE);
        let description = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vulkan_format(format)?)
            .extent(vk::Extent3D {
                width: largeur,
                height: hauteur,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(usages(cible).0)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut dehors)
            .push_next(rangement);
        // SAFETY: a complete description, whose chain outlives the call.
        let image = unsafe { self.appareil.create_image(&description, None) }
            .context("image refusée par la carte")?;
        Ok(Image { brut: self, image })
    }

    /// The memory of this file, under this image.
    fn import_memory(&self, image: &Image<'_>, fd: OwnedFd) -> Result<Memoire<'_>> {
        // SAFETY: the card takes the descriptor only when it accepts it; it
        // is closed here otherwise.
        unsafe {
            let besoins = self.appareil.get_image_memory_requirements(image.image);
            let mut permis = vk::MemoryFdPropertiesKHR::default();
            self.memoire
                .get_memory_fd_properties(PARTAGE, fd.as_raw_fd(), &mut permis)
                .context("mémoire non partageable")?;
            let types = besoins.memory_type_bits & permis.memory_type_bits;
            ensure!(types != 0, "mémoire d'un genre inconnu");
            // A client that announces more than it shares would have the card
            // read past its memory.
            let partage = rustix::fs::seek(&fd, SeekFrom::End(0))?;
            ensure!(
                partage >= besoins.size,
                "{partage} octets partagés sur {} annoncés",
                besoins.size
            );
            let brut = fd.into_raw_fd();
            let mut seule = vk::MemoryDedicatedAllocateInfo::default().image(image.image);
            let mut entree = vk::ImportMemoryFdInfoKHR::default()
                .handle_type(PARTAGE)
                .fd(brut);
            let demande = vk::MemoryAllocateInfo::default()
                .allocation_size(besoins.size)
                .memory_type_index(types.trailing_zeros())
                .push_next(&mut entree)
                .push_next(&mut seule);
            let memoire = self
                .appareil
                .allocate_memory(&demande, None)
                .inspect_err(|_| drop(OwnedFd::from_raw_fd(brut)))
                .context("mémoire du client refusée")?;
            self.bind(image, memoire)
        }
    }

    /// New memory under this image, that other programs can hold.
    fn export_memory(&self, image: &Image<'_>) -> Result<Memoire<'_>> {
        // SAFETY: plain allocation, of a type the image accepts.
        unsafe {
            let besoins = self.appareil.get_image_memory_requirements(image.image);
            let types = self
                .instance
                .get_physical_device_memory_properties(self.physique);
            let accepte = |rang: &usize| besoins.memory_type_bits & (1 << rang) != 0;
            let genres = types.memory_types_as_slice();
            let rang = (0..genres.len())
                .filter(accepte)
                .find(|rang| {
                    genres[*rang]
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .or_else(|| (0..genres.len()).find(accepte))
                .context("aucune mémoire pour cette image")?;
            let mut seule = vk::MemoryDedicatedAllocateInfo::default().image(image.image);
            let mut sortie = vk::ExportMemoryAllocateInfo::default().handle_types(PARTAGE);
            let demande = vk::MemoryAllocateInfo::default()
                .allocation_size(besoins.size)
                .memory_type_index(rang as u32)
                .push_next(&mut sortie)
                .push_next(&mut seule);
            let memoire = self
                .appareil
                .allocate_memory(&demande, None)
                .context("mémoire de la carte épuisée")?;
            self.bind(image, memoire)
        }
    }

    fn bind(&self, image: &Image<'_>, memoire: vk::DeviceMemory) -> Result<Memoire<'_>> {
        let memoire = Memoire {
            brut: self,
            memoire,
        };
        // SAFETY: the memory was sized for this image, which has none yet.
        unsafe {
            self.appareil
                .bind_image_memory(image.image, memoire.memoire, 0)?;
        }
        Ok(memoire)
    }

    /// What another program must know to read this image.
    fn describe(
        &self,
        image: &Image<'_>,
        memoire: &Memoire<'_>,
        (largeur, hauteur): (u32, u32),
        format: Fourcc,
        sait: &[(Modifier, u32)],
    ) -> Result<Dmabuf> {
        const PLANS: [vk::ImageAspectFlags; 4] = [
            vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
            vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
            vk::ImageAspectFlags::MEMORY_PLANE_2_EXT,
            vk::ImageAspectFlags::MEMORY_PLANE_3_EXT,
        ];
        // SAFETY: the image has its memory, and the descriptor returned is
        // ours alone.
        unsafe {
            let demande = vk::MemoryGetFdInfoKHR::default()
                .memory(memoire.memoire)
                .handle_type(PARTAGE);
            let fd = self.memoire.get_memory_fd(&demande)?;
            let fd = std::sync::Arc::new(OwnedFd::from_raw_fd(fd));
            let mut choisi = vk::ImageDrmFormatModifierPropertiesEXT::default();
            self.modificateurs
                .get_image_drm_format_modifier_properties(image.image, &mut choisi)?;
            let modificateur = Modifier::from(choisi.drm_format_modifier);
            let plans = sait
                .iter()
                .find(|(lui, _)| *lui == modificateur)
                .map_or(1, |(_, plans)| *plans);
            let mut tampon = Dmabuf::builder(
                (largeur as i32, hauteur as i32),
                format,
                modificateur,
                DmabufFlags::empty(),
            );
            for aspect in PLANS.into_iter().take(plans as usize) {
                let place = self.appareil.get_image_subresource_layout(
                    image.image,
                    vk::ImageSubresource::default().aspect_mask(aspect),
                );
                tampon.add_plane(
                    fd.clone(),
                    u32::try_from(place.offset)?,
                    u32::try_from(place.row_pitch)?,
                );
            }
            tampon.build().context("tampon sans plan")
        }
    }
}
