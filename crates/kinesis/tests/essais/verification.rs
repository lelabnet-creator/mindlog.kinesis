//! `kinesis check` donne les verdicts d'Hyprland, sans l'ouvrir.
//!
//! Des milliers d'appels, justes ou non, sont joués par un vrai Hyprland et par
//! Kinesis : chacun doit être refusé par les deux, ou par aucun.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kinesis_banc::Oracle;
use kinesis_config::{NOMS, reglages};

use crate::banc::Banc;

/// Ce que chaque fonction reçoit, bon ou mauvais.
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

/// Joue chaque cas à part. Le nom d'un réglage inconnu dit où l'on en est, et
/// une erreur de Lua devient une faute de plus.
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

/// `⟨a¦b⟩` donne un cas par choix ; `⟨NOM⟩` prend ceux d'une ligne `NOM = …`.
fn deplier(ligne: &str, noms: &HashMap<&str, &str>, cas: &mut Vec<String>) {
    let Some((avant, reste)) = ligne.split_once('⟨') else {
        cas.push(ligne.to_owned());
        return;
    };
    let (choix, apres) = reste.split_once('⟩').unwrap();
    for choix in noms.get(choix).unwrap_or(&choix).split('¦') {
        deplier(&format!("{avant}{choix}{apres}"), noms, cas);
    }
}

fn cas() -> Vec<String> {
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
            _ => deplier(ligne, &noms, &mut cas),
        }
    }
    let valeurs = format!(
        "{}¦\"true\"¦\"rgb(ff0000)\"¦\"5 6 7 8\"¦\"1 2\"¦{{top=1}}¦{{colors={{\"rgb(ff0000)\"}}}}",
        noms["V"]
    );
    for (cle, forme) in reglages() {
        for valeur in valeurs.split('¦') {
            cas.push(format!("hl.config({{[\"{cle}\"]={valeur}}})"));
        }
        // Au bord de ce qui est permis, puis chaque nom.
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

fn controler(fichier: &Path) -> Output {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_kinesis"));
    commande.arg("check").arg(fichier).output().unwrap()
}

/// Les cas refusés, avec la première faute de chacun.
fn refuses<'a>(fautes: impl Iterator<Item = &'a str>) -> BTreeMap<usize, String> {
    let mut refuses = BTreeMap::new();
    let (mut numero, mut fini) = (0, false);
    for faute in fautes {
        // « unknown config key 'CAS12' » ou « réglage inconnu : CAS12 ».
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

/// Un Hyprland, et de quoi lui faire lire une configuration.
struct Juge {
    oracle: Oracle,
    dossier: PathBuf,
    _banc: Banc,
}

impl Juge {
    fn new() -> Option<Self> {
        if !Oracle::disponible() {
            eprintln!("Hyprland ou bwrap absent : verdicts non comparés");
            return None;
        }
        let banc = Banc::new();
        let dossier = banc.dossier.join("oracle");
        let oracle = Oracle::lancer(&banc.dossier.join("wayland-1"), &dossier, "").unwrap();
        Some(Self {
            oracle,
            dossier,
            _banc: banc,
        })
    }

    /// Ses fautes, après avoir lu ce `hyprland.lua`.
    fn fautes(&self) -> Vec<String> {
        self.oracle.demander("reload config-only").unwrap();
        let fautes = self.oracle.demander("j/configerrors").unwrap();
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
fn chaque_verdict_est_celui_d_hyprland() {
    let Some(juge) = Juge::new() else { return };
    let cas = cas();
    let ecrits: String = cas.iter().map(|c| format!("[==[{c}]==],\n")).collect();
    // À part : chaque appel coûte la longueur du fichier d'où il part.
    let fichier = juge.dossier.join("hyprland.lua");
    fs::write(
        juge.dossier.join("cas.lua"),
        format!("return {{\n{ecrits}}}"),
    )
    .unwrap();
    fs::write(&fichier, JOUER).unwrap();
    let siens = juge.fautes();
    let siens = refuses(siens.iter().map(String::as_str));
    let sortie = controler(&fichier);
    assert_eq!(sortie.status.code(), Some(1));
    let sortie = String::from_utf8(sortie.stdout).unwrap();
    let notres = refuses(sortie.lines().filter_map(|l| l.strip_prefix("faute : ")));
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

/// Copie les fichiers Lua d'un dossier, et de ses sous-dossiers.
fn copier(de: &Path, vers: &Path) {
    fs::create_dir_all(vers).unwrap();
    for entree in fs::read_dir(de).unwrap().flatten() {
        let (chemin, vers) = (entree.path(), vers.join(entree.file_name()));
        if chemin.is_dir() {
            copier(&chemin, &vers);
        } else if chemin.extension().is_some_and(|e| e == "lua") {
            fs::copy(&chemin, &vers).unwrap();
        }
    }
}

/// Les vraies configurations de cette machine : la livrée, et celle de
/// l'utilisateur, recopiée. Hyprland et Kinesis y voient les mêmes fautes.
#[test]
fn les_vraies_configurations() {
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
        copier(&dossier, &juge.dossier);
        // Une faute ajoutée à la fin prouve qu'on lit jusque-là.
        let mut comptes = Vec::new();
        for ajout in ["", "\nhl.config({ general = { bordure = 1 } })\n"] {
            let mut texte = fs::read_to_string(dossier.join("hyprland.lua")).unwrap();
            texte.push_str(ajout);
            fs::write(&fichier, texte).unwrap();
            let siennes = juge.fautes();
            let sortie = controler(&fichier);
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
