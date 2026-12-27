//! The Lua kept in `kinesis.db` (QUO-24): put there from files, alone or
//! through a running Kinesis, and the only thing read afterwards.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::banc::wait_for;

/// A user without any configuration file, in a folder of their own.
pub struct Maison {
    pub dossier: PathBuf,
    pub kinesis: Option<Child>,
}

impl Maison {
    pub fn new() -> Self {
        static RANG: AtomicU32 = AtomicU32::new(0);
        let rang = RANG.fetch_add(1, Ordering::Relaxed);
        let dossier = std::env::temp_dir().join(format!("kl-{}-{rang}", std::process::id()));
        fs::create_dir_all(dossier.join("hypr")).unwrap();
        Self {
            dossier,
            kinesis: None,
        }
    }

    pub fn command(&self) -> Command {
        let mut commande = Command::new(env!("CARGO_BIN_EXE_kinesis"));
        commande
            .env("XDG_RUNTIME_DIR", &self.dossier)
            .env("XDG_CONFIG_HOME", self.dossier.join("config"))
            .env("HOME", &self.dossier)
            .env("TMPDIR", &self.dossier)
            .stdin(Stdio::null());
        for variable in [
            "KINESIS_CONFIG",
            "KINESIS_SOCKET",
            "WAYLAND_DISPLAY",
            "DISPLAY",
        ] {
            commande.env_remove(variable);
        }
        commande
    }

    pub fn socket(&self) -> PathBuf {
        self.dossier.join("kinesis-wayland-1.sock")
    }

    pub fn start(&mut self) {
        let journal = fs::File::create(self.dossier.join("journal")).unwrap();
        let enfant = self
            .command()
            .args(["--headless", "1280x800"])
            .stderr(journal)
            .spawn()
            .unwrap();
        self.kinesis = Some(enfant);
        wait_for("Kinesis répond", || {
            kinesis_ipc::request(&self.socket(), &kinesis_ipc::Demande::Etat).is_ok()
        });
    }

    pub fn stop(&mut self) {
        if let Some(mut enfant) = self.kinesis.take() {
            enfant.kill().unwrap();
            enfant.wait().unwrap();
            for instance in fs::read_dir(self.dossier.join("hypr")).unwrap().flatten() {
                let _ = fs::remove_dir_all(instance.path());
            }
        }
    }

    /// `kinesis lua …`, from the session if there is one.
    fn lua(&self, arguments: &[&str]) -> Output {
        self.tool("lua", arguments)
    }

    /// The same, for this command of Kinesis.
    pub fn tool(&self, outil: &str, arguments: &[&str]) -> Output {
        let mut commande = self.command();
        if self.kinesis.is_some() {
            commande.env("KINESIS_SOCKET", self.socket());
        }
        // An editor that changes the one thing it is told.
        commande.env("EDITOR", self.dossier.join("editeur"));
        commande.arg(outil).args(arguments).output().unwrap()
    }

    pub fn lua_ok(&self, arguments: &[&str]) -> String {
        let sortie = self.lua(arguments);
        let erreur = String::from_utf8_lossy(&sortie.stderr);
        assert!(sortie.status.success(), "{arguments:?} : {erreur}");
        String::from_utf8(sortie.stdout).unwrap()
    }

    fn lua_refused(&self, arguments: &[&str]) -> String {
        let sortie = self.lua(arguments);
        assert!(!sortie.status.success(), "{arguments:?} aurait dû échouer");
        String::from_utf8(sortie.stderr).unwrap()
    }

    pub fn hyprctl(&self, demande: &str) -> String {
        let instances = fs::read_dir(self.dossier.join("hypr")).unwrap();
        let mut flux = instances
            .flatten()
            .find_map(|instance| UnixStream::connect(instance.path().join(".socket.sock")).ok())
            .expect("aucune instance vivante");
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// What the configuration says, seen by the tools.
    fn seen(&self) -> Vec<String> {
        [
            "getoption general:border_size",
            "getoption general:gaps_in",
            "getoption input:kb_layout",
            "binds",
            "workspacerules",
            "configerrors",
        ]
        .map(|demande| self.hyprctl(demande))
        .to_vec()
    }

    pub fn border(&self) -> String {
        let dit = self.hyprctl("getoption general:border_size");
        dit.lines().next().unwrap_or_default().to_owned()
    }

    pub fn write(&self, nom: &str, texte: &str) -> String {
        let chemin = self.dossier.join("sources").join(nom);
        fs::create_dir_all(chemin.parent().unwrap()).unwrap();
        fs::write(&chemin, texte).unwrap();
        chemin.to_string_lossy().into_owned()
    }

    /// The configuration of the tests, in three files.
    fn write_sources(&self) -> String {
        self.write(
            "touches.lua",
            "hl.bind('SUPER + T', hl.dsp.exec_cmd('true'))
             hl.bind('SUPER + U', function() hl.dispatch(hl.dsp.focus({ workspace = 2 })) end)",
        );
        self.write(
            "sous/clavier.lua",
            "hl.config({ input = { kb_layout = 'fr' } })",
        );
        self.write(
            "hyprland.lua",
            "require('touches'); require('sous.clavier')
             hl.config({ general = { border_size = 7, gaps_in = 9 } })
             hl.workspace_rule({ workspace = '3', persistent = true })",
        )
    }
}

impl Drop for Maison {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Injected outside any session, then read by Kinesis with its files gone: it
/// says exactly what the files said.
#[test]
fn an_injected_configuration_is_worth_its_files() {
    let mut fichiers = Maison::new();
    let entree = fichiers.write_sources();
    let journal = fs::File::create(fichiers.dossier.join("journal")).unwrap();
    let mut commande = fichiers.command();
    commande
        .env("KINESIS_CONFIG", &entree)
        .args(["--headless", "1280x800"])
        .stderr(journal);
    fichiers.kinesis = Some(commande.spawn().unwrap());
    wait_for("Kinesis répond", || {
        kinesis_ipc::request(&fichiers.socket(), &kinesis_ipc::Demande::Etat).is_ok()
    });
    let attendu = fichiers.seen();
    assert!(attendu[0].starts_with("int: 7"), "{attendu:?}");

    let mut base = Maison::new();
    let entree = base.write_sources();
    let dit = base.lua_ok(&["inject", &entree]);
    assert!(dit.contains("sous/clavier.lua"), "{dit}");
    // No one else reads it.
    for fichier in fs::read_dir(base.dossier.join("config/kinesis")).unwrap() {
        let mode = fichier.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
    fs::remove_dir_all(base.dossier.join("sources")).unwrap();
    base.start();
    assert_eq!(base.seen(), attendu);
    // Its functions live, and a reload finds everything again.
    assert_eq!(base.hyprctl("reload"), "ok");
    assert_eq!(base.seen(), attendu);
}

/// Through a running Kinesis, it applies at once and stays; a fault changes
/// nothing, neither now nor at the next start.
#[test]
fn an_injection_applies_at_once_or_not_at_all() {
    let mut maison = Maison::new();
    maison.start();
    let entree = maison.write_sources();
    maison.lua_ok(&["inject", &entree]);
    assert_eq!(maison.border(), "int: 7");
    let avant = maison.seen();
    for faute in [
        "hl.config({ general = { border_size = 'rien' } })",
        "hl.config({ general = { border_size = 1 } }) error('non')",
        "require('absent')",
        "hl.config({ general = ",
    ] {
        let fautive = maison.write("fautive.lua", faute);
        let dit = maison.lua_refused(&["inject", &fautive]);
        assert!(dit.contains("rien n'est changé"), "{faute} : {dit}");
        assert_eq!(maison.seen(), avant, "{faute}");
    }
    maison.stop();
    maison.start();
    assert_eq!(maison.seen(), avant);
}

/// The last one to speak wins: what the Lua lays down anew takes the place of
/// what a tool had changed, and the rest of the tool stays.
#[test]
fn the_last_one_to_speak_wins() {
    let mut maison = Maison::new();
    maison.start();
    let entree = maison.write("a.lua", "hl.config({ general = { border_size = 7 } })");
    maison.lua_ok(&["inject", &entree]);
    let outil = "eval hl.config({ general = { border_size = 12, gaps_in = 3 } })";
    assert_eq!(maison.hyprctl(outil), "ok");
    // The Lua says nothing new of the border: the tool keeps it.
    maison.write(
        "a.lua",
        "hl.config({ general = { border_size = 7, gaps_out = 4 } })",
    );
    maison.lua_ok(&["inject", &entree]);
    assert_eq!(maison.border(), "int: 12");
    maison.write(
        "a.lua",
        "hl.config({ general = { border_size = 5, gaps_out = 4 } })",
    );
    maison.lua_ok(&["inject", &entree]);
    for _ in 0..2 {
        assert_eq!(maison.border(), "int: 5");
        let vide = maison.hyprctl("getoption general:gaps_in");
        assert!(vide.contains('3'), "{vide}");
        maison.stop();
        maison.start();
    }
}

/// One goes back to the Lua of before, down to the delivered configuration.
#[test]
fn an_injection_is_undone() {
    let mut maison = Maison::new();
    maison.start();
    let livree = maison.border();
    let entree = maison.write("a.lua", "hl.config({ general = { border_size = 7 } })");
    maison.lua_ok(&["inject", &entree]);
    maison.write("a.lua", "hl.config({ general = { border_size = 8 } })");
    maison.lua_ok(&["inject", &entree]);
    maison.lua_ok(&["undo"]);
    assert_eq!(maison.border(), "int: 7");
    maison.lua_ok(&["undo"]);
    assert_eq!(maison.border(), livree);
    let dit = maison.lua_refused(&["undo"]);
    assert!(dit.contains("rien à annuler"), "{dit}");
}

/// The editor opens the Lua of the database, and what it leaves goes back in;
/// a fault keeps what was typed. Taken out, the files are those put in.
#[test]
fn one_edits_and_takes_out() {
    let maison = Maison::new();
    let entree = maison.write_sources();
    maison.lua_ok(&["inject", &entree]);
    let editeur = |script: &str| {
        let chemin = maison.dossier.join("editeur");
        fs::write(&chemin, format!("#!/bin/sh\n{script}\n")).unwrap();
        let permis = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&chemin, permis).unwrap();
    };
    editeur("true");
    assert!(maison.lua_ok(&["edit"]).contains("rien n'a changé"));
    editeur("sed -i 's/border_size = 7/border_size = 6/' \"$1\"");
    maison.lua_ok(&["edit"]);
    editeur("echo 'hl.config({ general = { gaps_in = 1 } })' >> \"$1\"");
    maison.lua_ok(&["edit", "sous/clavier.lua"]);
    editeur("echo 'faux(' >> \"$1\"");
    let dit = maison.lua_refused(&["edit"]);
    let garde = |dossier: &Path| {
        fs::read_dir(dossier)
            .unwrap()
            .flatten()
            .map(|entree| entree.path())
            .find(|chemin| chemin.to_string_lossy().contains("kinesis-lua-"))
    };
    let garde = garde(&maison.dossier).expect("le dossier de l'éditeur est gardé");
    assert!(dit.contains(&*garde.to_string_lossy()), "{dit}");

    let sortie = maison.dossier.join("sortie");
    maison.lua_ok(&["extract", &sortie.to_string_lossy()]);
    let lire = |nom: &str| fs::read_to_string(sortie.join(nom)).unwrap();
    assert!(lire("hyprland.lua").contains("border_size = 6"));
    assert!(lire("sous/clavier.lua").contains("gaps_in = 1"));
    assert_eq!(
        lire("touches.lua"),
        fs::read_to_string(maison.dossier.join("sources/touches.lua")).unwrap()
    );
    maison.lua_refused(&["extract", &sortie.to_string_lossy()]);
}

/// The old file is no longer read: it is said, with what to do of it.
#[test]
fn the_file_of_before_is_named() {
    let mut maison = Maison::new();
    let ancien = maison.dossier.join("config/kinesis/kinesis.lua");
    fs::create_dir_all(ancien.parent().unwrap()).unwrap();
    fs::write(&ancien, "hl.config({ general = { border_size = 7 } })").unwrap();
    maison.start();
    assert_ne!(maison.border(), "int: 7");
    let journal = fs::read_to_string(maison.dossier.join("journal")).unwrap();
    assert!(journal.contains("kinesis lua inject"), "{journal}");
}
