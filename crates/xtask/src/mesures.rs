//! The reference measures of P5: the six numbers of ATTENDUS §1, taken in
//! the test machine for Hyprland and for Kinesis, one after the other, on
//! the same charge and by the same gestures.
//!
//! The machine is the one of `cargo xtask vm`: QEMU on the host's kernel,
//! its programs read from the host's `/usr`. Each compositor is the whole
//! session there, once after the other, in the same order — Hyprland
//! first, Kinesis second — with the same terminal at start, the same
//! isolated desktop shell, and the same load of twenty windows moved in a
//! loop. The numbers come out in `docs/mesures.md`, method and results
//! together, the whole file rewritten at each run: the script replays
//! itself.
//!
//! What the machine's virtual card (llvmpipe) says of frame time and lost
//! frames is not what the real card says; only the relative comparison of
//! the two compositors in the same environment stands here, and the
//! report says so.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use kinesis_ipc::{Demande, Reponse};
use serde_json::Value;

use crate::vm::{Machine, Materiel};

/// The machine every measure runs on: the session machine of the tests,
/// its screen the only one, four processors, two gigabytes, logind lending
/// it to a plain user — the same way for both compositors.
const MATERIEL: Materiel = Materiel {
    fenetre: false,
    partage: true,
    logind: true,
    ecrans: 1,
    table: false,
};

/// The terminal every session opens at startup, the same for the two
/// compositors: it takes the keystroke of the latency measure, and it is
/// part of the first image the boot looks for.
const TERMINAL: &str = "kitty --config NONE -o cursor_blink_interval=0";

/// The desktop shell, isolated here as everywhere: a fresh machine holds
/// none of the user's own.
const BUREAU: &str = "hyprdesk start";

/// A pixel is lit when one of its channels climbs above this: the dark
/// ground of the machine does not count.
const ALLUME: u8 = 40;

/// The screen the session runs at: the mode both compositors set, and the
/// one the first image must come at — the boot's own 640×480 console
/// shows text of its own, which is no image of the session.
const ECRAN: (usize, usize) = (1280, 800);

/// The first image is the first capture of the session's mode with this
/// many lit pixels: the logo Hyprland draws at its first frame and the
/// outlines Kinesis draws around its screens cross it. The machine boots
/// quiet — nothing else prints on its screen.
const PREMIERE_IMAGE: usize = 500;

/// Two captures this long apart, showing the same thing: the screen is at
/// rest, a measure may start.
const CALME: Duration = Duration::from_millis(200);

/// Stabilization before every measure, as the ticket asks.
const STABILISATION: Duration = Duration::from_secs(2);

/// The number of samples of each figure; the median says the result.
const ECHANTILLONS: usize = 3;

/// The load of QUA-1: twenty windows moved in a loop.
const CHARGE: usize = 20;

/// How long the counter client watches the frames under the load.
const FENETRE_IMAGES: Duration = Duration::from_secs(18);

/// The load is played a little past the counter's window, so the whole of
/// it runs under the load.
const DUREE_CHARGE: Duration = Duration::from_secs(FENETRE_IMAGES.as_secs() + 2);

/// A frame interval over this many milliseconds is a lost frame: one and
/// a half times the period of the 60 Hz mode of the machine's card.
const IMAGE_PERDUE: u64 = 25;

/// How long the terminal may take before it echoes its first keystroke.
const PATIENCE_FRAPPE: Duration = Duration::from_secs(40);

/// How many pixels have to differ for a keystroke to count as echoed.
const FRAPPE_VUE: usize = 20;

/// The steps of the mouse within one drag.
const ETAPES_DE_DRAG: usize = 10;

/// Patience with a boot, with a session, with a script of the guest —
/// the charge takes longer, twenty terminals have to open and settle.
const PATIENCE_BOOT: Duration = Duration::from_secs(120);
const PATIENCE_SESSION: Duration = Duration::from_secs(90);
const PATIENCE_SCRIPT: Duration = Duration::from_secs(60);
const PATIENCE_CHARGE: Duration = Duration::from_secs(120);

/// The pause between two polls of the screen.
const PAS: Duration = Duration::from_millis(40);

/// The tolerance each number is judged equal within.
const TOLERANCE: f64 = 0.10;

/// The latence's tolerance: QMP's granularity eats its precision.
const TOLERANCE_LATENCE: f64 = 0.25;

/// One of the two compositors the measures compare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cible {
    Hyprland,
    Kinesis,
}

impl std::fmt::Display for Cible {
    fn fmt(&self, emplacement: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hyprland => emplacement.write_str("Hyprland"),
            Self::Kinesis => emplacement.write_str("Kinesis"),
        }
    }
}

impl Cible {
    /// What the guest's /proc names the process.
    fn processus(self) -> &'static str {
        match self {
            Self::Hyprland => "Hyprland",
            Self::Kinesis => "kinesis",
        }
    }

    /// The arguments the machine's session starts with: Hyprland names
    /// itself first — the amorce launches the program the file names —
    /// and Kinesis keeps its own options, with the terminal and the
    /// desktop shell to open.
    fn arguments(self) -> Vec<&'static str> {
        match self {
            Self::Hyprland => vec!["/usr/bin/Hyprland", "--config", "/echange/hyprland.lua"],
            Self::Kinesis => vec!["--session", "--exec", TERMINAL, "--exec", BUREAU],
        }
    }
}

/// The configuration Hyprland runs with in the machine: the screen of the
/// machine, the base the oracle shares with every comparison (no
/// animation — Kinesis runs without them either —, no news, no X11), the
/// same window drag Kinesis keeps on shift + alt + left button, and the
/// terminal and the desktop shell opened at start. The logo stays: it is
/// the first image the boot measure looks for.
fn hyprland_configuration() -> String {
    format!(
        r#"hl.monitor({{ output = "", mode = "1280x800@60", position = "0x0", scale = 1 }})
hl.config({{
  animations = {{ enabled = false }},
  ecosystem = {{ no_update_news = true, no_donation_nag = true }},
  misc = {{ enable_anr_dialog = false, force_default_wallpaper = 0 }},
  xwayland = {{ enabled = false }},
}})
hl.bind("SHIFT + ALT + mouse:272", hl.dsp.window.drag(), {{ mouse = true }})
hl.on("hyprland.start", function()
  hl.exec_cmd("{TERMINAL}")
  hl.exec_cmd("{BUREAU}")
end)
"#
    )
}

/// The configuration Kinesis runs with in the machine: the delivered one,
/// without its animations, so the same damage costs the same composition
/// on both sides. Everything else — tiling, borders, the drag on shift +
/// alt + left button — is the delivered configuration, the one the
/// compatibility work plays against the oracle.
fn kinesis_configuration(racine: &Path) -> Result<String> {
    let livree = fs::read_to_string(racine.join("kinesis.lua"))
        .context("lecture de kinesis.lua à la racine")?;
    Ok(format!(
        "{livree}\n\
         \n\
         -- Les mesures (P5) : sans animations, comme Hyprland en machine.\n\
         kinesis.config({{ animations = {{ enabled = false }} }})\n"
    ))
}

/// What the session offers: its Wayland socket, its compositor, its
/// desktop shell, Hyprland's signature. `$1` names the compositor, `$2`
/// the output of the run — every script of the measures takes the two.
fn script_probe() -> String {
    r#"rd=/run/user/1000
wd=$(ls "$rd" | grep -E '^wayland-[0-9]+$' | head -1)
pid=$(pidof "$1")
bureau=$(pidof hyprdesk)
sig=$(ls "$rd/hypr" 2>/dev/null | head -1)
echo "{ \"wayland\": \"$wd\", \"pid\": \"$pid\", \"bureau\": \"$bureau\", \"signature\": \"$sig\" }"
"#
    .to_owned()
}

/// The processor and the memory of the compositor, read by the guest:
/// three windows of two seconds of utime + stime, then three readings of
/// RSS and PSS, a second apart.
fn script_rest() -> String {
    r#"pid=$(pidof "$1") || exit 1
for tour in 1 2 3; do
  avant=$(awk '{print $14+$15}' /proc/$pid/stat)
  sleep 2
  apres=$(awk '{print $14+$15}' /proc/$pid/stat)
  echo "cpu $((apres - avant))"
done
for tour in 1 2 3; do
  rss=$(awk '/^Rss:/ {print $2}' /proc/$pid/smaps_rollup)
  pss=$(awk '/^Pss:/ {print $2}' /proc/$pid/smaps_rollup)
  echo "mem $rss $pss"
  sleep 1
done
"#
    .to_owned()
}

/// The charge of QUA-1: twenty kitty windows opened through the
/// compositor's own interface — `hyprctl` for Hyprland, the IPC of
/// Kinesis for Kinesis — the same command for both, then the count of
/// what really opened.
fn script_charge() -> String {
    r#"rd=/run/user/1000
wd=$(ls "$rd" | grep -E '^wayland-[0-9]+$' | head -1)
export XDG_RUNTIME_DIR="$rd" WAYLAND_DISPLAY="$wd"
if [ "$1" = Hyprland ]; then
  export HYPRLAND_INSTANCE_SIGNATURE=$(ls "$rd/hypr" | head -1)
  # Le dispatch de ce Hyprland passe par le moteur Lua : l'ordre est une
  # expression, le lanceur d'Hyprland y est hl.dsp.exec_cmd.
  for tour in $(seq 1 20); do
    hyprctl dispatch 'hl.dsp.exec_cmd("kitty --config NONE -o cursor_blink_interval=0")' > /dev/null
  done
else
  for tour in $(seq 1 20); do
    KINESIS_SOCKET="$rd/kinesis-$wd.sock" /kinesis/kinesis msg exec kitty --config NONE -o cursor_blink_interval=0 > /dev/null
  done
fi
compte=0
for tour in $(seq 1 100); do
  if [ "$1" = Hyprland ]; then
    compte=$(hyprctl -j clients | grep -c '"class": "kitty"')
  else
    compte=$(KINESIS_SOCKET="$rd/kinesis-$wd.sock" /kinesis/kinesis msg state | grep -c '"app": "kitty"')
  fi
  [ "$compte" -ge 21 ] && break
  sleep 0.2
done
echo "compte $compte"
"#
    .to_owned()
}

/// The frames under the load: the counter client of the bench, waiting
/// for the go of the host — the session must hold the screen first, and
/// the load begins as soon as the counter starts.
fn script_frames() -> String {
    r#"rd=/run/user/1000
wd=$(ls "$rd" | grep -E '^wayland-[0-9]+$' | head -1)
touch "/echange/$2.vu"
while [ ! -e /echange/frames.go ]; do sleep 0.05; done
rm -f /echange/frames.go
# Le compteur est un client de la session : il y entre comme son
# utilisateur, pas comme le root de la console de secours, que le
# compositeur ne garde pas. setpriv, pas runuser : le /etc de l'invité
# est un tmpfs neuf sans pile PAM, et runuser passe par elle.
setpriv --reuid essai --regid essai --clear-groups env XDG_RUNTIME_DIR="$rd" WAYLAND_DISPLAY="$wd" /kinesis/compteur 18 > /echange/frames.json 2> /echange/frames.err
"#
    .to_owned()
}

/// The waiter of the rescue console: the one command the host types
/// there — short, said again until its marker comes — and then every
/// measure of the session goes through the exchange instead of the
/// keyboard, which drops characters when a console is visited for the
/// first time. The host writes `ordre`, the waiter runs it — script,
/// compositor, output, one at a time — and writes the `fin` of the run.
fn script_waiter() -> String {
    r#"touch /echange/guette.vu
while true; do
  if [ -s /echange/ordre ]; then
    lit=$(cat /echange/ordre)
    rm -f /echange/ordre
    set -- $lit
    bash "/echange/$1" "$2" "$3" > "/echange/$3.json" 2> "/echange/$3.journal"
    echo fini > "/echange/$3.fin"
  fi
  sleep 0.1
done
"#
    .to_owned()
}

/// Writes the scripts of the session into the exchange: the guest reads
/// them from there, the waiter runs them.
fn write_scripts(machine: &Machine) -> Result<()> {
    for (nom, contenu) in [
        ("sonde.sh", script_probe()),
        ("repos.sh", script_rest()),
        ("charge.sh", script_charge()),
        ("frames.sh", script_frames()),
        ("guette.sh", script_waiter()),
    ] {
        fs::write(machine.exchange().join(nom), contenu)
            .with_context(|| format!("écriture de {nom}"))?;
    }
    Ok(())
}

/// Orders the waiter to run one script, and waits for the marker of the
/// run: `fin` when the script is over, `vu` when the script only says it
/// waits — the frames counter, which starts on the go of the host.
fn order(
    machine: &Machine,
    script: &str,
    argument: &str,
    sortie: &str,
    jalon: &str,
    patience: Duration,
) -> Result<()> {
    let _ = fs::remove_file(machine.exchange().join(format!("{sortie}.{jalon}")));
    let _ = fs::remove_file(machine.exchange().join(format!("{sortie}.json")));
    fs::write(
        machine.exchange().join("ordre"),
        format!("{script}.sh {argument} {sortie}\n"),
    )
    .context("écriture de l'ordre")?;
    wait_for_marker(machine, sortie, jalon, patience).map_err(|erreur| {
        anyhow::anyhow!(
            "{erreur:#}\nscript {script} :\n{}",
            fs::read_to_string(machine.exchange().join(format!("{sortie}.journal")))
                .unwrap_or_default()
        )
    })
}

/// The six numbers of one compositor, each with its samples, and what the
/// session said of itself.
#[derive(Default)]
struct Cote {
    /// Time of one frame under the load, in ms: the median of the
    /// intervals the counter client saw, one sample per third of its
    /// window.
    temps_image: Vec<f64>,
    /// Frames lost under the load: the intervals over one and a half
    /// period, counted per third of the counter's window.
    images_perdues: Vec<f64>,
    /// Keystroke to screen, in ms — an upper bound, QMP's granularity.
    latence: Vec<f64>,
    /// Processor at rest, in % of one processor.
    cpu_repos: Vec<f64>,
    /// Memory of the compositor at rest: PSS, in kB.
    memoire: Vec<f64>,
    /// From the spawn of QEMU to the first image, in ms.
    boot: Vec<f64>,
    /// The same processor and memory numbers, under the charge.
    cpu_charge: Vec<f64>,
    memoire_charge: Vec<f64>,
    /// Kinesis's own counter of frames per second under the load, when it
    /// answers: the corroboration of the counter client.
    images_ipc: Option<f64>,
    /// True when the counter of frames stayed frozen over the rest
    /// measures: nothing rendered at rest (QUA-1). Kinesis only.
    gele_au_repos: Option<bool>,
    /// The desktop shell answered the sonde.
    bureau: bool,
}

/// `cargo xtask measure`: the whole campaign, Hyprland then Kinesis, and
/// the report.
pub fn run(racine: &Path) -> Result<()> {
    ensure!(
        Machine::available(),
        "il faut QEMU et l'accès à /dev/kvm pour la machine des mesures"
    );
    ensure!(
        Path::new("/usr/bin/Hyprland").exists(),
        "il faut Hyprland installé : la machine des mesures le lance comme session"
    );
    compile_compteur(racine)?;
    println!("mesures : Hyprland d'abord, Kinesis ensuite, la même machine pour les deux.");
    let hyprland = campaign(racine, Cible::Hyprland)?;
    let kinesis = campaign(racine, Cible::Kinesis)?;
    let fichier = report(racine, &hyprland, &kinesis)?;
    println!("mesures : {} écrit.", fichier.display());
    Ok(())
}

/// Builds the counter client of the bench: it runs inside the machine,
/// read from the guest's `/kinesis` — the target/debug the machine mounts.
fn compile_compteur(racine: &Path) -> Result<()> {
    let statut = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "-p", "kinesis-banc"])
        .current_dir(racine)
        .status()
        .context("cargo build du compteur")?;
    ensure!(statut.success(), "la compilation du compteur a échoué");
    Ok(())
}

/// One compositor's whole campaign: the boots, then the live session.
fn campaign(racine: &Path, cible: Cible) -> Result<Cote> {
    println!("mesures : {cible} — les démarrages (échauffement, puis trois échantillons)…");
    let mut cote = Cote::default();
    for tour in 0..=ECHANTILLONS {
        let ms = boot(racine, cible)?;
        if tour == 0 {
            println!("  échauffement : {} s", one_decimal(ms / 1000.0));
        } else {
            println!("  démarrage {tour} : {} s", one_decimal(ms / 1000.0));
            cote.boot.push(ms);
        }
    }
    println!("mesures : {cible} — la session (latence, repos, charge, images)…");
    session(racine, cible, &mut cote).with_context(|| format!("séance de {cible}"))?;
    Ok(cote)
}

/// One boot of the machine with this compositor as its session: the time
/// from the spawn of QEMU to the first image on the screen. The machine
/// is killed as soon as the image is seen.
fn boot(racine: &Path, cible: Cible) -> Result<f64> {
    let machine = Machine::launch_with_memory(racine, &cible.arguments(), MATERIEL, "8G")?;
    if let Cible::Hyprland = cible {
        // The machine already copied the arguments; Hyprland's own file
        // has to be there before systemd starts it — the exchange is
        // live, writing now is early enough.
        fs::write(
            machine.exchange().join("hyprland.lua"),
            hyprland_configuration(),
        )
        .context("écriture de la configuration d'Hyprland")?;
    }
    let vue = first_image(&machine, PATIENCE_BOOT);
    let journal = machine.console_log();
    drop(machine);
    let Some(duree) = vue else {
        bail!("aucune première image au démarrage :\n{journal}");
    };
    Ok(duree.as_millis() as f64)
}

/// The live session of one compositor: the same gestures in the same
/// order as the other compositor's, the numbers coming out of them.
fn session(racine: &Path, cible: Cible, cote: &mut Cote) -> Result<()> {
    let machine = Machine::launch_with_memory(racine, &cible.arguments(), MATERIEL, "8G")?;
    let resultat = drive_session(&machine, cible, cote);
    let journal = machine.console_log();
    drop(machine);
    resultat.map_err(|erreur| anyhow::anyhow!("{erreur:#}\n\njournal de la machine :\n{journal}"))
}

/// The session phase itself, the machine still open.
fn drive_session(machine: &Machine, cible: Cible, cote: &mut Cote) -> Result<()> {
    write_config(machine, cible)?;
    wait_for_session(machine, cible)?;
    thread::sleep(STABILISATION);
    write_scripts(machine)?;

    // The rescue console hosts the waiter: one short typing, said again
    // until its marker comes, and every measure of the session goes
    // through the exchange from there on.
    switch_console(machine, "f2")?;
    launch_script(machine, "guette", "", "guette", "vu", PATIENCE_SCRIPT)?;
    switch_console(machine, "f1")?;
    wait_for_screen(machine)?;
    thread::sleep(STABILISATION);

    // What the session offers, said by itself.
    order(
        machine,
        "sonde",
        cible.processus(),
        "sonde",
        "fin",
        PATIENCE_SCRIPT,
    )?;
    cote.bureau = read_probe(machine, cible)?;

    // The first keystroke, on the terminal opened at startup.
    cote.latence = latencies(machine)?;

    // At rest: the processor, the memory, and nothing moving.
    let avant = image_counter(machine, cible)?;
    order(
        machine,
        "repos",
        cible.processus(),
        "repos",
        "fin",
        PATIENCE_SCRIPT,
    )?;
    let repos = read_samples(machine, "repos")?;
    let apres = image_counter(machine, cible)?;
    cote.cpu_repos = repos.0;
    cote.memoire = repos.1;
    cote.gele_au_repos = apres.zip(avant).map(|(apres, avant)| apres == avant);

    // The charge of QUA-1: twenty windows, then the numbers under it.
    order(
        machine,
        "charge",
        cible.processus(),
        "charge",
        "fin",
        PATIENCE_CHARGE,
    )?;
    wait_for_charge(machine, cible)?;
    thread::sleep(STABILISATION);
    order(
        machine,
        "repos",
        cible.processus(),
        "charge",
        "fin",
        PATIENCE_SCRIPT,
    )?;
    let charge = read_samples(machine, "charge")?;
    cote.cpu_charge = charge.0;
    cote.memoire_charge = charge.1;

    // The frames under the load, and Kinesis's own counter along.
    let (perdues, temps_image, ipc) = frames(machine, cible)?;
    cote.images_perdues = perdues;
    cote.temps_image = temps_image;
    cote.images_ipc = ipc;
    Ok(())
}

/// Writes the configuration of the session into the exchange: Hyprland's
/// Lua file, or Kinesis's delivered one without animations — the machine
/// already copied the delivered file; ours replaces it before the session
/// reads it, which systemd leaves it the time to do.
fn write_config(machine: &Machine, cible: Cible) -> Result<()> {
    match cible {
        Cible::Hyprland => fs::write(
            machine.exchange().join("hyprland.lua"),
            hyprland_configuration(),
        ),
        Cible::Kinesis => {
            let racine = crate::bac::workspace_root();
            fs::write(
                machine.exchange().join("kinesis.lua"),
                kinesis_configuration(&racine)?,
            )
        }
    }
    .context("écriture de la configuration de la session")
}

/// Waits for the session to be up: Kinesis says so through the machine's
/// relay — the relay answers an explicit error while it comes up, ask
/// again —, and both compositors say it with their first image.
fn wait_for_session(machine: &Machine, cible: Cible) -> Result<()> {
    if let Cible::Kinesis = cible {
        let limite = Instant::now() + PATIENCE_SESSION;
        loop {
            ensure!(
                Instant::now() < limite,
                "Kinesis ne répond pas :\n{}",
                machine.console_log()
            );
            match machine.request(&Demande::Etat) {
                Ok(Reponse::Etat(_)) => break,
                _ => thread::sleep(Duration::from_millis(500)),
            }
        }
    }
    ensure!(
        first_image(machine, PATIENCE_SESSION).is_some(),
        "aucune première image dans la session :\n{}",
        machine.console_log()
    );
    Ok(())
}

/// Polls the machine's screen until it shows its first image: enough lit
/// pixels on a capture. The age of that moment, from the spawn of QEMU.
fn first_image(machine: &Machine, patience: Duration) -> Option<Duration> {
    let limite = Instant::now() + patience;
    while Instant::now() < limite {
        if screen_is_lit(machine).is_ok() {
            return Some(machine.spawn_instant().elapsed());
        }
        thread::sleep(PAS);
    }
    None
}

/// One look at the screen: it is at the mode of the session, and it
/// carries enough lit pixels to be an image. The boot's own console
/// speaks at 640×480: it is not an image of the session.
fn screen_is_lit(machine: &Machine) -> Result<()> {
    let fichier = machine.exchange().join("ecran.ppm");
    machine.screenshot_ppm(&fichier)?;
    let contenu = fs::read(&fichier).unwrap_or_default();
    let _ = fs::remove_file(&fichier);
    let (largeur, hauteur, pixels) = pixels_ppm(&contenu).context("capture illisible")?;
    ensure!(
        (largeur, hauteur) == ECRAN,
        "l'écran n'est pas au mode de la session"
    );
    ensure!(
        lit_pixels(pixels) >= PREMIERE_IMAGE,
        "l'écran est encore éteint"
    );
    Ok(())
}

/// Waits for the session to hold the screen again, after the rescue
/// console took it.
fn wait_for_screen(machine: &Machine) -> Result<()> {
    let limite = Instant::now() + Duration::from_secs(15);
    loop {
        ensure!(
            Instant::now() < limite,
            "l'écran ne revient pas :\n{}",
            machine.console_log()
        );
        if screen_is_lit(machine).is_ok() {
            return Ok(());
        }
        thread::sleep(PAS);
    }
}

/// The screen of the machine, as raw RGB: the PPM QEMU writes for the
/// tight polls, decoded without ceremony.
fn capture(machine: &Machine) -> Result<Vec<u8>> {
    let fichier = machine.exchange().join("ecran.ppm");
    machine.screenshot_ppm(&fichier)?;
    let contenu = fs::read(&fichier).unwrap_or_default();
    let _ = fs::remove_file(&fichier);
    pixels_ppm(&contenu)
        .map(|(_, _, pixels)| pixels.to_vec())
        .context("capture illisible")
}

/// The pixels of a PPM capture, with the dimensions it was written at:
/// the header the writer puts there — P6, a line of dimensions, a line of
/// depth — then three bytes a pixel.
fn pixels_ppm(fichier: &[u8]) -> Option<(usize, usize, &[u8])> {
    let mut lignes = fichier.splitn(4, |&octet| octet == b'\n');
    if lignes.next()? != b"P6" {
        return None;
    }
    let dimensions = std::str::from_utf8(lignes.next()?).ok()?;
    let (largeur, hauteur) = dimensions.split_once(' ')?;
    let (largeur, hauteur) = (
        largeur.parse::<usize>().ok()?,
        hauteur.parse::<usize>().ok()?,
    );
    if std::str::from_utf8(lignes.next()?).ok()? != "255" {
        return None;
    }
    let pixels = lignes.next()?;
    (pixels.len() == largeur * hauteur * 3).then_some((largeur, hauteur, pixels))
}

/// How many pixels of the capture carry light.
fn lit_pixels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|point| point.iter().any(|&valeur| valeur > ALLUME))
        .count()
}

/// How many pixels differ between two captures, past the noise of the
/// capture itself.
fn pixel_differences(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return usize::MAX;
    }
    a.as_chunks::<3>()
        .0
        .iter()
        .zip(b.as_chunks::<3>().0)
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// Waits until two captures in a row show the same thing: nothing on the
/// screen draws by itself, a measure may start.
fn wait_for_calm(machine: &Machine) -> Result<()> {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        ensure!(Instant::now() < limite, "l'écran ne se calme pas");
        let avant = capture(machine)?;
        thread::sleep(CALME);
        if pixel_differences(&avant, &capture(machine)?) == 0 {
            return Ok(());
        }
    }
}

/// The time from a keystroke to its echo on the screen, three samples:
/// the keystroke is played by QEMU, the screen is watched by captures in
/// a row, and the first changed one dates the echo. Each capture costs
/// its own writing: the number is an upper bound, the same bound for both
/// compositors.
fn latencies(machine: &Machine) -> Result<Vec<f64>> {
    // A lit and calm screen does not say that the shell reads yet, on a busy
    // machine: an unmeasured keystroke first, again until it echoes.
    let limite = Instant::now() + PATIENCE_FRAPPE;
    while echo(machine)?.is_none() {
        ensure!(
            Instant::now() < limite,
            "le terminal ne lit pas le clavier après {} s",
            PATIENCE_FRAPPE.as_secs()
        );
    }
    let mut samples = Vec::new();
    for _ in 0..ECHANTILLONS {
        let duree = echo(machine)?.context("la frappe n'est pas arrivée à l'écran")?;
        samples.push(duree.as_millis() as f64);
    }
    Ok(samples)
}

/// One keystroke, and the time its echo took; nothing after three seconds.
fn echo(machine: &Machine) -> Result<Option<Duration>> {
    wait_for_calm(machine)?;
    let reference = capture(machine)?;
    let depart = Instant::now();
    machine.press_key("a", true)?;
    machine.press_key("a", false)?;
    while depart.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(10));
        if pixel_differences(&reference, &capture(machine)?) > FRAPPE_VUE {
            return Ok(Some(depart.elapsed()));
        }
    }
    Ok(None)
}

/// Switches the machine to another console, with ctrl + alt + key.
fn switch_console(machine: &Machine, touche: &str) -> Result<()> {
    for (nom, enfoncee) in [
        ("ctrl", true),
        ("alt", true),
        (touche, true),
        (touche, false),
        ("alt", false),
        ("ctrl", false),
    ] {
        machine.press_key(nom, enfoncee)?;
    }
    Ok(())
}

/// Types a line on the machine's keyboard: the active console reads it.
/// QEMU's key codes are lowercase: a capital is shift + its letter.
fn type_text(machine: &Machine, texte: &str) -> Result<()> {
    for lettre in texte.chars() {
        let (nom, maj) = match lettre {
            ' ' => ("spc".to_owned(), false),
            '/' => ("slash".to_owned(), false),
            '\n' => ("ret".to_owned(), false),
            '>' => ("dot".to_owned(), true),
            '.' => ("dot".to_owned(), false),
            '-' => ("minus".to_owned(), false),
            lettre if lettre.is_ascii_uppercase() => {
                (lettre.to_ascii_lowercase().to_string(), true)
            }
            lettre if lettre.is_ascii_alphanumeric() => (lettre.to_string(), false),
            autre => bail!("caractère non prévu : {autre}"),
        };
        for enfoncee in [true, false] {
            if maj {
                machine.press_key("shift", enfoncee)?;
            }
            machine.press_key(&nom, enfoncee)?;
        }
    }
    Ok(())
}

/// Runs one script of the exchange on the rescue console, detached, and
/// waits for the marker it leaves. The typing may be swallowed whole on a
/// console visited for the first time: the command is said again until
/// the marker comes, and a script that already runs quits at once.
fn launch_script(
    machine: &Machine,
    script: &str,
    argument: &str,
    sortie: &str,
    jalon: &str,
    patience: Duration,
) -> Result<()> {
    let _ = fs::remove_file(machine.exchange().join(format!("{sortie}.{jalon}")));
    let commande = format!(
        "setsid -f bash /echange/{script}.sh {argument} {sortie} > /echange/{sortie}.json \
         2> /echange/{sortie}.journal\n"
    );
    let jalon_fichier = machine.exchange().join(format!("{sortie}.{jalon}"));
    let limite = Instant::now() + patience;
    while !jalon_fichier.exists() {
        ensure!(
            Instant::now() < limite,
            "le script {script} ne répond pas :\n{}",
            fs::read_to_string(machine.exchange().join(format!("{sortie}.journal")))
                .unwrap_or_default()
        );
        type_text(machine, &commande)?;
        thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

/// Waits for a marker file the guest leaves.
fn wait_for_marker(machine: &Machine, sortie: &str, jalon: &str, patience: Duration) -> Result<()> {
    let fichier = machine.exchange().join(format!("{sortie}.{jalon}"));
    let limite = Instant::now() + patience;
    while !fichier.exists() {
        ensure!(Instant::now() < limite, "le script {sortie} ne finit pas");
        thread::sleep(PAS);
    }
    Ok(())
}

/// What the sonde said: the compositor process runs, the session has a
/// Wayland socket, and the desktop shell is there or not.
fn read_probe(machine: &Machine, cible: Cible) -> Result<bool> {
    let texte = fs::read_to_string(machine.exchange().join("sonde.json"))?;
    let sonde: Value = serde_json::from_str(&texte).with_context(|| format!("sonde : {texte}"))?;
    ensure!(
        sonde["pid"].as_str().is_some_and(|pid| !pid.is_empty()),
        "le processus de {cible} ne court pas : {texte}"
    );
    ensure!(
        sonde["wayland"].as_str().is_some_and(|wd| !wd.is_empty()),
        "aucun socket Wayland dans la session : {texte}"
    );
    Ok(sonde["bureau"].as_str().is_some_and(|pid| !pid.is_empty()))
}

/// The cpu and memory lines the guest script wrote: three windows of
/// ticks over two seconds — half a tick is one % of one processor — and
/// three readings of RSS and PSS.
fn read_samples(machine: &Machine, sortie: &str) -> Result<(Vec<f64>, Vec<f64>)> {
    let texte = fs::read_to_string(machine.exchange().join(format!("{sortie}.json")))?;
    let mut cpu = Vec::new();
    let mut memoire = Vec::new();
    for ligne in texte.lines() {
        if let Some(ticks) = ligne.strip_prefix("cpu ") {
            let ticks: f64 = ticks.trim().parse().with_context(|| ligne.to_string())?;
            cpu.push(ticks * 0.5);
        } else if let Some(reste) = ligne.strip_prefix("mem ") {
            let pss: f64 = reste
                .split_whitespace()
                .nth(1)
                .context("PSS absent de la ligne mem")?
                .parse()
                .with_context(|| ligne.to_string())?;
            memoire.push(pss);
        }
    }
    ensure!(
        cpu.len() == ECHANTILLONS && memoire.len() == ECHANTILLONS,
        "{sortie} incomplet : {texte}"
    );
    Ok((cpu, memoire))
}

/// Kinesis's own counter of frames, through the machine's relay: none for
/// Hyprland, whose IPC says nothing of frames.
fn image_counter(machine: &Machine, cible: Cible) -> Result<Option<u64>> {
    if let Cible::Kinesis = cible {
        match machine.request(&Demande::Etat)? {
            Reponse::Etat(etat) => Ok(Some(etat.images)),
            Reponse::Erreur(erreur) => bail!("Kinesis ne répond pas : {erreur}"),
            _ => bail!("état attendu du pilotage"),
        }
    } else {
        Ok(None)
    }
}

/// Waits for the charge to be open: Kinesis counts through the relay,
/// Hyprland counted itself in the charge script.
fn wait_for_charge(machine: &Machine, cible: Cible) -> Result<()> {
    match cible {
        Cible::Kinesis => {
            let limite = Instant::now() + PATIENCE_SCRIPT;
            loop {
                ensure!(
                    Instant::now() < limite,
                    "la charge n'arrive pas :\n{}",
                    machine.console_log()
                );
                if let Ok(Reponse::Etat(etat)) = machine.request(&Demande::Etat)
                    && etat.fenetres.len() > CHARGE
                {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(300));
            }
        }
        Cible::Hyprland => {
            let texte = fs::read_to_string(machine.exchange().join("charge.json"))?;
            let compte = texte
                .lines()
                .find_map(|ligne| ligne.strip_prefix("compte ")?.trim().parse::<usize>().ok())
                .context("la charge n'a pas compté ses fenêtres")?;
            ensure!(
                compte > CHARGE,
                "la charge est incomplète : {compte} fenêtres kitty"
            );
            Ok(())
        }
    }
}

/// The frames under the load: the counter client of the bench runs in the
/// session, the host plays the load, the counter's file comes back with
/// the gaps it saw. Three thirds of its window, three samples.
/// Kinesis's own counter runs along, for corroboration.
fn frames(machine: &Machine, cible: Cible) -> Result<(Vec<f64>, Vec<f64>, Option<f64>)> {
    let avant = image_counter(machine, cible)?;
    order(machine, "frames", "-", "frames", "vu", PATIENCE_SCRIPT)?;
    thread::sleep(STABILISATION);
    // The counter waits for the go: the session holds the screen, the
    // load begins as soon as it starts.
    fs::write(machine.exchange().join("frames.go"), "go")?;
    play_load(machine, DUREE_CHARGE)?;
    wait_for_marker(machine, "frames", "fin", PATIENCE_SCRIPT)?;
    let texte = fs::read_to_string(machine.exchange().join("frames.json"))?;
    let compte: Value =
        serde_json::from_str(&texte).with_context(|| format!("compteur : {texte}"))?;
    let apres = image_counter(machine, cible)?;
    let ipc = match (avant, apres) {
        (Some(avant), Some(apres)) => {
            Some(apres.saturating_sub(avant) as f64 / FENETRE_IMAGES.as_secs_f64())
        }
        _ => None,
    };
    let ecarts: Vec<f64> = compte["ecarts_ms"]
        .as_array()
        .context("le compteur n'a rien dit d'utilisable")?
        .iter()
        .filter_map(Value::as_u64)
        .map(|ms| ms as f64)
        .collect();
    // Three windows on the timeline of the gaps: each is one sample.
    let tiers = FENETRE_IMAGES.as_secs_f64() / ECHANTILLONS as f64;
    let mut fenetres: Vec<Vec<f64>> = vec![Vec::new(); ECHANTILLONS];
    let mut instant = 0.0;
    for ecart in &ecarts {
        let rang = ((instant / 1000.0) / tiers) as usize;
        if rang < ECHANTILLONS {
            fenetres[rang].push(*ecart);
        }
        instant += ecart;
    }
    for (rang, fenetre) in fenetres.iter().enumerate() {
        ensure!(
            !fenetre.is_empty(),
            "aucune image dans la fenêtre {rang} du compteur : {}",
            texte
        );
    }
    let temps_image = fenetres.iter().map(|fenetre| median(fenetre)).collect();
    let perdues = fenetres
        .iter()
        .map(|fenetre| {
            fenetre
                .iter()
                .filter(|&&ecart| ecart > IMAGE_PERDUE as f64)
                .count() as f64
        })
        .collect();
    Ok((perdues, temps_image, ipc))
}

/// The scripted load: the twenty windows of the charge moved in a loop,
/// by the same gestures for the two compositors — the modifiers held, the
/// button taken on a window, the mouse carrying it, the button let go,
/// and on to the next. Each drag floats the window, carries it, and the
/// release tiles it back where it lands: the whole screen redraws, and
/// the layout churns, the way the load of QUA-1 wants.
fn play_load(machine: &Machine, duree: Duration) -> Result<()> {
    let fin = Instant::now() + duree;
    let mut rang = 0usize;
    while Instant::now() < fin {
        let depart = grab_point(rang);
        let arrivee = drop_point(rang);
        for (nom, enfoncee) in [("shift", true), ("alt", true)] {
            machine.press_key(nom, enfoncee)?;
        }
        thread::sleep(Duration::from_millis(120));
        machine.move_mouse(depart.0, depart.1)?;
        thread::sleep(Duration::from_millis(60));
        machine.press_button(true)?;
        thread::sleep(Duration::from_millis(80));
        for etape in 1..=ETAPES_DE_DRAG {
            let part = etape as f64 / ETAPES_DE_DRAG as f64;
            machine.move_mouse(
                depart.0 + (arrivee.0 - depart.0) * part,
                depart.1 + (arrivee.1 - depart.1) * part,
            )?;
        }
        machine.press_button(false)?;
        thread::sleep(Duration::from_millis(80));
        for (nom, enfoncee) in [("alt", false), ("shift", false)] {
            machine.press_key(nom, enfoncee)?;
        }
        thread::sleep(Duration::from_millis(120));
        rang += 1;
    }
    Ok(())
}

/// Where the drags start: a grid over the middle of the screen, the
/// points landing on the windows of the charge, whatever the tiling.
fn grab_point(rang: usize) -> (f64, f64) {
    (
        0.22 + 0.13 * (rang % 4) as f64,
        0.18 + 0.15 * ((rang / 4) % 5) as f64,
    )
}

/// Where the drag puts the window: a step aside, still on the screen.
fn drop_point(rang: usize) -> (f64, f64) {
    let (x, y) = grab_point(rang);
    ((x + 0.10).min(0.85), (y + 0.08).min(0.82))
}

/// The median of the samples: the result of one figure.
fn median(valeurs: &[f64]) -> f64 {
    let mut valeurs: Vec<f64> = valeurs.to_vec();
    valeurs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    match valeurs.len() {
        0 => 0.0,
        n if n % 2 == 1 => valeurs[n / 2],
        n => (valeurs[n / 2 - 1] + valeurs[n / 2]) / 2.0,
    }
}

/// One decimal, for the tables.
fn one_decimal(valeur: f64) -> String {
    format!("{valeur:.1}")
}

/// The verdict on one figure: Kinesis against Hyprland, both figures
/// lower-is-better, equal within the tolerance.
fn verdict(hyprland: f64, kinesis: f64, tolerance: f64) -> &'static str {
    if hyprland <= 0.0 {
        return if kinesis <= 0.0 {
            "égal"
        } else {
            "Kinesis perd"
        };
    }
    let report = kinesis / hyprland;
    if report < 1.0 - tolerance {
        "Kinesis bat"
    } else if report <= 1.0 + tolerance {
        "égal"
    } else {
        "Kinesis perd"
    }
}

/// The date and time of now, in UTC: no dependency, only calendar
/// arithmetic from the Unix epoch (1970-01-01).
fn now_utc() -> String {
    let ecoule = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duree| duree.as_secs())
        .unwrap_or(0);
    let (jours, reste) = (ecoule / 86_400, ecoule % 86_400);
    let (annee, mois, jour) = civil_date(jours);
    format!(
        "{annee:04}-{mois:02}-{jour:02} {:02}:{:02}:{:02} UTC",
        reste / 3600,
        reste % 3600 / 60,
        reste % 60,
    )
}

/// The civil date of this many days since the epoch.
fn civil_date(mut jours: u64) -> (u64, u64, u64) {
    let mut annee = 1970u64;
    loop {
        let duree = if leap_year(annee) { 366 } else { 365 };
        if jours < duree {
            break;
        }
        jours -= duree;
        annee += 1;
    }
    let longueurs = [
        31,
        if leap_year(annee) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mois = 0;
    while jours >= longueurs[mois] {
        jours -= longueurs[mois];
        mois += 1;
    }
    (annee, mois as u64 + 1, jours + 1)
}

fn leap_year(annee: u64) -> bool {
    annee.is_multiple_of(4) && !annee.is_multiple_of(100) || annee.is_multiple_of(400)
}

/// The version of Hyprland the machine runs — the same binary as the
/// host's `/usr`, which the machine reads.
fn hyprland_version() -> String {
    Command::new("Hyprland")
        .arg("--version")
        .output()
        .ok()
        .and_then(|sortie| String::from_utf8(sortie.stdout).ok())
        .and_then(|texte| texte.lines().next().map(str::to_owned))
        .unwrap_or_else(|| "Hyprland".to_owned())
}

/// The report: the method and the results together, dated, in
/// `docs/mesures.md`, the whole file written at each run.
fn report(racine: &Path, hyprland: &Cote, kinesis: &Cote) -> Result<std::path::PathBuf> {
    let tableau = table_of_figures(hyprland, kinesis);
    let texte = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n",
        header(hyprland, kinesis),
        machine_gap(),
        method(),
        tableau,
        details(hyprland, kinesis),
        notes(hyprland, kinesis)
    );
    let fichier = racine.join("docs/mesures.md");
    fs::write(&fichier, texte).context("écriture de docs/mesures.md")?;
    println!("\n{tableau}");
    Ok(fichier)
}

/// Who is measured, where, and in what order.
fn header(hyprland: &Cote, kinesis: &Cote) -> String {
    let version = hyprland_version();
    format!(
        "# Mesures de référence (P5)\n\
         \n\
         Mesuré le {}, par `cargo xtask measure` — rejouable à l'identique : la\n\
         commande réécrit ce fichier entier.\n\
         \n\
         La machine d'essai : QEMU q35 sur KVM, quatre processeurs du poste, 2 Gio,\n\
         carte `virtio-gpu` 1280×800@60, noyau du poste, programmes lus dans son\n\
         `/usr`. {version} et Kinesis {}, chacun session complète de la même\n\
         machine, tour à tour, dans le même ordre — Hyprland d'abord, Kinesis\n\
         ensuite —, même terminal au démarrage (`{TERMINAL}`), même bureau\n\
         (`{BUREAU}`, hyprdesk isolé : {} côté Hyprland, {} côté Kinesis), même\n\
         charge.\n",
        now_utc(),
        KINESIS_VERSION,
        presence(hyprland.bureau),
        presence(kinesis.bureau),
    )
}

/// The version of Kinesis in the machine: the workspace builds it, and
/// the workspace carries one version for all its crates.
const KINESIS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the virtual card does to the absolute values, said up front.
fn machine_gap() -> String {
    "\
     ## L'écart de la machine\n\
     \n\
     La carte de la machine est virtuelle : le rendu passe par llvmpipe, au\n\
     processeur. Les valeurs absolues du GPU — temps d'image, images perdues,\n\
     latence — ne sont pas celles du métal (RTX 3070, nvidia-open 620). Ce qui\n\
     tient ici, c'est la comparaison relative des deux compositeurs dans le\n\
     même environnement, la même charge, les mêmes gestes. Les six chiffres du\n\
     métal se prendront sur la vraie carte, avec la même charge rejouée par le\n\
     même scénario : le 99e centile de QUA-1 (6,9 ms à 144 Hz) se mesure là.\n"
        .to_owned()
}

/// How each of the six figures is taken.
fn method() -> String {
    "\
     ## Méthode\n\
     \n\
     Un tour par compositeur, la même machine reconfigurée à l'identique, les\n\
     mêmes gestes dans le même ordre. Chaque chiffre se prend en trois\n\
     échantillons ; la médiane est le résultat. Deux secondes de stabilisation\n\
     précèdent chaque mesure.\n\
     \n\
     1. **Temps d'image.** Sous la charge (voir la charge, en bas), le client\n\
        compteur du banc (`compteur`, une fenêtre d'essai qui propose son image\n\
        à chaque image) note l'instant de chaque image que le compositeur lui\n\
        laisse, pendant 18 s. Le temps d'image est la médiane des intervalles\n\
        entre deux images ; la fenêtre du compteur se coupe en trois tranches\n\
        de 6 s, ce sont les trois échantillons. Hyprland n'a aucun compteur\n\
        d'images que son IPC dise ; le compteur client est l'instrument qui\n\
        mesure les deux compositeurs pareil. Côté Kinesis, son propre compteur\n\
        (l'état de l'IPC, champ `images`) corrobore sur la même fenêtre de\n\
        temps.\n\
     2. **Images perdues.** Les mêmes intervalles : tout écart de plus de\n\
        25 ms — une fois et demie la période du mode 60 Hz de la carte — est\n\
        une image perdue. Le chiffre est le nombre de ces écarts par fenêtre\n\
        de 6 s, en médiane.\n\
     3. **Latence entrée→affichage.** Une frappe jouée par QEMU (la lettre\n\
        `a` dans le terminal ouvert au démarrage), puis des captures d'écran\n\
        QMP en rafale jusqu'à ce que les pixels changent : la première capture\n\
        changée, moins l'instant de la frappe. Chaque capture coûte son\n\
        écriture : le chiffre est une borne haute, la même pour les deux\n\
        compositeurs — la granularité de QMP est l'écart écrit ici.\n\
     4. **Processeur au repos.** Dans l'invité : utime + stime de\n\
        `/proc/<pid>/stat`, trois fenêtres de 2 s, session rendue à l'écran,\n\
        une fenêtre kitty ouverte, rien qui bouge. En % d'un processeur.\n\
     5. **Mémoire.** Dans l'invité : RSS et PSS de `/proc/<pid>/smaps_rollup`\n\
        du processus du compositeur, trois échantillons à une seconde\n\
        d'intervalle, au repos. La mémoire sous charge va aux détails.\n\
     6. **Démarrage.** Un démarrage d'échauffement (le cache des pages du\n\
        `/usr` prêté se remplit), puis trois démarrages mesurés : de\n\
        l'ouverture de QEMU à la première image sur l'écran — la première\n\
        capture avec assez de pixels allumés. Hyprland garde son logo de\n\
        démarrage là où Kinesis dessine le contour de ses écrans : l'un comme\n\
        l'autre allume l'écran dès sa première image. La machine s'arrête dès\n\
        l'image vue.\n\
     \n\
     La charge : les vingt fenêtres kitty de QUA-1, ouvertes par l'interface\n\
     propre de chaque compositeur (`hyprctl` pour l'un, l'IPC pour l'autre,\n\
     même commande), puis déplacées en boucle par les mêmes gestes joués par\n\
     QEMU — maj + alt, bouton gauche pris sur une fenêtre, la souris la porte,\n\
     relâche, fenêtre suivante. Chaque drag la fait flotter, la pose, et la\n\
     remet en tuile là où elle tombe : tout l'écran redessine, le rangement se\n\
     remue. Hyprland tourne sans animations (la base de l'oracle), Kinesis avec\n\
     les siennes coupées d'une ligne ajoutée à sa configuration livrée : le\n\
     même dégât coûte la même composition.\n"
        .to_owned()
}

/// The table of the six figures, with the verdicts: printed on the
/// console and written in the report.
fn table_of_figures(hyprland: &Cote, kinesis: &Cote) -> String {
    let ligne = |nom: &str, h: f64, k: f64, tolerance: f64, echelle: f64, unite: &str| {
        format!(
            "| {nom} | {} {unite} | {} {unite} | {} |\n",
            one_decimal(h * echelle),
            one_decimal(k * echelle),
            verdict(h, k, tolerance)
        )
    };
    let temps_h = median(&hyprland.temps_image);
    let temps_k = median(&kinesis.temps_image);
    let perdues_h = median(&hyprland.images_perdues);
    let perdues_k = median(&kinesis.images_perdues);
    let latence_h = median(&hyprland.latence);
    let latence_k = median(&kinesis.latence);
    let cpu_h = median(&hyprland.cpu_repos);
    let cpu_k = median(&kinesis.cpu_repos);
    let memoire_h = median(&hyprland.memoire);
    let memoire_k = median(&kinesis.memoire);
    let demarrage_h = median(&hyprland.boot);
    let demarrage_k = median(&kinesis.boot);
    format!(
        "| Chiffre | Hyprland | Kinesis | Verdict |\n\
         |---|---:|---:|---|\n\
         {}{}{}{}{}{}\n\
         Le verdict : égal à la tolérance près (10 % ; 25 % pour la latence, dont\n\
         la granularité de QMP écrase la précision), « Kinesis bat » quand il\n\
         descend davantage, « Kinesis perd » sinon.\n",
        ligne(
            "temps d'image, sous charge",
            temps_h,
            temps_k,
            TOLERANCE,
            1.0,
            "ms"
        ),
        ligne(
            "images perdues, par fenêtre de 6 s",
            perdues_h,
            perdues_k,
            TOLERANCE,
            1.0,
            ""
        ),
        ligne(
            "latence frappe→écran, borne haute",
            latence_h,
            latence_k,
            TOLERANCE_LATENCE,
            1.0,
            "ms"
        ),
        ligne("CPU au repos", cpu_h, cpu_k, TOLERANCE, 1.0, "%"),
        ligne(
            "mémoire au repos, PSS",
            memoire_h,
            memoire_k,
            TOLERANCE,
            1.0 / 1024.0,
            "Mio"
        ),
        ligne(
            "démarrage, première image",
            demarrage_h,
            demarrage_k,
            TOLERANCE,
            1.0 / 1000.0,
            "s"
        ),
    )
}

/// The raw samples of every figure, in the order taken.
fn details(hyprland: &Cote, kinesis: &Cote) -> String {
    let ligne = |nom: &str, h: &[f64], k: &[f64], echelle: f64| {
        format!(
            "| {nom} | {} | {} |\n",
            samples(h, echelle),
            samples(k, echelle)
        )
    };
    let ipc_k = kinesis
        .images_ipc
        .map(|images| vec![images])
        .unwrap_or_default();
    format!(
        "## Détails\n\
         \n\
         Les trois échantillons de chaque chiffre, dans l'ordre pris :\n\
         \n\
         | | Hyprland | Kinesis |\n\
         |---|---|---|\n\
         {}{}{}{}{}{}{}{}{}\n",
        ligne(
            "temps d'image (ms)",
            &hyprland.temps_image,
            &kinesis.temps_image,
            1.0
        ),
        ligne(
            "images perdues (par fenêtre de 6 s)",
            &hyprland.images_perdues,
            &kinesis.images_perdues,
            1.0
        ),
        ligne("latence (ms)", &hyprland.latence, &kinesis.latence, 1.0),
        ligne(
            "CPU au repos (%)",
            &hyprland.cpu_repos,
            &kinesis.cpu_repos,
            1.0
        ),
        ligne(
            "mémoire au repos (ko)",
            &hyprland.memoire,
            &kinesis.memoire,
            1.0
        ),
        ligne(
            "CPU sous charge (%)",
            &hyprland.cpu_charge,
            &kinesis.cpu_charge,
            1.0
        ),
        ligne(
            "mémoire sous charge (ko)",
            &hyprland.memoire_charge,
            &kinesis.memoire_charge,
            1.0
        ),
        ligne("démarrage (s)", &hyprland.boot, &kinesis.boot, 1.0 / 1000.0),
        ligne("images de l'IPC de Kinesis (images/s)", &[], &ipc_k, 1.0),
    )
}

/// One line of samples, scaled, separated by slashes.
fn samples(valeurs: &[f64], echelle: f64) -> String {
    if valeurs.is_empty() {
        return "—".to_owned();
    }
    valeurs
        .iter()
        .map(|valeur| one_decimal(valeur * echelle))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// What the session said of itself, and what it means for the reading.
fn notes(hyprland: &Cote, kinesis: &Cote) -> String {
    format!(
        "- compteur d'images de Kinesis, sous la charge : {} — la corroboration\n\
         du compteur client.\n\
         - compteur d'images gelé au repos (QUA-1) : côté Kinesis {} ; côté\n\
         Hyprland, rien à lire.\n\
         - hyprdesk isolé : {} côté Hyprland, {} côté Kinesis. {}\n",
        kinesis
            .images_ipc
            .map_or("aucune image".to_owned(), |images| one_decimal(images)
                + " images/s"),
        frozen(kinesis.gele_au_repos),
        presence(hyprland.bureau),
        presence(kinesis.bureau),
        note_desktop(hyprland.bureau, kinesis.bureau),
    )
}

/// Presence of the desktop shell, said plainly.
fn presence(la: bool) -> &'static str {
    if la { "présent" } else { "absent" }
}

/// The counter of frames frozen at rest: said plainly, or admitted not
/// read.
fn frozen(gel: Option<bool>) -> String {
    match gel {
        Some(true) => "gelé".to_owned(),
        Some(false) => "NON gelé".to_owned(),
        None => "non mesuré".to_owned(),
    }
}

/// What the presence or the absence of the desktop shell on one side only
/// does to the comparison.
fn note_desktop(hyprland: bool, kinesis: bool) -> String {
    match (hyprland, kinesis) {
        (true, true) => "Il tourne dans les deux sessions : la charge du bureau\n\
                         pèse pareil des deux côtés."
            .to_owned(),
        (false, false) => "Il ne tourne dans aucune : les six chiffres comparent les\n\
                           compositeurs seuls. La section 1 le demande présent sur le\n\
                           métal — l'écart est écrit ici, et le tour du métal le\n\
                           gardera."
            .to_owned(),
        (h, k) => format!(
            "ÉCART : il tourne d'un seul côté (Hyprland : {}, Kinesis : {}). La\n\
             charge du bureau ne pèse pas pareil : les chiffres de ce tour-ci se\n\
             lisent avec ce biais.",
            presence(h),
            presence(k)
        ),
    }
}
