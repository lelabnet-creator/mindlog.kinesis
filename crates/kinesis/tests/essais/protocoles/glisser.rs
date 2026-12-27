//! The drags of a Wayland client: it gives a text to whoever takes it, or
//! takes what is dropped on it (QUO-6).

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec};
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};

use super::{Etat, Sujet};

/// The type of the texts that travel.
pub const TEXTE: &str = "text/plain;charset=utf-8";

#[derive(Default)]
pub struct Glisse {
    /// Of the last button heard.
    pub serie: u32,
    appareil: Option<wl_data_device::WlDataDevice>,
    donne: String,
    offre: Option<wl_data_offer::WlDataOffer>,
    types: Vec<String>,
    lache: bool,
    fini: bool,
    annule: bool,
}

/// A window that drags and is dropped on.
pub struct Client {
    sujet: Sujet,
}

impl Client {
    /// Opens a window of a fixed size: it floats, in the middle.
    pub fn open(socket: &Path, nom: &str) -> Self {
        let mut sujet = Sujet::open(socket);
        sujet.window(nom, 300, 200, [40, 40, 255]);
        let Sujet { file, etat } = &mut sujet;
        let manager: wl_data_device_manager::WlDataDeviceManager = etat.bind_global(3..=3);
        etat.glisse.appareil = Some(manager.get_data_device(&etat.siege, &etat.poignee, ()));
        file.roundtrip(etat).unwrap();
        Self { sujet }
    }

    pub fn turn(&mut self) {
        self.sujet.roundtrip();
    }

    /// Drags this text away: the button is held on the window.
    pub fn drag(&mut self, texte: &str) {
        let Sujet { file, etat } = &mut self.sujet;
        let manager: wl_data_device_manager::WlDataDeviceManager = etat.bind_global(3..=3);
        let source = manager.create_data_source(&etat.poignee, ());
        source.offer(TEXTE.into());
        source.set_actions(wl_data_device_manager::DndAction::Copy);
        etat.glisse.donne = texte.into();
        let fenetre = etat.fenetre.as_ref().unwrap();
        let appareil = etat.glisse.appareil.as_ref().unwrap();
        appareil.start_drag(Some(&source), fenetre, None, etat.glisse.serie);
        file.roundtrip(etat).unwrap();
    }

    /// True once the taker said it has everything.
    pub fn is_given(&self) -> bool {
        self.sujet.etat.glisse.fini
    }

    pub fn is_refused(&self) -> bool {
        self.sujet.etat.glisse.annule
    }

    pub fn is_offered(&self) -> bool {
        self.sujet.etat.glisse.offre.is_some()
    }

    /// What was dropped on the window, once it was.
    pub fn received(&mut self) -> Option<String> {
        self.turn();
        let glisse = &mut self.sujet.etat.glisse;
        if !std::mem::take(&mut glisse.lache) {
            return None;
        }
        let offre = glisse.offre.take().unwrap();
        let (mut lecture, ecriture) = std::io::pipe().unwrap();
        offre.receive(TEXTE.into(), ecriture.as_fd());
        self.turn();
        drop(ecriture);
        // A giver that says nothing fails the essai, it does not hang it.
        let mut attente = [PollFd::new(&lecture, PollFlags::IN)];
        let delai = Timespec::try_from(Duration::from_secs(5)).unwrap();
        let pret = rustix::event::poll(&mut attente, Some(&delai)).unwrap();
        assert!(pret > 0, "le texte lâché ne vient pas");
        let mut texte = String::new();
        lecture.read_to_string(&mut texte).unwrap();
        offre.finish();
        self.turn();
        Some(texte)
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Etat {
    event_created_child!(Etat, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);

    fn event(
        etat: &mut Self,
        _: &wl_data_device::WlDataDevice,
        evenement: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let glisse = &mut etat.glisse;
        match evenement {
            wl_data_device::Event::DataOffer { .. } => glisse.types.clear(),
            wl_data_device::Event::Enter { id, serial, .. } => {
                if let Some(offre) = &id
                    && glisse.types.iter().any(|sorte| sorte == TEXTE)
                {
                    let copie = wl_data_device_manager::DndAction::Copy;
                    offre.accept(serial, Some(TEXTE.into()));
                    offre.set_actions(copie, copie);
                    glisse.offre = id;
                }
            }
            wl_data_device::Event::Leave if !glisse.lache => glisse.offre = None,
            wl_data_device::Event::Drop => glisse.lache = glisse.offre.is_some(),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        evenement: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = evenement {
            etat.glisse.types.push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_data_source::WlDataSource,
        evenement: wl_data_source::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_data_source::Event::Send { fd, .. } => {
                let _ = File::from(fd).write_all(etat.glisse.donne.as_bytes());
            }
            wl_data_source::Event::DndFinished => etat.glisse.fini = true,
            wl_data_source::Event::Cancelled => etat.glisse.annule = true,
            _ => {}
        }
    }
}

delegate_noop!(Etat: ignore wl_data_device_manager::WlDataDeviceManager);
