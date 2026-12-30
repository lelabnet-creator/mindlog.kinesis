//! A touchscreen made by the kernel (`uinput`), like the one of a monitor
//! with a touch panel: a direct device, with slots.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode as Axe, AttributeSet, EventType, InputEvent, KeyCode, PropType,
    UinputAbsSetup,
};

const ETENDUE: i32 = 10_000;

/// Taps each place in turn: `x:y`, in ten thousandths of the panel.
pub fn play(places: impl Iterator<Item = String>) -> Result<()> {
    let touches: AttributeSet<KeyCode> = [KeyCode::BTN_TOUCH].into_iter().collect();
    let proprietes: AttributeSet<PropType> = [PropType::DIRECT].into_iter().collect();
    let axe = |axe, fin| UinputAbsSetup::new(axe, AbsInfo::new(0, 0, fin, 0, 0, 0));
    let mut dalle = VirtualDevice::builder()?
        .name("Dalle d'essai")
        .with_keys(&touches)?
        .with_properties(&proprietes)?
        .with_absolute_axis(&axe(Axe::ABS_X, ETENDUE))?
        .with_absolute_axis(&axe(Axe::ABS_Y, ETENDUE))?
        .with_absolute_axis(&axe(Axe::ABS_MT_SLOT, 9))?
        .with_absolute_axis(&axe(Axe::ABS_MT_TRACKING_ID, 65535))?
        .with_absolute_axis(&axe(Axe::ABS_MT_POSITION_X, ETENDUE))?
        .with_absolute_axis(&axe(Axe::ABS_MT_POSITION_Y, ETENDUE))?
        .build()?;
    // The session finds it and opens it.
    sleep(Duration::from_secs(2));
    let abs = |axe: Axe, valeur| InputEvent::new(EventType::ABSOLUTE.0, axe.0, valeur);
    let touche = |valeur| InputEvent::new(EventType::KEY.0, KeyCode::BTN_TOUCH.0, valeur);
    for (rang, place) in places.enumerate() {
        let (x, y) = place.split_once(':').context("x:y attendu")?;
        let (x, y) = (x.parse()?, y.parse()?);
        dalle.emit(&[
            abs(Axe::ABS_MT_TRACKING_ID, rang as i32),
            abs(Axe::ABS_MT_POSITION_X, x),
            abs(Axe::ABS_MT_POSITION_Y, y),
            touche(1),
            abs(Axe::ABS_X, x),
            abs(Axe::ABS_Y, y),
        ])?;
        sleep(Duration::from_millis(60));
        dalle.emit(&[abs(Axe::ABS_MT_TRACKING_ID, -1), touche(0)])?;
        sleep(Duration::from_millis(1500));
    }
    Ok(())
}
