//! Hyprland, dans Kinesis, joue les scénarios de `essais/scenarios`.
//!
//! Sa trace est gardée dans `essais/traces` : c'est elle que Kinesis devra
//! rendre. Pour accepter une nouvelle trace : `KINESIS_ACCEPTER=1 cargo test`.

use std::fs;
use std::path::{Path, PathBuf};

use kinesis_banc::{Oracle, Scenario, Trace};

use crate::banc::Banc;

fn essais() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../essais")
}

fn jouer(scenario: &Scenario) -> Trace {
    let banc = Banc::new();
    let dossier = banc.dossier.join("oracle");
    let mut oracle = Oracle::lancer(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
    let trace = oracle.derouler(scenario).unwrap();
    drop(oracle);
    assert!(!dossier.exists());
    trace
}

fn verifier(nom: &str) {
    if !Oracle::disponible() {
        eprintln!("Hyprland ou bwrap absent : scénario « {nom} » non joué");
        return;
    }
    let texte = fs::read_to_string(essais().join(format!("scenarios/{nom}.txt"))).unwrap();
    let scenario = Scenario::lire(&texte).unwrap();
    let (trace, seconde) = std::thread::scope(|fils| {
        let autre = fils.spawn(|| jouer(&scenario));
        (jouer(&scenario), autre.join().unwrap())
    });
    comparer(&trace, &seconde, "les deux passages");
    let garde = essais().join(format!("traces/{nom}.json"));
    if std::env::var_os("KINESIS_ACCEPTER").is_some() {
        fs::write(&garde, serde_json::to_string_pretty(&trace).unwrap() + "\n").unwrap();
        return;
    }
    let attendue: Trace = serde_json::from_str(&fs::read_to_string(&garde).unwrap()).unwrap();
    comparer(&trace, &attendue, "ce passage et la trace gardée");
}

fn comparer(a: &Trace, b: &Trace, quoi: &str) {
    assert_eq!(a.version, b.version, "version d'Hyprland");
    assert_eq!(a.etapes.len(), b.etapes.len());
    for (a, b) in a.etapes.iter().zip(&b.etapes) {
        assert_eq!(a, b, "{quoi} diffèrent à « {} »", a.action);
    }
}

#[test]
fn tuiles() {
    verifier("tuiles");
}

#[test]
fn espaces() {
    verifier("espaces");
}

/// Les noms que `kinesis-config` accepte sont ceux du `hl` d'Hyprland.
#[test]
fn les_noms_de_l_api() {
    if !Oracle::disponible() {
        eprintln!("Hyprland ou bwrap absent : noms de l'API non comparés");
        return;
    }
    let banc = Banc::new();
    let dossier = banc.dossier.join("oracle");
    let oracle = Oracle::lancer(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
    // L'erreur est le seul texte qu'`eval` rende.
    let reponse = oracle
        .demander(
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
