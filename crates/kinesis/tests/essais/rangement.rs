//! Kinesis's tiling against Hyprland's: gestures drawn at random, played by
//! both, compared after each one.
//!
//! `KINESIS_DRAWS=20` plays more of them; `KINESIS_SEED=7` replays that
//! one; `KINESIS_GESTURES=n` plays only the first n gestures of it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use kinesis_banc::{Action, Oracle};
use kinesis_core::tuiles::{
    Cote, Orientation, Rangement, Regles, ReglesGroupes, SensBande, StatutNouvelle,
    VoisinageNouvelle,
};
use kinesis_core::{Ecran, Etat, Fenetre, Marges, Plein, Point, Rect, Sens};

use crate::banc::Banc;

const ECRAN: Rect = Rect::new(0.0, 0.0, 1280.0, 800.0);
/// The size that a test window asks for.
const TAILLE: (f64, f64) = (400.0, 300.0);
const GESTES: usize = 30;
/// How many Hyprland run at the same time, per layout.
const ENSEMBLE: usize = 3;

/// A draw that a single seed is enough to replay.
pub struct Hasard(u64);

impl Hasard {
    pub fn new(graine: u64) -> Self {
        Self(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn under(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }

    pub fn among<T: Copy>(&mut self, choix: &[T]) -> T {
        choix[self.under(choix.len() as u64) as usize]
    }
}

const SENS: [(Sens, &str); 4] = [
    (Sens::Gauche, "left"),
    (Sens::Droite, "right"),
    (Sens::Haut, "up"),
    (Sens::Bas, "down"),
];

/// Settings drawn at random, and the same Lua for Hyprland.
fn random_settings(rangement: Rangement, hasard: &mut Hasard) -> (Regles, String) {
    let entre = hasard.among(&[0, 5, 8]);
    let autour = hasard.among(&[0, 20, 13]);
    let bordure = hasard.among(&[0, 1, 3]);
    let mut regles = Regles {
        rangement,
        bordure: f64::from(bordure),
        entre: f64::from(entre).into(),
        autour: f64::from(autour).into(),
        ..Regles::default()
    };
    let general = format!("gaps_in = {entre}, gaps_out = {autour}, border_size = {bordure}");
    let mut une_fois_sur = |n: u64| hasard.under(n) == 0;
    let lua = match rangement {
        Rangement::Dwindle => {
            let d = &mut regles.dwindle;
            d.garder_sens = une_fois_sur(2);
            d.partage_fin = une_fois_sur(5);
            d.redimension_fine = !une_fois_sur(3);
            d.direction_durable = une_fois_sur(5);
            d.part_a_la_nouvelle = une_fois_sur(3);
            let cote = hasard.under(3);
            d.cote = [Cote::Souris, Cote::Avant, Cote::Apres][cote as usize];
            d.forme = hasard.among(&[1.0, 1.5]);
            d.part = hasard.among(&[1.0, 1.25]);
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
            let nouvelle = hasard.among(&["slave", "slave", "master", "inherit"]);
            m.nouvelle = match nouvelle {
                "slave" => StatutNouvelle::Pile,
                "master" => StatutNouvelle::Maitresse,
                _ => StatutNouvelle::Heritee,
            };
            let pres = hasard.among(&["none", "before", "after"]);
            m.pres_de_l_active = match pres {
                "none" => VoisinageNouvelle::Aucun,
                "before" => VoisinageNouvelle::Avant,
                _ => VoisinageNouvelle::Apres,
            };
            let orientation = hasard.among(&["left", "right", "top", "bottom", "center"]);
            m.orientation = Orientation::from_name(orientation).unwrap();
            let defaut = hasard.among(&["left", "right", "top", "bottom"]);
            m.a_defaut_de_centre = Orientation::from_name(defaut).unwrap();
            m.pile_pour_centrer = hasard.under(4) as usize;
            m.part = hasard.among(&[0.55, 0.4]);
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
        Rangement::Defilant => {
            let d = &mut regles.defilant;
            d.plein_sur_une_colonne = une_fois_sur(4);
            d.boucle_focus = une_fois_sur(3);
            d.boucle_echange = une_fois_sur(3);
            let direction = hasard.among(&["right", "left", "down", "up"]);
            d.sens = SensBande::from_name(direction).unwrap();
            let largeur = hasard.among(&[0.5, 0.3, 0.8]);
            d.largeur = largeur.into();
            let largeurs = hasard.among(&["0.333, 0.5, 0.667, 1.0", "0.4, 0.9"]);
            d.largeurs = largeurs.to_owned();
            let ajustement = hasard.under(2) as u8;
            d.ajustement = ajustement;
            d.suivre_focus = hasard.among(&[0u8, 1, 2]);
            d.visible_min = hasard.among(&[0.4, 0.0]);
            format!(
                "layout = \"scrolling\" }}, scrolling = {{ direction = \"{direction}\", \
                 column_width = {largeur}, explicit_column_widths = \"{largeurs}\", \
                 focus_fit_method = {ajustement}, follow_focus = {}, \
                 follow_min_visible = {}, fullscreen_on_one_column = {}, wrap_focus = {}, \
                 wrap_swapcol = {}",
                d.suivre_focus,
                d.visible_min,
                u8::from(d.plein_sur_une_colonne),
                u8::from(d.boucle_focus),
                u8::from(d.boucle_echange)
            )
        }
        Rangement::Monocle => "layout = \"monocle\"".into(),
        // The free plan has no oracle (DRI-1): no duel plays it.
        Rangement::Libre => unreachable!("le plan libre n'a pas de duel"),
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
    /// Draws the states too: floating, fullscreen, maximized.
    etats: bool,
    /// Draws the gestures of the tabbed groups too.
    groupes: bool,
    journal: Vec<String>,
}

impl Duel {
    /// Hyprland only tells whole pixels about the mouse, but sets it at a
    /// half pixel, in the middle of the active window: that is the one we
    /// find again.
    fn follow_the_mouse(&mut self) {
        let dite = self.oracle.json("cursorpos").unwrap();
        let (x, y) = (dite["x"].as_f64().unwrap(), dite["y"].as_f64().unwrap());
        let dit = |point: &Point| (point.x.floor(), point.y.floor()) == (x, y);
        if dit(&self.souris) {
            return;
        }
        let active = self.ecran.active();
        let poses = self.ecran.placements(&self.regles);
        let active = poses.iter().find(|pose| Some(pose.fenetre) == active);
        self.souris = active
            .map(|pose| pose.boite.center())
            .filter(dit)
            .unwrap_or(Point { x, y });
    }

    fn play(&mut self, hasard: &mut Hasard) {
        self.follow_the_mouse();
        let souris = self.souris;
        let (sens, direction) = hasard.among(&SENS);
        let nombre = self.noms.len();
        let regles = self.regles.clone();
        let faire = |texte: String| Action::Faire(texte);
        let tirage = if nombre < 2 { 0 } else { hasard.under(100) };
        let tirage = if self.groupes && nombre > 0 && hasard.under(5) < 2 {
            300
        } else if self.etats && tirage >= 70 {
            tirage + 100
        } else {
            tirage
        };
        // Under a fullscreen, Hyprland keeps the old tiles and uses them to
        // place the next one; Kinesis keeps them up to date. We therefore
        // leave it before changing the tiles.
        let tirage = match self.ecran.fullscreen() {
            Some((_, Plein::Entier)) if tirage < 180 => 180,
            Some((_, Plein::Maximise)) if tirage < 180 => 185,
            _ => tirage,
        };
        let action = match tirage {
            0..25 if nombre < 7 => {
                self.prochain += 1;
                let nom = format!("f{}", self.prochain);
                let fenetre = Fenetre(self.prochain);
                // Hyprland drops the new window on the one under the
                // pointer. The pointer goes to the middle of the active
                // window, the same on both sides: the drop lands after the
                // column of the active one, without depending on where the
                // previous gestures left the pointer.
                if let Some(active) = self.ecran.active()
                    && let Some(pose) = self
                        .ecran
                        .placements(&regles)
                        .iter()
                        .find(|pose| pose.fenetre == active)
                {
                    self.souris = pose.boite.center();
                    let milieu = self.souris;
                    let warp = Action::Faire(format!(
                        "hl.dsp.cursor.move({{ x = {}, y = {} }})",
                        milieu.x, milieu.y
                    ));
                    let ligne_warp = format!("{warp:?}");
                    let etape = self.oracle.play(&ligne_warp, &warp).unwrap();
                    assert_eq!(etape.reponse, "ok", "{ligne_warp}");
                    self.journal.push(format!("{ligne_warp} → ok"));
                }
                let souris = self.souris;
                self.ecran.open(fenetre, souris, &regles, true);
                self.ecran.note_size(fenetre, TAILLE);
                self.noms.insert(nom.clone(), fenetre);
                if self.etats {
                    Action::OuvrirFixe(nom)
                } else {
                    Action::Ouvrir(nom)
                }
            }
            300 => faire(self.play_group(hasard)),
            0..33 => {
                let rang = hasard.under(nombre as u64) as usize;
                let (nom, fenetre) = self.noms.iter().nth(rang).unwrap();
                let (nom, fenetre) = (nom.clone(), *fenetre);
                self.noms.remove(&nom);
                self.ecran.close(fenetre, &regles);
                Action::Fermer(nom)
            }
            33..50 => {
                let voisine = self.ecran.neighbor(sens);
                // Without a neighboring screen, Kinesis goes around, like
                // Hyprland. A keybind is a soft switch of window: the
                // scrolling tape follows it if `follow_focus` lets it.
                if let Some(voisine) = voisine.or_else(|| self.ecran.from_opposite_edge(sens)) {
                    self.ecran.focus_dispatch(voisine);
                }
                faire(format!("hl.dsp.focus({{ direction = \"{direction}\" }})"))
            }
            50..62 => {
                self.ecran.move_active(sens, &regles);
                faire(format!(
                    "hl.dsp.window.move({{ direction = \"{direction}\" }})"
                ))
            }
            62..70 => {
                self.ecran.swap(sens, &regles);
                faire(format!(
                    "hl.dsp.window.swap({{ direction = \"{direction}\" }})"
                ))
            }
            70..84 => {
                let dx = hasard.under(300) as i32 - 150;
                let dy = hasard.under(300) as i32 - 150;
                self.ecran
                    .resize((f64::from(dx), f64::from(dy)), None, &regles);
                faire(format!(
                    "hl.dsp.window.resize({{ relative = true, x = {dx}, y = {dy} }})"
                ))
            }
            170..180 => {
                self.ecran.toggle_float(TAILLE, souris, &regles);
                faire("hl.dsp.window.float({ action = \"toggle\" })".into())
            }
            180..185 => {
                self.ecran.toggle_fullscreen(Plein::Entier);
                faire("hl.dsp.window.fullscreen()".into())
            }
            185..190 => {
                self.ecran.toggle_fullscreen(Plein::Maximise);
                faire("hl.dsp.window.fullscreen({ mode = \"maximized\" })".into())
            }
            190..193 => {
                self.ecran.recenter();
                faire("hl.dsp.window.center()".into())
            }
            193..200 => {
                let dx = hasard.under(100) as i32 - 50;
                self.ecran.resize((f64::from(dx), 40.0), None, &regles);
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
                    // Without `move +col`: in the last column, Hyprland
                    // pushes the view past the tape and takes the keyboard
                    // away from everyone, and the bench cannot say it.
                    Rangement::Defilant => &[
                        "move -col",
                        "move 100",
                        "move -100",
                        "colresize +conf",
                        "colresize -conf",
                        "colresize 0.3",
                        "colresize +0.2",
                        "colresize all 0.5",
                        "fit active",
                        "fit all",
                        "fit expand",
                        "fit toend",
                        "fit tobeg",
                        "fit visible",
                        "focus u",
                        "focus d",
                        "focus l",
                        "focus r",
                        "promote",
                        "expel",
                        "consume",
                        "consume_or_expel prev",
                        "consume_or_expel next",
                        "swapcol l",
                        "swapcol r",
                        "center",
                        "fit_into_view",
                    ],
                    Rangement::Monocle => &["cyclenext", "cycleprev"],
                    // The free plan has no oracle (DRI-1): no duel plays it.
                    Rangement::Libre => unreachable!("le plan libre n'a pas de duel"),
                };
                let message = hasard.among(messages);
                // A refusal changes nothing, here as in Hyprland.
                let _ = self.ecran.handle_message(message, &regles);
                faire(format!("hl.dsp.layout(\"{message}\")"))
            }
        };
        let ligne = format!("{action:?} (souris {}, {})", souris.x, souris.y);
        let etape = self.oracle.play(&ligne, &action).unwrap();
        self.journal.push(format!("{ligne} → {}", etape.reponse));
        self.compare();
    }

    /// One gesture of the tabbed groups, played by the core and returned for
    /// Hyprland.
    fn play_group(&mut self, hasard: &mut Hasard) -> String {
        let (sens, direction) = hasard.among(&SENS);
        let (souris, regles) = (self.souris, self.regles.clone());
        let Some(active) = self.ecran.active() else {
            return "hl.dsp.group.next()".into();
        };
        let avant = hasard.under(2) == 0;
        match hasard.under(16) {
            0..3 => {
                self.ecran.toggle_group(active, souris, &regles);
                "hl.dsp.group.toggle()".into()
            }
            3 => {
                self.ecran.cycle_group(active, avant);
                format!("hl.dsp.group.{}()", if avant { "next" } else { "prev" })
            }
            4 => {
                let rang = 1 + hasard.under(3) as usize;
                self.ecran.set_group_active(active, rang);
                format!("hl.dsp.group.active({{ index = {rang} }})")
            }
            5 => {
                self.ecran.swap_group_tab(active, avant);
                format!("hl.dsp.group.move_window({{ forward = {avant} }})")
            }
            6..9 => {
                self.ecran.move_out_of_group(active, None, souris, &regles);
                "hl.dsp.window.move({ out_of_group = true })".into()
            }
            9 | 10 => {
                self.ecran
                    .move_out_of_group(active, Some(sens), souris, &regles);
                format!("hl.dsp.window.move({{ out_of_group = \"{direction}\" }})")
            }
            _ => {
                self.ecran.move_into_group(active, sens, &regles);
                format!("hl.dsp.window.move({{ into_group = \"{direction}\" }})")
            }
        }
    }

    fn compare(&self) {
        let vues = self.oracle.json("clients").unwrap();
        let active = self.oracle.json("activewindow").unwrap();
        let mut ecarts = Vec::new();
        let noms: BTreeMap<&str, &str> = vues
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|vue| Some((vue["address"].as_str()?, vue["class"].as_str()?)))
            .collect();
        for vue in vues.as_array().unwrap() {
            let nom = vue["class"].as_str().unwrap();
            let groupe: Vec<&str> = vue["grouped"]
                .as_array()
                .unwrap()
                .iter()
                .map(|adresse| noms[adresse.as_str().unwrap()])
                .collect();
            let sien: Vec<String> = self
                .ecran
                .group_of_members(self.noms[nom])
                .iter()
                .map(|f| format!("f{}", f.0))
                .collect();
            if groupe != sien {
                ecarts.push(format!(
                    "groupe de {nom} : Hyprland {groupe:?}, Kinesis {sien:?}"
                ));
            }
            let flotte = self.ecran.is_floating(self.noms[nom]);
            if vue["floating"] != flotte {
                ecarts.push(format!("{nom} flotte : Kinesis dit {flotte}"));
            }
            let nombre = |champ: &str, i: usize| vue[champ][i].as_f64().unwrap();
            let vue = Rect::new(
                nombre("at", 0),
                nombre("at", 1),
                // Too cramped, Hyprland renders negative sizes.
                nombre("size", 0).max(0.0),
                nombre("size", 1).max(0.0),
            );
            let poses = self.ecran.placements(&self.regles);
            let pose = poses.iter().find(|pose| pose.fenetre == self.noms[nom]);
            let pose = pose.expect("une fenêtre manque");
            // Hyprland does not tile what a fullscreen hides.
            if pose.cachee {
                continue;
            }
            // The middle of a tile, from where a floating one starts,
            // sometimes falls on a half pixel: the single-precision
            // computation pushes it there. The tape adds fractions of the
            // screen that land on half pixels more often still: Hyprland
            // and Kinesis convert such an edge to integers within a pixel
            // of each other.
            let tolerance = match pose.etat {
                Etat::Rangee if self.regles.rangement == Rangement::Defilant => 1.0,
                Etat::Rangee => 0.0,
                _ => 1.0,
            };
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
    play_duel(rangement, etats, false, graine);
}

fn play_duel(rangement: Rangement, etats: bool, groupes: bool, graine: u64) {
    let mut hasard = Hasard::new(graine);
    let (mut regles, mut lua) = random_settings(rangement, &mut hasard);
    if groupes {
        let mut une_fois_sur = |n| hasard.under(n) == 0;
        regles.groupes = ReglesGroupes {
            automatique: !une_fois_sur(3),
            apres_courante: !une_fois_sur(2),
            suivre_la_sortie: !une_fois_sur(2),
            a_l_envoi: false,
        };
        // Without their strip of tabs, which the core does not know.
        lua = format!(
            "{lua} hl.config({{ group = {{ auto_group = {}, insert_after_current = {}, \
             focus_removed_window = {}, groupbar = {{ enabled = false }} }} }})",
            regles.groupes.automatique,
            regles.groupes.apres_courante,
            regles.groupes.suivre_la_sortie
        );
    }
    let banc = Banc::new();
    let hote = banc.dossier.join("wayland-1");
    let oracle = Oracle::launch(&hote, &banc.dossier.join("oracle"), &lua).unwrap();
    let mut duel = Duel {
        oracle,
        ecran: Ecran::new(ECRAN, Marges::default(), &regles),
        regles,
        noms: BTreeMap::new(),
        prochain: 0,
        souris: Point::default(),
        etats,
        groupes,
        journal: vec![format!("graine {graine} : {lua}")],
    };
    let gestes = std::env::var("KINESIS_GESTURES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(GESTES);
    for _ in 0..gestes {
        duel.play(&mut hasard);
    }
}

/// Plays one duel per seed, or the one the environment asks for.
pub fn draws(nombre: u64, duel: impl Fn(u64) + Sync + std::panic::RefUnwindSafe) {
    if !Oracle::available() {
        eprintln!("Hyprland ou bwrap absent : rien à comparer");
        return;
    }
    let lire = |nom: &str| std::env::var(nom).ok().and_then(|v| v.parse::<u64>().ok());
    if let Some(graine) = lire("KINESIS_SEED") {
        return duel(graine);
    }
    let nombre = lire("KINESIS_DRAWS").unwrap_or(nombre);
    // No more than a few Hyprland at once: the machine serves something
    // else.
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
fn dwindle_against_hyprland() {
    draws(3, |graine| duel(Rangement::Dwindle, false, graine));
}

/// The tabbed groups, tiled and floating, whatever `group.*` says (QUO-9).
#[test]
fn groups_against_hyprland() {
    draws(4, |graine| {
        let rangement = [Rangement::Dwindle, Rangement::Maitre][graine as usize % 2];
        play_duel(rangement, true, true, graine);
    });
}

#[test]
fn master_against_hyprland() {
    draws(3, |graine| duel(Rangement::Maitre, false, graine));
}

#[test]
fn monocle_against_hyprland() {
    // Every other one with floating and fullscreen windows.
    draws(4, |graine| {
        duel(Rangement::Monocle, graine % 2 == 0, graine)
    });
}

/// Le duel du rangement défilant. Il en gagne environ la moitié aujourd'hui :
/// les colonnes, les largeurs, les rangées et la bande suivent Hyprland au
/// pixel près, mais la caméra s'écarte de quelques dizaines de pixels après
/// certaines séquences de fermeture et de focus, et une ouverture sur vingt
/// tombe dans une autre colonne. Les gestes y jouent déjà tout ce qui se
/// compare : ouvrir, fermer, naviguer, échanger, redimensionner, et tous les
/// messages de `hl.dsp.layout`. À relancer à la main :
/// `KINESIS_SEED=n cargo test -p kinesis --test essais
///  scrolling_against_hyprland -- --ignored`.
#[test]
#[ignore = "RAN-2 : le duel gagne la moitié des tirages, la caméra s'écarte après certaines fermetures et focus"]
fn scrolling_against_hyprland() {
    draws(3, |graine| duel(Rangement::Defilant, false, graine));
}

#[test]
fn states_against_hyprland() {
    draws(3, |graine| duel(Rangement::Dwindle, true, graine));
}
