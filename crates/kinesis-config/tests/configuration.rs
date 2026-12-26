use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kinesis_config::{Appel, Erreur, Hote, Moteur, NOMS, PRELUDE, Pouvoir, Valeur, at_rest};
use luna_core::version::LuaVersion;
use luna_core::vm::Vm;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus.lua")
}

/// A host that takes notes, and answers as it would at startup.
#[derive(Debug, Default)]
struct Configuration {
    appels: Vec<Appel>,
    /// The functions that failed.
    erreurs: Vec<String>,
}

impl Hote for Configuration {
    fn on_call(&mut self, appel: &Appel) -> Result<Valeur, String> {
        self.appels.push(appel.clone());
        Ok(at_rest(&appel.nom))
    }
}

/// Runs a configuration, then its functions, applying nothing.
fn run(fichier: &Path) -> Result<Configuration, Erreur> {
    let mut moteur = Moteur::new(Pouvoir::Aucun)?;
    let mut configuration = Configuration::default();
    moteur.run_file(fichier, &mut configuration)?;
    let mut fonctions = Vec::new();
    for argument in configuration.appels.iter().flat_map(|a| &a.arguments) {
        argument.collect_functions(&mut fonctions);
    }
    for fonction in fonctions {
        match moteur.replay(fonction, &[], &mut configuration) {
            Ok(_) => {}
            Err(Erreur::Lua(erreur)) => configuration.erreurs.push(erreur),
            Err(erreur) => return Err(erreur),
        }
    }
    Ok(configuration)
}

/// A `hyprland.lua` file alone in its folder, wiped at the end.
struct Essai(PathBuf);

impl Essai {
    fn new(nom: &str, texte: &str) -> Self {
        let dossier = std::env::temp_dir().join(format!("kinesis-{}-{nom}", std::process::id()));
        std::fs::create_dir(&dossier).unwrap();
        std::fs::write(dossier.join("hyprland.lua"), texte).unwrap();
        Self(dossier)
    }

    fn run(&self) -> Result<Configuration, Erreur> {
        run(&self.0.join("hyprland.lua"))
    }
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn error_message(nom: &str, texte: &str) -> String {
    Essai::new(nom, texte).run().unwrap_err().to_string()
}

fn text(texte: &str) -> Valeur {
    Valeur::Texte(texte.into())
}

#[test]
fn every_call_is_recorded() {
    let configuration = run(&corpus()).unwrap();
    let env = &configuration.appels[1];
    assert_eq!(env.nom, "hl.env");
    assert_eq!(env.arguments, [text("XCURSOR_SIZE"), text("24")]);
    assert_eq!((env.fichier.as_path(), env.ligne), (corpus().as_path(), 6));

    // A binding keeps the action it launches.
    let bind = &configuration.appels[4];
    let focus = configuration.appels[3].clone();
    assert_eq!(focus.nom, "hl.dsp.focus");
    assert_eq!(
        bind.arguments,
        [text("SUPER + 1"), Valeur::Appel(Box::new(focus))]
    );

    assert!(!format!("{:?}", configuration.appels).contains("après coup"));
    // `fenetre` is absent outside a session: the replay fails, not the rest.
    assert_eq!(configuration.erreurs.len(), 1);
    assert!(configuration.erreurs[0].contains("corpus.lua:22:"));
}

#[test]
fn a_fault_gives_the_file_and_the_line() {
    let message = error_message("faute", "hl.env('A', 'b')\nhl.monitr({})\n");
    assert!(message.contains("hyprland.lua:2:"), "{message}");
    assert!(message.contains("monitr"), "{message}");
    let message = error_message("syntaxe", "local a = 1\nhl.config({\n");
    assert!(message.contains("hyprland.lua:3:"), "{message}");

    let essai = Essai::new("module", "require('regles')\n");
    std::fs::write(essai.0.join("regles.lua"), "\nerror('perdu')\n").unwrap();
    let message = essai.run().unwrap_err().to_string();
    assert!(message.contains("regles.lua:2: perdu"), "{message}");

    assert!(matches!(
        run(Path::new("/nulle/part.lua")),
        Err(Erreur::Fichier(..))
    ));
}

#[test]
fn a_configuration_does_not_run_forever() {
    let cas = [
        ("boucle", "while true do end"),
        (
            "rattrapee",
            "while true do pcall(function() while true do end end) end",
        ),
        (
            "coroutine",
            "while true do local c = coroutine.wrap(function() while true do end end) pcall(c) end",
        ),
        (
            "imbriquee",
            "local function f() while true do pcall(coroutine.wrap(f)) end end f()",
        ),
        (
            "reprise",
            "local function f()
                while true do coroutine.resume(coroutine.create(function() end)) end
            end
            while true do coroutine.resume(coroutine.create(f)) end",
        ),
        (
            "memoire",
            "local t = {} while true do t[#t + 1] = ('x'):rep(1 << 20) .. #t end",
        ),
        (
            "rappel",
            "hl.on('hyprland.start', function() while true do end end)",
        ),
        (
            "memoire_rattrapee",
            "while true do pcall(function() local t = {} while true do t[#t + 1] = ('x'):rep(1 << 20) .. #t end end) end",
        ),
    ];
    std::thread::scope(|fils| {
        for (nom, texte) in cas {
            fils.spawn(move || {
                let depart = Instant::now();
                let erreur = Essai::new(nom, texte).run().unwrap_err();
                let duree = depart.elapsed();
                println!("{nom} : {duree:?}");
                assert!(matches!(erreur, Erreur::Interrompue(_)), "{nom} : {erreur}");
                // The interruption counts processor time, and the run is
                // bounded by it; the wall time it takes grows with
                // everything else the machine is doing — the eight cases
                // of this test run at once, and a loaded host slows them
                // all — hence a margin that stays far from forever.
                assert!(duree < Duration::from_secs(20), "{nom} : {duree:?}");
            });
        }
    });
}

/// The prelude wraps the coroutines: they keep their behavior.
#[test]
fn coroutines_remain_coroutines() {
    let configuration = Essai::new(
        "coroutines",
        "local suite = coroutine.wrap(function(a) local b = coroutine.yield(a + 1) return a, b, nil end)
        assert(suite(1) == 2)
        local r = table.pack(suite(5))
        assert(r.n == 3 and r[1] == 1 and r[2] == 5)
        local bien, faute = pcall(suite)
        assert(not bien and faute:find('dead coroutine'), faute)
        local c = coroutine.create(function() error({ code = 7 }) end)
        local bien, faute = coroutine.resume(c)
        assert(not bien and faute.code == 7 and coroutine.status(c) == 'dead')
        assert(not pcall(coroutine.wrap, 3))
        for i in coroutine.wrap(function() for i = 1, 3 do coroutine.yield(i) end end) do hl.env('I', tostring(i)) end",
    )
    .run()
    .unwrap();
    assert_eq!(configuration.appels.len(), 3);
}

#[test]
fn the_run_does_not_act() {
    let essai = Essai::new("actes", "");
    let temoin = essai.0.join("temoin");
    let chemin = temoin.display();
    std::fs::write(
        essai.0.join("hyprland.lua"),
        format!(
            "os.execute('touch {chemin}')
            io.popen('touch {chemin}')
            io.open('{chemin}', 'w')
            io.output('{chemin}')
            assert(not debug.sethook and not debug.getupvalue)
            os.remove('{}')
            os.exit(3)",
            essai.0.join("hyprland.lua").display()
        ),
    )
    .unwrap();
    let configuration = essai.run().unwrap();
    assert!(!temoin.exists());
    assert!(essai.0.join("hyprland.lua").exists());
    let noms: Vec<_> = configuration
        .appels
        .iter()
        .map(|a| a.nom.as_str())
        .collect();
    assert_eq!(
        noms,
        [
            "os.execute",
            "io.popen",
            "io.open",
            "io.output",
            "os.remove",
            "os.exit"
        ]
    );
}

/// luna and the official Lua return the same thing, on the corpus and on this
/// machine's configuration if there is one.
#[test]
fn like_the_official_lua() {
    if Command::new("lua").arg("-v").output().is_err() {
        eprintln!("lua absent : moteurs non comparés");
        return;
    }
    let mut configurations = vec![corpus()];
    if let Some(dossier) = std::env::var_os("HOME") {
        configurations.push(Path::new(&dossier).join(".config/hypr/hyprland.lua"));
    }
    let comparer = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/comparer.lua");
    let essai = Essai::new("moteurs", "");
    for configuration in configurations.iter().filter(|fichier| fichier.exists()) {
        let sorties = [essai.0.join("luna"), essai.0.join("officiel")];
        let arguments = |sortie: &Path| {
            [
                PRELUDE.to_owned(),
                format!("{NOMS}\nkinesis.config\nkinesis.get_config\nkinesis.dsp.pan"),
                configuration.display().to_string(),
                sortie.display().to_string(),
            ]
        };
        let mut vm = Vm::new(LuaVersion::Lua55);
        vm.open_all_libs();
        let programme = vm
            .load_file(Some(comparer.as_os_str().as_encoded_bytes()), None)
            .unwrap();
        vm.pin_host(programme);
        let recus = arguments(&sorties[0]).map(|argument| {
            let argument = luna_core::runtime::Value::Str(vm.intern_str(&argument));
            vm.pin_host(argument);
            argument
        });
        if let Err(erreur) = vm.call_value(programme, &recus) {
            panic!("{}", vm.error_text(&erreur));
        }
        let statut = Command::new("lua")
            .arg(&comparer)
            .args(arguments(&sorties[1]))
            .status()
            .unwrap();
        assert!(statut.success());
        let [luna, officiel] = sorties.map(|sortie| std::fs::read_to_string(sortie).unwrap());
        assert!(luna.starts_with("true nil\n"), "{luna:.300}");
        assert!(luna.lines().count() > 20);
        assert_eq!(luna, officiel, "{}", configuration.display());
    }
}

/// The lists of settings and events are those of the installed Hyprland.
#[test]
fn the_lists_follow_hyprland() {
    let Ok(types) = std::fs::read_to_string("/usr/share/hypr/stubs/hl.meta.lua") else {
        eprintln!("Hyprland absent : listes non comparées");
        return;
    };
    let liste = |alias: &str| {
        let debut = types.find(&format!("---@alias {alias}\n")).unwrap();
        let lignes = types[debut..].lines().skip(1);
        let choix = lignes.map_while(|ligne| ligne.strip_prefix("---| \"")?.strip_suffix('"'));
        choix.collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        kinesis_config::events().collect::<std::collections::BTreeSet<_>>(),
        liste("HL.EventName")
    );
    assert_eq!(
        kinesis_config::settings()
            .map(|(cle, _)| cle)
            .collect::<std::collections::BTreeSet<_>>(),
        liste("HL.ConfigKey")
    );
}
