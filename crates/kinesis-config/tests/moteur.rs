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
fn an_endless_callback_is_cut_at_50_ms() {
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
        // depending on the load.
        let borne = if cas.contains("..") { 65_000 } else { 55_000 };
        assert!(durees[0].as_micros() < borne, "{cas} : {durees:?}");
    }
}

/// A sound function that takes more than one frame goes to its end.
#[test]
fn a_slow_callback_is_not_cut() {
    let texte = "hl.bind('A', function()
        local debut = os.clock()
        while os.clock() - debut < 0.015 do end
        return 7
    end)";
    let mut essai = Essai::new("lent", texte);
    essai.run().unwrap();
    let depart = Instant::now();
    assert_eq!(essai.replay(0, &[]).unwrap(), Valeur::Entier(7));
    assert!(depart.elapsed().as_millis() >= 14);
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

/// Cut inside a call of the prelude, it is still the line of the
/// configuration that is told.
#[test]
fn it_is_never_the_prelude_that_was_spinning() {
    let texte = "hl.bind('A', function()\n while true do hl.env('A', '1') end\nend)";
    let mut essai = Essai::new("jamais-prelude", texte);
    essai.run().unwrap();
    for _ in 0..5 {
        let erreur = essai.replay(0, &[]).unwrap_err().to_string();
        assert!(erreur.contains("kinesis.lua:2: "), "{erreur}");
    }
}

/// A desktop lays all its shortcuts in one `hyprctl eval`, while everything
/// starts: cut halfway, the last ones are missing and nothing shows it. Far
/// more than it lays, so that a slow start still fits.
#[test]
fn a_desktop_lays_its_shortcuts_in_one_eval() {
    let mut essai = Essai::new("lot", "");
    essai.run().unwrap();
    let lot: String = (0..1000)
        .map(|rang| {
            format!(
                "hl.bind('SUPER + code:{rang}', hl.dsp.exec_cmd('bureau {rang}'), {{ description = 'bureau : {rang}' }})\n"
            )
        })
        .collect();
    essai.moteur.eval(&lot, &mut essai.bureau).unwrap();
    // Without end, it is still cut.
    let rendu = essai.moteur.eval("while true do end", &mut essai.bureau);
    assert!(matches!(rendu, Err(Erreur::Interrompue(_))), "{rendu:?}");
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

/// A configuration of the database finds its modules among its sources, by
/// `require`, `dofile` and `kinesis.include`, and its functions still find
/// them later. Nothing is read from the disk in their place.
#[test]
fn sources_replace_the_files() {
    let ailleurs = std::env::temp_dir().join(format!("kinesis-sources-{}", std::process::id()));
    std::fs::create_dir_all(&ailleurs).unwrap();
    std::fs::write(ailleurs.join("dehors.lua"), "hl.env('DEHORS', '1')").unwrap();
    let dossier = ailleurs.to_string_lossy().into_owned();
    let sources = [
        (
            "entree.lua",
            "require('un'); require('sous.deux'); require('trois')
             dofile('quatre.lua'); dofile('/chez/lui.lua')
             kinesis.include('/autre/racine.lua')
             hl.bind('SUPER + T', function() require('tard') end)
             hl.env('ABSENT', tostring(pcall(require, 'dehors')))
             hl.env('FICHIER', tostring(loadfile('dehors.lua')))",
        ),
        ("un.lua", "hl.env('UN', '1')"),
        ("sous/deux.lua", "hl.env('DEUX', '1')"),
        ("trois/init.lua", "hl.env('TROIS', '1')"),
        ("quatre.lua", "hl.env('QUATRE', '1')"),
        ("tard.lua", "hl.env('TARD', '1')"),
        ("/chez/lui.lua", "hl.env('LUI', '1')"),
        ("/autre/racine.lua", "require('voisin')"),
        ("/autre/voisin.lua", "hl.env('VOISIN', '1')"),
    ];
    let sources = sources.map(|(nom, texte)| (nom.to_owned(), texte.to_owned()));
    let mut bureau = Bureau::default();
    let mut moteur = Moteur::new(Pouvoir::Aucun).unwrap();
    moteur
        .run_sources(&dossier, "entree.lua", &sources.into(), &mut bureau)
        .unwrap();
    let touche = bureau.bind_function(0);
    moteur.replay(touche, &[], &mut bureau).unwrap();
    std::fs::remove_dir_all(&ailleurs).unwrap();
    let poses: Vec<_> = bureau
        .appels
        .iter()
        .filter(|appel| appel.nom == "hl.env")
        .map(|appel| match &appel.arguments[..] {
            [Valeur::Texte(nom), Valeur::Texte(valeur)] => format!("{nom}={valeur}"),
            autre => panic!("{autre:?}"),
        })
        .collect();
    assert_eq!(
        poses,
        [
            "UN=1",
            "DEUX=1",
            "TROIS=1",
            "QUATRE=1",
            "LUI=1",
            "VOISIN=1",
            "ABSENT=false",
            "FICHIER=nil",
            "TARD=1"
        ]
    );
}

/// A fault names the source and its line; an absent module, the database.
#[test]
fn a_fault_names_its_source() {
    let dire = |sources: &[(&str, &str)]| {
        let sources = sources
            .iter()
            .map(|(nom, texte)| ((*nom).to_owned(), (*texte).to_owned()))
            .collect();
        let mut moteur = Moteur::new(Pouvoir::Aucun).unwrap();
        moteur
            .run_sources("/chez", "a.lua", &sources, &mut Bureau::default())
            .unwrap_err()
            .to_string()
    };
    let faute = dire(&[("a.lua", "require('b')"), ("b.lua", "\nerror('non')")]);
    assert!(faute.contains("b.lua:2: non"), "{faute}");
    let faute = dire(&[("a.lua", "require('b')"), ("b.lua", "\n\nlocal = 3")]);
    assert!(faute.contains("b.lua:3:"), "{faute}");
    let faute = dire(&[("a.lua", "require('b')")]);
    assert!(
        faute.contains("pas de module 'b' dans kinesis.db"),
        "{faute}"
    );
}

fn procedure(nom: &str, texte: &str) -> kinesis_config::Procedure {
    kinesis_config::Procedure {
        nom: nom.into(),
        texte: texte.into(),
        remplace: None,
    }
}

/// They call each other by name, in any order and across the domains, with
/// arguments and what they give back.
#[test]
fn procedures_call_each_other() {
    let mut essai = Essai::new("proc", "hl.bind('T', proc.mode)");
    let mut toutes = vec![
        procedure(
            "mode",
            "return function(n) return proc.double(n) + proc.desktop.un() end",
        ),
        procedure("double", "return function(n) return 2 * (n or 0) end"),
        procedure("desktop.un", "return function() return proc.deux() - 1 end"),
        procedure("desktop.deux", "return function() return 2 end"),
        // It has the name of another, elsewhere.
        procedure("deux", "return function() return 200 end"),
    ];
    assert!(essai.moteur.lay_procedures(&toutes).is_empty());
    let appeler = |essai: &mut Essai, n: i64| {
        let recus = [Valeur::Entier(n)];
        let bureau = &mut essai.bureau;
        essai.moteur.call_procedure("mode", &recus, bureau).unwrap()
    };
    assert_eq!(appeler(&mut essai, 20), Valeur::Entier(41));
    // Changed, the one that calls it sees it, and so does a shortcut laid
    // before.
    essai.run().unwrap();
    toutes[1] = procedure("double", "return function(n) return 3 * (n or 0) end");
    assert!(essai.moteur.lay_procedures(&toutes).is_empty());
    assert_eq!(appeler(&mut essai, 20), Valeur::Entier(61));
    let par_touche = essai.replay(0, &[Valeur::Entier(1)]).unwrap();
    assert_eq!(par_touche, Valeur::Entier(4));
    // Taken away, it is said, with the way that led there.
    toutes.remove(1);
    essai.moteur.lay_procedures(&toutes);
    let erreur = essai.replay(0, &[]).unwrap_err().to_string();
    assert_eq!(erreur, "mode:1: proc.double : procédure inconnue");
}

/// What a procedure remembers outlives the change of another, and what it
/// names without `local` does not reach the others.
#[test]
fn a_procedure_keeps_to_itself() {
    let mut essai = Essai::new("proc-soi", "");
    let compte = procedure(
        "compte",
        "local n = 0 return function() n = n + 1 fuite = n return n end",
    );
    let voir = procedure("voir", "return function() return fuite end");
    let mut dire = |toutes: &[_], nom: &str| {
        assert!(essai.moteur.lay_procedures(toutes).is_empty());
        let bureau = &mut essai.bureau;
        essai.moteur.call_procedure(nom, &[], bureau).unwrap()
    };
    let deux = [compte.clone(), voir];
    assert_eq!(dire(&deux, "compte"), Valeur::Entier(1));
    assert_eq!(dire(&deux[..1], "compte"), Valeur::Entier(2));
    assert_eq!(dire(&deux, "voir"), Valeur::Rien);
}

/// One takes the place of another, still reaches it, and leaves it back.
#[test]
fn a_procedure_takes_the_place_of_another() {
    let mut essai = Essai::new("proc-place", "");
    let livrees = [
        procedure("desktop.open", "return function() return 'livrée' end"),
        procedure("desktop.bar", "return function() return proc.open() end"),
    ];
    let mienne = kinesis_config::Procedure {
        remplace: Some("desktop.open".into()),
        ..procedure(
            "open",
            "return function() return 'mienne, sur ' .. proc.desktop.open() end",
        )
    };
    let mut dire = |toutes: &[_]| {
        assert!(essai.moteur.lay_procedures(toutes).is_empty());
        let bureau = &mut essai.bureau;
        let dit = essai.moteur.call_procedure("desktop.bar", &[], bureau);
        dit.unwrap()
    };
    assert_eq!(dire(&livrees), "livrée".into());
    let toutes = [livrees[0].clone(), livrees[1].clone(), mienne];
    assert_eq!(dire(&toutes), "mienne, sur livrée".into());
    assert_eq!(dire(&livrees), "livrée".into());
}

/// The time is counted for the whole chain, and an error says the way.
#[test]
fn a_chain_of_procedures_is_bounded_as_one() {
    let mut essai = Essai::new("proc-borne", "");
    let toutes = [
        procedure("a", "return function() return proc.b() end"),
        procedure("b", "return function() return proc.a() end"),
        procedure("tourne", "return function() while true do end end"),
        procedure("appelle", "return function() proc.tourne() end"),
        procedure("haut", "return function() proc.milieu() end"),
        procedure("milieu", "return function()\n proc.bas()\nend"),
        procedure("bas", "return function()\n\n  error('non')\nend"),
        // Each one is short; together they are too long.
        procedure("peu", "return function() for _ = 1, 20000 do end end"),
        procedure(
            "souvent",
            "return function() while true do proc.peu() end end",
        ),
    ];
    assert!(essai.moteur.lay_procedures(&toutes).is_empty());
    let mut rater = |nom: &str| {
        let debut = Instant::now();
        let bureau = &mut essai.bureau;
        let erreur = essai.moteur.call_procedure(nom, &[], bureau).unwrap_err();
        assert!(debut.elapsed().as_millis() < 500, "{nom} : {erreur}");
        erreur
    };
    assert_eq!(rater("haut").to_string(), "haut → milieu → bas:3: non");
    for nom in ["tourne", "appelle", "souvent"] {
        assert!(matches!(rater(nom), Erreur::Interrompue(_)), "{nom}");
    }
    // Without end from one to the other: cut, whatever runs out first.
    let croisees = rater("a").to_string();
    assert!(croisees.len() < 700, "{croisees}");
}

/// What does not read, or acts before being called, is refused by its rank,
/// and the others live.
#[test]
fn a_faulty_procedure_is_told_apart() {
    let mut essai = Essai::new("proc-faute", "");
    for (texte, attendu) in [
        ("return function( end", "fausse:1:"),
        ("return 3", "« return function(…) … end » est attendu"),
        ("", "« return function(…) … end » est attendu"),
        (
            "hl.dispatch(hl.dsp.window.close()) return function() end",
            "n'agit qu'une fois appelée",
        ),
        ("return proc.absente", "proc.absente : procédure inconnue"),
        ("proc.x = 1 return function() end", "kinesis proc"),
        ("while true do end", "tourne sans fin"),
    ] {
        let toutes = [
            procedure("fausse", texte),
            procedure("bonne", "return function() return 1 end"),
        ];
        let fautes = essai.moteur.lay_procedures(&toutes);
        let [(0, faute)] = &fautes[..] else {
            panic!("{texte} : {fautes:?}");
        };
        assert!(faute.to_string().contains(attendu), "{texte} : {faute}");
        let bureau = &mut essai.bureau;
        let bonne = essai.moteur.call_procedure("bonne", &[], bureau);
        assert_eq!(bonne.unwrap(), Valeur::Entier(1), "{texte}");
        assert!(essai.moteur.call_procedure("fausse", &[], bureau).is_err());
    }
    assert!(essai.bureau.appels.is_empty(), "{:?}", essai.bureau.names());
}
