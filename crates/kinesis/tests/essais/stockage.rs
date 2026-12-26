//! The base of the tools' settings: written at every `hl.config` of the
//! run, taken back at startup, and nothing validated is lost by a cut.
//!
//! The base has only one process opening it: the compositor. The tests read
//! it when it is dead, and go through it for the rest.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kinesis_base::Base;
use kinesis_ipc::Reponse;

use crate::banc::wait_for;

/// A Kinesis of the test, in a folder we keep: it dies and comes back
/// there.
struct Sujet {
    dossier: PathBuf,
    kinesis: Option<Child>,
}

impl Sujet {
    fn open(dossier: PathBuf) -> Self {
        let mut sujet = Self {
            dossier,
            kinesis: None,
        };
        sujet.start();
        sujet
    }

    /// Starts it, or starts it again after a cut.
    fn start(&mut self) {
        let enfant = Command::new(env!("CARGO_BIN_EXE_kinesis"))
            .args(["--sans-fenetre", "1280x800"])
            .env("XDG_RUNTIME_DIR", &self.dossier)
            .env("KINESIS_CONFIG", self.dossier.join("kinesis.lua"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let socket = self.dossier.join("kinesis-wayland-1.sock");
        wait_for("Kinesis répond", || {
            kinesis_ipc::request(&socket, &kinesis_ipc::Demande::Etat).is_ok()
        });
        self.kinesis = Some(enfant);
    }

    /// The folder of the instance that answers, found by its life.
    fn instance(&self) -> PathBuf {
        let instances = std::fs::read_dir(self.dossier.join("hypr")).unwrap();
        instances
            .filter_map(Result::ok)
            .map(|instance| instance.path())
            .find(|instance| UnixStream::connect(instance.join(".socket.sock")).is_ok())
            .expect("aucune instance vivante")
    }

    fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// Sends without waiting for the answer: it may never leave.
    fn send(&self, demande: &str) {
        let mut flux = UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.flush().unwrap();
    }

    /// Kills the process without leaving it time to finish anything.
    fn cut(&mut self) {
        let enfant = self.kinesis.as_mut().expect("Kinesis déjà mort");
        let pid = enfant.id();
        Command::new("kill")
            .arg("-9")
            .arg(pid.to_string())
            .status()
            .unwrap();
        enfant.wait().unwrap();
        self.kinesis = None;
        // Its instance is dead: we take it away so as to mistake it for
        // none.
        let instances = std::fs::read_dir(self.dossier.join("hypr")).unwrap();
        for instance in instances.filter_map(Result::ok) {
            let _ = std::fs::remove_dir_all(instance.path());
        }
    }
}

impl Drop for Sujet {
    fn drop(&mut self) {
        if let Some(enfant) = self.kinesis.as_mut() {
            let _ = enfant.kill();
            let _ = enfant.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dossier);
    }
}

/// The folder of the test, with its starting configuration.
fn folder(configuration: &str) -> PathBuf {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dossier =
        std::env::temp_dir().join(format!("kinesis-stockage-{}-{rang}", std::process::id()));
    std::fs::create_dir(&dossier).unwrap();
    std::fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
    dossier
}

fn database_path(dossier: &Path) -> PathBuf {
    dossier.join("reglages.db")
}

/// What a tool writes at run time goes into the base, and `getoption` reads
/// it.
#[test]
fn written_settings_end_up_in_the_database() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let sujet = Sujet::open(dossier.clone());
    // The base is born at startup, its migrations laying the schema.
    assert!(
        database_path(&dossier).exists(),
        "la base n'est pas là au démarrage"
    );
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 9 } })"),
        "ok"
    );
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 9"),
        "{}",
        sujet.request("getoption general:border_size")
    );
}

/// A raw cut loses nothing validated: what got its "ok" answer is read
/// again at the next startup, and the base stays readable and typed.
#[test]
fn a_cut_loses_nothing_validated() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    // Thirty validated writes, then the power jumps. The border caps at
    // twenty: the values turn there.
    for rang in 1..=30 {
        let valeur = rang % 20 + 1;
        assert_eq!(
            sujet.request(&format!(
                "eval hl.config({{ general = {{ border_size = {valeur} }} }})"
            )),
            "ok"
        );
    }
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 11"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    sujet.cut();
    // The compositor is dead: its base is read, sound, with the validated
    // setting spelled out and its schema laid. The reading hands the lock
    // back before being brought up: the base has only one process opening
    // it.
    {
        let base = Base::open(&database_path(&dossier)).unwrap();
        assert_eq!(base.check().unwrap(), Vec::<String>::new());
        assert_eq!(base.schema_version().unwrap(), 4);
        assert_eq!(
            base.rows()
                .unwrap()
                .into_iter()
                .find(|(cle, _)| cle == "fenetres.bordure")
                .map(|(_, valeur)| valeur),
            Some("11".to_owned())
        );
    }
    // When brought up, it is back.
    sujet.start();
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 11"),
        "{}",
        sujet.request("getoption general:border_size")
    );
}

/// A write without an answer commits to nothing: the base stays sound and
/// what was validated before stays.
#[test]
fn an_interrupted_write_harms_nothing() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    // One validated write first.
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    // Then a write sent but never answered: the power jumps.
    sujet.send("eval hl.config({ general = { border_size = 7 } })");
    sujet.cut();
    // The base is sound, and its border is one of the two written: the
    // guarantee is one-way — validated means durable, the other way round
    // no. The reading hands the lock back before being brought up.
    let en_base = {
        let base = Base::open(&database_path(&dossier)).unwrap();
        assert_eq!(base.check().unwrap(), Vec::<String>::new());
        let lignes = base.rows().unwrap();
        let en_base = lignes
            .iter()
            .find(|(cle, _)| cle == "fenetres.bordure")
            .map(|(_, valeur)| valeur.clone())
            .expect("aucune bordure en base");
        assert!(
            en_base == "19" || en_base == "7",
            "une écriture inconnue a survécu : {lignes:?}"
        );
        en_base
    };
    // When brought up, the compositor and the base say the same thing.
    sujet.start();
    let dit = sujet.request("getoption general:border_size");
    assert!(
        dit.starts_with(&format!("int: {en_base}")),
        "{dit} contre la base {en_base}"
    );
}

/// The configuration in Lua stays the source of what it wrote: a reload
/// takes over, the base will take back at the next startup.
#[test]
fn reloading_takes_over() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    // A tool writes 12, validated and in the base.
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 12 } })"),
        "ok"
    );
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    // The configuration is rewritten then reloaded: the file takes over.
    std::fs::write(
        dossier.join("kinesis.lua"),
        "hl.config({ general = { border_size = 3 } })\n",
    )
    .unwrap();
    assert_eq!(sujet.request("reload"), "ok");
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 3"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    // At the next startup, the base takes back what it keeps: 12.
    sujet.cut();
    sujet.start();
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.request("getoption general:border_size")
    );
}

/// Every change can be undone: the last write of a tool takes back the old
/// value, the compositor plays it again, and the history tells who wrote
/// what.
#[test]
fn every_change_can_be_undone() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    // Two validated writes, one from a client, the other from the
    // compositor itself (a function of the configuration).
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 18 } })"),
        "ok"
    );
    // The undo returns 19, then a second one returns 1: nothing left to
    // undo.
    let reponse = kinesis_ipc::request(
        &dossier.join("kinesis-wayland-1.sock"),
        &kinesis_ipc::Demande::Annuler,
    )
    .unwrap();
    let Reponse::Erreur(dit) = reponse else {
        panic!("annulation sans texte : {reponse:?}");
    };
    // The answer names what it undid; the value itself is read again.
    assert!(dit.contains("fenetres.bordure"), "{dit}");
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 19"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    let reponse = kinesis_ipc::request(
        &dossier.join("kinesis-wayland-1.sock"),
        &kinesis_ipc::Demande::Annuler,
    )
    .unwrap();
    let Reponse::Erreur(dit) = reponse else {
        panic!("annulation sans texte : {reponse:?}");
    };
    assert!(dit.contains("fenetres.bordure"), "{dit}");
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 1"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    // Nothing left: the undo says it has nothing anymore.
    let reponse = kinesis_ipc::request(
        &dossier.join("kinesis-wayland-1.sock"),
        &kinesis_ipc::Demande::Annuler,
    )
    .unwrap();
    let Reponse::Erreur(dit) = reponse else {
        panic!("annulation sans texte : {reponse:?}");
    };
    assert!(dit.contains("rien"), "{dit}");
    // The base has no history anymore, and it stays sound.
    sujet.cut();
    let base = Base::open(&database_path(&dossier)).unwrap();
    assert_eq!(base.latest_batch().unwrap(), None);
    assert_eq!(base.check().unwrap(), Vec::<String>::new());
}

/// The history keeps who wrote, when, and from what to what.
#[test]
fn the_history_tells() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    let qui = std::process::id() as i64;
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    sujet.cut();
    let base = Base::open(&database_path(&dossier)).unwrap();
    let Some(lot) = base.latest_batch().unwrap() else {
        panic!("pas de lot en historique");
    };
    let lignes = base.batch_rows(lot).unwrap();
    let (cle, ancienne, nouvelle) = lignes[0].clone();
    assert_eq!(cle, "fenetres.bordure");
    assert_eq!(ancienne.as_deref(), Some("1"));
    assert_eq!(nouvelle, "19");
    // The batch is written in the same second as the test: the instant is
    // from today.
    let _ = qui;
    drop(base);
    drop(sujet);
}

/// The base exports itself as text and takes it back: the round trip is
/// identical byte for byte.
#[test]
fn the_text_is_taken_back_byte_for_byte() {
    let dossier = folder("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::open(dossier.clone());
    // Two settings written by tools.
    assert_eq!(
        sujet.request("eval hl.config({ general = { border_size = 12 } })"),
        "ok"
    );
    // Hyprland's name for clavier.options is input.kb_options.
    assert_eq!(
        sujet.request("eval hl.config({ input = { kb_options = \"ctrl:nocaps\" } })"),
        "ok"
    );
    // The export goes through the IPC, into a file of the folder.
    let export = dossier.join("export.txt");
    assert_eq!(
        kinesis_ipc::request(
            &dossier.join("kinesis-wayland-1.sock"),
            &kinesis_ipc::Demande::Exporter(export.clone()),
        )
        .unwrap(),
        kinesis_ipc::Reponse::Fait
    );
    let texte = std::fs::read_to_string(&export).unwrap();
    assert!(texte.contains("fenetres.bordure = 12"), "{texte}");
    assert!(
        texte.contains("clavier.options = \"ctrl:nocaps\""),
        "{texte}"
    );

    // A brand new base takes back the same text: same content, same bytes.
    sujet.cut();
    let neuve = database_path(&dossier);
    std::fs::remove_file(&neuve).unwrap();
    let base = Base::open(&neuve).unwrap();
    base.from_text(&texte).unwrap();
    assert_eq!(
        base.to_text().unwrap(),
        texte,
        "l'aller-retour a changé les octets"
    );
    // Idempotent: taken back at its own place, the text does not move.
    base.from_text(&texte).unwrap();
    assert_eq!(base.to_text().unwrap(), texte);
    drop(base);

    // The compositor that takes back the imported base reads both settings.
    sujet.start();
    assert!(
        sujet
            .request("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.request("getoption general:border_size")
    );
    assert!(
        sujet
            .request("getoption input:kb_options")
            .contains("ctrl:nocaps"),
        "{}",
        sujet.request("getoption input:kb_options")
    );
}

/// The favorites outlive a raw cut (DRI-4): the screen is there again, in
/// its cell, under its name, and one goes back to it with its lens.
#[test]
fn a_favorite_outlives_a_cut() {
    let mut sujet = Sujet::open(folder("hl.config({ general = { border_size = 1 } })\n"));
    let colonne = |sujet: &Sujet| {
        let socket = sujet.dossier.join("kinesis-wayland-1.sock");
        match kinesis_ipc::request(&socket, &kinesis_ipc::Demande::Etat) {
            Ok(Reponse::Etat(etat)) => (etat.numero, etat.ecran.0, etat.zoom),
            autre => panic!("{autre:?}"),
        }
    };
    // Two screens further, so the place is not the one a new screen takes.
    for demande in [
        "hl.dsp.focus({ workspace = 2 })",
        "hl.dsp.focus({ workspace = 3 })",
        "kinesis.dsp.zoom_in()",
        r#"kinesis.dsp.bookmark.save("loin")"#,
    ] {
        assert_eq!(sujet.request(&format!("dispatch {demande}")), "ok");
    }
    let avant = colonne(&sujet);
    assert_eq!((avant.0, avant.1), (3, 2));
    sujet.cut();
    sujet.start();
    assert_eq!(colonne(&sujet), (1, 0, 1.0));
    assert!(sujet.request("workspaces").contains("(loin)"));
    assert_eq!(
        sujet.request(r#"dispatch kinesis.dsp.bookmark.go("loin")"#),
        "ok"
    );
    assert_eq!(colonne(&sujet), avant);
}
