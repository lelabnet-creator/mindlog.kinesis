//! The named procedures of `kinesis.db` (QUO-31): called by a key, an event,
//! the Lua and each other; none leaves while something calls it, and none is
//! written over unknowingly.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use kinesis_ipc::{Configurer, Declaration, Demande, Depot, Espece, Reponse};
use serde_json::{Value as Json, json};

use crate::banc::wait_for;
use crate::declarations::declare;
use crate::lua::Maison;

/// Goes to this screen: what the tests see of a procedure that was played.
const ALLER: &str =
    "return function(n) hl.dispatch(hl.dsp.focus({ workspace = n or 2 })) return n end";

fn procedure(nom: &str, lua: &str) -> Declaration {
    let valeur = json!({ "description": format!("essai de {nom}"), "lua": lua });
    declare(Espece::Procedure, nom, valeur)
}

impl Maison {
    fn proc_ok(&self, arguments: &[&str]) -> String {
        let sortie = self.tool("proc", arguments);
        let erreur = String::from_utf8_lossy(&sortie.stderr);
        assert!(sortie.status.success(), "{arguments:?} : {erreur}");
        String::from_utf8(sortie.stdout).unwrap()
    }

    fn proc_refused(&self, arguments: &[&str]) -> String {
        let sortie = self.tool("proc", arguments);
        assert!(!sortie.status.success(), "{arguments:?} aurait dû échouer");
        String::from_utf8(sortie.stderr).unwrap()
    }

    fn screen(&self) -> u32 {
        match self.ask(&Demande::Etat) {
            Reponse::Etat(etat) => etat.numero,
            autre => panic!("{autre:?}"),
        }
    }

    /// `Alt` and this function key.
    fn press(&self, rang: u32) {
        let touches = Demande::Touches(vec![56, 58 + rang]);
        assert_eq!(self.ask(&touches), Reponse::Fait);
    }

    fn overwritten(&self, changements: Vec<Declaration>) -> Reponse {
        self.ask(&Demande::Configurer(Configurer {
            changements,
            ecraser: true,
            ..Configurer::default()
        }))
    }

    /// The domain of a desktop, with its procedures.
    fn with_desktop(&self, changements: Vec<Declaration>) {
        let depot = Depot {
            version: 1,
            depuis: Some(0),
            valeurs: [("bar".to_owned(), Some(json!(1)))].into(),
        };
        let fait = self.ask(&Demande::Configurer(Configurer {
            changements,
            domaines: [("desktop".to_owned(), depot)].into(),
            ..Configurer::default()
        }));
        assert!(matches!(fait, Reponse::Configure { .. }), "{fait:?}");
    }
}

/// A key calls one, which calls another; both outlive a restart, and changed,
/// they answer at once.
#[test]
fn a_key_an_event_and_the_lua_call_them() {
    let mut maison = Maison::new();
    // Without any Lua, a reload has nothing to read again.
    let entree = maison.write("a.lua", "hl.config({ general = { border_size = 7 } })");
    maison.lua_ok(&["inject", &entree]);
    maison.start();
    let mode = Declaration {
        valeur: Some(json!({
            "description": "va au troisième écran",
            "lua": "return function() proc.aller(3) end",
            "on": ["config.reloaded"],
        })),
        ..procedure("mode", "")
    };
    // In one batch, whatever the order.
    maison.configured(vec![
        declare(Espece::Bind, "ALT + F5", json!({ "action": "proc.mode" })),
        declare(
            Espece::Bind,
            "ALT + F6",
            json!({ "action": { "proc.aller": 4 } }),
        ),
        mode,
        procedure("aller", ALLER),
    ]);
    for depart in 0..2 {
        assert_eq!(maison.screen(), 1, "départ {depart}");
        maison.press(5);
        wait_for("la touche appelle", || maison.screen() == 3);
        maison.press(6);
        wait_for("avec son argument", || maison.screen() == 4);
        assert_eq!(maison.hyprctl("reload"), "ok");
        wait_for("l'événement appelle", || maison.screen() == 3);
        maison.stop();
        maison.start();
    }
    // The Lua and `hyprctl eval` too; the value comes back.
    let entree = maison.write("a.lua", "hl.bind('ALT + F7', function() proc.aller(5) end)");
    maison.lua_ok(&["inject", &entree]);
    maison.press(7);
    wait_for("le Lua appelle", || maison.screen() == 5);
    let dit = maison.hyprctl("repl return proc.aller(1)");
    assert!(dit.contains('1'), "{dit}");
    assert_eq!(maison.screen(), 1);
    // Changed, whoever calls it calls the new one.
    let autre = ALLER.replace("n or 2", "n + 3");
    let fait = maison.overwritten(vec![procedure("aller", &autre)]);
    assert!(matches!(fait, Reponse::Configure { .. }), "{fait:?}");
    maison.press(5);
    wait_for("la nouvelle répond", || maison.screen() == 6);
    // What fails says the way that led there, on the screen.
    let fautive = procedure("aller", "return function()\n error('non') end");
    maison.overwritten(vec![fautive]);
    maison.press(5);
    wait_for("la faute se dit", || match maison.ask(&Demande::Etat) {
        Reponse::Etat(etat) => etat.erreur.is_some_and(|dit| {
            dit == "Fichier : procédure mode (kinesis.db)\nCause : mode → aller:2: non"
        }),
        autre => panic!("{autre:?}"),
    });
}

/// None leaves while something calls it, and nothing calls what is not there.
#[test]
fn what_is_called_stays() {
    let mut maison = Maison::new();
    let entree = maison.write("a.lua", "hl.bind('ALT + F7', function() proc.lue() end)");
    let dit = maison.tool("lua", &["inject", &entree]);
    let dit = String::from_utf8_lossy(&dit.stderr).into_owned();
    assert!(
        dit.contains("le Lua a.lua, ligne 1 : proc.lue : procédure inconnue"),
        "{dit}"
    );
    // One that has a `proc` of its own, from one file to the other, is let be.
    maison.write("sienne.lua", "proc = { rien = function() end }");
    let sienne = maison.write(
        "b.lua",
        "require('sienne') hl.on('hyprland.start', function() proc.rien() end)",
    );
    maison.lua_ok(&["inject", &sienne]);
    maison.start();
    maison.configured(vec![procedure("lue", ALLER)]);
    maison.lua_ok(&["inject", &entree]);
    // Undoing it would leave the Lua without it.
    match maison.ask(&Demande::Annuler) {
        Reponse::Erreur(dit) => assert!(dit.contains("lue est encore appelée"), "{dit}"),
        autre => panic!("{autre:?}"),
    }
    maison.configured(vec![
        procedure("a", ALLER),
        procedure("b", "return function() proc.a() end"),
        declare(Espece::Bind, "ALT + F5", json!({ "action": "proc.b" })),
    ]);
    let gardees = maison.kept();
    for (changements, attendu) in [
        (
            vec![declare(Espece::Procedure, "a", None)],
            "procedure « a » : encore appelée par b",
        ),
        (
            vec![declare(Espece::Procedure, "b", None)],
            "encore appelée par le raccourci « ALT + F5 »",
        ),
        (
            vec![declare(Espece::Procedure, "lue", None)],
            "encore appelée par le Lua a.lua",
        ),
        (
            vec![procedure("c", "return function()\n\n proc.absente() end")],
            "procedure « c » : ligne 3 : proc.absente : procédure inconnue",
        ),
        (
            vec![declare(
                Espece::Bind,
                "ALT + F6",
                json!({ "action": "proc.absente" }),
            )],
            "bind « ALT + F6 » : proc.absente : procédure inconnue",
        ),
    ] {
        let dit = maison.refused(changements);
        assert!(dit.contains(attendu), "{attendu} : {dit}");
        assert_eq!(maison.kept(), gardees);
    }
    // Renamed with the one that calls it, all of it passes.
    let fait = maison.overwritten(vec![
        declare(Espece::Procedure, "a", None),
        procedure("nouvelle", ALLER),
        procedure("b", "return function() proc.nouvelle() end"),
    ]);
    assert!(matches!(fait, Reponse::Configure { .. }), "{fait:?}");
    // The whole batch comes back at once.
    assert!(matches!(maison.ask(&Demande::Annuler), Reponse::Annule(_)));
    assert_eq!(maison.kept(), gardees);
}

/// A name is taken once, and written over only when asked.
#[test]
fn a_name_is_taken_once() {
    let mut maison = Maison::new();
    maison.start();
    maison.with_desktop(vec![
        procedure("aller", ALLER),
        // The same name, elsewhere.
        procedure("desktop.aller", "return function() return proc.lieu() end"),
        procedure("desktop.lieu", "return function() return 'bureau' end"),
    ]);
    let gardees = maison.kept();
    let autre = "return function(n) return n end";
    let dit = maison.refused(vec![procedure("aller", autre)]);
    assert!(dit.contains("existe déjà, et dit autre chose"), "{dit}");
    assert!(dit.contains(&format!("+ {autre}")), "{dit}");
    let place = |nom: &str, remplacee: &str| Declaration {
        valeur: Some(json!({
            "description": "à sa place",
            "lua": "return function() return 'mien, sur ' .. proc.desktop.lieu() end",
            "replaces": remplacee,
        })),
        ..procedure(nom, "")
    };
    for (nom, valeur, attendu) in [
        (
            "desktop",
            json!({ "description": "x", "lua": ALLER }),
            "nom d'un domaine",
        ),
        (
            "ailleurs.a",
            json!({ "description": "x", "lua": ALLER }),
            "n'est pas un domaine",
        ),
        (
            "Aller",
            json!({ "description": "x", "lua": ALLER }),
            "un nom s'écrit",
        ),
        (
            "end",
            json!({ "description": "x", "lua": ALLER }),
            "mot de Lua",
        ),
        (
            "a",
            json!({ "description": " ", "lua": ALLER }),
            "description",
        ),
        ("a", json!({ "lua": ALLER }), "\"description\", \"lua\""),
        (
            "a",
            json!({ "description": "x", "lua": "return 1" }),
            "est attendu",
        ),
        (
            "a",
            json!({ "description": "x", "lua": ALLER, "on": ["window.open"] }),
            "ne l'annonce pas encore",
        ),
        (
            "a",
            json!({ "description": "x", "lua": ALLER, "on": ["rien"] }),
            "événement inconnu",
        ),
        ("a", place("a", "aller").valeur.unwrap(), "du même domaine"),
        (
            "a",
            place("a", "desktop.rien").valeur.unwrap(),
            "n'existe pas",
        ),
    ] {
        let dit = maison.refused(vec![declare(Espece::Procedure, nom, valeur)]);
        assert!(dit.contains(attendu), "{attendu} : {dit}");
    }
    assert_eq!(maison.kept(), gardees);

    // The same again is no change; the same code under another name is told.
    maison.configured(vec![procedure("aller", ALLER)]);
    let copie = ALLER.replace(") return n", ")\n -- encore\n return n");
    let remarques = maison.configured(vec![procedure("copie", &copie)]);
    assert_eq!(
        remarques,
        ["procedure « copie » : le même code que « aller »"]
    );

    // Ours in the place of that of the desktop, which comes back after.
    let demander = |maison: &Maison| maison.hyprctl("repl return proc.desktop.aller()");
    assert!(
        demander(&maison).contains("bureau"),
        "{}",
        demander(&maison)
    );
    maison.configured(vec![place("lieu", "desktop.lieu")]);
    assert!(
        demander(&maison).contains("mien, sur bureau"),
        "{}",
        demander(&maison)
    );
    let dit = maison.refused(vec![place("lieu2", "desktop.lieu")]);
    assert!(dit.contains("« lieu » remplace déjà"), "{dit}");
    maison.configured(vec![declare(Espece::Procedure, "lieu", None)]);
    assert!(!demander(&maison).contains("mien"), "{}", demander(&maison));
}

/// The command, in a session and out of it.
#[test]
fn the_command_writes_tells_and_goes_back() {
    for en_session in [false, true] {
        let mut maison = Maison::new();
        if en_session {
            maison.start();
        }
        let un = maison.write("un.lua", "return function() return 1 end\n");
        let deux = maison.write("deux.lua", "return function() return proc.un() end\n");
        maison.proc_ok(&["create", "un", &un, "--description", "Rend un"]);
        let dit = maison.proc_refused(&["create", "un", &deux, "--description", "Autre"]);
        assert!(dit.contains("existe déjà"), "{dit}");
        let reglee = ["--description", "Rend un aussi", "--on", "config.reloaded"];
        maison.proc_ok(&[&["create", "deux", &*deux][..], &reglee].concat());
        let dit = maison.proc_ok(&["list"]);
        let attendu = "un — Rend un\n    appelée par deux\n\
                       deux — Rend un aussi\n    appelée par l'événement config.reloaded\n";
        assert_eq!(dit, attendu);
        for refus in [["rename", "un", "uno"].as_slice(), &["forget", "un"]] {
            let dit = maison.proc_refused(refus);
            assert!(dit.contains("encore appelée par deux"), "{dit}");
        }

        // By the editor, then only its description.
        let editeur = maison.dossier.join("editeur");
        fs::write(
            &editeur,
            "#!/bin/sh\nsed -i 's/return 1/return 11/' \"$1\"\n",
        )
        .unwrap();
        fs::set_permissions(&editeur, fs::Permissions::from_mode(0o755)).unwrap();
        maison.proc_ok(&["edit", "un"]);
        maison.proc_ok(&["edit", "un", "--description", "Rend onze"]);
        let dit = maison.proc_ok(&["show", "un"]);
        assert_eq!(dit, "-- Rend onze\nreturn function() return 11 end\n");
        fs::write(&editeur, "#!/bin/sh\necho 'faux(' >> \"$1\"\n").unwrap();
        let dit = maison.proc_refused(&["edit", "un"]);
        assert!(dit.contains("kinesis-proc-"), "{dit}");

        // Back to what the first change had left.
        let histoire = maison.proc_ok(&["history", "un"]);
        let lots: Vec<_> = histoire
            .lines()
            .map(|ligne| ligne.split_whitespace().next().unwrap().to_owned())
            .collect();
        assert_eq!(lots.len(), 3, "{histoire}");
        assert!(
            histoire.lines().next().unwrap().ends_with("edit un"),
            "{histoire}"
        );
        let premier = lots.last().unwrap();
        maison.proc_ok(&["restore", "un", premier]);
        let dit = maison.proc_ok(&["show", "un"]);
        assert_eq!(dit, "-- Rend un\nreturn function() return 1 end\n");
        assert!(maison.proc_ok(&["show", "un", &lots[0]]).contains("onze"));

        // What `config list` tells goes elsewhere, and does not write over.
        let liste = maison.config_ok(&["list", "procedure"]);
        let mut toutes: Json = serde_json::from_str(&liste).unwrap();
        toutes[0]["value"]["description"] = json!("D'ailleurs");
        let fichier = maison.write("toutes.json", &toutes.to_string());
        let dit = maison.config_refused(&["apply", &fichier]);
        assert!(dit.contains("+ description : D'ailleurs"), "{dit}");
        let dit = maison.config_ok(&["apply", &fichier, "--keep"]);
        assert_eq!(dit, "laissée comme elle est : un\n");
        maison.config_ok(&["apply", &fichier, "--overwrite"]);
        assert!(maison.proc_ok(&["show", "un"]).contains("D'ailleurs"));
        let sortie = maison.tool("check", &[]);
        let dit = String::from_utf8_lossy(&sortie.stdout).into_owned();
        assert!(sortie.status.success(), "{dit}");
    }
}
