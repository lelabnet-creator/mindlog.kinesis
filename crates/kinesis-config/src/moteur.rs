//! Le moteur Lua : il exécute une configuration, garde ses fonctions, et remet
//! chaque appel à son hôte au moment où il a lieu.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::Duration;

use luna_core::runtime::{Gc, Table, Value};
use luna_core::version::LuaVersion;
use luna_core::vm::{LuaError, Vm};
use rustix::time::{ClockId, clock_gettime};

use crate::valeur::{Appel, Valeur};
use crate::{Erreur, NOMS, PRELUDE, PROPRES};

/// Au-delà, la configuration tourne en rond : une vraie prend quelques
/// millisecondes. Ces durées sont du temps de processeur : une machine chargée
/// ne fait pas échouer une configuration saine.
const LECTURE: Duration = Duration::from_secs(2);
/// Pour une fonction rejouée : l'affichage l'attend.
const RAPPEL: Duration = Duration::from_millis(5);
/// Pour ce que demande `hyprctl eval` : trois images, au pire, et c'est
/// l'utilisateur qui l'a voulu.
const EVALUATION: Duration = Duration::from_millis(50);
/// Au-delà, elle remplit la mémoire.
const MEMOIRE: usize = 256 << 20;
/// Ce qu'une fonction rejouée peut ajouter à ce qui est déjà pris.
const MEMOIRE_RAPPEL: usize = 8 << 20;

/// Celui pour qui la configuration parle.
pub trait Hote {
    /// Répond à un appel. Une erreur arrête la configuration là où elle
    /// appelle, comme une erreur de Lua.
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String>;
}

/// Ce qu'une configuration a le droit de faire à la machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pouvoir {
    /// Tout ce que permet Lua, sauf arrêter le compositeur.
    Entier,
    /// Rien : ses actes sont remis à l'hôte et échouent.
    Aucun,
}

pub struct Moteur {
    vm: Vm,
    /// Ce que rend le prélude pour rejouer une fonction gardée.
    rejouer: Value,
    /// Et pour l'oublier.
    oublier: Value,
    /// Et pour lister les fichiers lus.
    lus: Value,
    /// Et pour évaluer un texte.
    evaluer: Value,
}

// SAFETY: `Vm` n'est pas `Send` à cause de ses pointeurs, qui mènent tous dans
// son propre tas ; rien n'en sort, car toute valeur est traduite en `Valeur`.
// Le moteur change donc de fil avec tout ce qu'il désigne. Sans JIT, `luna` ne
// garde rien par fil : c'est l'argument de son propre `SendVm`.
#[allow(unsafe_code)]
unsafe impl Send for Moteur {}

impl Moteur {
    pub fn new(pouvoir: Pouvoir) -> Result<Self, Erreur> {
        let mut vm = Vm::new(LuaVersion::Lua55);
        vm.set_jit_enabled(false);
        vm.set_bytecode_loading(false);
        vm.open_all_libs();
        let rendu = preparer(&mut vm, pouvoir).map_err(|erreur| dire(&vm, &erreur))?;
        let piece = |rang: usize| rendu.get(rang).copied().unwrap_or(Value::Nil);
        let moteur = Self {
            rejouer: piece(0),
            oublier: piece(1),
            lus: piece(2),
            evaluer: piece(3),
            vm,
        };
        Ok(moteur)
    }

    /// Exécute une configuration. Chaque appel va à `hote`, dans l'ordre.
    pub fn charger(&mut self, fichier: &Path, hote: &mut dyn Hote) -> Result<(), Erreur> {
        let fichier = std::path::absolute(fichier)
            .and_then(|fichier| fichier.metadata().map(|_| fichier))
            .map_err(|erreur| Erreur::Fichier(fichier.to_owned(), erreur))?;
        let dossier = fichier.parent().unwrap_or(Path::new("/")).to_string_lossy();
        self.avec(LECTURE, hote, |vm| {
            let chemin = format!("{dossier}/?.lua;{dossier}/?/init.lua");
            let chemin = Value::Str(vm.intern_str(&chemin));
            let cle = vm.intern_str("package");
            let mut package = Value::Table(vm.globals());
            package = table(package).map_or(Value::Nil, |g| g.get_str(cle));
            poser(vm, package, "path", chemin)?;
            let nom = fichier.to_string_lossy();
            let configuration = vm.load_file(Some(nom.as_bytes()), Some(b"t"))?;
            vm.call_value(configuration, &[])
        })?;
        Ok(())
    }

    /// Exécute une configuration qui n'est pas dans un fichier.
    pub fn charger_texte(
        &mut self,
        nom: &str,
        texte: &str,
        hote: &mut dyn Hote,
    ) -> Result<(), Erreur> {
        self.avec(LECTURE, hote, |vm| {
            let nom = format!("@{nom}");
            let configuration = vm.load_buffer(texte.as_bytes(), nom.as_bytes(), None)?;
            vm.call_value(configuration, &[])
        })?;
        Ok(())
    }

    /// Rejoue une fonction que la configuration a donnée.
    pub fn rappeler(
        &mut self,
        fonction: u64,
        arguments: &[Valeur],
        hote: &mut dyn Hote,
    ) -> Result<Valeur, Erreur> {
        let rejouer = self.rejouer;
        let rendu = self.avec(RAPPEL, hote, |vm| {
            // Rien n'est ramassé hors d'une exécution : ces valeurs tiennent
            // jusqu'à l'appel, qui les prend sur sa pile.
            let mut recus = vec![numero(fonction)];
            recus.extend(arguments.iter().map(|argument| verser(vm, argument)));
            vm.call_value(rejouer, &recus)
        })?;
        Ok(lire(&mut self.vm, premier(&rendu)))
    }

    /// Exécute ce texte, et rend ce qu'il vaut, écrit par `tostring`. Rien : il
    /// ne vaut rien.
    pub fn evaluer(&mut self, texte: &str, hote: &mut dyn Hote) -> Result<Option<String>, Erreur> {
        let evaluer = self.evaluer;
        let rendu = self.avec(EVALUATION, hote, |vm| {
            let texte = Value::Str(vm.intern_str(texte));
            vm.call_value(evaluer, &[texte])
        })?;
        Ok(lire(&mut self.vm, premier(&rendu))
            .texte()
            .map(str::to_owned))
    }

    /// Libère une fonction que plus rien ne rappellera.
    pub fn oublier(&mut self, fonction: u64) {
        self.borner(RAPPEL);
        let _ = self.vm.call_value(self.oublier, &[numero(fonction)]);
    }

    /// Les fichiers que la configuration a lus elle-même, y compris celui où une
    /// faute l'a arrêté.
    pub fn fichiers(&mut self) -> Vec<PathBuf> {
        self.borner(LECTURE);
        let lus = self.vm.call_value(self.lus, &[]).unwrap_or_default();
        let lus = suite(premier(&lus));
        lus.into_iter().map(|lu| texte(lu).into()).collect()
    }

    /// Exécute du Lua, borné en temps et en mémoire, avec cet hôte.
    fn avec(
        &mut self,
        duree: Duration,
        hote: &mut dyn Hote,
        jouer: impl FnOnce(&mut Vm) -> Result<Vec<Value>, LuaError>,
    ) -> Result<Vec<Value>, Erreur> {
        let _present = Present::new(hote);
        self.borner(duree);
        let rendu = jouer(&mut self.vm).map_err(|erreur| dire(&self.vm, &erreur));
        if let Err(Erreur::Interrompue(_)) = rendu {
            // Ce qu'elle laisse ne doit pas agrandir la borne de la suivante.
            self.vm.collect_garbage();
        }
        rendu
    }

    /// Ce que l'exécution qui vient a le droit de prendre.
    fn borner(&mut self, duree: Duration) {
        LIMITE.set(processeur() + duree);
        let memoire = if duree != LECTURE {
            MEMOIRE.min(self.vm.memory_used() + MEMOIRE_RAPPEL)
        } else {
            MEMOIRE
        };
        self.vm.set_memory_cap(Some(memoire));
    }
}

/// Le temps de processeur déjà pris par ce fil.
fn processeur() -> Duration {
    let temps = clock_gettime(ClockId::ThreadCPUTime);
    Duration::try_from(temps).unwrap_or_default()
}

/// Exécute le prélude : il pose `hl` et `kinesis`.
fn preparer(vm: &mut Vm, pouvoir: Pouvoir) -> Result<Vec<Value>, LuaError> {
    let prelude = vm.load_buffer(PRELUDE.as_bytes(), b"=prelude", None)?;
    vm.pin_host(prelude);
    let noms = Value::Str(vm.intern_str(&format!("{NOMS}\n{PROPRES}")));
    let agir = vm.native(agir);
    let depassee = vm.native_typed(|| processeur() >= LIMITE.get());
    LIMITE.set(processeur() + LECTURE);
    let vivant = Value::Bool(pouvoir == Pouvoir::Entier);
    let rendu = vm.call_value(prelude, &[noms, agir, depassee, vivant])?;
    for &piece in &rendu {
        vm.pin_host(piece);
    }
    Ok(rendu)
}

fn dire(vm: &Vm, erreur: &LuaError) -> Erreur {
    let message = vm.error_text(erreur);
    let borne = ["configuration trop longue", "memory cap exceeded"];
    match borne.iter().find_map(|fin| message.strip_suffix(fin)) {
        Some(lieu) => Erreur::Interrompue(lieu.to_owned()),
        None => Erreur::Lua(message),
    }
}

thread_local! {
    /// Le temps de processeur où le Lua en cours sur ce fil doit avoir fini.
    static LIMITE: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// L'hôte du Lua en cours sur ce fil. Une fonction native ne reçoit que la
    /// machine virtuelle : c'est ici qu'elle le trouve.
    static HOTE: Cell<Option<NonNull<dyn Hote>>> = const { Cell::new(None) };
}

/// Rend l'hôte joignable tant que ceci existe.
struct Present<'a> {
    avant: Option<NonNull<dyn Hote>>,
    _emprunt: std::marker::PhantomData<&'a mut dyn Hote>,
}

impl<'a> Present<'a> {
    fn new(hote: &'a mut dyn Hote) -> Self {
        let hote: NonNull<dyn Hote + 'a> = NonNull::from(hote);
        // SAFETY: seule la durée de vie change. `Present` garde l'emprunt et
        // retire le pointeur avant qu'il ne finisse.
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

/// `agir(appel)`, côté Lua : remet l'appel à l'hôte et rend sa réponse.
fn agir(vm: &mut Vm, place: u32, nombre: u32) -> Result<u32, LuaError> {
    let fige = vm.nat_arg(place, nombre, 0);
    let appel = lire_appel(vm, fige);
    // Pris le temps de l'appel : un second accès au même hôte est impossible.
    let reponse = match HOTE.take() {
        Some(mut hote) => {
            // SAFETY: `Present` garantit que l'hôte existe et n'est emprunté que
            // par lui ; il vient d'être retiré, donc ceci est le seul accès.
            #[allow(unsafe_code)]
            let reponse = unsafe { hote.as_mut() }.appel(&appel);
            HOTE.set(Some(hote));
            reponse
        }
        None => Err("appel hors de toute exécution".to_owned()),
    };
    match reponse {
        Ok(valeur) => {
            let valeur = verser(vm, &valeur);
            Ok(vm.nat_return(place, &[valeur]))
        }
        Err(message) => {
            let message = format!("{}:{}: {message}", appel.fichier.display(), appel.ligne);
            Err(LuaError::new(Value::Str(vm.intern_str(&message))))
        }
    }
}

fn numero(valeur: u64) -> Value {
    Value::Int(i64::try_from(valeur).unwrap_or(i64::MAX))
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

fn entier(valeur: Value) -> u64 {
    match valeur {
        Value::Int(entier) => u64::try_from(entier).unwrap_or(0),
        _ => 0,
    }
}

fn texte(valeur: Value) -> String {
    let octets = valeur.as_bytes().unwrap_or_default();
    String::from_utf8_lossy(octets).into_owned()
}

fn lire_appel(vm: &mut Vm, fige: Value) -> Appel {
    let arguments = champ(vm, fige, "arguments");
    let nombre = i64::try_from(entier(champ(vm, arguments, "n"))).unwrap_or(0);
    let sur = entier(champ(vm, fige, "sur"));
    Appel {
        numero: entier(champ(vm, fige, "numero")),
        nom: texte(champ(vm, fige, "nom")),
        sur: (sur != 0).then_some(sur),
        arguments: (1..=nombre)
            .map(|rang| lire(vm, case(arguments, rang)))
            .collect(),
        fichier: texte(champ(vm, fige, "fichier")).into(),
        ligne: u32::try_from(entier(champ(vm, fige, "ligne"))).unwrap_or(0),
    }
}

/// Traduit une valeur figée par le prélude.
fn lire(vm: &mut Vm, figee: Value) -> Valeur {
    match figee {
        Value::Bool(logique) => Valeur::Logique(logique),
        Value::Int(entier) => Valeur::Entier(entier),
        Value::Float(nombre) => Valeur::Nombre(nombre),
        Value::Str(_) => Valeur::Texte(texte(figee)),
        Value::Table(_) => match texte(champ(vm, figee, "genre")).as_str() {
            "fonction" => Valeur::Fonction(entier(champ(vm, figee, "numero"))),
            "appel" => {
                let appel = champ(vm, figee, "appel");
                Valeur::Appel(Box::new(lire_appel(vm, appel)))
            }
            _ => Valeur::Table(
                suite(figee)
                    .into_iter()
                    .map(|paire| (lire(vm, case(paire, 1)), lire(vm, case(paire, 2))))
                    .collect(),
            ),
        },
        _ => Valeur::Rien,
    }
}

/// Traduit une valeur pour Lua. Une fonction ou un appel n'en revient pas.
fn verser(vm: &mut Vm, valeur: &Valeur) -> Value {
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
                .map(|(cle, contenu)| (verser(vm, cle), verser(vm, contenu)))
                .collect();
            let mut table = vm.new_table();
            for (cle, contenu) in paires {
                table = table.with(cle, contenu);
            }
            Value::Table(table.build())
        }
    }
}

/// Pose un champ d'une table globale.
fn poser(vm: &mut Vm, dans: Value, nom: &str, valeur: Value) -> Result<(), LuaError> {
    let poser = vm.load_buffer(b"local t, k, v = ... t[k] = v", b"=poser", None)?;
    let nom = Value::Str(vm.intern_str(nom));
    vm.call_value(poser, &[dans, nom, valeur]).map(|_| ())
}
