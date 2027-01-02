//! The keyboards, the mice and the touchpads, read straight from the kernel
//! (evdev).

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsStr};
use std::fs;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Context, Result};
use evdev::{
    AbsoluteAxisCode, Device, EventSummary, InputEvent, KeyCode, PropType, RelativeAxisCode,
};
use kinesis_core::acceleration::{self, Acceleration, Profil};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use smithay::utils::{Logical, Point, Size};
use tracing::{info, warn};

use crate::entrees::Pousse;
use crate::etat::Kinesis;
use crate::gestes::{Main, Voie};
use crate::hl::RegleAppareil;
use crate::reglages::{Clavier, Reglages};
use crate::session::Acces;
use crate::tactile::Dalle;

/// A wheel notch, in high-definition kernel units, and in pixels.
const CRAN: f64 = 120.0;
const PIXELS_PAR_CRAN: f64 = 15.0;

/// A contact shorter than this, and this still, is a tap.
const TAP_DUREE: Duration = Duration::from_millis(250);
/// A tap travels less than this share of the pad.
const TAP_COURSE: f64 = 0.06;
/// A contact starting this soon after a tap holds the button: a drag.
const TRAINE: Duration = Duration::from_millis(350);

use crate::entrees::{BOUTON_GAUCHE, BOUTON_MILIEU};

/// The evdev code of the right button.
pub(crate) const BOUTON_DROIT: u32 = 0x111;

/// What kind of device it is, for the settings that apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Espece {
    Clavier,
    Souris,
    Pave,
    Tactile,
}

/// The settings a device reads with: the global ones, and what its rule of
/// `hl.device` says over them.
#[derive(Debug, Clone, PartialEq)]
pub struct ReglagesLus {
    /// The keymap a keyboard switches the seat to; none for the others.
    pub clavier: Option<Clavier>,
    /// The wheel and the fingers follow the content.
    pub molette_naturelle: bool,
    pub facteur_molette: f64,
    /// The speed of the pointer: -1 slow, 1 fast.
    pub sensibilite: f64,
    /// The curve of a mouse; none, its raw moves.
    pub acceleration: Option<Profil>,
    /// The two main buttons of the mouse are swapped.
    pub main_gauche: bool,
    /// The relative axes speak the other way.
    pub axes_inverses: [bool; 2],
    /// A brief contact of one to three fingers clicks.
    pub tap: bool,
    /// The keys of this device play the shortcuts of Kinesis.
    pub raccourcis: bool,
}

impl ReglagesLus {
    /// The defaults of the settings, and what the rule of this device says
    /// over them. A touchpad reads the `touchpad` group, a mouse the `mouse`
    /// one; a keyboard carries its keymap complete, for the seat to follow
    /// it.
    pub fn new(reglages: &Reglages, regle: Option<&RegleAppareil>, espece: Espece) -> ReglagesLus {
        let clavier = espece == Espece::Clavier;
        let pave = espece == Espece::Pave;
        // The defaults come from the group of its kind, the rule holds over
        // them.
        let (naturelle, facteur, tap, axes) = match pave {
            true => (
                reglages.pave.molette_naturelle,
                reglages.pave.facteur_molette,
                reglages.pave.tap,
                [reglages.pave.axe_x_inverse, reglages.pave.axe_y_inverse],
            ),
            false => (
                reglages.souris.molette_naturelle,
                reglages.souris.facteur_molette,
                false,
                [false, false],
            ),
        };
        // The keymap of a rule holds only what it names: the rest stays
        // global.
        let clavier = clavier.then(|| {
            let global = &reglages.clavier;
            regle.map_or_else(
                || global.clone(),
                |regle| Clavier {
                    disposition: regle
                        .disposition
                        .clone()
                        .unwrap_or_else(|| global.disposition.clone()),
                    variante: regle
                        .variante
                        .clone()
                        .unwrap_or_else(|| global.variante.clone()),
                    modele: regle
                        .modele
                        .clone()
                        .unwrap_or_else(|| global.modele.clone()),
                    options: regle
                        .options
                        .clone()
                        .unwrap_or_else(|| global.options.clone()),
                    regles: regle
                        .regles
                        .clone()
                        .unwrap_or_else(|| global.regles.clone()),
                    cadence: regle.cadence.unwrap_or(global.cadence),
                    delai: regle.delai.unwrap_or(global.delai),
                    verr_num: regle.verr_num.unwrap_or(global.verr_num),
                },
            )
        });
        ReglagesLus {
            clavier,
            molette_naturelle: regle
                .and_then(|regle| regle.molette_naturelle)
                .unwrap_or(naturelle),
            facteur_molette: regle
                .and_then(|regle| regle.facteur_molette)
                .unwrap_or(facteur),
            sensibilite: regle
                .and_then(|regle| regle.sensibilite)
                .unwrap_or(reglages.souris.sensibilite),
            acceleration: (!reglages.souris.sans_acceleration).then(|| {
                let profil = regle.and_then(|regle| regle.acceleration.as_deref());
                let profil = profil.unwrap_or(&reglages.souris.acceleration);
                Profil::read(profil).unwrap_or_else(|| {
                    warn!("profil d'accélération refusé : {profil}");
                    Profil::default()
                })
            }),
            main_gauche: regle
                .and_then(|regle| regle.main_gauche)
                .unwrap_or(reglages.souris.main_gauche),
            axes_inverses: [
                regle
                    .and_then(|regle| regle.axe_x_inverse)
                    .unwrap_or(axes[0]),
                regle
                    .and_then(|regle| regle.axe_y_inverse)
                    .unwrap_or(axes[1]),
            ],
            tap: regle.and_then(|regle| regle.tap).unwrap_or(tap),
            raccourcis: regle.and_then(|regle| regle.raccourcis).unwrap_or(true),
        }
    }

    /// What a move of the fingers becomes, with the speed of its settings.
    fn pointeur(&self, valeur: f64) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let facteur = (1.0 + self.sensibilite).max(0.0);
        valeur * facteur
    }
}

/// The settings shared between the branch the compositor knows and the
/// reading loop of the device.
pub type Partage = Arc<Mutex<ReglagesLus>>;

/// What we know of a plugged keyboard, mouse or touchpad.
pub struct Branche {
    pub numero: u64,
    /// Without capital nor space, the way Hyprland writes it.
    pub nom: String,
    pub espece: Espece,
    /// The evdev node, to recognize the device again when it comes back.
    pub chemin: PathBuf,
    /// The settings it reads with, shared with its reading loop.
    pub reglages: Partage,
    /// To be cut when its rule turns it off.
    pub jeton: RegistrationToken,
}

/// Listens to every plugged keyboard, mouse and touchpad.
pub fn listen_devices(
    boucle: &LoopHandle<'static, Kinesis>,
    session: &mut Acces,
    reglages: &Reglages,
) -> Result<Vec<Branche>> {
    let mut chemins: Vec<_> = fs::read_dir("/dev/input")
        .context("aucun périphérique d'entrée")?
        .filter_map(Result::ok)
        .map(|entree| entree.path())
        .filter(|chemin| {
            let nom = chemin.file_name().unwrap_or_default();
            nom.as_encoded_bytes().starts_with(b"event")
        })
        .collect();
    chemins.sort();
    let mut branches: Vec<Branche> = Vec::new();
    for chemin in chemins {
        let resultat = session
            .open(&chemin)
            .and_then(|acces| attach_device(boucle, acces, &chemin, reglages));
        match resultat {
            Ok(None) => {}
            Ok(Some(branche)) => add_device(&mut branches, branche),
            Err(erreur) => warn!("{} : {erreur:#}", chemin.display()),
        }
    }
    Ok(branches)
}

/// Watches `/dev/input`: a device that appears is read at once, with its
/// settings, without anything to relaunch. The removal needs nothing: the
/// device tells by dying.
pub fn watch_inputs(boucle: &LoopHandle<'static, Kinesis>) -> Result<()> {
    let drapeaux = CreateFlags::NONBLOCK | CreateFlags::CLOEXEC;
    let inotify = inotify::init(drapeaux).context("surveillance de /dev/input")?;
    inotify::add_watch(
        &inotify,
        "/dev/input",
        WatchFlags::CREATE | WatchFlags::MOVED_TO,
    )?;
    let source = Generic::new(inotify, Interest::READ, Mode::Level);
    boucle
        .insert_source(source, |_, inotify, kinesis| {
            // SAFETY: the descriptor belongs to the watch, which is neither
            // replaced nor closed as long as the source exists.
            #[allow(unsafe_code)]
            let inotify = unsafe { inotify.get_mut() };
            let mut tampon = [MaybeUninit::uninit(); 2048];
            let mut evenements = inotify::Reader::new(inotify, &mut tampon);
            while let Ok(evenement) = evenements.next() {
                if evenement
                    .events()
                    .intersects(ReadFlags::CREATE | ReadFlags::MOVED_TO)
                    && let Some(nom) = evenement.file_name()
                {
                    kinesis.lire_appareil(nom, 0);
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// Two alike devices do not have the same name.
pub fn add_device(branches: &mut Vec<Branche>, mut branche: Branche) {
    let porte = |nom: &str| branches.iter().any(|b| b.nom == nom);
    if porte(&branche.nom) {
        let numerotes = (1..).map(|rang| format!("{}-{rang}", branche.nom));
        branche.nom = { numerotes }.find(|nom| !porte(nom)).unwrap_or_default();
    }
    branches.push(branche);
}

/// Listens to a device, if it is one of those we understand. It reads with
/// the defaults: its rule lands once its final name is known, when the
/// caller runs [`Kinesis::apply_device_settings`] — two alike devices are
/// renamed, and the rules match the final names.
pub fn attach_device(
    boucle: &LoopHandle<'static, Kinesis>,
    acces: OwnedFd,
    chemin: &Path,
    reglages: &Reglages,
) -> Result<Option<Branche>> {
    let appareil = Device::from_fd(acces)?;
    let touches = appareil.supported_keys();
    let a = |touche| touches.is_some_and(|touches| touches.contains(touche));
    // The fingers on the screen itself. A drawing tablet that shows its
    // image is direct too, and speaks through a pen: not read yet.
    let proprietes = appareil.properties();
    let direct = proprietes.contains(PropType::DIRECT);
    let tactile = direct && a(KeyCode::BTN_TOUCH) && !a(KeyCode::BTN_TOOL_PEN);
    if direct && !tactile {
        return Ok(None);
    }
    let boutons = a(KeyCode::BTN_LEFT);
    let clavier = a(KeyCode::KEY_A) || a(KeyCode::KEY_POWER);
    if !boutons && !clavier && !tactile {
        return Ok(None);
    }
    // A finger on a pointing device: a touchpad, read like one. Its abs
    // axes say where the fingers are, not where the cursor goes.
    let pave = proprietes.contains(PropType::POINTER) && a(KeyCode::BTN_TOOL_FINGER);
    let espece = if tactile {
        Espece::Tactile
    } else if pave {
        Espece::Pave
    } else if boutons {
        Espece::Souris
    } else {
        Espece::Clavier
    };
    static NUMERO: AtomicU64 = AtomicU64::new(1);
    let numero = NUMERO.fetch_add(1, Ordering::Relaxed);
    let nom_brut = appareil.name().unwrap_or("?").to_owned();
    let nom = nom_brut.to_lowercase().replace(' ', "-");
    let partages: Partage = Arc::new(Mutex::new(ReglagesLus::new(reglages, None, espece)));
    appareil.set_nonblocking(true)?;
    let mut bornes = [None; 2];
    for (axe, information) in appareil.get_absinfo()? {
        match axe {
            AbsoluteAxisCode::ABS_X => {
                bornes[0] = Some((information.minimum(), information.maximum()))
            }
            AbsoluteAxisCode::ABS_Y => {
                bornes[1] = Some((information.minimum(), information.maximum()))
            }
            _ => {}
        }
    }
    let molette_fine = appareil
        .supported_relative_axes()
        .is_some_and(|axes| axes.contains(RelativeAxisCode::REL_WHEEL_HI_RES));
    let a_slots = appareil
        .supported_absolute_axes()
        .is_some_and(|axes| axes.contains(AbsoluteAxisCode::ABS_MT_SLOT));
    let lecture = if tactile {
        Lecture::Dalle(Dalle::new(&appareil)?)
    } else if pave {
        Lecture::Doigts(Doigts::new(&bornes, a_slots))
    } else if bornes[0].is_some() || bornes[1].is_some() {
        Lecture::Absolu([None; 2])
    } else {
        Lecture::Relative(None)
    };
    info!(nom = nom_brut, "périphérique");
    let peripherique = Peripherique {
        appareil,
        reglages: Arc::clone(&partages),
        lecture,
        bornes,
        molette_fine,
        deplacement: (0.0, 0.0),
        defilement: (0.0, 0.0),
        instant: 0,
    };
    let source = Generic::new(peripherique, Interest::READ, Mode::Level);
    let jeton = boucle
        .insert_source(source, move |_, peripherique, kinesis| {
            // SAFETY: the descriptor belongs to the device, which is neither
            // replaced nor closed as long as the source exists.
            #[allow(unsafe_code)]
            let peripherique = unsafe { peripherique.get_mut() };
            let sorti = peripherique
                .appareil
                .fetch_events()
                .map(|evenements| evenements.collect::<Vec<_>>());
            let evenements = match sorti {
                Ok(evenements) => evenements,
                Err(erreur) if erreur.kind() == io::ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(erreur) => {
                    info!("périphérique débranché : {erreur}");
                    let pave = peripherique.est_pave();
                    kinesis.peripheriques.retain(|b| b.numero != numero);
                    // Held keys will not tell us they are released, and a
                    // touchpad holds its drag button the same way.
                    kinesis.release_all();
                    if matches!(peripherique.lecture, Lecture::Dalle(_)) {
                        kinesis.cancel_touch();
                        kinesis.serve_touch();
                    }
                    if pave {
                        kinesis.button(BOUTON_GAUCHE, ButtonState::Released, InputTime::now());
                    }
                    return Ok(PostAction::Remove);
                }
            };
            // The settings in force for this batch: a change of rule lands
            // between two batches, never in the middle of one.
            let reglages = peripherique.reglages.lock().expect("verrouillé").clone();
            for evenement in evenements {
                peripherique.handle_event(evenement, kinesis, &reglages);
            }
            Ok(PostAction::Continue)
        })
        .map_err(|erreur| erreur.error)?;
    Ok(Some(Branche {
        numero,
        nom,
        espece,
        chemin: chemin.to_owned(),
        reglages: partages,
        jeton,
    }))
}

/// The resolution of a mouse, as udev knows it: the marked one, or the last.
fn resolution(souris: &Device) -> u32 {
    let lue = || {
        let numero = rustix::fs::fstat(souris).ok()?.st_rdev;
        let (a, b) = (rustix::fs::major(numero), rustix::fs::minor(numero));
        let dit = fs::read_to_string(format!("/run/udev/data/c{a}:{b}")).ok()?;
        let dites = dit.lines().find_map(|l| l.strip_prefix("E:MOUSE_DPI="))?;
        let mots = || dites.split_whitespace();
        let mot = mots().find(|mot| mot.starts_with('*')).or(mots().last())?;
        let nombre = mot.trim_start_matches('*').split('@').next()?;
        nombre.parse().ok().filter(|dpi| *dpi > 0)
    };
    lue().unwrap_or(acceleration::DPI)
}

/// How the axes of a pointer are read.
enum Lecture {
    /// The deltas of the axes, as a mouse speaks. Its curve comes with its
    /// first move: just plugged, udev has not said its resolution yet.
    Relative(Option<Acceleration>),
    /// The place on the view, the way a tablet speaks.
    Absolu([Option<f64>; 2]),
    /// The fingers of a touchpad.
    Doigts(Doigts),
    /// The fingers on the screen itself.
    Dalle(Dalle),
}

/// A keyboard or a pointing device.
struct Peripherique {
    appareil: Device,
    /// The settings in force, shared with its branch.
    reglages: Partage,
    lecture: Lecture,
    /// The bounds of the absolute axes, for a tablet or a virtual machine.
    bornes: [Option<(i32, i32)>; 2],
    /// The wheel of the kernel speaks twice: we only listen to the finer one.
    molette_fine: bool,
    /// What the current batch has accumulated.
    deplacement: (f64, f64),
    defilement: (f64, f64),
    /// When the kernel read the last event, in microseconds.
    instant: u64,
}

impl AsFd for Peripherique {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.appareil.as_fd()
    }
}

impl Peripherique {
    fn est_pave(&self) -> bool {
        matches!(self.lecture, Lecture::Doigts(_))
    }

    fn handle_event(
        &mut self,
        evenement: InputEvent,
        kinesis: &mut Kinesis,
        reglages: &ReglagesLus,
    ) {
        let temps = InputTime::now();
        self.instant = evenement
            .timestamp()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |depuis| depuis.as_micros() as u64);
        match evenement.destructure() {
            // 2 is a repetition: the clients and XKB take care of it.
            EventSummary::Key(_, _, 2) => {}
            EventSummary::Key(_, touche, valeur) => {
                self.flush(kinesis, reglages);
                let code = u32::from(touche.code());
                // From BTN_LEFT to BTN_TASK: the buttons of a mouse.
                if (0x110..0x118).contains(&code) {
                    // A left-handed mouse holds its buttons the other way.
                    let code = match reglages.main_gauche {
                        true if code == BOUTON_GAUCHE => BOUTON_DROIT,
                        true if code == BOUTON_DROIT => BOUTON_GAUCHE,
                        _ => code,
                    };
                    let etat = [ButtonState::Released, ButtonState::Pressed];
                    kinesis.button(code, etat[usize::from(valeur != 0)], temps);
                } else if code == u32::from(KeyCode::BTN_TOUCH.code())
                    && let Lecture::Doigts(doigts) = &mut self.lecture
                {
                    doigts.toucher(valeur != 0, kinesis, reglages, temps);
                } else if code == u32::from(KeyCode::BTN_TOUCH.code())
                    && let Lecture::Dalle(dalle) = &mut self.lecture
                {
                    dalle.touched(valeur != 0);
                } else if !(0x100..0x160).contains(&code) {
                    // The keys of this device may play no shortcut at all.
                    kinesis.use_keyboard(&reglages.clavier);
                    let etat = [KeyState::Released, KeyState::Pressed];
                    // XKB numbers keys from 8 up.
                    kinesis.press_key(
                        Keycode::new(code + 8),
                        etat[usize::from(valeur != 0)],
                        temps,
                        reglages.raccourcis,
                    );
                }
            }
            EventSummary::RelativeAxis(_, axe, valeur) => {
                let valeur = f64::from(valeur);
                // The wheel follows the content when it is natural: the
                // kernel says a notch up with a positive step, the content
                // goes down. The settings make it heavier or lighter.
                let signe = if reglages.molette_naturelle {
                    1.0
                } else {
                    -1.0
                };
                let facteur = reglages.facteur_molette;
                match axe {
                    RelativeAxisCode::REL_X => {
                        let valeur = if reglages.axes_inverses[0] {
                            -valeur
                        } else {
                            valeur
                        };
                        self.deplacement.0 += valeur;
                    }
                    RelativeAxisCode::REL_Y => {
                        let valeur = if reglages.axes_inverses[1] {
                            -valeur
                        } else {
                            valeur
                        };
                        self.deplacement.1 += valeur;
                    }
                    RelativeAxisCode::REL_WHEEL_HI_RES => {
                        self.defilement.1 += signe * valeur * facteur
                    }
                    RelativeAxisCode::REL_HWHEEL_HI_RES => {
                        self.defilement.0 += signe * valeur * facteur
                    }
                    RelativeAxisCode::REL_WHEEL if !self.molette_fine => {
                        self.defilement.1 += signe * valeur * CRAN * facteur
                    }
                    RelativeAxisCode::REL_HWHEEL if !self.molette_fine => {
                        self.defilement.0 += signe * valeur * CRAN * facteur
                    }
                    _ => {}
                }
            }
            EventSummary::AbsoluteAxis(_, axe, valeur) => match (&mut self.lecture, axe) {
                (
                    Lecture::Absolu(absolu),
                    axe @ (AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_Y),
                ) => {
                    let rang = usize::from(axe == AbsoluteAxisCode::ABS_Y);
                    if let Some((debut, fin)) = self.bornes[rang] {
                        let etendue = f64::from(fin.saturating_sub(debut).max(1));
                        absolu[rang] = Some(f64::from(valeur.saturating_sub(debut)) / etendue);
                    }
                }
                (Lecture::Doigts(doigts), _) => doigts.absolu(axe, valeur),
                (Lecture::Dalle(dalle), _) => dalle.absolute(axe, valeur),
                _ => {}
            },
            EventSummary::Synchronization(..) => {
                self.flush(kinesis, reglages);
                if let Lecture::Doigts(doigts) = &mut self.lecture {
                    doigts.neufs.clear();
                }
                if let Lecture::Dalle(dalle) = &mut self.lecture {
                    kinesis.fingers(dalle.frame());
                }
            }
            _ => {}
        }
    }

    /// Forwards what the batch has accumulated.
    fn flush(&mut self, kinesis: &mut Kinesis, reglages: &ReglagesLus) {
        let temps = InputTime::now();
        let Some(depart) = kinesis.curseur.as_ref().map(|curseur| curseur.position) else {
            return;
        };
        if let Lecture::Doigts(doigts) = &mut self.lecture {
            doigts.flush(
                kinesis,
                reglages,
                &mut self.deplacement,
                &mut self.defilement,
            );
        }
        let (dx, dy) = std::mem::take(&mut self.deplacement);
        let [x, y] = match &mut self.lecture {
            Lecture::Absolu(absolu) => std::mem::take(absolu),
            _ => [None; 2],
        };
        if (dx, dy) != (0.0, 0.0) {
            let ecart = match (&mut self.lecture, &reglages.acceleration) {
                (Lecture::Relative(souris), Some(profil)) => {
                    let souris =
                        souris.get_or_insert_with(|| Acceleration::new(resolution(&self.appareil)));
                    souris.filter(profil, reglages.sensibilite, (dx, dy), self.instant)
                }
                _ => (dx, dy),
            };
            let pousse = Pousse {
                ecart: ecart.into(),
                brut: (dx, dy).into(),
            };
            kinesis.push_pointer(pousse, temps);
        }
        // An absolute device covers all the monitors.
        let cadre = kinesis.layout().to_f64();
        let bout = cadre.loc + cadre.size.to_point();
        let ici = depart + kinesis.sorties[kinesis.mouse_output()].place().to_f64();
        let but: Point<f64, Logical> = (
            x.map_or(ici.x, |x| cadre.loc.x + x * cadre.size.w)
                .clamp(cadre.loc.x, bout.x - 1.0),
            y.map_or(ici.y, |y| cadre.loc.y + y * cadre.size.h)
                .clamp(cadre.loc.y, bout.y - 1.0),
        )
            .into();
        if (x.is_some() || y.is_some()) && but != ici {
            kinesis.send_pointer(but, temps);
        }
        let (horizontal, vertical) = std::mem::take(&mut self.defilement);
        if (horizontal, vertical) != (0.0, 0.0) {
            // The fingers and the wheel do not speak the same gesture.
            let source = match self.est_pave() {
                true => AxisSource::Finger,
                false => AxisSource::Wheel,
            };
            let mut trame = AxisFrame::new(temps).source(source);
            for (axe, valeur) in [(Axis::Horizontal, horizontal), (Axis::Vertical, vertical)] {
                if valeur != 0.0 {
                    trame = trame
                        .value(axe, valeur / CRAN * PIXELS_PAR_CRAN)
                        .v120(axe, valeur as i32);
                }
            }
            kinesis.wheel(trame);
        }
    }
}

/// One slot of the multitouch protocol: where its finger is.
#[derive(Default, Clone, Copy)]
struct Slot {
    place: [Option<i32>; 2],
}

/// A tap going on: when the first finger landed, how many came, and how far
/// the contact travelled.
#[derive(Debug, Clone, Copy)]
struct Tap {
    instant: Instant,
    doigts: usize,
    course: (f64, f64),
}

/// The fingers of a touchpad: the cursor with one, the view with two, a
/// click with a brief contact.
struct Doigts {
    /// The last place of each slot, in kernel units.
    places: Vec<Slot>,
    /// The slot the events of the batch speak of.
    slot: usize,
    /// The slots whose finger touches the pad.
    poses: std::collections::BTreeSet<usize>,
    /// The slots whose finger landed in the current batch.
    neufs: std::collections::BTreeSet<usize>,
    /// What the fingers moved since the last batch, in kernel units.
    course: (f64, f64),
    /// The tap that is going on, if the contact is still a candidate.
    tap: Option<Tap>,
    /// A tap that just ended: a contact now holds the button, and drags.
    traine: Option<Instant>,
    /// The button the drag holds.
    tenu: Option<u32>,
    /// The bounds of the axes, to tell a share of the pad.
    etendues: [Option<(i32, i32)>; 2],
    /// What the fingers play together: a scroll, a swipe, a pinch.
    main: Main,
    /// The pad has slots at all: without them, one finger speaks through
    /// the plain axes.
    a_slots: bool,
}

impl Doigts {
    fn new(bornes: &[Option<(i32, i32)>; 2], a_slots: bool) -> Doigts {
        Doigts {
            places: Vec::new(),
            slot: 0,
            poses: std::collections::BTreeSet::new(),
            neufs: std::collections::BTreeSet::new(),
            course: (0.0, 0.0),
            tap: None,
            traine: None,
            tenu: None,
            etendues: *bornes,
            main: Main::default(),
            a_slots,
        }
    }

    /// An absolute event of the pad: where a finger is, and which one.
    fn absolu(&mut self, axe: AbsoluteAxisCode, valeur: i32) {
        match axe {
            AbsoluteAxisCode::ABS_MT_SLOT => {
                self.slot = usize::try_from(valeur.max(0)).unwrap_or(0)
            }
            AbsoluteAxisCode::ABS_MT_TRACKING_ID => {
                let en_vie = valeur >= 0;
                if en_vie {
                    if self.places.len() <= self.slot {
                        self.places.resize(self.slot + 1, Slot::default());
                    }
                    // The kernel keeps silent on what does not change: a
                    // finger that lands as high as the one before it only
                    // says its other axis. The old place stays, but what
                    // leads from it to the new one is no move.
                    self.neufs.insert(self.slot);
                    if self.poses.insert(self.slot)
                        && let Some(tap) = &mut self.tap
                    {
                        tap.doigts = tap.doigts.max(self.poses.len());
                    }
                } else {
                    self.poses.remove(&self.slot);
                }
            }
            AbsoluteAxisCode::ABS_MT_POSITION_X => self.poser(self.slot, 0, valeur),
            AbsoluteAxisCode::ABS_MT_POSITION_Y => self.poser(self.slot, 1, valeur),
            // An old pad without slots: one finger, spoken of by the plain
            // axes.
            AbsoluteAxisCode::ABS_X if !self.a_slots => self.poser(0, 0, valeur),
            AbsoluteAxisCode::ABS_Y if !self.a_slots => self.poser(0, 1, valeur),
            _ => {}
        }
    }

    /// A finger moved: what it adds to the course of the batch, and to the
    /// tap that may be going on.
    fn poser(&mut self, slot: usize, rang: usize, valeur: i32) {
        if self.places.len() <= slot {
            self.places.resize(slot + 1, Slot::default());
        }
        let place = &mut self.places[slot];
        if let Some(ancienne) = place.place[rang]
            && self.poses.contains(&slot)
            && !self.neufs.contains(&slot)
        {
            let delta = f64::from(valeur - ancienne);
            if rang == 0 {
                self.course.0 += delta;
            } else {
                self.course.1 += delta;
            }
            if let Some(tap) = &mut self.tap {
                if rang == 0 {
                    tap.course.0 += delta;
                } else {
                    tap.course.1 += delta;
                }
            }
        }
        place.place[rang] = Some(valeur);
    }

    /// A finger lands on the pad, or the last one leaves it: a tap may be
    /// born, or say itself.
    fn toucher(
        &mut self,
        enfoncee: bool,
        kinesis: &mut Kinesis,
        reglages: &ReglagesLus,
        temps: InputTime,
    ) {
        if enfoncee {
            let dans_la_traine = self
                .traine
                .is_some_and(|instant| instant.elapsed() <= TRAINE);
            if !dans_la_traine {
                self.traine = None;
            }
            // An old pad without slots: its one finger is posed as long as
            // the contact is.
            if !self.a_slots {
                self.poses.insert(0);
                self.neufs.insert(0);
            }
            // A contact right after a tap is a drag: the button stays held.
            if dans_la_traine && reglages.tap && self.tenu.is_none() {
                kinesis.button(BOUTON_GAUCHE, ButtonState::Pressed, temps);
                self.tenu = Some(BOUTON_GAUCHE);
                self.traine = None;
                self.tap = None;
            } else if self.tap.is_none() && self.tenu.is_none() {
                self.tap = Some(Tap {
                    instant: Instant::now(),
                    doigts: self.poses.len().max(1),
                    course: (0.0, 0.0),
                });
            }
            return;
        }
        // The pad is free: the drag dies, and the tap says itself.
        if let Some(bouton) = self.tenu.take() {
            kinesis.button(bouton, ButtonState::Released, temps);
            self.traine = None;
            self.tap = None;
            self.course = (0.0, 0.0);
            return;
        }
        if let Some(tap) = self.tap.take() {
            self.course = (0.0, 0.0);
            let court = tap.instant.elapsed() <= TAP_DUREE;
            if reglages.tap && court && self.sur_place(&tap) {
                // One finger clicks, two order the menu, three paste the
                // middle button.
                let boutons = [BOUTON_GAUCHE, BOUTON_DROIT, BOUTON_MILIEU];
                let bouton = boutons[(tap.doigts - 1).min(2)];
                kinesis.button(bouton, ButtonState::Pressed, temps);
                kinesis.button(bouton, ButtonState::Released, temps);
                self.traine = Some(Instant::now());
            }
        }
    }

    /// True when a tap moved less than a tap should: a share of the pad.
    fn sur_place(&self, tap: &Tap) -> bool {
        let part = |delta: f64, rang: usize| match self.etendues[rang] {
            Some((debut, fin)) => delta.abs() / f64::from(fin.saturating_sub(debut).max(1)),
            None => delta.abs() / 2000.0,
        };
        part(tap.course.0, 0).hypot(part(tap.course.1, 1)) < TAP_COURSE
    }

    /// Where the fingers are, the pad stretched to the view.
    fn points(&self, taille: Size<f64, Logical>) -> BTreeMap<usize, (f64, f64)> {
        let place = |rang: usize, valeur: i32| {
            let vue = if rang == 0 { taille.w } else { taille.h };
            match self.etendues[rang] {
                Some((debut, fin)) => {
                    let etendue = f64::from(fin.saturating_sub(debut).max(1));
                    f64::from(valeur.saturating_sub(debut)) / etendue * vue
                }
                None => f64::from(valeur),
            }
        };
        let poses = self.poses.iter().filter_map(|slot| {
            let [x, y] = self.places.get(*slot)?.place;
            Some((*slot, (place(0, x?), place(1, y?))))
        });
        poses.collect()
    }

    /// What the fingers moved since the last batch: the cursor with one,
    /// the view with two.
    fn flush(
        &mut self,
        kinesis: &mut Kinesis,
        reglages: &ReglagesLus,
        deplacement: &mut (f64, f64),
        defilement: &mut (f64, f64),
    ) {
        let taille = kinesis.mouse_view_size().to_f64();
        if self.tenu.is_none() {
            let (gestes, voie) = self.main.follow(&self.points(taille), taille.w);
            if self.main.is_playing() {
                // Fingers that play together do not click.
                self.tap = None;
            }
            for geste in gestes {
                kinesis.finger_gesture(geste);
            }
            match voie {
                Voie::Libre => {}
                Voie::Retenue => return,
                Voie::Prise => {
                    self.course = (0.0, 0.0);
                    return;
                }
            }
        }
        let (dx, dy) = std::mem::take(&mut self.course);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        // A swipe across the pad crosses the view: kernel units go to
        // logical pixels by the bounds of the axes.
        let pixels = |delta: f64, rang: usize| {
            let vue = if rang == 0 { taille.w } else { taille.h };
            match self.etendues[rang] {
                Some((debut, fin)) => delta / f64::from(fin.saturating_sub(debut).max(1)) * vue,
                None => delta,
            }
        };
        if self.poses.len() >= 2 {
            // Two fingers at least: the view, the way a wheel notch does.
            let signe = if reglages.molette_naturelle {
                -1.0
            } else {
                1.0
            };
            defilement.0 +=
                signe * pixels(dx, 0) * reglages.facteur_molette / PIXELS_PAR_CRAN * CRAN;
            defilement.1 +=
                signe * pixels(dy, 1) * reglages.facteur_molette / PIXELS_PAR_CRAN * CRAN;
        } else {
            deplacement.0 += reglages.pointeur(pixels(dx, 0));
            deplacement.1 += reglages.pointeur(pixels(dy, 1));
        }
    }
}

impl Kinesis {
    /// A device node appeared in `/dev/input`: it is read at once, with its
    /// settings. While the node resists, it is asked again shortly: a node
    /// sometimes exists before its device does. Nothing to relaunch; a
    /// device that goes tells by dying.
    pub fn lire_appareil(&mut self, nom: &CStr, essais: u32) {
        if self.branch_appareil(nom) || essais >= 10 {
            return;
        }
        let nom = match CString::new(nom.to_bytes()) {
            Ok(nom) => nom,
            Err(_) => return,
        };
        let source = Timer::from_duration(Duration::from_millis(100));
        let _ = self.boucle.insert_source(source, move |_, (), kinesis| {
            kinesis.lire_appareil(nom.as_c_str(), essais + 1);
            TimeoutAction::Drop
        });
    }

    /// Reads the device node `nom` of `/dev/input`, if it is one of ours.
    /// False when the node resists and another attempt may serve. Nothing
    /// to relaunch; a device that goes tells by dying.
    fn branch_appareil(&mut self, nom: &CStr) -> bool {
        let nom = nom.to_bytes();
        if !nom.starts_with(b"event") {
            return true;
        }
        let chemin = PathBuf::from("/dev/input").join(OsStr::from_bytes(nom));
        if self
            .peripheriques
            .iter()
            .any(|branche| branche.chemin == chemin)
        {
            return true;
        }
        let ouvert = match self.acces.as_mut() {
            Some(acces) => acces.open(&chemin),
            None => return true,
        };
        let resultat = ouvert.and_then(|acces| {
            attach_device(&self.boucle, acces, &chemin, &self.configuration.reglages)
        });
        match resultat {
            Ok(None) => true,
            Ok(Some(branche)) => {
                info!(nom = branche.nom, "appareil branché à chaud");
                add_device(&mut self.peripheriques, branche);
                // Its final name is known now: its rule applies, or cuts it.
                self.apply_device_settings();
                true
            }
            Err(erreur) => {
                warn!("{} : {erreur:#}", chemin.display());
                false
            }
        }
    }

    /// Puts each device back in accord with its rule, after a change of the
    /// configuration. A rule may cut a device, or wake it: the settings of
    /// the others are replaced in place.
    pub fn apply_device_settings(&mut self) {
        // The devices a rule turned off are cut, with what they held.
        let coupees: Vec<_> = self
            .peripheriques
            .iter()
            .filter(|branche| {
                self.configuration
                    .appareils
                    .iter()
                    .any(|regle| regle.nom == branche.nom && regle.active == Some(false))
            })
            .map(|branche| branche.numero)
            .collect();
        let videes = !coupees.is_empty();
        for numero in coupees {
            if let Some(branche) = self
                .peripheriques
                .iter()
                .find(|branche| branche.numero == numero)
            {
                self.boucle.remove(branche.jeton);
            }
            self.peripheriques
                .retain(|branche| branche.numero != numero);
        }
        if videes {
            self.release_all();
            self.cancel_touch();
        }
        self.serve_touch();
        for branche in &self.peripheriques {
            let regle = self
                .configuration
                .appareils
                .iter()
                .find(|regle| regle.nom == branche.nom);
            let lus = ReglagesLus::new(&self.configuration.reglages, regle, branche.espece);
            *branche.reglages.lock().expect("verrouillé") = lus;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings of a device without rule are the global ones, and the
    /// fields its rule names only over those.
    #[test]
    fn les_reglages_d_un_appareil_ternent_les_globaux() {
        let mut reglages = Reglages::default();
        reglages
            .set(vec![
                ("mouse.scroll_factor".into(), serde_json::json!(2.5)),
                ("touchpad.natural_scroll".into(), serde_json::json!(true)),
            ])
            .unwrap();
        // Without a rule: the defaults of the settings.
        let lus = ReglagesLus::new(&reglages, None, Espece::Clavier);
        assert_eq!(lus.facteur_molette, 2.5);
        assert!(!lus.molette_naturelle);
        assert!(lus.raccourcis);
        assert_eq!(
            lus.clavier.as_ref().map(|c| c.disposition.as_str()),
            Some("")
        );
        // With a rule: what it names holds, the rest stays global.
        let regle = RegleAppareil {
            nom: "at-translated-set-2-keyboard".into(),
            disposition: Some("fr".into()),
            cadence: Some(10),
            molette_naturelle: Some(true),
            tap: Some(false),
            raccourcis: Some(false),
            ..RegleAppareil::default()
        };
        let lus = ReglagesLus::new(&reglages, Some(&regle), Espece::Clavier);
        assert_eq!(
            lus.clavier.as_ref().map(|c| c.disposition.as_str()),
            Some("fr")
        );
        assert_eq!(lus.clavier.as_ref().map(|c| c.variante.as_str()), Some(""));
        assert_eq!(lus.clavier.as_ref().map(|c| c.cadence), Some(10));
        assert_eq!(lus.clavier.as_ref().map(|c| c.delai), Some(400));
        assert!(lus.molette_naturelle);
        assert!(!lus.tap);
        assert!(!lus.raccourcis);
        // The wheel factor of the mouse stays the global one: the rule did
        // not name it.
        assert_eq!(lus.facteur_molette, 2.5);
        // A pointing device carries no keymap at all, and reads the group
        // of its kind when no rule says otherwise.
        let lus = ReglagesLus::new(&reglages, None, Espece::Souris);
        assert!(lus.clavier.is_none());
        assert!(!lus.molette_naturelle);
        assert!(!lus.tap);
        // A touchpad reads the pave group: natural there, even without a
        // rule.
        let lus = ReglagesLus::new(&reglages, None, Espece::Pave);
        assert!(lus.molette_naturelle);
        assert!(lus.tap);
    }

    /// The speed of the pointer follows its sensitivity, without ever
    /// going backwards.
    #[test]
    fn la_sensibilite_pese_les_pas() {
        let mut reglages = Reglages::default();
        reglages
            .set(vec![("mouse.sensitivity".into(), serde_json::json!(0.5))])
            .unwrap();
        let lus = ReglagesLus::new(&reglages, None, Espece::Souris);
        assert_eq!(lus.pointeur(10.0), 15.0);
        let mut reglages = Reglages::default();
        reglages
            .set(vec![("mouse.sensitivity".into(), serde_json::json!(-1.0))])
            .unwrap();
        let lus = ReglagesLus::new(&reglages, None, Espece::Souris);
        assert_eq!(lus.pointeur(10.0), 0.0);
    }

    /// A tap that moves leaves: a drag does not click.
    #[test]
    fn un_tap_bouge_peut_pas_cliquer() {
        let bornes = [Some((0, 1000)), Some((0, 1000))];
        let doigts = Doigts::new(&bornes, true);
        let tap = Tap {
            instant: Instant::now(),
            doigts: 1,
            course: (200.0, 0.0),
        };
        assert!(!doigts.sur_place(&tap));
        let tap = Tap {
            course: (80.0, 80.0),
            ..tap
        };
        assert!(!doigts.sur_place(&tap));
        let tap = Tap {
            course: (20.0, -20.0),
            ..tap
        };
        assert!(doigts.sur_place(&tap));
    }

    /// A finger that lands at the height of the one before it says only its
    /// other axis: it is there all the same, and its landing moves nothing.
    #[test]
    fn a_finger_lands_where_another_was() {
        use AbsoluteAxisCode as Axe;
        let mut doigts = Doigts::new(&[Some((0, 1000)), Some((0, 1000))], true);
        doigts.absolu(Axe::ABS_MT_TRACKING_ID, 1);
        doigts.absolu(Axe::ABS_MT_POSITION_X, 100);
        doigts.absolu(Axe::ABS_MT_POSITION_Y, 500);
        doigts.neufs.clear();
        doigts.absolu(Axe::ABS_MT_TRACKING_ID, -1);
        doigts.absolu(Axe::ABS_MT_TRACKING_ID, 2);
        doigts.absolu(Axe::ABS_MT_POSITION_X, 800);
        assert_eq!(doigts.course, (0.0, 0.0));
        let points = doigts.points((1000.0, 1000.0).into());
        assert_eq!(points.get(&0), Some(&(800.0, 500.0)));
        doigts.neufs.clear();
        doigts.absolu(Axe::ABS_MT_POSITION_X, 820);
        assert_eq!(doigts.course, (20.0, 0.0));
    }
}
