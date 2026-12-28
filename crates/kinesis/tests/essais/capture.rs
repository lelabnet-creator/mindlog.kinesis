//! The capture protocols (PRO-2), seen by their clients: screens, regions
//! and windows copied to the pixel into the buffers they hand over. The
//! verdicts of the pixels are the bench's own captures; the sharing through
//! a portal (the OBS criterion of the ticket) is not playable in the bench:
//! no session bus, no OBS. Said as an honest gap.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1, ext_foreign_toplevel_list_v1,
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1, ext_image_capture_source_v1,
    ext_output_image_capture_source_manager_v1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_cursor_session_v1, ext_image_copy_capture_frame_v1,
    ext_image_copy_capture_manager_v1, ext_image_copy_capture_session_v1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1,
};

use crate::banc::{Banc, Image, wait_for};

/// What Kinesis told this client, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Dit {
    /// The constraints of an ext session: the size of the buffers, and the
    /// shm formats that came with them.
    Contraintes {
        largeur: u32,
        hauteur: u32,
        formats: Vec<wl_shm::Format>,
    },
    /// An ext session stopped: the honest absence of a source we do not
    /// serve (the cursors of the bench).
    Arretee,
    /// An ext frame left: its transform, its damage, its timestamp.
    Pret {
        transforme: u32,
        dommages: Vec<[i32; 4]>,
        secondes: u64,
        nanos: u32,
    },
    /// An ext frame failed, with the reason of the protocol.
    Rate(u32),
    /// A screencopy copy left: its flags and its timestamp.
    CopiePret {
        y_invert: bool,
        secondes: u64,
        nanos: u32,
    },
    /// A screencopy copy failed.
    CopieRatee,
    /// The damage a screencopy copy carried.
    Dommages(Vec<[u32; 4]>),
}

/// One window seen in the ext foreign list: its handle and its title.
struct PoigneeFenetre {
    poignee: ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    titre: Option<String>,
}

/// A client that speaks the capture protocols.
struct Sujet {
    file: EventQueue<Etat>,
    etat: Etat,
}

/// Everything the client keeps, without the event queue.
struct Etat {
    poignee: QueueHandle<Etat>,
    objets: GlobalList,
    /// The list of the windows, kept alive: its handles answer.
    liste: Option<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1>,
    /// The seat, kept alive: its pointer is born from it and answers.
    _siege: wl_seat::WlSeat,
    /// The outputs: the first bound at the opening, the others as they
    /// appear in the registry.
    sorties: Vec<wl_output::WlOutput>,
    shm: wl_shm::WlShm,
    /// The pointer of the seat, for the cursor sessions.
    pointeur: Option<wl_pointer::WlPointer>,
    dits: Vec<Dit>,
    /// The windows of the ext foreign list, in the order they came.
    fenetres: Vec<PoigneeFenetre>,
    /// What the managers of the ext family announced. The managers
    /// themselves stay alive here.
    sources_ecrans: Option<ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1>,
    sources_fenetres: Option<ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1>,
    sessions: Vec<ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1>,
    /// The constraints announced by the last session.
    annonces: (u32, u32),
    /// The shm formats announced since the last batch of constraints.
    formats: Vec<wl_shm::Format>,
    /// The ext frame in flight, with its buffer, its file, and the metadata
    /// it received.
    cadre: Option<CadreExt>,
    /// The screencopy frame in flight, with what was announced of its
    /// buffer.
    copie: Option<CopieEnVol>,
}

/// An ext frame in flight: its file, its size, and the metadata it
/// received. The buffer lives in the caller.
struct CadreExt {
    frame: ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
    fichier: File,
    largeur: u32,
    hauteur: u32,
    transforme: u32,
    dommages: Vec<[i32; 4]>,
    secondes: u64,
    nanos: u32,
}

/// A screencopy frame in flight.
struct CopieEnVol {
    frame: zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
    fichier: File,
    tampon: Option<wl_buffer::WlBuffer>,
    annoncee: Option<(u32, u32)>,
    y_invert: bool,
    dommages: Vec<[u32; 4]>,
}

impl Sujet {
    fn open(socket: &Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) =
            wayland_client::globals::registry_queue_init::<Etat>(&connexion).unwrap();
        let poignee = file.handle();
        let siege: wl_seat::WlSeat = objets.bind(&poignee, 1..=9, ()).unwrap();
        let sortie: wl_output::WlOutput = objets.bind(&poignee, 1..=4, ()).unwrap();
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ()).unwrap();
        let etat = Etat {
            poignee: poignee.clone(),
            objets,
            liste: None,
            _siege: siege,
            sorties: vec![sortie],
            shm,
            pointeur: None,
            dits: Vec::new(),
            fenetres: Vec::new(),
            sources_ecrans: None,
            sources_fenetres: None,
            sessions: Vec::new(),
            annonces: (0, 0),
            formats: Vec::new(),
            cadre: None,
            copie: None,
        };
        let mut sujet = Self { file, etat };
        sujet.roundtrip();
        sujet
    }

    fn roundtrip(&mut self) {
        let Self { file, etat } = self;
        file.roundtrip(etat).unwrap();
    }

    /// The last thing said that matches this.
    fn dernier_dit(&self, quoi: &dyn Fn(&Dit) -> bool) -> Option<Dit> {
        self.etat.dits.iter().rev().find(|dit| quoi(dit)).cloned()
    }

    /// Waits for this to be said, and returns it.
    fn attend(&mut self, quoi: &dyn Fn(&Dit) -> bool) -> Dit {
        let limite = Instant::now() + Duration::from_secs(5);
        loop {
            self.roundtrip();
            if let Some(dit) = self.dernier_dit(quoi) {
                return dit;
            }
            assert!(Instant::now() < limite, "trop long : pas de verdict");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// True when this was said, after having given the queue a chance.
    fn a_dit(&mut self, quoi: &dyn Fn(&Dit) -> bool) -> bool {
        self.roundtrip();
        self.dernier_dit(quoi).is_some()
    }

    /// The number of outputs seen so far.
    fn ecrans_vus(&self) -> usize {
        self.etat.sorties.len()
    }

    /// A flat shm buffer of this size, in Abgr8888: the file its pixels
    /// live in, and the buffer to hand over.
    fn tampon_shm(&mut self, largeur: u32, hauteur: u32) -> (wl_buffer::WlBuffer, File) {
        let taille = (largeur * hauteur * 4) as i32;
        let fichier = fichier_anonyme(taille as u64);
        let reserve: wl_shm_pool::WlShmPool =
            self.etat
                .shm
                .create_pool(fichier.as_fd(), taille, &self.etat.poignee, ());
        let tampon: wl_buffer::WlBuffer = reserve.create_buffer(
            0,
            largeur as i32,
            hauteur as i32,
            (largeur * 4) as i32,
            wl_shm::Format::Abgr8888,
            &self.etat.poignee,
            (),
        );
        reserve.destroy();
        (tampon, fichier)
    }

    /// Asks for the whole screen of this rank by the wlr protocol. The
    /// pixels come back when `ready` did.
    fn copier_ecran(&mut self, rang: usize) -> (Image, Dit) {
        let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 =
            self.etat.bind_global(1..=3);
        let sortie = self.etat.sorties[rang].clone();
        self.etat.copie = Some(CopieEnVol {
            frame: manager.capture_output(0, &sortie, &self.etat.poignee, ()),
            fichier: fichier_anonyme(0),
            tampon: None,
            annoncee: None,
            y_invert: false,
            dommages: Vec::new(),
        });
        self.roundtrip();
        self.envoyer_copie(false, false);
        let dit = self.attend(&|dit| matches!(dit, Dit::CopiePret { .. } | Dit::CopieRatee));
        self.lire_copie(dit)
    }

    /// The same, of a region of the first screen, in output-local logical
    /// coordinates.
    fn copier_region(&mut self, x: i32, y: i32, largeur: i32, hauteur: i32) -> (Image, Dit) {
        let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 =
            self.etat.bind_global(1..=3);
        let sortie = self.etat.sorties[0].clone();
        self.etat.copie = Some(CopieEnVol {
            frame: manager.capture_output_region(
                0,
                &sortie,
                x,
                y,
                largeur,
                hauteur,
                &self.etat.poignee,
                (),
            ),
            fichier: fichier_anonyme(0),
            tampon: None,
            annoncee: None,
            y_invert: false,
            dommages: Vec::new(),
        });
        self.roundtrip();
        self.envoyer_copie(false, false);
        let dit = self.attend(&|dit| matches!(dit, Dit::CopiePret { .. } | Dit::CopieRatee));
        self.lire_copie(dit)
    }

    /// Orders a screencopy copy that waits for damage: it only leaves when
    /// something really changed on its screen. Nothing is waited for here:
    /// the test polls.
    fn copier_attente(&mut self) {
        let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 =
            self.etat.bind_global(1..=3);
        let sortie = self.etat.sorties[0].clone();
        self.etat.copie = Some(CopieEnVol {
            frame: manager.capture_output(0, &sortie, &self.etat.poignee, ()),
            fichier: fichier_anonyme(0),
            tampon: None,
            annoncee: None,
            y_invert: false,
            dommages: Vec::new(),
        });
        self.roundtrip();
        self.envoyer_copie(false, true);
    }

    /// Orders the copy of the frame in flight, on the buffer of the size
    /// announced — or of a wrong one, when asked for.
    fn envoyer_copie(&mut self, mauvaise_taille: bool, avec_dommages: bool) {
        let Some((largeur, hauteur)) = self.etat.copie.as_ref().and_then(|copie| copie.annoncee)
        else {
            panic!("pas de tampon annoncé");
        };
        let (largeur, hauteur) = if mauvaise_taille {
            (10u32, 10u32)
        } else {
            (largeur, hauteur)
        };
        let (tampon, fichier) = self.tampon_shm(largeur, hauteur);
        let Some(copie) = self.etat.copie.as_mut() else {
            panic!("pas de cadre de copie");
        };
        copie.tampon = Some(tampon.clone());
        copie.fichier = fichier;
        if avec_dommages {
            copie.frame.copy_with_damage(&tampon);
        } else {
            copie.frame.copy(&tampon);
        }
    }

    /// Reads what the copy of the frame in flight left in the client's
    /// buffer.
    fn lire_copie(&mut self, dit: Dit) -> (Image, Dit) {
        let Some(copie) = self.etat.copie.as_mut() else {
            panic!("pas de cadre de copie");
        };
        let (largeur, hauteur) = copie.annoncee.unwrap_or((0, 0));
        let mut fichier = std::mem::replace(&mut copie.fichier, fichier_anonyme(0));
        copie.frame.destroy();
        self.etat.copie = None;
        self.roundtrip();
        if matches!(dit, Dit::CopiePret { .. }) {
            return (
                Image {
                    largeur,
                    hauteur,
                    pixels: lire_fichier(&mut fichier),
                },
                dit,
            );
        }
        (
            Image {
                largeur,
                hauteur,
                pixels: Vec::new(),
            },
            dit,
        )
    }

    /// Opens an ext capture session on the whole screen, then captures one
    /// frame of it into a buffer of the announced size.
    fn capturer_ecran(&mut self) -> (Image, Dit) {
        {
            let Self { file, etat } = self;
            let sources: ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 =
                etat.bind_global(1..=1);
            etat.sources_ecrans = Some(sources.clone());
            let capture: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1 =
                etat.bind_global(1..=1);
            let source = sources.create_source(&etat.sorties[0], &etat.poignee, ());
            etat.sessions.push(capture.create_session(
                &source,
                ext_image_copy_capture_manager_v1::Options::empty(),
                &etat.poignee,
                (),
            ));
            file.roundtrip(etat).unwrap();
        }
        self.attendre_contraintes();
        self.capturer_ext(false)
    }

    /// Opens an ext capture session on the window of this title, then
    /// captures one frame of it.
    fn capturer_fenetre(&mut self, titre: &str) -> (Image, Dit) {
        {
            let Self { file, etat } = self;
            etat.liste = Some(etat.bind_global(1..=1));
            file.roundtrip(etat).unwrap();
            let sources: ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 =
                etat.bind_global(1..=1);
            etat.sources_fenetres = Some(sources.clone());
            let capture: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1 =
                etat.bind_global(1..=1);
            let poignee = &etat
                .fenetres
                .iter()
                .rev()
                .find(|vue| vue.titre.as_deref() == Some(titre))
                .unwrap_or_else(|| panic!("pas de fenêtre « {titre} » dans la liste"))
                .poignee;
            let source = sources.create_source(poignee, &etat.poignee, ());
            etat.sessions.push(capture.create_session(
                &source,
                ext_image_copy_capture_manager_v1::Options::empty(),
                &etat.poignee,
                (),
            ));
            file.roundtrip(etat).unwrap();
        }
        self.attendre_contraintes();
        self.capturer_ext(false)
    }

    /// A cursor session on the screen: its capture session must honestly
    /// stop, the cursors of the bench are not ours.
    fn capturer_curseur(&mut self) -> Dit {
        let Self { file, etat } = self;
        let sources: ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 =
            etat.bind_global(1..=1);
        let capture: ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1 =
            etat.bind_global(1..=1);
        let source = sources.create_source(&etat.sorties[0], &etat.poignee, ());
        let Some(pointeur) = etat.pointeur.clone() else {
            panic!("pas de pointeur sur le siège");
        };
        let curseur = capture.create_pointer_cursor_session(&source, &pointeur, &etat.poignee, ());
        let session = curseur.get_capture_session(&etat.poignee, ());
        etat.sessions.push(session);
        file.roundtrip(etat).unwrap();
        self.attend(&|dit| matches!(dit, Dit::Arretee))
    }

    /// Waits until the constraints of the last session were told.
    fn attendre_contraintes(&mut self) {
        let dit = self.attend(&|dit| matches!(dit, Dit::Contraintes { .. }));
        if let Dit::Contraintes {
            largeur,
            hauteur,
            formats,
        } = &dit
        {
            assert!(
                formats.contains(&wl_shm::Format::Abgr8888),
                "Abgr8888 non annoncé : {formats:?}"
            );
            self.etat.annonces = (*largeur, *hauteur);
        }
    }

    /// The verdict of the ext frame in flight, if it came.
    fn verdict_ext(&mut self) -> Option<Dit> {
        self.roundtrip();
        self.dernier_dit(&|dit| matches!(dit, Dit::Pret { .. } | Dit::Rate(_)))
    }

    /// Captures one frame in the last session: buffer attached, whole
    /// damage said, capture ordered. A wrong buffer when asked for. The
    /// pixels come back when `ready` did.
    fn capturer_ext(&mut self, mauvaise_taille: bool) -> (Image, Dit) {
        let (largeur, hauteur) = if mauvaise_taille {
            (10u32, 10u32)
        } else {
            self.etat.annonces
        };
        self.demander_ext(largeur, hauteur);
        self.attend(&|dit| matches!(dit, Dit::Pret { .. } | Dit::Rate(_)));
        self.lire_ext()
    }

    /// Orders a frame of the last session, in a buffer of this size, and
    /// waits for nothing.
    fn demander_ext(&mut self, largeur: u32, hauteur: u32) {
        self.etat
            .dits
            .retain(|dit| !matches!(dit, Dit::Pret { .. } | Dit::Rate(_)));
        let (tampon, fichier) = self.tampon_shm(largeur, hauteur);
        {
            let etat = &mut self.etat;
            let session = etat.sessions.last().unwrap();
            let frame = session.create_frame(&etat.poignee, ());
            frame.attach_buffer(&tampon);
            frame.damage_buffer(0, 0, largeur as i32, hauteur as i32);
            frame.capture();
            etat.cadre = Some(CadreExt {
                frame,
                fichier,
                largeur,
                hauteur,
                transforme: 0,
                dommages: Vec::new(),
                secondes: 0,
                nanos: 0,
            });
        }
        self.roundtrip();
    }

    /// What the ext frame in flight became, and its pixels.
    fn lire_ext(&mut self) -> (Image, Dit) {
        let dit = self.verdict_ext().expect("pas de verdict");
        let Some(cadre) = self.etat.cadre.as_mut() else {
            panic!("pas de cadre ext");
        };
        let (largeur, hauteur) = (cadre.largeur, cadre.hauteur);
        let mut fichier = std::mem::replace(&mut cadre.fichier, fichier_anonyme(0));
        cadre.frame.destroy();
        self.etat.cadre = None;
        self.roundtrip();
        if matches!(dit, Dit::Pret { .. }) {
            return (
                Image {
                    largeur,
                    hauteur,
                    pixels: lire_fichier(&mut fichier),
                },
                dit,
            );
        }
        (
            Image {
                largeur,
                hauteur,
                pixels: Vec::new(),
            },
            dit,
        )
    }

    /// Orders a screencopy copy on a buffer of a wrong size.
    fn copier_mauvais(&mut self) -> Dit {
        let manager: zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 =
            self.etat.bind_global(1..=3);
        let sortie = self.etat.sorties[0].clone();
        self.etat.copie = Some(CopieEnVol {
            frame: manager.capture_output(0, &sortie, &self.etat.poignee, ()),
            fichier: fichier_anonyme(0),
            tampon: None,
            annoncee: None,
            y_invert: false,
            dommages: Vec::new(),
        });
        self.roundtrip();
        self.envoyer_copie(true, false);
        self.attend(&|dit| matches!(dit, Dit::CopieRatee))
    }
}

impl Etat {
    /// Binds a global, at the asked version.
    fn bind_global<I>(&self, version: std::ops::RangeInclusive<u32>) -> I
    where
        I: wayland_client::Proxy + Clone + 'static,
        Self: Dispatch<I, ()>,
    {
        self.objets.bind(&self.poignee, version, ()).unwrap()
    }
}

/// An unnamed file, of this size, to share the pixels with the compositor.
fn fichier_anonyme(taille: u64) -> File {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let chemin =
        std::env::temp_dir().join(format!("kinesis-capture-{}-{rang}", std::process::id()));
    let fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)
        .unwrap();
    std::fs::remove_file(&chemin).unwrap();
    if taille > 0 {
        fichier.set_len(taille).unwrap();
    }
    fichier
}

/// Reads the whole file back: the pixels of a capture.
fn lire_fichier(fichier: &mut File) -> Vec<u8> {
    fichier.seek(SeekFrom::Start(0)).unwrap();
    let mut pixels = Vec::new();
    fichier.read_to_end(&mut pixels).unwrap();
    pixels
}

/// True when the two images carry the same pixels, three levels of
/// tolerance at most: one card does not round like another.
fn proches(a: &Image, b: &Image) -> bool {
    if (a.largeur, a.hauteur) != (b.largeur, b.hauteur) {
        return false;
    }
    a.pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels.as_chunks::<4>().0)
        .all(|(un, autre)| {
            un.iter()
                .zip(*autre)
                .all(|(un, autre)| un.abs_diff(autre) <= 3)
        })
}

/// Cuts this rectangle out of an image.
fn recadrer(image: &Image, x: i32, y: i32, largeur: u32, hauteur: u32) -> Image {
    let mut pixels = Vec::with_capacity((largeur * hauteur * 4) as usize);
    for ligne in y..y + hauteur as i32 {
        let depuis = (ligne as u32 * image.largeur + x as u32) as usize * 4;
        let jusque = depuis + largeur as usize * 4;
        pixels.extend_from_slice(&image.pixels[depuis..jusque]);
    }
    Image {
        largeur,
        hauteur,
        pixels,
    }
}

/// The wlr screencopy of the whole screen carries exactly what the bench's
/// own capture does, to the pixel, and says so with a timestamp.
#[test]
fn screencopy_carries_the_screen_to_the_pixel() {
    let banc = Banc::new();
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let banque = banc.capture();
    let (image, dit) = sujet.copier_ecran(0);
    let Dit::CopiePret {
        y_invert,
        secondes,
        nanos,
    } = dit
    else {
        panic!("copie ratée : {dit:?}");
    };
    assert!(!y_invert, "l'image est dite inversée");
    assert!(
        (secondes, nanos) != (0, 0) && nanos < 1_000_000_000,
        "horodatage absurde : {secondes}, {nanos}"
    );
    assert_eq!(
        (image.largeur, image.hauteur),
        (banque.largeur, banque.hauteur)
    );
    assert!(
        proches(&image, &banque),
        "l'image copiée n'est pas celle du banc"
    );
    // The tile of the bench is where it should be, its fill to the pixel.
    let place = banc.place("a");
    assert_eq!(
        image.pixel(place[0] as u32 + 10, place[1] as u32 + 10),
        [32, 96, 160],
        "la fenêtre n'est pas au bon endroit dans la copie"
    );
    drop(a);
}

/// The region copy only carries the region: its size, then its pixels.
#[test]
fn a_region_copy_only_carries_the_region() {
    let banc = Banc::new();
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let banque = banc.capture();
    let (image, dit) = sujet.copier_region(100, 50, 200, 100);
    let Dit::CopiePret { y_invert, .. } = dit else {
        panic!("copie ratée : {dit:?}");
    };
    assert!(!y_invert);
    assert_eq!((image.largeur, image.hauteur), (200, 100));
    let attendue = recadrer(&banque, 100, 50, 200, 100);
    assert!(proches(&image, &attendue), "la région n'est pas la bonne");
    drop(a);
}

/// A copy that waits for damage stays put while nothing changes, and leaves
/// on the very image that changes something. Two frames, the same.
#[test]
fn copy_with_damage_waits_for_real_damage() {
    let banc = Banc::new();
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    // The bench settles: the last image of the opening is drawn, nothing
    // moves anymore.
    std::thread::sleep(Duration::from_millis(300));
    // The very first frame leaves at once: a still screen is recorded too.
    sujet.copier_attente();
    let dit = sujet.attend(&|dit| matches!(dit, Dit::CopiePret { .. }));
    sujet.lire_copie(dit);
    sujet.etat.dits.clear();
    // The next one waits.
    sujet.copier_attente();
    for _ in 0..8 {
        assert!(
            !sujet.a_dit(&|dit| matches!(dit, Dit::CopiePret { .. } | Dit::CopieRatee)),
            "la copie est partie sans dégât"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // A gesture that really damages the screen: a window is born.
    let t = banc.tile("t");
    let dit = sujet.attend(&|dit| matches!(dit, Dit::CopiePret { .. }));
    let Dit::CopiePret { .. } = dit else {
        panic!("copie ratée : {dit:?}");
    };
    wait_for("les dégâts dits", || {
        sujet
            .dernier_dit(&|dit| matches!(dit, Dit::Dommages(dommages) if !dommages.is_empty()))
            .is_some()
    });
    // The birth of a window may take a second image, on a slow machine: its
    // damage is owed too, and a copy takes it at once.
    std::thread::sleep(Duration::from_millis(300));
    sujet.etat.dits.clear();
    sujet.copier_attente();
    if sujet.a_dit(&|dit| matches!(dit, Dit::CopiePret { .. })) {
        sujet.etat.dits.clear();
        sujet.copier_attente();
    }
    // The next one waits again: no damage since the last copy.
    for _ in 0..8 {
        assert!(
            !sujet.a_dit(&|dit| matches!(dit, Dit::CopiePret { .. } | Dit::CopieRatee)),
            "la seconde copie est partie sans dégât"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // Another gesture, another image: it leaves, its damage said.
    let u = banc.tile("u");
    let dit = sujet.attend(&|dit| matches!(dit, Dit::CopiePret { .. }));
    let Dit::CopiePret { .. } = dit else {
        panic!("seconde copie ratée : {dit:?}");
    };
    wait_for("les dégâts de la seconde", || {
        sujet
            .dernier_dit(&|dit| matches!(dit, Dit::Dommages(dommages) if !dommages.is_empty()))
            .is_some()
    });
    drop((a, t, u));
}

/// The ext capture of a screen carries the bench's own pixels, a plain
/// transform, the whole image as damage, and a timestamp.
#[test]
fn the_ext_session_captures_the_screen() {
    let banc = Banc::new();
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let banque = banc.capture();
    let (image, dit) = sujet.capturer_ecran();
    let Dit::Pret {
        transforme,
        dommages,
        secondes,
        nanos,
    } = dit
    else {
        panic!("capture ratée : {dit:?}");
    };
    assert_eq!(transforme, 0, "transforme inattendu");
    assert!(
        dommages.contains(&[0, 0, banque.largeur as i32, banque.hauteur as i32]),
        "la première frame n'est pas entièrement endommagée : {dommages:?}"
    );
    assert!(
        (secondes, nanos) != (0, 0) && nanos < 1_000_000_000,
        "horodatage absurde : {secondes}, {nanos}"
    );
    assert_eq!(
        (image.largeur, image.hauteur),
        (banque.largeur, banque.hauteur)
    );
    assert!(
        proches(&image, &banque),
        "l'image capturée n'est pas celle du banc"
    );
    drop(a);
}

/// The ext capture of a window carries its box, seen on the screen that
/// shows it.
#[test]
fn the_ext_session_captures_a_window() {
    let banc = Banc::new();
    let a = banc.window("a", (400, 300));
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let banque = banc.capture();
    let (image, dit) = sujet.capturer_fenetre("a");
    let Dit::Pret { .. } = dit else {
        panic!("capture ratée : {dit:?}");
    };
    let place = banc.place("a");
    assert_eq!((image.largeur, image.hauteur), (400, 300));
    let attendue = recadrer(&banque, place[0], place[1], 400, 300);
    assert!(
        proches(&image, &attendue),
        "la fenêtre capturée n'est pas celle du banc"
    );
    drop(a);
}

/// A shared window shows itself alone: neither what covers it nor the screen
/// it left, and never while the session is locked.
#[test]
fn a_shared_window_shows_nothing_else() {
    let banc = Banc::new();
    let a = banc.window("a", (400, 300));
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let (seule, _) = sujet.capturer_fenetre("a");
    // A smaller one comes right over it: its rim would show.
    let b = banc.window("b", (200, 150));
    let ([x, y, ..], [bx, by, ..]) = (banc.place("a"), banc.place("b"));
    assert!(bx > x && by > y && bx < x + 200 && by < y + 150);
    let ecran = recadrer(&banc.capture(), x, y, 400, 300);
    assert!(!proches(&seule, &ecran), "b ne se voit pas sur a");
    drop(sujet);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let (couverte, _) = sujet.capturer_fenetre("a");
    assert!(
        proches(&seule, &couverte),
        "ce qui couvre la fenêtre se voit"
    );
    // On the screen 2, nobody looks at « a » anymore: it is still itself.
    banc.alt(&[3]);
    wait_for("l'écran 2", || banc.state().numero == 2);
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let (ailleurs, _) = sujet.capturer_fenetre("a");
    assert!(
        proches(&seule, &ailleurs),
        "la fenêtre d'ailleurs est fausse"
    );
    drop((a, b));
}

/// A share is a long session: the next frame waits for a change, the new
/// size is told, and the end of the window ends it.
#[test]
fn a_share_follows_its_window_to_the_end() {
    let banc = Banc::new();
    let a = banc.tile("a");
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let (image, _) = sujet.capturer_fenetre("a");
    let avant = (image.largeur, image.hauteur);
    std::thread::sleep(Duration::from_millis(300));
    // Nothing changes: nothing leaves.
    sujet.demander_ext(avant.0, avant.1);
    for _ in 0..8 {
        assert!(sujet.verdict_ext().is_none(), "une image sans changement");
        std::thread::sleep(Duration::from_millis(50));
    }
    // A neighbour takes half of its place: the frame of the old size fails,
    // the new size is told, and a frame of this size comes.
    sujet
        .etat
        .dits
        .retain(|dit| !matches!(dit, Dit::Contraintes { .. }));
    let b = banc.tile("b");
    sujet.attend(&|dit| matches!(dit, Dit::Contraintes { .. }));
    let dit = sujet.attend(&|dit| matches!(dit, Dit::Pret { .. } | Dit::Rate(_)));
    assert!(
        matches!(dit, Dit::Rate(1)),
        "image à l'ancienne taille : {dit:?}"
    );
    sujet.lire_ext();
    let voulue = banc.place("a");
    let voulue = (voulue[2] as u32, voulue[3] as u32);
    wait_for("la nouvelle taille", || {
        sujet.roundtrip();
        sujet.attendre_contraintes();
        sujet.etat.annonces == voulue
    });
    let (image, dit) = sujet.capturer_ext(false);
    assert!(matches!(dit, Dit::Pret { .. }), "image refusée : {dit:?}");
    assert_eq!((image.largeur, image.hauteur), voulue);
    assert_ne!(voulue, avant);
    // The window closes: the share stops, without a word more.
    sujet.demander_ext(voulue.0, voulue.1);
    drop(a);
    sujet.attend(&|dit| matches!(dit, Dit::Arretee));
    wait_for("le compositeur vivant", || banc.state().images > 0);
    drop(b);
}

/// The second screen, plugged in by the control socket, is captured on its
/// own: the wlr copy of its output is the bench's capture of the screen 2.
#[test]
fn the_second_screen_is_captured_on_its_own() {
    let banc = Banc::new();
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    assert_eq!(
        banc.request(&kinesis_ipc::Demande::EcranAjouter),
        kinesis_ipc::Reponse::Fait
    );
    wait_for("la sortie ajoutée", || {
        sujet.roundtrip();
        sujet.ecrans_vus() == 2
    });
    let (image, dit) = sujet.copier_ecran(1);
    let Dit::CopiePret { .. } = dit else {
        panic!("copie ratée : {dit:?}");
    };
    let fichier = banc.dossier.join("capture-2.png");
    assert_eq!(
        banc.request(&kinesis_ipc::Demande::CaptureEcran {
            ecran: 2,
            fichier: fichier.clone(),
        }),
        kinesis_ipc::Reponse::Fait
    );
    let banque = Image::load(&fichier);
    assert_eq!(
        (image.largeur, image.hauteur),
        (banque.largeur, banque.hauteur)
    );
    assert!(
        proches(&image, &banque),
        "l'écran 2 copié n'est pas celui du banc"
    );
}

/// A wrong buffer fails its frame, and the compositor carries on.
#[test]
fn a_wrong_buffer_fails_without_taking_the_compositor_down() {
    let banc = Banc::new();
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    // By the wlr protocol: failed.
    let dit = sujet.copier_mauvais();
    assert!(matches!(dit, Dit::CopieRatee), "copie acceptée : {dit:?}");
    // By the ext protocol: failed, the reason being the constraints.
    sujet.capturer_ecran();
    let (_, dit) = sujet.capturer_ext(true);
    let Dit::Rate(raison) = dit else {
        panic!("capture acceptée : {dit:?}");
    };
    assert_eq!(raison, 1, "la raison n'est pas celle des contraintes");
    // The compositor answers still, and renders still (QUA-3).
    wait_for("le compositeur vivant", || banc.state().images > 0);
}

/// The cursor capture sessions stop honestly: the cursors of the bench are
/// not Kinesis's to give.
#[test]
fn cursor_sessions_stop_honestly() {
    let banc = Banc::new();
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let dit = sujet.capturer_curseur();
    assert!(matches!(dit, Dit::Arretee), "session de curseur vivante");
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Etat {
    fn event(
        etat: &mut Self,
        registre: &wl_registry::WlRegistry,
        evenement: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = evenement
            && interface == "wl_output"
        {
            let sortie = registre.bind::<wl_output::WlOutput, (), Self>(name, version, poignee, ());
            etat.sorties.push(sortie);
        }
    }
}

impl Dispatch<ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1, ()> for Etat {
    wayland_client::event_created_child!(
        Etat,
        ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        [
            ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (
                ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
                ()
            ),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        evenement: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = evenement {
            etat.fenetres.push(PoigneeFenetre {
                poignee: toplevel,
                titre: None,
            });
        }
    }
}

impl Dispatch<ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        poignee: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        evenement: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Event::Title { title } = evenement
            && let Some(vue) = etat.fenetres.iter_mut().find(|vue| vue.poignee == *poignee)
        {
            vue.titre = Some(title);
        }
    }
}

impl Dispatch<ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
        evenement: ext_image_copy_capture_session_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                etat.annonces = (width, height);
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat { format } => {
                if let WEnum::Value(format) = format
                    && format == wl_shm::Format::Abgr8888
                {
                    etat.formats.push(format);
                }
            }
            ext_image_copy_capture_session_v1::Event::Done => {
                let (largeur, hauteur) = etat.annonces;
                etat.dits.push(Dit::Contraintes {
                    largeur,
                    hauteur,
                    formats: std::mem::take(&mut etat.formats),
                });
            }
            ext_image_copy_capture_session_v1::Event::Stopped => {
                etat.dits.push(Dit::Arretee);
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
        evenement: ext_image_copy_capture_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(cadre) = etat.cadre.as_mut() else {
            return;
        };
        match evenement {
            ext_image_copy_capture_frame_v1::Event::Transform {
                transform: WEnum::Value(transforme),
            } => cadre.transforme = transforme as u32,
            ext_image_copy_capture_frame_v1::Event::Damage {
                x,
                y,
                width,
                height,
            } => {
                cadre.dommages.push([x, y, width, height]);
            }
            ext_image_copy_capture_frame_v1::Event::PresentationTime {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                cadre.secondes = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                cadre.nanos = tv_nsec;
            }
            ext_image_copy_capture_frame_v1::Event::Ready => {
                etat.dits.push(Dit::Pret {
                    transforme: cadre.transforme,
                    dommages: cadre.dommages.clone(),
                    secondes: cadre.secondes,
                    nanos: cadre.nanos,
                });
            }
            ext_image_copy_capture_frame_v1::Event::Failed { reason } => {
                let raison = match reason {
                    WEnum::Value(raison) => raison as u32,
                    WEnum::Unknown(valeur) => valeur,
                };
                etat.dits.push(Dit::Rate(raison));
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_image_copy_capture_cursor_session_v1::ExtImageCopyCaptureCursorSessionV1, ()>
    for Etat
{
    fn event(
        _: &mut Self,
        _: &ext_image_copy_capture_cursor_session_v1::ExtImageCopyCaptureCursorSessionV1,
        _: ext_image_copy_capture_cursor_session_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        evenement: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(copie) = etat.copie.as_mut() else {
            return;
        };
        match evenement {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(wl_shm::Format::Abgr8888),
                width,
                height,
                stride,
            } => {
                copie.annoncee = Some((width, height));
                assert_eq!(stride, width * 4, "pas attendu");
            }
            zwlr_screencopy_frame_v1::Event::Flags {
                flags: WEnum::Value(drapeaux),
            } => {
                copie.y_invert = drapeaux.contains(zwlr_screencopy_frame_v1::Flags::YInvert);
            }
            zwlr_screencopy_frame_v1::Event::Damage {
                x,
                y,
                width,
                height,
            } => {
                copie.dommages.push([x, y, width, height]);
            }
            zwlr_screencopy_frame_v1::Event::Ready {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                etat.dits.push(Dit::CopiePret {
                    y_invert: copie.y_invert,
                    secondes: (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo),
                    nanos: tv_nsec,
                });
                etat.dits.push(Dit::Dommages(copie.dommages.clone()));
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                etat.dits.push(Dit::CopieRatee);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Etat {
    fn event(
        etat: &mut Self,
        siege: &wl_seat::WlSeat,
        evenement: wl_seat::Event,
        _: &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capacites),
        } = evenement
            && capacites.contains(wl_seat::Capability::Pointer)
        {
            etat.pointeur = Some(siege.get_pointer(poignee, ()));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Etat {
    fn event(
        _: &mut Self,
        _: &wl_pointer::WlPointer,
        _: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Etat: ignore wl_output::WlOutput);
delegate_noop!(Etat: ignore wl_shm::WlShm);
delegate_noop!(Etat: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Etat: ignore wl_buffer::WlBuffer);
delegate_noop!(Etat: ignore ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Etat: ignore ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Etat: ignore ext_image_capture_source_v1::ExtImageCaptureSourceV1);
delegate_noop!(Etat: ignore ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1);
delegate_noop!(Etat: ignore zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1);
