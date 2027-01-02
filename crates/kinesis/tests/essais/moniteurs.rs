//! The monitors (AFF-2): several outputs at once, each one standing for a
//! screen of the plan; unplugging one loses no window; fractional scales and
//! rotations are said by `hyprctl monitors` and really rendered.

use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use kinesis_banc::{Fenetre, Oracle};
use kinesis_ipc::{Demande, Reponse};
use serde_json::Value;

use crate::banc::{Banc, Image, wait_for};

const PATIENCE: Duration = Duration::from_secs(5);

/// Kinesis's request socket, the way `hyprctl` reaches it.
pub(crate) struct Instance(PathBuf);

impl Instance {
    /// Kinesis's one, in the bench's folder.
    pub(crate) fn from_bench(banc: &Banc) -> Self {
        let mut instances = fs::read_dir(banc.dossier.join("hypr")).unwrap().flatten();
        let instance = instances
            .find(|instance| {
                instance
                    .file_name()
                    .to_string_lossy()
                    .starts_with("kinesis")
            })
            .unwrap();
        Self(instance.path())
    }

    /// A whole request, its whole answer.
    fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// `j/monitors`: the monitors, as JSON.
    /// What is told to whoever listens, from now on.
    pub(crate) fn listen(&self) -> UnixStream {
        UnixStream::connect(self.0.join(".socket2.sock")).unwrap()
    }

    fn monitors(&self) -> Vec<Value> {
        serde_json::from_str(&self.request("j/monitors")).unwrap()
    }

    /// `j/workspaces`: the counted screens, as JSON.
    fn workspaces(&self) -> Vec<Value> {
        serde_json::from_str(&self.request("j/workspaces")).unwrap()
    }

    /// `j/clients`: the shown windows, as JSON.
    fn clients(&self) -> Vec<Value> {
        serde_json::from_str(&self.request("j/clients")).unwrap()
    }
}

/// The `(name, x, scale, transform)` of each monitor, told briefly.
fn told(moniteurs: &[Value]) -> Vec<(String, i64, f64, i64)> {
    moniteurs
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap().into(),
                m["x"].as_i64().unwrap(),
                m["scale"].as_f64().unwrap(),
                m["transform"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// Captures one output of the bench: width, height, RGBA pixels.
fn capture(banc: &Banc, ecran: u32) -> Image {
    let fichier = banc.dossier.join(format!("capture-{ecran}.png"));
    assert_eq!(
        banc.request(&Demande::CaptureEcran {
            ecran,
            fichier: fichier.clone(),
        }),
        Reponse::Fait
    );
    Image::load(&fichier)
}

/// Looks for a client's image in a capture, to the pixel and with no
/// tolerance, within one pixel around this spot.
fn find_image(vue: &Image, client: &Image, autour: (i32, i32)) -> Option<(i32, i32)> {
    let ligne = |image: &Image, x: i32, y: i32, largeur: u32| {
        let debut = (y as usize * image.largeur as usize + x as usize) * 4;
        image.pixels[debut..debut + largeur as usize * 4].to_vec()
    };
    (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (autour.0 + dx, autour.1 + dy)))
        .find(|&(x, y)| {
            (0..client.hauteur as i32).all(|j| {
                ligne(vue, x, y + j, client.largeur) == ligne(client, 0, j, client.largeur)
            })
        })
}

/// A bench with two screens, a window on each one, and the view back on the
/// first screen. The windows come back: they must outlive the helper.
fn two_screens() -> (Banc, Instance, Fenetre, Fenetre) {
    let banc = Banc::screens("1280x800", 2, "");
    let a = banc.window("a", (300, 200));
    // To the second screen of the plan, that the second output shows: an
    // empty screen is reached by its number, not by the neighbor keys.
    let to_second = Demande::Ecran {
        colonne: 1,
        ligne: 0,
    };
    banc.request(&to_second);
    wait_for("la vue est arrivée sur le second écran", || {
        !banc.state().en_mouvement && banc.state().numero == 2
    });
    let b = banc.window("b", (400, 300));
    banc.request(&Demande::Ecran {
        colonne: 0,
        ligne: 0,
    });
    wait_for("la vue est revenue", || !banc.state().en_mouvement);
    let lui = Instance::from_bench(&banc);
    (banc, lui, a, b)
}

#[test]
fn two_screens_of_the_plan_stand_on_two_monitors() {
    let (banc, lui, _a, _b) = two_screens();
    let moniteurs = lui.monitors();
    assert_eq!(
        told(&moniteurs),
        vec![
            ("KINESIS-1".into(), 0, 1.0, 0),
            ("KINESIS-2".into(), 1280, 1.0, 0),
        ]
    );
    assert_eq!(moniteurs[0]["activeWorkspace"]["id"], 1);
    assert_eq!(moniteurs[1]["activeWorkspace"]["id"], 2);
    assert_eq!(moniteurs[0]["focused"], true);
    assert_eq!(moniteurs[1]["focused"], false);
    // Two windows, one per screen, and each one counted on its monitor.
    let etat = banc.state();
    assert_eq!(
        etat.fenetres.iter().map(|f| f.ecran).collect::<Vec<_>>(),
        vec![Some(1), Some(2)]
    );
    let clients = lui.clients();
    assert_eq!(clients.len(), 2);
    assert_eq!(clients[0]["monitor"], 0);
    assert_eq!(clients[1]["monitor"], 1);
    let workspaces: Vec<_> = lui
        .workspaces()
        .iter()
        .map(|w| (w["id"].as_i64(), w["monitor"].as_str().map(str::to_owned)))
        .collect();
    assert_eq!(
        workspaces,
        vec![
            (Some(1), Some("KINESIS-1".into())),
            (Some(2), Some("KINESIS-2".into()))
        ]
    );
}

/// The panel covers the monitor the settings name, turned with it. A finger
/// there leaves the mouse on its own monitor.
#[test]
fn a_finger_touches_the_monitor_of_its_panel() {
    let (banc, lui, _a, _b) = two_screens();
    let active = || banc.active();
    assert_eq!(active().as_deref(), Some("a"));
    let souris = lui.request("cursorpos");
    let toucher = |x: f64, y: f64| {
        for place in [Some((x, y)), None] {
            let demande = Demande::Toucher { doigt: 0, place };
            assert_eq!(banc.request(&demande), Reponse::Fait);
        }
    };
    let regler = |champs: &str| {
        let lua = format!("eval hl.config({{ input = {{ touchdevice = {{ {champs} }} }} }})");
        assert_eq!(lui.request(&lua).trim(), "ok");
    };
    // By default, the first monitor: its own window is there already.
    toucher(0.5, 0.5);
    assert_eq!(active().as_deref(), Some("a"));
    regler("output = 'KINESIS-2'");
    toucher(0.5, 0.5);
    wait_for("la fenêtre du second écran", || {
        active().as_deref() == Some("b")
    });
    assert_eq!(lui.request("cursorpos"), souris, "la souris a bougé");
    // A monitor that is off is touched by nobody.
    regler("output = 'KINESIS-9'");
    toucher(0.5, 0.5);
    assert_eq!(active().as_deref(), Some("b"));
}

#[test]
fn unplugging_a_monitor_loses_no_window() {
    let (banc, lui, _a, _b) = two_screens();
    // The view stays on the second screen: it is the one being unplugged.
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est de retour sur le second écran", || {
        !banc.state().en_mouvement && banc.state().numero == 2
    });
    let avant = banc.state();
    assert_eq!(avant.fenetres.len(), 2);
    assert_eq!(
        banc.request(&Demande::EcranRetirer { ecran: 2 }),
        Reponse::Fait
    );
    wait_for("l'écran est retiré", || lui.monitors().len() == 1);
    // Every window is still there: its workspace waits, hidden, on the
    // monitor that remains, like in Hyprland.
    let apres = banc.state();
    assert_eq!(apres.fenetres.len(), 2, "aucune fenêtre perdue");
    let ecrans: Vec<_> = apres.fenetres.iter().map(|f| f.ecran).collect();
    assert_eq!(ecrans, [Some(1), Some(2)]);
    // Their sizes are unchanged: nothing was squashed into nothing.
    for (avant, apres) in avant.fenetres.iter().zip(&apres.fenetres) {
        assert_eq!(
            (avant.application.as_str(), avant.taille),
            (apres.application.as_str(), apres.taille),
            "la fenêtre {} a gardé sa taille",
            avant.application
        );
    }
    // The focus went back to a living screen, on a living window.
    assert_eq!(apres.numero, 1);
    assert_eq!(apres.ecran, (0, 0));
    assert!(
        apres.fenetres.iter().any(|f| f.active),
        "le focus est vivant"
    );
    // `hyprctl clients` says them all, on the monitor that remains.
    let clients = lui.clients();
    assert_eq!(clients.len(), 2);
    assert!(clients.iter().all(|c| c["monitor"] == 0));
    let workspaces = lui.workspaces();
    assert_eq!(workspaces.len(), 2);
    assert!(workspaces.iter().all(|w| w["monitor"] == "KINESIS-1"));
    // Plugging it back in: its workspace returns to it, with its window.
    assert_eq!(banc.request(&Demande::EcranAjouter), Reponse::Fait);
    wait_for("l'écran est revenu", || lui.monitors().len() == 2);
    let moniteurs = lui.monitors();
    assert_eq!(
        told(&moniteurs),
        vec![
            ("KINESIS-1".into(), 0, 1.0, 0),
            ("KINESIS-2".into(), 1280, 1.0, 0)
        ]
    );
    assert_eq!(moniteurs[1]["activeWorkspace"]["id"], 2);
    assert_eq!(lui.clients()[1]["monitor"], 1);
    // A stranger is refused. The main one leaves like any other, and the
    // last one stays.
    let retirer = |ecran| banc.request(&Demande::EcranRetirer { ecran });
    assert!(matches!(retirer(9), Reponse::Erreur(_)));
    assert_eq!(retirer(1), Reponse::Fait);
    wait_for("le premier écran est retiré", || {
        lui.monitors().len() == 1
    });
    assert_eq!(banc.state().numero, 2);
    assert_eq!(told(&lui.monitors()), [("KINESIS-2".into(), 0, 1.0, 0)]);
    let clients = lui.clients();
    assert!(clients.iter().all(|c| c["monitor"] == 0), "{clients:?}");
    assert_eq!(clients.len(), 2);
    assert!(matches!(retirer(2), Reponse::Erreur(_)));
}

/// The nested Kinesis of the bench: a real client, which knows how to say,
/// to the pixel, the image it rendered.
struct Nested<'a> {
    banc: &'a Banc,
    socket: PathBuf,
    fichier: PathBuf,
}

impl<'a> Nested<'a> {
    /// Launches one on the active screen.
    fn launch(banc: &'a Banc) -> Self {
        banc.request(&Demande::Lancer(vec![env!("CARGO_BIN_EXE_kinesis").into()]));
        let socket = banc.dossier.join("kinesis-wayland-2.sock");
        let fichier = banc.dossier.join("client.png");
        wait_for("la fenêtre imbriquée est là", || {
            banc.state().fenetres.len() == 3
        });
        Self {
            banc,
            socket,
            fichier,
        }
    }

    /// Its window: the one that is neither "a" nor "b".
    fn place(&self) -> (i32, i32) {
        let etat = self.banc.state();
        let nested = etat
            .fenetres
            .iter()
            .find(|f| f.application != "a" && f.application != "b")
            .unwrap();
        nested.position
    }

    /// The image it rendered itself, at its own scale.
    fn image(&self) -> Image {
        kinesis_ipc::request(&self.socket, &Demande::Capture(self.fichier.clone())).unwrap();
        Image::load(&self.fichier)
    }
}

#[test]
fn a_fractional_scale_says_and_renders_on_the_second_monitor() {
    const V: u32 = 47;
    let (banc, lui, _a, _b) = two_screens();
    // The client opens on the second screen, and floats: the view of this
    // one is smaller than the cell, and the whole image must fit in it.
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est sur le second écran", || {
        banc.state().numero == 2
    });
    let nested = Nested::launch(&banc);
    banc.alt(&[V]);
    wait_for("la fenêtre imbriquée flotte", || {
        banc.state()
            .fenetres
            .iter()
            .any(|f| f.application != "a" && f.application != "b" && f.taille == (768, 520))
    });
    // At scale 1.25, the second monitor sees 1024 × 640 of the plane: the
    // cell (1, 0) stands centered in it, at (1400, 0).
    assert_eq!(
        banc.request(&Demande::EcranRegler {
            ecran: 2,
            echelle: Some(1.25),
            transform: None,
        }),
        Reponse::Fait
    );
    wait_for("l'échelle est dite", || {
        lui.monitors().iter().any(|m| m["scale"] == 1.25)
    });
    assert_eq!(lui.monitors()[1]["activeWorkspace"]["id"], 2);
    // The client re-renders itself at the scale of its monitor: its own
    // image grows by as much.
    wait_for("la fenêtre imbriquée a suivi l'échelle", || {
        nested.image().largeur == 960
    });
    // Its image falls on the pixels of the second monitor: each of its
    // pixels on one of the screen, at the place the view puts it.
    let vue = (1528, 80); // the corner of the 1024 × 640 view on the plane
    let on_pixel = |(x, y): (i32, i32)| {
        (
            ((f64::from(x - vue.0)) * 1.25).round() as i32,
            ((f64::from(y - vue.1)) * 1.25).round() as i32,
        )
    };
    // The client has drawn its new image before the screen shows it: under
    // load, a capture may still hold the frame before.
    wait_for("l'image du client est nette à 1.25", || {
        let around = on_pixel(nested.place());
        let rendered = nested.image();
        let seen = capture(&banc, 2);
        assert_eq!((seen.largeur, seen.hauteur), (1280, 800));
        find_image(&seen, &rendered, around).is_some()
    });
}

#[test]
fn a_rotation_says_and_renders_turned() {
    const V: u32 = 47;
    let (banc, lui, _a, _b) = two_screens();
    let en_boite = |nom: &str| {
        let boite = |c: &Value| (c["at"].clone(), c["size"].clone());
        let clients = lui.clients();
        boite(clients.iter().find(|c| c["class"] == nom).unwrap())
    };
    let premiere = en_boite("a");
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est sur le second écran", || {
        !banc.state().en_mouvement && banc.state().numero == 2
    });
    banc.alt(&[V]);
    wait_for("la fenêtre est en tuile", || {
        banc.state().fenetres[1].taille.0 > 1000
    });
    // Nothing else may change between the two captures: the same scene, seen
    // turned.
    let straight = capture(&banc, 2);
    assert_eq!((straight.largeur, straight.hauteur), (1280, 800));
    assert_eq!(
        banc.request(&Demande::EcranRegler {
            ecran: 2,
            echelle: None,
            transform: Some(1),
        }),
        Reponse::Fait
    );
    wait_for("la rotation est dite", || {
        lui.monitors().iter().any(|m| m["transform"] == 1)
    });
    // The panel keeps its pixels, and its view stands upright: the tiled
    // window fills it in height, like on a monitor of Hyprland.
    wait_for("la fenêtre prend la hauteur", || {
        let etat = banc.state();
        let b = etat.fenetres.iter().find(|f| f.application == "b");
        b.is_some_and(|b| b.taille.1 > 1200 && b.taille.0 < 800)
    });
    // The other monitor did not change: its floating window did not move.
    assert_eq!(en_boite("a"), premiere);
    let lui_dit = &lui.monitors()[1];
    assert_eq!(
        (&lui_dit["width"], &lui_dit["height"]),
        (&1280.into(), &800.into())
    );
    let client = lui
        .clients()
        .into_iter()
        .find(|c| c["class"] == "b")
        .unwrap();
    // Where it stands on its view: `at` counts from the corner of the layout.
    let coin = (
        client["at"][0].as_i64().unwrap() - 1280,
        client["at"][1].as_i64().unwrap(),
    );
    let turned = capture(&banc, 2);
    assert_eq!((turned.largeur, turned.hauteur), (1280, 800));
    // `Transform::_90`: the pixel (x, y) of the view shows at (y, l - 1 - x)
    // of the panel. The client draws 400 × 300 from the corner of its tile.
    let vu = |x: i64, y: i64| turned.pixel((coin.1 + y) as u32, (799 - coin.0 - x) as u32);
    let dedans = vu(200, 150);
    for (x, y) in [(10, 10), (390, 10), (10, 290), (390, 290)] {
        assert_eq!(vu(x, y), dedans, "({x}, {y})");
    }
    for (x, y) in [(-4, 150), (410, 150), (200, -4), (200, 310)] {
        assert_ne!(vu(x, y), dedans, "({x}, {y})");
    }
    // Back to normal: the same image as at the beginning.
    assert_eq!(
        banc.request(&Demande::EcranRegler {
            ecran: 2,
            echelle: None,
            transform: Some(0),
        }),
        Reponse::Fait
    );
    let restored = capture(&banc, 2);
    assert_eq!((restored.largeur, restored.hauteur), (1280, 800));
    let wrong = straight
        .pixels
        .iter()
        .zip(&restored.pixels)
        .filter(|(a, b)| a.abs_diff(**b) > 3)
        .count();
    assert!(wrong < straight.pixels.len() / 1000, "l'image est revenue");
    // The mirror of wl_output is said too.
    assert_eq!(
        banc.request(&Demande::EcranRegler {
            ecran: 2,
            echelle: None,
            transform: Some(4),
        }),
        Reponse::Fait
    );
    wait_for("le miroir est dit", || {
        lui.monitors().iter().any(|m| m["transform"] == 4)
    });
}

#[test]
fn a_mirror_shows_the_same_screen_on_two_outputs() {
    let (banc, lui, _a, _b) = two_screens();
    assert_eq!(
        banc.request(&Demande::EcranMiroir { ecran: 2 }),
        Reponse::Fait
    );
    wait_for("le miroir est branché", || lui.monitors().len() == 3);
    let moniteurs = lui.monitors();
    let noms = [
        moniteurs[1]["name"].as_str().unwrap(),
        moniteurs[2]["name"].as_str().unwrap(),
    ];
    assert_eq!(noms, ["KINESIS-2", "KINESIS-3"]);
    // Both outputs show the same screen of the plan, and say it.
    assert_eq!(moniteurs[1]["activeWorkspace"]["id"], 2);
    assert_eq!(moniteurs[2]["activeWorkspace"]["id"], 2);
    assert_eq!(moniteurs[2]["mirrorOf"], "KINESIS-2");
    assert_eq!(moniteurs[1]["mirrorOf"], "none");
    // Both render it: the same image, each one into its own buffer.
    let straight = capture(&banc, 2);
    let other = capture(&banc, 3);
    assert_eq!(
        (straight.largeur, straight.hauteur),
        (other.largeur, other.hauteur)
    );
    let wrong = straight
        .pixels
        .iter()
        .zip(&other.pixels)
        .filter(|(a, b)| a.abs_diff(**b) > 3)
        .count();
    assert!(
        wrong < straight.pixels.len() / 1000,
        "les deux écrans montrent la même case"
    );
    // Unplugging the mirror keeps the screen and its windows.
    banc.request(&Demande::Ecran {
        colonne: 1,
        ligne: 0,
    });
    wait_for("la vue est sur le second écran", || {
        banc.state().numero == 2
    });
    let _c = banc.window("c", (400, 300));
    banc.request(&Demande::Ecran {
        colonne: 0,
        ligne: 0,
    });
    wait_for("la vue est revenue", || !banc.state().en_mouvement);
    assert_eq!(
        banc.request(&Demande::EcranRetirer { ecran: 3 }),
        Reponse::Fait
    );
    wait_for("le miroir est débranché", || lui.monitors().len() == 2);
    let etat = banc.state();
    assert_eq!(etat.fenetres.len(), 3);
    assert!(
        etat.fenetres
            .iter()
            .any(|f| f.application == "c" && f.ecran == Some(2)),
        "l'écran 2 vit encore"
    );
    assert!(lui.workspaces().iter().any(|w| w["id"] == 2));
}

/// The `hl.monitor` blocks of the configuration (AFF-2, LUA-4): the ones
/// that name a screen of the bench decide it, the others stand in the
/// state with what they ask — the way Hyprland keeps a monitor its rule
/// disabled in `hyprctl monitors`.
#[test]
fn the_monitors_of_the_configuration_stand_in_the_state() {
    let banc = Banc::with_config(
        "1280x800",
        r#"
        hl.monitor({ output = "DP-5", mode = "2560x1440@59.95", position = "2560x-560", scale = 1.6, transform = 1, vrr = 2 })
        hl.monitor({ output = "OFF", disabled = true })
        hl.monitor({ output = "KINESIS-1", scale = 1.25, vrr = 1, bitdepth = 10, cm = "hdr" })"#,
    );
    assert_eq!(banc.state().erreur, None, "aucune faute de configuration");
    let lui = Instance::from_bench(&banc);
    // The rule that names an output of the bench applies: its scale is
    // rendered, its vrr, its ten bits and its color mode ride the
    // decisions of the image.
    wait_for("l'échelle de la règle est rendue", || {
        lui.monitors().iter().any(|m| m["scale"] == 1.25)
    });
    wait_for("les décisions disent la règle", || {
        let rendus = &banc.state().rendus;
        rendus[0].vrr_voulu && rendus[0].dix_bits_voulu && rendus[0].hdr_voulu
    });
    // The screens that are not there are said after the outputs, with what
    // their rule asks.
    let moniteurs = lui.monitors();
    assert_eq!(moniteurs[0]["name"], "KINESIS-1");
    let dp5 = moniteurs
        .iter()
        .find(|m| m["name"] == "DP-5")
        .unwrap_or_else(|| panic!("le moniteur configuré est dit : {moniteurs:?}"));
    assert_eq!(dp5["width"], 2560);
    assert_eq!(dp5["height"], 1440);
    assert_eq!(dp5["refreshRate"], 59.95);
    assert_eq!(dp5["x"], 2560);
    assert_eq!(dp5["y"], -560);
    assert_eq!(dp5["scale"], 1.6);
    assert_eq!(dp5["transform"], 1);
    assert_eq!(dp5["disabled"], false);
    let off = moniteurs
        .iter()
        .find(|m| m["name"] == "OFF")
        .unwrap_or_else(|| panic!("le moniteur éteint est dit : {moniteurs:?}"));
    assert_eq!(off["disabled"], true);
    // The text says them the same way.
    let dits = lui.request("monitors");
    assert!(dits.contains("Monitor DP-5"), "{dits}");
    assert!(dits.contains("disabled: true"), "{dits}");
}

/// The rules place the monitors (QUO-23): one turned, another above the
/// origin, and the one without a place at the right of them. The mouse
/// follows the layout they draw.
#[test]
fn the_rules_place_the_monitors() {
    let banc = Banc::with_config_and_screens(
        "1280x800",
        3,
        r#"
        hl.monitor({ output = "KINESIS-1", position = "0x0", scale = 1 })
        hl.monitor({ output = "KINESIS-3", position = "1280x-240", scale = 1, transform = 1 })"#,
    );
    let lui = Instance::from_bench(&banc);
    let places = || -> Vec<_> {
        let moniteurs = lui.monitors();
        let place = |m: &Value| (m["x"].as_i64().unwrap(), m["y"].as_i64().unwrap());
        moniteurs.iter().map(place).collect()
    };
    wait_for("chacun à sa place", || {
        places() == [(0, 0), (2080, 0), (1280, -240)]
    });
    // From the middle of the first, to the right: the turned one, and above
    // the origin; then further, the one that follows.
    for (dx, dy, la) in [(700.0, -500.0, (1340, -100)), (800.0, 300.0, (2140, 200))] {
        banc.request(&Demande::Pousser { dx, dy });
        wait_for("la souris passe", || {
            let dit = lui.request("j/cursorpos");
            let dit: Value = serde_json::from_str(&dit).unwrap();
            dit["x"] == la.0 && dit["y"] == la.1
        });
    }
}

/// `window.move` with a monitor: the window goes to the screen the named
/// output shows (AFF-2), the way the binds of the user send it, and the
/// focus follows. A monitor that is not there says so, and nothing moves.
#[test]
fn a_window_moves_to_the_monitor_its_bind_names() {
    let banc = Banc::with_config_and_screens(
        "1280x800",
        2,
        r#"
        hl.bind('SUPER + SHIFT + 2', hl.dsp.window.move({ monitor = 'KINESIS-2' }))
        hl.bind('SUPER + SHIFT + 9', hl.dsp.window.move({ monitor = 'DP-5' }))"#,
    );
    let _a = banc.tile("a");
    let etat = || banc.state();
    assert_eq!(etat().fenetres[0].ecran, Some(1));
    // The codes: Shift is key 42, the keys of the digits are 2 and 3.
    banc.press_keys(&[125, 42, 3]);
    wait_for("la fenêtre est passée au second écran", || {
        etat().fenetres[0].ecran == Some(2)
    });
    // The focus followed it, the way Hyprland's move does.
    let apres = etat();
    assert_eq!(apres.numero, 2);
    assert!(apres.fenetres[0].active, "le focus a suivi la fenêtre");
    // A monitor the session does not have: refused, nothing moves.
    banc.press_keys(&[125, 42, 10]);
    std::thread::sleep(Duration::from_millis(100));
    let apres = etat();
    assert_eq!(apres.fenetres[0].ecran, Some(2), "rien n'a bougé");
    assert_eq!(apres.fenetres.len(), 1, "rien n'a disparu");
}

/// Where the pinned window is told, and the monitor and screen it is of.
fn pinned_at(lui: &Instance, classe: &str) -> ([i64; 2], i64, i64) {
    let clients = lui.clients();
    let c = clients.iter().find(|c| c["class"] == classe).unwrap();
    let nombre = |v: &Value| v.as_i64().unwrap();
    (
        [nombre(&c["at"][0]), nombre(&c["at"][1])],
        nombre(&c["monitor"]),
        nombre(&c["workspace"]["id"]),
    )
}

fn dispatch(lui: &Instance, quoi: &str) {
    assert_eq!(lui.request(&format!("dispatch {quoi}")), "ok", "{quoi}");
}

/// `hl.dsp.dpms` puts the screens out and lights them, one or all, and
/// `hyprctl monitors` says so. An input lights them again, but not the one put
/// out by its name while another one is lit.
#[test]
fn the_screens_are_put_out_and_lit() {
    let banc = Banc::with_config_and_screens("1280x800", 2, "");
    let lui = Instance::from_bench(&banc);
    let allumes = || -> Vec<bool> {
        let moniteurs = lui.monitors();
        let moniteurs = moniteurs.iter();
        moniteurs.map(|m| m["dpmsStatus"] == true).collect()
    };
    let dpms = |quoi: &str| dispatch(&lui, &format!("hl.dsp.dpms({{ {quoi} }})"));
    assert_eq!(allumes(), [true, true]);
    let evenements = UnixStream::connect(lui.0.join(".socket2.sock")).unwrap();
    evenements.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut evenements = std::io::BufReader::new(evenements).lines();
    let mut annonce = || {
        let mut dits = evenements.by_ref().map(Result::unwrap);
        dits.find(|ligne| ligne.starts_with("dpms>>")).unwrap()
    };
    dpms("action = 'disable'");
    assert_eq!(allumes(), [false, false]);
    assert_eq!(annonce(), "dpms>>KINESIS-1,0");
    assert_eq!(annonce(), "dpms>>KINESIS-2,0");
    dpms("action = 'enable'");
    assert_eq!(allumes(), [true, true]);
    assert_eq!(annonce(), "dpms>>KINESIS-1,1");
    dpms("action = 'disable'");
    banc.press_keys(&[30]);
    assert_eq!(allumes(), [true, true], "la frappe rallume");
    dpms("action = 'disable', monitor = 'KINESIS-2'");
    banc.press_keys(&[30]);
    banc.move_mouse(200.0, 200.0);
    assert_eq!(allumes(), [true, false], "éteint par son nom, il le reste");
    dpms("action = 'toggle', monitor = 'KINESIS-1'");
    assert_eq!(allumes(), [false, false]);
    banc.press_keys(&[30]);
    assert_eq!(allumes(), [true, true], "jamais tous noirs sans retour");
    let reponse = lui.request("dispatch hl.dsp.dpms({ action = 'disable', monitor = 'ABSENT' })");
    assert_ne!(reponse, "ok");
    assert_eq!(allumes(), [true, true]);
}

/// Two monitors, the second one lower and standing under the first: the touch
/// strip of a desktop. A window pinned where it is asked, in the layout, is
/// seen there, and told there, whichever monitor has the focus.
#[test]
fn a_pinned_window_stands_on_the_monitor_it_is_sent_to() {
    let banc = Banc::with_config_and_screens(
        "1280x800",
        2,
        r#"
        hl.monitor({ output = "KINESIS-1", mode = "1280x800", position = "0x0", scale = 1 })
        hl.monitor({ output = "KINESIS-2", mode = "1280x400", position = "0x800", scale = 1 })
        hl.window_rule({ match = { class = "video" }, float = true, pin = true, border_size = 0 })
        "#,
    );
    let lui = Instance::from_bench(&banc);
    let _tuile = banc.tile("a");
    let _video = banc.window("video", (300, 200));
    let vers = |x: i32, y: i32| {
        let quoi = format!(
            "hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = 'class:video' }})"
        );
        dispatch(&lui, &quoi);
    };
    let vue = |ecran: u32, x: u32, y: u32| {
        wait_for("la vidéo à sa place", || {
            capture(&banc, ecran).pixel(x, y) == [0x20, 0x60, 0xa0]
        });
    };
    let avant = banc.place("a");
    for moniteur in ["KINESIS-1", "KINESIS-2"] {
        dispatch(&lui, &format!("hl.dsp.focus({{ monitor = '{moniteur}' }})"));
        wait_for("la vue est posée", || !banc.state().en_mouvement);
        // Asked again and again, the way a player holds its frame.
        for _ in 0..3 {
            vers(100, 850);
            assert_eq!(pinned_at(&lui, "video"), ([100, 850], 1, 2), "{moniteur}");
        }
        vue(2, 110, 60);
        vue(2, 390, 240);
        assert_ne!(capture(&banc, 2).pixel(90, 60), [0x20, 0x60, 0xa0]);
        vers(500, 300);
        assert_eq!(pinned_at(&lui, "video"), ([500, 300], 0, 1), "{moniteur}");
        vue(1, 510, 310);
    }
    assert_eq!(banc.place("a"), avant);
}

/// Pinned, then given back, a window of the second monitor does not move, and
/// it leaves with that monitor for the one that stays.
#[test]
fn pinning_moves_nothing_and_no_monitor_leaves_with_a_pinned_window() {
    let (banc, lui, _a, _b) = two_screens();
    dispatch(&lui, "hl.dsp.focus({ monitor = 'KINESIS-2' })");
    wait_for("la vue est posée", || !banc.state().en_mouvement);
    let epingle = |oui: &str| {
        let quoi = format!("hl.dsp.window.pin({{ action = '{oui}', window = 'class:b' }})");
        dispatch(&lui, &quoi);
    };
    let ici = pinned_at(&lui, "b");
    let place = banc.place("b");
    assert_eq!((ici.1, ici.2), (1, 2));
    epingle("enable");
    assert_eq!((pinned_at(&lui, "b"), banc.place("b")), (ici, place));
    // Given back while the focus is elsewhere: to the screen it is seen on.
    dispatch(&lui, "hl.dsp.focus({ monitor = 'KINESIS-1' })");
    wait_for("la vue est revenue", || !banc.state().en_mouvement);
    epingle("disable");
    assert_eq!((pinned_at(&lui, "b"), banc.place("b")), (ici, place));
    assert_eq!(banc.state().numero, 1);

    epingle("enable");
    assert_eq!(
        banc.request(&Demande::EcranRetirer { ecran: 2 }),
        Reponse::Fait
    );
    wait_for("l'écran est retiré", || lui.monitors().len() == 1);
    let la = [ici.0[0] - 1280, ici.0[1]];
    assert_eq!(pinned_at(&lui, "b"), (la, 0, 1));
}

/// What a compositor with two monitors says, monitor by monitor in their
/// order: its workspace, whether it has the focus; then the workspace of each
/// window.
fn arrangement(moniteurs: &Value, clients: &Value) -> String {
    let mut dit: Vec<String> = moniteurs
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            format!(
                "{}{}",
                m["activeWorkspace"]["id"],
                if m["focused"] == true { "*" } else { "" }
            )
        })
        .collect();
    let mut fenetres: Vec<String> = clients
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "{}@{}/{}",
                c["class"].as_str().unwrap(),
                c["workspace"]["id"],
                c["monitor"]
            )
        })
        .collect();
    fenetres.sort();
    dit.append(&mut fenetres);
    dit.join(" ")
}

/// The actions from monitor to monitor of hyprdesk (QUO-20), played on
/// Hyprland and on Kinesis: the same workspaces on the same monitors, the
/// same focus, and the same events about them.
#[test]
fn the_actions_between_monitors_match_the_oracle() {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : actions entre écrans non comparées");
        return;
    }
    let hote = Banc::new();
    let oracle = Oracle::launch(
        &hote.dossier.join("wayland-1"),
        &hote.dossier.join("oracle"),
        "",
    )
    .unwrap();
    let banc = Banc::screens("1280x800", 2, "");
    let lui = Instance::from_bench(&banc);
    assert_eq!(
        oracle.request("output create headless").unwrap().trim(),
        "ok"
    );
    // Its place follows the size Hyprland's first screen had at the start:
    // stated again, both touch.
    oracle
        .request("eval hl.monitor({ output = 'HEADLESS-1', mode = '1280x800@60', position = '1280x0', scale = 1 })")
        .unwrap();
    let chez_lui = || {
        arrangement(
            &oracle.json("monitors").unwrap(),
            &oracle.json("clients").unwrap(),
        )
    };
    let chez_nous = || {
        let lu = |quoi| serde_json::from_str(&lui.request(quoi)).unwrap();
        arrangement(&lu("j/monitors"), &lu("j/clients"))
    };
    wait_for("le second écran d'Hyprland est là", || {
        chez_lui() == "1* 2"
    });
    assert_eq!(chez_nous(), "1* 2");

    let mut evenements = UnixStream::connect(lui.0.join(".socket2.sock")).unwrap();
    evenements.set_nonblocking(true).unwrap();
    // The events told of the monitors, and of the change of workspace. The
    // mouse Hyprland warps gives the focus back and forth on its way: only
    // the last word of a run counts.
    let choisis = |lignes: Vec<String>| -> Vec<String> {
        lignes
            .into_iter()
            .filter(|l| {
                ["focusedmon", "moveworkspace", "workspace"]
                    .iter()
                    .any(|n| l.starts_with(n))
            })
            .map(|l| {
                l.replace("KINESIS-1", "A")
                    .replace("KINESIS-2", "B")
                    .replace("WAYLAND-1", "A")
                    .replace("HEADLESS-1", "B")
            })
            .fold(Vec::new(), |mut dits: Vec<String>, ligne| {
                let mots = ligne.split(">>").next().unwrap_or_default().to_owned();
                if mots.starts_with("focusedmon") {
                    dits.retain(|autre| autre.split(">>").next() != Some(&mots));
                }
                dits.push(ligne);
                dits
            })
    };
    let mut fenetres = Vec::new();
    let mut fautes = Vec::new();
    let suite: &[(&str, &str)] = &[
        ("", "a"),
        ("hl.dsp.focus({ monitor = '+1' })", "b"),
        ("hl.dsp.focus({ monitor = '+1' })", ""),
        ("hl.dsp.focus({ monitor = 'l' })", ""),
        ("hl.dsp.focus({ monitor = 'r' })", ""),
        ("hl.dsp.focus({ monitor = '0' })", ""),
        ("hl.dsp.workspace.move({ monitor = '+1' })", ""),
        ("hl.dsp.workspace.move({ monitor = '+1' })", ""),
        ("hl.dsp.focus({ monitor = '+1' })", ""),
        ("hl.dsp.workspace.move({ monitor = 'current' })", ""),
        ("hl.dsp.workspace.move({ monitor = '-1' })", ""),
        (
            "hl.dsp.workspace.swap_monitors({ monitor1 = '0', monitor2 = '1' })",
            "",
        ),
        ("hl.dsp.focus({ workspace = 1 })", ""),
        ("hl.dsp.focus({ monitor = '+1' })", ""),
        ("hl.dsp.focus({ workspace = 7 })", ""),
        ("hl.dsp.focus({ workspace = 2 })", ""),
        (
            "hl.dsp.workspace.move({ workspace = 1, monitor = '1' })",
            "",
        ),
        ("hl.dsp.focus({ workspace = 1 })", ""),
        ("hl.dsp.focus({ monitor = 'absent' })", ""),
        ("hl.dsp.window.move({ monitor = '+1' })", ""),
    ];
    for (action, ouvre) in suite {
        oracle.drain_events();
        let mut reste = String::new();
        let _ = evenements.read_to_string(&mut reste);
        if !action.is_empty() {
            let demande = format!("dispatch {action}");
            let _ = (oracle.request(&demande).unwrap(), lui.request(&demande));
        }
        if !ouvre.is_empty() {
            for socket in [oracle.socket(), banc.dossier.join("wayland-1")] {
                fenetres.push(
                    Fenetre::open(&socket, ouvre, kinesis_banc::Taille::Suivie(400, 300)).unwrap(),
                );
            }
            wait_for("la fenêtre est là des deux côtés", || {
                chez_lui().contains(&format!("{ouvre}@"))
                    && chez_nous().contains(&format!("{ouvre}@"))
            });
        }
        std::thread::sleep(Duration::from_millis(300));
        let mut dits = String::new();
        let _ = evenements.read_to_string(&mut dits);
        let nous = (
            chez_nous(),
            choisis(dits.lines().map(str::to_owned).collect()),
        );
        let eux = (chez_lui(), choisis(oracle.drain_events()));
        println!("{action} {ouvre}\n  Hyprland {eux:?}\n  Kinesis  {nous:?}");
        if nous != eux {
            fautes.push(*action);
        }
    }
    assert!(fautes.is_empty(), "diffèrent : {fautes:#?}");
}
