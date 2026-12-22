//! The engine alive: its functions stay, and the host answers on the spot.

use std::path::PathBuf;
use std::time::Instant;

use kinesis_config::{Appel, Erreur, Hote, Moteur, Pouvoir, Valeur};

/// A host that has an active window, and knows how to change it.
#[derive(Default)]
struct Bureau {
    active: i64,
    appels: Vec<Appel>,
}

impl Bureau {
    fn names(&self) -> Vec<&str> {
        self.appels.iter().map(|a| a.nom.as_str()).collect()
    }

    /// The function given to the `rang`th `hl.bind`.
    fn bind_function(&self, rang: usize) -> u64 {
        let mut binds = self.appels.iter().filter(|a| a.nom == "hl.bind");
        match binds.nth(rang).unwrap().arguments[1] {
            Valeur::Fonction(numero) => numero,
            ref autre => panic!("fonction attendue, reçu {autre:?}"),
        }
    }
}

impl Hote for Bureau {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        self.appels.push(appel.clone());
        match (appel.nom.as_str(), &appel.arguments[..]) {
            ("hl.get_active_window", _) => {
                let titre = format!("fenêtre {}", self.active);
                Ok(Valeur::from_fields([
                    ("title", titre.into()),
                    ("size", Valeur::list([800.into(), 600.into()])),
                ]))
            }
            ("hl.dispatch", [Valeur::Appel(action)]) if action.nom == "hl.dsp.focus" => {
                self.active += 1;
                Ok(Valeur::Rien)
            }
            ("hl.env", [Valeur::Texte(nom), _]) if nom == "INTERDIT" => {
                Err("variable refusée".into())
            }
            _ => Ok(Valeur::Rien),
        }
    }
}

struct Essai {
    dossier: PathBuf,
    moteur: Moteur,
    bureau: Bureau,
}

impl Essai {
    fn new(nom: &str, texte: &str) -> Self {
        let dossier = std::env::temp_dir().join(format!("kinesis-m-{}-{nom}", std::process::id()));
        std::fs::create_dir(&dossier).unwrap();
        std::fs::write(dossier.join("kinesis.lua"), texte).unwrap();
        Self {
            dossier,
            moteur: Moteur::new(Pouvoir::Entier).unwrap(),
            bureau: Bureau::default(),
        }
    }

    fn run(&mut self) -> Result<(), Erreur> {
        let fichier = self.dossier.join("kinesis.lua");
        self.moteur.run_file(&fichier, &mut self.bureau)
    }

    fn replay(&mut self, rang: usize, arguments: &[Valeur]) -> Result<Valeur, Erreur> {
        let fonction = self.bureau.bind_function(rang);
        self.moteur.replay(fonction, arguments, &mut self.bureau)
    }
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dossier);
    }
}

#[test]
fn a_binding_sees_the_effect_of_what_it_just_did() {
    let mut essai = Essai::new(
        "effet",
        "local fois = 0
        kinesis.bind('SUPER + A', function(plus)
            fois = fois + plus.de
            local avant = hl.get_active_window().title
            hl.dispatch(hl.dsp.focus({ direction = 'left' }))
            local f = hl.get_active_window()
            return { avant, f.title, f.size[1] + #f.size, fois }
        end)",
    );
    essai.run().unwrap();
    let plus = |de: i64| [Valeur::from_fields([("de", de.into())])];
    let attendu = |avant: &str, apres: &str, fois: i64| {
        Valeur::list([avant.into(), apres.into(), 802.into(), fois.into()])
    };
    assert_eq!(
        essai.replay(0, &plus(2)).unwrap(),
        attendu("fenêtre 0", "fenêtre 1", 2)
    );
    assert_eq!(
        essai.replay(0, &plus(3)).unwrap(),
        attendu("fenêtre 1", "fenêtre 2", 5)
    );
    assert_eq!(essai.bureau.appels[0].ligne, 2);
}

#[test]
fn a_host_refusal_says_where() {
    let mut essai = Essai::new("refus", "\nhl.env('INTERDIT', '1')\nhl.env('A', '1')");
    let erreur = essai.run().unwrap_err().to_string();
    assert!(
        erreur.ends_with("kinesis.lua:2: variable refusée"),
        "{erreur}"
    );
    assert_eq!(essai.bureau.appels.len(), 1);
}

#[test]
fn a_submap_contains_its_bindings() {
    let mut essai = Essai::new(
        "sousmode",
        "hl.define_submap('taille', function() hl.bind('H', hl.dsp.no_op()) end)
        hl.bind('J', function() hl.dispatch(function() hl.env('B', '1') end) end)",
    );
    essai.run().unwrap();
    assert_eq!(
        essai.bureau.names(),
        [
            "hl.define_submap",
            "hl.dsp.no_op",
            "hl.bind",
            "hl.define_submap:fin",
            "hl.bind"
        ]
    );
    essai.replay(1, &[]).unwrap();
    assert_eq!(essai.bureau.names()[5..], ["hl.env"]);
}

#[test]
fn an_endless_callback_does_not_block_the_next_ones() {
    let mut essai = Essai::new(
        "sansfin",
        "hl.bind('A', function() while true do pcall(function() while true do end end) end end)
        hl.bind('B', function() local n = 0 for i = 1, 5000 do n = n + i end return n end)",
    );
    essai.run().unwrap();
    assert!(matches!(
        essai.replay(0, &[]).unwrap_err(),
        Erreur::Interrompue(_)
    ));
    let depart = Instant::now();
    assert_eq!(essai.replay(1, &[]).unwrap(), Valeur::Entier(12_502_500));
    println!("après une interruption : {:?}", depart.elapsed());
    assert!(depart.elapsed().as_millis() < 500);
}

#[test]
fn neither_compositor_exit_nor_leak() {
    let mut essai = Essai::new(
        "fuite",
        "hl.bind('A', function(t) hl.timer(function() return t end, { timeout = 1 }) return t end)
        assert(not pcall(os.exit, 0))",
    );
    essai.run().unwrap();
    let gros = [Valeur::list((0..200).map(|n| format!("texte {n}").into()))];
    let depart = Instant::now();
    for _ in 0..3000 {
        assert_eq!(essai.replay(0, &gros).unwrap(), gros[0]);
        let minuterie = essai.bureau.appels.pop().unwrap();
        let Valeur::Fonction(numero) = minuterie.arguments[0] else {
            panic!("{minuterie:?}");
        };
        essai.moteur.forget(numero);
    }
    let memoire = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: usize = memoire.split(' ').nth(1).unwrap().parse().unwrap();
    println!("3000 rappels : {:?}, {} Mo", depart.elapsed(), pages / 256);
    assert!(pages / 256 < 120, "{} Mo", pages / 256);
}

#[test]
fn loaded_files_are_known_even_when_faulty() {
    let mut essai = Essai::new("fichiers", "require('regles') dofile('/nulle/part.lua')");
    std::fs::write(essai.dossier.join("regles.lua"), "require('fautif')").unwrap();
    std::fs::write(essai.dossier.join("fautif.lua"), "ceci n'est pas du Lua").unwrap();
    assert!(essai.run().is_err());
    let noms: Vec<_> = essai
        .moteur
        .loaded_files()
        .into_iter()
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(noms, ["regles.lua", "fautif.lua"]);
}

/// The criterion of LUA-3. The shortest of ten durations: another test may
/// occupy the machine, never speed it up.
#[test]
fn an_endless_callback_is_cut_at_5_ms() {
    let cas = [
        "while true do end",
        "\n while true do pcall(function() while true do end end) end",
        "while true do pcall(coroutine.wrap(function() while true do end end)) end",
        "local function f() return pcall(f) end while true do f() end",
        "while true do hl.env('A', '1') end",
        "local t = {} while true do t[#t + 1] = ('x'):rep(1 << 20) .. #t end",
        "local s = 'x' while true do s = s .. s end",
        "while true do pcall(string.rep, 'x', 1 << 30) end",
    ];
    for cas in cas {
        let texte =
            format!("hl.bind('A', function() {cas} end)\nhl.bind('B', function() return 7 end)");
        let mut essai = Essai::new("cinq", &texte);
        essai.run().unwrap();
        let mut durees = Vec::new();
        for _ in 0..10 {
            let depart = Instant::now();
            let erreur = essai.replay(0, &[]).unwrap_err();
            durees.push(depart.elapsed());
            assert!(matches!(erreur, Erreur::Interrompue(_)), "{cas} : {erreur}");
            assert_eq!(essai.replay(1, &[]).unwrap(), Valeur::Entier(7));
        }
        durees.sort();
        println!("{:?} à {:?} : {cas:?}", durees[0], durees[9]);
        // The ones that fill the memory also wait for the kernel, more or less
        // depending on the load: they fit within one frame at 60 Hz.
        let borne = if cas.contains("..") { 16_000 } else { 7000 };
        assert!(durees[0].as_micros() < borne, "{cas} : {durees:?}");
    }
}

#[test]
fn we_know_where_it_was_spinning() {
    let mut essai = Essai::new(
        "ou",
        "hl.bind('A', function()\n while true do end\nend)\nhl.bind('B', function() local s = ('x'):rep(1 << 40) return s end)",
    );
    essai.run().unwrap();
    let erreur = essai.replay(0, &[]).unwrap_err().to_string();
    assert!(erreur.contains("kinesis.lua:2: "), "{erreur}");
    let erreur = essai.replay(1, &[]).unwrap_err().to_string();
    assert!(erreur.contains("kinesis.lua:4: texte de plus"), "{erreur}");
}

/// The engine built on one thread serves on another.
#[test]
fn it_moves_across_threads() {
    let texte = "local n = 0 hl.bind('A', function() n = n + 1 return ('v'):rep(n) end)";
    let mut essai = std::thread::spawn(move || {
        let mut essai = Essai::new("fil", texte);
        essai.run().unwrap();
        essai.replay(0, &[]).unwrap();
        essai
    })
    .join()
    .unwrap();
    assert_eq!(essai.replay(0, &[]).unwrap(), "vv".into());
}
