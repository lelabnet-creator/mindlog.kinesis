//! The color tables of the screens (QUO-27): what a night light lays down
//! through `wlr-gamma-control`, with the refusals of Hyprland.
//!
//! A card that has a table applies it by itself (`ecran.rs`). Without one —
//! a virtual machine, the window of a host session — the drawing does it, by
//! one more pass over the finished image. The captures keep the true colors
//! either way.

use std::fs::File;
use std::io::{self, ErrorKind, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;

use anyhow::{Context as _, Result};
use rustix::fs::{FileType, OFlags, fcntl_getfl, fcntl_setfl, fstat};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::{
    GlesRenderer, GlesTarget, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType, ffi,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Frame as _, ImportMem as _, Renderer as _, Texture as _};
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_manager_v1::{
    self, ZwlrGammaControlManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource as _};
use smithay::utils::{Physical, Rectangle, Size, Transform};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::surface::{DIX_BITS, FORMAT, texture};

/// The size of a table the drawing applies: finer than the levels of any
/// image it makes, ten bits included.
pub const NIVEAUX: u32 = 1024;

/// What a screen shows of each level: the red, then the green, then the blue.
pub struct Table(Vec<u16>);

/// Why a table was not read.
enum Refus {
    /// It is not the size we announced.
    Taille,
    Lecture(io::Error),
}

impl Table {
    /// How many levels it tells, for each color.
    pub fn len(&self) -> usize {
        self.0.len() / 3
    }

    /// What it makes of this level: red, green, blue.
    pub fn level(&self, rang: usize) -> [u16; 3] {
        let long = self.len();
        [0, 1, 2].map(|canal| self.0[canal * long + rang])
    }

    /// The same, anywhere from black (0) to white (1).
    fn at(&self, niveau: f32) -> [f32; 3] {
        let place = niveau * (self.len() - 1) as f32;
        let bas = place as usize;
        let haut = (bas + 1).min(self.len() - 1);
        let part = place - bas as f32;
        let (bas, haut) = (self.level(bas), self.level(haut));
        [0, 1, 2].map(|canal| {
            let (bas, haut) = (f32::from(bas[canal]), f32::from(haut[canal]));
            (bas + (haut - bas) * part) / f32::from(u16::MAX)
        })
    }

    /// Reads what a client lends us, without ever waiting for it.
    fn read(prete: OwnedFd, niveaux: u32) -> Result<Self, Refus> {
        let erreur = |erreur: rustix::io::Errno| Refus::Lecture(erreur.into());
        let sorte = FileType::from_raw_mode(fstat(&prete).map_err(erreur)?.st_mode);
        let fichier = sorte == FileType::RegularFile;
        if !fichier {
            let options = fcntl_getfl(&prete).map_err(erreur)?;
            fcntl_setfl(&prete, options | OFlags::NONBLOCK).map_err(erreur)?;
        }
        let mut prete = File::from(prete);
        let attendus = 6 * niveaux as usize;
        // One byte more: a table too long is not ours either.
        let mut octets = vec![0; attendus + 1];
        let mut lus = 0;
        while lus <= attendus {
            // The cursor of a file is shared with its client: it may stand
            // at the end of what was just written, and stays there.
            let lecture = if fichier {
                prete.read_at(&mut octets[lus..], lus as u64)
            } else {
                prete.read(&mut octets[lus..])
            };
            match lecture {
                Ok(0) => break,
                Ok(combien) => lus += combien,
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => break,
                Err(erreur) => return Err(Refus::Lecture(erreur)),
            }
        }
        if lus != attendus {
            return Err(Refus::Taille);
        }
        let paires = octets[..attendus].as_chunks().0.iter();
        Ok(Self(
            paires.map(|paire| u16::from_ne_bytes(*paire)).collect(),
        ))
    }
}

/// A client that holds the colors of a screen, alone.
struct Tenue {
    sortie: String,
    objet: ZwlrGammaControlV1,
    table: Option<Table>,
}

/// Who holds the colors of the screens.
#[derive(Default)]
pub struct Tables {
    tenues: Vec<Tenue>,
}

impl Tables {
    fn of(&self, sortie: &str) -> Option<&Table> {
        let tenue = self.tenues.iter().find(|tenue| tenue.sortie == sortie)?;
        tenue.table.as_ref()
    }

    fn holds(&self, sortie: &str) -> bool {
        self.tenues.iter().any(|tenue| tenue.sortie == sortie)
    }

    fn take(&mut self, objet: &ZwlrGammaControlV1) -> Option<Tenue> {
        let rang = self.tenues.iter().position(|t| t.objet == *objet)?;
        Some(self.tenues.remove(rang))
    }

    /// The screen left: whoever held its colors is told.
    pub fn lose(&mut self, sortie: &str) {
        self.tenues.retain(|tenue| {
            let reste = tenue.sortie != sortie;
            if !reste {
                tenue.objet.failed();
            }
            reste
        });
    }
}

impl Kinesis {
    /// Puts the colors of this screen in accord with who holds them. False if
    /// neither its card nor the drawing can.
    fn apply_table(&mut self, sortie: &str) -> bool {
        let Some(rang) = self.sorties.iter().position(|une| une.nom() == sortie) else {
            return false;
        };
        let table = self.tables.of(sortie);
        let carte = match self.surface.screen(rang) {
            Some(ecran) => ecran.set_table(table),
            None => false,
        };
        let teinte = &mut self.rendus[rang].teinte;
        let mut fait = true;
        match table.filter(|_| !carte) {
            None => *teinte = None,
            Some(table) => {
                let moteur = self.surface.renderer();
                let faite = match teinte {
                    Some(teinte) => teinte.change(moteur, table),
                    None => Teinte::new(moteur, table).map(|neuve| *teinte = Some(neuve)),
                };
                if let Err(erreur) = faite {
                    warn!(sortie, "table de couleurs : {erreur:#}");
                    *teinte = None;
                    fait = false;
                }
            }
        }
        self.rendus[rang].table_carte = carte && self.tables.of(sortie).is_some();
        // The same image, in other colors: no window will ask for it.
        self.sorties[rang].degats = OutputDamageTracker::from_output(&self.sorties[rang].poignee);
        self.redraw();
        fait
    }
}

impl Kinesis {
    /// Another console had the screens, and may have left its own colors.
    pub fn restore_tables(&mut self) {
        let sorties: Vec<_> = self
            .sorties
            .iter()
            .map(crate::sortie::Sortie::nom)
            .collect();
        for sortie in sorties {
            self.apply_table(&sortie);
        }
    }
}

/// The data of the global.
pub struct GestionTables;

/// Those of a hold: everything is in [`Tables`].
pub struct Tient;

pub fn create_global(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<Kinesis, ZwlrGammaControlManagerV1, _>(1, GestionTables)
}

impl GlobalDispatch2<ZwlrGammaControlManagerV1, Kinesis> for GestionTables {
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwlrGammaControlManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        data_init.init(resource, GestionTables);
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<ZwlrGammaControlManagerV1, Kinesis> for GestionTables {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &ZwlrGammaControlManagerV1,
        request: zwlr_gamma_control_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } => {
                let objet = data_init.init(id, Tient);
                let nom = Output::from_resource(&output).map(|sortie| sortie.name());
                let rang = nom
                    .as_ref()
                    .and_then(|nom| etat.sorties.iter().position(|une| une.nom() == *nom));
                match (nom, rang) {
                    (Some(sortie), Some(rang)) if !etat.tables.holds(&sortie) => {
                        objet.gamma_size(etat.surface.table_size(rang));
                        etat.tables.tenues.push(Tenue {
                            sortie,
                            objet,
                            table: None,
                        });
                    }
                    _ => objet.failed(),
                }
            }
            zwlr_gamma_control_manager_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl Dispatch2<ZwlrGammaControlV1, Kinesis> for Tient {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        objet: &ZwlrGammaControlV1,
        request: zwlr_gamma_control_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_gamma_control_v1::Request::SetGamma { fd } => {
                let tenues = &etat.tables.tenues;
                let Some(place) = tenues.iter().position(|t| t.objet == *objet) else {
                    // It was told so already.
                    return;
                };
                let sortie = tenues[place].sortie.clone();
                let rang = etat.sorties.iter().position(|une| une.nom() == sortie);
                let niveaux = rang.map_or(0, |rang| etat.surface.table_size(rang));
                match Table::read(fd, niveaux) {
                    Ok(table) => {
                        if tenues[place].table.is_none() {
                            info!(sortie, niveaux, "couleurs de l'écran changées");
                        }
                        etat.tables.tenues[place].table = Some(table);
                        if etat.apply_table(&sortie) {
                            return;
                        }
                    }
                    Err(Refus::Taille) => {
                        objet.post_error(
                            zwlr_gamma_control_v1::Error::InvalidGamma,
                            "Gamma ramps size mismatch",
                        );
                        return;
                    }
                    Err(Refus::Lecture(erreur)) => {
                        warn!(sortie, "table de couleurs illisible : {erreur}");
                    }
                }
                objet.failed();
                etat.tables.take(objet);
                etat.apply_table(&sortie);
            }
            zwlr_gamma_control_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }

    /// Gone, on purpose or not: the screen takes its colors back.
    fn destroyed(&self, etat: &mut Kinesis, _: ClientId, objet: &ZwlrGammaControlV1) {
        if let Some(tenue) = etat.tables.take(objet)
            && tenue.table.is_some()
        {
            info!(sortie = tenue.sortie, "couleurs de l'écran rendues");
            etat.apply_table(&tenue.sortie);
        }
    }
}

/// The table of a screen whose card has none: a pass over the finished image.
pub struct Teinte {
    programme: GlesTexProgram,
    table: GlesTexture,
    /// Where the image is drawn before.
    image: Option<GlesTexture>,
}

impl Teinte {
    pub fn new(moteur: &mut GlesRenderer, table: &Table) -> Result<Self> {
        let programme = moteur
            .compile_custom_texture_shader(
                include_str!("../shaders/table.frag"),
                &[
                    UniformName::new("table", UniformType::_1i),
                    UniformName::new("niveaux", UniformType::_1f),
                ],
            )
            .context("shader de la table de couleurs")?;
        Ok(Self {
            programme,
            table: upload(moteur, table)?,
            image: None,
        })
    }

    pub fn change(&mut self, moteur: &mut GlesRenderer, table: &Table) -> Result<()> {
        self.table = upload(moteur, table)?;
        Ok(())
    }

    /// Draws an image, then puts it on its target through the table.
    pub fn through(
        &mut self,
        moteur: &mut GlesRenderer,
        cible: &mut GlesTarget<'_>,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>, usize) -> Result<Option<SyncPoint>>,
    ) -> Result<Option<SyncPoint>> {
        let taille = Size::<i32, Physical>::from((cible.size().w, cible.size().h));
        let format = cible.format().unwrap_or(FORMAT);
        let gardee = self
            .image
            .take()
            .filter(|image| image.size() == cible.size() && image.format() == Some(format));
        // Drawn for every image: the last one is there.
        let age = usize::from(gardee.is_some());
        let image = match gardee {
            Some(image) => image,
            None => texture(moteur, format, taille)?,
        };
        let image = self.image.insert(image);
        let change = {
            let mut avant = moteur.bind(image)?;
            dessin(moteur, &mut avant, age)?.is_some()
        };
        if !change {
            return Ok(None);
        }
        let table = self.table.tex_id();
        moteur.with_context(|gl| {
            // The second unit holds the table; Smithay draws from the first
            // one, and never touches this one.
            #[allow(unsafe_code)]
            unsafe {
                gl.ActiveTexture(ffi::TEXTURE1);
                gl.BindTexture(ffi::TEXTURE_2D, table);
                for filtre in [ffi::TEXTURE_MIN_FILTER, ffi::TEXTURE_MAG_FILTER] {
                    gl.TexParameteri(ffi::TEXTURE_2D, filtre, ffi::LINEAR as i32);
                }
                gl.ActiveTexture(ffi::TEXTURE0);
            }
        })?;
        let tout = Rectangle::from_size(taille);
        let mut trame = moteur.render(cible, taille, Transform::Normal)?;
        trame.render_texture_from_to(
            image,
            Rectangle::from_size(image.size().to_f64()),
            tout,
            &[tout],
            &[tout],
            Transform::Normal,
            1.0,
            Some(&self.programme),
            &[
                Uniform::new("table", 1),
                Uniform::new("niveaux", NIVEAUX as f32),
            ],
        )?;
        Ok(Some(trame.finish()?))
    }
}

/// The table as a texture: one row, ten bits for each color.
fn upload(moteur: &mut GlesRenderer, table: &Table) -> Result<GlesTexture> {
    let mut octets = Vec::with_capacity(4 * NIVEAUX as usize);
    for rang in 0..NIVEAUX {
        let couleurs = table.at(rang as f32 / (NIVEAUX - 1) as f32);
        let [rouge, vert, bleu] = couleurs.map(|part| (part * 1023.0).round() as u32);
        let mot = rouge | vert << 10 | bleu << 20 | 3 << 30;
        octets.extend(mot.to_le_bytes());
    }
    let taille = (NIVEAUX as i32, 1).into();
    moteur
        .import_memory(&octets, DIX_BITS, taille, false)
        .context("texture de la table de couleurs")
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::{Color32F, ExportMem as _, Offscreen as _};

    use super::*;
    use crate::surface::create_renderer;

    /// Red as it is, green halved, blue turned upside down: a color taken for
    /// another shows.
    fn table(niveaux: u32) -> Table {
        let part = |rang: u32| f64::from(rang) / f64::from(niveaux - 1);
        let rampe = |quoi: fn(f64) -> f64| {
            (0..niveaux).map(move |rang| (quoi(part(rang)) * 65535.0).round() as u16)
        };
        let rampes = rampe(|part| part).chain(rampe(|part| part / 2.0));
        Table(rampes.chain(rampe(|part| 1.0 - part)).collect())
    }

    /// The finished image goes through the table, color by color, whatever
    /// the size of the table and the depth of the image.
    #[test]
    fn the_drawing_applies_the_table() {
        let mut moteur = create_renderer(None).unwrap();
        for niveaux in [2, 256, NIVEAUX, 4096] {
            let mut teinte = Teinte::new(&mut moteur, &table(niveaux)).unwrap();
            for niveau in [0_u8, 1, 77, 128, 254, 255] {
                let part = f32::from(niveau) / 255.0;
                let mut ecran: GlesTexture = moteur.create_buffer(FORMAT, (8, 4).into()).unwrap();
                let mut cible = moteur.bind(&mut ecran).unwrap();
                teinte
                    .through(&mut moteur, &mut cible, |moteur, cible, _| {
                        let tout = Rectangle::from_size((8, 4).into());
                        let mut trame = moteur.render(cible, tout.size, Transform::Normal)?;
                        trame.clear(Color32F::new(part, part, part, 1.0), &[tout])?;
                        Ok(Some(trame.finish()?))
                    })
                    .unwrap()
                    .unwrap()
                    .wait()
                    .unwrap();
                let tout = Rectangle::from_size((8, 4).into());
                let copie = moteur.copy_framebuffer(&cible, tout, FORMAT).unwrap();
                let pixels = moteur.map_texture(&copie).unwrap();
                let moitie = (part * 127.5).round() as u8;
                for vus in pixels.as_chunks::<4>().0 {
                    let voulus = [niveau, moitie, 255 - niveau, 255];
                    let pres = vus.iter().zip(voulus).all(|(a, b)| a.abs_diff(b) <= 1);
                    assert!(
                        pres,
                        "{niveaux} niveaux, {niveau} : {vus:?} pour {voulus:?}"
                    );
                }
            }
        }
    }

    /// The image stands on its feet, and nothing moves: only its colors.
    #[test]
    fn the_image_keeps_its_place() {
        let mut moteur = create_renderer(None).unwrap();
        let mut teinte = Teinte::new(&mut moteur, &table(256)).unwrap();
        let mut ecran: GlesTexture = moteur.create_buffer(FORMAT, (4, 2).into()).unwrap();
        let mut cible = moteur.bind(&mut ecran).unwrap();
        teinte
            .through(&mut moteur, &mut cible, |moteur, cible, _| {
                let mut trame = moteur.render(cible, (4, 2).into(), Transform::Normal)?;
                let tout = Rectangle::from_size((4, 2).into());
                trame.clear(Color32F::new(0.0, 0.0, 1.0, 1.0), &[tout])?;
                let coin = Rectangle::from_size((1, 1).into());
                trame.clear(Color32F::new(1.0, 1.0, 1.0, 1.0), &[coin])?;
                Ok(Some(trame.finish()?))
            })
            .unwrap()
            .unwrap()
            .wait()
            .unwrap();
        let tout = Rectangle::from_size((4, 2).into());
        let copie = moteur.copy_framebuffer(&cible, tout, FORMAT).unwrap();
        let pixels = moteur.map_texture(&copie).unwrap();
        let rouges: Vec<_> = pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        assert_eq!(rouges, [255, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// What a client lends us: read whole from its start, refused at another
    /// size, and never waited for.
    #[test]
    fn a_table_is_read_whole_or_refused() {
        use std::io::Write as _;
        let octets: Vec<u8> = (0..24_u16).flat_map(u16::to_ne_bytes).collect();
        let fichier = |octets: &[u8]| {
            let nom = c"table";
            let drapeaux = rustix::fs::MemfdFlags::CLOEXEC;
            let mut fichier = File::from(rustix::fs::memfd_create(nom, drapeaux).unwrap());
            // Its cursor stays at the end.
            fichier.write_all(octets).unwrap();
            OwnedFd::from(fichier)
        };
        let table = Table::read(fichier(&octets), 8).ok().unwrap();
        assert_eq!((table.len(), table.level(1)), (8, [1, 9, 17]));
        for niveaux in [7, 9] {
            let refus = Table::read(fichier(&octets), niveaux).err();
            assert!(matches!(refus, Some(Refus::Taille)));
        }
        let (lit, ecrit) = std::io::pipe().unwrap();
        (&ecrit).write_all(&octets).unwrap();
        assert!(Table::read(lit.into(), 8).is_ok());
        let (lit, _ecrit) = std::io::pipe().unwrap();
        assert!(matches!(Table::read(lit.into(), 8), Err(Refus::Taille)));
    }
}
