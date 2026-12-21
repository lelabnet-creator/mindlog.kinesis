//! `hyprctl` parle à Kinesis comme à Hyprland : les mêmes demandes, dans la
//! même situation, reçoivent des réponses de même forme.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use kinesis_banc::{Fenetre, Oracle, Taille};
use serde_json::Value;

use crate::banc::{Application, Banc, attendre};

const CONFIG: &str = r#"
hl.config({
  general = { gaps_in = 5, gaps_out = 20, border_size = 1, col = { active_border = { colors = { "rgb(ff0000)", "rgba(00ff0080)" }, angle = 45 }, inactive_border = "0xff444444" } },
  input = { kb_layout = "us,fr", follow_mouse = 1, repeat_delay = 600, repeat_rate = 25 },
  dwindle = { preserve_split = true },
})
hl.bind("SUPER + SHIFT + S", hl.dsp.exec_cmd("true"), { description = "Une \"note\"", locked = true })
hl.bind("ALT + mouse:272", hl.dsp.window.drag(), { mouse = true })
hl.bind("code:28", function() end, { release = true })
hl.bind("mouse_down", hl.dsp.focus({ workspace = "e+1" }))
hl.bind("a + b", hl.dsp.window.close(), { non_consuming = true })
hl.bind("switch:Lid Switch", hl.dsp.window.close(), { locked = true })
hl.bind("ctrl + return", hl.dsp.window.close(), { long_press = true, transparent = true, ignore_mods = true, dont_inhibit = true, allow_input_capture = true })
hl.define_submap("essai", function()
  hl.bind("Escape", hl.dsp.submap("reset"))
  hl.bind("catchall", hl.dsp.window.close(), { submap_universal = true })
end)
hl.workspace_rule({ workspace = "3", persistent = true, monitor = "WAYLAND-1", gaps_in = 3, gaps_out = { top = 1, right = 2, bottom = 3, left = 4 }, border_size = 2, no_border = true, no_rounding = false, decorate = false, no_shadow = true, default = false, default_name = "trois", on_created_empty = "true" })
hl.workspace_rule({ workspace = "r[4-6]", gaps_in = 0 })
"#;

/// Celles qui décrivent la situation, en texte et en JSON.
const ETATS: &[&str] = &[
    "workspaces",
    "workspacerules",
    "activeworkspace",
    "clients",
    "activewindow",
    "layers",
    "version",
    "devices",
    "cursorpos",
    "binds",
    "globalshortcuts",
    "configerrors",
    "locked",
    "submap",
    "status",
    "deprecated-config",
    "monitors",
    "monitors all",
    "plugin list",
    "getprop class:a border_size",
];

/// Celles dont la réponse doit être la même, au caractère près.
const EXACTES: &[&str] = &[
    "zz",
    "monitors a b c",
    "getoption",
    "getoption zz",
    "getprop",
    "getprop class:a zz",
    "getprop zz border_size",
    "decorations class:absente",
    "eval return 1",
    "/eval return 1",
    "repl 1 + 1",
    "repl nil",
    "repl 'a', 2",
    "repl print('coucou')",
    "repl hl.get_active_workspace()",
    "repl hl.get_config('general.border_size')",
    "repl hl.get_active_window().class",
    "repl #hl.get_windows({ class = 'a' })",
    "repl hl.get_window('class:absente')",
    "repl hl.get_monitor('absent')",
    "dispatch hl.dsp.focus({ workspace = '2' })",
    "repl #hl.get_workspaces()",
    "dispatch hl.dsp.focus({ workspace = '1' })",
    // L'écran 2, quitté vide, n'est plus compté.
    "repl #hl.get_workspaces()",
    "notify 1 100 0 essai",
    "notify 1",
    "notify x 100 0 essai",
    "notify 1 x 0 essai",
    "notify 1 100 zz essai",
    "dismissnotify",
    "dismissnotify x",
    "seterror",
    "seterror zz",
    "seterror rgb(ff0000) essai",
    "seterror disable",
    "switchxkblayout all next",
    "switchxkblayout main prev",
    "switchxkblayout main 1",
    "switchxkblayout main 0",
    "switchxkblayout zz next",
    "switchxkblayout main zz",
    "switchxkblayout main 4",
    "setcursor",
    "setcursor zz x",
    "keyword general:gaps_in 3",
    "output",
    "[[BATCH]]zz;getoption zz ; /submap",
    "[[BATCH]]",
];

/// Ce que chacun dit à sa façon, ou qui dépend de la machine.
const PROPRES: &[&str] = &[
    "address",
    "lastwindow",
    "pid",
    "stableId",
    "arg",
    "dispatcher",
    "branch",
    "commit",
    "commit_message",
    "commit_date",
    "commits",
    "dirty",
    "abiHash",
    "description",
    "make",
    "model",
    "serial",
    "physicalWidth",
    "physicalHeight",
    "refreshRate",
    "availableModes",
    "backend",
    "name",
    "monitor",
    "solitaryBlockedBy",
    "tearingBlockedBy",
    "directScanoutBlockedBy",
    "currentFormat",
    "x",
    "y",
    // Hyprland oublie la dernière active d'un écran où l'on dépose une fenêtre.
    "lastwindowtitle",
    // Chez Hyprland, dépend des pleins écrans passés.
    "allowedOverFullscreen",
];

struct Hyprctl(PathBuf);

impl Hyprctl {
    /// Celui de Kinesis, dans son dossier.
    fn de(banc: &Banc) -> Self {
        let dossiers = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
        Self(dossiers.last().unwrap().unwrap().path())
    }

    fn demander(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }
}

/// Compare deux réponses JSON : les clés, les types, et les valeurs que rien
/// n'oblige à différer.
fn comparer(ou: &str, siens: &Value, notres: &Value, ecarts: &mut Vec<String>) {
    match (siens, notres) {
        (Value::Object(siens), Value::Object(notres)) => {
            // Le nom du moniteur sert de clé.
            if ou.ends_with("layers") {
                let (siens, notres) = (siens.values(), notres.values());
                for (sien, notre) in siens.zip(notres) {
                    comparer(&format!("{ou}.*"), sien, notre, ecarts);
                }
                return;
            }
            let nouvelles = notres.keys().filter(|cle| !siens.contains_key(*cle));
            for cle in siens.keys().chain(nouvelles) {
                match (siens.get(cle), notres.get(cle)) {
                    (Some(sien), Some(notre)) => {
                        comparer(&format!("{ou}.{cle}"), sien, notre, ecarts);
                    }
                    (sien, _) => ecarts.push(format!("{ou}.{cle} : présent {}", sien.is_some())),
                }
            }
        }
        (Value::Array(siens), Value::Array(notres)) => {
            let propre = PROPRES.iter().any(|p| ou.ends_with(&format!(".{p}")));
            if siens.len() != notres.len() && !propre {
                ecarts.push(format!("{ou} : {} contre {}", siens.len(), notres.len()));
            }
            for (rang, (sien, notre)) in siens.iter().zip(notres).enumerate() {
                comparer(&format!("{ou}[{rang}]"), sien, notre, ecarts);
            }
        }
        _ => {
            let genre = |valeur: &Value| std::mem::discriminant(valeur);
            let cle = ou.rsplit('.').next().unwrap_or(ou);
            let cle = cle.split('[').next().unwrap_or(cle);
            // Kinesis n'a rien des bibliothèques d'Hyprland.
            let propre = PROPRES.contains(&cle) || ou.contains("version.");
            // Ce qui empêche un raccourci d'affichage : une liste, ou rien.
            let raison = cle.ends_with("BlockedBy") || siens.is_boolean() && notres.is_boolean();
            if genre(siens) != genre(notres) && !raison || siens != notres && !propre {
                ecarts.push(format!("{ou} : {siens} contre {notres}"));
            }
        }
    }
}

/// Le début de chaque ligne : ce qu'un script y cherche.
fn squelette(texte: &str) -> Vec<String> {
    let lignes = texte.lines().map(|ligne| {
        let marge: String = ligne.chars().take_while(|l| *l == '\t').collect();
        let reste = ligne.trim_start_matches('\t');
        let debut = match reste.split_once(':') {
            Some((debut, _)) => debut.split(' ').next().unwrap_or(debut),
            None => "",
        };
        marge + debut
    });
    lignes.collect()
}

fn ouvrir(socket: &std::path::Path, demander: &dyn Fn(&str) -> String) -> [Fenetre; 2] {
    let presente = |nombre: usize| {
        attendre("les fenêtres", || {
            demander("clients").matches("Window ").count() == nombre
        });
        std::thread::sleep(Duration::from_millis(150));
    };
    let a = Fenetre::ouvrir(socket, "a", Taille::Suivie(400, 300)).unwrap();
    presente(1);
    let b = Fenetre::ouvrir(socket, "b", Taille::Bornee(300, 200)).unwrap();
    presente(2);
    [a, b]
}

#[test]
fn memes_reponses_qu_hyprland() {
    if !Oracle::disponible() {
        eprintln!("Hyprland ou bwrap absent : réponses non comparées");
        return;
    }
    let hote = Banc::new();
    let (socket, dossier) = (hote.dossier.join("wayland-1"), hote.dossier.join("oracle"));
    let mut oracle = Oracle::lancer(&socket, &dossier, CONFIG).unwrap();
    let banc = Banc::avec("1280x800", CONFIG);
    let kinesis = Hyprctl::de(&banc);
    let demander_a_lui = |demande: &str| oracle.demander(demande).unwrap();
    let demander_a_nous = |demande: &str| kinesis.demander(demande);

    let mut ecarts = Vec::new();
    let mut etats = |quand: &str| {
        for demande in ETATS {
            let ou = format!("{quand}, {demande}");
            let (sien, notre) = (demander_a_lui(demande), demander_a_nous(demande));
            if *demande != "version" && squelette(&sien) != squelette(&notre) {
                ecarts.push(format!("{ou} :\n--- lui\n{sien}\n--- nous\n{notre}"));
            }
            let json = format!("j/{demande}");
            let (sien, notre) = (demander_a_lui(&json), demander_a_nous(&json));
            match (serde_json::from_str(&sien), serde_json::from_str(&notre)) {
                (Ok(sien), Ok(notre)) => comparer(&ou, &sien, &notre, &mut ecarts),
                // Certaines réponses d'Hyprland ne sont pas du JSON.
                (Err(_), _) if sien == notre => {}
                _ => ecarts.push(format!("{ou}, JSON :\n--- lui\n{sien}\n--- nous\n{notre}")),
            }
        }
    };
    etats("vide");
    let _siennes = ouvrir(&oracle.socket(), &demander_a_lui);
    let _notres = ouvrir(&banc.dossier.join("wayland-1"), &demander_a_nous);
    etats("deux fenêtres");
    for ordre in [
        "dispatch hl.dsp.window.tag({ tag = '+x' })",
        "dispatch hl.dsp.focus({ window = 'class:a' })",
        "dispatch hl.dsp.window.fullscreen({ mode = 'maximized' })",
        "dispatch hl.dsp.submap('essai')",
        "dispatch hl.dsp.window.move({ workspace = 'name:tiroir', window = 'class:b', follow = false })",
    ] {
        assert_eq!(demander_a_lui(ordre), "ok", "{ordre}");
        assert_eq!(demander_a_nous(ordre), "ok", "{ordre}");
    }
    std::thread::sleep(Duration::from_millis(200));
    etats("après des gestes");

    for demande in EXACTES {
        let (sien, notre) = (demander_a_lui(demande), demander_a_nous(demande));
        if sien != notre {
            ecarts.push(format!("{demande} : {sien:?} contre {notre:?}"));
        }
    }
    for (cle, _) in kinesis_config::reglages() {
        for demande in [format!("getoption {cle}"), format!("j/getoption {cle}")] {
            let (sien, notre) = (demander_a_lui(&demande), demander_a_nous(&demande));
            // Le banc règle quelques clés d'Hyprland, et celui-ci ne sait pas
            // dire une graisse.
            let a_part = sien.starts_with("invalid type")
                || sien.contains("set\": true") && notre.contains("set\": false")
                || sien.ends_with("set: true") && notre.ends_with("set: false");
            if sien != notre && !a_part {
                ecarts.push(format!("{demande} : {sien:?} contre {notre:?}"));
            }
        }
    }
    // Les mots des fautes sont les nôtres, pas leur présence.
    for demande in [
        "eval zz(",
        "eval error('non')",
        "eval hl.config({ general = { gaps_in = 'x' } })",
        "repl zz(",
        "dispatch zz",
        "dispatch workspace 3",
        "dispatch hl.dsp.window.zz()",
        "dispatch hl.dsp.focus({ window = 'class:absente' })",
    ] {
        let debut = |reponse: String| {
            let conseil = reponse.contains("→ Note");
            (reponse.split(':').next().map(str::to_owned), conseil)
        };
        let (sien, notre) = (demander_a_lui(demande), demander_a_nous(demande));
        if debut(sien.clone()) != debut(notre.clone()) {
            ecarts.push(format!("{demande} : {sien:?} contre {notre:?}"));
        }
    }
    assert!(
        ecarts.is_empty(),
        "{} écarts\n{}",
        ecarts.len(),
        ecarts.join("\n")
    );
    assert!(oracle.vivant());
}

#[test]
fn hyprctl_nous_parle() {
    let banc = Banc::avec("1280x800", CONFIG);
    let kinesis = Hyprctl::de(&banc);
    let hyprctl = |arguments: &[&str]| {
        let sortie = Command::new("hyprctl")
            .args(arguments)
            .env("XDG_RUNTIME_DIR", &banc.dossier)
            .env(
                "HYPRLAND_INSTANCE_SIGNATURE",
                kinesis.0.file_name().unwrap(),
            )
            .output()?;
        std::io::Result::Ok(String::from_utf8_lossy(&sortie.stdout).trim().to_owned())
    };
    let Ok(version) = hyprctl(&["-j", "version"]) else {
        eprintln!("hyprctl absent");
        return;
    };
    let version: Value = serde_json::from_str(&version).unwrap();
    assert_eq!(version["version"], "0.57.2");
    let _a = banc.fenetre("a", (400, 300));
    let fenetres: Value = serde_json::from_str(&hyprctl(&["clients", "-j"]).unwrap()).unwrap();
    assert_eq!(fenetres[0]["class"], "a");
    assert_eq!(fenetres[0]["pid"], std::process::id());
    let avant = fenetres[0]["floating"].as_bool().unwrap();
    let ordre = "hl.dsp.window.float({ action = 'toggle' })";
    assert_eq!(hyprctl(&["dispatch", ordre]).unwrap(), "ok");
    let active: Value = serde_json::from_str(&hyprctl(&["activewindow", "-j"]).unwrap()).unwrap();
    assert_eq!(active["floating"], !avant);
    let lot = hyprctl(&["--batch", "submap ; getoption general:border_size"]).unwrap();
    assert!(
        lot.starts_with("default\n") && lot.contains("int: 1"),
        "{lot}"
    );
    // Hors session, il ne se présente pas parmi les Hyprland.
    assert!(!hyprctl(&["instances"]).unwrap().contains("kinesis"));
}

/// La demande `reload` ne répond qu'une fois la nouvelle configuration en place.
#[test]
fn reload_attend_la_configuration() {
    let banc = Banc::avec("1280x800", CONFIG);
    let kinesis = Hyprctl::de(&banc);
    let fichier = banc.dossier.join("kinesis.lua");
    std::fs::write(&fichier, "hl.config({ general = { border_size = 7 } })").unwrap();
    let reponse = kinesis.demander("[[BATCH]]reload;getoption general:border_size;configerrors");
    assert_eq!(reponse, "ok\n\n\nint: 7\nset: true\n\n\n\n");
    std::fs::write(&fichier, "hl.config({ general = { border_size = 'x' } })").unwrap();
    let fautes = kinesis.demander("[[BATCH]]reload;j/configerrors");
    assert!(fautes.contains("border_size"), "{fautes}");
}

/// Un demandeur lent, ou muet, ne retient ni l'image ni les autres.
#[test]
fn personne_ne_retient_kinesis() {
    let banc = Banc::avec("1280x800", CONFIG);
    let kinesis = Hyprctl::de(&banc);
    // Qui n'envoie rien, ou ne lit pas, ne bloque personne.
    let muet = UnixStream::connect(kinesis.0.join(".socket.sock")).unwrap();
    let mut sourd = UnixStream::connect(kinesis.0.join(".socket.sock")).unwrap();
    sourd
        .write_all(b"[[BATCH]]descriptions;descriptions;descriptions;descriptions")
        .unwrap();
    assert_eq!(kinesis.demander("submap"), "default\n");
    let vide = banc.capture();
    assert_eq!(kinesis.demander("notify 3 400 0 Essai de message"), "ok");
    attendre("le message", || banc.capture().pixels != vide.pixels);
    attendre("la fin du message", || banc.capture().pixels == vide.pixels);
    let mut tout = String::new();
    sourd.read_to_string(&mut tout).unwrap();
    assert_eq!(tout.matches("\"general:border_size\"").count(), 4);
    drop(muet);
}

/// Après `hyprctl kill`, un clic hors des fenêtres y renonce ; sur l'une
/// d'elles, il arrête son programme.
#[test]
fn kill_arrete_le_programme_clique() {
    let banc = Banc::avec("1280x800", CONFIG);
    let kinesis = Hyprctl::de(&banc);
    let Some(kitty) = Application::lancer(&banc, "kitty", &["kitty"]) else {
        return;
    };
    kitty.fenetre("kitty", &|f| f.taille.0 > 1);
    let ouvertes = || kinesis.demander("clients").matches("Window ").count();
    // Sans `kill`, puis dans la marge, rien ne s'arrête.
    for (x, avant) in [(640.0, None), (2.0, Some("kill"))] {
        if let Some(ordre) = avant {
            assert_eq!(kinesis.demander(ordre), "ok");
        }
        banc.souris(x, 400.0);
        banc.bouton(0x110, true);
        banc.bouton(0x110, false);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(ouvertes(), 1);
    }
    assert_eq!(kinesis.demander("kill"), "ok");
    banc.souris(640.0, 400.0);
    banc.bouton(0x110, true);
    banc.bouton(0x110, false);
    attendre("la fin de kitty", || ouvertes() == 0);
}
