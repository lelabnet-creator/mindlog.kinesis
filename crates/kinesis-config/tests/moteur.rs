//! Le moteur vivant : ses fonctions restent, et l'hôte répond sur-le-champ.

use std::path::PathBuf;
use std::time::Instant;

use kinesis_config::{Appel, Erreur, Hote, Moteur, Pouvoir, Valeur};

/// Un hôte qui a une fenêtre active, et sait la changer.
#[derive(Default)]
struct Bureau {
    active: i64,
    appels: Vec<Appel>,
}

impl Bureau {
    fn noms(&self) -> Vec<&str> {
        self.appels.iter().map(|a| a.nom.as_str()).collect()
    }

    /// La fonction donnée au `rang`ième `hl.bind`.
    fn raccourci(&self, rang: usize) -> u64 {
        let mut binds = self.appels.iter().filter(|a| a.nom == "hl.bind");
        match binds.nth(rang).unwrap().arguments[1] {
            Valeur::Fonction(numero) => numero,
            ref autre => panic!("fonction attendue, reçu {autre:?}"),
        }
    }
}

impl Hote for Bureau {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        self.appels.push(appel.clone());
        match (appel.nom.as_str(), &appel.arguments[..]) {
            ("hl.get_active_window", _) => {
                let titre = format!("fenêtre {}", self.active);
                Ok(Valeur::champs([
                    ("title", titre.into()),
                    ("size", Valeur::suite([800.into(), 600.into()])),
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

    fn charger(&mut self) -> Result<(), Erreur> {
        let fichier = self.dossier.join("kinesis.lua");
        self.moteur.charger(&fichier, &mut self.bureau)
    }

    fn jouer(&mut self, rang: usize, arguments: &[Valeur]) -> Result<Valeur, Erreur> {
        let fonction = self.bureau.raccourci(rang);
        self.moteur.rappeler(fonction, arguments, &mut self.bureau)
    }
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dossier);
    }
}

#[test]
fn un_raccourci_voit_l_effet_de_ce_qu_il_vient_de_faire() {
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
    essai.charger().unwrap();
    let plus = |de: i64| [Valeur::champs([("de", de.into())])];
    let attendu = |avant: &str, apres: &str, fois: i64| {
        Valeur::suite([avant.into(), apres.into(), 802.into(), fois.into()])
    };
    assert_eq!(
        essai.jouer(0, &plus(2)).unwrap(),
        attendu("fenêtre 0", "fenêtre 1", 2)
    );
    assert_eq!(
        essai.jouer(0, &plus(3)).unwrap(),
        attendu("fenêtre 1", "fenêtre 2", 5)
    );
    assert_eq!(essai.bureau.appels[0].ligne, 2);
}

#[test]
fn un_refus_de_l_hote_dit_ou() {
    let mut essai = Essai::new("refus", "\nhl.env('INTERDIT', '1')\nhl.env('A', '1')");
    let erreur = essai.charger().unwrap_err().to_string();
    assert!(
        erreur.ends_with("kinesis.lua:2: variable refusée"),
        "{erreur}"
    );
    assert_eq!(essai.bureau.appels.len(), 1);
}

#[test]
fn un_sous_mode_contient_ses_raccourcis() {
    let mut essai = Essai::new(
        "sousmode",
        "hl.define_submap('taille', function() hl.bind('H', hl.dsp.no_op()) end)
        hl.bind('J', function() hl.dispatch(function() hl.env('B', '1') end) end)",
    );
    essai.charger().unwrap();
    assert_eq!(
        essai.bureau.noms(),
        [
            "hl.define_submap",
            "hl.dsp.no_op",
            "hl.bind",
            "hl.define_submap:fin",
            "hl.bind"
        ]
    );
    essai.jouer(1, &[]).unwrap();
    assert_eq!(essai.bureau.noms()[5..], ["hl.env"]);
}

#[test]
fn un_rappel_sans_fin_n_empeche_pas_les_suivants() {
    let mut essai = Essai::new(
        "sansfin",
        "hl.bind('A', function() while true do pcall(function() while true do end end) end end)
        hl.bind('B', function() local n = 0 for i = 1, 200000 do n = n + i end return n end)",
    );
    essai.charger().unwrap();
    assert!(matches!(
        essai.jouer(0, &[]).unwrap_err(),
        Erreur::Interrompue
    ));
    let depart = Instant::now();
    assert_eq!(essai.jouer(1, &[]).unwrap(), Valeur::Entier(20_000_100_000));
    println!("après une interruption : {:?}", depart.elapsed());
    assert!(depart.elapsed().as_millis() < 500);
}

#[test]
fn ni_arret_du_compositeur_ni_fuite() {
    let mut essai = Essai::new(
        "fuite",
        "hl.bind('A', function(t) hl.timer(function() return t end, { timeout = 1 }) return t end)
        assert(not pcall(os.exit, 0))",
    );
    essai.charger().unwrap();
    let gros = [Valeur::suite((0..200).map(|n| format!("texte {n}").into()))];
    let depart = Instant::now();
    for _ in 0..3000 {
        assert_eq!(essai.jouer(0, &gros).unwrap(), gros[0]);
        let minuterie = essai.bureau.appels.pop().unwrap();
        let Valeur::Fonction(numero) = minuterie.arguments[0] else {
            panic!("{minuterie:?}");
        };
        essai.moteur.oublier(numero);
    }
    let memoire = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: usize = memoire.split(' ').nth(1).unwrap().parse().unwrap();
    println!("3000 rappels : {:?}, {} Mo", depart.elapsed(), pages / 256);
    assert!(pages / 256 < 120, "{} Mo", pages / 256);
}

#[test]
fn les_fichiers_lus_sont_connus_meme_fautifs() {
    let mut essai = Essai::new("fichiers", "require('regles') dofile('/nulle/part.lua')");
    std::fs::write(essai.dossier.join("regles.lua"), "require('fautif')").unwrap();
    std::fs::write(essai.dossier.join("fautif.lua"), "ceci n'est pas du Lua").unwrap();
    assert!(essai.charger().is_err());
    let noms: Vec<_> = essai
        .moteur
        .fichiers()
        .into_iter()
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(noms, ["regles.lua", "fautif.lua"]);
}
