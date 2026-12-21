//! La configuration en Lua.
//!
//! [`charger`] exécute une configuration Hyprland et rend la liste de ses
//! appels `hl.*`, sans rien appliquer ni toucher à la machine.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use luna_core::runtime::{Gc, Table, Value};
use luna_core::version::LuaVersion;
use luna_core::vm::{LuaError, Vm};

#[doc(hidden)]
pub const PRELUDE: &str = include_str!("prelude.lua");
/// Les fonctions de l'API `hl.*` d'Hyprland 0.57.2, une par ligne.
pub const NOMS: &str = include_str!("noms.txt");

/// Au-delà, la configuration tourne en rond : une vraie prend quelques
/// millisecondes.
const DUREE: Duration = Duration::from_secs(2);
/// Au-delà, elle remplit la mémoire.
const MEMOIRE: usize = 256 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("{}", .0.display())]
    Fichier(PathBuf, #[source] std::io::Error),
    #[error("configuration interrompue : elle tourne sans fin ou remplit la mémoire")]
    Interrompue,
    /// Le message de Lua, avec le fichier et la ligne.
    #[error("{0}")]
    Lua(String),
}

/// Une valeur donnée par la configuration.
#[derive(Debug, Clone, PartialEq)]
pub enum Valeur {
    Rien,
    Logique(bool),
    Entier(i64),
    Nombre(f64),
    Texte(String),
    Table(Vec<(Valeur, Valeur)>),
    Fonction,
    /// Ce qu'a rendu un autre appel, par son rang dans la liste.
    Appel(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Appel {
    /// `hl.window_rule`, `hl.dsp.focus`…
    pub nom: String,
    pub arguments: Vec<Valeur>,
    pub fichier: PathBuf,
    pub ligne: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Configuration {
    pub appels: Vec<Appel>,
    /// Les rappels qui ont échoué, joués hors de toute session.
    pub erreurs: Vec<String>,
}

/// Un appel que Kinesis n'applique pas encore.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manque {
    pub nom: String,
    /// Les champs utilisés, ou les réglages pour `hl.config`.
    pub champs: BTreeSet<String>,
    pub lieux: Vec<(PathBuf, u32)>,
}

impl Configuration {
    /// Les appels absents de `geres`, regroupés par nom.
    pub fn non_geres(&self, geres: &[&str]) -> Vec<Manque> {
        let mut manques = BTreeMap::<&str, Manque>::new();
        for appel in &self.appels {
            if geres.contains(&appel.nom.as_str()) {
                continue;
            }
            let manque = manques.entry(&appel.nom).or_default();
            manque.nom.clone_from(&appel.nom);
            manque.lieux.push((appel.fichier.clone(), appel.ligne));
            for argument in &appel.arguments {
                champs(argument, "", appel.nom == "hl.config", &mut manque.champs);
            }
        }
        manques.into_values().collect()
    }
}

/// Les champs nommés d'une table ; avec `profond`, le chemin de chaque feuille.
fn champs(valeur: &Valeur, prefixe: &str, profond: bool, trouves: &mut BTreeSet<String>) {
    let Valeur::Table(paires) = valeur else {
        return;
    };
    for (cle, contenu) in paires {
        let Valeur::Texte(cle) = cle else { continue };
        let chemin = format!("{prefixe}{cle}");
        if matches!(contenu, Valeur::Table(paires) if paires.is_empty()) {
            continue;
        }
        let nommee = matches!(contenu, Valeur::Table(paires)
            if paires.iter().any(|(cle, _)| matches!(cle, Valeur::Texte(_))));
        if profond && nommee {
            champs(contenu, &format!("{chemin}."), true, trouves);
        } else {
            trouves.insert(chemin);
        }
    }
}

/// Exécute une configuration Hyprland et rend ses appels.
pub fn charger(fichier: &Path) -> Result<Configuration, Erreur> {
    let fichier = std::path::absolute(fichier)
        .and_then(|fichier| fichier.metadata().map(|_| fichier))
        .map_err(|erreur| Erreur::Fichier(fichier.to_owned(), erreur))?;
    let mut vm = Vm::new(LuaVersion::Lua55);
    vm.set_jit_enabled(false);
    vm.set_bytecode_loading(false);
    vm.open_all_libs();
    executer(&mut vm, &fichier).map_err(|erreur| {
        let message = vm.error_text(&erreur);
        if message.ends_with("configuration trop longue") || message.ends_with("cap exceeded") {
            Erreur::Interrompue
        } else {
            Erreur::Lua(message)
        }
    })
}

fn executer(vm: &mut Vm, fichier: &Path) -> Result<Configuration, LuaError> {
    let dossier = fichier.parent().unwrap_or(Path::new("/"));
    let noms = Value::Str(vm.intern_str(NOMS));
    vm.pin_host(noms);
    let dossier = Value::Str(vm.intern_str(&dossier.to_string_lossy()));
    vm.pin_host(dossier);
    let prelude = vm.load_buffer(PRELUDE.as_bytes(), b"=prelude", None)?;
    let depassee = vm.native_typed(|| Instant::now() >= LIMITE.get());
    LIMITE.set(Instant::now() + DUREE);
    let recolter = premier(&vm.call_value(prelude, &[noms, dossier, depassee])?);
    vm.pin_host(recolter);

    let nom = fichier.to_string_lossy();
    let configuration = vm.load_file(Some(nom.as_bytes()), Some(b"t"))?;
    vm.set_memory_cap(Some(MEMOIRE));
    vm.call_value(configuration, &[])?;
    let recolte = vm.call_value(recolter, &[])?;
    for &valeur in &recolte {
        vm.pin_host(valeur);
    }

    let appels = suite(premier(&recolte));
    let erreurs = suite(recolte.get(1).copied().unwrap_or(Value::Nil));
    Ok(Configuration {
        appels: appels
            .into_iter()
            .map(|appel| {
                let arguments = champ(vm, appel, "arguments");
                let nombre = entier(champ(vm, arguments, "n"));
                Appel {
                    nom: texte(champ(vm, appel, "nom")),
                    arguments: (1..=nombre)
                        .map(|rang| valeur(vm, case(arguments, rang)))
                        .collect(),
                    fichier: texte(champ(vm, appel, "fichier")).into(),
                    ligne: u32::try_from(entier(champ(vm, appel, "ligne"))).unwrap_or(0),
                }
            })
            .collect(),
        erreurs: erreurs.into_iter().map(texte).collect(),
    })
}

thread_local! {
    /// Quand le Lua en cours sur ce fil doit avoir fini.
    static LIMITE: Cell<Instant> = Cell::new(Instant::now());
}

fn premier(valeurs: &[Value]) -> Value {
    valeurs.first().copied().unwrap_or(Value::Nil)
}

fn table(valeur: Value) -> Option<Gc<Table>> {
    match valeur {
        Value::Table(table) => Some(table),
        _ => None,
    }
}

fn champ(vm: &mut Vm, valeur: Value, nom: &str) -> Value {
    let cle = vm.intern_str(nom);
    table(valeur).map_or(Value::Nil, |table| table.get_str(cle))
}

fn case(valeur: Value, rang: i64) -> Value {
    table(valeur).map_or(Value::Nil, |table| table.get_int(rang))
}

fn suite(valeur: Value) -> Vec<Value> {
    let longueur = table(valeur).map_or(0, |table| table.len());
    (1..=longueur).map(|rang| case(valeur, rang)).collect()
}

fn entier(valeur: Value) -> i64 {
    match valeur {
        Value::Int(entier) => entier,
        _ => 0,
    }
}

fn texte(valeur: Value) -> String {
    let octets = valeur.as_bytes().unwrap_or_default();
    String::from_utf8_lossy(octets).into_owned()
}

/// Traduit une valeur figée par le prélude.
fn valeur(vm: &mut Vm, figee: Value) -> Valeur {
    match figee {
        Value::Bool(logique) => Valeur::Logique(logique),
        Value::Int(entier) => Valeur::Entier(entier),
        Value::Float(nombre) => Valeur::Nombre(nombre),
        Value::Str(_) => Valeur::Texte(texte(figee)),
        Value::Table(_) => match texte(champ(vm, figee, "genre")).as_str() {
            "fonction" => Valeur::Fonction,
            "appel" => {
                let numero = entier(champ(vm, figee, "numero"));
                Valeur::Appel(usize::try_from(numero - 1).unwrap_or(0))
            }
            _ => Valeur::Table(
                suite(figee)
                    .into_iter()
                    .map(|paire| (valeur(vm, case(paire, 1)), valeur(vm, case(paire, 2))))
                    .collect(),
            ),
        },
        _ => Valeur::Rien,
    }
}
