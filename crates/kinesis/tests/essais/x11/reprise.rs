//! An X11 window comes back with the session (QUO-12). This one does not say
//! its process: the X server does.

use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use super::client_x11::ClientX11;
use crate::banc::{Banc, wait_for};
use crate::reprise::{ECRITURE, launch, launch_test, look, ouvre, shown};

#[test]
#[ignore = "lancé par Kinesis, pas à la main"]
fn client_x11() {
    let ecran = std::env::var("DISPLAY").unwrap();
    let ecran: u32 = ecran.trim_start_matches(':').parse().unwrap();
    let _client = ClientX11::open(ecran, "vieux").unwrap();
    // Gone with its X server, or after a while.
    let serveur = format!("/tmp/.X11-unix/X{ecran}");
    let depart = Instant::now();
    while UnixStream::connect(&serveur).is_ok() && depart.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn an_x11_window_comes_back_to_its_place() {
    if !super::disponible() {
        return;
    }
    let mut banc = Banc::sized_with_x11("1280x800", "");
    super::display_of(&banc);
    launch(&banc, "un");
    launch_test(&banc, "x11::reprise::client_x11");
    wait_for("la fenêtre X11", || shown(&banc, "vieux"));
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:vieux" })"#);
    ouvre(&banc, "hl.dsp.window.float()");
    ouvre(&banc, "hl.dsp.window.resize({ x = 420, y = 260 })");
    ouvre(
        &banc,
        "hl.dsp.window.move({ relative = true, x = -70, y = 40 })",
    );
    let avant = look(&banc);
    std::thread::sleep(ECRITURE);
    banc.restart(true);
    wait_for("les fenêtres reviennent", || {
        shown(&banc, "vieux") && shown(&banc, "un")
    });
    assert_eq!(look(&banc), avant);
}
