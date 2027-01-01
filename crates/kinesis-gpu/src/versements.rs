//! The pixels on their way to the card. They go through buffers it reads,
//! kept from one trip to the next: making one for each image of each client
//! takes longer than filling it.

use std::sync::{Arc, Mutex, PoisonError};

use crate::Erreur;

/// The least a buffer holds.
const MORCEAU: u64 = 4 << 20;
/// How many trips a buffer waits for something to carry before it goes.
const PATIENCE: u32 = 240;

/// The buffers, and what they carry to the next trip.
#[derive(Default)]
pub(crate) struct Versements {
    /// Being filled.
    ouverts: Vec<Tampon>,
    /// Back from the card, ready to be filled.
    libres: Arc<Mutex<Vec<Tampon>>>,
}

struct Tampon {
    tampon: wgpu::Buffer,
    pris: u64,
    oisif: u32,
}

/// Pixels in a buffer, and where they start in it.
pub(crate) struct Place {
    pub tampon: wgpu::Buffer,
    pub debut: u64,
}

impl Versements {
    /// Puts these rows of `utile` bytes in a buffer, one every `pas`.
    pub fn put(
        &mut self,
        appareil: &wgpu::Device,
        octets: &[u8],
        (ligne, utile, pas): (usize, usize, usize),
    ) -> Result<Place, Erreur> {
        let lignes = octets.len().div_ceil(ligne);
        let taille = (lignes * pas) as u64;
        let tampon = self.room_for(appareil, taille);
        let debut = tampon.pris;
        tampon.pris += taille;
        let place = Place {
            tampon: tampon.tampon.clone(),
            debut,
        };
        let mut vers = place
            .tampon
            .slice(debut..debut + taille)
            .get_mapped_range_mut()
            .map_err(|erreur| Erreur::Carte(erreur.into()))?;
        if ligne == pas {
            vers.slice(..octets.len()).copy_from_slice(octets);
        } else {
            for (rang, rangee) in octets.chunks(ligne).enumerate() {
                let ou = rang * pas;
                vers.slice(ou..ou + utile).copy_from_slice(&rangee[..utile]);
            }
        }
        drop(vers);
        Ok(place)
    }

    fn room_for(&mut self, appareil: &wgpu::Device, taille: u64) -> &mut Tampon {
        let assez = |un: &Tampon| un.pris + taille <= un.tampon.size();
        if let Some(rang) = self.ouverts.iter().position(assez) {
            return &mut self.ouverts[rang];
        }
        let mut libres = self.libres.lock().unwrap_or_else(PoisonError::into_inner);
        // The smallest that holds it: the large ones wait for the large
        // images.
        let choix = (0..libres.len())
            .filter(|&rang| assez(&libres[rang]))
            .min_by_key(|&rang| libres[rang].tampon.size());
        let tampon = match choix {
            Some(rang) => libres.swap_remove(rang),
            None => Tampon {
                tampon: appareil.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: taille.max(MORCEAU),
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                }),
                pris: 0,
                oisif: 0,
            },
        };
        drop(libres);
        self.ouverts.push(tampon);
        let dernier = self.ouverts.len() - 1;
        &mut self.ouverts[dernier]
    }

    /// Closes what the coming trip carries.
    pub fn close(&mut self) -> Vec<wgpu::Buffer> {
        let mut libres = self.libres.lock().unwrap_or_else(PoisonError::into_inner);
        libres.retain_mut(|un| {
            un.oisif += 1;
            un.oisif < PATIENCE
        });
        drop(libres);
        let partis = self.ouverts.drain(..).map(|un| un.tampon);
        partis.inspect(wgpu::Buffer::unmap).collect()
    }

    /// Once the trip left: they come back by themselves.
    pub fn recall(&self, partis: Vec<wgpu::Buffer>) {
        for tampon in partis {
            let libres = self.libres.clone();
            let revenu = tampon.clone();
            tampon
                .slice(..)
                .map_async(wgpu::MapMode::Write, move |fait| {
                    if fait.is_ok() {
                        let mut libres = libres.lock().unwrap_or_else(PoisonError::into_inner);
                        libres.push(Tampon {
                            tampon: revenu,
                            pris: 0,
                            oisif: 0,
                        });
                    }
                });
        }
    }
}
