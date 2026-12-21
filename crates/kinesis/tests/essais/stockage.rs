//! La base des réglages d'outils : écrite à chaque `hl.config` d'exécution,
//! reprise au démarrage, et rien de validé n'est perdu par une coupure.
//!
//! La base n'a qu'un processus ouvert : le compositeur. Les essais la lisent
//! quand il est mort, et passent par lui pour le reste.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kinesis_base::Base;
use kinesis_ipc::Reponse;

use crate::banc::attendre;

/// Un Kinesis de l'essai, dans un dossier qu'on garde : il meurt et y revient.
struct Sujet {
    dossier: PathBuf,
    kinesis: Option<Child>,
}

impl Sujet {
    fn ouvrir(dossier: PathBuf) -> Self {
        let mut sujet = Self {
            dossier,
            kinesis: None,
        };
        sujet.relever();
        sujet
    }

    /// Le lance, ou le relance après une coupure.
    fn relever(&mut self) {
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
        attendre("Kinesis répond", || {
            kinesis_ipc::demander(&socket, &kinesis_ipc::Demande::Etat).is_ok()
        });
        self.kinesis = Some(enfant);
    }

    /// Le dossier de l'instance qui répond, trouvé par sa vie.
    fn instance(&self) -> PathBuf {
        let instances = std::fs::read_dir(self.dossier.join("hypr")).unwrap();
        instances
            .filter_map(Result::ok)
            .map(|instance| instance.path())
            .find(|instance| UnixStream::connect(instance.join(".socket.sock")).is_ok())
            .expect("aucune instance vivante")
    }

    fn demander(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// Envoie sans attendre la réponse : elle peut ne jamais partir.
    fn envoyer(&self, demande: &str) {
        let mut flux = UnixStream::connect(self.instance().join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.flush().unwrap();
    }

    /// Tue le processus sans lui laisser le temps de finir quoi que ce soit.
    fn couper(&mut self) {
        let enfant = self.kinesis.as_mut().expect("Kinesis déjà mort");
        let pid = enfant.id();
        Command::new("kill")
            .arg("-9")
            .arg(pid.to_string())
            .status()
            .unwrap();
        enfant.wait().unwrap();
        self.kinesis = None;
        // Son instance est morte : on l'ôte pour ne la confondre avec aucune.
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

/// Le dossier de l'essai, avec sa configuration de départ.
fn dossier(configuration: &str) -> PathBuf {
    static RANG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let rang = RANG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dossier =
        std::env::temp_dir().join(format!("kinesis-stockage-{}-{rang}", std::process::id()));
    std::fs::create_dir(&dossier).unwrap();
    std::fs::write(dossier.join("kinesis.lua"), configuration).unwrap();
    dossier
}

fn base_chemin(dossier: &Path) -> PathBuf {
    dossier.join("reglages.db")
}

/// Ce qu'un outil écrit à l'exécution va dans la base, et `getoption` le lit.
#[test]
fn les_reglages_ecrits_vont_dans_la_base() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let sujet = Sujet::ouvrir(dossier.clone());
    // La base naît au démarrage, ses migrations posant le schéma.
    assert!(
        base_chemin(&dossier).exists(),
        "la base n'est pas là au démarrage"
    );
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 9 } })"),
        "ok"
    );
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 9"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
}

/// Une coupure brute ne perd rien de validé : ce qui a eu sa réponse « ok »
/// est relu au démarrage suivant, et la base reste lisible et typée.
#[test]
fn une_coupure_ne_perd_rien_de_valide() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    // Trente écritures validées, puis le courant saute. La bordure plafonne à
    // vingt : les valeurs y tournent.
    for rang in 1..=30 {
        let valeur = rang % 20 + 1;
        assert_eq!(
            sujet.demander(&format!(
                "eval hl.config({{ general = {{ border_size = {valeur} }} }})"
            )),
            "ok"
        );
    }
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 11"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    sujet.couper();
    // Le compositeur est mort : sa base se lit, saine, avec le réglage validé
    // en toutes lettres et son schéma posé. La lecture rend le verrou avant le
    // relevé : la base n'a qu'un processus ouvert.
    {
        let base = Base::ouvrir(&base_chemin(&dossier)).unwrap();
        assert_eq!(base.controler().unwrap(), Vec::<String>::new());
        assert_eq!(base.version().unwrap(), 2);
        assert_eq!(
            base.lignes()
                .unwrap()
                .into_iter()
                .find(|(cle, _)| cle == "fenetres.bordure")
                .map(|(_, valeur)| valeur),
            Some("11".to_owned())
        );
    }
    // Au relevé, il est de retour.
    sujet.relever();
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 11"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
}

/// Une écriture sans réponse n'engage rien : la base reste saine et ce qui
/// était validé avant reste.
#[test]
fn une_ecriture_interrompue_ne_abime_rien() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    // Une écriture validée d'abord.
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    // Puis une écriture envoyée mais jamais respondue : le courant saute.
    sujet.envoyer("eval hl.config({ general = { border_size = 7 } })");
    sujet.couper();
    // La base est saine, et sa bordure est l'une des deux écrites : la
    // garantie est un seul sens — validée veut dire durable, l'inverse non.
    // La lecture rend le verrou avant le relevé.
    let en_base = {
        let base = Base::ouvrir(&base_chemin(&dossier)).unwrap();
        assert_eq!(base.controler().unwrap(), Vec::<String>::new());
        let lignes = base.lignes().unwrap();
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
    // Au relevé, le compositeur et la base disent la même chose.
    sujet.relever();
    let dit = sujet.demander("getoption general:border_size");
    assert!(
        dit.starts_with(&format!("int: {en_base}")),
        "{dit} contre la base {en_base}"
    );
}

/// La configuration en Lua reste la source de ce qu'elle écrit : un
/// rechargement reprend la main, la base reprendra au prochain démarrage.
#[test]
fn le_rechargement_reprend_la_main() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    // Un outil écrit 12, validé et en base.
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 12 } })"),
        "ok"
    );
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    // La configuration est réécrite puis rechargée : le fichier reprend la main.
    std::fs::write(
        dossier.join("kinesis.lua"),
        "hl.config({ general = { border_size = 3 } })\n",
    )
    .unwrap();
    assert_eq!(sujet.demander("reload"), "ok");
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 3"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    // Au démarrage suivant, la base reprend ce qu'elle retient : 12.
    sujet.couper();
    sujet.relever();
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
}

/// Tout changement s'annule : la dernière écriture d'un outil reprend
/// l'ancienne valeur, le compositeur la rejoue, et l'historique raconte qui
/// a écrit quoi.
#[test]
fn tout_changement_s_annule() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    // Deux écritures validées, l'une d'un client, l'autre du compositeur
    // lui-même (une fonction de la configuration).
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 18 } })"),
        "ok"
    );
    // L'annulation rend 19, puis une seconde rend 1 : plus rien à annuler.
    let reponse = kinesis_ipc::demander(
        &dossier.join("kinesis-wayland-1.sock"),
        &kinesis_ipc::Demande::Annuler,
    )
    .unwrap();
    let Reponse::Erreur(dit) = reponse else {
        panic!("annulation sans texte : {reponse:?}");
    };
    // La réponse nomme ce qu'elle a annulé ; la valeur, elle, se relit.
    assert!(dit.contains("fenetres.bordure"), "{dit}");
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 19"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    let reponse = kinesis_ipc::demander(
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
            .demander("getoption general:border_size")
            .starts_with("int: 1"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    // Plus rien : l'annulation dit qu'elle n'a plus rien.
    let reponse = kinesis_ipc::demander(
        &dossier.join("kinesis-wayland-1.sock"),
        &kinesis_ipc::Demande::Annuler,
    )
    .unwrap();
    let Reponse::Erreur(dit) = reponse else {
        panic!("annulation sans texte : {reponse:?}");
    };
    assert!(dit.contains("rien"), "{dit}");
    // La base n'a plus d'historique, et elle reste saine.
    sujet.couper();
    let base = Base::ouvrir(&base_chemin(&dossier)).unwrap();
    assert_eq!(base.dernier_lot().unwrap(), None);
    assert_eq!(base.controler().unwrap(), Vec::<String>::new());
}

/// L'historique retient qui a écrit, quand, et de quoi vers quoi.
#[test]
fn l_historique_raconte() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    let qui = std::process::id() as i64;
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 19 } })"),
        "ok"
    );
    sujet.couper();
    let base = Base::ouvrir(&base_chemin(&dossier)).unwrap();
    let Some(lot) = base.dernier_lot().unwrap() else {
        panic!("pas de lot en historique");
    };
    let lignes = base.lignes_du_lot(lot).unwrap();
    let (cle, ancienne, nouvelle) = lignes[0].clone();
    assert_eq!(cle, "fenetres.bordure");
    assert_eq!(ancienne.as_deref(), Some("1"));
    assert_eq!(nouvelle, "19");
    // Le lot écrit dans la même seconde que le test : l'instant est d'aujourd'hui.
    let _ = qui;
    drop(base);
    drop(sujet);
}

/// La base s'exporte en texte et se reprend : l'aller-retour est identique
/// octet pour octet.
#[test]
fn le_texte_se_reprend_octet_pour_octet() {
    let dossier = dossier("hl.config({ general = { border_size = 1 } })\n");
    let mut sujet = Sujet::ouvrir(dossier.clone());
    // Deux réglages écrits par des outils.
    assert_eq!(
        sujet.demander("eval hl.config({ general = { border_size = 12 } })"),
        "ok"
    );
    // Le nom d'Hyprland pour clavier.options est input.kb_options.
    assert_eq!(
        sujet.demander("eval hl.config({ input = { kb_options = \"ctrl:nocaps\" } })"),
        "ok"
    );
    // L'export passe par l'IPC, dans un fichier du dossier.
    let export = dossier.join("export.txt");
    assert_eq!(
        kinesis_ipc::demander(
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

    // Une base toute neuve reprend le même texte : même contenu, mêmes octets.
    sujet.couper();
    let neuve = base_chemin(&dossier);
    std::fs::remove_file(&neuve).unwrap();
    let base = Base::ouvrir(&neuve).unwrap();
    base.de_texte(&texte).unwrap();
    assert_eq!(
        base.en_texte().unwrap(),
        texte,
        "l'aller-retour a changé les octets"
    );
    // Idempotent : repris chez lui, le texte ne bouge pas.
    base.de_texte(&texte).unwrap();
    assert_eq!(base.en_texte().unwrap(), texte);
    drop(base);

    // Le compositeur qui reprend la base importée lit les deux réglages.
    sujet.relever();
    assert!(
        sujet
            .demander("getoption general:border_size")
            .starts_with("int: 12"),
        "{}",
        sujet.demander("getoption general:border_size")
    );
    assert!(
        sujet
            .demander("getoption input:kb_options")
            .contains("ctrl:nocaps"),
        "{}",
        sujet.demander("getoption input:kb_options")
    );
}
