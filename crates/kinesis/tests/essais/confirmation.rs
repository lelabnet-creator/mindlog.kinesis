//! A change that waits to be confirmed (QUO-30): a setting that leaves a
//! screen black comes back without anyone having to ask, Kinesis fallen in
//! the meantime or not.

use std::fs;
use std::time::{Duration, Instant};

use kinesis_ipc::{Configurer, Declaration, Demande, Espece, Reponse};
use serde_json::json;

use crate::banc::wait_for;
use crate::declarations::declare;
use crate::domaines::changed;
use crate::lua::Maison;

/// What no one could see anything on, and a border along with it.
fn dark() -> Vec<Declaration> {
    vec![
        declare(
            Espece::Monitor,
            "KINESIS-1",
            json!({ "scale": 2, "transform": 1 }),
        ),
        declare(Espece::Reglage, "windows.border", json!(9)),
    ]
}

fn within(delai: u32, changements: Vec<Declaration>) -> Demande {
    Demande::Configurer(Configurer {
        motif: "essai".into(),
        changements,
        delai: Some(delai),
        ..Configurer::default()
    })
}

impl Maison {
    /// Changes this for that time, and gives the number of the batch.
    fn lends(&self, delai: u32, changements: Vec<Declaration>) -> i64 {
        match self.ask(&within(delai, changements)) {
            Reponse::Configure {
                lot, delai: dit, ..
            } => {
                assert_eq!(dit, Some(delai));
                lot
            }
            autre => panic!("{autre:?}"),
        }
    }
}

fn error(reponse: Reponse) -> String {
    match reponse {
        Reponse::Erreur(erreur) => erreur,
        autre => panic!("erreur attendue, reçu {autre:?}"),
    }
}

/// No one answers: everything returns, on time, and who watches is told.
/// Confirmed, it stays, after a restart too.
#[test]
fn without_a_word_everything_comes_back() {
    let mut maison = Maison::new();
    maison.start();
    let avant = maison.view();
    let nouvelles = maison.follow(&["kinesis"]);
    let debut = Instant::now();
    let lot = maison.lends(1, dark());
    let change = changed(&nouvelles);
    assert_eq!((change.numero, change.delai), (lot, Some(1)));
    let noir = maison.view();
    assert_ne!(noir, avant);

    let repris = changed(&nouvelles);
    let attente = debut.elapsed();
    assert!(attente >= Duration::from_secs(1), "{attente:?}");
    assert!(attente < Duration::from_secs(3), "{attente:?}");
    assert_eq!((repris.defait, repris.delai), (Some(lot), None));
    assert_eq!(repris.programme, "kinesis");
    assert_eq!(maison.view(), avant);
    assert_eq!(maison.kept(), []);
    assert_eq!(maison.past("kinesis", None), []);
    assert_eq!(
        error(maison.ask(&Demande::Confirmer { lot: Some(lot) })),
        format!("le lot {lot} n'attend pas d'être confirmé")
    );

    let lot = maison.lends(1, dark());
    let autre = Demande::Confirmer { lot: Some(lot + 1) };
    error(maison.ask(&autre));
    let confirmer = Demande::Confirmer { lot: Some(lot) };
    assert_eq!(maison.ask(&confirmer), Reponse::Fait);
    error(maison.ask(&confirmer));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(maison.view(), noir);
    // What is already so has nothing to come back from.
    let Reponse::Configure { delai, .. } = maison.ask(&within(1, dark())) else {
        panic!();
    };
    assert_eq!(delai, None);
    maison.stop();
    maison.start();
    assert_eq!(maison.view(), noir);
}

/// The setting makes Kinesis fall, or the user pulls the plug: on its return,
/// it does not wait for the end of the delay.
#[test]
fn a_fall_before_the_answer_brings_it_back() {
    let mut maison = Maison::new();
    maison.start();
    let avant = maison.view();
    maison.lends(300, dark());
    assert_ne!(maison.view(), avant);
    maison.stop();
    maison.start();
    assert_eq!(maison.view(), avant);
    assert_eq!(maison.kept(), []);
    let journal = fs::read_to_string(maison.dossier.join("journal")).unwrap();
    assert!(journal.contains("jamais confirmé, repris"), "{journal}");
}

/// What waits is not crossed by another batch; what a tool changes on the
/// spot stays, and the rest comes back all the same.
#[test]
fn what_waits_is_not_crossed() {
    let mut maison = Maison::new();
    maison.start();
    let avant = maison.view();
    let lot = maison.lends(300, dark());
    let refus = maison.refused(vec![
        declare(Espece::Monitor, "KINESIS-1", json!({ "scale": 1 })),
        declare(Espece::Env, "A", json!("1")),
    ]);
    assert!(
        refus.starts_with(&format!("monitor « KINESIS-1 » : le lot {lot}")),
        "{refus}"
    );
    assert_eq!(refus.lines().count(), 1);
    maison.configured(vec![declare(Espece::Env, "A", json!("1"))]);
    for delai in [0, 301] {
        let ailleurs = vec![declare(Espece::Env, "B", json!("1"))];
        let Reponse::Refuse(fautes) = maison.ask(&within(delai, ailleurs)) else {
            panic!("refus attendu");
        };
        assert!(fautes[0].message.contains("de 1 à 300"), "{fautes:?}");
    }

    let regle = "eval hl.config({ general = { border_size = 5 } })";
    assert_eq!(maison.hyprctl(regle), "ok");
    let Reponse::Change(repris) = maison.ask(&Demande::Reprendre { lot }) else {
        panic!("reprise refusée");
    };
    assert_eq!(repris.defait, Some(lot));
    assert_eq!(repris.changements.len(), 1);
    let apres = maison.view();
    assert_eq!((apres.0.as_str(), &apres.2), ("int: 5", &avant.2));
    error(maison.ask(&Demande::Reprendre { lot }));
    // Undone in turn, that border gives back the one of before.
    maison.ask(&Demande::Annuler);
    assert_eq!(maison.view().0, avant.0);
}

/// From a terminal: what is typed blind on a black screen is short, and
/// typing nothing is enough.
#[test]
fn the_command_waits_for_a_word() {
    let mut maison = Maison::new();
    let ecran = ["set", "monitor", "KINESIS-1", r#"{"scale": 2}"#];
    let regler = |delai: &'static str| [&ecran[..], &["--confirm-within", delai]].concat();
    // Without a session, there is nothing to see, hence to confirm.
    let refus = maison.config_refused(&regler("60"));
    assert!(refus.contains("rien à confirmer"), "{refus}");
    maison.config_refused(&["confirm"]);
    assert_eq!(maison.config_ok(&["list"]), "[]\n");

    maison.start();
    let avant = maison.view();
    let dit = maison.config_ok(&regler("60"));
    assert!(dit.contains("kinesis config confirm"), "{dit}");
    let noir = maison.view();
    assert_ne!(noir, avant);
    maison.config_ok(&["confirm"]);
    assert!(
        maison
            .config_refused(&["confirm"])
            .contains("rien n'attend")
    );
    maison.config_ok(&["undo"]);
    assert_eq!(maison.view(), avant);
    maison.config_ok(&regler("1"));
    wait_for("l'écran revient", || maison.view() == avant);
    for faux in ["", "deux", "-1"] {
        assert!(maison.config_refused(&regler(faux)).contains("usage"));
    }
    maison.config_refused(&["list", "--confirm-within", "3"]);
}
