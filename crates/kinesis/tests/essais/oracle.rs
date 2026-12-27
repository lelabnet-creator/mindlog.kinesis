//! Hyprland, inside Kinesis, plays the scenarios of `essais/scenarios`.
//!
//! Its trace is kept in `essais/traces`: that is what Kinesis will have to
//! render. To accept a new trace: `KINESIS_ACCEPTER=1 cargo test`.

use std::fs;
use std::path::{Path, PathBuf};

use kinesis_banc::{Oracle, Scenario, Trace};

use crate::banc::Banc;

fn essays_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../essais")
}

fn play(scenario: &Scenario) -> Trace {
    let banc = Banc::new();
    let dossier = banc.dossier.join("oracle");
    let mut oracle = Oracle::launch(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
    let trace = oracle.run(scenario).unwrap();
    drop(oracle);
    assert!(!dossier.exists());
    trace
}

fn verify(nom: &str) {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : scénario « {nom} » non joué");
        return;
    }
    let texte = fs::read_to_string(essays_dir().join(format!("scenarios/{nom}.txt"))).unwrap();
    let scenario = Scenario::parse(&texte).unwrap();
    let (trace, seconde) = std::thread::scope(|fils| {
        let autre = fils.spawn(|| play(&scenario));
        (play(&scenario), autre.join().unwrap())
    });
    compare(&trace, &seconde, "les deux passages");
    let garde = essays_dir().join(format!("traces/{nom}.json"));
    if std::env::var_os("KINESIS_ACCEPTER").is_some() {
        fs::write(&garde, serde_json::to_string_pretty(&trace).unwrap() + "\n").unwrap();
        return;
    }
    let attendue: Trace = serde_json::from_str(&fs::read_to_string(&garde).unwrap()).unwrap();
    compare(&trace, &attendue, "ce passage et la trace gardée");
}

fn compare(a: &Trace, b: &Trace, quoi: &str) {
    assert_eq!(a.version, b.version, "version d'Hyprland");
    assert_eq!(a.etapes.len(), b.etapes.len());
    for (a, b) in a.etapes.iter().zip(&b.etapes) {
        assert_eq!(a, b, "{quoi} diffèrent à « {} »", a.action);
    }
}

#[test]
fn tiles() {
    verify("tuiles");
}

#[test]
fn screens() {
    verify("espaces");
}

/// The tabbed groups, told the way Hyprland plays them.
#[test]
fn groups() {
    verify("groupes");
    verify("groupes_flottants");
}

/// The names that `kinesis-config` accepts are those of Hyprland's `hl`.
#[test]
fn the_names_of_the_api() {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : noms de l'API non comparés");
        return;
    }
    let banc = Banc::new();
    let dossier = banc.dossier.join("oracle");
    let oracle = Oracle::launch(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
    // The error is the only text that `eval` returns.
    let reponse = oracle
        .request(
            r#"eval local noms = {}
            local function voir(espace, chemin)
                for nom, valeur in pairs(espace) do
                    if type(valeur) == "function" then noms[#noms + 1] = chemin .. nom
                    elseif type(valeur) == "table" then voir(valeur, chemin .. nom .. ".") end
                end
            end
            voir(hl, "hl.")
            table.sort(noms)
            error("<" .. table.concat(noms, "\n") .. ">", 0)"#,
        )
        .unwrap();
    let noms = reponse
        .split_once('<')
        .and_then(|(_, reste)| reste.split_once('>'))
        .unwrap_or_else(|| panic!("réponse inattendue : {reponse}"))
        .0;
    assert_eq!(noms, kinesis_config::NOMS.trim_end());
}
