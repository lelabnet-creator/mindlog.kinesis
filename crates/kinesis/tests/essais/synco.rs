//! Explicit synchronization (`linux-drm-syncobj`): the protocol leg of
//! AFF-3, played by hand at the level of the messages, without EGL or
//! Vulkan on the client side.
//!
//! A client draws its window into a dmabuf it allocates itself (a dumb
//! buffer of the card, exported through PRIME), and gives the compositor a
//! timeline of the same card along with each buffer: the acquire point,
//! signaled when the buffer is ready, and the release point, the compositor
//! signals it when the buffer can be reused. A real client lets its GPU
//! signal the acquire point; here, the process itself does it with the
//! ioctls of the card — the protocol leg is the same, only the fence comes
//! from the CPU and not from a shader.
//!
//! What is proven at the bench: the global is served on a card that can
//! watch the points, a timeline imports, a commit whose acquire point is
//! silent holds its window (and it alone) until the point fires, the
//! release point of the replaced buffer fires, and a client that never
//! signals holds its own window without freezing the compositor. What
//! stays open: the verdict « sans scintillement sur NVIDIA » of AFF-3,
//! which takes Firefox, a Vulkan game and mpv on the real card — and the
//! fence of the frame itself, which here comes from the CPU and not from
//! the GPU of a rendering client.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::DrmDeviceFd;
use smithay::reexports::drm::control::Device as _;
use smithay::reexports::drm::control::syncobj;
use smithay::utils::DeviceFd;
use smithay::wayland::drm_syncobj::supports_syncobj_eventfd;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1,
};
use wayland_protocols::wp::linux_drm_syncobj::v1::client::{
    wp_linux_drm_syncobj_manager_v1, wp_linux_drm_syncobj_surface_v1,
    wp_linux_drm_syncobj_timeline_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::banc::{Banc, Image, wait_for};

/// The interface the compositor must advertise to play this essai.
const GLOBAL: &str = "wp_linux_drm_syncobj_manager_v1";

/// The card of the essai: the first render node that watches timeline
/// points — the same choice the compositor makes at startup. None when the
/// machine has no such node: the whole protocol leg is unplayable there.
struct Carte {
    peripherique: DrmDeviceFd,
}

impl Carte {
    /// Opens the first render node that can watch the points.
    fn open() -> Option<Self> {
        let mut noeuds: Vec<_> = std::fs::read_dir("/dev/dri")
            .ok()?
            .filter_map(Result::ok)
            .map(|entree| entree.path())
            .filter(|chemin| {
                chemin
                    .file_name()
                    .is_some_and(|nom| nom.as_encoded_bytes().starts_with(b"renderD"))
            })
            .collect();
        noeuds.sort();
        noeuds.into_iter().find_map(|chemin| {
            let fichier = File::open(&chemin).ok()?;
            let peripherique = DrmDeviceFd::new(DeviceFd::from(rustix::fd::OwnedFd::from(fichier)));
            supports_syncobj_eventfd(&peripherique).then_some(Self { peripherique })
        })
    }

    /// A timeline: a fresh syncobj of the card, exported for the compositor.
    /// The handle stays here for the ioctls, the descriptor goes away.
    fn timeline(&self) -> syncobj::Handle {
        self.peripherique.create_syncobj(false).unwrap()
    }

    /// Imports a timeline into the compositor through this client: it
    /// returns the handle the ioctls of the essai keep using.
    fn import_timeline(&self, sujet: &mut Sujet) -> syncobj::Handle {
        let poignee = self.timeline();
        let donne = self
            .peripherique
            .syncobj_to_fd(poignee, false)
            .expect("export du syncobj");
        sujet.import_timeline(donne);
        poignee
    }

    /// Signals this point of this timeline: what the GPU of a real client
    /// does when its rendering is done.
    fn signal(&self, poignee: syncobj::Handle, point: u64) {
        self.peripherique
            .syncobj_timeline_signal(&[poignee], &[point])
            .expect("signal du point");
    }

    /// The last point already signaled on this timeline.
    fn last_signaled(&self, poignee: syncobj::Handle) -> u64 {
        let mut points = [0u64];
        self.peripherique
            .syncobj_timeline_query(&[poignee], &mut points, false)
            .expect("lecture du syncobj");
        points[0]
    }

    /// A dmabuf, painted: the memory is a sealed memfd the kernel turns
    /// into a dma-buf. The allocator of the card itself is not usable here
    /// — the render node of a card like NVIDIA refuses the dumb buffers —
    /// and the compositor imports the linear dma-buf all the same.
    fn buffer(&self, largeur: u32, hauteur: u32, teinte: [u8; 3]) -> Tampon {
        let pas = largeur * 4;
        // The kernel only turns a page-aligned memory into a dma-buf: the
        // stride stays ours, the tail is padded.
        let octets = u64::from(pas) * u64::from(hauteur);
        let alignes = octets.div_ceil(4096) * 4096;
        let memoire = rustix::fs::memfd_create(
            "kinesis-essai",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )
        .expect("memfd");
        let fichier = File::from(memoire);
        fichier.set_len(alignes).expect("taille du memfd");
        // The tint: XRGB8888 in memory, blue, green, red, unused. Painted
        // before the seals, which close the file to further writes.
        let mut pixels = vec![0u8; octets as usize];
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [teinte[2], teinte[1], teinte[0], 255];
        }
        fichier.write_all_at(&pixels, 0).expect("peinture du memfd");
        // The one seal the kernel requires of a memfd turned into a dma-buf.
        rustix::fs::fcntl_add_seals(&fichier, rustix::fs::SealFlags::SHRINK)
            .expect("scellage du memfd");
        let dmabuf = udmabuf(&fichier, alignes).expect("udmabuf");
        Tampon {
            dmabuf,
            largeur: largeur as i32,
            hauteur: hauteur as i32,
            pas,
        }
    }
}

/// `UDMABUF_CREATE`: `_IOW('u', 0x42, struct udmabuf_create)`.
#[repr(C)]
struct Creation {
    memfd: u32,
    flags: u32,
    offset: u64,
    size: u64,
}

/// `_IOW`, computed the way the kernel headers do.
const fn iow(group: u8, number: u8, taille: usize) -> std::ffi::c_ulong {
    ((1u64 << 30) | ((taille as u64) << 16) | ((group as u64) << 8) | (number as u64))
        as std::ffi::c_ulong
}

// The raw ioctl of the C library: the request takes the address of the
// creation and answers with the descriptor of the dma-buf.
#[allow(unsafe_code)]
unsafe extern "C" {
    fn ioctl(descripteur: i32, requete: std::ffi::c_ulong, ...) -> std::ffi::c_int;
}

/// The dma-buf of this memfd.
#[allow(unsafe_code)]
fn udmabuf(memoire: &File, octets: u64) -> std::io::Result<OwnedFd> {
    let peripherique = File::options()
        .read(true)
        .write(true)
        .open("/dev/udmabuf")?;
    let creation = Creation {
        memfd: memoire.as_raw_fd() as u32,
        flags: 0,
        offset: 0,
        size: octets,
    };
    // SAFETY: `Creation` carries the layout of `struct udmabuf_create`; the
    // call only reads it and answers with a fresh descriptor.
    #[allow(unsafe_code)]
    let retour = unsafe {
        ioctl(
            peripherique.as_raw_fd(),
            iow(b'u', 0x42, std::mem::size_of::<Creation>()),
            core::ptr::from_ref(&creation),
        )
    };
    if retour < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the descriptor is fresh from the kernel, owned from now on.
    Ok(unsafe { OwnedFd::from_raw_fd(retour) })
}

/// A dmabuf, ready to be handed to the compositor.
struct Tampon {
    dmabuf: OwnedFd,
    largeur: i32,
    hauteur: i32,
    pas: u32,
}

/// A client that speaks the explicit sync protocol, at the level of its
/// messages.
struct Sujet {
    file: EventQueue<Etat>,
    etat: Etat,
}

/// Everything the client keeps, without the event queue.
struct Etat {
    poignee: QueueHandle<Etat>,
    objets: GlobalList,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    xdg: Option<xdg_surface::XdgSurface>,
    dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
    syncobj: wp_linux_drm_syncobj_manager_v1::WpLinuxDrmSyncobjManagerV1,
    /// The extension of the surface for the points.
    syncobj_surface: Option<wp_linux_drm_syncobj_surface_v1::WpLinuxDrmSyncobjSurfaceV1>,
    /// The timeline imported last.
    timeline: Option<wp_linux_drm_syncobj_timeline_v1::WpLinuxDrmSyncobjTimelineV1>,
    /// The serial of the last configure received.
    serie: u32,
    /// True once the compositor has configured the window.
    configuree: bool,
}

impl Sujet {
    /// Connects to this bench and binds what the protocol leg needs. The
    /// global of the explicit sync must be there.
    fn open(socket: &std::path::Path) -> Self {
        let flux = UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (objets, file) = registry_queue_init::<Etat>(&connexion).unwrap();
        let poignee = file.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ()).unwrap();
        let shm: wl_shm::WlShm = objets.bind(&poignee, 1..=1, ()).unwrap();
        let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 =
            objets.bind(&poignee, 3..=5, ()).unwrap();
        let syncobj: wp_linux_drm_syncobj_manager_v1::WpLinuxDrmSyncobjManagerV1 =
            objets.bind(&poignee, 1..=1, ()).unwrap();
        let surface = compositeur.create_surface(&poignee, ());
        let etat = Etat {
            poignee: poignee.clone(),
            objets,
            shm,
            surface,
            xdg: None,
            dmabuf,
            syncobj,
            syncobj_surface: None,
            timeline: None,
            serie: 0,
            configuree: false,
        };
        let mut sujet = Self { file, etat };
        sujet.roundtrip();
        sujet
    }

    fn roundtrip(&mut self) {
        self.file.roundtrip(&mut self.etat).unwrap();
    }

    /// True when this connection died — what the compositor does to a
    /// client whose commit breaks the rules of the protocol.
    fn dead(&mut self) -> bool {
        self.file.roundtrip(&mut self.etat).is_err()
    }

    /// Imports this timeline descriptor: the compositor keeps watching the
    /// points of it.
    fn import_timeline(&mut self, donne: OwnedFd) {
        self.etat.timeline = Some(self.etat.syncobj.import_timeline(
            donne.as_fd(),
            &self.etat.poignee,
            (),
        ));
        self.roundtrip();
    }

    /// Extends the surface with its explicit sync object.
    fn syncobj_surface(&mut self) {
        self.etat.syncobj_surface = Some(self.etat.syncobj.get_surface(
            &self.etat.surface,
            &self.etat.poignee,
            (),
        ));
        self.roundtrip();
    }

    /// Opens an xdg window of this name: the initial commit, then the
    /// configure received. No buffer yet, no point yet.
    fn window(&mut self, nom: &str) {
        let base: xdg_wm_base::XdgWmBase = self
            .etat
            .objets
            .bind(&self.etat.poignee, 1..=6, ())
            .unwrap();
        let xdg = base.get_xdg_surface(&self.etat.surface, &self.etat.poignee, ());
        let toplevel = xdg.get_toplevel(&self.etat.poignee, ());
        toplevel.set_app_id(nom.into());
        toplevel.set_title(nom.into());
        self.etat.xdg = Some(xdg);
        self.etat.surface.commit();
        self.roundtrip();
        assert!(self.etat.configuree, "pas de configure pour {nom}");
        let _ = toplevel;
    }

    /// Acknowledges the configure received: the window accepts its place.
    fn ack_configure(&mut self) {
        let (serie, xdg) = (self.etat.serie, self.etat.xdg.clone().unwrap());
        xdg.ack_configure(serie);
    }

    /// Hands this dmabuf over with these points, and commits: the frame of
    /// a real client, minus the GPU work.
    fn present(&mut self, tampon: &Tampon, acquisition: u64, restitution: u64) {
        let timeline = self.etat.timeline.clone().unwrap();
        let params = self.etat.dmabuf.create_params(&self.etat.poignee, ());
        params.add(tampon.dmabuf.as_fd(), 0, 0, tampon.pas, 0, 0);
        let objet = params.create_immed(
            tampon.largeur,
            tampon.hauteur,
            Fourcc::Xrgb8888 as u32,
            zwp_linux_buffer_params_v1::Flags::empty(),
            &self.etat.poignee,
            (),
        );
        params.destroy();
        let syncobj_surface = self.etat.syncobj_surface.clone().unwrap();
        syncobj_surface.set_acquire_point(
            &timeline,
            (acquisition >> 32) as u32,
            acquisition as u32,
        );
        syncobj_surface.set_release_point(
            &timeline,
            (restitution >> 32) as u32,
            restitution as u32,
        );
        self.etat.surface.attach(Some(&objet), 0, 0);
        self.etat
            .surface
            .damage_buffer(0, 0, tampon.largeur, tampon.hauteur);
        self.etat.surface.commit();
        self.roundtrip();
    }

    /// A flat shm buffer, committed after the points asked for: what the
    /// protocol refuses beside explicit sync points.
    fn present_shm_after_points(&mut self, acquisition: bool, restitution: bool) {
        let timeline = self.etat.timeline.clone().unwrap();
        let syncobj_surface = self.etat.syncobj_surface.clone().unwrap();
        if acquisition {
            syncobj_surface.set_acquire_point(&timeline, 0, 1);
        }
        if restitution {
            syncobj_surface.set_release_point(&timeline, 0, 2);
        }
        let mut pixels = vec![0u8; 64 * 64 * 4];
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [60, 200, 10, 255];
        }
        let chemin = std::env::temp_dir().join(format!(
            "kinesis-synco-{}-{}",
            std::process::id(),
            pixels.len()
        ));
        let mut fichier = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&chemin)
            .unwrap();
        fichier.write_all(&pixels).unwrap();
        std::fs::remove_file(&chemin).unwrap();
        let reserve: wl_shm_pool::WlShmPool =
            self.etat
                .shm
                .create_pool(fichier.as_fd(), pixels.len() as i32, &self.etat.poignee, ());
        let objet: wl_buffer::WlBuffer = reserve.create_buffer(
            0,
            64,
            64,
            64 * 4,
            wl_shm::Format::Argb8888,
            &self.etat.poignee,
            (),
        );
        reserve.destroy();
        self.etat.surface.attach(Some(&objet), 0, 0);
        self.etat.surface.commit();
    }
}

/// True when the bench advertises the explicit sync global.
fn bench_serves_syncobj(banc: &Banc) -> bool {
    let flux = UnixStream::connect(banc.dossier.join("wayland-1")).unwrap();
    let connexion = Connection::from_socket(flux).unwrap();
    let (objets, mut file) =
        wayland_client::globals::registry_queue_init::<SansRien>(&connexion).unwrap();
    file.roundtrip(&mut SansRien).unwrap();
    objets
        .contents()
        .clone_list()
        .iter()
        .any(|global| global.interface == GLOBAL)
}

/// True when the compositor of this bench imports the dmabufs of a client:
/// the positive path needs it, the software renderers of some machines
/// refuse the buffers of a real card.
fn importe_ici(banc: &Banc, carte: &Carte) -> bool {
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let _poignee = carte.import_timeline(&mut sujet);
    let tampon = carte.buffer(64, 64, [0, 0, 0]);
    let params = sujet.etat.dmabuf.create_params(&sujet.etat.poignee, ());
    params.add(tampon.dmabuf.as_fd(), 0, 0, tampon.pas, 0, 0);
    let _objet = params.create_immed(
        64,
        64,
        Fourcc::Xrgb8888 as u32,
        zwp_linux_buffer_params_v1::Flags::empty(),
        &sujet.etat.poignee,
        (),
    );
    // A failed import is a protocol error: the connection dies with it.
    !sujet.dead()
}

/// The gate: a buffer whose acquire point is silent holds its window back,
/// and the window arrives once the point fires. The frame stays
/// interactive: a click reaches it, its pixels are the ones of the buffer.
#[test]
fn a_buffer_waits_for_its_acquire_point() {
    let Some(carte) = Carte::open() else {
        eprintln!("pas de carte à syncobj : essai non joué");
        return;
    };
    let banc = Banc::new();
    assert!(
        bench_serves_syncobj(&banc),
        "la carte peut observer les points mais le global manque"
    );
    assert!(
        importe_ici(&banc, &carte),
        "les dmabufs de la carte ne s'importent pas ici"
    );
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.syncobj_surface();
    let poignee = carte.import_timeline(&mut sujet);
    sujet.window("synco");
    sujet.ack_configure();
    // The first frame, with its two points, whose acquire stays silent:
    // the window must not show up.
    let tampon = carte.buffer(640, 400, [40, 90, 230]);
    sujet.present(&tampon, 1, 2);
    for _ in 0..10 {
        sujet.roundtrip();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !banc
            .state()
            .fenetres
            .iter()
            .any(|f| f.application == "synco"),
        "la fenêtre est apparue avant le point d'acquisition"
    );
    // The point fires: the held state applies and the window is there.
    carte.signal(poignee, 1);
    wait_for("la fenêtre arrivée au point d'acquisition", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "synco")
    });
    // What it shows is the buffer the essai painted: the window is tiled
    // aside from the edges (gaps), so the probe avoids them.
    let image = banc.capture();
    assert!(
        proche(image.pixel(100, 100), [40, 90, 230], 12),
        "le dmabuf ne se rend pas : {:?}",
        image.pixel(100, 100)
    );
    // A gesture reaches the window: a click gives it the keyboard.
    banc.move_mouse(320.0, 200.0);
    banc.button(0x110, true);
    banc.button(0x110, false);
    wait_for("la fenêtre active au clic", || {
        banc.active().as_deref() == Some("synco")
    });
}

/// The release: the point of the replaced buffer fires, and only when the
/// buffer that replaces it is ready itself.
#[test]
fn the_release_point_fires_when_the_buffer_is_replaced() {
    let Some(carte) = Carte::open() else {
        eprintln!("pas de carte à syncobj : essai non joué");
        return;
    };
    let banc = Banc::new();
    assert!(bench_serves_syncobj(&banc), "le global de syncobj manque");
    assert!(
        importe_ici(&banc, &carte),
        "les dmabufs de la carte ne s'importent pas ici"
    );
    let mut sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    sujet.syncobj_surface();
    let poignee_a = carte.import_timeline(&mut sujet);
    sujet.window("synco");
    sujet.ack_configure();
    let premier = carte.buffer(640, 400, [40, 90, 230]);
    sujet.present(&premier, 1, 2);
    carte.signal(poignee_a, 1);
    wait_for("la première image montrée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "synco")
    });
    // A second frame on its own timeline, whose acquire stays silent: the
    // release of the first buffer must not fire, the compositor holds the
    // first one while waiting for the second.
    let poignee_b = carte.timeline();
    let donne = carte
        .peripherique
        .syncobj_to_fd(poignee_b, false)
        .expect("export du syncobj");
    sujet.import_timeline(donne);
    let second = carte.buffer(640, 400, [220, 60, 40]);
    sujet.present(&second, 1, 2);
    for _ in 0..10 {
        sujet.roundtrip();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        carte.last_signaled(poignee_a) < 2,
        "le premier tampon est dit fini avant que le second soit prêt"
    );
    // The second buffer is ready: its commit applies, the first buffer
    // stops being the image of the surface, and its release point fires.
    carte.signal(poignee_b, 1);
    wait_for("le premier tampon rendu", || {
        carte.last_signaled(poignee_a) >= 2
    });
}

/// The liar: a client whose acquire point never fires holds its own
/// window, and nothing else (QUA-3). The compositor keeps rendering,
/// moving and answering, without leaking memory.
#[test]
fn a_lying_client_holds_only_itself() {
    let Some(carte) = Carte::open() else {
        eprintln!("pas de carte à syncobj : essai non joué");
        return;
    };
    let banc = Banc::new();
    assert!(bench_serves_syncobj(&banc), "le global de syncobj manque");
    assert!(
        importe_ici(&banc, &carte),
        "les dmabufs de la carte ne s'importent pas ici"
    );
    // Two living windows, so the compositor has something to hold onto.
    let a = banc.tile("a");
    let b = banc.tile("b");
    // The liar commits its frame, its acquire point at 10, never signaled.
    let mut menteur = Sujet::open(&banc.dossier.join("wayland-1"));
    menteur.syncobj_surface();
    carte.import_timeline(&mut menteur);
    menteur.window("menteur");
    menteur.ack_configure();
    let tampon = carte.buffer(400, 300, [90, 40, 200]);
    menteur.present(&tampon, 10, 11);
    for _ in 0..10 {
        menteur.roundtrip();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !banc
            .state()
            .fenetres
            .iter()
            .any(|f| f.application == "menteur"),
        "la fenêtre du menteur est apparue"
    );
    // While the liar holds: a third window arrives and takes the keyboard.
    let c = banc.tile("c");
    assert_eq!(
        banc.active().as_deref(),
        Some("c"),
        "la vie du bureau s'est arrêtée sous le menteur"
    );
    // The image of the bench ages only on real changes: we mark two of
    // them, spaced out enough for the coalesced rendering of the memory
    // mode to produce a frame for each one.
    std::thread::sleep(Duration::from_millis(400));
    let avant_images = banc.state().images;
    banc.move_mouse(200.0, 400.0);
    banc.button(0x110, true);
    banc.button(0x110, false);
    wait_for("le clic rendu sous le menteur", || {
        banc.active().as_deref() == Some("a")
    });
    let avant_image = banc.capture();
    // Then the third window leaves: another change, another image.
    drop(c);
    wait_for("la fenêtre partie sous le menteur", || {
        banc.state().fenetres.iter().all(|f| f.application != "c")
    });
    std::thread::sleep(Duration::from_millis(400));
    let pendant_image = banc.capture();
    assert!(
        differente(&avant_image, &pendant_image),
        "l'image ne change plus sous le menteur"
    );
    let apres = banc.state();
    assert!(
        apres.images > avant_images,
        "plus aucune image ne sort sous le menteur : {} puis {}",
        avant_images,
        apres.images
    );
    // One stuck transaction and one pending buffer must weigh nothing: the
    // memory of the compositor, already warm (the captures allocated their
    // textures), does not grow while the life goes on under the liar.
    let _chauffe = banc.capture();
    let memoire_avant = banc.resident_memory();
    let d = banc.tile("d");
    std::thread::sleep(Duration::from_millis(400));
    let _finale = banc.capture();
    drop(d);
    std::thread::sleep(Duration::from_millis(400));
    let memoire = banc.resident_memory();
    assert!(
        memoire.saturating_sub(memoire_avant) < 12 * 1024 * 1024,
        "le menteur fait grossir le compositeur : {} octets",
        memoire.saturating_sub(memoire_avant)
    );
    // The liar leaves: nothing of it stays behind.
    drop(menteur);
    drop((a, b));
}

/// The commits that break the rules of the protocol are refused: each one
/// kills its client, and none of them disturbs the compositor.
#[test]
fn the_refused_commits_are_refused() {
    let Some(carte) = Carte::open() else {
        eprintln!("pas de carte à syncobj : essai non joué");
        return;
    };
    let banc = Banc::new();
    assert!(bench_serves_syncobj(&banc), "le global de syncobj manque");
    let socket = banc.dossier.join("wayland-1");
    let refuse = |prepare: &dyn Fn(&mut Sujet)| {
        let mut sujet = Sujet::open(&socket);
        sujet.syncobj_surface();
        carte.import_timeline(&mut sujet);
        prepare(&mut sujet);
        assert!(
            sujet.dead(),
            "le client a survécu à un commit qui devait être refusé"
        );
    };
    // Points without buffer.
    refuse(&|sujet: &mut Sujet| {
        let timeline = sujet.etat.timeline.clone().unwrap();
        let syncobj_surface = sujet.etat.syncobj_surface.clone().unwrap();
        syncobj_surface.set_acquire_point(&timeline, 0, 1);
        syncobj_surface.set_release_point(&timeline, 0, 2);
        sujet.etat.surface.commit();
    });
    // An acquire point without a release point.
    refuse(&|sujet: &mut Sujet| {
        sujet.present_shm_after_points(true, false);
    });
    // A release point without an acquire point.
    refuse(&|sujet: &mut Sujet| {
        sujet.present_shm_after_points(false, true);
    });
    // A release point that does not come after its acquire point.
    refuse(&|sujet: &mut Sujet| {
        let timeline = sujet.etat.timeline.clone().unwrap();
        let syncobj_surface = sujet.etat.syncobj_surface.clone().unwrap();
        syncobj_surface.set_acquire_point(&timeline, 0, 5);
        syncobj_surface.set_release_point(&timeline, 0, 5);
        sujet.present_shm_after_points(false, false);
    });
    // Points beside a buffer that is no dmabuf.
    refuse(&|sujet: &mut Sujet| {
        sujet.present_shm_after_points(true, true);
    });
}

/// A state that binds nothing, for the registry probe.
struct SansRien;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for SansRien {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// True when these two captures differ: life on the screen.
fn differente(a: &Image, b: &Image) -> bool {
    assert_eq!((a.largeur, a.hauteur), (b.largeur, b.hauteur));
    let pas = (a.pixels.len() / 4 / 100).max(1) * 4;
    a.pixels
        .chunks(pas)
        .zip(b.pixels.chunks(pas))
        .any(|(de, vers)| de != vers)
}

/// True when these two tints stand within this tolerance, channel by
/// channel: a card does not round like another.
fn proche(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter()
        .zip(b)
        .all(|(de, vers)| de.abs_diff(vers) <= tolerance)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Etat {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            etat.serie = serial;
            etat.configuree = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Etat {
    fn event(
        _: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        _: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Etat {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
        }
    }
}

delegate_noop!(Etat: ignore wl_compositor::WlCompositor);
delegate_noop!(Etat: ignore wl_shm::WlShm);
delegate_noop!(Etat: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Etat: ignore wl_surface::WlSurface);
delegate_noop!(Etat: ignore wl_buffer::WlBuffer);
delegate_noop!(Etat: ignore zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1);
delegate_noop!(Etat: ignore zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1);
delegate_noop!(Etat: ignore wp_linux_drm_syncobj_manager_v1::WpLinuxDrmSyncobjManagerV1);
delegate_noop!(Etat: ignore wp_linux_drm_syncobj_surface_v1::WpLinuxDrmSyncobjSurfaceV1);
delegate_noop!(Etat: ignore wp_linux_drm_syncobj_timeline_v1::WpLinuxDrmSyncobjTimelineV1);
