//! Le rangement de Kinesis contre celui d'Hyprland : des gestes tirés au sort,
//! joués par les deux, comparés après chacun.
//!
//! `KINESIS_TIRAGES=20` en joue davantage ; `KINESIS_GRAINE=7` rejoue celui-là.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use kinesis_banc::{Action, Oracle};
use kinesis_core::tuiles::{
    Cote, Orientation, Rangement, Regles, StatutNouvelle, VoisinageNouvelle,
};
use kinesis_core::{Ecran, Etat, Fenetre, Marges, Plein, Point, Rect, Sens};

use crate::banc::Banc;

const ECRAN: Rect = Rect::new(0.0, 0.0, 1280.0, 800.0);
/// La taille que demande une fenêtre d'essai.
const TAILLE: (f64, f64) = (400.0, 300.0);
const GESTES: usize = 30;
/// Combien d'Hyprland tournent en même temps, par rangement.
const ENSEMBLE: usize = 3;

/// Un tirage qu'une graine suffit à rejouer.
pub struct Hasard(u64);

impl Hasard {
    pub fn new(graine: u64) -> Self {
        Self(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn sous(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }

    pub fn parmi<T: Copy>(&mut self, choix: &[T]) -> T {
        choix[self.sous(choix.len() as u64) as usize]
    }
}

const SENS: [(Sens, &str); 4] = [
    (Sens::Gauche, "left"),
    (Sens::Droite, "right"),
    (Sens::Haut, "up"),
    (Sens::Bas, "down"),
];

/// Des réglages tirés au sort, et le même Lua pour Hyprland.
fn reglages(rangement: Rangement, hasard: &mut Hasard) -> (Regles, String) {
    let entre = hasard.parmi(&[0, 5, 8]);
    let autour = hasard.parmi(&[0, 20, 13]);
    let bordure = hasard.parmi(&[0, 1, 3]);
    let mut regles = Regles {
        rangement,
        bordure: f64::from(bordure),
        entre: f64::from(entre).into(),
        autour: f64::from(autour).into(),
        ..Regles::default()
    };
    let general = format!("gaps_in = {entre}, gaps_out = {autour}, border_size = {bordure}");
    let mut une_fois_sur = |n: u64| hasard.sous(n) == 0;
    let lua = match rangement {
        Rangement::Dwindle => {
            let d = &mut regles.dwindle;
            d.garder_sens = une_fois_sur(2);
            d.partage_fin = une_fois_sur(5);
            d.redimension_fine = !une_fois_sur(3);
            d.direction_durable = une_fois_sur(5);
            d.part_a_la_nouvelle = une_fois_sur(3);
            let cote = hasard.sous(3);
            d.cote = [Cote::Souris, Cote::Avant, Cote::Apres][cote as usize];
            d.forme = hasard.parmi(&[1.0, 1.5]);
            d.part = hasard.parmi(&[1.0, 1.25]);
            format!(
                "layout = \"dwindle\" }}, dwindle = {{ preserve_split = {}, smart_split = {}, \
                 smart_resizing = {}, permanent_direction_override = {}, split_bias = {}, \
                 force_split = {cote}, split_width_multiplier = {}, default_split_ratio = {}",
                d.garder_sens,
                d.partage_fin,
                d.redimension_fine,
                d.direction_durable,
                u8::from(d.part_a_la_nouvelle),
                d.forme,
                d.part
            )
        }
        Rangement::Maitre => {
            let m = &mut regles.maitre;
            m.redimension_fine = !une_fois_sur(3);
            m.en_tete = une_fois_sur(3);
            m.petites_parts = une_fois_sur(3);
            m.garder_place = une_fois_sur(3);
            m.activer_maitre = une_fois_sur(4);
            let nouvelle = hasard.parmi(&["slave", "slave", "master", "inherit"]);
            m.nouvelle = match nouvelle {
                "slave" => StatutNouvelle::Pile,
                "master" => StatutNouvelle::Maitresse,
                _ => StatutNouvelle::Heritee,
            };
            let pres = hasard.parmi(&["none", "before", "after"]);
            m.pres_de_l_active = match pres {
                "none" => VoisinageNouvelle::Aucun,
                "before" => VoisinageNouvelle::Avant,
                _ => VoisinageNouvelle::Apres,
            };
            let orientation = hasard.parmi(&["left", "right", "top", "bottom", "center"]);
            m.orientation = Orientation::lire(orientation).unwrap();
            let defaut = hasard.parmi(&["left", "right", "top", "bottom"]);
            m.a_defaut_de_centre = Orientation::lire(defaut).unwrap();
            m.pile_pour_centrer = hasard.sous(4) as usize;
            m.part = hasard.parmi(&[0.55, 0.4]);
            format!(
                "layout = \"master\" }}, master = {{ smart_resizing = {}, new_on_top = {}, \
                 allow_small_split = {}, always_keep_position = {}, focus_master_on_close = {}, \
                 new_status = \"{nouvelle}\", new_on_active = \"{pres}\", orientation = \"{orientation}\", \
                 center_master_fallback = \"{defaut}\", slave_count_for_center_master = {}, mfact = {}",
                m.redimension_fine,
                m.en_tete,
                m.petites_parts,
                m.garder_place,
                m.activer_maitre,
                m.pile_pour_centrer,
                m.part
            )
        }
    };
    (
        regles,
        format!("hl.config({{ general = {{ {general}, {lua} }} }})"),
    )
}

struct Duel {
    oracle: Oracle,
    ecran: Ecran,
    regles: Regles,
    noms: BTreeMap<String, Fenetre>,
    prochain: u64,
    souris: Point,
    /// Tire aussi au sort les états : flottante, plein écran, maximisée.
    etats: bool,
    journal: Vec<String>,
}

impl Duel {
    /// Hyprland ne dit de la souris que des pixels entiers, mais la pose au
    /// demi-pixel, au milieu de la fenêtre active : c'est lui qu'on retrouve.
    fn suivre_la_souris(&mut self) {
        let dite = self.oracle.json("cursorpos").unwrap();
        let (x, y) = (dite["x"].as_f64().unwrap(), dite["y"].as_f64().unwrap());
        let dit = |point: &Point| (point.x.floor(), point.y.floor()) == (x, y);
        if dit(&self.souris) {
            return;
        }
        let active = self.ecran.active();
        let poses = self.ecran.poses(&self.regles);
        let active = poses.iter().find(|pose| Some(pose.fenetre) == active);
        self.souris = active
            .map(|pose| pose.boite.milieu())
            .filter(dit)
            .unwrap_or(Point { x, y });
    }

    fn jouer(&mut self, hasard: &mut Hasard) {
        self.suivre_la_souris();
        let souris = self.souris;
        let (sens, direction) = hasard.parmi(&SENS);
        let nombre = self.noms.len();
        let regles = self.regles.clone();
        let faire = |texte: String| Action::Faire(texte);
        let tirage = if nombre < 2 { 0 } else { hasard.sous(100) };
        let tirage = if self.etats && tirage >= 70 {
            tirage + 100
        } else {
            tirage
        };
        // Sous un plein écran, Hyprland garde les anciennes tuiles et s'en sert
        // pour placer la suivante ; Kinesis les tient à jour. On en sort donc
        // avant de changer les tuiles.
        let tirage = match self.ecran.pleine() {
            Some((_, Plein::Entier)) if tirage < 180 => 180,
            Some((_, Plein::Maximise)) if tirage < 180 => 185,
            _ => tirage,
        };
        let action = match tirage {
            0..25 if nombre < 7 => {
                self.prochain += 1;
                let nom = format!("f{}", self.prochain);
                let fenetre = Fenetre(self.prochain);
                self.ecran.ouvrir(fenetre, souris, &regles);
                self.noms.insert(nom.clone(), fenetre);
                if self.etats {
                    Action::OuvrirFixe(nom)
                } else {
                    Action::Ouvrir(nom)
                }
            }
            0..33 => {
                let rang = hasard.sous(nombre as u64) as usize;
                let (nom, fenetre) = self.noms.iter().nth(rang).unwrap();
                let (nom, fenetre) = (nom.clone(), *fenetre);
                self.noms.remove(&nom);
                self.ecran.fermer(fenetre, &regles);
                Action::Fermer(nom)
            }
            33..50 => {
                let voisine = self.ecran.voisine(sens);
                // Sans écran voisin, Kinesis fait le tour, comme Hyprland.
                if let Some(voisine) = voisine.or_else(|| self.ecran.de_l_autre_bord(sens)) {
                    self.ecran.activer(voisine);
                }
                faire(format!("hl.dsp.focus({{ direction = \"{direction}\" }})"))
            }
            50..62 => {
                self.ecran.deplacer(sens, &regles);
                faire(format!(
                    "hl.dsp.window.move({{ direction = \"{direction}\" }})"
                ))
            }
            62..70 => {
                self.ecran.echanger(sens, &regles);
                faire(format!(
                    "hl.dsp.window.swap({{ direction = \"{direction}\" }})"
                ))
            }
            70..84 => {
                let dx = hasard.sous(300) as i32 - 150;
                let dy = hasard.sous(300) as i32 - 150;
                self.ecran
                    .redimensionner((f64::from(dx), f64::from(dy)), None, &regles);
                faire(format!(
                    "hl.dsp.window.resize({{ relative = true, x = {dx}, y = {dy} }})"
                ))
            }
            170..180 => {
                self.ecran.flotter(TAILLE, souris, &regles);
                faire("hl.dsp.window.float({ action = \"toggle\" })".into())
            }
            180..185 => {
                self.ecran.remplir(Plein::Entier);
                faire("hl.dsp.window.fullscreen()".into())
            }
            185..190 => {
                self.ecran.remplir(Plein::Maximise);
                faire("hl.dsp.window.fullscreen({ mode = \"maximized\" })".into())
            }
            190..193 => {
                self.ecran.centrer();
                faire("hl.dsp.window.center()".into())
            }
            193..200 => {
                let dx = hasard.sous(100) as i32 - 50;
                self.ecran
                    .redimensionner((f64::from(dx), 40.0), None, &regles);
                faire(format!(
                    "hl.dsp.window.resize({{ relative = true, x = {dx}, y = 40 }})"
                ))
            }
            _ => {
                let messages: &[&str] = match regles.rangement {
                    Rangement::Dwindle => &[
                        "togglesplit",
                        "swapsplit",
                        "rotatesplit",
                        "rotatesplit 180",
                        "rotatesplit -90",
                        "movetoroot",
                        "movetoroot active unstable",
                        "splitratio 0.2",
                        "splitratio -0.3",
                        "splitratio 1.4 exact",
                        "preselect l",
                        "preselect u",
                    ],
                    Rangement::Maitre => &[
                        "swapwithmaster",
                        "swapwithmaster master",
                        "swapwithmaster child",
                        "focusmaster",
                        "cyclenext",
                        "cycleprev noloop",
                        "swapnext",
                        "swapprev",
                        "addmaster",
                        "removemaster",
                        "orientationnext",
                        "orientationprev",
                        "orientationcenter",
                        "mfact 0.1",
                        "mfact exact 0.4",
                        "rollnext",
                        "rollprev",
                    ],
                };
                let message = hasard.parmi(messages);
                // Un refus ne change rien, ici comme dans Hyprland.
                let _ = self.ecran.message(message, &regles);
                faire(format!("hl.dsp.layout(\"{message}\")"))
            }
        };
        let ligne = format!("{action:?} (souris {}, {})", souris.x, souris.y);
        let etape = self.oracle.jouer(&ligne, &action).unwrap();
        self.journal.push(format!("{ligne} → {}", etape.reponse));
        self.comparer();
    }

    fn comparer(&self) {
        let vues = self.oracle.json("clients").unwrap();
        let active = self.oracle.json("activewindow").unwrap();
        let mut ecarts = Vec::new();
        for vue in vues.as_array().unwrap() {
            let nom = vue["class"].as_str().unwrap();
            let nombre = |champ: &str, i: usize| vue[champ][i].as_f64().unwrap();
            let vue = Rect::new(
                nombre("at", 0),
                nombre("at", 1),
                // Trop à l'étroit, Hyprland rend des tailles négatives.
                nombre("size", 0).max(0.0),
                nombre("size", 1).max(0.0),
            );
            let poses = self.ecran.poses(&self.regles);
            let pose = poses.iter().find(|pose| pose.fenetre == self.noms[nom]);
            let pose = pose.expect("une fenêtre manque");
            // Hyprland ne range pas ce que cache un plein écran.
            if pose.cachee {
                continue;
            }
            // Le milieu d'une tuile, d'où part une flottante, tombe parfois sur
            // un demi-pixel : le calcul en simple précision l'y pousse.
            let tolerance = f64::from(u8::from(pose.etat != Etat::Rangee));
            let b = pose.boite;
            let proche = [b.x - vue.x, b.y - vue.y, b.l - vue.l, b.h - vue.h]
                .iter()
                .all(|ecart| ecart.abs() <= tolerance);
            if !proche {
                ecarts.push(format!("{nom} : Hyprland {vue:?}, Kinesis {b:?}"));
            }
        }
        let la_bas = active["class"].as_str();
        let ici = self.ecran.active();
        let ici = self.noms.iter().find(|(_, f)| Some(**f) == ici);
        if la_bas != ici.map(|(nom, _)| nom.as_str()) {
            ecarts.push(format!("active : Hyprland {la_bas:?}, Kinesis {ici:?}"));
        }
        assert!(
            ecarts.is_empty(),
            "après\n{}\n{}",
            self.journal.join("\n"),
            ecarts.join("\n")
        );
    }
}

fn duel(rangement: Rangement, etats: bool, graine: u64) {
    let mut hasard = Hasard::new(graine);
    let (regles, lua) = reglages(rangement, &mut hasard);
    let banc = Banc::new();
    let hote = banc.dossier.join("wayland-1");
    let oracle = Oracle::lancer(&hote, &banc.dossier.join("oracle"), &lua).unwrap();
    let mut duel = Duel {
        oracle,
        ecran: Ecran::new(ECRAN, Marges::default(), &regles),
        regles,
        noms: BTreeMap::new(),
        prochain: 0,
        souris: Point::default(),
        etats,
        journal: vec![format!("graine {graine} : {lua}")],
    };
    for _ in 0..GESTES {
        duel.jouer(&mut hasard);
    }
}

/// Joue un duel pour chaque graine, ou celui que l'environnement demande.
pub fn tirages(nombre: u64, duel: impl Fn(u64) + Sync + std::panic::RefUnwindSafe) {
    if !Oracle::disponible() {
        eprintln!("Hyprland ou bwrap absent : rien à comparer");
        return;
    }
    let lire = |nom: &str| std::env::var(nom).ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(graine) = lire("KINESIS_GRAINE") {
        return duel(graine);
    }
    let nombre = lire("KINESIS_TIRAGES").unwrap_or(nombre);
    // Pas plus de quelques Hyprland à la fois : la machine sert à autre chose.
    let graines = AtomicU64::new(1);
    let echecs: usize = std::thread::scope(|fils| {
        let suite = || {
            let prochaine = || graines.fetch_add(1, Ordering::Relaxed);
            std::iter::repeat_with(prochaine)
                .take_while(|graine| *graine <= nombre)
                .filter(|graine| std::panic::catch_unwind(|| duel(*graine)).is_err())
                .count()
        };
        let suites: Vec<_> = (0..ENSEMBLE).map(|_| fils.spawn(suite)).collect();
        suites.into_iter().map(|suite| suite.join().unwrap()).sum()
    });
    assert_eq!(echecs, 0, "duels perdus");
}

#[test]
fn dwindle_contre_hyprland() {
    tirages(3, |graine| duel(Rangement::Dwindle, false, graine));
}

#[test]
fn maitre_contre_hyprland() {
    tirages(3, |graine| duel(Rangement::Maitre, false, graine));
}

#[test]
fn etats_contre_hyprland() {
    tirages(3, |graine| duel(Rangement::Dwindle, true, graine));
}
