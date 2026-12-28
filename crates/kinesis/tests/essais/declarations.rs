//! What is declared without Lua (QUO-25): each kind changes through the
//! socket, outlives a restart, and a refusal says why without writing
//! anything.

use std::fs;
use std::path::Path;

use kinesis_ipc::{Configurer, Declaration, Demande, Espece, EtatFenetre, Reponse};
use serde_json::{Value as Json, json};

use crate::banc::{Banc, wait_for};
use crate::lua::Maison;

pub fn declare(espece: Espece, nom: &str, valeur: impl Into<Option<Json>>) -> Declaration {
    Declaration {
        espece,
        nom: nom.into(),
        valeur: valeur.into(),
    }
}

fn configure(changements: Vec<Declaration>) -> Demande {
    Demande::Configurer(Configurer {
        motif: "essai".into(),
        changements,
        ..Configurer::default()
    })
}

impl Maison {
    pub fn ask(&self, demande: &Demande) -> Reponse {
        kinesis_ipc::request(&self.socket(), demande).unwrap()
    }

    pub fn configured(&self, changements: Vec<Declaration>) -> Vec<String> {
        match self.ask(&configure(changements)) {
            Reponse::Configure { remarques, .. } => remarques,
            autre => panic!("accepté attendu, reçu {autre:?}"),
        }
    }

    pub fn refused(&self, changements: Vec<Declaration>) -> String {
        match self.ask(&configure(changements.clone())) {
            Reponse::Refuse(fautes) => {
                let lignes: Vec<_> = fautes.iter().map(ToString::to_string).collect();
                lignes.join("\n")
            }
            autre => panic!("refus attendu, reçu {autre:?} : {changements:?}"),
        }
    }

    pub fn kept(&self) -> Vec<Declaration> {
        match self.ask(&Demande::LireConfiguration { espece: None }) {
            Reponse::Configuration { declarations, .. } => declarations,
            autre => panic!("{autre:?}"),
        }
    }

    fn json(&self, demande: &str) -> Json {
        serde_json::from_str(&self.hyprctl(&format!("j/{demande}"))).unwrap()
    }

    /// The keys, the sub-mode and the action of each shortcut, sorted: the
    /// delivered configuration lays them down in any order.
    fn shortcuts(&self) -> Vec<(String, String, String)> {
        let lire = |r: &Json| {
            let texte = |champ: &str| r[champ].as_str().unwrap_or_default().to_owned();
            (texte("key"), texte("submap"), texte("dispatcher"))
        };
        let binds = self.json("binds");
        let mut lus: Vec<_> = binds.as_array().unwrap().iter().map(lire).collect();
        lus.sort();
        lus
    }

    /// What the session shows of everything the test declares.
    pub fn view(&self) -> (String, Vec<(String, String, String)>, Json, Json) {
        let moniteurs = self.json("monitors");
        (
            self.border(),
            self.shortcuts(),
            json!([moniteurs[0]["scale"], moniteurs[0]["transform"]]),
            self.json("workspacerules"),
        )
    }

    pub fn config_ok(&self, arguments: &[&str]) -> String {
        let sortie = self.tool("config", arguments);
        let erreur = String::from_utf8_lossy(&sortie.stderr);
        assert!(sortie.status.success(), "{arguments:?} : {erreur}");
        String::from_utf8(sortie.stdout).unwrap()
    }

    pub fn config_refused(&self, arguments: &[&str]) -> String {
        let sortie = self.tool("config", arguments);
        assert!(!sortie.status.success(), "{arguments:?} aurait dû échouer");
        String::from_utf8(sortie.stderr).unwrap()
    }
}

const LUA: &str = "
    hl.bind('SUPER + T', hl.dsp.exec_cmd('true'))
    hl.bind('SUPER + U', hl.dsp.exec_cmd('true'))
    hl.bind('SUPER + V', hl.dsp.exec_cmd('true'))
    hl.env('KINESIS_ESSAI', 'du lua')
    hl.config({ general = { border_size = 7 } })
    hl.workspace_rule({ workspace = '3', persistent = true })";

/// Everything at once over a Lua, then after a restart, then undone.
#[test]
fn each_kind_is_declared_outlives_a_restart_and_comes_undone() {
    let mut maison = Maison::new();
    let entree = maison.write("a.lua", LUA);
    maison.lua_ok(&["inject", &entree]);
    maison.start();
    let avant = maison.view();
    let trace = maison.dossier.join("trace");
    let ecrire = format!("sh -c 'echo $KINESIS_ESSAI >> {}'", trace.display());

    let remarques = maison.configured(vec![
        declare(Espece::Reglage, "windows.border", json!(4)),
        declare(
            Espece::Bind,
            "SUPER + T",
            json!({ "action": "hl.dsp.window.close" }),
        ),
        declare(Espece::Bind, "SUPER + U", json!({ "action": null })),
        declare(
            Espece::Bind,
            "rétrécir",
            json!({
                "keys": "left",
                "submap": "taille",
                "action": { "hl.dsp.window.resize": { "x": -10, "y": 0, "relative": true } },
                "options": { "repeating": true, "description": "Rétrécir" },
            }),
        ),
        declare(
            Espece::Monitor,
            "KINESIS-1",
            json!({ "scale": 2, "transform": 1 }),
        ),
        declare(Espece::WorkspaceRule, "5", json!({ "persistent": true })),
        declare(Espece::Env, "KINESIS_ESSAI", json!("de la base")),
        declare(Espece::Exec, "trace", json!(ecrire)),
        declare(Espece::Env, "KINESIS_ABSENT", None),
    ]);
    assert_eq!(
        remarques,
        ["env « KINESIS_ABSENT » : la base n'en disait rien"]
    );
    let gardees = maison.kept();
    assert_eq!(gardees.len(), 8);
    // Declared for the next start, not launched now.
    assert!(!trace.exists());

    for depart in 0..2 {
        let vue = maison.view();
        assert_eq!(vue.0, "int: 4");
        let dit = |touche: &str, mode: &str, action: &str| {
            (
                touche.to_owned(),
                mode.to_owned(),
                format!("HL.Dispatcher({action})"),
            )
        };
        assert_eq!(
            vue.1,
            [
                dit("T", "", "close"),
                dit("V", "", "exec_cmd"),
                dit("left", "taille", "resize")
            ],
            "départ {depart}"
        );
        assert_eq!(vue.2, json!([2, 1]));
        assert_eq!(vue.3.as_array().unwrap().len(), 2, "{}", vue.3);
        // The programs read the variable of the database.
        let sortie = maison.dossier.join(format!("env-{depart}"));
        let commande = format!("echo $KINESIS_ESSAI > {}", sortie.display());
        let commande = ["sh", "-c", &commande].map(str::to_owned).to_vec();
        assert_eq!(maison.ask(&Demande::Lancer(commande)), Reponse::Fait);
        wait_for("le programme lancé écrit", || {
            fs::read_to_string(&sortie).is_ok_and(|lu| lu == "de la base\n")
        });
        assert_eq!(maison.kept(), gardees);
        if depart == 0 {
            maison.stop();
            maison.start();
            wait_for("le programme du départ écrit", || {
                fs::read_to_string(&trace).is_ok_and(|lu| lu == "de la base\n")
            });
        }
    }

    // A reload of the Lua leaves it all in place, and starts nothing again.
    let vue = maison.view();
    assert_eq!(maison.hyprctl("reload"), "ok");
    assert_eq!(maison.view(), vue);
    assert_eq!(fs::read_to_string(&trace).unwrap(), "de la base\n");

    let Reponse::Annule(rendues) = maison.ask(&Demande::Annuler) else {
        panic!("annulation refusée");
    };
    // The absent one changed nothing: there is nothing of it to give back.
    assert_eq!(rendues.len(), 8);
    assert_eq!(maison.kept(), []);
    assert_eq!(maison.view(), avant);
    maison.stop();
    maison.start();
    assert_eq!(maison.view(), avant);
}

const REFAIRE: &str =
    "hl.unbind('SUPER + T'); hl.bind('SUPER + T', hl.dsp.focus({ workspace = 2 }))";

/// The Lua may speak at any time: it speaks under the database, and what it
/// said is there when the database forgets.
#[test]
fn the_lua_speaks_under_the_database() {
    let mut maison = Maison::new();
    let entree = maison.write("a.lua", LUA);
    maison.lua_ok(&["inject", &entree]);
    maison.start();
    let fermer = json!({ "action": "hl.dsp.window.close" });
    maison.configured(vec![declare(Espece::Bind, "SUPER + T", fermer)]);
    let sienne = |maison: &Maison| {
        let mut toutes = maison.shortcuts().into_iter();
        toutes.find(|(touche, ..)| touche == "T").map(|(.., a)| a)
    };
    let close = Some("HL.Dispatcher(close)".to_owned());
    assert_eq!(sienne(&maison), close);
    assert_eq!(maison.hyprctl(&format!("eval {REFAIRE}")), "ok");
    assert_eq!(sienne(&maison), close);
    // An injected Lua is told what it will not change.
    let dit = maison.lua_ok(&["inject", &entree]);
    assert!(
        dit.contains("la base garde le dernier mot : bind « SUPER + T »"),
        "{dit}"
    );
    assert_eq!(maison.hyprctl(&format!("eval {REFAIRE}")), "ok");
    maison.configured(vec![declare(Espece::Bind, "SUPER + T", None)]);
    let focus = Some("HL.Dispatcher(focus)".to_owned());
    assert_eq!(sienne(&maison), focus);
    assert_eq!(maison.shortcuts().len(), 3);
}

/// One fault refuses the whole batch, names each one, and leaves no trace,
/// neither in the session nor in the database.
#[test]
fn a_refusal_says_why_and_writes_nothing() {
    let mut maison = Maison::new();
    maison.start();
    maison.configured(vec![declare(Espece::Reglage, "windows.border", json!(4))]);
    let (avant, gardees) = (maison.view(), maison.kept());
    let bon = declare(Espece::Reglage, "windows.border", json!(9));
    for (fautive, attendu) in [
        (
            declare(Espece::Reglage, "windows.borde", json!(9)),
            "setting « windows.borde » : réglage inconnu : windows.borde",
        ),
        (
            declare(Espece::Reglage, "windows", json!({ "border": 9 })),
            "c'est un groupe",
        ),
        (
            declare(Espece::Reglage, "windows.layout", json!("grille")),
            "il faut `dwindle`",
        ),
        (
            declare(Espece::Bind, "SUPER + TT", json!({ "action": null })),
            "bind « SUPER + TT »",
        ),
        (
            declare(Espece::Bind, "SUPER + T", json!({})),
            "action : elle manque",
        ),
        (
            declare(
                Espece::Bind,
                "SUPER + T",
                json!({ "action": "hl.dsp.voler" }),
            ),
            "action inconnue : hl.dsp.voler",
        ),
        (
            declare(
                Espece::Bind,
                "SUPER + T",
                json!({ "action": { "hl.dsp.focus": { "vers": "la gauche" } } }),
            ),
            "l'un de ces champs est attendu : direction",
        ),
        (
            declare(
                Espece::Bind,
                "SUPER + T",
                json!({ "action": null, "touche": "T" }),
            ),
            "champ inconnu : touche",
        ),
        (
            declare(Espece::Monitor, "DP-1", json!({ "position": "à gauche" })),
            "position : « à gauche » n'est pas compris",
        ),
        (
            declare(Espece::Monitor, "DP-1", json!({ "output": "DP-2" })),
            "output : le nom de la déclaration le dit déjà",
        ),
        (
            declare(Espece::WindowRule, "a", json!({ "flotte": true })),
            "flotte",
        ),
        (
            declare(
                Espece::WindowRule,
                "a",
                json!({ "match": { "class": "(" }, "float": true }),
            ),
            "match.class : expression illisible",
        ),
        (
            declare(Espece::LayerRule, "a", json!({ "match": 3 })),
            "layer_rule « a » : match : une table est attendue",
        ),
        (
            declare(Espece::Device, "souris", json!({ "vitesse": 3 })),
            "vitesse",
        ),
        (
            declare(
                Espece::Gesture,
                "a",
                json!({ "fingers": 3, "direction": "nord", "action": "close" }),
            ),
            "direction",
        ),
        (declare(Espece::Env, "A", json!({})), "un texte est attendu"),
        (
            declare(Espece::Exec, "a", json!("  ")),
            "une commande est attendue",
        ),
        (declare(Espece::Exec, " ", json!("a")), "un nom est attendu"),
        (bon.clone(), "déclaré deux fois"),
    ] {
        let dit = maison.refused(vec![bon.clone(), fautive.clone()]);
        assert!(dit.contains(attendu), "{fautive:?} : {dit}");
        assert_eq!(maison.view(), avant, "{fautive:?}");
        assert_eq!(maison.kept(), gardees, "{fautive:?}");
    }
    // Every fault of a batch is told at once.
    let dit = maison.refused(vec![
        declare(Espece::Env, "A", json!([])),
        declare(Espece::Env, "B", json!([])),
    ]);
    assert_eq!(dit.lines().count(), 2, "{dit}");
    maison.stop();
    maison.start();
    assert_eq!(maison.view(), avant);
}

/// A rule of windows applies to those that open next, until it is forgotten.
#[test]
fn a_window_rule_needs_no_lua() {
    let mut banc = Banc::new();
    let flotte = |banc: &Banc, nom: &str| {
        let _fenetre = banc.tile(nom);
        let etat = banc.state();
        let elle = etat.fenetres.iter().find(|f| f.application == nom).unwrap();
        elle.etat == EtatFenetre::Flottante
    };
    assert!(!flotte(&banc, "calculette"));
    let regle = json!({ "match": { "class": "calculette" }, "float": true });
    let accepte = |reponse| assert!(matches!(reponse, Reponse::Configure { .. }), "{reponse:?}");
    accepte(banc.request(&configure(vec![declare(Espece::WindowRule, "a", regle)])));
    assert!(flotte(&banc, "calculette"));
    assert!(!flotte(&banc, "autre"));
    banc.restart(true);
    assert!(flotte(&banc, "calculette"));
    accepte(banc.request(&configure(vec![declare(Espece::WindowRule, "a", None)])));
    assert!(!flotte(&banc, "calculette"));
}

/// The command says and does the same with a session and without one, and
/// what it lists goes back in as is.
#[test]
fn the_command_does_the_same_without_a_session() {
    let mut maison = Maison::new();
    assert_eq!(maison.config_ok(&["list"]), "[]\n");
    // Listing is no reason to create the database.
    assert!(!maison.dossier.join("config/kinesis").exists());
    maison.config_ok(&["set", "setting", "windows.border", "4"]);
    // The colors of a border are one setting, with their angle.
    let teintes = r##"{"colors":["#ff0000","#0000ff"],"angle":45}"##;
    maison.config_ok(&["set", "setting", "windows.active", teintes]);
    maison.config_ok(&["set", "env", "XCURSOR_THEME", "Adwaita"]);
    maison.config_ok(&[
        "set",
        "bind",
        "SUPER + T",
        r#"{"action":"hl.dsp.window.close"}"#,
    ]);
    let dit = maison.config_refused(&["set", "bind", "SUPER + T", "{}"]);
    assert!(
        dit.starts_with("Error: rien n'est changé :\nbind « SUPER + T »"),
        "{dit}"
    );
    assert!(dit.contains("action : elle manque"), "{dit}");
    let dit = maison.config_refused(&["set", "raccourci", "SUPER + T", "{}"]);
    assert!(dit.contains("sorte inconnue : raccourci"), "{dit}");
    let liste = maison.config_ok(&["list"]);
    assert_eq!(liste.lines().count(), 6, "{liste}");

    maison.start();
    assert_eq!(maison.border(), "int: 4");
    let teinte = maison.hyprctl("getoption general:col.active_border");
    assert!(teinte.contains("45deg"), "{teinte}");
    assert_eq!(maison.config_ok(&["list"]), liste);
    assert_eq!(maison.config_ok(&["list", "env"]).lines().count(), 3);
    maison.config_ok(&["forget", "setting", "windows.border"]);
    assert_ne!(maison.border(), "int: 4");
    maison.config_ok(&["undo"]);
    assert_eq!(maison.border(), "int: 4");
    let sortie = maison.command().arg("check").output().unwrap();
    assert!(!sortie.status.success(), "la base est à la session");
    maison.stop();

    // Somewhere else, in one go.
    let ailleurs = Maison::new();
    let fichier = ailleurs.write("liste.json", &liste);
    ailleurs.config_ok(&["apply", &fichier]);
    assert_eq!(ailleurs.config_ok(&["list"]), liste);
    let sortie = ailleurs.command().arg("check").output().unwrap();
    assert!(sortie.status.success(), "{sortie:?}");
    ailleurs.config_ok(&["undo"]);
    assert_eq!(ailleurs.config_ok(&["list"]), "[]\n");
    let dit = ailleurs.config_refused(&["undo"]);
    assert!(dit.contains("rien à annuler"), "{dit}");
    assert!(Path::new(&fichier).exists());
}
