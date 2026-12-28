//! What a client keeps of its own in `kinesis.db` (QUO-26): its version, its
//! values, their history, who is told, and how it is read outside a session.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use kinesis_ipc::{Configurer, Declaration, Demande, Depot, Espece, Lot, Programme, Reponse};
use serde_json::{Value as Json, json};

use crate::lua::Maison;

const BUREAU: &str = "desktop";

fn deposit(version: u32, depuis: impl Into<Option<u32>>, valeurs: Json) -> Depot {
    let valeurs = serde_json::from_value(valeurs).unwrap();
    Depot {
        version,
        depuis: depuis.into(),
        valeurs,
    }
}

fn border(valeur: i32) -> Declaration {
    Declaration {
        espece: Espece::Reglage,
        nom: "windows.border".into(),
        valeur: Some(valeur.into()),
    }
}

fn configure(changements: Vec<Declaration>, depot: Depot) -> Demande {
    Demande::Configurer(Configurer {
        motif: "essai".into(),
        changements,
        domaines: BTreeMap::from([(BUREAU.into(), depot)]),
        ..Configurer::default()
    })
}

impl Maison {
    fn deposited(&self, changements: Vec<Declaration>, depot: Depot) -> i64 {
        match self.ask(&configure(changements, depot)) {
            Reponse::Configure { lot, .. } => lot,
            autre => panic!("accepté attendu, reçu {autre:?}"),
        }
    }

    /// The version and the values of the client, and the batch they are of.
    fn desktop(&self) -> (u32, Json, i64) {
        let demande = Demande::LireDomaine {
            domaine: BUREAU.into(),
        };
        match self.ask(&demande) {
            Reponse::Domaine {
                version,
                lot,
                valeurs,
            } => (version, json!(valeurs), lot),
            autre => panic!("{autre:?}"),
        }
    }

    pub fn past(&self, domaine: &str, avant: Option<i64>) -> Vec<Lot> {
        let demande = Demande::Historique {
            domaine: domaine.into(),
            combien: 50,
            avant,
        };
        match self.ask(&demande) {
            Reponse::Historique(lots) => lots,
            autre => panic!("{autre:?}"),
        }
    }

    /// Follows these domains; what comes arrives here. The `done` came.
    pub fn follow(&self, domaines: &[&str]) -> Receiver<Reponse> {
        let domaines = domaines.iter().map(|&nom| nom.to_owned()).collect();
        let nouvelles = kinesis_ipc::watch(&self.socket(), domaines).unwrap();
        let (envoi, reception) = channel();
        std::thread::spawn(move || {
            for nouvelle in nouvelles.map_while(Result::ok) {
                if envoi.send(nouvelle).is_err() {
                    return;
                }
            }
        });
        assert_eq!(next(&reception), Reponse::Fait);
        reception
    }

    fn domain_ok(&self, arguments: &[&str]) -> Json {
        let sortie = self.tool("domain", arguments);
        let erreur = String::from_utf8_lossy(&sortie.stderr);
        assert!(sortie.status.success(), "{arguments:?} : {erreur}");
        let texte = String::from_utf8(sortie.stdout).unwrap();
        serde_json::from_str(&texte).unwrap_or(texte.into())
    }

    fn domain_refused(&self, arguments: &[&str]) -> String {
        let sortie = self.tool("domain", arguments);
        assert!(!sortie.status.success(), "{arguments:?} aurait dû échouer");
        String::from_utf8(sortie.stderr).unwrap()
    }
}

fn next(nouvelles: &Receiver<Reponse>) -> Reponse {
    nouvelles.recv_timeout(Duration::from_secs(10)).unwrap()
}

pub fn changed(nouvelles: &Receiver<Reponse>) -> Lot {
    match next(nouvelles) {
        Reponse::Change(lot) => lot,
        autre => panic!("{autre:?}"),
    }
}

fn silent(nouvelles: &Receiver<Reponse>) {
    let recu = nouvelles.recv_timeout(Duration::from_millis(100));
    assert_eq!(recu, Err(RecvTimeoutError::Timeout));
}

/// A client declares its domain, makes it evolve along with a setting of the
/// compositor, finds everything again after a restart, and takes it back.
/// Another one, watching, learns each step.
#[test]
fn a_client_keeps_its_own_settings() {
    let mut maison = Maison::new();
    maison.start();
    assert_eq!(maison.desktop(), (0, json!({}), 0));
    let nouvelles = maison.follow(&[BUREAU]);
    let ailleurs = maison.follow(&["panneau", "kinesis"]);

    let depart = json!({ "barre": 28, "dock": { "côté": "bas", "taille": 48 } });
    let un = maison.deposited(Vec::new(), deposit(1, 0, depart.clone()));
    assert_eq!(maison.desktop(), (1, depart.clone(), un));
    let lot = changed(&nouvelles);
    assert_eq!((lot.numero, lot.pid), (un, i64::from(std::process::id())));
    assert!(lot.programme.starts_with("essais"), "{}", lot.programme);
    assert_eq!(lot.motif, "essai");
    let evolution = &lot.domaines[BUREAU];
    assert_eq!((evolution.version, evolution.depuis), (Some(1), Some(0)));
    assert_eq!(evolution.valeurs["barre"].apres, Some(28.into()));

    // The second version calls the bar otherwise, and wants thicker borders.
    let fin = maison.border();
    assert_ne!(fin, "int: 9");
    let deux = maison.deposited(
        vec![border(9)],
        deposit(2, 1, json!({ "barre": null, "barre.hauteur": 28 })),
    );
    assert!(deux > un);
    assert_eq!(maison.border(), "int: 9");
    let evolue = json!({ "barre.hauteur": 28, "dock": depart["dock"] });
    assert_eq!(maison.desktop(), (2, evolue.clone(), deux));
    let lot = changed(&nouvelles);
    let evolution = &lot.domaines[BUREAU];
    assert_eq!((evolution.version, evolution.depuis), (Some(2), Some(1)));
    assert_eq!(evolution.valeurs["barre"].avant, Some(28.into()));
    assert_eq!(evolution.valeurs["barre"].apres, None);
    assert_eq!(lot.changements[0].passage.apres, Some(9.into()));
    // Who follows the compositor alone learns it too; the first batch was
    // none of its business.
    assert_eq!(changed(&ailleurs), lot);

    // What was so already is no news.
    let encore = maison.deposited(Vec::new(), deposit(2, None, json!({ "barre.hauteur": 28 })));
    assert_eq!(encore, deux);
    silent(&nouvelles);

    // Not a word of it reads as something Kinesis would know.
    assert_eq!(maison.hyprctl("configerrors").trim(), "");
    maison.stop();
    maison.start();
    assert_eq!(maison.desktop(), (2, evolue, deux));
    assert_eq!(maison.border(), "int: 9");
    let passe = maison.past(BUREAU, None);
    let numeros: Vec<_> = passe.iter().map(|lot| lot.numero).collect();
    assert_eq!(numeros, [deux, un]);
    assert_eq!(passe[0], lot);
    assert_eq!(maison.past(BUREAU, Some(deux)), passe[1..]);
    assert_eq!(maison.past("kinesis", None), passe[..1]);

    // Taking it back gives everything of the batch, the version included.
    let nouvelles = maison.follow(&[BUREAU]);
    let demande = Demande::AnnulerDomaine {
        domaine: BUREAU.into(),
    };
    let Reponse::Change(defait) = maison.ask(&demande) else {
        panic!("annulation refusée");
    };
    assert_eq!(changed(&nouvelles), defait);
    assert_eq!(defait.defait, Some(deux));
    assert_eq!(defait.domaines[BUREAU].version, Some(1));
    assert_eq!(maison.desktop(), (1, depart, defait.numero));
    assert_eq!(maison.border(), fin);
    // Its number is never given to another.
    let trois = maison.deposited(Vec::new(), deposit(1, None, json!({ "barre": 30 })));
    assert!(trois > defait.numero && defait.numero > deux);
}

/// Refused, a batch leaves nothing, and each fault says where it is.
#[test]
fn a_refused_batch_leaves_nothing() {
    let mut maison = Maison::new();
    maison.start();
    let epaisseur = maison.border();
    maison.deposited(Vec::new(), deposit(1, 0, json!({ "barre": 28 })));
    let avant = maison.desktop();
    let nouvelles = maison.follow(&[BUREAU, "kinesis"]);
    let inconnu = Declaration {
        nom: "windows.inconnu".into(),
        ..border(3)
    };
    let demande = configure(
        vec![border(3), inconnu],
        deposit(1, 0, json!({ "barre": 40, "": 1 })),
    );
    let Reponse::Refuse(fautes) = maison.ask(&demande) else {
        panic!("refus attendu");
    };
    let lieux: Vec<_> = fautes
        .iter()
        .map(|f| (f.espece, f.domaine.as_deref(), f.nom.as_str()))
        .collect();
    assert_eq!(
        lieux,
        [
            (Some(Espece::Reglage), None, "windows.inconnu"),
            (None, Some(BUREAU), ""),
            (None, Some(BUREAU), ""),
        ]
    );
    assert!(fautes[1].message.contains("version 1, pas 0"), "{fautes:?}");
    // The setting was good, and the value too: nothing passed anyway.
    assert_eq!(maison.desktop(), avant);
    assert_eq!(maison.border(), epaisseur);
    silent(&nouvelles);
    for domaine in ["kinesis", "Bureau", ""] {
        let voulu = Configurer {
            domaines: BTreeMap::from([(domaine.into(), deposit(1, 0, json!({})))]),
            ..Configurer::default()
        };
        let reponse = maison.ask(&Demande::Configurer(voulu));
        assert!(matches!(reponse, Reponse::Refuse(_)), "{reponse:?}");
    }
    let rien = maison.ask(&Demande::Configurer(Configurer::default()));
    assert!(matches!(rien, Reponse::Refuse(_)), "{rien:?}");
}

/// A client that reads late misses nothing; one that never reads is parted
/// with, knows it, and never slows Kinesis down.
#[test]
fn a_watcher_that_does_not_read_holds_nothing_back() {
    let mut maison = Maison::new();
    maison.start();
    maison.deposited(Vec::new(), deposit(1, 0, json!({})));
    let follow = || {
        let mut flux = UnixStream::connect(maison.socket()).unwrap();
        flux.write_all(b"{\"watch\":{\"domains\":[\"desktop\"]}}\n")
            .unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        flux
    };
    let (en_retard, jamais) = (follow(), follow());
    // Each batch tells the value before and the one after: 2 Mio.
    let ecrire = |rang: u8| {
        let texte = char::from(b'a' + rang).to_string().repeat(1_000_000);
        maison.deposited(Vec::new(), deposit(1, None, json!({ "fond": texte })))
    };
    let premiers: Vec<_> = (0..5).map(ecrire).collect();
    let mut lignes = BufReader::new(en_retard).lines();
    assert_eq!(lignes.next().unwrap().unwrap(), "\"done\"");
    for attendu in premiers {
        let ligne = lignes.next().unwrap().unwrap();
        let Reponse::Change(lot) = serde_json::from_str(&ligne).unwrap() else {
            panic!();
        };
        assert_eq!(lot.numero, attendu);
    }
    drop(lignes);
    for rang in 5..22 {
        ecrire(rang);
    }
    let debut = Instant::now();
    maison.ask(&Demande::Etat);
    assert!(debut.elapsed() < Duration::from_millis(200));
    // Its stream ends: it is told by that. What it had not read is lost.
    let recues = BufReader::new(jamais).lines().map_while(Result::ok).count();
    assert!(recues < 22, "{recues}");
}

/// The Lua of a client is kept as it is: Kinesis does not run it, and does
/// not judge it.
#[test]
fn the_lua_of_a_client_is_kept_without_being_run() {
    let mut maison = Maison::new();
    let entree = maison.write("a.lua", "hl.config({ general = { border_size = 7 } })");
    maison.lua_ok(&["inject", &entree]);
    maison.start();
    let nouvelles = maison.follow(&[BUREAU]);
    let programme = |texte: &str| Programme {
        dossier: "/quelque/part".into(),
        entree: "bureau.lua".into(),
        sources: BTreeMap::from([("bureau.lua".into(), texte.into())]),
    };
    let injecter = |programme: Programme, perimes: &[&str]| Demande::Injecter {
        domaine: BUREAU.into(),
        motif: "essai".into(),
        programme,
        perimes: perimes.iter().map(|&nom| nom.into()).collect(),
    };
    let lire = Demande::LireLua {
        domaine: BUREAU.into(),
    };
    let annuler = Demande::AnnulerLua {
        domaine: BUREAU.into(),
    };
    let prevenu = || {
        let domaine = BUREAU.to_owned();
        assert_eq!(next(&nouvelles), Reponse::LuaChange { domaine });
    };
    assert_eq!(maison.ask(&lire), Reponse::Lua(None));
    let un = programme("bureau.barre({ hauteur = 28 }) -- hl.config inconnu ici");
    let deux = programme("ceci n'est pas du Lua (");
    for voulu in [&un, &deux] {
        assert_eq!(maison.ask(&injecter(voulu.clone(), &[])), Reponse::Fait);
        prevenu();
        assert_eq!(maison.ask(&lire), Reponse::Lua(Some(voulu.clone())));
    }
    assert_eq!(maison.border(), "int: 7");
    assert_eq!(maison.hyprctl("configerrors").trim(), "");
    let ailleurs = Programme {
        entree: "autre.lua".into(),
        ..un.clone()
    };
    for refusee in [
        injecter(un.clone(), &["windows.border"]),
        injecter(ailleurs, &[]),
    ] {
        let reponse = maison.ask(&refusee);
        assert!(matches!(reponse, Reponse::Erreur(_)), "{reponse:?}");
    }
    silent(&nouvelles);
    assert_eq!(maison.ask(&annuler), Reponse::Fait);
    prevenu();
    assert_eq!(maison.ask(&lire), Reponse::Lua(Some(un)));
    assert_eq!(maison.ask(&annuler), Reponse::Fait);
    assert_eq!(maison.ask(&lire), Reponse::Lua(None));
    assert!(matches!(maison.ask(&annuler), Reponse::Erreur(_)));
    // That of the compositor did not move.
    assert!(maison.lua_ok(&["list"]).contains("a.lua"));
}

/// Without a session, or from one that does not know it, the command reads
/// all the same; the database of someone else, without a trace.
#[test]
fn it_is_read_outside_the_session() {
    let mut maison = Maison::new();
    assert_eq!(
        maison.domain_ok(&["read", BUREAU]),
        json!({ "version": 0, "batch": 0, "values": {} })
    );
    assert_eq!(maison.domain_ok(&["list"]), json!({}));
    let base = maison.dossier.join("config/kinesis/kinesis.db");
    assert!(!base.exists());

    let depot = |texte: &str| maison.write("depot.json", texte);
    let fichier = depot(r#"{ "desktop": { "version": 1, "from": 0, "values": { "barre": 28 } } }"#);
    maison.domain_ok(&["apply", &fichier]);
    let refus = maison.domain_refused(&["apply", &fichier]);
    assert!(refus.contains("la base en est à la version 1"), "{refus}");
    let attendu = json!({ "version": 1, "batch": 1, "values": { "barre": 28 } });
    assert_eq!(maison.domain_ok(&["read", BUREAU]), attendu);
    assert_eq!(maison.domain_ok(&["list"]), json!({ "desktop": 1 }));

    // From the session, then next to it, by who does not know its socket.
    maison.start();
    let depot = deposit(1, None, json!({ "barre": 30 }));
    maison.deposited(Vec::new(), depot);
    let attendu = json!({ "version": 1, "batch": 2, "values": { "barre": 30 } });
    assert_eq!(maison.domain_ok(&["read", BUREAU]), attendu);
    let passe = maison.domain_ok(&["history", BUREAU, "1"]);
    assert_eq!(passe.as_array().unwrap().len(), 1);
    assert_eq!(passe[0]["domains"][BUREAU]["values"]["barre"]["before"], 28);
    let sortie = maison.command().args(["domain", "read", BUREAU]).output();
    let sortie = sortie.unwrap();
    assert!(sortie.status.success(), "{sortie:?}");
    assert_eq!(
        serde_json::from_slice::<Json>(&sortie.stdout).unwrap(),
        attendu
    );
    maison.stop();

    // The login screen reads it from another account: a closed folder shows
    // that nothing is written there.
    let ailleurs = maison.dossier.join("ailleurs");
    fs::create_dir(&ailleurs).unwrap();
    for suffixe in ["", "-wal"] {
        let nom = format!("kinesis.db{suffixe}");
        let source = base.with_file_name(&nom);
        if source.exists() {
            fs::copy(source, ailleurs.join(&nom)).unwrap();
            fs::set_permissions(ailleurs.join(&nom), fs::Permissions::from_mode(0o400)).unwrap();
        }
    }
    fs::set_permissions(&ailleurs, fs::Permissions::from_mode(0o500)).unwrap();
    let copie = ailleurs.join("kinesis.db");
    let copie = copie.to_str().unwrap();
    let vide = Maison::new();
    let lu = vide.domain_ok(&["read", BUREAU, "--database", copie]);
    let refus = vide.domain_refused(&["undo", BUREAU, "--database", copie]);
    let lua = vide.domain_ok(&["lua", BUREAU, "--database", copie]);
    fs::set_permissions(&ailleurs, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(lu, attendu);
    assert_eq!(lua, Json::Null);
    assert!(refus.contains("se lit seulement"), "{refus}");
    assert!(!vide.dossier.join("config").exists());

    maison.domain_ok(&["undo", BUREAU]);
    maison.domain_ok(&["undo", BUREAU]);
    assert!(
        maison
            .domain_refused(&["undo", BUREAU])
            .contains("rien à annuler")
    );
    assert_eq!(maison.domain_ok(&["list"]), json!({}));
}
