//! A touchpad made by the kernel (`uinput`): QEMU has none. What it says
//! goes through the kernel like the fingers of a real one.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode as Axe, AttributeSet, EventType, InputEvent, KeyCode, PropType,
    UinputAbsSetup,
};

/// The pad, in kernel units: 100 × 60 mm.
const ETENDUE: (i32, i32) = (4000, 2400);
const RESOLUTION: i32 = 40;

const PAS: i32 = 20;

/// Plays each gesture in turn: `doigts:dx:dy:écartement`, where the way is
/// in kernel units and the spread in percent of the one of the start.
pub fn play(gestes: impl Iterator<Item = String>) -> Result<()> {
    let touches: AttributeSet<KeyCode> = [
        KeyCode::BTN_LEFT,
        KeyCode::BTN_TOUCH,
        KeyCode::BTN_TOOL_FINGER,
        KeyCode::BTN_TOOL_DOUBLETAP,
        KeyCode::BTN_TOOL_TRIPLETAP,
        KeyCode::BTN_TOOL_QUADTAP,
    ]
    .into_iter()
    .collect();
    let proprietes: AttributeSet<PropType> = [PropType::POINTER].into_iter().collect();
    let axe =
        |axe, fin, resolution| UinputAbsSetup::new(axe, AbsInfo::new(0, 0, fin, 0, 0, resolution));
    let mut pave = VirtualDevice::builder()?
        .name("Pavé d'essai")
        .with_keys(&touches)?
        .with_properties(&proprietes)?
        .with_absolute_axis(&axe(Axe::ABS_X, ETENDUE.0, RESOLUTION))?
        .with_absolute_axis(&axe(Axe::ABS_Y, ETENDUE.1, RESOLUTION))?
        .with_absolute_axis(&axe(Axe::ABS_MT_SLOT, 4, 0))?
        .with_absolute_axis(&axe(Axe::ABS_MT_TRACKING_ID, 65535, 0))?
        .with_absolute_axis(&axe(Axe::ABS_MT_POSITION_X, ETENDUE.0, RESOLUTION))?
        .with_absolute_axis(&axe(Axe::ABS_MT_POSITION_Y, ETENDUE.1, RESOLUTION))?
        .build()?;
    // The session finds it and opens it.
    sleep(Duration::from_secs(2));
    for (rang, geste) in gestes.enumerate() {
        let nombres = geste.split(':').map(str::parse);
        let nombres: Vec<i32> = nombres.collect::<Result<_, _>>().context(geste.clone())?;
        let [doigts, dx, dy, ecart] = nombres[..] else {
            anyhow::bail!("{geste} : doigts:dx:dy:écartement attendu");
        };
        gesture(&mut pave, rang as i32 * 10, doigts, (dx, dy), ecart)?;
        sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// The fingers stand in a row across the pad, move together, and leave.
fn gesture(
    pave: &mut VirtualDevice,
    premier: i32,
    doigts: i32,
    (dx, dy): (i32, i32),
    ecart: i32,
) -> Result<()> {
    let abs = |axe: Axe, valeur| InputEvent::new(EventType::ABSOLUTE.0, axe.0, valeur);
    let touche = |touche: KeyCode, valeur| InputEvent::new(EventType::KEY.0, touche.0, valeur);
    let outil = [
        KeyCode::BTN_TOOL_FINGER,
        KeyCode::BTN_TOOL_DOUBLETAP,
        KeyCode::BTN_TOOL_TRIPLETAP,
        KeyCode::BTN_TOOL_QUADTAP,
    ][(doigts - 1).clamp(0, 3) as usize];
    for pas in 0..=PAS {
        let mut trame = Vec::new();
        for doigt in 0..doigts {
            let depart = (2 * doigt - (doigts - 1)) * 200;
            let place = depart + depart * (ecart - 100) * pas / (100 * PAS);
            trame.push(abs(Axe::ABS_MT_SLOT, doigt));
            if pas == 0 {
                trame.push(abs(Axe::ABS_MT_TRACKING_ID, premier + doigt));
            }
            let x = ETENDUE.0 / 2 + place + dx * pas / PAS;
            let y = ETENDUE.1 / 2 + dy * pas / PAS;
            trame.push(abs(Axe::ABS_MT_POSITION_X, x));
            trame.push(abs(Axe::ABS_MT_POSITION_Y, y));
        }
        if pas == 0 {
            trame.extend([touche(KeyCode::BTN_TOUCH, 1), touche(outil, 1)]);
        }
        pave.emit(&trame)?;
        sleep(Duration::from_millis(10));
    }
    let mut trame = Vec::new();
    for doigt in 0..doigts {
        trame.push(abs(Axe::ABS_MT_SLOT, doigt));
        trame.push(abs(Axe::ABS_MT_TRACKING_ID, -1));
    }
    trame.extend([touche(KeyCode::BTN_TOUCH, 0), touche(outil, 0)]);
    pave.emit(&trame)?;
    Ok(())
}
