//! What the real libinput makes of a mouse (QUO-5): a mouse of the kernel
//! (`uinput`) moves, and each move is written as libinput gives it, sped up
//! and raw. The essai plays the raw moves again in the curve of Kinesis.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};
use libloading::Library;

/// `LIBINPUT_EVENT_POINTER_MOTION`.
const MOUVEMENT: c_int = 400;
/// `LIBINPUT_ACCEL_TYPE_MOTION`.
const POUR_LE_POINTEUR: c_int = 1;

type Objet = *mut c_void;

#[repr(C)]
struct Interface {
    open: extern "C" fn(*const c_char, c_int, Objet) -> c_int,
    close: extern "C" fn(c_int, Objet),
}

extern "C" fn open(chemin: *const c_char, options: c_int, _: Objet) -> c_int {
    // SAFETY: libinput gives the path of the device, a C string.
    let chemin = unsafe { CStr::from_ptr(chemin) };
    let chemin = Path::new(std::ffi::OsStr::from_bytes(chemin.to_bytes()));
    let mut ouvrir = File::options();
    ouvrir.read(true).write(true).custom_flags(options);
    ouvrir
        .open(chemin)
        .map_or_else(|e| -e.raw_os_error().unwrap_or(5), IntoRawFd::into_raw_fd)
}

extern "C" fn close(fd: c_int, _: Objet) {
    // SAFETY: the descriptor `open` gave, that libinput gives back once.
    drop(unsafe { OwnedFd::from_raw_fd(fd) });
}

static INTERFACE: Interface = Interface { open, close };

/// Plays each case, `dpi:sensitivity:profile`, and writes what comes out.
pub fn play(sortie: &str, cas: impl Iterator<Item = String>) -> Result<()> {
    // SAFETY: the libinput of the machine, whose loading does nothing else.
    let lib = unsafe { Library::new("libinput.so.10") }?;
    let lib = Arc::new(lib);
    let mut texte = String::new();
    // All at once: a hand takes two seconds, and each has its own mouse.
    let joues: Vec<_> = cas
        .map(|un| {
            let lib = lib.clone();
            std::thread::spawn(move || one(&lib, &un).with_context(|| un.clone()))
        })
        .collect();
    for joue in joues {
        texte += &joue.join().expect("un cas a paniqué")?;
    }
    // Whole at once: the essai waits for the file.
    fs::write(format!("{sortie}.neuf"), texte)?;
    fs::rename(format!("{sortie}.neuf"), sortie)?;
    Ok(())
}

fn one(lib: &Library, cas: &str) -> Result<String> {
    let mut mots = cas.splitn(3, ':');
    let mut mot = || mots.next().context("dpi:sensibilité:profil attendu");
    let (dpi, sensibilite, profil) = (mot()?.parse()?, mot()?.parse()?, mot()?);
    let mut texte = format!("cas {cas}\n");
    listen(lib, dpi, sensibilite, profil, &mut texte)?;
    Ok(texte)
}

fn listen(lib: &Library, dpi: u32, vitesse: f64, profil: &str, texte: &mut String) -> Result<()> {
    let axes: AttributeSet<RelativeAxisCode> = [RelativeAxisCode::REL_X, RelativeAxisCode::REL_Y]
        .into_iter()
        .collect();
    let boutons: AttributeSet<KeyCode> = [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT]
        .into_iter()
        .collect();
    let mut souris = VirtualDevice::builder()?
        .name("Souris d'essai")
        .with_keys(&boutons)?
        .with_relative_axes(&axes)?
        .build()?;
    let noeud = souris.enumerate_dev_nodes_blocking()?.next();
    let noeud = noeud.context("la souris n'a pas de nœud")??;
    while !noeud.exists() {
        sleep(Duration::from_millis(5));
    }
    // Nobody runs udev here: what it would say of this mouse.
    let numero = fs::metadata(&noeud)?.rdev();
    let (a, b) = (rustix::fs::major(numero), rustix::fs::minor(numero));
    fs::create_dir_all("/run/udev/data")?;
    let dit = format!("I:1\nE:ID_INPUT=1\nE:ID_INPUT_MOUSE=1\nE:MOUSE_DPI={dpi}\n");
    fs::write(format!("/run/udev/data/c{a}:{b}"), dit)?;

    // The session finds the mouse too.
    sleep(Duration::from_millis(500));

    let chemin = CString::new(noeud.as_os_str().as_bytes())?;
    // SAFETY: the calls of libinput.h, with its own types; every object is
    // used between its making and its freeing.
    unsafe {
        let udev_nouveau = lib.get::<unsafe extern "C" fn(*const Interface, Objet) -> Objet>(
            b"libinput_path_create_context",
        )?;
        let contexte = udev_nouveau(&INTERFACE, null_mut());
        ensure!(!contexte.is_null(), "libinput ne s'ouvre pas");
        let ajoute = lib.get::<unsafe extern "C" fn(Objet, *const c_char) -> Objet>(
            b"libinput_path_add_device",
        )?;
        let appareil = ajoute(contexte, chemin.as_ptr());
        ensure!(!appareil.is_null(), "libinput refuse la souris");
        let mut mots = profil.split(' ');
        let statut = match mots.next() {
            Some("custom") => {
                let nombres: Vec<f64> = mots.map(str::parse).collect::<Result<_, _>>()?;
                let cree = lib
                    .get::<unsafe extern "C" fn(c_int) -> Objet>(b"libinput_config_accel_create")?;
                let pose = lib.get::<unsafe extern "C" fn(
                    Objet,
                    c_int,
                    c_double,
                    usize,
                    *const c_double,
                ) -> c_int>(b"libinput_config_accel_set_points")?;
                let applique = lib.get::<unsafe extern "C" fn(Objet, Objet) -> c_int>(
                    b"libinput_device_config_accel_apply",
                )?;
                let courbe = cree(4);
                let points = &nombres[1..];
                let statut = pose(
                    courbe,
                    POUR_LE_POINTEUR,
                    nombres[0],
                    points.len(),
                    points.as_ptr(),
                );
                ensure!(statut == 0, "points refusés");
                applique(appareil, courbe)
            }
            nom => {
                let profil = lib.get::<unsafe extern "C" fn(Objet, c_int) -> c_int>(
                    b"libinput_device_config_accel_set_profile",
                )?;
                profil(appareil, if nom == Some("flat") { 1 } else { 2 })
            }
        };
        ensure!(statut == 0, "profil refusé");
        let regle = lib.get::<unsafe extern "C" fn(Objet, c_double) -> c_int>(
            b"libinput_device_config_accel_set_speed",
        )?;
        ensure!(regle(appareil, vitesse) == 0, "vitesse refusée");

        let avance = lib.get::<unsafe extern "C" fn(Objet) -> c_int>(b"libinput_dispatch")?;
        let suivant = lib.get::<unsafe extern "C" fn(Objet) -> Objet>(b"libinput_get_event")?;
        let sorte = lib.get::<unsafe extern "C" fn(Objet) -> c_int>(b"libinput_event_get_type")?;
        let pointeur =
            lib.get::<unsafe extern "C" fn(Objet) -> Objet>(b"libinput_event_get_pointer_event")?;
        let instant =
            lib.get::<unsafe extern "C" fn(Objet) -> u64>(b"libinput_event_pointer_get_time_usec")?;
        let detruit = lib.get::<unsafe extern "C" fn(Objet)>(b"libinput_event_destroy")?;
        let nombre = |nom: &[u8]| lib.get::<unsafe extern "C" fn(Objet) -> c_double>(nom);
        let nombres = [
            nombre(b"libinput_event_pointer_get_dx")?,
            nombre(b"libinput_event_pointer_get_dy")?,
            nombre(b"libinput_event_pointer_get_dx_unaccelerated")?,
            nombre(b"libinput_event_pointer_get_dy_unaccelerated")?,
        ];
        for (dx, dy, attente) in moves() {
            sleep(Duration::from_millis(attente));
            souris.emit(&[
                InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx),
                InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy),
            ])?;
            avance(contexte);
            loop {
                let evenement = suivant(contexte);
                if evenement.is_null() {
                    break;
                }
                if sorte(evenement) == MOUVEMENT {
                    let evenement = pointeur(evenement);
                    write!(texte, "{}", instant(evenement))?;
                    for nombre in &nombres {
                        write!(texte, " {}", nombre(evenement))?;
                    }
                    writeln!(texte)?;
                }
                detruit(evenement);
            }
        }
        let ferme = lib.get::<unsafe extern "C" fn(Objet) -> Objet>(b"libinput_unref")?;
        ferme(contexte);
    }
    Ok(())
}

/// A hand: it creeps, launches, turns back, stops, starts again.
fn moves() -> Vec<(i32, i32, u64)> {
    let mut gestes = Vec::new();
    gestes.extend([(1, 0, 40), (0, 1, 40), (1, 1, 25)].repeat(3));
    gestes.extend((1..=20).map(|pas| (pas, pas / 3, 8)));
    gestes.extend((1..=10).map(|pas| (-6 * pas, 2 * pas, 4)));
    gestes.push((3, -2, 1100));
    gestes.extend([(40, -30, 2), (2, 0, 8), (-1, 0, 16), (90, 5, 1)].repeat(3));
    gestes
}
