//! The tiles change size together, and nobody waits for a client that does
//! not answer (DISP-4). Judged on the pixels: the state says at once where
//! the windows go, the screen shows when they get there. No duel: Hyprland
//! lets each client go in its own time.

use std::time::{Duration, Instant};

use kinesis_banc::{Fenetre, Humeur};

use crate::banc::{Banc, wait_for};
use crate::reprise::ouvre;

/// The patience of the bench, far above the time a prompt client takes.
const PATIENCE: Duration = Duration::from_millis(600);

fn banc(patience: Duration) -> Banc {
    let configuration = include_str!("../../../../kinesis.lua");
    let regle = format!(
        "kinesis.config({{ windows = {{ sync_timeout = {} }}, animations = {{ enabled = false }} }})",
        patience.as_millis()
    );
    Banc::with_config("1280x800", &format!("{configuration}\n{regle}\n"))
}

/// The line of pixels that crosses the tiles.
fn line(banc: &Banc) -> Vec<[u8; 3]> {
    let image = banc.capture();
    (0..image.largeur).map(|x| image.pixel(x, 400)).collect()
}

fn pair(banc: &Banc) -> [Fenetre; 2] {
    let fenetres = ["une", "autre"].map(|nom| banc.tile(nom));
    settle(banc);
    fenetres
}

fn settle(banc: &Banc) {
    wait_for("tout est en place", || !banc.state().en_attente);
}

/// Moves the edge between the two.
fn shift(banc: &Banc, dx: i32) {
    ouvre(
        banc,
        &format!("hl.dsp.window.resize({{ relative = true, x = {dx}, y = 0 }})"),
    );
}

#[test]
fn the_tiles_wait_for_the_slowest() {
    let banc = banc(PATIENCE);
    let [_une, autre] = pair(&banc);
    let avant = line(&banc);
    autre.humeur(Some(Humeur::Lente(Duration::from_millis(250))));
    let depart = Instant::now();
    shift(&banc, -200);
    // The state is told at once, and nothing of it shows yet: not even the
    // image of the one that is ready.
    std::thread::sleep(Duration::from_millis(80));
    assert!(banc.state().en_attente);
    let pendant = line(&banc);
    if depart.elapsed() < Duration::from_millis(230) {
        let ecarts: Vec<_> = (0..1280usize)
            .filter(|x| pendant[*x] != avant[*x])
            .collect();
        assert!(
            ecarts.is_empty(),
            "une tuile est partie sans l'autre : {} pixels, de {:?} à {:?}, {:?} devenu {:?}",
            ecarts.len(),
            ecarts.first(),
            ecarts.last(),
            avant[ecarts[0]],
            pendant[ecarts[0]]
        );
    }
    settle(&banc);
    let duree = depart.elapsed();
    assert!(duree >= Duration::from_millis(240), "{duree:?}");
    assert!(duree < PATIENCE, "on a attendu l'échéance : {duree:?}");
    let apres = line(&banc);
    assert!(apres != avant, "rien n'a changé");
    // Everyone is at its new size: nothing moves any more.
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        line(&banc) == apres,
        "une image est arrivée après les autres"
    );
}

#[test]
fn nobody_waits_for_a_mute_client() {
    let banc = banc(PATIENCE);
    let [_une, autre] = pair(&banc);
    let avant = line(&banc);
    autre.humeur(Some(Humeur::Muette));
    let depart = Instant::now();
    shift(&banc, -200);
    // Kinesis goes on answering while it waits.
    for _ in 0..10 {
        let demande = Instant::now();
        banc.state();
        assert!(demande.elapsed() < Duration::from_millis(100));
    }
    settle(&banc);
    let duree = depart.elapsed();
    assert!(duree >= PATIENCE, "{duree:?}");
    assert!(duree < PATIENCE * 2, "{duree:?}");
    assert!(line(&banc) != avant, "la tuile muette retient les autres");
    // Known to be mute, it costs its time only once.
    let depart = Instant::now();
    shift(&banc, 100);
    settle(&banc);
    let duree = depart.elapsed();
    assert!(duree < PATIENCE / 2, "on l'attend encore : {duree:?}");
}

/// A window that closes while it is waited for holds nobody.
#[test]
fn a_client_that_leaves_ends_the_wait() {
    let banc = banc(Duration::from_secs(5));
    let [_une, autre] = pair(&banc);
    autre.humeur(Some(Humeur::Muette));
    shift(&banc, -200);
    let depart = Instant::now();
    drop(autre);
    wait_for("elle est partie", || banc.state().fenetres.len() == 1);
    settle(&banc);
    assert!(depart.elapsed() < Duration::from_secs(2));
}

/// Changes that follow one another while a client is slow all end up on
/// screen, and the last one wins.
#[test]
fn changes_in_a_row_end_where_the_last_one_says() {
    let banc = banc(PATIENCE);
    let [_une, autre] = pair(&banc);
    shift(&banc, -150);
    settle(&banc);
    let but = line(&banc);
    shift(&banc, 150);
    settle(&banc);
    autre.humeur(Some(Humeur::Lente(Duration::from_millis(40))));
    for dx in [-100, 60, -110] {
        shift(&banc, dx);
    }
    settle(&banc);
    wait_for("la dernière taille se voit", || line(&banc) == but);
}

#[test]
fn without_patience_each_goes_in_its_own_time() {
    let banc = banc(Duration::ZERO);
    let [_une, autre] = pair(&banc);
    let avant = line(&banc);
    autre.humeur(Some(Humeur::Muette));
    shift(&banc, -200);
    wait_for("l'autre part aussitôt", || line(&banc) != avant);
}
