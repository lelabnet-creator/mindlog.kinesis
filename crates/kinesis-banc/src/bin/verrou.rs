//! A lock of a few seconds, for the tests: a plain color on every monitor,
//! no password. `verrou 10` holds ten seconds, then opens.
//!
//! It takes its duration on purpose: a lock that dies stays closed.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::time::Duration;

use anyhow::{Context, Result};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};

/// Green, blue, red, in that order of the monitors; then again.
const TEINTES: [[u8; 3]; 3] = [[0x20, 0xc0, 0x40], [0x20, 0x60, 0xe0], [0xe0, 0x50, 0x20]];

struct Etat {
    shm: wl_shm::WlShm,
}

/// The image of a monitor: its surface, and its color.
struct Image {
    surface: wl_surface::WlSurface,
    teinte: [u8; 3],
}

fn main() -> Result<()> {
    let duree = std::env::args().nth(1).context("verrou <secondes>")?;
    let duree = Duration::from_secs(duree.parse().context("verrou <secondes>")?);
    let connexion = Connection::connect_to_env()?;
    let (objets, mut file) = registry_queue_init::<Etat>(&connexion)?;
    let poignee = file.handle();
    let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ())?;
    let gerant: ext_session_lock_manager_v1::ExtSessionLockManagerV1 =
        objets.bind(&poignee, 1..=1, ())?;
    let mut etat = Etat {
        shm: objets.bind(&poignee, 1..=1, ())?,
    };
    let sorties: Vec<wl_output::WlOutput> = objets.contents().with_list(|liste| {
        let sorties = liste.iter().filter(|un| un.interface == "wl_output");
        sorties
            .map(|un| objets.registry().bind(un.name, 1, &poignee, ()))
            .collect()
    });
    let verrou = gerant.lock(&poignee, ());
    for (sortie, teinte) in sorties.iter().zip(TEINTES.into_iter().cycle()) {
        let surface = compositeur.create_surface(&poignee, ());
        let image = Image {
            surface: surface.clone(),
            teinte,
        };
        verrou.get_lock_surface(&surface, sortie, &poignee, image);
    }
    let fin = connexion.clone();
    std::thread::spawn(move || {
        std::thread::sleep(duree);
        verrou.unlock_and_destroy();
        let ouvert = fin.roundtrip();
        std::process::exit(i32::from(ouvert.is_err()));
    });
    loop {
        file.blocking_dispatch(&mut etat)?;
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, Image> for Etat {
    fn event(
        etat: &mut Self,
        tenue: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        evenement: ext_session_lock_surface_v1::Event,
        image: &Image,
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = evenement
        else {
            return;
        };
        tenue.ack_configure(serial);
        let [r, v, b] = image.teinte;
        let pixels = [b, v, r, 255].repeat((width * height) as usize);
        let Ok(fichier) = memory(&pixels) else {
            return;
        };
        let (l, h) = (width as i32, height as i32);
        let reserve = etat
            .shm
            .create_pool(fichier.as_fd(), pixels.len() as i32, poignee, ());
        let format = wl_shm::Format::Xrgb8888;
        let tampon = reserve.create_buffer(0, l, h, l * 4, format, poignee, ());
        image.surface.attach(Some(&tampon), 0, 0);
        image.surface.damage_buffer(0, 0, l, h);
        image.surface.commit();
    }
}

/// An anonymous file that holds these pixels.
fn memory(pixels: &[u8]) -> std::io::Result<File> {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let chemin = std::env::temp_dir().join(format!("verrou-{}-{rang}", std::process::id()));
    let mut fichier = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&chemin)?;
    std::fs::remove_file(&chemin)?;
    fichier.write_all(pixels)?;
    Ok(fichier)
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

delegate_noop!(Etat: wl_compositor::WlCompositor);
delegate_noop!(Etat: wl_shm_pool::WlShmPool);
delegate_noop!(Etat: ext_session_lock_manager_v1::ExtSessionLockManagerV1);
delegate_noop!(Etat: ignore ext_session_lock_v1::ExtSessionLockV1);
delegate_noop!(Etat: ignore wl_buffer::WlBuffer);
delegate_noop!(Etat: ignore wl_output::WlOutput);
delegate_noop!(Etat: ignore wl_shm::WlShm);
delegate_noop!(Etat: ignore wl_surface::WlSurface);
