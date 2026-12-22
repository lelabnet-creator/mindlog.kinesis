//! Our own `hyprctl` binary: the sub-commands hyprdesk calls, the exit codes
//! of Hyprland's client, and the replies of the request socket, to the
//! character. It runs against Kinesis alone — nothing from Hyprland takes
//! part, the binary is called by its path.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use crate::banc::{Banc, hyprctl_binaire, wait_for};

const CONFIG: &str = r#"
hl.config({
  general = { gaps_in = 5, gaps_out = 20, border_size = 1 },
})
"#;

/// The instance of the bench that the variables name.
fn signature(banc: &Banc) -> String {
    let instances = std::fs::read_dir(banc.dossier.join("hypr")).unwrap();
    instances
        .filter_map(Result::ok)
        .find(|instance| instance.path().join(".socket.sock").exists())
        .expect("aucune instance de requêtes")
        .file_name()
        .to_string_lossy()
        .into_owned()
}

/// Runs our binary the way hyprdesk does: in the environment of the bench.
/// Its PATH holds nothing: the binary alone, nothing of Hyprland reachable,
/// not even by accident.
fn run(banc: &Banc, arguments: &[&str]) -> (i32, String) {
    let sortie = Command::new(hyprctl_binaire())
        .args(arguments)
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env("HYPRLAND_INSTANCE_SIGNATURE", signature(banc))
        .env("PATH", banc.dossier.join("rien"))
        .output()
        .unwrap();
    (
        sortie.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&sortie.stdout).into_owned(),
    )
}

/// Like [`run`], without naming an instance: the newest directory with a
/// socket must answer.
fn run_sans_signature(banc: &Banc, arguments: &[&str]) -> (i32, String) {
    let sortie = Command::new(hyprctl_binaire())
        .args(arguments)
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
        .env("PATH", banc.dossier.join("rien"))
        .output()
        .unwrap();
    (
        sortie.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&sortie.stdout).into_owned(),
    )
}

/// A request on the request socket, to compare the replies.
fn socket(banc: &Banc, demande: &str) -> String {
    let chemin = banc
        .dossier
        .join("hypr")
        .join(signature(banc))
        .join(".socket.sock");
    let mut flux = UnixStream::connect(chemin).unwrap();
    flux.write_all(demande.as_bytes()).unwrap();
    flux.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reponse = String::new();
    flux.read_to_string(&mut reponse).unwrap();
    reponse
}

/// The sub-commands hyprdesk calls, each with the reply of the socket, to
/// the character, and the exit code 0 of Hyprland's client.
#[test]
fn the_subcommands_hyprdesk_calls_pass() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let _a = banc.window("a", (400, 300));

    // A dispatch with its effect, before the loop moves the focus away.
    let avant: Value = serde_json::from_str(&socket(&banc, "j/activewindow")).unwrap();
    let (code, sortie) = run(
        &banc,
        &["dispatch", "hl.dsp.window.float({ action = 'toggle' })"],
    );
    assert_eq!((code, sortie.trim()), (0, "ok"));
    let active: Value = serde_json::from_str(&socket(&banc, "j/activewindow")).unwrap();
    assert_eq!(active["class"], "a");
    assert_eq!(active["floating"], !avant["floating"].as_bool().unwrap());

    for (arguments, demande) in [
        (vec!["monitors", "-j"], "j/monitors"),
        (vec!["-j", "monitors"], "j/monitors"),
        (vec!["monitors"], "monitors"),
        (vec!["layers", "-j"], "j/layers"),
        (vec!["workspaces", "-j"], "j/workspaces"),
        (vec!["cursorpos"], "cursorpos"),
        (vec!["configerrors"], "configerrors"),
        (vec!["-j", "version"], "j/version"),
        (vec!["-j", "plugin", "list"], "j/plugin list"),
        (vec!["setcursor", "Breeze", "24"], "setcursor Breeze 24"),
        (
            vec!["dispatch", "hl.dsp.focus({ workspace = '2' })"],
            "dispatch hl.dsp.focus({ workspace = '2' })",
        ),
    ] {
        let (code, sortie) = run(&banc, &arguments);
        let reponse = socket(&banc, demande);
        assert_eq!(code, 0, "{arguments:?} → {sortie}");
        // The client adds exactly one newline to the reply of the socket.
        assert_eq!(sortie, format!("{reponse}\n"), "{arguments:?}");
        if demande.contains('j') {
            let _: Value = serde_json::from_str(&reponse).unwrap();
        }
    }
    // The monitors say the screen of the bench, one here.
    let ecrans: Value = serde_json::from_str(&socket(&banc, "j/monitors")).unwrap();
    assert_eq!(ecrans.as_array().map(Vec::len), Some(1));

    // A keyword set by the client: `keyword` is not part of the dialect any
    // more, Hyprland 0.57.2 answers like us (the equality with it is checked
    // in hyprctl.rs), and the config value stays as it was written.
    let (code, sortie) = run(&banc, &["keyword", "general:gaps_in", "9"]);
    assert_eq!((code, sortie.trim()), (0, "unknown request"));
    let reponse = socket(&banc, "getoption general:border_size");
    assert!(reponse.contains("int: 1"), "{reponse}");
}

/// The faults keep the exit codes of Hyprland's client: the usage, the
/// missing instance, the too-few arguments, the connect fault, the error in
/// the reply.
#[test]
fn the_faults_keep_the_exit_codes_of_hyprland() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let (code, sortie) = run(&banc, &[]);
    assert_eq!(code, 1);
    assert!(sortie.starts_with("usage: hyprctl"), "{sortie}");
    for arguments in [
        vec!["--zz"],
        vec!["--help"],
        vec!["-"],
        vec!["--5"],
        vec!["-j", "-j", "monitors"],
    ] {
        let (code, sortie) = run(&banc, &arguments);
        assert_eq!(code, 1, "{arguments:?}");
        assert!(sortie.contains("usage: hyprctl"), "{arguments:?}");
    }
    // Too few arguments: the -1 of Hyprland's client, read as 255.
    for arguments in [
        vec!["keyword", "general:gaps_in"],
        vec!["dispatch"],
        vec!["setcursor"],
        vec!["eval"],
        vec!["plugin"],
        vec!["switchxkblayout", "main"],
    ] {
        let (code, sortie) = run(&banc, &arguments);
        assert_eq!(code, 255, "{arguments:?} → {sortie}");
        assert!(sortie.contains("Not enough arguments"), "{sortie}");
    }
    // An instance that answers nowhere: the connect fault, 4.
    let sortie = Command::new(hyprctl_binaire())
        .args(["monitors"])
        .env("XDG_RUNTIME_DIR", &banc.dossier)
        .env("HYPRLAND_INSTANCE_SIGNATURE", "absente")
        .output()
        .unwrap();
    assert_eq!(sortie.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&sortie.stdout).contains("Couldn't connect"),
        "{}",
        String::from_utf8_lossy(&sortie.stdout)
    );
    // A rank or a name that is not one.
    for (arguments, mot) in [
        (vec!["-i", "42", "monitors"], "no such instance"),
        (vec!["-i", "zz", "monitors"], "instance invalid"),
    ] {
        let (code, sortie) = run(&banc, &arguments);
        assert_eq!(code, 1, "{arguments:?} → {sortie}");
        assert!(sortie.contains(mot), "{sortie}");
    }
    // A reply starting with `error:` is the fault 7.
    let (code, sortie) = run(&banc, &["eval", "zz("]);
    assert_eq!(code, 7, "{sortie}");
    assert!(sortie.starts_with("error:"), "{sortie}");
    // `--follow` belongs to rollinglog alone.
    let (code, sortie) = run(&banc, &["--follow", "monitors"]);
    assert_eq!(code, 1, "{sortie}");
    assert!(sortie.contains("only 'rollinglog'"), "{sortie}");
    // Quiet: the work happens, nothing says it.
    let (code, sortie) = run(&banc, &["-q", "monitors"]);
    assert_eq!((code, sortie.as_str()), (0, ""));
}

/// `instances` reads the runtime root; `-i` takes a rank or a signature; and
/// without `HYPRLAND_INSTANCE_SIGNATURE`, the most recent directory holding
/// a request socket answers.
#[test]
fn instances_and_the_newest_one_without_a_signature() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let imitee = banc.dossier.join("hypr").join("signe_1700000000_999999");
    std::fs::create_dir(&imitee).unwrap();
    std::fs::write(
        imitee.join("hyprland.lock"),
        format!("{}\nwayland-1\n", std::process::id()),
    )
    .unwrap();
    let reel = banc
        .dossier
        .join("hypr")
        .join(signature(&banc))
        .join(".socket.sock");
    std::os::unix::fs::symlink(reel, imitee.join(".socket.sock")).unwrap();

    let (code, sortie) = run(&banc, &["instances"]);
    assert_eq!(code, 0, "{sortie}");
    let attendue = format!(
        "instance signe_1700000000_999999:\n\ttime: 1700000000\n\tpid: {}\n\twl socket: wayland-1",
        std::process::id()
    );
    assert!(sortie.contains(&attendue), "{sortie}");
    let (code, sortie) = run(&banc, &["-j", "instances"]);
    assert_eq!(code, 0, "{sortie}");
    let liste: Value = serde_json::from_str(&sortie).unwrap();
    assert_eq!(liste[0]["instance"], "signe_1700000000_999999");
    assert_eq!(liste[0]["pid"], u64::from(std::process::id()));
    assert_eq!(liste[0]["wl_socket"], "wayland-1");
    // A rank, a signature: both reach the same socket.
    for cibler in [
        vec!["-i", "0", "-j", "monitors"],
        vec!["-i", "signe_1700000000_999999", "cursorpos"],
    ] {
        let (code, _) = run(&banc, &cibler);
        assert_eq!(code, 0, "{cibler:?}");
    }
    // Without the variable, the newest directory holding a socket answers:
    // ours, created after the bench's.
    let (code, sortie) = run_sans_signature(&banc, &["-j", "version"]);
    assert_eq!(code, 0, "{sortie}");
    let version: Value = serde_json::from_str(&sortie).unwrap();
    assert_eq!(version["version"], "0.57.2");
    // A runtime root without any instance: the word of Hyprland.
    let vide = banc.dossier.join("vide");
    std::fs::create_dir(&vide).unwrap();
    let sortie = Command::new(hyprctl_binaire())
        .args(["monitors"])
        .env("XDG_RUNTIME_DIR", &vide)
        .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
        .output()
        .unwrap();
    assert_eq!(sortie.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&sortie.stdout).contains("HYPRLAND_INSTANCE_SIGNATURE not set!"),
        "{}",
        String::from_utf8_lossy(&sortie.stdout)
    );
}

/// A batch goes in one call, and JSON marks each of its commands, the blank
/// before the semicolon staying as Hyprland's client keeps it.
#[test]
fn a_batch_is_one_call() {
    let banc = Banc::with_config("1280x800", CONFIG);
    for (arguments, demande) in [
        (
            vec!["--batch", "submap ; getoption general:border_size"],
            "[[BATCH]]submap ; getoption general:border_size",
        ),
        (
            vec!["--batch", "-j", "submap ; getoption general:border_size"],
            "[[BATCH]]j/submap ;j/getoption general:border_size",
        ),
    ] {
        let (code, sortie) = run(&banc, &arguments);
        let reponse = socket(&banc, demande);
        assert_eq!(code, 0, "{arguments:?} → {sortie}");
        assert_eq!(sortie, format!("{reponse}\n"), "{arguments:?}");
    }
}

/// `reload` answers once the new configuration is in place, and the new
/// value is readable on the socket as soon as it answered.
#[test]
fn reload_answers_once_the_config_is_in_place() {
    let banc = Banc::with_config("1280x800", CONFIG);
    std::fs::write(
        banc.dossier.join("kinesis.lua"),
        "hl.config({ general = { border_size = 7 } })",
    )
    .unwrap();
    let (code, sortie) = run(&banc, &["reload"]);
    assert_eq!((code, sortie.trim()), (0, "ok"));
    let reponse = socket(&banc, "getoption general:border_size");
    assert!(reponse.contains("int: 7"), "{reponse}");
    assert!(reponse.contains("set: true"), "{reponse}");
    let (code, _) = run(&banc, &["configerrors"]);
    assert_eq!(code, 0);
}

/// The workspace the dispatch named becomes the active one, seen on the
/// socket as soon as the client answered.
#[test]
fn the_dispatches_reach_the_bench() {
    let banc = Banc::with_config("1280x800", CONFIG);
    let (code, sortie) = run(&banc, &["dispatch", "hl.dsp.focus({ workspace = '2' })"]);
    assert_eq!((code, sortie.trim()), (0, "ok"));
    wait_for("l'espace 2 actif", || {
        let actif = socket(&banc, "j/activeworkspace");
        actif.contains("\"id\": 2") && actif.contains("\"name\": \"2\"")
    });
}
