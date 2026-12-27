//! The X11 windows, through Xwayland (X11-1): tiled like the others, the
//! keyboard, the clipboard both ways, and nothing left running.

use std::io::Read;
use std::os::fd::AsFd;
use std::path::Path;
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use crate::banc::{Banc, wait_for};

mod client_x11;
mod glisser;
mod menus;
mod presse;
mod reprise;

fn atome_de(connexion: &x11rb::rust_connection::RustConnection, nom: &str) -> u32 {
    client_x11::atome(connexion, nom).unwrap()
}

/// True when the machine can play the tests: the external program Xwayland
/// is there. Without it, the essais say so and give up honestly.
pub fn disponible() -> bool {
    if Path::new("/usr/sbin/Xwayland").exists() || Path::new("/usr/bin/Xwayland").exists() {
        return true;
    }
    eprintln!("X11 non essayé : le programme Xwayland est absent");
    false
}

/// The X display this bench serves: the lock files of X11 name the pid of
/// the compositor that holds them.
fn display_of(banc: &Banc) -> u32 {
    let limite = Instant::now() + Duration::from_secs(15);
    while Instant::now() < limite {
        for numero in 0..33u32 {
            let Ok(texte) = std::fs::read_to_string(format!("/tmp/.X{numero}-lock")) else {
                continue;
            };
            if texte.trim().parse::<u32>() == Ok(banc.pid()) {
                return numero;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("X11 : aucun display n'apparaît pour ce banc");
}

/// The Xwayland processes still alive whose parent is the compositor of
/// this bench.
fn xwayland_de(banc: &Banc) -> Vec<u32> {
    let mut vivants = Vec::new();
    let Ok(entrees) = std::fs::read_dir("/proc") else {
        return vivants;
    };
    for entree in entrees.flatten() {
        let Ok(numero) = entree.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{numero}/stat")) else {
            continue;
        };
        // The name between the parentheses may contain anything.
        let Some((_, reste)) = stat.split_once(") ") else {
            continue;
        };
        let Some(parent) = reste
            .split_whitespace()
            .nth(1)
            .and_then(|p| p.parse::<u32>().ok())
        else {
            continue;
        };
        if parent != banc.pid() {
            continue;
        }
        let Ok(comm) = std::fs::read_to_string(format!("/proc/{numero}/comm")) else {
            continue;
        };
        if comm.trim() == "Xwayland" {
            vivants.push(numero);
        }
    }
    vivants
}

/// A clipboard manager of the bench: it sees the selection, offers one, and
/// reads what it is given.
struct Presse {
    connexion: Connection,
    file: wayland_client::EventQueue<EtatPresse>,
    etat: EtatPresse,
}

/// The state of the clipboard client.
#[derive(Default)]
struct EtatPresse {
    siege: Option<WlSeat>,
    gestionnaire: Option<ZwlrDataControlManagerV1>,
    appareil: Option<ZwlrDataControlDeviceV1>,
    /// The text this client gives away.
    contenu: Option<String>,
    /// The mimes of the last offer the device showed.
    offres: Vec<String>,
    /// The offer of the selection, when one reached this device.
    offerte: Option<ZwlrDataControlOfferV1>,
}

impl Presse {
    /// A client that sees the clipboard of the bench.
    fn open(socket: &Path) -> Self {
        let flux = std::os::unix::net::UnixStream::connect(socket).unwrap();
        let connexion = Connection::from_socket(flux).unwrap();
        let (globales, mut file) =
            wayland_client::globals::registry_queue_init::<EtatPresse>(&connexion).unwrap();
        let mut etat = EtatPresse::default();
        let poignee = file.handle();
        let siege: WlSeat = globales.bind(&poignee, 1..=8, ()).unwrap();
        let gestionnaire: ZwlrDataControlManagerV1 = globales.bind(&poignee, 1..=2, ()).unwrap();
        etat.siege = Some(siege.clone());
        etat.gestionnaire = Some(gestionnaire.clone());
        file.roundtrip(&mut etat).unwrap();
        etat.appareil = Some(gestionnaire.get_data_device(&siege, &poignee, ()));
        file.roundtrip(&mut etat).unwrap();
        Self {
            connexion,
            file,
            etat,
        }
    }

    /// Offers this text on the clipboard.
    fn offre(&mut self, texte: &str) {
        let poignee = self.file.handle();
        let source = self
            .etat
            .gestionnaire
            .as_ref()
            .unwrap()
            .create_data_source(&poignee, ());
        source.offer("text/plain".into());
        source.offer("text/plain;charset=utf-8".into());
        self.etat.contenu = Some(texte.to_owned());
        self.etat
            .appareil
            .as_ref()
            .unwrap()
            .set_selection(Some(&source));
        self.file.roundtrip(&mut self.etat).unwrap();
    }

    /// Waits for the selection to reach this device with an offer of text.
    fn attend(&mut self) {
        let limite = Instant::now() + Duration::from_secs(5);
        loop {
            let prete = self.etat.offerte.is_some()
                && self.etat.offres.iter().any(|m| m.starts_with("text/plain"));
            if prete {
                return;
            }
            self.file.roundtrip(&mut self.etat).unwrap();
            assert!(
                Instant::now() < limite,
                "aucune offre de texte : {:?}",
                self.etat.offres
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Reads what the current offer gives.
    fn lit(&mut self) -> String {
        self.attend();
        let mime = self
            .etat
            .offres
            .iter()
            .find(|m| m.starts_with("text/plain"))
            .unwrap()
            .clone();
        let (lecture, ecriture) = rustix::pipe::pipe().unwrap();
        self.etat
            .offerte
            .as_ref()
            .unwrap()
            .receive(mime, ecriture.as_fd());
        self.connexion.flush().unwrap();
        self.file.roundtrip(&mut self.etat).unwrap();
        drop(ecriture);
        let mut texte = String::new();
        std::fs::File::from(lecture)
            .read_to_string(&mut texte)
            .unwrap();
        texte
    }
}

impl Dispatch<WlRegistry, wayland_client::globals::GlobalListContents> for EtatPresse {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &wayland_client::globals::GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for EtatPresse {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wayland_client::protocol::wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(EtatPresse: ignore ZwlrDataControlManagerV1);

impl Dispatch<ZwlrDataControlSourceV1, ()> for EtatPresse {
    fn event(
        etat: &mut Self,
        _: &ZwlrDataControlSourceV1,
        evenement: zwlr_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The compositor asks for the bytes of the selection we offered.
        if let (zwlr_data_control_source_v1::Event::Send { fd, .. }, Some(texte)) =
            (evenement, etat.contenu.as_deref())
        {
            use std::io::Write as _;
            let mut sortie = std::fs::File::from(fd);
            let _ = sortie.write_all(texte.as_bytes());
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for EtatPresse {
    wayland_client::event_created_child!(
        EtatPresse,
        ZwlrDataControlDeviceV1,
        [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
        ]
    );

    fn event(
        etat: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        evenement: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            zwlr_data_control_device_v1::Event::DataOffer { .. } => {
                // A fresh offer starts: the mimes follow.
                etat.offres = Vec::new();
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                etat.offerte = id;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for EtatPresse {
    fn event(
        etat: &mut Self,
        _: &ZwlrDataControlOfferV1,
        evenement: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = evenement {
            etat.offres.push(mime_type);
        }
    }
}

/// The literal essai of the ticket: an X11 window lives like the others —
/// tiled, named, typed into, sharing the clipboard both ways — and nothing
/// stays behind.
#[test]
fn une_fenetre_x11_vit_comme_les_autres() {
    if !disponible() {
        return;
    }
    let banc = Banc::sized_with_x11("1280x800", "");
    let display = display_of(&banc);
    let mut client = client_x11::ClientX11::open(display, "X11Essai").expect("client X11 ouvert");

    // It shows up, tiled, with its class in the eyes of hyprctl.
    wait_for("la fenêtre X11 est affichée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "X11Essai")
    });
    let fenetre = banc
        .state()
        .fenetres
        .iter()
        .find(|f| f.application == "X11Essai")
        .unwrap()
        .clone();
    assert_eq!(fenetre.etat, kinesis_ipc::EtatFenetre::Rangee);
    assert!(fenetre.active, "la fenêtre X11 a le clavier");
    let clients = hyprctl_clients(&banc);
    assert!(
        clients.contains(r#""initialClass": "X11Essai""#),
        "{clients}"
    );
    assert!(clients.contains(r#""xwayland": true"#), "{clients}");

    // Its place is the tile a Wayland window would take: it goes away, the
    // witness comes at the same place.
    let tuile = [
        fenetre.position.0,
        fenetre.position.1,
        fenetre.taille.0,
        fenetre.taille.1,
    ];
    client.ferme();
    wait_for("la fenêtre X11 est fermée", || {
        !banc
            .state()
            .fenetres
            .iter()
            .any(|f| f.application == "X11Essai")
    });
    let temoin = banc.tile("temoin");
    let places = banc.place("temoin");
    drop(temoin);
    assert_eq!(places, tuile, "la fenêtre X11 avait la tuile du plan");

    // Opened again for the rest: the keyboard, then the selections.
    let client = client_x11::ClientX11::open(display, "X11Essai").expect("client X11 ouvert");
    wait_for("la fenêtre X11 est affichée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "X11Essai")
    });
    wait_for("elle a le clavier", || {
        banc.active().as_deref() == Some("X11Essai")
    });
    let codes = |mot: &str| -> Vec<u32> {
        let table = client_x11::touches();
        mot.chars()
            .map(|lettre| {
                table
                    .iter()
                    .find(|(_, sienne)| *sienne == lettre)
                    .unwrap_or_else(|| panic!("touche absente : {lettre}"))
                    .0
            })
            .collect()
    };
    // Typed one by one, like a real typist. Under the load of the whole
    // suite, the first letters may land before Xwayland gave the keyboard
    // to the window: whatever stalled short of the word, we type again.
    let cible = "bonjour";
    let limite = Instant::now() + Duration::from_secs(20);
    let mut recu;
    let mut depuis = Instant::now();
    loop {
        recu = client.partage.lock().unwrap().frappe.clone();
        if recu == cible {
            break;
        }
        assert!(Instant::now() < limite, "frappe reçue : {recu}");
        // Under the load of the whole suite, the letters may land before
        // Xwayland gave the keyboard to the window: whatever stalled short
        // of the word, we type again.
        if depuis.elapsed() > Duration::from_secs(2) {
            for code in codes(cible) {
                banc.key(code, true);
                banc.key(code, false);
            }
            depuis = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    wait_for("le titre a suivi", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "X11Essai" && f.titre == "bonjour")
    });

    // X11 towards Wayland: the reader of the bench receives our offer.
    client.offre("texte depuis X11");
    let mut presse = Presse::open(&banc.dossier.join("wayland-1"));
    let lu = presse.lit();
    assert_eq!(lu, "texte depuis X11");

    // Wayland towards X11: the client receives the offer of the bench. The
    // manager is dispatched while waiting: the compositor asks it for the
    // bytes of the selection, through its `send`.
    presse.offre("texte depuis Wayland");
    client.demande_presse();
    let limite = Instant::now() + Duration::from_secs(5);
    loop {
        presse.file.roundtrip(&mut presse.etat).unwrap();
        let partage = client.partage.lock().unwrap();
        if partage.presse_repondu && !partage.presse.is_empty() {
            assert_eq!(partage.presse, "texte depuis Wayland");
            break;
        }
        assert!(
            Instant::now() < limite,
            "l'offre Wayland n'arrive pas au client X11"
        );
        drop(partage);
        std::thread::sleep(Duration::from_millis(20));
    }

    // Nothing stays behind: the Xwayland of this bench dies with it.
    let vivants = xwayland_de(&banc);
    assert!(!vivants.is_empty(), "Xwayland sert ce banc");
    drop(presse);
    drop(client);
    drop(banc);
    let limite = Instant::now() + Duration::from_secs(5);
    loop {
        let restants: Vec<String> = vivants
            .iter()
            .filter(|pid| Path::new(format!("/proc/{pid}").as_str()).exists())
            .map(|pid| pid.to_string())
            .collect();
        if restants.is_empty() {
            break;
        }
        assert!(Instant::now() < limite, "Xwayland fuit : {restants:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A program launched with the session, before Xwayland serves, finds its
/// display all the same: it waits at its door.
#[test]
fn a_program_launched_early_finds_x11() {
    if !disponible() {
        return;
    }
    let banc = Banc::sized_with_x11("1280x800", "");
    let dit = banc.dossier.join("display");
    let commande = format!("echo $DISPLAY > {}", dit.display());
    let commande = ["sh", "-c", &commande].map(str::to_owned).into();
    banc.request(&kinesis_ipc::Demande::Lancer(commande));
    wait_for("le programme", || {
        std::fs::read_to_string(&dit).is_ok_and(|dit| dit.ends_with('\n'))
    });
    let dit = std::fs::read_to_string(&dit).unwrap();
    assert_eq!(dit.trim(), format!(":{}", display_of(&banc)));
    let client = client_x11::ClientX11::open(display_of(&banc), "tot").unwrap();
    wait_for("une fenêtre X11 précoce", || {
        banc.active().as_deref() == Some("tot")
    });
    drop(client);
}

/// The sharpness: at a fractional scale, the X11 window keeps its raw
/// pixels — the server window has the size of the tile, not of the tile
/// times the scale.
#[test]
fn nette_a_lechelle_fractionnaire() {
    if !disponible() {
        return;
    }
    let banc = Banc::sized_with_x11("1280x800@1.25", "");
    let display = display_of(&banc);
    let client = client_x11::ClientX11::open(display, "X11Net").expect("client X11 ouvert");
    wait_for("la fenêtre X11 est affichée", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application == "X11Net")
    });
    let place = banc.place("X11Net");
    let [_, _, l, h] = place;
    let limite = Instant::now() + Duration::from_secs(5);
    let taille = loop {
        let partage = client.partage.lock().unwrap();
        if let Some(taille) = partage.taille {
            break taille;
        }
        drop(partage);
        assert!(
            Instant::now() < limite,
            "la taille du serveur X11 ne vient pas"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        taille,
        (l as u32, h as u32),
        "les pixels bruts de X11 gardent la taille logique de la tuile"
    );
    drop(client);
    drop(banc);
}

/// Asks the hyprctl socket of this bench for its clients, in JSON.
fn hyprctl_clients(banc: &Banc) -> String {
    let mut dossiers: Vec<_> = std::fs::read_dir(banc.dossier.join("hypr"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    dossiers.sort_by_key(|entree| entree.file_name());
    let maison = dossiers.last().unwrap().path();
    let mut flux = std::os::unix::net::UnixStream::connect(maison.join(".socket.sock")).unwrap();
    use std::io::Write;
    flux.write_all(b"j/clients").unwrap();
    flux.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}
