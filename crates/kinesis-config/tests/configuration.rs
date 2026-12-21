use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kinesis_config::{Appel, Erreur, Hote, Moteur, NOMS, PRELUDE, Pouvoir, Valeur, au_repos};
use luna_core::version::LuaVersion;
use luna_core::vm::Vm;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus.lua")
}

/// Un hôte qui note, et répond comme au démarrage.
#[derive(Debug, Default)]
struct Configuration {
    appels: Vec<Appel>,
    /// Les fonctions qui ont échoué.
    erreurs: Vec<String>,
}

impl Hote for Configuration {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        self.appels.push(appel.clone());
        Ok(au_repos(&appel.nom))
    }
}

/// Exécute une configuration, puis ses fonctions, sans rien appliquer.
fn charger(fichier: &Path) -> Result<Configuration, Erreur> {
    let mut moteur = Moteur::new(Pouvoir::Aucun)?;
    let mut configuration = Configuration::default();
    moteur.charger(fichier, &mut configuration)?;
    let mut fonctions = Vec::new();
    for argument in configuration.appels.iter().flat_map(|a| &a.arguments) {
        argument.fonctions(&mut fonctions);
    }
    for fonction in fonctions {
        match moteur.rappeler(fonction, &[], &mut configuration) {
            Ok(_) => {}
            Err(Erreur::Lua(erreur)) => configuration.erreurs.push(erreur),
            Err(erreur) => return Err(erreur),
        }
    }
    Ok(configuration)
}

/// Un fichier `hyprland.lua` seul dans son dossier, effacé à la fin.
struct Essai(PathBuf);

impl Essai {
    fn new(nom: &str, texte: &str) -> Self {
        let dossier = std::env::temp_dir().join(format!("kinesis-{}-{nom}", std::process::id()));
        std::fs::create_dir(&dossier).unwrap();
        std::fs::write(dossier.join("hyprland.lua"), texte).unwrap();
        Self(dossier)
    }

    fn charger(&self) -> Result<Configuration, Erreur> {
        charger(&self.0.join("hyprland.lua"))
    }
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn erreur(nom: &str, texte: &str) -> String {
    Essai::new(nom, texte).charger().unwrap_err().to_string()
}

fn texte(texte: &str) -> Valeur {
    Valeur::Texte(texte.into())
}

#[test]
fn chaque_appel_est_note() {
    let configuration = charger(&corpus()).unwrap();
    let env = &configuration.appels[1];
    assert_eq!(env.nom, "hl.env");
    assert_eq!(env.arguments, [texte("XCURSOR_SIZE"), texte("24")]);
    assert_eq!((env.fichier.as_path(), env.ligne), (corpus().as_path(), 6));

    // Un raccourci garde l'action qu'il lance.
    let bind = &configuration.appels[4];
    let focus = configuration.appels[3].clone();
    assert_eq!(focus.nom, "hl.dsp.focus");
    assert_eq!(
        bind.arguments,
        [texte("SUPER + 1"), Valeur::Appel(Box::new(focus))]
    );

    assert!(!format!("{:?}", configuration.appels).contains("après coup"));
    // `fenetre` est absente hors session : le rappel échoue, pas le reste.
    assert_eq!(configuration.erreurs.len(), 1);
    assert!(configuration.erreurs[0].contains("corpus.lua:22:"));
}

#[test]
fn une_faute_donne_le_fichier_et_la_ligne() {
    let message = erreur("faute", "hl.env('A', 'b')\nhl.monitr({})\n");
    assert!(message.contains("hyprland.lua:2:"), "{message}");
    assert!(message.contains("monitr"), "{message}");
    let message = erreur("syntaxe", "local a = 1\nhl.config({\n");
    assert!(message.contains("hyprland.lua:3:"), "{message}");

    let essai = Essai::new("module", "require('regles')\n");
    std::fs::write(essai.0.join("regles.lua"), "\nerror('perdu')\n").unwrap();
    let message = essai.charger().unwrap_err().to_string();
    assert!(message.contains("regles.lua:2: perdu"), "{message}");

    assert!(matches!(
        charger(Path::new("/nulle/part.lua")),
        Err(Erreur::Fichier(..))
    ));
}

#[test]
fn une_configuration_ne_tourne_pas_sans_fin() {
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
                let erreur = Essai::new(nom, texte).charger().unwrap_err();
                let duree = depart.elapsed();
                println!("{nom} : {duree:?}");
                assert!(matches!(erreur, Erreur::Interrompue(_)), "{nom} : {erreur}");
                assert!(duree < Duration::from_secs(5), "{nom} : {duree:?}");
            });
        }
    });
}

/// Le prélude enveloppe les coroutines : elles gardent leur comportement.
#[test]
fn les_coroutines_restent_des_coroutines() {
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
    .charger()
    .unwrap();
    assert_eq!(configuration.appels.len(), 3);
}

#[test]
fn verifier_n_agit_pas() {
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
    let configuration = essai.charger().unwrap();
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

/// luna et le Lua officiel donnent la même chose, sur le corpus et sur la
/// configuration de cette machine s'il y en a une.
#[test]
fn comme_le_lua_officiel() {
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

/// Les listes de réglages et d'événements sont celles de l'Hyprland installé.
#[test]
fn les_listes_suivent_hyprland() {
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
        kinesis_config::evenements().collect::<std::collections::BTreeSet<_>>(),
        liste("HL.EventName")
    );
    assert_eq!(
        kinesis_config::reglages()
            .map(|(cle, _)| cle)
            .collect::<std::collections::BTreeSet<_>>(),
        liste("HL.ConfigKey")
    );
}
