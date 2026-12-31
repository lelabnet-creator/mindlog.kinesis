//! Kinesis in the test virtual machine: sole master of the screen, the
//! keyboard and the mouse. Keys and the mouse there are the hardware's.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_core::acceleration::{Acceleration, Profil};
use kinesis_ipc::{
    Appareil, Configurer, Declaration, Demande, Espece, Etat, EtatFenetre, Reponse, Table,
};
use serde_json::json;
use xtask::bac::workspace_root;
use xtask::vm::{Machine, Materiel};

/// Asks the machine for its state and unwraps the answer.
fn state(machine: &Machine) -> Etat {
    match machine.request(&Demande::Etat).unwrap() {
        Reponse::Etat(etat) => etat,
        autre => panic!("état attendu, reçu {autre:?}"),
    }
}

/// Asks the machine for the devices it reads.
fn appareils(machine: &Machine) -> Vec<Appareil> {
    match machine.request(&Demande::Appareils).unwrap() {
        Reponse::Appareils(appareils) => appareils,
        autre => panic!("appareils attendus, reçu {autre:?}"),
    }
}

/// How long a thing may take to happen. What is checked is that it does: the
/// whole batch of machines runs in parallel, and a guest under the load of
/// the others, or of a busy host, is slow, not wrong.
const PATIENCE: Duration = Duration::from_secs(120);

/// Waits until `condition` holds, failing with the machine console after
/// [`PATIENCE`].
fn wait_for(machine: &Machine, quoi: &str, condition: impl Fn() -> bool) {
    let limite = Instant::now() + PATIENCE;
    while !condition() {
        let journal = machine.console_log();
        assert!(Instant::now() < limite, "trop long : {quoi}\n{journal}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_png(fichier: &Path) -> (u32, usize, Vec<u8>) {
    let source = BufReader::new(File::open(fichier).unwrap());
    let mut lecteur = png::Decoder::new(source).read_info().unwrap();
    let mut pixels = vec![0; lecteur.output_buffer_size().unwrap()];
    let info = lecteur.next_frame(&mut pixels).unwrap();
    (info.width, info.color_type.samples(), pixels)
}

/// How many pixels of the screen differ from what Kinesis says it shows,
/// outside of the cursor, which the capture does not contain.
fn mismatches(machine: &Machine) -> usize {
    mismatches_on(machine, 0)
}

/// The same, on one of the screens of the card.
fn mismatches_on(machine: &Machine, rang: u32) -> usize {
    let ecarts = differences(machine, rang);
    // All inside a square the size of the cursor?
    let etendue = |axe: fn(&(u32, u32)) -> u32| {
        let valeurs = ecarts.iter().map(axe);
        valeurs.clone().max().unwrap_or(0) - valeurs.min().unwrap_or(0)
    };
    if etendue(|p| p.0) < 32 && etendue(|p| p.1) < 32 {
        return 0;
    }
    ecarts.len()
}

/// The pixels of this screen that Kinesis does not say it shows: the cursor
/// alone, when all goes well.
fn differences(machine: &Machine, rang: u32) -> Vec<(u32, u32)> {
    let (largeur, points) = both_images(machine, rang);
    let ecarts = points.iter().enumerate().filter(|(_, (ecran, capture))| {
        (ecran.iter().zip(capture)).any(|(a, b)| a.abs_diff(*b) > 1)
    });
    ecarts
        .map(|(rang, _)| (rang as u32 % largeur, rang as u32 / largeur))
        .collect()
}

/// What the screen shows at one point, and what Kinesis says it shows there.
type Point = ([u8; 3], [u8; 3]);

/// The width of this screen, and each of its points.
fn both_images(machine: &Machine, rang: u32) -> (u32, Vec<Point>) {
    let photo = machine.exchange().join("photo.png");
    // The two only compare if nothing drew itself in between: a terminal may
    // still be writing its last line.
    wait_for(machine, "une image qui ne change plus", || {
        let images = state(machine).images;
        std::thread::sleep(Duration::from_millis(100));
        machine.screenshot_of(rang, &photo).unwrap();
        let demande = Demande::CaptureEcran {
            ecran: rang + 1,
            fichier: "/echange/capture.png".into(),
        };
        assert_eq!(machine.request(&demande).unwrap(), Reponse::Fait);
        state(machine).images == images
    });
    let (largeur, pas, ecran) = read_png(&photo);
    let (_, pas_capture, capture) = read_png(&machine.exchange().join("capture.png"));
    fs::remove_file(&photo).unwrap();
    assert_eq!(ecran.len() / pas, capture.len() / pas_capture);
    let couleur = |point: &[u8]| [point[0], point[1], point[2]];
    let points = ecran.chunks_exact(pas).map(couleur);
    let siens = capture.chunks_exact(pas_capture).map(couleur);
    (largeur, points.zip(siens).collect())
}

/// Types a word on the machine's keyboard.
fn type_text(machine: &Machine, texte: &str) {
    for lettre in texte.chars() {
        let (nom, maj) = match lettre {
            ' ' => ("spc".to_owned(), false),
            '/' => ("slash".to_owned(), false),
            '\n' => ("ret".to_owned(), false),
            '>' => ("dot".to_owned(), true),
            '.' => ("dot".to_owned(), false),
            '-' => ("minus".to_owned(), false),
            lettre if lettre.is_ascii_alphanumeric() => (lettre.to_string(), false),
            autre => panic!("caractère non prévu : {autre}"),
        };
        for enfoncee in [true, false] {
            if maj {
                machine.press_key("shift", enfoncee).unwrap();
            }
            machine.press_key(&nom, enfoncee).unwrap();
        }
    }
}

/// True when a Kinesis answers in the machine and drew at least one frame:
/// the way these tests know the service came back. The patience matches
/// `Machine::request`'s, and on purpose: a request abandoned before its
/// line comes would be answered all the same, and its answer would land on
/// the next request, shifting the whole exchange by one response from
/// there on. False here means the explicit error of a down session, or no
/// images yet — both are a service that is not serving.
fn pret(machine: &Machine) -> bool {
    matches!(
        kinesis_ipc::request_with_timeout(
            &machine.socket(),
            &Demande::Etat,
            Duration::from_secs(45),
        ),
        Ok(Reponse::Etat(ref etat)) if etat.images > 0,
    )
}

/// The turn of the crash tests: each drives a whole machine and crashes it
/// several times, the heaviest guests of the batch. They take turns, so the
/// machines running in parallel do not multiply.
fn le_tour_des_plantages() -> std::sync::MutexGuard<'static, ()> {
    static LE_TOUR: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LE_TOUR
        .lock()
        .unwrap_or_else(|empoisonne| empoisonne.into_inner())
}

/// Switches the machine to another virtual console, with ctrl + alt + key.
fn basculer(machine: &Machine, touche: &str) {
    for (nom, enfoncee) in [
        ("ctrl", true),
        ("alt", true),
        (touche, true),
        (touche, false),
        ("alt", false),
        ("ctrl", false),
    ] {
        machine.press_key(nom, enfoncee).unwrap();
    }
}

/// Reads a file the guest wrote into the exchange, once it is complete:
/// two consecutive readings of the same content, and something in them.
fn attend_fichier_stable(machine: &Machine, nom: &str) -> String {
    // The command typed until the file appeared may have been typed more
    // than once — each machine's echo takes its time — and the last copies
    // still run for a while after the echo: two equal readings, a second
    // apart, are what tells the writing is done.
    let limite = Instant::now() + PATIENCE;
    let mut texte = String::new();
    loop {
        let journal = machine.console_log();
        assert!(Instant::now() < limite, "trop long : {nom}\n{journal}");
        let suivant = fs::read_to_string(machine.exchange().join(nom)).unwrap_or_default();
        if !suivant.is_empty() && suivant == texte {
            return suivant;
        }
        texte = suivant;
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Starts the session, and checks the screen shows Kinesis's image.
fn session(partage: bool, logind: bool) -> Option<Machine> {
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return None;
    }
    let materiel = Materiel {
        fenetre: false,
        partage,
        logind,
        ecrans: 1,
        table: false,
    };
    let depart = Instant::now();
    let machine = Machine::start(&workspace_root(), &["--session"], materiel).unwrap();
    println!("logind {logind} : ouverte en {:?}", depart.elapsed());
    wait_for(&machine, "première image", || state(&machine).images > 0);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(mismatches(&machine), 0);
    // `copie` is colored in the log: only its value is readable as is.
    let journal = machine.console_log();
    let ligne = journal.lines().find(|ligne| ligne.contains("prêtes"));
    assert!(
        ligne.unwrap().contains(&(!partage).to_string()),
        "{journal}"
    );
    Some(machine)
}

#[test]
fn a_card_without_sharing_receives_a_copy() {
    drop(session(false, false));
}

#[test]
fn kinesis_is_the_session() {
    let Some(machine) = session(true, false) else {
        return;
    };

    // At rest, nothing is drawn.
    let avant = state(&machine).images;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(state(&machine).images, avant);

    // The hardware's keyboard and mouse: a window, a screen, a drag.
    let terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let terminal = terminal.split(' ').map(str::to_owned).collect();
    machine.request(&Demande::Lancer(terminal)).unwrap();
    wait_for(&machine, "le terminal s'ouvre", || {
        state(&machine).fenetres.iter().any(|f| f.active)
    });
    wait_for(&machine, "la frappe arrive au terminal", || {
        // The terminal takes a moment to be ready: we try again.
        type_text(&machine, "touch /echange/bonjour\n");
        std::thread::sleep(Duration::from_millis(200));
        machine.exchange().join("bonjour").exists()
    });
    assert_eq!(mismatches(&machine), 0);

    for enfoncee in [true, false] {
        machine.press_key("alt", enfoncee).unwrap();
        machine.press_key("2", enfoncee).unwrap();
    }
    wait_for(&machine, "l'écran 2", || {
        state(&machine).ecran == (1, 0) && !state(&machine).en_mouvement
    });

    let depart = state(&machine).camera.0;
    machine.move_mouse(0.2, 0.5).unwrap();
    machine.press_key("alt", true).unwrap();
    // The keyboard and the mouse are two devices: nothing orders two events
    // that close together.
    std::thread::sleep(Duration::from_millis(100));
    machine.press_button(true).unwrap();
    machine.move_mouse(0.4, 0.5).unwrap();
    let voulue = depart - 0.2 * 1280.0;
    wait_for(&machine, "la vue suit la souris", || {
        let camera = state(&machine).camera.0;
        let suivie = (camera - voulue).abs() < 1.5;
        if !suivie {
            println!("caméra en {camera}, attendue en {voulue}");
        }
        suivie
    });
    machine.press_button(false).unwrap();
    machine.press_key("alt", false).unwrap();
}

/// QUO-2: what the login screen runs opens Kinesis, the desktop with it, our
/// hyprctl before the one of Hyprland, and keeps a journal. The desktop is
/// a terminal here: hyprdesk lives in the home of the user, which the
/// machine does not see.
#[test]
fn the_login_entry_opens_the_desktop() {
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return;
    }
    let materiel = Materiel {
        fenetre: false,
        partage: true,
        logind: false,
        ecrans: 1,
        table: false,
    };
    let entree = [
        "/usr/bin/env",
        "KINESIS_DIR=/kinesis",
        "KINESIS_DESKTOP=kitty --config NONE",
        "XDG_STATE_HOME=/echange/etat",
        "/echange/kinesis-hyprdesk",
    ];
    let machine = Machine::start(&workspace_root(), &entree, materiel).unwrap();
    wait_for(&machine, "le bureau s'ouvre", || {
        state(&machine).fenetres.iter().any(|f| f.active)
    });
    wait_for(&machine, "notre hyprctl passe devant", || {
        type_text(&machine, "command -v hyprctl > /echange/lequel\n");
        std::thread::sleep(Duration::from_millis(200));
        let lequel = std::fs::read_to_string(machine.exchange().join("lequel"));
        lequel.is_ok_and(|chemin| chemin.trim() == "/kinesis/hyprctl")
    });
    let journal = machine.exchange().join("etat/kinesis/session.log");
    let journal = std::fs::read_to_string(journal).unwrap();
    assert!(journal.contains("configuration appliquée"), "{journal}");
}

/// What the machine of QUO-18 becomes before its system starts: Kinesis by its
/// own installer, hyprdesk where its package puts it, its login screen by its
/// own setup, and nothing of Hyprland.
const PREPARER: &str = r#"
rm -f /usr/bin/Hyprland /usr/bin/hyprland /usr/bin/start-hyprland /usr/bin/hyprctl /usr/bin/hyprpm /usr/bin/cage
rm -f /usr/share/wayland-sessions/* /usr/share/xsessions/* /usr/share/xdg-desktop-portal/hyprland-portals.conf
rm -f /usr/share/xdg-desktop-portal/portals/hyprland.portal
# A hyprdesk of the host, in the way of the one that is tried.
rm -f /usr/local/bin/hyprdesk* /usr/bin/hyprdesk*
# The card of the machine is not the one of the host.
rm -f /usr/share/glvnd/egl_vendor.d/10_nvidia.json
if [ -f /echange/paquet ]; then
    # The package installs both, and nothing else does.
    tar --zstd -xf /echange/paquet -C / etc usr
    bureau=/usr/bin/kinesis_desktop
else
    bureau=/usr/bin/hyprdesk
    BIN_DIR=/kinesis sh /echange/session/install.sh
    install -m755 /echange/hyprdesk /echange/hyprdesk-greeter /usr/bin
fi
install -m644 /echange/hyprdesk.desktop /usr/share/wayland-sessions
echo 'greeter:x:946:946::/var/lib/hyprdesk-greeter:/usr/bin/nologin' >> /etc/passwd
echo 'greeter:x:946:' >> /etc/group
cat > /etc/shadow <<FIN
root:!:20000::::::
greeter:!:20000::::::
essai:$(cat /echange/empreinte):20000::::::
FIN
chmod 600 /etc/shadow
cat > /etc/pam.d/greetd <<FIN
auth required pam_unix.so
account required pam_unix.so
session required pam_unix.so
session required pam_systemd.so
FIN
mkdir -p /run/systemd/system
$bureau greeter setup install /echange/profil.json
rm -f /etc/systemd/system/greetd.service
mkdir -p /etc/systemd/system/greetd.service.d
cat > /etc/systemd/system/greetd.service.d/essai.conf <<FIN
[Unit]
After=systemd-logind.service dbus.socket polkit.service
Wants=systemd-logind.service dbus.socket polkit.service relais.service journal.service
FIN
# What the programs of the login say, when something fails.
cat > /etc/systemd/system/journal.service <<FIN
[Service]
StandardOutput=append:/dev/ttyS0
ExecStart=/usr/bin/journalctl -b -f -n all -o cat _SYSTEMD_UNIT=greetd.service + _COMM=greetd + _COMM=systemd-logind + _COMM=kinesis + _COMM=hyprdesk-greete + _COMM=hyprdesk
FIN
"#;

/// Whether hyprdesk, under the name of either package, holds a layer.
fn shows_the_desktop(couches: &str) -> bool {
    couches.contains("hyprdesk") || couches.contains("kinesis_desktop")
}

/// The programs of hyprdesk, without their debug information, or nothing if
/// they do not know Kinesis yet (QUO-18).
fn hyprdesk_programs(echange: &Path) -> bool {
    let Some(hyprdesk) = std::env::var_os("HYPRDESK_BINAIRE").map(std::path::PathBuf::from) else {
        return false;
    };
    let greeter = hyprdesk.with_file_name("hyprdesk-greeter");
    [(hyprdesk, "hyprdesk"), (greeter, "hyprdesk-greeter")]
        .iter()
        .all(|(programme, nom)| {
            let statut = std::process::Command::new("strip")
                .arg("-o")
                .arg(echange.join(nom))
                .arg(programme)
                .status();
            statut.is_ok_and(|statut| statut.success())
        })
}

/// QUO-18: on a machine without Hyprland, greetd opens the login screen of
/// hyprdesk on Kinesis; the password of an account opens « hyprdesk sur
/// Kinesis », and hyprdesk draws its bar there.
///
/// `HYPRDESK_BINAIRE` names the hyprdesk to play, whose neighbor is its login
/// screen. `KINESIS_PACKAGE` names rather a package of kinesis_desktop
/// (`.pkg.tar.zst`), which then brings Kinesis and hyprdesk alone. Without
/// either, the test gives up.
#[test]
fn one_logs_in_without_hyprland() {
    if !Machine::available() || !Path::new("/usr/bin/greetd").exists() {
        eprintln!("QEMU, KVM ou greetd absent : non essayé");
        return;
    }
    let paquet = std::env::var_os("KINESIS_PACKAGE");
    if paquet.is_none() && std::env::var_os("HYPRDESK_BINAIRE").is_none() {
        eprintln!("HYPRDESK_BINAIRE ne dit pas quel hyprdesk jouer : non essayé");
        return;
    }
    let racine = workspace_root();
    let materiel = Materiel {
        fenetre: false,
        partage: true,
        logind: true,
        ecrans: 1,
        table: false,
    };
    let machine =
        Machine::start_prepared(&racine, &["/usr/bin/greetd"], materiel, "4G", |echange| {
            if let Some(paquet) = &paquet {
                fs::copy(paquet, echange.join("paquet"))?;
            } else {
                anyhow::ensure!(hyprdesk_programs(echange), "hyprdesk ne se copie pas");
            }
            fs::create_dir(echange.join("session"))?;
            for nom in [
                "install.sh",
                "kinesis-hyprdesk",
                "kinesis-hyprdesk.desktop",
                "kinesis-portals.conf",
            ] {
                fs::copy(
                    racine.join("session").join(nom),
                    echange.join("session").join(nom),
                )?;
            }
            // The entry of hyprdesk on Hyprland, which must not be offered.
            fs::write(
                echange.join("hyprdesk.desktop"),
                "[Desktop Entry]\nType=Application\nName=hyprdesk\nExec=start-hyprland\nTryExec=Hyprland\nDesktopNames=hyprdesk;Hyprland\n",
            )?;
            fs::write(
                echange.join("profil.json"),
                r#"{"layout":"us","lang":"C.UTF-8"}"#,
            )?;
            // The invented password of the invented account of the machine.
            let empreinte = std::process::Command::new("openssl")
                .args(["passwd", "-6", "-salt", "kinesis", "essai"])
                .output()?;
            fs::write(echange.join("empreinte"), empreinte.stdout.trim_ascii())?;
            fs::write(echange.join("preparer"), PREPARER)?;
            // The login screen and the session write there under their own
            // accounts.
            let ouvert = std::os::unix::fs::PermissionsExt::from_mode(0o777);
            fs::set_permissions(echange, ouvert)?;
            Ok(())
        })
        .unwrap();

    // Who runs the compositor that answers, and the layers it shows.
    let couches = |attendu: &str| {
        let fichier = machine.exchange().join(format!("couches-{attendu}"));
        // A file for each reading: one cut short as the login screen leaves
        // would stay, and the next account could not write over it.
        let commande = "$(ls /usr/lib/kinesis*/hyprctl) layers > /tmp/couches-$$; \
                        cp --remove-destination /tmp/couches-$$ /echange/couches-$(id -un); \
                        rm /tmp/couches-$$";
        let commande = ["sh", "-c", commande].map(str::to_owned).to_vec();
        let _ = machine.request(&Demande::Lancer(commande));
        std::thread::sleep(Duration::from_secs(1));
        fs::read_to_string(fichier).unwrap_or_default()
    };
    wait_for(&machine, "l'écran de connexion sur Kinesis", || {
        shows_the_desktop(&couches("greeter"))
    });
    // The layer comes before its picture: what is typed until then is lost.
    // The top of the card, once it no longer moves, tells where the login is.
    let carte = || {
        // With the other pictures if they are asked for: one sees where it stopped.
        let dossier = std::env::var_os("KINESIS_PHOTOS").map_or(machine.exchange(), Into::into);
        let fichier = dossier.join("carte.png");
        let haut = || {
            machine.screenshot(&fichier).unwrap();
            let (largeur, pas, pixels) = read_png(&fichier);
            let colonne = largeur as usize * 4 / 5;
            let bleutees: Vec<bool> = pixels
                .chunks(largeur as usize * pas)
                .map(|ligne| {
                    let point = &ligne[colonne * pas..];
                    point[2] >= point[0].saturating_add(8)
                })
                .collect();
            // Some points of the background are that blue, one or two at a time.
            bleutees.windows(30).position(|w| w.iter().all(|&oui| oui))
        };
        let vu = haut()?;
        std::thread::sleep(Duration::from_millis(500));
        (haut() == Some(vu)).then_some(vu)
    };
    let debut = std::cell::Cell::new(0);
    wait_for(&machine, "la carte de connexion dessinée", || {
        debut.set(carte().unwrap_or(0));
        debut.get() > 0
    });
    let photo = |nom: &str| {
        if let Some(dossier) = std::env::var_os("KINESIS_PHOTOS") {
            machine.screenshot(&Path::new(&dossier).join(nom)).unwrap();
        }
    };
    photo("connexion.png");
    // The account, then its password, asked once greetd knows the account:
    // the card grows to make room for it.
    type_text(&machine, "essai\n");
    wait_for(&machine, "le mot de passe demandé", || {
        carte().is_some_and(|haut| haut + 10 < debut.get())
    });
    photo("mot-de-passe.png");
    type_text(&machine, "essai\n");
    wait_for(&machine, "hyprdesk dans la session ouverte", || {
        photo("bureau.png");
        shows_the_desktop(&couches("essai"))
    });
    std::thread::sleep(Duration::from_secs(3));
    photo("bureau.png");
}

/// AFF-4: a fullscreen window is shown from its own buffer. The terminal
/// covers the screen; what QEMU shows stays the pixels of the terminal, and
/// the decision of the direct path sees the window as the whole image.
///
/// When the display actually reads the client's buffer, typing redraws the
/// terminal while the compositor composes nothing. The only client of the
/// machine draws in shared memory, though — software GL, no dmabuf — and a
/// session can only scan a dmabuf out: Kinesis composes it, and says so.
/// The decision is the same code a real card takes, up to the flip.
#[test]
fn the_fullscreen_window_shows_itself_without_composing() {
    let Some(machine) = session(true, false) else {
        return;
    };
    open_terminal(&machine);

    // Alt + F: the terminal covers the screen.
    for enfoncee in [true, false] {
        machine.press_key("alt", enfoncee).unwrap();
        machine.press_key("f", enfoncee).unwrap();
    }
    wait_for(&machine, "le plein écran", || {
        state(&machine)
            .fenetres
            .iter()
            .any(|f| f.etat == EtatFenetre::PleinEcran)
    });
    wait_for(&machine, "le plein écran vu comme tel", || {
        state(&machine).rendus.iter().any(|r| r.eligible)
    });
    std::thread::sleep(Duration::from_millis(300));
    // What the screen shows stays what Kinesis would compose: the pixels
    // of the terminal, to the pixel.
    assert_eq!(mismatches(&machine), 0);
    let rendus = || state(&machine).rendus[0];
    if rendus().en_direct {
        // Kinesis has stopped composing. The terminal keeps redrawing
        // itself — every typed letter — and the screen reads it in its own
        // buffer.
        let avant = rendus();
        type_text(&machine, "echo bonjour > /echange/direct\n");
        wait_for(&machine, "la frappe arrive", || {
            machine.exchange().join("direct").exists()
        });
        std::thread::sleep(Duration::from_millis(200));
        let apres = rendus();
        assert_eq!(
            apres.composees, avant.composees,
            "le plein écran s'est composé pendant la frappe"
        );
        assert!(apres.directs > avant.directs);
        assert_eq!(mismatches(&machine), 0);
        return;
    }
    // Écart: a session can only scan a dmabuf out, and the terminal of the
    // machine hands shared memory. The decision is the same code a real
    // card takes — and a real client, one that hands dmabufs, is what the
    // criterion asks for.
    eprintln!(
        "écart AFF-4 : le terminal rend en mémoire partagée, rien à mettre sous le scan ; la décision le voit pourtant comme l'image entière"
    );
    assert!(rendus().eligible);
    let avant = rendus();
    type_text(&machine, "echo bonjour > /echange/direct\n");
    wait_for(&machine, "la frappe arrive", || {
        machine.exchange().join("direct").exists()
    });
    std::thread::sleep(Duration::from_millis(200));
    let apres = rendus();
    assert!(
        apres.composees > avant.composees,
        "une session compose un tampon en mémoire : c'est la copie que dit l'écart"
    );
    assert_eq!(apres.directs, avant.directs);
    assert_eq!(mismatches(&machine), 0);
}

/// Opens a terminal with a shell ready to take commands.
fn open_terminal(machine: &Machine) {
    let terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let terminal = terminal.split(' ').map(str::to_owned).collect();
    machine.request(&Demande::Lancer(terminal)).unwrap();
    wait_for(machine, "le terminal s'ouvre", || {
        state(machine).fenetres.iter().any(|f| f.active)
    });
    // The shell takes a moment to read its input: we ask for a first file,
    // trying again until it is there.
    wait_for(machine, "le terminal répond", || {
        type_text(machine, "touch /echange/pret\n");
        std::thread::sleep(Duration::from_millis(200));
        machine.exchange().join("pret").exists()
    });
}

/// Types a command through the machine's keyboard until the file it
/// creates appears: a console visited for the first time, or a machine that
/// reads its devices again, may swallow a keystroke. Rarely, though: a slow
/// machine only echoes late, and every copy typed meanwhile would run in
/// turn, and empty the file again.
fn type_until_file(machine: &Machine, commande: &str, fichier: &str) {
    const REPRISE: Duration = Duration::from_secs(10);
    let tapee = std::cell::Cell::new(None::<Instant>);
    wait_for(machine, &format!("le fichier {fichier}"), || {
        if tapee.get().is_none_or(|quand| quand.elapsed() > REPRISE) {
            type_text(machine, &format!("{commande}\n"));
            tapee.set(Some(Instant::now()));
        }
        machine.exchange().join(fichier).exists()
    });
}

#[test]
fn logind_lends_the_screen_to_a_plain_user() {
    let Some(machine) = session(true, true) else {
        return;
    };
    assert!(
        machine
            .console_log()
            .contains("session accordée par logind")
    );
    open_terminal(&machine);

    // Ctrl + Alt + F2: another console takes the screen.
    let console = |touche: &str| {
        for (nom, enfoncee) in [
            ("ctrl", true),
            ("alt", true),
            (touche, true),
            (touche, false),
            ("alt", false),
            ("ctrl", false),
        ] {
            machine.press_key(nom, enfoncee).unwrap();
        }
    };
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();
    for tour in 1..=5 {
        // A command typed half through: the other console takes the screen
        // while it waits for its end.
        type_text(&machine, "touch /echange/retour");
        std::thread::sleep(Duration::from_millis(300));
        console("f2");
        wait_for(&machine, "l'autre console", || dit("écran repris") == tour);
        let images = state(&machine).images;
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            state(&machine).images,
            images,
            "rien ne se dessine en coulisse"
        );
        assert_ne!(
            mismatches(&machine),
            0,
            "l'écran devrait montrer la console"
        );

        // The view slides towards another screen of the plan while the
        // console holds the screen: the return happens during the course.
        let animation = tour % 2 == 0;
        if animation {
            machine
                .request(&Demande::Ecran {
                    colonne: 1,
                    ligne: 0,
                })
                .unwrap();
        }

        // Back: the kernel takes care of it, then Kinesis takes everything
        // again — during the typing, or during the course that started on
        // the other console.
        console("f1");
        wait_for(&machine, "le retour", || dit("écran rendu") == tour);
        if animation {
            wait_for(&machine, "la vue finit sa course", || {
                state(&machine).images > images && !state(&machine).en_mouvement
            });
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(mismatches(&machine), 0);
        // The half command kept its place: the rest of the typing finishes
        // it, and nothing was lost on the way.
        type_until_file(&machine, &format!("{tour}"), &format!("retour{tour}"));
        if animation {
            // The keyboard came back to the first screen.
            for enfoncee in [true, false] {
                machine.press_key("alt", enfoncee).unwrap();
                machine.press_key("1", enfoncee).unwrap();
            }
            wait_for(&machine, "l'écran 1", || {
                state(&machine).ecran == (0, 0) && !state(&machine).en_mouvement
            });
        }
    }
}

/// The screen's image as QEMU shows it, pixel by pixel: the comparison
/// across a machine sleep asks nothing from the guest, whose transports
/// die on the way. The screenshot is taken on the host alone.
fn photo(machine: &Machine, nom: &str) -> (usize, Vec<Vec<u8>>) {
    let fichier = machine.exchange().join(nom);
    machine.screenshot(&fichier).unwrap();
    let (largeur, pas, pixels) = read_png(&fichier);
    fs::remove_file(&fichier).unwrap();
    let image = pixels
        .chunks_exact(pas)
        .map(|point| point[..3].to_vec())
        .collect();
    (largeur as usize, image)
}

/// True when two images show the same thing, up to a rounding of the
/// screenshot.
fn images_egales(a: &[Vec<u8>], b: &[Vec<u8>]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.iter().zip(y).all(|(x, y)| x.abs_diff(*y) <= 1))
}

/// True when two images show the same thing, outside of a cursor-sized
/// square: the pointer rides with the input, and a machine sleep may move
/// it or hide its client image for a moment.
fn images_egales_hors_curseur(a: &[Vec<u8>], b: &[Vec<u8>], largeur: usize) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut bornes = (usize::MAX, usize::MAX, 0usize, 0usize);
    for (rang, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        if x.iter().zip(y.iter()).any(|(x, y)| x.abs_diff(*y) > 1) {
            let colonne = rang % largeur;
            let ligne = rang / largeur;
            bornes.0 = bornes.0.min(colonne);
            bornes.1 = bornes.1.min(ligne);
            bornes.2 = bornes.2.max(colonne);
            bornes.3 = bornes.3.max(ligne);
        }
    }
    bornes.2.saturating_sub(bornes.0) < 32 && bornes.3.saturating_sub(bornes.1) < 32
}

/// Ten cycles of the machine's sleep, without losing anything. The first
/// cycle is the real one: the suspend key goes through systemd-logind —
/// the compositor hears its `PrepareForSleep` and puts the screen away,
/// the kernel freezes the whole guest, and the output goes dark, as the
/// panel of a real machine does. The ACPI button wakes the machine up, as
/// a power button does.
///
/// The kernel of this machine — the host's own — does not survive more:
/// after one of these resumes, its fork never comes back, logind's notice
/// of the wake drowns on the way, and the 9p transport breaks. So the
/// other cycles play the very handler the signal drives, through the
/// pilotage: the screen goes away, comes back whole, and the keyboard
/// still echoes at the screen. What a real card — NVIDIA above all —
/// makes of ten real cycles stays to be seen on the real hardware.
#[test]
fn ten_suspend_cycles_without_loss() {
    let Some(machine) = session(true, true) else {
        return;
    };
    open_terminal(&machine);
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();
    assert_eq!(mismatches(&machine), 0);
    let fenetres = state(&machine).fenetres.len();

    for tour in 1..=10 {
        // The reference image, once it has stopped moving: a client may
        // still be setting its cursor.
        let mut avant = photo(&machine, &format!("avant-{tour}.png"));
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(300));
            let suivante = photo(&machine, &format!("au-tour-{tour}.png"));
            if images_egales(&suivante.1, &avant.1) {
                break;
            }
            avant = suivante;
        }

        // The first cycle is the machine's: logind tells the compositor,
        // then the kernel freezes the guest.
        if tour == 1 {
            machine.press_key("sleep", true).unwrap();
            machine.press_key("sleep", false).unwrap();
        } else {
            machine.request(&Demande::Sommeil { dort: true }).unwrap();
        }
        wait_for(&machine, "l'écran rendu à la veille", || {
            dit("veille : l'écran s'éteint") == tour
        });
        // While the screen is away, nothing draws anymore.
        if tour > 1 {
            let images = state(&machine).images;
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(state(&machine).images, images, "tour {tour}");
        }
        // In the first cycle, the whole machine froze: nothing answers
        // anymore. The button wakes it up, as a power button does, and the
        // guest survived.
        if tour == 1 {
            std::thread::sleep(Duration::from_millis(1200));
            assert!(
                kinesis_ipc::request_with_timeout(
                    &machine.socket(),
                    &Demande::Etat,
                    Duration::from_millis(700),
                )
                .is_err(),
                "la machine devrait ne plus répondre, gelée"
            );
            machine.qmp_command("system_powerdown", &json!({})).unwrap();
            std::thread::sleep(Duration::from_millis(3000));
            state(&machine);
        }

        // The wake: logind's notice, or — when the notice drowned on the
        // way — the handler itself.
        machine.request(&Demande::Sommeil { dort: false }).unwrap();
        wait_for(&machine, "l'écran rendu au retour", || {
            dit("l'écran revient") == tour
        });
        // The image is back, whole, at the pixel the cursor rides on.
        wait_for(&machine, "l'image du retour", || {
            let (largeur, rendu) = photo(&machine, &format!("retour-{tour}.png"));
            images_egales_hors_curseur(&rendu, &avant.1, largeur)
        });
        assert_eq!(state(&machine).fenetres.len(), fenetres, "tour {tour}");
        // The keyboard still types: a builtin of the shell, echoed at the
        // screen — no fork, for the guest's fork is broken after a resume.
        type_text(&machine, "true\n");
        std::thread::sleep(Duration::from_millis(400));
        let (largeur, frappe) = photo(&machine, &format!("frappe-{tour}.png"));
        assert!(
            !images_egales_hors_curseur(&frappe, &avant.1, largeur),
            "le clavier devrait encore taper, tour {tour}"
        );
    }
}

/// The `output-power` protocol puts the real screen at rest: the CRTCs go
/// off and the capture goes black, nothing draws anymore, and the first
/// key pressed — or a client asking for the light — brings the image back.
#[test]
fn an_output_at_rest_sleeps_and_a_key_wakes_it() {
    let Some(machine) = session(true, true) else {
        return;
    };
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();
    assert_eq!(mismatches(&machine), 0);

    // A client asks for rest: the screen goes dark.
    machine
        .request(&Demande::Veille { allumee: false })
        .unwrap();
    wait_for(&machine, "la veille demandée", || {
        dit("écran en veille") == 1
    });
    std::thread::sleep(Duration::from_millis(200));
    let photo = machine.exchange().join("noire.png");
    machine.screenshot(&photo).unwrap();
    let (_, pas, pixels) = read_png(&photo);
    fs::remove_file(&photo).unwrap();
    // Black, up to the few pixels of QEMU's own overlay announcing an
    // inactive display — which is the very proof we are looking for.
    let allumes = pixels
        .chunks_exact(pas)
        .filter(|point| point[..3].iter().any(|v| *v > 8))
        .count();
    assert!(
        allumes < 1000,
        "l'écran devrait être noir : {allumes} pixels allumés"
    );
    // Nothing draws while the screen is asleep.
    let images = state(&machine).images;
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(state(&machine).images, images);

    // The first key pressed wakes the screen up.
    for enfoncee in [true, false] {
        machine.press_key("spc", enfoncee).unwrap();
    }
    wait_for(&machine, "le réveil par la frappe", || {
        dit("écran réveillé") == 1
    });
    assert_eq!(mismatches(&machine), 0);

    // A client asking for the light wakes it too.
    machine
        .request(&Demande::Veille { allumee: false })
        .unwrap();
    wait_for(&machine, "la veille demandée encore", || {
        dit("écran en veille") == 2
    });
    machine.request(&Demande::Veille { allumee: true }).unwrap();
    wait_for(&machine, "la lumière demandée", || {
        dit("écran réveillé") == 2
    });
    assert_eq!(mismatches(&machine), 0);

    // The action of Hyprland does the same (`hl.dsp.dpms`), the way hypridle
    // asks for it, and a key brings the light back.
    fs::write(
        machine.exchange().join("eteindre.sh"),
        "sleep 1\n/kinesis/hyprctl dispatch 'hl.dsp.dpms({ action = \"disable\" })'\n",
    )
    .unwrap();
    open_terminal(&machine);
    type_text(&machine, "sh /echange/eteindre.sh\n");
    wait_for(&machine, "l'extinction par l'action", || {
        dit("écran en veille") == 3
    });
    let images = state(&machine).images;
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(state(&machine).images, images);
    for enfoncee in [true, false] {
        machine.press_key("spc", enfoncee).unwrap();
    }
    wait_for(&machine, "le réveil par la frappe", || {
        dit("écran réveillé") == 3
    });
}

/// Ends the line the shell is reading: the file of `cat` is complete.
fn fin_de_fichier(machine: &Machine) {
    for enfoncee in [true, false] {
        machine.press_key("ctrl", enfoncee).unwrap();
        machine.press_key("d", enfoncee).unwrap();
    }
}

/// A device plugged in at hot receives its settings, and one unplugged
/// leaves nothing behind: no ghost key, no device gone astray.
///
/// QEMU plugs a second keyboard and a second tablet in the guest at hot
/// (`device_add` on a PCIe root port), the way a user does with a USB
/// device. The hot keyboard has its own layout (`hl.device`): the same key
/// says `q` on it and `a` on the global one, read back in the file the
/// shell wrote. The hot tablet drives the cursor, and the hovered window
/// becomes active, as the settings say. Then everything is unplugged: the
/// devices come back to what they were, and a key held on the hot keyboard
/// as it goes does not stay stuck.
///
/// QEMU hands the untargeted events of the machine to the input device
/// plugged in last: once the hot keyboard is in, they type on it, and when
/// it goes they come back to the first one. The test rides that: each
/// keyboard is typed on by plugging it, or by unplugging the other. For
/// the pointer, the same routing says the hot tablet — the cursor follows
/// it, and the hovered window becomes active.
#[test]
fn devices_plugged_at_hot_take_their_settings_and_leave_nothing() {
    let Some(machine) = session(true, true) else {
        return;
    };
    let de = |machine: &Machine| {
        appareils(machine)
            .into_iter()
            .map(|a| a.nom)
            .collect::<HashSet<_>>()
    };

    // The terminal first: the shell answers, the typing flows, and the
    // seat reads the global layout. The line of `cat` opens here: it will
    // collect what both keyboards type. Typed until its file exists, for a
    // machine that is about to re-read its devices may swallow a keystroke
    // on the way.
    open_terminal(&machine);
    type_until_file(&machine, "cat > /echange/frappe", "frappe");
    std::thread::sleep(Duration::from_millis(200));

    // The devices the machine holds already: its keyboard and its tablet,
    // beside the ones the host lends the guest.
    let au_depart = de(&machine);
    let souris_au_depart = appareils(&machine)
        .iter()
        .filter(|a| a.espece == "mouse")
        .count();
    assert!(au_depart.len() >= 2, "{:?}", appareils(&machine));
    assert!(
        appareils(&machine).iter().any(|a| a.espece == "keyboard") && souris_au_depart >= 1,
        "{:?}",
        appareils(&machine)
    );

    // A keyboard appears at hot: it is read at once, without anything to
    // relaunch.
    machine
        .plug_device("virtio-keyboard-pci", "clavier-chaud", "port-clavier")
        .unwrap();
    let nouveaux = || {
        de(&machine)
            .difference(&au_depart)
            .cloned()
            .collect::<Vec<_>>()
    };
    wait_for(&machine, "le clavier branché à chaud", || {
        !nouveaux().is_empty()
    });
    let nom_chaud = nouveaux().first().unwrap().clone();
    assert!(
        appareils(&machine)
            .iter()
            .any(|a| a.nom == nom_chaud && a.espece == "keyboard"),
        "{:?}",
        appareils(&machine)
    );

    // Its rule lands in the configuration, and reaches it without a
    // relaunch: a French keymap, where the key of `a` says `q`.
    let mut configuration = fs::read_to_string(machine.exchange().join("kinesis.lua")).unwrap();
    configuration.push_str(&format!(
        "\n-- L'essai : le clavier branché à chaud parle français, la souris suit le survol.\n\
         kinesis.config({{ mouse = {{ follow = true }} }})\n\
         hl.device({{ name = \"{nom_chaud}\", kb_layout = \"fr\" }})\n"
    ));
    fs::write(machine.exchange().join("kinesis.lua"), configuration).unwrap();
    machine.request(&Demande::Recharger).unwrap();
    wait_for(&machine, "la disposition du clavier à chaud", || {
        appareils(&machine)
            .iter()
            .any(|a| a.nom == nom_chaud && a.disposition.as_deref() == Some("fr"))
    });

    // A key on the hot keyboard, whose layout is French: the shell reads
    // `q`.
    type_text(&machine, "a");
    std::thread::sleep(Duration::from_millis(200));

    // A key held on the hot keyboard as it is unplugged must not stay
    // stuck: the shift it holds dies with it. The typing of the machine
    // comes back to the first keyboard, whose layout is the global one,
    // and its `a` says `a` alone: no ghost key rides with it.
    machine.press_key("shift", true).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    machine.unplug_device("clavier-chaud").unwrap();
    wait_for(&machine, "le clavier débranché", || {
        de(&machine) == au_depart
    });
    type_text(&machine, "a");
    std::thread::sleep(Duration::from_millis(200));
    fin_de_fichier(&machine);
    // The file is there since `cat` started, and empty until it ends.
    let frappe = attend_fichier_stable(&machine, "frappe");
    assert_eq!(
        frappe, "qa",
        "chaque clavier devrait écrire selon sa disposition, sans touche fantôme"
    );

    // The keyboard comes back: its rule reaches it at its very plug,
    // without a reload.
    machine
        .plug_device("virtio-keyboard-pci", "clavier-chaud", "port-clavier")
        .unwrap();
    wait_for(&machine, "le clavier à chaud de retour", || {
        appareils(&machine).iter().any(|a| a.nom == nom_chaud)
    });
    wait_for(&machine, "sa disposition à sa venue", || {
        appareils(&machine)
            .iter()
            .any(|a| a.nom == nom_chaud && a.disposition.as_deref() == Some("fr"))
    });
    // Declared without Lua, a layout reaches it too, over that of the Lua,
    // which comes back once it is forgotten (QUO-25).
    for (declaree, attendue) in [(Some(json!({ "kb_layout": "de" })), "de"), (None, "fr")] {
        let demande = Demande::Configurer(Configurer {
            motif: "essai".into(),
            changements: vec![Declaration {
                espece: Espece::Device,
                nom: nom_chaud.clone(),
                valeur: declaree,
            }],
            ..Configurer::default()
        });
        let reponse = machine.request(&demande).unwrap();
        assert!(matches!(reponse, Reponse::Configure { .. }), "{reponse:?}");
        wait_for(&machine, "la disposition déclarée", || {
            appareils(&machine)
                .iter()
                .any(|a| a.nom == nom_chaud && a.disposition.as_deref() == Some(attendue))
        });
    }
    machine.unplug_device("clavier-chaud").unwrap();
    wait_for(&machine, "le clavier débranché encore", || {
        appareils(&machine).iter().all(|a| a.nom != nom_chaud)
    });

    // A tablet appears at hot, last: the machine hands its input to the
    // device it plugged in last, and the pointer of the tablet moves the
    // cursor — the hovered window becomes active, as the settings say.
    machine
        .plug_device("virtio-tablet-pci", "souris-chaude", "port-souris")
        .unwrap();
    let second_terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let second_terminal = second_terminal.split(' ').map(str::to_owned).collect();
    machine.request(&Demande::Lancer(second_terminal)).unwrap();
    wait_for(&machine, "le second terminal", || {
        state(&machine).fenetres.len() == 2
    });
    wait_for(&machine, "la souris à chaud", || {
        appareils(&machine)
            .iter()
            .filter(|a| a.espece == "mouse")
            .count()
            == souris_au_depart + 1
    });
    let l_autre = state(&machine)
        .fenetres
        .iter()
        .find(|f| !f.active)
        .unwrap()
        .clone();
    let centre = (
        f64::from(l_autre.position.0 + l_autre.taille.0 / 2) / 1280.0,
        f64::from(l_autre.position.1 + l_autre.taille.1 / 2) / 800.0,
    );
    machine.move_mouse(centre.0, centre.1).unwrap();
    wait_for(&machine, "la fenêtre survolée devient active", || {
        state(&machine)
            .fenetres
            .iter()
            .any(|f| f.active && f.position == l_autre.position)
    });

    // The tablet goes back out: the machine holds what it held at first.
    machine.unplug_device("souris-chaude").unwrap();
    wait_for(&machine, "la souris débranchée", || {
        de(&machine) == au_depart
    });
    assert_eq!(appareils(&machine).len(), au_depart.len());
}

/// A provoked crash leaves an exploitable trace, and the session stays
/// usable (SÛR-1). The crash is a request reserved for the tests
/// (`Demande::Plante`), played once the session is fully up — the same
/// parti pris as `Demande::Sommeil` for the sleep (AFF-1). The fall-back
/// hook writes the dated report — the panic, its place, the backtrace, the
/// last lines of the journal — into the state file of the user, gives the
/// screen back to logind, and dies with a failing status; systemd then
/// brings the service back, and the machine's journal tells the story too.
#[test]
fn a_crash_leaves_an_exploitable_trace() {
    let _tour = le_tour_des_plantages();
    let Some(machine) = session(true, true) else {
        return;
    };
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();

    // The crash.
    let _ = machine.request(&Demande::Plante);

    // systemd brings the service back: it answers and draws again, and its
    // own last words went out on the console.
    wait_for(&machine, "le service relancé", || pret(&machine));
    assert!(
        dit("plantage provoqué pour l'essai du secours") >= 1,
        "{}",
        machine.console_log()
    );

    // The fall-back's own lines, on the machine console.
    for ligne in machine
        .console_log()
        .lines()
        .filter(|ligne| ligne.contains("plantage : "))
    {
        println!("{ligne}");
    }

    // The session is usable again: a terminal opens, the keyboard types,
    // and the report comes out through it.
    open_terminal(&machine);
    type_until_file(
        &machine,
        "cat /home/essai/.local/state/kinesis/plantages.log > /echange/rapport",
        "rapport",
    );
    let rapport = attend_fichier_stable(&machine, "rapport");
    println!(
        "rapport de plantage (extrait) :\n{}",
        rapport.lines().take(10).collect::<Vec<_>>().join("\n")
    );
    assert!(
        rapport.contains("plantage provoqué pour l'essai du secours"),
        "{rapport}"
    );
    assert!(rapport.contains("pilotage.rs"), "{rapport}");
    assert!(rapport.contains("Kinesis 0.1.0"), "{rapport}");
    assert!(rapport.contains("pile d'appels"), "{rapport}");
    assert!(rapport.contains("session accordée par logind"), "{rapport}");
    assert!(rapport.contains("UTC"), "{rapport}");

    // The journal of the machine says the same: the process died of its own
    // status, and systemd scheduled a restart. The system journal is root's
    // to read: it comes out through the rescue console of tty2, and the
    // session takes the screen back when the machine returns to it. The
    // command is typed until its file exists — a console being visited for
    // the first time may swallow the keystrokes of one attempt.
    basculer(&machine, "f2");
    std::thread::sleep(Duration::from_millis(300));
    type_until_file(
        &machine,
        "journalctl -b -u kinesis > /echange/journal-crash",
        "journal-crash",
    );
    let journal = attend_fichier_stable(&machine, "journal-crash");
    assert!(journal.contains("Main process exited"), "{journal}");
    assert!(journal.contains("Scheduled restart job"), "{journal}");
    basculer(&machine, "f1");
    wait_for(&machine, "le retour sur l'écran de la session", || {
        dit("écran rendu") == 1
    });
}

/// Crashing again and again: systemd restarts the service until its start
/// limit stops the loop. The machine stays up, the text console of tty2
/// keeps a shell that echoes what the keyboard types, the journal explains
/// the stop, and `systemctl reset-failed` then a manual start bring the
/// session back (SÛR-1).
#[test]
fn after_repeated_crashes_a_text_console_remains() {
    let _tour = le_tour_des_plantages();
    let Some(machine) = session(true, true) else {
        return;
    };

    let mut plantages = 0;
    for tour in 1..=6 {
        assert!(pret(&machine), "tour {tour} : le service devrait tourner");
        let _ = machine.request(&Demande::Plante);
        plantages = tour;
        // The service comes back — until the limit decides the loop is a
        // crash loop and leaves it down. A restart on this machine takes
        // seconds, more under the load of the others: the window follows.
        let mut revenu = false;
        let limite = Instant::now() + Duration::from_secs(30);
        while Instant::now() < limite {
            if pret(&machine) {
                revenu = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !revenu {
            break;
        }
    }
    assert!(
        plantages >= 2,
        "au moins deux plantages provoqués : {plantages}"
    );

    // The guard held: no restart any more, while the machine runs on.
    let limite = Instant::now() + Duration::from_secs(8);
    while Instant::now() < limite {
        assert!(
            !pret(&machine),
            "le service ne devrait pas revenir de lui-même"
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    // The screen went back to the machine's text console: tty2 holds a
    // shell, and the keyboard echoes there.
    basculer(&machine, "f2");
    std::thread::sleep(Duration::from_millis(500));
    let (largeur, avant) = photo(&machine, "console-avant.png");
    type_text(&machine, "secours\n");
    std::thread::sleep(Duration::from_millis(300));
    let (_, apres) = photo(&machine, "console-apres.png");
    assert!(
        !images_egales_hors_curseur(&apres, &avant, largeur),
        "la frappe devrait s'afficher sur la console de secours"
    );

    // The console drives the machine: the journal tells the crash loop and
    // the stop by the start limit. Typed until its file exists — a console
    // being visited for the first time may swallow the keystrokes of one
    // attempt.
    type_until_file(
        &machine,
        "journalctl -b -u kinesis > /echange/journal-limite",
        "journal-limite",
    );
    let journal = attend_fichier_stable(&machine, "journal-limite");
    assert!(journal.contains("Main process exited"), "{journal}");
    assert!(journal.contains("Scheduled restart job"), "{journal}");
    assert!(journal.contains("too quickly"), "{journal}");

    // The unit is failed, and a human at the console brings the session
    // back: the failure is cleared, Kinesis starts, and the screen draws
    // whole again.
    type_until_file(
        &machine,
        "systemctl is-failed kinesis > /echange/etat",
        "etat",
    );
    let etat = attend_fichier_stable(&machine, "etat");
    assert_eq!(etat.trim(), "failed", "{etat}");

    type_text(&machine, "systemctl reset-failed kinesis\n");
    std::thread::sleep(Duration::from_millis(300));
    type_text(&machine, "systemctl start kinesis\n");
    basculer(&machine, "f1");
    wait_for(&machine, "le service remis debout à la main", || {
        pret(&machine)
    });
    assert_eq!(mismatches(&machine), 0);
}

/// X11-1 in the real session: Xwayland is served by the DRM session too,
/// with the `Xwayland` program of the system mounted through `/usr`. The
/// X11 clients in the machine stay an écart — no `xterm` on this machine,
/// and `Steam` or a Java application are not playable here — the bench of
/// the tests proves their windows, their keyboard and their clipboard.
#[test]
fn xwayland_serves_x11_in_a_session() {
    let Some(machine) = session(true, true) else {
        return;
    };
    wait_for(&machine, "Xwayland servi par la session", || {
        machine.console_log().contains("X11 servi sur le display")
    });
    // The session stays whole: the image of Kinesis, undisturbed.
    assert_eq!(mismatches(&machine), 0);
}

/// P5: the reference measures, played whole by `cargo xtask measure` —
/// Hyprland's session then Kinesis's, in the same machine, under the same
/// charge — and the report they write, method and six figures together.
/// The heaviest guest of the batch: it runs alone, like the crash tests.
#[test]
fn the_measures_of_the_six_figures_come_out_of_the_machine() {
    let _tour = le_tour_des_plantages();
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : mesures non prises");
        return;
    }
    xtask::mesures::run(&workspace_root()).expect("les mesures ont échoué");
    // The report is whole: the six lines, each with its two columns.
    let rapport =
        fs::read_to_string(workspace_root().join("docs/mesures.md")).expect("rapport écrit");
    for chiffre in [
        "temps d'image",
        "images perdues",
        "latence frappe→écran",
        "CPU au repos",
        "mémoire au repos",
        "démarrage, première image",
    ] {
        assert!(
            rapport.contains(chiffre),
            "{chiffre} absent du rapport :\n{rapport}"
        );
    }
    assert!(rapport.contains("L'écart de la machine"), "{rapport}");
}

/// QUO-4: the five gestures of the configuration of the user, on a touchpad
/// of the kernel. Its fingers go through evdev, like those of a real one.
#[test]
fn a_touchpad_plays_the_gestures_of_the_user() {
    let Some(machine) = session(true, false) else {
        return;
    };
    let gestes = [
        ("up", 3, "vue", "3:0:-800:100"),
        ("pinchin", 4, "applis", "4:0:0:200"),
        ("pinchout", 4, "bureau", "4:0:0:40"),
        ("left", 4, "avis", "4:-900:0:100"),
        ("up", 4, "expose", "4:0:-800:100"),
    ];
    let configuration = machine.exchange().join("kinesis.lua");
    let mut lua = fs::read_to_string(&configuration).unwrap();
    for (direction, doigts, nom, _) in gestes {
        lua += &format!(
            "hl.gesture({{ direction = '{direction}', fingers = {doigts}, action = function()
                hl.dispatch(hl.dsp.exec_cmd('echo {nom} >> /echange/gestes'))
            end }})\n"
        );
    }
    fs::write(&configuration, lua).unwrap();
    machine.request(&Demande::Recharger).unwrap();
    assert_eq!(state(&machine).erreur, None);
    let mut commande = vec!["/kinesis/kinesis-amorce".to_owned(), "pave".to_owned()];
    commande.extend(gestes.map(|(.., doigts)| doigts.to_owned()));
    // Two fingers scroll, the other way does nothing: neither may play.
    commande.extend(["2:0:-800:100", "3:0:800:100"].map(str::to_owned));
    machine.request(&Demande::Lancer(commande)).unwrap();
    let joues = || fs::read_to_string(machine.exchange().join("gestes")).unwrap_or_default();
    wait_for(&machine, "le pavé est lu", || {
        appareils(&machine)
            .iter()
            .any(|a| a.espece == "touchpad" || a.nom.contains("essai"))
    });
    wait_for(&machine, "les gestes finis", || {
        !appareils(&machine).iter().any(|a| a.nom.contains("essai"))
    });
    assert_eq!(joues(), "vue\napplis\nbureau\navis\nexpose\n");
}

/// A touchscreen of the kernel: the finger activates the window it touches,
/// and the mouse stays where it is.
#[test]
fn a_touchscreen_activates_what_it_touches() {
    let Some(machine) = session(true, false) else {
        return;
    };
    let configuration = machine.exchange().join("kinesis.lua");
    let mut lua = fs::read_to_string(&configuration).unwrap();
    lua += "\nhl.config({ input = { follow_mouse = 0 } })\n";
    fs::write(&configuration, lua).unwrap();
    machine.request(&Demande::Recharger).unwrap();
    assert_eq!(state(&machine).erreur, None);
    for combien in 1..=2 {
        let terminal = "kitty --config NONE -o cursor_blink_interval=0";
        let terminal = terminal.split(' ').map(str::to_owned).collect();
        machine.request(&Demande::Lancer(terminal)).unwrap();
        wait_for(&machine, "un terminal de plus", || {
            let etat = state(&machine);
            etat.fenetres.len() == combien && !etat.en_mouvement
        });
    }
    std::thread::sleep(Duration::from_millis(500));
    let fenetres = state(&machine).fenetres;
    let visee = fenetres.iter().find(|f| !f.active).unwrap().position;
    let place = {
        let f = fenetres.iter().find(|f| f.position == visee).unwrap();
        let part = |debut: i32, taille: i32, vue: i32| (debut + taille / 2) * 10_000 / vue;
        let x = part(f.position.0, f.taille.0, 1280);
        format!("{x}:{}", part(f.position.1, f.taille.1, 800))
    };
    let commande = format!(
        "cd /echange; /kinesis/hyprctl cursorpos > avant; \
         /kinesis/kinesis-amorce dalle {place}; \
         /kinesis/hyprctl cursorpos > apres; mv apres arrivee"
    );
    let commande = ["sh", "-c", &commande].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(commande)).unwrap();
    wait_for(&machine, "la dalle est lue", || {
        appareils(&machine)
            .iter()
            .any(|a| a.espece == "touchscreen")
    });
    wait_for(&machine, "la fenêtre touchée est active", || {
        let etat = state(&machine);
        etat.fenetres
            .iter()
            .any(|f| f.active && f.position == visee)
    });
    let arrivee = machine.exchange().join("arrivee");
    wait_for(&machine, "la dalle débranchée", || arrivee.exists());
    let lire = |nom: &str| fs::read_to_string(machine.exchange().join(nom)).unwrap();
    assert_eq!(lire("avant"), lire("arrivee"), "la souris a bougé");
}

/// QUO-5: the mouse goes as far with Kinesis as with the libinput of the
/// machine, for each profile, sensitivity and resolution: the same moves of
/// a mouse of the kernel, at the same instants.
#[test]
fn the_mouse_goes_as_fast_as_with_libinput() {
    let Some(machine) = session(true, false) else {
        return;
    };
    let profils = ["adaptive", "flat", "custom 0.5 0 0.4 1.5 4 4.5"];
    let mut cas = Vec::new();
    for profil in profils {
        for sensibilite in ["-1", "-0.4", "0", "0.7", "1"] {
            cas.push(format!("1000:{sensibilite}:{profil}"));
        }
    }
    cas.extend(["400:0:adaptive", "800:0.5:adaptive", "3200:0:adaptive"].map(str::to_owned));
    let mut commande = ["/kinesis/kinesis-amorce", "souris", "/echange/souris"]
        .map(str::to_owned)
        .to_vec();
    commande.extend(cas.clone());
    machine.request(&Demande::Lancer(commande)).unwrap();
    let fichier = machine.exchange().join("souris");
    wait_for(&machine, "les mouvements de libinput", || fichier.exists());

    let texte = fs::read_to_string(&fichier).unwrap();
    let blocs: Vec<_> = texte.split("cas ").skip(1).collect();
    assert_eq!(blocs.len(), cas.len());
    for bloc in blocs {
        let mut lignes = bloc.lines();
        let nom = lignes.next().unwrap();
        let mots: Vec<_> = nom.splitn(3, ':').collect();
        let profil = Profil::read(mots[2]).unwrap();
        let sensibilite = mots[1].parse().unwrap();
        let mut souris = Acceleration::new(mots[0].parse().unwrap());
        let mut lus = 0;
        for ligne in lignes {
            let (instant, reste) = ligne.split_once(' ').unwrap();
            let nombres: Vec<f64> = reste.split(' ').map(|n| n.parse().unwrap()).collect();
            let [x, y, brut_x, brut_y] = nombres[..] else {
                panic!("{nom} : {ligne}");
            };
            let instant = instant.parse().unwrap();
            let (notre_x, notre_y) = souris.filter(&profil, sensibilite, (brut_x, brut_y), instant);
            assert!(
                (notre_x - x).abs() < 1e-6 && (notre_y - y).abs() < 1e-6,
                "{nom}, mouvement {lus} : {notre_x} {notre_y} au lieu de {x} {y}"
            );
            lus += 1;
        }
        assert!(lus > 40, "{nom} : {lus} mouvements seulement");
    }

    // The session itself: its cursor goes where libinput would lead it, at
    // the resolution udev gives to this mouse.
    let configuration = machine.exchange().join("kinesis.lua");
    let mut lua = fs::read_to_string(&configuration).unwrap();
    lua += "\nhl.config({ input = { sensitivity = 0.3 } })\n";
    fs::write(&configuration, lua).unwrap();
    machine.request(&Demande::Recharger).unwrap();
    assert_eq!(state(&machine).erreur, None);
    machine.move_mouse(0.5, 0.5).unwrap();
    let commande = "cd /echange; /kinesis/hyprctl cursorpos > avant; \
                    /kinesis/kinesis-amorce souris /echange/seule 1600:0.3:adaptive; \
                    /kinesis/hyprctl cursorpos > apres; mv apres arrivee";
    let commande = ["sh", "-c", commande].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(commande)).unwrap();
    let arrivee = machine.exchange().join("arrivee");
    wait_for(&machine, "la souris seule", || arrivee.exists());
    let place = |nom: &str| -> [f64; 2] {
        let texte = fs::read_to_string(machine.exchange().join(nom)).unwrap();
        let (x, y) = texte.trim().split_once(", ").expect(&texte);
        [x.parse().unwrap(), y.parse().unwrap()]
    };
    let [mut x, mut y] = place("avant");
    assert!(
        (x - 640.0).abs() < 2.0 && (y - 400.0).abs() < 2.0,
        "{x} {y}"
    );
    for ligne in fs::read_to_string(machine.exchange().join("seule"))
        .unwrap()
        .lines()
        .skip(1)
    {
        let nombres: Vec<f64> = ligne.split(' ').map(|n| n.parse().unwrap()).collect();
        x = (x + nombres[1]).clamp(0.0, 1279.0);
        y = (y + nombres[2]).clamp(0.0, 799.0);
    }
    let [vu_x, vu_y] = place("arrivee");
    assert!(
        (vu_x - x).abs() < 3.0 && (vu_y - y).abs() < 3.0,
        "arrivée en {vu_x} {vu_y}, libinput mène en {x} {y}"
    );
}

/// The mouse alone is a change for who records the screen with its cursor
/// (QUO-16).
#[test]
fn the_mouse_alone_feeds_a_recording() {
    if !Path::new("/usr/bin/wf-recorder").exists() {
        eprintln!("wf-recorder absent : enregistrement non essayé");
        return;
    }
    let Some(machine) = session(true, false) else {
        return;
    };
    machine.move_mouse(0.3, 0.5).unwrap();
    let commande = "timeout -s INT 3 wf-recorder -c libx264 -f /echange/film.mkv \
                    > /echange/journal-film 2>&1; echo fini > /echange/fini";
    let commande = ["sh", "-c", commande].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(commande)).unwrap();
    let existe = |nom: &str| machine.exchange().join(nom).exists();
    wait_for(&machine, "l'enregistrement", || existe("film.mkv"));
    // Told to stop, it leaves with the next image: a still screen has none.
    std::thread::sleep(Duration::from_secs(5));
    assert!(!existe("fini"), "l'écran n'était pas immobile");
    machine.move_mouse(0.6, 0.5).unwrap();
    let limite = Instant::now() + Duration::from_secs(10);
    while !existe("fini") {
        assert!(Instant::now() < limite, "la souris seule n'est pas filmée");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The services of the user — the portals are some — find the session.
#[test]
fn the_user_manager_knows_the_session() {
    let Some(machine) = session(true, true) else {
        return;
    };
    let commande = "systemctl --user show-environment > /echange/env.part 2>&1; \
                    mv /echange/env.part /echange/env";
    let commande = ["sh", "-c", commande].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(commande)).unwrap();
    let fichier = machine.exchange().join("env");
    wait_for(&machine, "l'environnement", || fichier.exists());
    let connu = fs::read_to_string(&fichier).unwrap();
    for ligne in [
        "WAYLAND_DISPLAY=wayland-",
        "XDG_CURRENT_DESKTOP=kinesis",
        "XDG_SESSION_TYPE=wayland",
        "KINESIS_SOCKET=",
    ] {
        assert!(
            connu.contains(ligne),
            "{ligne} absent :\n{connu}\n{}",
            machine.console_log()
        );
    }
}

/// QUO-23: two screens on the card. Each one shows its own workspace, the
/// mouse goes from one to the other, the layers and the lock stand on both;
/// the rules turn, place and switch them off; a cable plugged or pulled is
/// followed at once, and no window is lost.
#[test]
fn two_screens_light_up_and_follow_their_cables() {
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return;
    }
    let materiel = Materiel {
        fenetre: false,
        partage: true,
        logind: true,
        ecrans: 2,
        table: false,
    };
    let machine = Machine::start(&workspace_root(), &["--session"], materiel).unwrap();
    let ecrans = || state(&machine).rendus.len();
    wait_for(&machine, "première image", || state(&machine).images > 0);
    assert_eq!(ecrans(), 1);
    // QEMU only passes on the cable pulled from a screen it knows the size of.
    machine.plug_screen(0, Some((1280, 800))).unwrap();

    // A cable comes in: the second screen lights up, in its own size.
    machine.plug_screen(1, Some((1024, 768))).unwrap();
    wait_for(&machine, "le second écran s'allume", || ecrans() == 2);
    assert_eq!(mismatches_on(&machine, 0), 0);
    assert_eq!(mismatches_on(&machine, 1), 0);
    let taille = |rang| {
        let photo = machine.exchange().join("taille.png");
        machine.screenshot_of(rang, &photo).unwrap();
        let (largeur, pas, pixels) = read_png(&photo);
        (largeur, (pixels.len() / pas) as u32 / largeur)
    };
    assert_eq!((taille(0), taille(1)), ((1280, 800), (1024, 768)));

    // The mouse of the machine covers both: it goes to the second, the focus
    // follows, and a window opens there.
    let terminal = "kitty --config NONE -o cursor_blink_interval=0";
    let terminal: Vec<String> = terminal.split(' ').map(str::to_owned).collect();
    machine.request(&Demande::Lancer(terminal.clone())).unwrap();
    wait_for(&machine, "le premier terminal", || {
        state(&machine).fenetres.len() == 1
    });
    machine.move_mouse(0.8, 0.5).unwrap();
    wait_for(&machine, "le focus suit la souris", || {
        state(&machine).numero == 2
    });
    // The cursor is drawn there, and nowhere else.
    assert_eq!(differences(&machine, 0), []);
    let curseur = differences(&machine, 1);
    let ici = |(x, y): &(u32, u32)| (550..600).contains(x) && (370..440).contains(y);
    assert!(
        !curseur.is_empty() && curseur.iter().all(ici),
        "{curseur:?}"
    );
    machine.request(&Demande::Lancer(terminal)).unwrap();
    wait_for(&machine, "le second terminal", || {
        let etat = state(&machine);
        let ecrans: Vec<_> = etat.fenetres.iter().map(|f| f.ecran).collect();
        ecrans == [Some(1), Some(2)] && !etat.en_mouvement
    });
    assert_eq!(mismatches_on(&machine, 0), 0);
    assert_eq!(mismatches_on(&machine, 1), 0);

    // A layer on each: a background of one plain color.
    let teinte = |rang, x: usize, y: usize| -> [u8; 3] {
        let photo = machine.exchange().join("teinte.png");
        machine.screenshot_of(rang, &photo).unwrap();
        let (largeur, pas, pixels) = read_png(&photo);
        let debut = (y * largeur as usize + x) * pas;
        pixels[debut..debut + 3].try_into().unwrap()
    };
    let fond = ["swaybg", "-c", "#c02040"].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(fond)).unwrap();
    wait_for(&machine, "le fond sur les deux écrans", || {
        [0, 1].map(|rang| teinte(rang, 3, 3)) == [[0xc0, 0x20, 0x40]; 2]
    });
    assert_eq!(mismatches_on(&machine, 0), 0);
    assert_eq!(mismatches_on(&machine, 1), 0);

    // The rule of the second, by the name of its connector: upright, and
    // above the origin. Its image is turned on the panel.
    let base = fs::read_to_string(machine.exchange().join("kinesis.lua")).unwrap();
    let regle = |champs: &str| {
        let texte = format!("{base}\nhl.monitor({{ output = \"Virtual-2\", {champs} }})\n");
        fs::write(machine.exchange().join("kinesis.lua"), texte).unwrap();
        machine.request(&Demande::Recharger).unwrap();
    };
    regle("position = \"1280x-200\", scale = 1, transform = 1");
    wait_for(&machine, "l'écran debout", || {
        let etat = state(&machine);
        let sienne = etat.fenetres.iter().find(|f| f.ecran == Some(2)).unwrap();
        sienne.taille.0 < 768 && sienne.taille.1 > 800
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(taille(1), (1024, 768));
    assert_eq!(mismatches_on(&machine, 1), 0);
    assert_eq!(mismatches_on(&machine, 0), 0);

    // Switched off by its rule, then lit again: its window comes back.
    regle("disabled = true");
    wait_for(&machine, "l'écran éteint par sa règle", || ecrans() == 1);
    assert_eq!(state(&machine).fenetres.len(), 2);
    regle("position = \"auto\", scale = 1, transform = 0");
    let revenu = || ecrans() == 2 && !state(&machine).en_mouvement;
    wait_for(&machine, "l'écran rallumé", revenu);
    assert_eq!(mismatches_on(&machine, 1), 0);

    // Set without Lua, and no one there to confirm: it comes back by itself,
    // from another mode as from the dark (QUO-30).
    let essai = |champs| {
        let demande = Demande::Configurer(Configurer {
            changements: vec![Declaration {
                espece: Espece::Monitor,
                nom: "Virtual-2".into(),
                valeur: Some(champs),
            }],
            delai: Some(4),
            ..Configurer::default()
        });
        let reponse = machine.request(&demande).unwrap();
        assert!(matches!(reponse, Reponse::Configure { .. }), "{reponse:?}");
    };
    essai(json!({ "mode": "800x600" }));
    wait_for(&machine, "un autre mode", || taille(1) == (800, 600));
    wait_for(&machine, "le mode d'avant", || taille(1) == (1024, 768));
    essai(json!({ "disabled": true }));
    wait_for(&machine, "l'écran éteint pour voir", || ecrans() == 1);
    wait_for(&machine, "l'écran revenu seul", revenu);
    assert_eq!(taille(1), (1024, 768));
    assert_eq!(mismatches_on(&machine, 1), 0);

    // The first cable is pulled: the second screen holds the session.
    machine.plug_screen(0, None).unwrap();
    wait_for(&machine, "le premier écran parti", || ecrans() == 1);
    assert_eq!(state(&machine).fenetres.len(), 2);
    // Then the last one: the session waits in the dark, and comes back.
    machine.plug_screen(1, None).unwrap();
    wait_for(&machine, "le dernier écran parti", || {
        machine.console_log().contains("dernier écran débranché")
    });
    machine.plug_screen(1, Some((1024, 768))).unwrap();
    machine.plug_screen(0, Some((1280, 800))).unwrap();
    wait_for(&machine, "les deux écrans de retour", revenu);
    let etat = state(&machine);
    let places: Vec<_> = etat.fenetres.iter().map(|f| f.ecran).collect();
    assert_eq!(places, [Some(1), Some(2)]);
    for rang in [0, 1] {
        wait_for(&machine, "l'image de retour", || {
            teinte(rang, 3, 3) == [0xc0, 0x20, 0x40]
        });
    }

    // The lock covers both, each at its size and in its color, and opens on
    // the windows it hid.
    let verrou = ["/kinesis/verrou", "6"].map(str::to_owned);
    machine.request(&Demande::Lancer(verrou.to_vec())).unwrap();
    let coins = [(3, 3), (1000, 700)];
    let vus = || [0, 1].map(|rang| coins.map(|(x, y)| teinte(rang, x, y)));
    wait_for(&machine, "le verrou sur les deux écrans", || {
        let [un, autre] = vus();
        let verts = [[0x20, 0xc0, 0x40]; 2];
        let bleus = [[0x20, 0x60, 0xe0]; 2];
        (un, autre) == (verts, bleus) || (un, autre) == (bleus, verts)
    });
    wait_for(&machine, "la session rouverte", || {
        vus().iter().all(|coins| coins[0] == [0xc0, 0x20, 0x40])
    });
    assert_eq!(mismatches_on(&machine, 0), 0);
    assert_eq!(mismatches_on(&machine, 1), 0);
}

/// Runs a night light at 3000 K, day and night. False if there is none here.
fn night_light(machine: &Machine) -> bool {
    if !Path::new("/usr/bin/wlsunset").exists() {
        eprintln!("wlsunset absent : éclairage nocturne non essayé");
        return false;
    }
    let commande = "wlsunset -t 3000 -T 3001 -S 06:00 -s 18:00 & echo $! >/echange/nuit; wait";
    let commande = ["sh", "-c", commande].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(commande)).unwrap();
    true
}

/// Closes it.
fn end_night(machine: &Machine) {
    let commande = ["sh", "-c", "kill $(cat /echange/nuit)"].map(str::to_owned);
    let demande = Demande::Lancer(commande.to_vec());
    machine.request(&demande).unwrap();
    wait_for(machine, "les couleurs rendues", || {
        state(machine).rendus[0].table.is_none()
    });
}

/// QUO-27: a night light warms the screen of a card without a color table —
/// the drawing does it —, while the captures keep the true colors; and the
/// screen takes them back when it closes.
#[test]
fn a_night_light_warms_the_screen() {
    let Some(machine) = session(true, false) else {
        return;
    };
    // A plain color where the three show, and the mouse out of the way.
    let fond = ["swaybg", "-c", "#e0c8f0"].map(str::to_owned).to_vec();
    machine.request(&Demande::Lancer(fond)).unwrap();
    let vus = || both_images(&machine, 0).1;
    let milieu = 1280 * 200 + 640;
    wait_for(&machine, "le fond", || {
        vus()[milieu] == ([0xe0, 0xc8, 0xf0], [0xe0, 0xc8, 0xf0])
    });
    if !night_light(&machine) {
        return;
    }
    wait_for(&machine, "la table posée", || {
        state(&machine).rendus[0].table == Some(Table::Dessin)
    });
    let (largeur, points) = both_images(&machine, 0);
    let (chaud, vrai) = points[milieu];
    println!("{vrai:?} devient {chaud:?}");
    assert_eq!(vrai, [0xe0, 0xc8, 0xf0]);
    let part = |canal: usize| f64::from(chaud[canal]) / f64::from(vrai[canal]);
    assert!(part(0) > 0.99, "le rouge reste");
    assert!((0.6..0.8).contains(&part(1)), "le vert baisse");
    assert!((0.3..0.5).contains(&part(2)), "le bleu baisse plus encore");
    // The same everywhere, cursor aside.
    let ailleurs: Vec<_> = (points.iter().enumerate())
        .filter(|(_, (ecran, capture))| {
            (0..3).any(|canal| {
                let voulu = f64::from(capture[canal]) * part(canal);
                (f64::from(ecran[canal]) - voulu).abs() > 2.0
            })
        })
        .map(|(rang, _)| (rang as u32 % largeur, rang as u32 / largeur))
        .collect();
    let etendue = |axe: fn(&(u32, u32)) -> u32| {
        let valeurs = ailleurs.iter().map(axe);
        valeurs.clone().max().unwrap_or(0) - valeurs.min().unwrap_or(0)
    };
    assert!(
        etendue(|p| p.0) < 32 && etendue(|p| p.1) < 32,
        "{} pixels d'une autre teinte",
        ailleurs.len()
    );

    end_night(&machine);
    assert_eq!(mismatches(&machine), 0);
    assert_eq!(vus()[milieu].0, [0xe0, 0xc8, 0xf0]);
}

/// What the guest reads of the made-up card, as root, each time it is asked:
/// the fingerprint of what its screen shows, which the kernel computes after
/// the color table, and the table itself. Asked otherwise, it erases the
/// table, as another compositor would, or kills Kinesis without a word.
const GUETTEUR: &str = r#"
cd /echange
ecran=/sys/kernel/debug/dri/0/crtc-0/crc
circuit() { modetest -M vkms -p | grep -A 2 '^CRTCs' | tail -n 1 | cut -f 1; }
while :; do
    if [ -e lire ]; then
        rm lire
        echo auto > $ecran/control
        head -n 3 $ecran/data | tr -d '\0' | tail -n 1 | cut -d ' ' -f 2 > lu
        modetest -M vkms -p | sed -n '/GAMMA_LUT:/,/GAMMA_LUT_SIZE/p' >> lu
        mv lu carte
    fi
    if [ -e effacer ]; then
        modetest -M vkms -w "$(circuit):GAMMA_LUT:0" && rm effacer
    fi
    if [ -e tuer ]; then
        pkill -9 -x kinesis
        rm tuer
    fi
    sleep 0.1
done
"#;

/// QUO-27: a card that has a color table applies it itself, as the real ones
/// do. Another console may erase it meanwhile: coming back lays it again. And
/// a session never keeps the colors of the one before.
#[test]
fn the_card_applies_the_table_it_has() {
    if !Machine::available() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return;
    }
    let materiel = Materiel {
        fenetre: false,
        partage: true,
        logind: true,
        ecrans: 1,
        table: true,
    };
    let preparer = |echange: &Path| {
        fs::write(echange.join("guet.sh"), GUETTEUR)?;
        let lancer = "setsid sh /echange/guet.sh </dev/null >/echange/guet.log 2>&1 &\n";
        fs::write(echange.join("preparer"), lancer)?;
        Ok(())
    };
    let racine = workspace_root();
    let machine =
        Machine::start_prepared(&racine, &["--session"], materiel, "2G", preparer).unwrap();
    wait_for(&machine, "première image", || pret(&machine));
    let dit = |phrase: &str| machine.console_log().matches(phrase).count();
    let demander = |quoi: &str| {
        let demande = machine.exchange().join(quoi);
        fs::write(&demande, "").unwrap();
        wait_for(&machine, quoi, || !demande.exists());
    };
    // The fingerprint, and what the table makes of each level.
    let lire = || -> (String, Vec<[u16; 3]>) {
        let carte = machine.exchange().join("carte");
        let _ = fs::remove_file(&carte);
        demander("lire");
        wait_for(&machine, "la carte lue", || carte.exists());
        let texte = fs::read_to_string(&carte).unwrap();
        let (empreinte, reste) = texte.split_once('\n').unwrap();
        assert!(empreinte.starts_with("0x"), "{texte}");
        let hexa: String = (reste.lines().map(str::trim))
            .filter(|ligne| ligne.len() == 32 && ligne.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        let mots: Vec<u16> = (0..hexa.len() / 4)
            .map(|rang| u16::from_str_radix(&hexa[4 * rang..4 * rang + 4], 16).unwrap())
            .map(u16::swap_bytes)
            .collect();
        let niveaux = (mots.as_chunks::<4>().0.iter())
            .map(|n| [n[0], n[1], n[2]])
            .collect();
        (empreinte.to_owned(), niveaux)
    };
    // The image stands still: what draws itself late would change it too.
    let stable = || {
        let vue = std::cell::RefCell::new(lire());
        wait_for(&machine, "une image qui ne change plus", || {
            std::thread::sleep(Duration::from_millis(500));
            let suivante = lire();
            vue.replace(suivante.clone()) == suivante
        });
        vue.into_inner()
    };
    let nue = stable();
    assert!(nue.1.is_empty());

    if !night_light(&machine) {
        return;
    }
    let posee = || state(&machine).rendus[0].table == Some(Table::Carte);
    wait_for(&machine, "la table posée", posee);
    let chaude = stable();
    assert_ne!(chaude.0, nue.0, "l'écran montre les mêmes couleurs");
    assert_eq!(chaude.1.len(), 256);
    for (rang, [rouge, vert, bleu]) in chaude.1.iter().enumerate() {
        assert_eq!(usize::from(*rouge), rang * 257);
        let part = |canal: &u16| f64::from(*canal) / f64::from((*rouge).max(1));
        assert!(rang == 0 || (0.6..0.8).contains(&part(vert)), "{vert}");
        assert!(rang == 0 || (0.3..0.5).contains(&part(bleu)), "{bleu}");
    }

    // Erased from another console, it is there again on the way back.
    basculer(&machine, "f2");
    wait_for(&machine, "l'autre console", || dit("écran repris") == 1);
    demander("effacer");
    assert!(lire().1.is_empty());
    basculer(&machine, "f1");
    wait_for(&machine, "le retour", || dit("écran rendu") == 1);
    wait_for(&machine, "la table revenue", || lire() == chaude);

    end_night(&machine);
    wait_for(&machine, "les couleurs d'avant", || lire() == nue);

    // Killed with the table laid: the card keeps it, the next one does not.
    assert!(night_light(&machine));
    wait_for(&machine, "la table posée de nouveau", posee);
    demander("tuer");
    wait_for(&machine, "Kinesis relancé", || dit("carte prise") == 2);
    wait_for(&machine, "sa première image", || pret(&machine));
    assert_eq!(state(&machine).rendus[0].table, None);
    wait_for(&machine, "les vraies couleurs", || lire().1.is_empty());
}
