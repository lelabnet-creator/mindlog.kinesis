//! The scrolling tape (RAN-2), seen from the outside: a real Kinesis with
//! `layout = "scrolling"`, its windows opened, navigated, resized, closed,
//! and switched back to dwindle, without losing anyone.

use std::process::Command;

use crate::banc::{Banc, hyprctl_binaire, wait_for};

const CONFIG: &str = r#"
kinesis.config({
  windows = { layout = "scrolling", border = 0, gaps_in = 0, gaps_out = 0 },
  scrolling = { direction = "right", column_width = 0.5 },
})
hl.bind("ALT + LEFT", kinesis.dsp.focus({ direction = "left" }))
hl.bind("ALT + C", kinesis.dsp.window.close())
hl.bind("ALT + D", kinesis.dsp.window.resize({ relative = true, x = 100, y = 0 }))
hl.bind("ALT + S", kinesis.dsp.layout { name = "dwindle" })
hl.bind("ALT + G", kinesis.dsp.layout { name = "scrolling" })
"#;

fn banc() -> Banc {
    Banc::with_config("1280x800", CONFIG)
}

/// Runs our `hyprctl` binary in the environment of the bench.
fn hyprctl(banc: &Banc, arguments: &[&str]) -> String {
    let instances = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
    let signature = instances
        .filter_map(Result::ok)
        .find(|instance| instance.path().join(".socket.sock").exists())
        .expect("aucune instance de requêtes")
        .file_name()
        .to_string_lossy()
        .into_owned();
    let sortie = Command::new(hyprctl_binaire())
        .args(arguments)
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env("HYPRLAND_INSTANCE_SIGNATURE", signature)
        .env("PATH", banc.dossier.join("rien"))
        .output()
        .unwrap();
    String::from_utf8_lossy(&sortie.stdout).into_owned()
}

/// The place of a window, at least this wide.
fn attend_place(banc: &Banc, nom: &str, x: i32, l: i32) {
    let mut vue = String::new();
    let atteint = wait_for_etat(&format!("{nom} à {x} (largeur {l})"), || {
        let place = banc.place(nom);
        vue = format!("{place:?}");
        place[0] == x && place[2] == l
    });
    assert!(atteint, "{nom} : {vue} au lieu de {x} (largeur {l})");
}

/// The same, telling whether it worked.
fn wait_for_etat(quoi: &str, mut condition: impl FnMut() -> bool) -> bool {
    let limite = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !condition() {
        if std::time::Instant::now() > limite {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = quoi;
    true
}

#[test]
fn the_tape_unrolls_and_comes_back() {
    let banc = banc();
    // The layout says scrolling, to hyprctl as well.
    assert!(hyprctl(&banc, &["activeworkspace"]).contains("tiledLayout: scrolling"));
    assert!(hyprctl(&banc, &["getoption", "general:layout"]).contains("scrolling"));

    // Three windows: three columns of half the screen. The camera follows
    // the last one opened.
    let _une = banc.tile("une");
    let _deux = banc.tile("deux");
    let _trois = banc.tile("trois");
    attend_place(&banc, "une", -640, 640);
    attend_place(&banc, "deux", 0, 640);
    attend_place(&banc, "trois", 640, 640);

    // The focus walks to the leftmost column, and the view comes with it.
    banc.alt(&[56, 105]);
    banc.alt(&[56, 105]);
    attend_place(&banc, "une", 0, 640);
    attend_place(&banc, "deux", 640, 640);
    attend_place(&banc, "trois", 1280, 640);
    assert_eq!(banc.active().as_deref(), Some("une"));

    // A resize widens the column of the active one.
    banc.alt(&[56, 32]);
    attend_place(&banc, "une", 0, 740);
    attend_place(&banc, "deux", 740, 640);

    // Closing it loses nobody, and the band recalcs: the others keep their
    // own widths.
    drop(_une);
    wait_for("la fenêtre fermée", || banc.state().fenetres.len() == 2);
    attend_place(&banc, "deux", 0, 640);
    attend_place(&banc, "trois", 640, 640);

    // Back to dwindle: the two windows tile again, nobody lost.
    banc.alt(&[56, 31]);
    wait_for("le rangement dwindle", || {
        hyprctl(&banc, &["activeworkspace"]).contains("tiledLayout: dwindle")
    });
    assert!(hyprctl(&banc, &["activeworkspace"]).contains("tiledLayout: dwindle"));

    // And scrolling again: the tape unrolls with the same windows.
    banc.alt(&[56, 34]);
    attend_place(&banc, "deux", 0, 640);
    attend_place(&banc, "trois", 640, 640);
    assert_eq!(banc.state().fenetres.len(), 2);
    assert!(hyprctl(&banc, &["activeworkspace"]).contains("tiledLayout: scrolling"));
}
