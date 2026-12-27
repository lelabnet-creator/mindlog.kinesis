//! One setting for all the motion (VIV-3): calm removes everything the hand
//! does not lead, cinema makes the same things last.

use kinesis_banc::Fenetre;
use kinesis_ipc::Demande;

use super::reperes::ask;
use super::*;

/// Everything that can move by itself, lit: the leaves, a border that turns
/// without end, the marks around the windows, the blur.
const TOUT: &str = r##"
hl.config({
  input = { follow_mouse = 0 },
  general = { gaps_in = 10, gaps_out = 30, border_size = 3, col = {
    active_border = { colors = { "rgb(ff0000)", "rgb(0000ff)" }, angle = 0 },
    inactive_border = "rgb(444444)",
  } },
  decoration = { active_opacity = 1.0, inactive_opacity = 0.8, rounding = 8 },
})
hl.curve("ressort", { type = "spring", stiffness = 60, dampening = 8, mass = 1 })
hl.animation({ leaf = "windows", enabled = true, speed = 5, bezier = "default", style = "slide" })
hl.animation({ leaf = "layers", enabled = true, speed = 5, bezier = "default", style = "slide" })
"##;

struct Scene {
    banc: Banc,
    fenetres: Vec<Fenetre>,
    sujet: Sujet,
}

type Geste = (&'static str, fn(&mut Scene));

/// What a user asks for in a day.
const GESTES: &[Geste] = &[
    ("ouvrir", |scene| {
        for nom in ["a", "b", "c"] {
            scene.fenetres.push(scene.banc.tile(nom));
        }
    }),
    ("changer de fenêtre", |scene| {
        dispatch(scene, "hl.dsp.focus({ window = \"title:a\" })");
    }),
    ("détacher", |scene| {
        dispatch(scene, "hl.dsp.window.float({ action = \"toggle\" })");
    }),
    ("agrandir", |scene| {
        dispatch(scene, "hl.dsp.window.fullscreen({ mode = \"maximized\" })");
    }),
    ("fermer", |scene| {
        scene.fenetres.remove(0);
        wait_for("la fenêtre est partie", || {
            scene.banc.state().fenetres.len() == 2
        });
    }),
    ("poser une couche", |scene| {
        scene.sujet.layer(60, [200, 40, 40]);
    }),
    ("appeler", |scene| {
        let jeton = scene.sujet.activation_token();
        scene.fenetres[0].activate(&jeton);
        wait_for("la fenêtre appelle", || {
            ask(
                &scene.banc,
                "eval error(tostring(hl.get_active_workspace().has_urgent))",
            )
            .contains("true")
        });
    }),
    ("reculer", |scene| {
        dispatch(scene, "kinesis.dsp.scale(25)");
    }),
    ("se rapprocher", |scene| {
        dispatch(scene, "kinesis.dsp.scale(100)");
    }),
    ("ouvrir l'atlas", |scene| {
        dispatch(scene, "kinesis.dsp.atlas()");
    }),
    ("fermer l'atlas", |scene| {
        dispatch(scene, "kinesis.dsp.atlas()");
    }),
    ("changer d'écran", |scene| {
        dispatch(scene, "hl.dsp.focus({ workspace = 2 })");
    }),
    ("revenir", |scene| {
        dispatch(scene, "hl.dsp.focus({ workspace = 1 })");
    }),
];

fn dispatch(scene: &Scene, geste: &str) {
    assert_eq!(ask(&scene.banc, &format!("dispatch {geste}")), "ok");
}

/// Plays them at this level; for each, whether the screen changed after it.
fn play(niveau: &str) -> Vec<(&'static str, bool)> {
    let configuration = format!(
        "{TOUT}hl.animation({{ leaf = \"borderangle\", enabled = {}, speed = 20, \
         bezier = \"default\", style = \"loop\" }})",
        // Without end, it would move whatever the gesture.
        niveau == "calm",
    );
    let banc = Banc::with_animations("1280x800", &configuration);
    let regler = format!(
        "eval kinesis.config({{ animations = {{ level = \"{niveau}\" }}, \
         decoration = {{ highlights = {{ brackets = true, ripple = true }} }} }})"
    );
    assert_eq!(ask(&banc, &regler), "ok");
    let sujet = Sujet::open(&banc.dossier.join("wayland-1"));
    let mut scene = Scene {
        banc,
        fenetres: Vec::new(),
        sujet,
    };
    let photo = |scene: &Scene| {
        scene.banc.capture();
        std::fs::read(scene.banc.dossier.join("capture.png")).unwrap()
    };
    GESTES
        .iter()
        .map(|(nom, geste)| {
            geste(&mut scene);
            let bouge = scene.banc.state().en_mouvement;
            // The time for the clients to draw at their new size.
            std::thread::sleep(Duration::from_millis(60));
            let avant = photo(&scene);
            std::thread::sleep(Duration::from_millis(250));
            let change = bouge || photo(&scene) != avant;
            if niveau == "calm" {
                // And nothing is drawn for nothing.
                let images = scene.banc.state().images;
                std::thread::sleep(Duration::from_millis(250));
                assert_eq!(scene.banc.state().images, images, "{nom}");
            } else {
                wait_for("tout est posé", || {
                    let avant = photo(&scene);
                    std::thread::sleep(Duration::from_millis(100));
                    !scene.banc.state().en_mouvement && photo(&scene) == avant
                });
            }
            (*nom, change)
        })
        .collect()
}

#[test]
fn calm_removes_every_motion_nobody_asked_for() {
    for (nom, bouge) in play("calm") {
        assert!(!bouge, "{nom} bouge");
    }
}

/// The control: the same gestures all move something otherwise.
#[test]
fn the_same_gestures_move_when_alive() {
    for (nom, bouge) in play("lively") {
        assert!(bouge, "{nom} ne bouge pas");
    }
}

/// In calm, the view still follows the hand, and stays where it lets go.
#[test]
fn calm_still_follows_the_hand() {
    let banc = Banc::with_animations(
        "1280x800",
        "kinesis.config({ animations = { level = \"calm\" } })
         hl.bind(\"ALT + mouse:272\", kinesis.dsp.pan(), { mouse = true })",
    );
    banc.move_mouse(900.0, 400.0);
    banc.key(56, true);
    banc.button(272, true);
    banc.move_mouse(600.0, 400.0);
    assert_eq!(banc.state().camera.0, 300.0);
    banc.button(272, false);
    banc.key(56, false);
    assert!(!banc.state().en_mouvement);
}

/// Cinema goes the same way as alive, more slowly.
#[test]
fn cinema_takes_its_time() {
    let duree = |niveau: &str| {
        let banc = Banc::with_animations(
            "1280x800",
            &format!("kinesis.config({{ animations = {{ level = \"{niveau}\" }} }})"),
        );
        banc.request(&Demande::Ecran {
            colonne: 1,
            ligne: 0,
        });
        let depart = Instant::now();
        while banc.state().camera.0 < 1300.0 {
            assert!(depart.elapsed() < Duration::from_secs(5));
        }
        depart.elapsed().as_secs_f64()
    };
    let rapport = duree("cinema") / duree("lively");
    assert!((1.3..2.0).contains(&rapport), "{rapport}");
}
