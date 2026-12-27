//! The widgets (DRI-7), played in Kinesis itself: a window pinned to the
//! plan scrolls with it, one pinned to the screen stays before the eyes. No
//! duel: Hyprland only knows the second.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::banc::{Banc, wait_for};

fn request(banc: &Banc, demande: &str) -> String {
    let mut instances = fs::read_dir(banc.dossier.join("hypr")).unwrap().flatten();
    let mut flux = instances
        .find_map(|i| UnixStream::connect(i.path().join(".socket.sock")).ok())
        .unwrap();
    flux.write_all(demande.as_bytes()).unwrap();
    flux.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}

fn ouvre(banc: &Banc, quoi: &str) {
    assert_eq!(request(banc, &format!("dispatch {quoi}")), "ok", "{quoi}");
}

fn settle(banc: &Banc) {
    wait_for("la vue est posée", || !banc.state().en_mouvement);
}

/// Where a window is seen, from the corner of the view.
fn seen(banc: &Banc, nom: &str) -> [i32; 2] {
    let [x, y, ..] = banc.place(nom);
    let camera = banc.state().camera;
    [x - camera.0.round() as i32, y - camera.1.round() as i32]
}

#[test]
fn a_widget_follows_the_plan_or_stays_on_the_screen() {
    let banc = Banc::new();
    let _a = banc.tile("a");
    let _b = banc.tile("b");
    let seule = [22, 22, 1236, 756];
    // A tile, it leaves its cell where it stands, and the others share.
    let avant = banc.place("b");
    ouvre(&banc, r#"kinesis.dsp.window.anchor({ to = "plane" })"#);
    settle(&banc);
    assert_eq!(banc.place("b"), avant);
    assert_eq!(banc.place("a"), seule);
    assert!(request(&banc, "clients").contains("pinned: 1"));

    // The view goes away: it stays at its point of the plan, out of sight,
    // without the keyboard.
    ouvre(&banc, "hl.dsp.focus({ workspace = 2 })");
    settle(&banc);
    assert_eq!(banc.place("b"), avant);
    assert_ne!(seen(&banc, "b"), [avant[0], avant[1]]);
    assert_ne!(banc.active().as_deref(), Some("b"));

    // Asked for, the view comes back to it.
    ouvre(&banc, r#"hl.dsp.focus({ window = "class:b" })"#);
    settle(&banc);
    assert_eq!(banc.state().numero, 1);
    assert_eq!(banc.active().as_deref(), Some("b"));

    // Anchored to the screen, it does not move, then follows the eyes.
    ouvre(&banc, r#"kinesis.dsp.window.anchor({ to = "screen" })"#);
    assert_eq!(banc.place("b"), avant);
    ouvre(&banc, "hl.dsp.focus({ workspace = 2 })");
    settle(&banc);
    assert_eq!(seen(&banc, "b"), [avant[0], avant[1]]);

    // Given back, it belongs to the screen one looks at.
    ouvre(&banc, r#"kinesis.dsp.window.anchor({ to = "none" })"#);
    let etat = banc.state();
    let b = etat.fenetres.iter().find(|f| f.application == "b").unwrap();
    assert_eq!(b.ecran, Some(2));
    let refus = request(
        &banc,
        r#"dispatch kinesis.dsp.window.anchor({ to = "lune" })"#,
    );
    assert_ne!(refus, "ok");
}

#[test]
fn a_rule_makes_a_widget_at_the_opening() {
    let configuration = format!(
        "{}\nkinesis.window_rule({{ match = {{ class = \"w\" }}, float = true, \
         size = \"300 200\", move = \"100 80\", anchor = \"plane\" }})\n",
        include_str!("../../../../kinesis.lua")
    );
    let banc = Banc::with_config("1280x800", &configuration);
    let _a = banc.tile("a");
    let _w = banc.window("w", (300, 200));
    settle(&banc);
    assert_eq!(banc.place("w"), [100, 80, 300, 200]);
    ouvre(&banc, "hl.dsp.focus({ workspace = 2 })");
    settle(&banc);
    assert_eq!(banc.place("w"), [100, 80, 300, 200]);
    assert_ne!(seen(&banc, "w"), [100, 80]);
}
