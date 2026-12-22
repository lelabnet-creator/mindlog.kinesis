//! `kinesis check` gives Hyprland's verdicts, without opening it.
//!
//! Thousands of calls, right or wrong, are played by a real Hyprland and by
//! Kinesis: each one must be refused by both, or by neither.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kinesis_banc::Oracle;
use kinesis_config::{NOMS, settings};

use crate::banc::Banc;

/// What each function receives, good or bad.
const ARGUMENTS: &[&str] = &[
    "",
    "nil",
    "{}",
    "1",
    "\"x\"",
    "true",
    "{zz=1}",
    "function() end",
    "\"x\",\"y\"",
    "\"x\",{}",
    "{},{}",
    "1,2",
];

/// Plays each case apart. The name of an unknown setting tells where we
/// are, and a Lua error becomes one more fault.
const JOUER: &str = r#"
local rang = 0
-- Des doigts et des modificateurs qui n'ont pas encore servi.
local function neufs()
  local mods = {}
  for bit, nom in ipairs({ "SUPER", "ALT", "CTRL", "SHIFT", "MOD5", "MOD3", "MOD2" }) do
    if rang >> (bit - 1) & 1 == 1 then mods[#mods + 1] = nom end
  end
  rang = rang + 1
  return 3 + (rang - 1) // 128, table.concat(mods, " ")
end
function G(geste)
  local doigts, mods = neufs()
  geste.fingers, geste.mods = geste.fingers or doigts, geste.mods or mods
  hl.gesture(geste)
end
function G2(premier, second)
  local doigts, mods = neufs()
  for _, sens in ipairs({ premier, second }) do
    hl.gesture({ fingers = doigts, mods = mods, direction = sens, action = "workspace" })
  end
end
for numero, cas in ipairs(require("cas")) do
  hl.config({ ["CAS" .. numero] = 1 })
  local bien, faute = pcall(assert(load(cas)))
  if not bien then hl.config({ ["ERREUR"] = tostring(faute) }) end
end
hl.config({ FINI = 1 })
"#;

/// `⟨a¦b⟩` gives one case per choice; `⟨NOM⟩` takes those of a line
/// `NOM = …`.
fn unfold(ligne: &str, noms: &HashMap<&str, &str>, cas: &mut Vec<String>) {
    let Some((avant, reste)) = ligne.split_once('⟨') else {
        cas.push(ligne.to_owned());
        return;
    };
    let (choix, apres) = reste.split_once('⟩').unwrap();
    for choix in noms.get(choix).unwrap_or(&choix).split('¦') {
        unfold(&format!("{avant}{choix}{apres}"), noms, cas);
    }
}

fn cases() -> Vec<String> {
    let mut cas = Vec::new();
    for nom in NOMS.lines().filter(|nom| !nom.is_empty()) {
        cas.extend(ARGUMENTS.iter().map(|recus| format!("{nom}({recus})")));
    }
    let ecrits = include_str!("../../../../essais/verdicts.txt");
    let mut noms = HashMap::new();
    for ligne in ecrits.lines() {
        match ligne.split_once(" = ") {
            _ if ligne.is_empty() || ligne.starts_with('#') => {}
            Some((nom, choix)) if nom.chars().all(char::is_uppercase) => {
                noms.insert(nom, choix);
            }
            _ => unfold(ligne, &noms, &mut cas),
        }
    }
    let valeurs = format!(
        "{}¦\"true\"¦\"rgb(ff0000)\"¦\"5 6 7 8\"¦\"1 2\"¦{{top=1}}¦{{colors={{\"rgb(ff0000)\"}}}}",
        noms["V"]
    );
    for (cle, forme) in settings() {
        for valeur in valeurs.split('¦') {
            cas.push(format!("hl.config({{[\"{cle}\"]={valeur}}})"));
        }
        // At the edge of what is allowed, then each name.
        let mut suite = forme.split(' ').skip(1);
        for borne in suite.by_ref().take(2).filter_map(|b| b.parse::<f64>().ok()) {
            let pres = if forme.contains("entier") { 1.0 } else { 0.01 };
            for valeur in [borne - pres, borne, borne + pres] {
                cas.push(format!("hl.config({{[\"{cle}\"]={valeur}}})"));
            }
        }
        for nom in forme.split([' ', ',']) {
            let nom = nom.split('=').next().unwrap_or("");
            if nom.parse::<f64>().is_err() {
                cas.push(format!("hl.config({{[\"{cle}\"]=\"{nom}\"}})"));
            }
        }
    }
    cas
}

fn run_check(fichier: &Path) -> Output {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_kinesis"));
    commande.arg("check").arg(fichier).output().unwrap()
}

/// The refused cases, with the first fault of each.
fn refused<'a>(fautes: impl Iterator<Item = &'a str>) -> BTreeMap<usize, String> {
    let mut refuses = BTreeMap::new();
    let (mut numero, mut fini) = (0, false);
    for faute in fautes {
        // "unknown config key 'CAS12'" ou "réglage inconnu : CAS12".
        let mut mots = faute.split([' ', '\'']).filter(|mot| !mot.is_empty());
        let dernier = mots.next_back().unwrap_or("");
        let rang = dernier.strip_prefix("CAS").and_then(|r| r.parse().ok());
        if let Some(rang) = rang {
            assert_eq!(rang, numero + 1, "un cas n'a pas été joué : {faute}");
            numero = rang;
        } else if dernier == "FINI" {
            fini = true;
        } else {
            refuses.entry(numero).or_insert_with(|| faute.to_owned());
        }
    }
    assert!(fini, "arrêté au cas {numero}");
    refuses
}

/// A Hyprland, and what it takes to have it read a configuration.
struct Juge {
    oracle: Oracle,
    dossier: PathBuf,
    _banc: Banc,
}

impl Juge {
    fn new() -> Option<Self> {
        if !Oracle::available() {
            eprintln!("Hyprland ou bwrap absent : verdicts non comparés");
            return None;
        }
        let banc = Banc::new();
        let dossier = banc.dossier.join("oracle");
        let oracle = Oracle::launch(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
        Some(Self {
            oracle,
            dossier,
            _banc: banc,
        })
    }

    /// Its faults, after having read this `hyprland.lua`.
    fn faults(&self) -> Vec<String> {
        self.oracle.request("reload config-only").unwrap();
        let fautes = self.oracle.request("j/configerrors").unwrap();
        let fautes: Vec<String> = serde_json::from_str(&fautes).unwrap();
        let trace = |faute: &str| {
            faute.is_empty()
                || faute.starts_with("stack traceback")
                || faute.contains(": in ") && !faute.contains("hl.")
        };
        fautes.into_iter().filter(|faute| !trace(faute)).collect()
    }
}

#[test]
fn every_verdict_is_hyprland_s() {
    let Some(juge) = Juge::new() else { return };
    let cas = cases();
    let ecrits: String = cas.iter().map(|c| format!("[==[{c}]==],\n")).collect();
    // Apart: each call costs the length of the file it starts from.
    let fichier = juge.dossier.join("hyprland.lua");
    fs::write(
        juge.dossier.join("cas.lua"),
        format!("return {{\n{ecrits}}}"),
    )
    .unwrap();
    fs::write(&fichier, JOUER).unwrap();
    let siens = juge.faults();
    let siens = refused(siens.iter().map(String::as_str));
    let sortie = run_check(&fichier);
    assert_eq!(sortie.status.code(), Some(1));
    let sortie = String::from_utf8(sortie.stdout).unwrap();
    let notres = refused(sortie.lines().filter_map(|l| l.strip_prefix("faute : ")));
    let mut ecarts = Vec::new();
    for (rang, cas) in (1..).zip(&cas) {
        match (siens.get(&rang), notres.get(&rang)) {
            (Some(faute), None) => ecarts.push(format!("{cas}\n    refusé : {faute}")),
            (None, Some(faute)) => ecarts.push(format!("{cas}\n    accepté, et nous : {faute}")),
            _ => {}
        }
    }
    println!("{} cas, {} refusés", cas.len(), siens.len());
    assert!(siens.len() > 1000 && cas.len() - siens.len() > 1000);
    assert!(
        ecarts.is_empty(),
        "{} écarts :\n{}",
        ecarts.len(),
        ecarts.join("\n")
    );
}

/// Copies the Lua files of a folder, and of its sub-folders.
fn copy_lua(de: &Path, vers: &Path) {
    fs::create_dir_all(vers).unwrap();
    for entree in fs::read_dir(de).unwrap().flatten() {
        let (chemin, vers) = (entree.path(), vers.join(entree.file_name()));
        if chemin.is_dir() {
            copy_lua(&chemin, &vers);
        } else if chemin.extension().is_some_and(|e| e == "lua") {
            fs::copy(&chemin, &vers).unwrap();
        }
    }
}

/// The real configurations of this machine: the distribution's, and the
/// user's, copied. Hyprland and Kinesis see the same faults in them.
#[test]
fn the_real_configurations() {
    let Some(juge) = Juge::new() else { return };
    let mut dossiers = vec![PathBuf::from("/usr/share/hypr")];
    if let Some(maison) = std::env::var_os("HOME") {
        dossiers.push(Path::new(&maison).join(".config/hypr"));
    }
    let fichier = juge.dossier.join("hyprland.lua");
    for dossier in dossiers {
        if !dossier.join("hyprland.lua").exists() {
            continue;
        }
        copy_lua(&dossier, &juge.dossier);
        // A fault added at the end proves we read that far.
        let mut comptes = Vec::new();
        for ajout in ["", "\nhl.config({ general = { bordure = 1 } })\n"] {
            let mut texte = fs::read_to_string(dossier.join("hyprland.lua")).unwrap();
            texte.push_str(ajout);
            fs::write(&fichier, texte).unwrap();
            let siennes = juge.faults();
            let sortie = run_check(&fichier);
            let texte = String::from_utf8(sortie.stdout).unwrap();
            let notres = texte.lines().filter(|l| l.starts_with("faute : "));
            assert_eq!(siennes.len(), notres.count(), "{siennes:?}\n{texte}");
            let code = i32::from(!siennes.is_empty());
            assert_eq!(sortie.status.code(), Some(code));
            comptes.push(siennes.len());
        }
        assert_eq!(comptes[0] + 1, comptes[1], "{}", dossier.display());
    }
}
