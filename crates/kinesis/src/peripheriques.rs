//! Les claviers et les souris, lus directement au noyau (evdev).

use std::fs;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use evdev::{
    AbsoluteAxisCode, Device, EventSummary, InputEvent, KeyCode, PropType, RelativeAxisCode,
};
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::AxisFrame;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::utils::{Logical, Point};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::session::Acces;

/// Un cran de molette, en unités haute définition du noyau, et en pixels.
const CRAN: f64 = 120.0;
const PIXELS_PAR_CRAN: f64 = 15.0;

/// Ce qu'on sait d'un clavier ou d'une souris branchés.
pub struct Branche {
    pub numero: u64,
    /// Sans majuscule ni espace, comme Hyprland l'écrit.
    pub nom: String,
    pub clavier: bool,
}

/// Un clavier ou une souris.
struct Peripherique {
    appareil: Device,
    /// Les bornes des axes absolus, pour une tablette ou une machine virtuelle.
    bornes: [Option<(i32, i32)>; 2],
    /// La molette du noyau parle deux fois : on n'écoute que la plus fine.
    molette_fine: bool,
    /// Ce que le lot en cours a accumulé.
    deplacement: (f64, f64),
    absolu: [Option<f64>; 2],
    defilement: (f64, f64),
}

impl AsFd for Peripherique {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.appareil.as_fd()
    }
}

/// Écoute tous les claviers et souris branchés.
pub fn ecouter(boucle: &LoopHandle<'static, Kinesis>, session: &mut Acces) -> Result<Vec<Branche>> {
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
            .ouvrir(&chemin)
            .and_then(|acces| brancher(boucle, acces));
        match resultat {
            Ok(None) => {}
            Ok(Some(branche)) => ajouter(&mut branches, branche),
            Err(erreur) => warn!("{} : {erreur:#}", chemin.display()),
        }
    }
    Ok(branches)
}

/// Deux appareils semblables n'ont pas le même nom.
pub fn ajouter(branches: &mut Vec<Branche>, mut branche: Branche) {
    let porte = |nom: &str| branches.iter().any(|b| b.nom == nom);
    if porte(&branche.nom) {
        let numerotes = (1..).map(|rang| format!("{}-{rang}", branche.nom));
        branche.nom = { numerotes }.find(|nom| !porte(nom)).unwrap_or_default();
    }
    branches.push(branche);
}

/// Écoute un périphérique, s'il est de ceux qu'on comprend.
pub fn brancher(boucle: &LoopHandle<'static, Kinesis>, acces: OwnedFd) -> Result<Option<Branche>> {
    let appareil = Device::from_fd(acces)?;
    let touches = appareil.supported_keys();
    let a = |touche| touches.is_some_and(|touches| touches.contains(touche));
    // Un écran tactile n'est pas une souris : il aura ses propres gestes.
    let direct = appareil.properties().contains(PropType::DIRECT);
    if direct || !(a(KeyCode::KEY_A) || a(KeyCode::BTN_LEFT) || a(KeyCode::KEY_POWER)) {
        return Ok(None);
    }
    static NUMERO: AtomicU64 = AtomicU64::new(1);
    let branche = Branche {
        numero: NUMERO.fetch_add(1, Ordering::Relaxed),
        nom: appareil
            .name()
            .unwrap_or("?")
            .to_lowercase()
            .replace(' ', "-"),
        clavier: !a(KeyCode::BTN_LEFT),
    };
    let numero = branche.numero;
    appareil.set_nonblocking(true)?;
    let mut bornes = [None; 2];
    for (axe, information) in appareil.get_absinfo()? {
        let borne = Some((information.minimum(), information.maximum()));
        match axe {
            AbsoluteAxisCode::ABS_X => bornes[0] = borne,
            AbsoluteAxisCode::ABS_Y => bornes[1] = borne,
            _ => {}
        }
    }
    let molette_fine = appareil
        .supported_relative_axes()
        .is_some_and(|axes| axes.contains(RelativeAxisCode::REL_WHEEL_HI_RES));
    info!(nom = appareil.name().unwrap_or("?"), "périphérique");
    let peripherique = Peripherique {
        appareil,
        bornes,
        molette_fine,
        deplacement: (0.0, 0.0),
        absolu: [None; 2],
        defilement: (0.0, 0.0),
    };
    let source = Generic::new(peripherique, Interest::READ, Mode::Level);
    boucle
        .insert_source(source, move |_, peripherique, kinesis| {
            // SAFETY: le descripteur appartient au périphérique, qui n'est ni
            // remplacé ni fermé tant que la source existe.
            #[allow(unsafe_code)]
            let peripherique = unsafe { peripherique.get_mut() };
            let evenements: Vec<_> = match peripherique.appareil.fetch_events() {
                Ok(evenements) => evenements.collect(),
                Err(erreur) if erreur.kind() == io::ErrorKind::WouldBlock => {
                    return Ok(PostAction::Continue);
                }
                Err(erreur) => {
                    info!("périphérique débranché : {erreur}");
                    kinesis.peripheriques.retain(|b| b.numero != numero);
                    kinesis.lacher();
                    return Ok(PostAction::Remove);
                }
            };
            for evenement in evenements {
                peripherique.traiter(evenement, kinesis);
            }
            Ok(PostAction::Continue)
        })
        .map_err(|erreur| erreur.error)?;
    Ok(Some(branche))
}

impl Peripherique {
    fn traiter(&mut self, evenement: InputEvent, kinesis: &mut Kinesis) {
        let temps = InputTime::now();
        match evenement.destructure() {
            // 2 est une répétition : les clients et XKB s'en chargent.
            EventSummary::Key(_, _, 2) => {}
            EventSummary::Key(_, touche, valeur) => {
                self.vider(kinesis);
                let code = u32::from(touche.code());
                // De BTN_LEFT à BTN_TASK : les boutons d'une souris.
                if (0x110..0x118).contains(&code) {
                    let etat = [ButtonState::Released, ButtonState::Pressed];
                    kinesis.bouton(code, etat[usize::from(valeur != 0)], temps);
                } else if !(0x100..0x160).contains(&code) {
                    let etat = [KeyState::Released, KeyState::Pressed];
                    // XKB numérote les touches à partir de 8.
                    kinesis.frapper(
                        Keycode::new(code + 8),
                        etat[usize::from(valeur != 0)],
                        temps,
                    );
                }
            }
            EventSummary::RelativeAxis(_, axe, valeur) => {
                let valeur = f64::from(valeur);
                match axe {
                    RelativeAxisCode::REL_X => self.deplacement.0 += valeur,
                    RelativeAxisCode::REL_Y => self.deplacement.1 += valeur,
                    RelativeAxisCode::REL_WHEEL_HI_RES => self.defilement.1 -= valeur,
                    RelativeAxisCode::REL_HWHEEL_HI_RES => self.defilement.0 += valeur,
                    RelativeAxisCode::REL_WHEEL if !self.molette_fine => {
                        self.defilement.1 -= valeur * CRAN;
                    }
                    RelativeAxisCode::REL_HWHEEL if !self.molette_fine => {
                        self.defilement.0 += valeur * CRAN;
                    }
                    _ => {}
                }
            }
            EventSummary::AbsoluteAxis(_, axe, valeur) => {
                let rang = match axe {
                    AbsoluteAxisCode::ABS_X => 0,
                    AbsoluteAxisCode::ABS_Y => 1,
                    _ => return,
                };
                if let Some((debut, fin)) = self.bornes[rang] {
                    let etendue = f64::from(fin.saturating_sub(debut).max(1));
                    let place = f64::from(valeur.saturating_sub(debut)) / etendue;
                    self.absolu[rang] = Some(place);
                }
            }
            EventSummary::Synchronization(..) => self.vider(kinesis),
            _ => {}
        }
    }

    /// Transmet ce que le lot a accumulé.
    fn vider(&mut self, kinesis: &mut Kinesis) {
        let temps = InputTime::now();
        let Some(depart) = kinesis.curseur.as_ref().map(|curseur| curseur.position) else {
            return;
        };
        let taille = kinesis.taille_vue().to_f64();
        let (dx, dy) = std::mem::take(&mut self.deplacement);
        let [x, y] = std::mem::take(&mut self.absolu);
        let but: Point<f64, Logical> = (
            x.map_or(depart.x + dx, |x| x * taille.w)
                .clamp(0.0, taille.w - 1.0),
            y.map_or(depart.y + dy, |y| y * taille.h)
                .clamp(0.0, taille.h - 1.0),
        )
            .into();
        if but != depart {
            if let Some(curseur) = &mut kinesis.curseur {
                curseur.position = but;
            }
            kinesis.redessiner();
            kinesis.souris(but, temps);
        }
        let (horizontal, vertical) = std::mem::take(&mut self.defilement);
        if (horizontal, vertical) != (0.0, 0.0) {
            let mut trame = AxisFrame::new(temps).source(AxisSource::Wheel);
            for (axe, valeur) in [(Axis::Horizontal, horizontal), (Axis::Vertical, vertical)] {
                if valeur != 0.0 {
                    trame = trame
                        .value(axe, valeur / CRAN * PIXELS_PAR_CRAN)
                        .v120(axe, valeur as i32);
                }
            }
            kinesis.molette(trame);
        }
    }
}
