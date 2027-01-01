//! What Kinesis tells of itself to whoever talks Hyprland: `hl.get_*` in the
//! configuration, and `hyprctl` outside. Both read the same records.

use kinesis_config::{Appel, Valeur};
use kinesis_core::tuiles::Rangement;
use kinesis_core::{Etat, Fenetre as Numero};
use smithay::input::keyboard::Layout;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point};

use crate::etat::Kinesis;
use crate::fenetres::{Suivie, fullscreen_level};
use crate::hl::{Cible, Lieu, ModeEcran, RegleMoniteur};
use crate::regles::{Motif, NOMMES};
use crate::sortie::Sortie;
use kinesis_core::Venue;

/// A shown window.
pub struct FicheFenetre {
    pub adresse: String,
    pub classe: String,
    pub titre: String,
    pub initiale: (String, String),
    pub ecran: FicheEcran,
    /// The rank of the monitor that shows its screen.
    pub moniteur: usize,
    /// Relative to its screen, like for Hyprland.
    pub place: (i32, i32),
    pub taille: (i32, i32),
    pub active: bool,
    pub visible: bool,
    pub accepte: bool,
    /// No full screen hides it.
    pub dessus: bool,
    pub flotte: bool,
    pub epinglee: bool,
    pub plein: u8,
    pub dit: u8,
    pub etiquettes: Vec<String>,
    /// True when it came through Xwayland.
    pub x11: bool,
    /// The addresses of its group, in tab order; empty, it has none.
    pub groupe: Vec<String>,
    pub pid: i32,
    /// Its rank among the last actives; 0, it is the one.
    pub rang: usize,
    pub identite: String,
}

/// A virtual screen: a workspace, for Hyprland.
#[derive(Clone)]
pub struct FicheEcran {
    /// None, if it only has a name.
    pub numero: Option<u32>,
    pub nom: String,
    /// True for a special workspace: `special:magic`, shown on demand.
    pub special: bool,
    /// The name of the monitor that shows it.
    pub moniteur: String,
    pub actif: bool,
    pub fenetres: usize,
    pub plein: u8,
    /// The address and the title of its last active.
    pub derniere: Option<(String, String)>,
    pub permanent: bool,
    pub rangement: &'static str,
    /// Its rank on its monitor, from 1, when that one counts its screens.
    pub local: Option<u32>,
}

impl FicheEcran {
    /// What designates it: its number, else its name.
    pub fn address(&self) -> String {
        let numero = self.numero.map(|numero| numero.to_string());
        numero.unwrap_or_else(|| self.nom.clone())
    }
}

/// A monitor: an output of Kinesis, and the screen it shows.
pub struct FicheMoniteur {
    pub id: usize,
    pub nom: String,
    /// The special workspace it shows, if any.
    pub special: Option<String>,
    pub description: String,
    pub fabricant: String,
    pub modele: String,
    pub serie: String,
    pub taille: (i32, i32),
    /// In millimeters.
    pub physique: (i32, i32),
    pub cadence: f64,
    /// Its place in the layout.
    pub place: (i32, i32),
    pub echelle: f64,
    pub transform: u32,
    /// Its own screen: the one it shows.
    pub actif: FicheEcran,
    /// The output mirrored, if it shows the same screen as another one.
    pub miroir: String,
    pub focused: bool,
    /// How its screens stand, when it counts its own.
    pub univers: Option<kinesis_core::univers::Univers>,
    /// True when its rule keeps it dark (AFF-2).
    pub desactive: bool,
    /// True while it is put out (`hl.dsp.dpms`).
    pub eteint: bool,
    pub modes: Vec<String>,
    pub nature: &'static str,
}

pub struct FicheClavier {
    pub nom: String,
    pub principal: bool,
}

/// The layouts of the keyboard, and what is locked there.
pub struct FicheDisposition {
    pub rang: u32,
    pub nom: String,
    pub nombre: usize,
    pub majuscules: bool,
    pub chiffres: bool,
}

impl Kinesis {
    /// The program of a window; 0, unknown.
    pub fn pid(&self, suivie: &Suivie) -> i32 {
        let client = suivie.surface().as_deref().and_then(Resource::client);
        let droits = client.and_then(|c| c.get_credentials(&self.affichage).ok());
        droits.map_or(0, |droits| droits.pid)
    }

    pub fn describe_window(&self, suivie: &Suivie) -> Option<FicheFenetre> {
        let place = suivie.place?;
        let (classe, titre) = suivie.names();
        let origine = self.view_frame(suivie).loc + self.aside(suivie.numero);
        let actif = self.monde.active_screen();
        // A pinned one is of its monitor, and of the screen shown there.
        let verre = self.output_of_pinned(suivie.numero);
        let numero = match verre {
            Some(rang) => self.screen_on(rang),
            None => self.monde.screen_of(suivie.numero).unwrap_or(actif),
        };
        let moniteur = verre.unwrap_or_else(|| self.monitor_rank_of(numero));
        // Its workspace: a screen, or the special it stands in.
        let ecran = match self.monde.workspace_of(suivie.numero) {
            Some(Ok(n)) => {
                let place = self.monde.number_of(suivie.numero);
                self.describe_screen(place.unwrap_or(n))
            }
            Some(Err(nom)) => self
                .describe_special(nom.strip_prefix("special:").unwrap_or(&nom))
                .unwrap_or_else(|| self.describe_screen(numero)),
            None => self.describe_screen(verre.map_or(numero, |rang| self.shown_number(rang))),
        };
        let groupe: Vec<String> = self
            .monde
            .groups_of(numero)
            .iter()
            .find(|(_, membres, ..)| membres.contains(&suivie.numero))
            .map(|(_, membres, ..)| membres.iter().map(|m| Cible::address(m.0)).collect())
            .unwrap_or_default();
        let toutes = suivie.etiquettes.union(&suivie.jugement.etiquettes);
        let mut recentes = self.recentes.iter();
        Some(FicheFenetre {
            adresse: Cible::address(suivie.numero.0),
            classe,
            titre,
            initiale: suivie.initiale.clone(),
            ecran,
            moniteur,
            // In the layout of the monitors, like the mouse.
            place: (place.boite.loc - origine + self.sorties[moniteur].place()).into(),
            taille: place.boite.size.into(),
            active: self.monde.active() == Some(suivie.numero),
            // Hyprland says visible the one of a screen we are not looking at.
            visible: !place.cachee && !suivie.jugement.sans_clavier,
            accepte: !suivie.jugement.sans_clavier,
            dessus: !place.cachee,
            flotte: self.is_floating(suivie.numero),
            epinglee: self.monde.is_pinned(suivie.numero),
            plein: fullscreen_level(place.etat),
            dit: suivie.reported(place.etat),
            etiquettes: toutes.cloned().collect(),
            x11: suivie.fenetre.is_x11(),
            groupe,
            pid: self.pid(suivie),
            rang: recentes
                .position(|n| *n == suivie.numero)
                .unwrap_or(self.recentes.len()),
            identite: suivie.identity(),
        })
    }

    /// How far the place of this window is from what its monitor shows. One
    /// that is not there is told where it would be seen from its place, the
    /// way a hidden screen tells its own.
    fn aside(&self, fenetre: Numero) -> Point<i32, Logical> {
        let numero = self.monde.number_of(fenetre);
        let numero = numero.filter(|_| self.monde.special_of(fenetre).is_none());
        let montre =
            |numero: &u32| (0..self.sorties.len()).any(|r| self.shown_number(r) == *numero);
        let numero = numero.filter(|numero| !montre(numero));
        let Some(la) = numero.and_then(|numero| self.monde.place(numero)) else {
            return Point::default();
        };
        let ici = self.drift_on(self.monde.host(numero.unwrap_or_default()));
        Point::<f64, Logical>::from((la.x - ici.x, la.y - ici.y)).to_i32_round()
    }

    pub fn describe_windows(&self) -> impl Iterator<Item = FicheFenetre> {
        self.fenetres.iter().filter_map(|f| self.describe_window(f))
    }

    /// A screen, or a place of the plane without an edge.
    pub fn describe_screen(&self, numero: u32) -> FicheEcran {
        let hote = self.monde.host(numero);
        let ecran = self.monde.screen(hote);
        let plein = ecran
            .and_then(kinesis_core::Ecran::fullscreen)
            .filter(|(fenetre, _)| {
                hote == numero && !self.monde.is_boundless(numero)
                    || self.monde.number_of(*fenetre) == Some(numero)
            });
        let derniere = self.last_window_at(numero);
        let derniere = self.fenetres.iter().find(|f| Some(f.numero) == derniere);
        let permanents = &mut self.configuration.regles.persistent();
        FicheEcran {
            numero: (numero < NOMMES).then_some(numero),
            nom: self
                .screen_name(numero)
                .map_or_else(|| numero.to_string(), str::to_owned),
            special: false,
            moniteur: self.monitor_name_of(hote),
            actif: numero == self.active_number(),
            // A group of five counts for one, the way the layout sees them.
            fenetres: self.occupants_at(numero),
            plein: plein.map_or(0, |(_, comment)| fullscreen_level(Etat::Pleine(comment))),
            derniere: derniere.map(|f| (Cible::address(f.numero.0), f.names().1)),
            // A favorite is a place one goes back to: empty, it stays listed.
            permanent: permanents.any(|lieu| self.find_screen(&lieu) == Some(numero))
                || self.favoris.values().any(|f| f.lieu.numero == numero)
                || self.rank_of(numero).is_some(),
            local: self.rank_of(numero),
            rangement: match self.monde.rules_for(hote).rangement {
                Rangement::Dwindle => "dwindle",
                Rangement::Maitre => "master",
                Rangement::Defilant => "scrolling",
                Rangement::Monocle => "monocle",
                Rangement::Libre => "free",
            },
        }
    }

    /// A special workspace, as Hyprland says it: no number, its name.
    pub fn describe_special(&self, nom: &str) -> Option<FicheEcran> {
        let ecran = self.monde.special(nom)?;
        let numero = self.monde.special_screen(nom)?;
        let derniere = ecran.active();
        let derniere = self.fenetres.iter().find(|f| Some(f.numero) == derniere);
        let montre = self.monde.shown_special(self.monde.active_screen()) == Some(nom);
        Some(FicheEcran {
            numero: None,
            nom: format!("special:{nom}"),
            special: true,
            moniteur: self.monitor_name_of(numero),
            actif: montre,
            fenetres: ecran.occupants(),
            plein: ecran
                .fullscreen()
                .map_or(0, |(_, comment)| fullscreen_level(Etat::Pleine(comment))),
            derniere: derniere.map(|f| (Cible::address(f.numero.0), f.names().1)),
            permanent: false,
            local: None,
            rangement: match self.monde.rules_for(numero).rangement {
                Rangement::Dwindle => "dwindle",
                Rangement::Maitre => "master",
                Rangement::Defilant => "scrolling",
                Rangement::Monocle => "monocle",
                Rangement::Libre => "free",
            },
        })
    }

    /// The screens Hyprland would count, in the order it was born: a screen
    /// that emptied is not counted, but its cell stays; a special workspace
    /// lives until its last window closes, empty and hidden or not.
    pub fn describe_screens(&self) -> impl Iterator<Item = FicheEcran> {
        let venues = self.monde.venues().to_vec();
        // The places of a plane were born with it.
        let venues = venues.into_iter().flat_map(|venue| match &venue {
            Venue::Ecran(numero) => match self.monde.places_of(*numero) {
                // A screen the plane took in is only one of its places.
                Some(_) if self.monde.host(*numero) != *numero => Vec::new(),
                Some(places) => places.map(Venue::Ecran).collect(),
                None => vec![venue],
            },
            Venue::Special(_) => vec![venue],
        });
        venues.filter_map(move |venue| match venue {
            Venue::Ecran(numero) => {
                let fiche = self.describe_screen(numero);
                (fiche.actif || fiche.permanent || fiche.fenetres > 0).then_some(fiche)
            }
            Venue::Special(nom) => self.describe_special(&nom),
        })
    }

    /// Every monitor: an output, with the screen it shows as its own
    /// workspace. After them, the monitors the configuration asks for and
    /// no output carries (AFF-2): the request is stored, and the state says
    /// it — the way Hyprland keeps a monitor its rule disabled in the list.
    pub fn describe_monitors(&self) -> Vec<FicheMoniteur> {
        let mut fiches: Vec<FicheMoniteur> = self
            .sorties
            .iter()
            .enumerate()
            .map(|(id, une)| {
                let mode = une.mode();
                let proprietes = une.poignee.physical_properties();
                let cadence = f64::from(mode.refresh) / 1000.0;
                let (make, model) = (proprietes.make, proprietes.model);
                let place = une.place();
                // The oldest output showing the screen is the original: the
                // others mirror it.
                let originale = self
                    .sorties
                    .iter()
                    .find(|autre| autre.numero == une.numero)
                    .map(Sortie::nom);
                let miroir = if originale.as_deref() == Some(&une.nom()) {
                    "none".into()
                } else {
                    originale.unwrap_or_else(|| "none".into())
                };
                FicheMoniteur {
                    id,
                    nom: une.nom(),
                    special: self
                        .monde
                        .shown_special(une.numero)
                        .map(|nom| format!("special:{nom}")),
                    description: format!("{make} {model} {}", proprietes.serial_number),
                    fabricant: make,
                    modele: model,
                    serie: proprietes.serial_number,
                    taille: mode.size.into(),
                    physique: proprietes.size.into(),
                    cadence,
                    place: (place.x, place.y),
                    echelle: une.echelle(),
                    transform: crate::sortie::write_transform(une.transform()),
                    actif: self.describe_screen(self.shown_number(id)),
                    miroir,
                    univers: self.monde.universe_of(une.numero).map(|(.., u)| u),
                    focused: id == self.focused_output(),
                    desactive: false,
                    eteint: self.is_put_out(&une.nom()),
                    modes: une
                        .poignee
                        .modes()
                        .into_iter()
                        .map(|m| {
                            format!(
                                "{}x{}@{:.2}Hz",
                                m.size.w,
                                m.size.h,
                                f64::from(m.refresh) / 1000.0
                            )
                        })
                        .collect(),
                    nature: self.surface.backend_name(),
                }
            })
            .collect();
        for regle in &self.configuration.moniteurs {
            let porte =
                regle.nom.is_empty() || self.sorties.iter().any(|une| une.nom() == regle.nom);
            if !porte {
                fiches.push(self.fiche_moniteur_de_regle(regle, fiches.len()));
            }
        }
        fiches
    }

    /// The fiche of a monitor the configuration asks for and no output
    /// carries (AFF-2): what its rule says, and nothing where only a screen
    /// could answer.
    fn fiche_moniteur_de_regle(&self, regle: &RegleMoniteur, id: usize) -> FicheMoniteur {
        let ((taille, cadence), modes) = match regle.mode.as_ref().and_then(ModeEcran::fixe) {
            Some(((l, h), cadence)) => (
                ((l, h), cadence),
                vec![format!("{}x{}@{:.2}Hz", l, h, cadence.unwrap_or(60.0))],
            ),
            None => (((0, 0), None), Vec::new()),
        };
        let rangement = match self.monde.rules().rangement {
            Rangement::Dwindle => "dwindle",
            Rangement::Maitre => "master",
            Rangement::Defilant => "scrolling",
            Rangement::Monocle => "monocle",
            Rangement::Libre => "free",
        };
        FicheMoniteur {
            id,
            nom: regle.nom.clone(),
            univers: None,
            special: None,
            description: "configuré par la configuration, écran absent".into(),
            fabricant: "Kinesis".into(),
            modele: "configuré".into(),
            serie: String::new(),
            taille,
            physique: (0, 0),
            cadence: cadence.unwrap_or(0.0),
            place: regle.place.unwrap_or((0, 0)),
            echelle: regle.echelle.flatten().unwrap_or(1.0),
            transform: regle.transform.unwrap_or(0),
            // Its screen: it does not exist yet, and nothing answers for it.
            actif: FicheEcran {
                numero: None,
                nom: String::new(),
                special: false,
                moniteur: regle.nom.clone(),
                actif: false,
                fenetres: 0,
                plein: 0,
                derniere: None,
                permanent: false,
                local: None,
                rangement,
            },
            miroir: regle.miroir.clone().unwrap_or_else(|| "none".into()),
            focused: false,
            desactive: regle.desactive.unwrap_or(false),
            eteint: false,
            modes,
            nature: self.surface.backend_name(),
        }
    }

    /// The mice then the keyboards. In a window, there are only those the
    /// host lends us.
    pub fn describe_devices(&self) -> (Vec<String>, Vec<FicheClavier>) {
        let (claviers, souris): (Vec<_>, Vec<_>) = self
            .peripheriques
            .iter()
            .filter(|p| p.espece != crate::peripheriques::Espece::Tactile)
            .partition(|p| p.espece == crate::peripheriques::Espece::Clavier);
        let noms = |de: Vec<&crate::peripheriques::Branche>, defaut: &str| {
            if de.is_empty() {
                return vec![defaut.to_owned()];
            }
            de.iter().map(|p| p.nom.clone()).collect::<Vec<_>>()
        };
        let claviers = noms(claviers, "wl_keyboard").into_iter().enumerate();
        let claviers = claviers.map(|(rang, nom)| FicheClavier {
            nom,
            principal: rang == 0,
        });
        (noms(souris, "wl_pointer"), claviers.collect())
    }

    pub fn describe_touchscreens(&self) -> Vec<String> {
        let tactiles = self.peripheriques.iter();
        let tactiles = tactiles.filter(|p| p.espece == crate::peripheriques::Espece::Tactile);
        tactiles.map(|p| p.nom.clone()).collect()
    }

    pub fn describe_layout(&mut self) -> FicheDisposition {
        let mut fiche = FicheDisposition {
            rang: 0,
            nom: String::new(),
            nombre: 1,
            majuscules: false,
            chiffres: false,
        };
        if let Some(clavier) = self.siege.get_keyboard() {
            let etat = clavier.modifier_state();
            (fiche.majuscules, fiche.chiffres) = (etat.caps_lock, etat.num_lock);
            clavier.with_xkb_state(self, |contexte| {
                let xkb = contexte.xkb();
                if let Ok(xkb) = xkb.lock() {
                    let Layout(rang) = xkb.active_layout();
                    fiche.rang = rang;
                    fiche.nom = xkb.layout_name(Layout(rang)).to_owned();
                    fiche.nombre = xkb.layouts().count();
                }
            });
        }
        fiche
    }

    /// Answers a question of the configuration about the present state.
    pub fn answer(&mut self, appel: &Appel) -> Option<Valeur> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let decrire = |suivie: Option<&Suivie>| {
            let fiche = suivie.and_then(|suivie| self.describe_window(suivie));
            fiche.map_or(Valeur::Rien, |fiche| self.window_value(&fiche))
        };
        let ecran = |numero: Option<u32>| {
            let present = numero.filter(|numero| self.number_exists(*numero));
            present.map_or(Valeur::Rien, |n| {
                self.screen_value(&self.describe_screen(n))
            })
        };
        // A badly designated screen does not exist.
        let designe =
            |valeur: &Valeur| Lieu::parse(valeur).map_or(None, |lieu| self.find_screen(&lieu));
        let ici = premier == &Valeur::Rien || self.is_our_monitor(premier);
        Some(match appel.nom.as_str() {
            "hl.get_active_window" => decrire(self.active_window()),
            "hl.get_urgent_window" => decrire(self.urgent_window()),
            "hl.get_window" => {
                let cible = Cible::designated(premier).ok();
                decrire(cible.and_then(|cible| self.find_window(&cible)))
            }
            "hl.get_last_window" => {
                let active = self.monde.active();
                let avant = self.recentes.iter().find(|n| Some(**n) != active);
                decrire(self.fenetres.iter().find(|f| Some(&f.numero) == avant))
            }
            "hl.get_windows" => self.select_windows(premier),
            "hl.get_workspace_windows" => {
                self.select_windows(&Valeur::from_fields([("workspace", premier.clone())]))
            }
            "hl.get_active_workspace" if ici => ecran(Some(self.active_number())),
            "hl.get_last_workspace" if ici => {
                ecran(Some(self.precedent).filter(|n| *n != self.active_number()))
            }
            "hl.get_workspace" => match Lieu::parse(premier) {
                // A special workspace answers with its own record.
                Ok(Lieu::Special(nom)) => match self.describe_special(&nom) {
                    Some(fiche) => self.screen_value(&fiche),
                    None => Valeur::Rien,
                },
                _ => ecran(designe(premier)),
            },
            "hl.get_workspaces" => {
                let fiches = self.describe_screens();
                Valeur::list(fiches.map(|fiche| self.screen_value(&fiche)))
            }
            "hl.get_monitor" => match self.designated_monitor(premier) {
                Some(rang) => self.monitor_value(rang),
                None => Valeur::Rien,
            },
            "hl.get_monitor_at" => {
                let x = crate::hl::number(premier.field("x").or(Some(premier)));
                let y = crate::hl::number(premier.field("y").or(appel.arguments.get(1)));
                match x.zip(y).and_then(|(x, y)| self.monitor_at(x, y)) {
                    Some(rang) => self.monitor_value(rang),
                    None => Valeur::Rien,
                }
            }
            "hl.get_active_monitor" | "hl.get_monitor_at_cursor" => self.monitor_value(0),
            "hl.get_monitors" => {
                let fiches = self.describe_monitors();
                Valeur::list((0..fiches.len()).map(|rang| self.monitor_value(rang)))
            }
            "hl.get_active_special_workspace" => {
                let ici = self.monde.active_screen();
                match self.monde.shown_special(ici) {
                    Some(nom) => match self.describe_special(nom) {
                        Some(fiche) => self.screen_value(&fiche),
                        None => Valeur::Rien,
                    },
                    None => Valeur::Rien,
                }
            }
            // Another monitor than ours: nothing of it is seen from here.
            "hl.get_active_workspace" | "hl.get_last_workspace" => Valeur::Rien,
            "hl.get_loaded_plugins" => Valeur::list([]),
            "hl.get_devices" => self.devices_value(),
            "hl.get_cursor_pos" => {
                let souris = self.mouse_in_layout();
                point_value(souris.x, souris.y)
            }
            "hl.get_current_submap" => self.sous_mode.clone().into(),
            _ => return None,
        })
    }

    /// Which of our monitors is designated this way, if any: by rank, by
    /// name, or by its description (`desc:`).
    fn designated_monitor(&self, designe: &Valeur) -> Option<usize> {
        let designe = designe.field("name").unwrap_or(designe);
        let fiches = self.describe_monitors();
        match designe {
            Valeur::Entier(id) => usize::try_from(*id).ok().filter(|id| *id < fiches.len()),
            Valeur::Texte(texte) => {
                if texte.as_str() == "current" {
                    return Some(0);
                }
                fiches.iter().position(|fiche| {
                    fiche.nom == *texte
                        || texte
                            .strip_prefix("desc:")
                            .is_some_and(|d| fiche.description.starts_with(d.trim()))
                })
            }
            _ => None,
        }
    }

    /// Do we designate one of our monitors this way?
    fn is_our_monitor(&self, designe: &Valeur) -> bool {
        self.designated_monitor(designe).is_some()
    }

    /// The monitor that holds this point of the layout, if any.
    fn monitor_at(&self, x: f64, y: f64) -> Option<usize> {
        // The layout stands in logical pixels: the size that counts here is
        // the one of the view, not the one of the panel.
        self.sorties.iter().position(|une| {
            let place = une.place();
            let vue = une.vue();
            f64::from(place.x) <= x
                && x < f64::from(place.x + vue.w)
                && f64::from(place.y) <= y
                && y < f64::from(place.y + vue.h)
        })
    }

    /// `hl.get_windows`: the windows that fulfill all these conditions.
    fn select_windows(&self, filtre: &Valeur) -> Valeur {
        let motif = |nom: &str| {
            filtre
                .field(nom)
                .and_then(Valeur::as_text)
                .map(Motif::parse)
        };
        let (classe, titre, etiquette) = (motif("class"), motif("title"), motif("tag"));
        let logique = |nom: &str| match filtre.field(nom) {
            Some(Valeur::Logique(voulu)) => Some(*voulu),
            _ => None,
        };
        // Badly designated, no window is there.
        let ecran = filtre.field("workspace").map(|lieu| {
            let numero = Lieu::parse(lieu).map_or(None, |lieu| self.find_screen(&lieu));
            numero.map(|numero| self.describe_screen(numero).address())
        });
        let moniteur = filtre
            .field("monitor")
            .and_then(|moniteur| self.designated_monitor(moniteur));
        let ailleurs = filtre
            .field("monitor")
            .is_some_and(|moniteur| self.designated_monitor(moniteur).is_none())
            || logique("mapped") == Some(false);
        let fiches = self.describe_windows().filter(|fiche| {
            !ailleurs
                && classe.as_ref().is_none_or(|m| m.matches(&fiche.classe))
                && titre.as_ref().is_none_or(|m| m.matches(&fiche.titre))
                && etiquette
                    .as_ref()
                    .is_none_or(|m| fiche.etiquettes.iter().any(|mot| m.matches(mot)))
                && logique("floating").is_none_or(|voulu| voulu == fiche.flotte)
                && moniteur.as_ref().is_none_or(|rang| *rang == fiche.moniteur)
                && ecran
                    .as_ref()
                    .is_none_or(|voulu| *voulu == Some(fiche.ecran.address()))
        });
        Valeur::list(fiches.map(|fiche| self.window_value(&fiche)))
    }

    fn window_value(&self, fiche: &FicheFenetre) -> Valeur {
        let paire = |(x, y): (i32, i32)| point_value(x.into(), y.into());
        let rang = i64::try_from(fiche.rang).unwrap_or(i64::MAX);
        let etiquettes = fiche.etiquettes.iter();
        Valeur::from_fields([
            ("address", fiche.adresse.clone().into()),
            ("class", fiche.classe.clone().into()),
            ("title", fiche.titre.clone().into()),
            ("initial_class", fiche.initiale.0.clone().into()),
            ("initial_title", fiche.initiale.1.clone().into()),
            ("at", paire(fiche.place)),
            ("size", paire(fiche.taille)),
            ("active", fiche.active.into()),
            ("floating", fiche.flotte.into()),
            ("pinned", fiche.epinglee.into()),
            ("pin_fullscreened", false.into()),
            ("fullscreen", i64::from(fiche.plein).into()),
            ("fullscreen_client", i64::from(fiche.dit).into()),
            ("fullscreen_handler", "default".into()),
            ("allowed_over_fullscreen", fiche.dessus.into()),
            (
                "tags",
                Valeur::list(etiquettes.map(|mot| mot.clone().into())),
            ),
            (
                "grouped",
                Valeur::list(fiche.groupe.iter().map(|adresse| adresse.clone().into())),
            ),
            ("mapped", true.into()),
            ("hidden", false.into()),
            ("visible", fiche.visible.into()),
            ("accepts_input", fiche.accepte.into()),
            ("xwayland", fiche.x11.into()),
            ("pid", i64::from(fiche.pid).into()),
            ("focus_history_id", rang.into()),
            ("stable_id", fiche.identite.clone().into()),
            ("inhibiting_idle", false.into()),
            ("tearing_hint", false.into()),
            ("content_type", "none".into()),
            ("xdg_tag", "".into()),
            ("xdg_description", "".into()),
            ("workspace", self.screen_value(&fiche.ecran)),
            ("monitor", self.monitor_value(fiche.moniteur)),
        ])
    }

    fn screen_value(&self, fiche: &FicheEcran) -> Valeur {
        let nombre = i64::try_from(fiche.fenetres).unwrap_or(i64::MAX);
        let numero = fiche.numero.map_or(Valeur::Rien, |n| i64::from(n).into());
        let moniteur = fiche.numero.map_or(Valeur::Rien, |n| {
            self.monitor_value(self.monitor_rank_of(n))
        });
        let urgent = self.fenetres.iter().any(|suivie| {
            let ecran = self.monde.screen_of(suivie.numero);
            suivie.reperes.urgente.is_some() && fiche.numero.is_some_and(|n| ecran == Some(n))
        });
        let mut description = Valeur::from_fields([
            ("id", numero),
            ("name", fiche.nom.clone().into()),
            ("addressable_name", fiche.address().into()),
            ("active", fiche.actif.into()),
            ("visible", fiche.actif.into()),
            ("special", fiche.special.into()),
            ("windows", nombre.into()),
            ("is_empty", (nombre == 0).into()),
            ("is_persistent", fiche.permanent.into()),
            ("has_urgent", urgent.into()),
            ("has_fullscreen", (fiche.plein != 0).into()),
            ("fullscreen_mode", i64::from(fiche.plein).into()),
            ("tiled_layout", fiche.rangement.into()),
            ("monitor", moniteur),
        ]);
        if let Valeur::Table(champs) = &mut description {
            champs.retain(|(_, valeur)| *valeur != Valeur::Rien);
        }
        description
    }

    fn monitor_value(&self, rang: usize) -> Valeur {
        let fiches = self.describe_monitors();
        let Some(fiche) = fiches.get(rang) else {
            return Valeur::Rien;
        };
        let (l, h) = fiche.taille;
        Valeur::from_fields([
            ("id", i64::try_from(fiche.id).unwrap_or(0).into()),
            ("name", fiche.nom.clone().into()),
            ("description", fiche.description.clone().into()),
            ("serial", fiche.serie.clone().into()),
            ("x", i64::from(fiche.place.0).into()),
            ("y", i64::from(fiche.place.1).into()),
            (
                "position",
                point_value(f64::from(fiche.place.0), f64::from(fiche.place.1)),
            ),
            ("width", i64::from(l).into()),
            ("height", i64::from(h).into()),
            ("size", point_value(l.into(), h.into())),
            ("physical_width", i64::from(fiche.physique.0).into()),
            ("physical_height", i64::from(fiche.physique.1).into()),
            ("scale", fiche.echelle.into()),
            ("refresh_rate", fiche.cadence.into()),
            ("transform", i64::from(fiche.transform).into()),
            ("focused", fiche.focused.into()),
            ("enabled", true.into()),
            ("dpms_status", (!fiche.eteint).into()),
            ("vrr_active", false.into()),
            ("is_mirror", false.into()),
        ])
    }

    fn devices_value(&mut self) -> Valeur {
        let (souris, claviers) = self.describe_devices();
        let disposition = self.describe_layout();
        let reglee = self.value_of("input.kb_layout");
        let souris = souris
            .into_iter()
            .map(|nom| Valeur::from_fields([("type", "pointer".into()), ("name", nom.into())]));
        let claviers = claviers.into_iter().map(|clavier| {
            Valeur::from_fields([
                ("type", "keyboard".into()),
                ("name", clavier.nom.into()),
                ("main", clavier.principal.into()),
                ("layout", reglee.clone().unwrap_or(Valeur::Rien)),
                ("active_keymap", disposition.nom.clone().into()),
                ("active_layout_index", i64::from(disposition.rang).into()),
                ("caps_lock", disposition.majuscules.into()),
                ("num_lock", disposition.chiffres.into()),
            ])
        });
        Valeur::list(souris.chain(claviers))
    }
}

fn point_value(x: f64, y: f64) -> Valeur {
    // A whole number stays a whole number: "800", not "800.0".
    #[allow(clippy::cast_possible_truncation)]
    let nombre = |n: f64| {
        if n.fract() == 0.0 {
            Valeur::Entier(n as i64)
        } else {
            n.into()
        }
    };
    Valeur::from_fields([("x", nombre(x)), ("y", nombre(y))])
}
