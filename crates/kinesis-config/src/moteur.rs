//! The Lua engine: it runs a configuration, keeps its functions, and hands
//! each call back to its host at the moment it happens.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::Duration;

use luna_core::runtime::{Gc, Table, Value};
use luna_core::version::LuaVersion;
use luna_core::vm::{LuaError, Vm};
use rustix::time::{ClockId, clock_gettime};

use crate::procedures::{self, Procedure};
use crate::valeur::{Appel, Valeur};
use crate::{Erreur, NOMS, PRELUDE, PROPRES};

/// Beyond it, the configuration spins in circles: a real one takes a few
/// milliseconds. These durations are processor time: a loaded machine does not
/// make a sound configuration fail.
const LECTURE: Duration = Duration::from_secs(2);
/// For a replayed function: the display is waiting. As much as Hyprland: at
/// 5 ms, sound functions of the desktop were cut.
pub const RAPPEL: Duration = Duration::from_millis(50);
/// For what `hyprctl eval` asks. A desktop lays all its shortcuts in one go,
/// while the session starts: 50 ms cut it halfway, without a word on screen.
/// Only what spins without end holds the display this long.
const EVALUATION: Duration = Duration::from_millis(500);
/// Beyond it, it fills the memory.
const MEMOIRE: usize = 256 << 20;
/// What a replayed function may add to what is already taken.
const MEMOIRE_RAPPEL: usize = 8 << 20;

/// The one the configuration talks to.
pub trait Hote {
    /// Answers a call. An error stops the configuration right where it calls,
    /// like a Lua error.
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String>;
}

/// What a configuration is allowed to do to the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pouvoir {
    /// Everything Lua allows, except stopping the compositor.
    Entier,
    /// Nothing: its acts are handed to the host and fail.
    Aucun,
}

pub struct Moteur {
    vm: Vm,
    /// What the prelude returns to replay a kept function.
    rejouer: Value,
    /// And to forget it.
    oublier: Value,
    /// And to list the files read.
    lus: Value,
    /// And to evaluate a text.
    evaluer: Value,
    /// And to put away a text of the database.
    ranger: Value,
    /// And to name the procedures, to lay one, and to call one.
    nommer: Value,
    poser: Value,
    appeler: Value,
    /// And to say where a kept function is written.
    situer: Value,
}

/// Laying a procedure does nothing but give its function.
struct Muet;

impl Hote for Muet {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        Err(format!(
            "{} : une procédure n'agit qu'une fois appelée, dans sa fonction",
            appel.nom
        ))
    }
}

// SAFETY: `Vm` is not `Send` because of its pointers, all of which lead into
// its own heap; nothing comes out of it, since every value is translated into
// a `Valeur`. The engine therefore changes threads with everything it
// designates. Without a JIT, `luna` keeps nothing per thread: it is the
// argument of its own `SendVm`.
#[allow(unsafe_code)]
unsafe impl Send for Moteur {}

impl Moteur {
    pub fn new(pouvoir: Pouvoir) -> Result<Self, Erreur> {
        let mut vm = Vm::new(LuaVersion::Lua55);
        vm.set_jit_enabled(false);
        vm.set_bytecode_loading(false);
        vm.open_all_libs();
        let rendu = run_prelude(&mut vm, pouvoir).map_err(|erreur| to_error(&vm, &erreur))?;
        let piece = |rang: usize| rendu.get(rang).copied().unwrap_or(Value::Nil);
        let moteur = Self {
            rejouer: piece(0),
            oublier: piece(1),
            lus: piece(2),
            evaluer: piece(3),
            ranger: piece(4),
            nommer: piece(5),
            poser: piece(6),
            appeler: piece(7),
            situer: piece(8),
            vm,
        };
        Ok(moteur)
    }

    /// Runs a configuration. Each call goes to `hote`, in order.
    pub fn run_file(&mut self, fichier: &Path, hote: &mut dyn Hote) -> Result<(), Erreur> {
        let fichier = std::path::absolute(fichier)
            .and_then(|fichier| fichier.metadata().map(|_| fichier))
            .map_err(|erreur| Erreur::Fichier(fichier.to_owned(), erreur))?;
        let dossier = fichier.parent().unwrap_or(Path::new("/")).to_string_lossy();
        self.with_limits(LECTURE, hote, |vm| {
            search_in(vm, &dossier)?;
            let nom = fichier.to_string_lossy();
            let configuration = vm.load_file(Some(nom.as_bytes()), Some(b"t"))?;
            vm.call_value(configuration, &[])
        })?;
        Ok(())
    }

    /// Runs a configuration kept in the database: its sources, by the path
    /// they had in `dossier`. It finds its modules among them, as it did in
    /// the files, and reads no file in their place.
    pub fn run_sources(
        &mut self,
        dossier: &str,
        entree: &str,
        sources: &BTreeMap<String, String>,
        hote: &mut dyn Hote,
    ) -> Result<(), Erreur> {
        let ranger = self.ranger;
        self.with_limits(LECTURE, hote, |vm| {
            for (nom, texte) in sources {
                let chemin = Path::new(dossier).join(nom);
                let mots = [dossier, &chemin.to_string_lossy(), nom, texte];
                let mots = mots.map(|mot| Value::Str(vm.intern_str(mot)));
                vm.call_value(ranger, &mots)?;
            }
            search_in(vm, dossier)?;
            let texte = sources.get(entree).map_or("", String::as_str);
            let nom = format!("@{entree}");
            let configuration = vm.load_buffer(texte.as_bytes(), nom.as_bytes(), None)?;
            vm.call_value(configuration, &[])
        })?;
        Ok(())
    }

    /// Runs a configuration that is not in a file.
    pub fn run_text(&mut self, nom: &str, texte: &str, hote: &mut dyn Hote) -> Result<(), Erreur> {
        self.with_limits(LECTURE, hote, |vm| {
            let nom = format!("@{nom}");
            let configuration = vm.load_buffer(texte.as_bytes(), nom.as_bytes(), None)?;
            vm.call_value(configuration, &[])
        })?;
        Ok(())
    }

    /// Replays a function the configuration gave.
    pub fn replay(
        &mut self,
        fonction: u64,
        arguments: &[Valeur],
        hote: &mut dyn Hote,
    ) -> Result<Valeur, Erreur> {
        let rejouer = self.rejouer;
        let rendu = self.with_limits(RAPPEL, hote, |vm| {
            // Nothing is collected outside a run: these values hold until the
            // call, which takes them onto its stack.
            let mut recus = vec![as_int(fonction)];
            recus.extend(arguments.iter().map(|argument| to_lua(vm, argument)));
            vm.call_value(rejouer, &recus)
        })?;
        Ok(from_lua(&mut self.vm, first(&rendu)))
    }

    /// Runs this text, and returns what it is worth, written by `tostring`.
    /// None: it is worth nothing.
    pub fn eval(&mut self, texte: &str, hote: &mut dyn Hote) -> Result<Option<String>, Erreur> {
        let evaluer = self.evaluer;
        let rendu = self.with_limits(EVALUATION, hote, |vm| {
            let texte = Value::Str(vm.intern_str(texte));
            vm.call_value(evaluer, &[texte])
        })?;
        Ok(from_lua(&mut self.vm, first(&rendu))
            .as_text()
            .map(str::to_owned))
    }

    /// Lays these procedures in the place of those of before; the ones that
    /// say the same thing stay as they are, with what they remember. Returns
    /// the faulty ones, by their rank: calling them will say it too.
    pub fn lay_procedures(&mut self, toutes: &[Procedure]) -> Vec<(usize, Erreur)> {
        // All the names first: they call each other in any order.
        let nommer = self.nommer;
        let nommees = self.with_limits(EVALUATION, &mut Muet, |vm| {
            let debut = Value::Bool(true);
            vm.call_value(nommer, &[debut])?;
            for une in toutes {
                let (domaine, court) = procedures::split_name(&une.nom);
                let mots = [
                    Some(&*une.nom),
                    domaine,
                    Some(court),
                    une.remplace.as_deref(),
                ];
                let mots = mots.map(|mot| text_or_nil(vm, mot));
                let mut recus = vec![Value::Bool(false)];
                recus.extend(mots);
                vm.call_value(nommer, &recus)?;
            }
            Ok(Vec::new())
        });
        if let Err(erreur) = nommees {
            return vec![(0, erreur)];
        }
        let poser = self.poser;
        let mut fautes = Vec::new();
        for (rang, une) in toutes.iter().enumerate() {
            let posee = self.with_limits(EVALUATION, &mut Muet, |vm| {
                let mots = [&une.nom, &une.texte].map(|mot| Value::Str(vm.intern_str(mot)));
                vm.call_value(poser, &mots)
            });
            if let Err(erreur) = posee {
                fautes.push((rang, erreur));
            }
        }
        fautes
    }

    /// Calls a procedure by its whole name.
    pub fn call_procedure(
        &mut self,
        nom: &str,
        arguments: &[Valeur],
        hote: &mut dyn Hote,
    ) -> Result<Valeur, Erreur> {
        let appeler = self.appeler;
        let rendu = self.with_limits(RAPPEL, hote, |vm| {
            let mut recus = vec![Value::Str(vm.intern_str(nom))];
            recus.extend(arguments.iter().map(|argument| to_lua(vm, argument)));
            vm.call_value(appeler, &recus)
        })?;
        Ok(from_lua(&mut self.vm, first(&rendu)))
    }

    /// Where this kept function is written: its file and its line.
    pub fn place_of(&mut self, fonction: u64) -> Option<String> {
        self.set_limits(RAPPEL);
        let rendu = self.vm.call_value(self.situer, &[as_int(fonction)]).ok()?;
        from_lua(&mut self.vm, first(&rendu))
            .as_text()
            .map(str::to_owned)
    }

    /// Releases a function that nothing will call again.
    pub fn forget(&mut self, fonction: u64) {
        self.set_limits(RAPPEL);
        let _ = self.vm.call_value(self.oublier, &[as_int(fonction)]);
    }

    /// The files the configuration read itself, including the one where a
    /// fault stopped it.
    pub fn loaded_files(&mut self) -> Vec<PathBuf> {
        self.set_limits(LECTURE);
        let lus = self.vm.call_value(self.lus, &[]).unwrap_or_default();
        let lus = items(first(&lus));
        lus.into_iter().map(|lu| as_string(lu).into()).collect()
    }

    /// Runs Lua, bounded in time and memory, with this host.
    fn with_limits(
        &mut self,
        duree: Duration,
        hote: &mut dyn Hote,
        jouer: impl FnOnce(&mut Vm) -> Result<Vec<Value>, LuaError>,
    ) -> Result<Vec<Value>, Erreur> {
        let _present = Present::new(hote);
        self.set_limits(duree);
        let rendu = jouer(&mut self.vm).map_err(|erreur| to_error(&self.vm, &erreur));
        if let Err(Erreur::Interrompue(_)) = rendu {
            // What it leaves behind must not widen the next run's bound.
            self.vm.collect_garbage();
        }
        rendu
    }

    /// What the coming run is allowed to take.
    fn set_limits(&mut self, duree: Duration) {
        LIMITE.set(cpu_time() + duree);
        let memoire = if duree != LECTURE {
            MEMOIRE.min(self.vm.memory_used() + MEMOIRE_RAPPEL)
        } else {
            MEMOIRE
        };
        self.vm.set_memory_cap(Some(memoire));
    }
}

/// The processor time already taken by this thread.
/// `require` searches in this folder.
fn search_in(vm: &mut Vm, dossier: &str) -> Result<(), LuaError> {
    let chemin = format!("{dossier}/?.lua;{dossier}/?/init.lua");
    let chemin = Value::Str(vm.intern_str(&chemin));
    let cle = vm.intern_str("package");
    let mut package = Value::Table(vm.globals());
    package = as_table(package).map_or(Value::Nil, |g| g.get_str(cle));
    set_field(vm, package, "path", chemin)
}

fn cpu_time() -> Duration {
    let temps = clock_gettime(ClockId::ThreadCPUTime);
    Duration::try_from(temps).unwrap_or_default()
}

/// Runs the prelude: it sets up `hl` and `kinesis`.
fn run_prelude(vm: &mut Vm, pouvoir: Pouvoir) -> Result<Vec<Value>, LuaError> {
    let prelude = vm.load_buffer(PRELUDE.as_bytes(), b"=prelude", None)?;
    vm.pin_host(prelude);
    let noms = Value::Str(vm.intern_str(&format!("{NOMS}\n{PROPRES}")));
    let agir = vm.native(call_host);
    let depassee = vm.native_typed(|| cpu_time() >= LIMITE.get());
    LIMITE.set(cpu_time() + LECTURE);
    let vivant = Value::Bool(pouvoir == Pouvoir::Entier);
    let rendu = vm.call_value(prelude, &[noms, agir, depassee, vivant])?;
    for &piece in &rendu {
        vm.pin_host(piece);
    }
    Ok(rendu)
}

fn to_error(vm: &Vm, erreur: &LuaError) -> Erreur {
    let message = vm.error_text(erreur);
    let borne = ["configuration trop longue", "memory cap exceeded"];
    match borne.iter().find_map(|fin| message.strip_suffix(fin)) {
        Some(lieu) => Erreur::Interrompue(lieu.to_owned()),
        None => Erreur::Lua(message),
    }
}

thread_local! {
    /// The processor time by which the Lua currently running on this thread
    /// must be done.
    static LIMITE: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// The host of the Lua currently running on this thread. A native function
    /// only receives the virtual machine: this is where it finds the host.
    static HOTE: Cell<Option<NonNull<dyn Hote>>> = const { Cell::new(None) };
}

/// Keeps the host reachable as long as this exists.
struct Present<'a> {
    avant: Option<NonNull<dyn Hote>>,
    _emprunt: std::marker::PhantomData<&'a mut dyn Hote>,
}

impl<'a> Present<'a> {
    fn new(hote: &'a mut dyn Hote) -> Self {
        let hote: NonNull<dyn Hote + 'a> = NonNull::from(hote);
        // SAFETY: only the lifetime changes. `Present` keeps the borrow and
        // removes the pointer before it ends.
        #[allow(unsafe_code)]
        let hote = unsafe {
            std::mem::transmute::<NonNull<dyn Hote + 'a>, NonNull<dyn Hote + 'static>>(hote)
        };
        Self {
            avant: HOTE.replace(Some(hote)),
            _emprunt: std::marker::PhantomData,
        }
    }
}

impl Drop for Present<'_> {
    fn drop(&mut self) {
        HOTE.set(self.avant);
    }
}

/// `agir(appel)`, on Lua's side: hands the call to the host and returns its
/// answer.
fn call_host(vm: &mut Vm, place: u32, nombre: u32) -> Result<u32, LuaError> {
    let fige = vm.nat_arg(place, nombre, 0);
    let appel = read_call(vm, fige);
    // Taken at the moment of the call: a second access to the same host is
    // impossible.
    let reponse = match HOTE.take() {
        Some(mut hote) => {
            // SAFETY: `Present` guarantees the host exists and is borrowed only
            // by itself; it was just removed, so this is the only access.
            #[allow(unsafe_code)]
            let reponse = unsafe { hote.as_mut() }.on_call(&appel);
            HOTE.set(Some(hote));
            reponse
        }
        None => Err("appel hors de toute exécution".to_owned()),
    };
    match reponse {
        Ok(valeur) => {
            let valeur = to_lua(vm, &valeur);
            Ok(vm.nat_return(place, &[valeur]))
        }
        Err(message) => {
            let message = format!("{}:{}: {message}", appel.fichier.display(), appel.ligne);
            Err(LuaError::new(Value::Str(vm.intern_str(&message))))
        }
    }
}

fn as_int(valeur: u64) -> Value {
    Value::Int(i64::try_from(valeur).unwrap_or(i64::MAX))
}

fn text_or_nil(vm: &mut Vm, texte: Option<&str>) -> Value {
    texte.map_or(Value::Nil, |texte| Value::Str(vm.intern_str(texte)))
}

fn first(valeurs: &[Value]) -> Value {
    valeurs.first().copied().unwrap_or(Value::Nil)
}

fn as_table(valeur: Value) -> Option<Gc<Table>> {
    match valeur {
        Value::Table(table) => Some(table),
        _ => None,
    }
}

fn field(vm: &mut Vm, valeur: Value, nom: &str) -> Value {
    let cle = vm.intern_str(nom);
    as_table(valeur).map_or(Value::Nil, |table| table.get_str(cle))
}

fn at(valeur: Value, rang: i64) -> Value {
    as_table(valeur).map_or(Value::Nil, |table| table.get_int(rang))
}

fn items(valeur: Value) -> Vec<Value> {
    let longueur = as_table(valeur).map_or(0, |table| table.len());
    (1..=longueur).map(|rang| at(valeur, rang)).collect()
}

fn as_u64(valeur: Value) -> u64 {
    match valeur {
        Value::Int(entier) => u64::try_from(entier).unwrap_or(0),
        _ => 0,
    }
}

fn as_string(valeur: Value) -> String {
    let octets = valeur.as_bytes().unwrap_or_default();
    String::from_utf8_lossy(octets).into_owned()
}

fn read_call(vm: &mut Vm, fige: Value) -> Appel {
    let arguments = field(vm, fige, "arguments");
    let nombre = i64::try_from(as_u64(field(vm, arguments, "n"))).unwrap_or(0);
    let sur = as_u64(field(vm, fige, "sur"));
    Appel {
        numero: as_u64(field(vm, fige, "numero")),
        nom: as_string(field(vm, fige, "nom")),
        sur: (sur != 0).then_some(sur),
        arguments: (1..=nombre)
            .map(|rang| from_lua(vm, at(arguments, rang)))
            .collect(),
        fichier: as_string(field(vm, fige, "fichier")).into(),
        ligne: u32::try_from(as_u64(field(vm, fige, "ligne"))).unwrap_or(0),
    }
}

/// Translates a value frozen by the prelude.
fn from_lua(vm: &mut Vm, figee: Value) -> Valeur {
    match figee {
        Value::Bool(logique) => Valeur::Logique(logique),
        Value::Int(entier) => Valeur::Entier(entier),
        Value::Float(nombre) => Valeur::Nombre(nombre),
        Value::Str(_) => Valeur::Texte(as_string(figee)),
        Value::Table(_) => match as_string(field(vm, figee, "genre")).as_str() {
            "fonction" => Valeur::Fonction(as_u64(field(vm, figee, "numero"))),
            "appel" => {
                let appel = field(vm, figee, "appel");
                Valeur::Appel(Box::new(read_call(vm, appel)))
            }
            _ => Valeur::Table(
                items(figee)
                    .into_iter()
                    .map(|paire| (from_lua(vm, at(paire, 1)), from_lua(vm, at(paire, 2))))
                    .collect(),
            ),
        },
        _ => Valeur::Rien,
    }
}

/// Translates a value for Lua. A function or a call does not come back.
fn to_lua(vm: &mut Vm, valeur: &Valeur) -> Value {
    match valeur {
        Valeur::Rien | Valeur::Fonction(_) | Valeur::Appel(_) => Value::Nil,
        Valeur::Logique(logique) => Value::Bool(*logique),
        Valeur::Entier(entier) => Value::Int(*entier),
        Valeur::Nombre(nombre) => Value::Float(*nombre),
        Valeur::Texte(texte) => Value::Str(vm.intern_str(texte)),
        Valeur::Table(paires) => {
            let paires: Vec<_> = paires
                .iter()
                .filter(|(cle, _)| *cle != Valeur::Rien)
                .map(|(cle, contenu)| (to_lua(vm, cle), to_lua(vm, contenu)))
                .collect();
            let mut table = vm.new_table();
            for (cle, contenu) in paires {
                table = table.with(cle, contenu);
            }
            Value::Table(table.build())
        }
    }
}

/// Sets a field of a global table.
fn set_field(vm: &mut Vm, dans: Value, nom: &str, valeur: Value) -> Result<(), LuaError> {
    let poser = vm.load_buffer(b"local t, k, v = ... t[k] = v", b"=poser", None)?;
    let nom = Value::Str(vm.intern_str(nom));
    vm.call_value(poser, &[dans, nom, valeur]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The memory runs out while the interruption is being told: it is still
    /// an interruption, not an error without a word.
    #[test]
    fn the_memory_may_run_out_during_the_interruption() {
        let texte = "while true do pcall(function() while true do end end) end";
        let dits: Vec<String> = (0..500)
            .map(|pas| {
                let mut moteur = Moteur::new(Pouvoir::Entier).unwrap();
                let vm = &mut moteur.vm;
                let morceau = vm.load_buffer(texte.as_bytes(), b"=essai", None).unwrap();
                vm.pin_host(morceau);
                vm.collect_garbage();
                // The time is already over. The memory runs out before that is
                // told, then while it is, then after.
                LIMITE.set(Duration::ZERO);
                vm.set_memory_cap(Some(vm.memory_used() - 10_000 + pas * 32));
                let erreur = vm.call_value(morceau, &[]).unwrap_err();
                vm.error_text(&erreur)
            })
            .collect();
        let memoire = |dit: &&String| *dit == "memory cap exceeded";
        let duree = |dit: &&String| *dit == "essai:1: configuration trop longue";
        let (avant, apres) = (dits.iter().filter(memoire), dits.iter().filter(duree));
        let (avant, apres) = (avant.count(), apres.count());
        assert!(avant > 0 && apres > 0, "{avant} avant, {apres} après");
        assert_eq!(avant + apres, dits.len(), "{dits:?}");
    }
}
