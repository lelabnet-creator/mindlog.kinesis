//! Who draws after whom. The card draws on its own, long after it was asked:
//! a fence says when it is done, and travels between programs as a file
//! descriptor (`sync_file`). The card itself waits for the ones it is given,
//! never the loop.
#![allow(unsafe_code)]

use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use ash::vk;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::ioctl::{self, Updater, opcode};
use smithay::backend::renderer::sync::{Fence, Interrupted};
use wgpu::hal::api::Vulkan;

use crate::carte::Brut;
use crate::{Carte, Partagee};

const FICHIER: vk::ExternalSemaphoreHandleTypeFlags = vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;

/// A shared buffer one drawing uses, and the fence of who wrote it last: none
/// when it is ready, or when the kernel keeps its own in the buffer.
pub struct Emprunt<'a> {
    pub tampon: &'a Partagee,
    pub apres: Option<OwnedFd>,
}

/// The end of an image the card draws, for whoever needs to wait for it.
#[derive(Debug)]
pub struct Barriere(pub OwnedFd);

impl Fence for Barriere {
    fn is_signaled(&self) -> bool {
        is_passed(&self.0)
    }

    fn wait(&self) -> Result<(), Interrupted> {
        let mut attente = [PollFd::new(&self.0, PollFlags::IN)];
        poll(&mut attente, None).map(drop).map_err(|_| Interrupted)
    }

    fn is_exportable(&self) -> bool {
        true
    }

    fn export(&self) -> Option<OwnedFd> {
        self.0.try_clone().ok()
    }
}

fn is_passed(barriere: &OwnedFd) -> bool {
    let mut attente = [PollFd::new(barriere, PollFlags::IN)];
    poll(&mut attente, Some(&Timespec::default())).is_ok_and(|prets| prets > 0)
}

/// `dma_buf_export_sync_file` and `dma_buf_import_sync_file`, which are alike.
#[repr(C)]
struct FichierBarriere {
    flags: u32,
    fd: i32,
}
const LIRE: u32 = 1;
const ECRIRE: u32 = 2;
const SORTIR: ioctl::Opcode = opcode::read_write::<FichierBarriere>(b'b', 2);
const ENTRER: ioctl::Opcode = opcode::write::<FichierBarriere>(b'b', 3);

impl Partagee {
    fn flags(&self) -> u32 {
        if self.cible { ECRIRE } else { LIRE }
    }

    /// The fence of whoever uses this buffer without saying so: Vulkan, which
    /// asks for everything to be told, ignores the ones the kernel keeps.
    fn kept_fence(&self) -> Option<OwnedFd> {
        let mut demande = FichierBarriere {
            flags: self.flags(),
            fd: -1,
        };
        // SAFETY: the structure and the number of this call are the ones of
        // `linux/dma-buf.h`; the descriptor returned is ours alone.
        let barriere = unsafe {
            ioctl::ioctl(&self.fd, Updater::<SORTIR, _>::new(&mut demande)).ok()?;
            (demande.fd >= 0).then(|| OwnedFd::from_raw_fd(demande.fd))?
        };
        (!is_passed(&barriere)).then_some(barriere)
    }

    /// Leaves our own fence there, for the same ones.
    fn keep_fence(&self, barriere: &OwnedFd) {
        let mut demande = FichierBarriere {
            flags: self.flags(),
            fd: barriere.as_raw_fd(),
        };
        // SAFETY: as above; the kernel only reads the structure. A kernel
        // that refuses leaves the client to its own means, as before.
        unsafe {
            let _ = ioctl::ioctl(&self.fd, Updater::<ENTRER, _>::new(&mut demande));
        }
    }
}

/// The semaphores the card is done with, ready for the next image: making
/// one at every image would cost more than keeping them.
#[derive(Default)]
pub(crate) struct Semaphores(Arc<Mutex<Vec<vk::Semaphore>>>);

impl Semaphores {
    fn take(&self, brut: &Brut) -> Result<vk::Semaphore> {
        if let Some(libre) = self.lock().pop() {
            return Ok(libre);
        }
        let mut sortie = vk::ExportSemaphoreCreateInfo::default().handle_types(FICHIER);
        let demande = vk::SemaphoreCreateInfo::default().push_next(&mut sortie);
        // SAFETY: a plain semaphore, freed with the card.
        Ok(unsafe { brut.appareil.create_semaphore(&demande, None) }?)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<vk::Semaphore>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Carte {
    /// Draws what these commands say, once the fences of the buffers they use
    /// are passed. Returns the fence that says when the image is complete;
    /// none when it already is. Never waits.
    pub fn submit(
        &self,
        emprunts: Vec<Emprunt<'_>>,
        commandes: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Result<Option<OwnedFd>> {
        self.submit_after(Vec::new(), emprunts, commandes)
    }

    /// The same, after these fences too.
    pub(crate) fn submit_after(
        &self,
        avant: Vec<OwnedFd>,
        emprunts: Vec<Emprunt<'_>>,
        commandes: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Result<Option<OwnedFd>> {
        // The buffers come from outside, and go back there.
        let images: Vec<_> = emprunts.iter().map(|un| un.tampon).collect();
        let mut commandes: Vec<_> = commandes.into_iter().collect();
        if !images.is_empty() {
            commandes.insert(0, self.hand_over(&images, true)?);
            commandes.extend([self.put_back(&images), self.hand_over(&images, false)?]);
        }

        let mut pris = Vec::new();
        for barriere in avant {
            pris.push(self.import_fence(barriere)?);
        }
        for un in emprunts {
            if let Some(barriere) = un.apres.or_else(|| un.tampon.kept_fence()) {
                pris.push(self.import_fence(barriere)?);
            }
        }
        let fin = self.semaphores.take(&self.brut)?;
        // SAFETY: each semaphore waited for holds a fence just given to it;
        // the last one holds none. They rest until the card is done.
        unsafe {
            let hal = self.file.as_hal::<Vulkan>().context("pas Vulkan")?;
            for semaphore in &pris {
                hal.add_wait_semaphore(*semaphore, None, vk::PipelineStageFlags::ALL_COMMANDS);
            }
            hal.add_signal_semaphore(fin, None);
        }
        self.file.submit(commandes);
        let faite = self.export_fence(fin);
        if let Ok(Some(faite)) = &faite {
            for image in images {
                image.keep_fence(faite);
            }
        }

        pris.push(fin);
        let libres = self.semaphores.0.clone();
        self.file.on_submitted_work_done(move || {
            let mut libres = libres.lock().unwrap_or_else(PoisonError::into_inner);
            libres.extend(pris);
        });
        // Collects what the previous images are done with.
        self.appareil.poll(wgpu::PollType::Poll)?;
        faite
    }

    /// How many semaphores rest, for the tests: they must not pile up.
    pub fn semaphores(&self) -> usize {
        self.semaphores.lock().len()
    }

    /// wgpu leaves each image as its last use wanted it: this brings them
    /// back to how the others take them.
    fn put_back(&self, images: &[&Partagee]) -> wgpu::CommandBuffer {
        let mut remise = self.appareil.create_command_encoder(&Default::default());
        remise.transition_resources(
            std::iter::empty::<wgpu::wgt::BufferTransition<&wgpu::Buffer>>(),
            images.iter().map(|un| wgpu::wgt::TextureTransition {
                texture: &un.texture,
                selector: None,
                state: if un.cible {
                    wgpu::TextureUses::COLOR_TARGET
                } else {
                    wgpu::TextureUses::RESOURCE
                },
            }),
        );
        remise.finish()
    }

    /// Takes the buffers from who holds them, or gives them back. wgpu knows
    /// nothing of this exchange: it finds each image in the state it left it.
    fn hand_over(&self, images: &[&Partagee], entree: bool) -> Result<wgpu::CommandBuffer> {
        let dehors = (vk::ImageLayout::GENERAL, self.brut.dehors);
        let barrieres: Vec<_> = images
            .iter()
            .map(|un| {
                let (acces, disposition) = if un.cible {
                    (
                        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                            | vk::AccessFlags::COLOR_ATTACHMENT_READ,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    )
                } else {
                    (
                        vk::AccessFlags::SHADER_READ,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    )
                };
                let ici = (disposition, self.brut.famille);
                let (avant, apres) = if !entree {
                    (ici, dehors)
                } else if un.neuve.swap(false, Ordering::Relaxed) {
                    // Nobody to take it from, nothing in it to keep.
                    ((vk::ImageLayout::UNDEFINED, ici.1), ici)
                } else {
                    (dehors, ici)
                };
                let rien = vk::AccessFlags::empty();
                vk::ImageMemoryBarrier::default()
                    .image(un.image)
                    .old_layout(avant.0)
                    .new_layout(apres.0)
                    .src_queue_family_index(avant.1)
                    .dst_queue_family_index(apres.1)
                    .src_access_mask(if entree { rien } else { acces })
                    .dst_access_mask(if entree { acces } else { rien })
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();
        let mut encodeur = self.appareil.create_command_encoder(&Default::default());
        if !barrieres.is_empty() {
            // SAFETY: the encoder holds nothing else, and the images live as
            // long as the textures borrowed by `submit`.
            unsafe {
                encodeur.as_hal_mut::<Vulkan, _, _>(|hal| {
                    let hal = hal.context("pas Vulkan")?;
                    self.brut.appareil.cmd_pipeline_barrier(
                        hal.raw_handle(),
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &barrieres,
                    );
                    anyhow::Ok(())
                })?;
            }
        }
        Ok(encodeur.finish())
    }

    fn import_fence(&self, barriere: OwnedFd) -> Result<vk::Semaphore> {
        let semaphore = self.semaphores.take(&self.brut)?;
        let demande = vk::ImportSemaphoreFdInfoKHR::default()
            .semaphore(semaphore)
            .flags(vk::SemaphoreImportFlags::TEMPORARY)
            .handle_type(FICHIER)
            .fd(barriere.as_raw_fd());
        // SAFETY: no drawing uses this semaphore; the card takes the
        // descriptor only when it accepts it.
        match unsafe { self.brut.semaphore.import_semaphore_fd(&demande) } {
            Ok(()) => {
                let _ = barriere.into_raw_fd();
                Ok(semaphore)
            }
            Err(erreur) => {
                self.semaphores.lock().push(semaphore);
                Err(erreur).context("barrière refusée par la carte")
            }
        }
    }

    fn export_fence(&self, semaphore: vk::Semaphore) -> Result<Option<OwnedFd>> {
        let demande = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(semaphore)
            .handle_type(FICHIER);
        // SAFETY: the semaphore was just given to the card to signal. -1 says
        // that it did already; any other descriptor is ours alone.
        unsafe {
            let fd = self.brut.semaphore.get_semaphore_fd(&demande)?;
            Ok((fd >= 0).then(|| OwnedFd::from_raw_fd(fd)))
        }
    }
}

impl Drop for Carte {
    fn drop(&mut self) {
        // The semaphores come back once the card is done with them.
        let _ = self.appareil.poll(wgpu::PollType::wait_indefinitely());
        for semaphore in self.semaphores.lock().drain(..) {
            // SAFETY: the card uses none of them anymore.
            unsafe { self.brut.appareil.destroy_semaphore(semaphore, None) };
        }
    }
}
