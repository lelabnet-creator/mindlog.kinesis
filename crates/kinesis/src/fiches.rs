//! Ce que Kinesis dit de lui-même à qui parle Hyprland : `hl.get_*` dans la
//! configuration, et `hyprctl` au dehors. Les deux lisent les mêmes fiches.

use kinesis_config::{Appel, Valeur};
use kinesis_core::Etat;
use kinesis_core::tuiles::Rangement;
use smithay::input::keyboard::Layout;
use smithay::reexports::wayland_server::Resource;

use crate::etat::Kinesis;
use crate::fenetres::{Suivie, plein};
use crate::hl::{Cible, Lieu};
use crate::regles::{Motif, NOMMES};

/// Une fenêtre affichée.
pub struct FicheFenetre {
    pub adresse: String,
    pub classe: String,
    pub titre: String,
    pub initiale: (String, String),
    pub ecran: FicheEcran,
    /// Relative à son écran, comme pour Hyprland.
    pub place: (i32, i32),
    pub taille: (i32, i32),
    pub active: bool,
    pub visible: bool,
    pub accepte: bool,
    /// Aucun plein écran ne la cache.
    pub dessus: bool,
    pub flotte: bool,
    pub epinglee: bool,
    pub plein: u8,
    pub dit: u8,
    pub etiquettes: Vec<String>,
    pub pid: i32,
    /// Son rang parmi les dernières actives ; 0, elle l'est.
    pub rang: usize,
    pub identite: String,
}

/// Un écran virtuel : un espace de travail, pour Hyprland.
#[derive(Clone)]
pub struct FicheEcran {
    /// Aucun, s'il n'a qu'un nom.
    pub numero: Option<u32>,
    pub nom: String,
    pub actif: bool,
    pub fenetres: usize,
    pub plein: u8,
    /// L'adresse et le titre de sa dernière active.
    pub derniere: Option<(String, String)>,
    pub permanent: bool,
    pub rangement: &'static str,
}

impl FicheEcran {
    /// Ce qui le désigne : son numéro, sinon son nom.
    pub fn adresse(&self) -> String {
        let numero = self.numero.map(|numero| numero.to_string());
        numero.unwrap_or_else(|| self.nom.clone())
    }
}

pub struct FicheMoniteur {
    pub nom: String,
    pub description: String,
    pub fabricant: String,
    pub modele: String,
    pub serie: String,
    pub taille: (i32, i32),
    /// En millimètres.
    pub physique: (i32, i32),
    pub cadence: f64,
    pub echelle: f64,
    pub modes: Vec<String>,
    pub nature: &'static str,
}

pub struct FicheClavier {
    pub nom: String,
    pub principal: bool,
}

/// Les dispositions du clavier, et ce qui y est verrouillé.
pub struct FicheDisposition {
    pub rang: u32,
    pub nom: String,
    pub nombre: usize,
    pub majuscules: bool,
    pub chiffres: bool,
}

impl Kinesis {
    /// Le programme d'une fenêtre ; 0, inconnu.
    pub fn pid(&self, suivie: &Suivie) -> i32 {
        let client = suivie.surface().and_then(Resource::client);
        let droits = client.and_then(|c| c.get_credentials(&self.affichage).ok());
        droits.map_or(0, |droits| droits.pid)
    }

    pub fn ficher(&self, suivie: &Suivie) -> Option<FicheFenetre> {
        let place = suivie.place?;
        let (classe, titre) = suivie.noms();
        let origine = self.cadre_de(suivie).loc;
        let actif = self.monde.actif();
        let numero = self.monde.ou(suivie.numero).unwrap_or(actif);
        let toutes = suivie.etiquettes.union(&suivie.jugement.etiquettes);
        let mut recentes = self.recentes.iter();
        Some(FicheFenetre {
            adresse: Cible::adresse(suivie.numero.0),
            classe,
            titre,
            initiale: suivie.initiale.clone(),
            ecran: self.ficher_un_ecran(numero),
            place: (place.boite.loc - origine).into(),
            taille: place.boite.size.into(),
            active: self.monde.active() == Some(suivie.numero),
            // Hyprland dit visible celle d'un écran qu'on ne regarde pas.
            visible: !place.cachee && !suivie.jugement.sans_clavier,
            accepte: !suivie.jugement.sans_clavier,
            dessus: !place.cachee,
            flotte: self.flotte(suivie.numero),
            epinglee: place.epinglee,
            plein: plein(place.etat),
            dit: suivie.dit(place.etat),
            etiquettes: toutes.cloned().collect(),
            pid: self.pid(suivie),
            rang: recentes
                .position(|n| *n == suivie.numero)
                .unwrap_or(self.recentes.len()),
            identite: suivie.identite(),
        })
    }

    pub fn ficher_les_fenetres(&self) -> impl Iterator<Item = FicheFenetre> {
        self.fenetres.iter().filter_map(|f| self.ficher(f))
    }

    pub fn ficher_un_ecran(&self, numero: u32) -> FicheEcran {
        let dedans = |f: &&Suivie| self.monde.ou(f.numero) == Some(numero);
        let ecran = self.monde.ecran(numero);
        let derniere = ecran.and_then(kinesis_core::Ecran::active);
        let derniere = self.fenetres.iter().find(|f| Some(f.numero) == derniere);
        let permanents = &mut self.configuration.regles.permanents();
        FicheEcran {
            numero: (numero < NOMMES).then_some(numero),
            nom: self
                .nom_d_ecran(numero)
                .map_or_else(|| numero.to_string(), str::to_owned),
            actif: numero == self.monde.actif(),
            fenetres: self.fenetres.iter().filter(dedans).count(),
            plein: ecran
                .and_then(kinesis_core::Ecran::pleine)
                .map_or(0, |(_, comment)| plein(Etat::Pleine(comment))),
            derniere: derniere.map(|f| (Cible::adresse(f.numero.0), f.noms().1)),
            permanent: permanents.any(|lieu| self.trouver_un_ecran(&lieu) == Some(numero)),
            rangement: match self.monde.regles_de(numero).rangement {
                Rangement::Dwindle => "dwindle",
                Rangement::Maitre => "master",
            },
        }
    }

    /// Les écrans qu'Hyprland compterait. Kinesis garde aussi la case de ceux
    /// qu'on a vidés, mais une barre n'a pas à les montrer.
    pub fn ficher_les_ecrans(&self) -> impl Iterator<Item = FicheEcran> {
        let ecrans = self.monde.ecrans().map(|(numero, ..)| numero);
        ecrans
            .map(|numero| self.ficher_un_ecran(numero))
            .filter(|fiche| fiche.actif || fiche.permanent || fiche.fenetres > 0)
    }

    pub fn ficher_le_moniteur(&self) -> FicheMoniteur {
        let mode = self.sortie.current_mode();
        let proprietes = self.sortie.physical_properties();
        let cadence = |mode: smithay::output::Mode| f64::from(mode.refresh) / 1000.0;
        let (make, model) = (proprietes.make, proprietes.model);
        let modes = self.sortie.modes().into_iter();
        FicheMoniteur {
            nom: self.sortie.name(),
            description: format!("{make} {model} {}", proprietes.serial_number),
            fabricant: make,
            modele: model,
            serie: proprietes.serial_number,
            taille: mode.map_or((0, 0), |mode| mode.size.into()),
            physique: proprietes.size.into(),
            cadence: mode.map_or(0.0, cadence),
            echelle: self.echelle(),
            modes: modes
                .map(|m| format!("{}x{}@{:.2}Hz", m.size.w, m.size.h, cadence(m)))
                .collect(),
            nature: self.surface.nature(),
        }
    }

    /// Les souris puis les claviers. Dans une fenêtre, il n'y a que ceux que
    /// l'hôte nous prête.
    pub fn ficher_les_peripheriques(&self) -> (Vec<String>, Vec<FicheClavier>) {
        let (claviers, souris): (Vec<_>, Vec<_>) =
            self.peripheriques.iter().partition(|p| p.clavier);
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

    pub fn ficher_la_disposition(&mut self) -> FicheDisposition {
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

    /// Répond à une question de la configuration sur l'état présent.
    pub fn interroger(&mut self, appel: &Appel) -> Option<Valeur> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        let decrire = |suivie: Option<&Suivie>| {
            let fiche = suivie.and_then(|suivie| self.ficher(suivie));
            fiche.map_or(Valeur::Rien, |fiche| self.decrire(&fiche))
        };
        let ecran = |numero: Option<u32>| {
            let present = numero.filter(|numero| self.monde.ecran(*numero).is_some());
            present.map_or(Valeur::Rien, |n| {
                self.decrire_un_ecran(&self.ficher_un_ecran(n))
            })
        };
        // Un écran mal désigné n'existe pas.
        let designe =
            |valeur: &Valeur| Lieu::lire(valeur).map_or(None, |lieu| self.trouver_un_ecran(&lieu));
        let ici = premier == &Valeur::Rien || self.est_le_moniteur(premier);
        Some(match appel.nom.as_str() {
            "hl.get_active_window" => decrire(self.active()),
            "hl.get_window" => {
                let cible = Cible::designee(premier).ok();
                decrire(cible.and_then(|cible| self.trouver_une_fenetre(&cible)))
            }
            "hl.get_last_window" => {
                let active = self.monde.active();
                let avant = self.recentes.iter().find(|n| Some(**n) != active);
                decrire(self.fenetres.iter().find(|f| Some(&f.numero) == avant))
            }
            "hl.get_windows" => self.choisir(premier),
            "hl.get_workspace_windows" => {
                self.choisir(&Valeur::champs([("workspace", premier.clone())]))
            }
            "hl.get_active_workspace" if ici => ecran(Some(self.monde.actif())),
            "hl.get_last_workspace" if ici => {
                ecran(Some(self.precedent).filter(|n| *n != self.monde.actif()))
            }
            "hl.get_workspace" => ecran(designe(premier)),
            "hl.get_workspaces" => {
                let fiches = self.ficher_les_ecrans();
                Valeur::suite(fiches.map(|fiche| self.decrire_un_ecran(&fiche)))
            }
            "hl.get_monitor" if self.est_le_moniteur(premier) => self.decrire_le_moniteur(),
            "hl.get_monitor_at" => {
                let x = crate::hl::nombre(premier.champ("x").or(Some(premier)));
                let y = crate::hl::nombre(premier.champ("y").or(appel.arguments.get(1)));
                let (l, h) = self.taille_vue().into();
                match x.zip(y) {
                    Some((x, y))
                        if (0.0..f64::from(l)).contains(&x) && (0.0..f64::from(h)).contains(&y) =>
                    {
                        self.decrire_le_moniteur()
                    }
                    _ => Valeur::Rien,
                }
            }
            "hl.get_active_monitor" | "hl.get_monitor_at_cursor" => self.decrire_le_moniteur(),
            "hl.get_monitors" => Valeur::suite([self.decrire_le_moniteur()]),
            // Ni tiroir (FEN-3), ni fenêtre urgente (PRO-1), ni autre moniteur.
            "hl.get_active_special_workspace"
            | "hl.get_urgent_window"
            | "hl.get_active_workspace"
            | "hl.get_last_workspace"
            | "hl.get_monitor" => Valeur::Rien,
            "hl.get_loaded_plugins" => Valeur::suite([]),
            "hl.get_devices" => self.decrire_les_peripheriques(),
            "hl.get_cursor_pos" => {
                let souris = self.souris_ou_milieu();
                point(souris.x, souris.y)
            }
            "hl.get_current_submap" => self.sous_mode.clone().into(),
            _ => return None,
        })
    }

    /// Désigne-t-on ainsi notre moniteur, le seul pour l'instant ?
    fn est_le_moniteur(&self, designe: &Valeur) -> bool {
        let designe = designe.champ("name").unwrap_or(designe);
        match designe {
            Valeur::Entier(0) => true,
            Valeur::Texte(texte) => {
                let nom = self.sortie.name();
                let decrit = texte.strip_prefix("desc:");
                matches!(texte.as_str(), "current" | "0")
                    || *texte == nom
                    || decrit.is_some_and(|d| {
                        let description = self.ficher_le_moniteur().description;
                        description.starts_with(d.trim())
                    })
            }
            _ => false,
        }
    }

    /// `hl.get_windows` : les fenêtres qui remplissent toutes ces conditions.
    fn choisir(&self, filtre: &Valeur) -> Valeur {
        let motif = |nom: &str| filtre.champ(nom).and_then(Valeur::texte).map(Motif::lire);
        let (classe, titre, etiquette) = (motif("class"), motif("title"), motif("tag"));
        let logique = |nom: &str| match filtre.champ(nom) {
            Some(Valeur::Logique(voulu)) => Some(*voulu),
            _ => None,
        };
        // Mal désigné, aucune fenêtre n'y est.
        let ecran = filtre.champ("workspace").map(|lieu| {
            let numero = Lieu::lire(lieu).map_or(None, |lieu| self.trouver_un_ecran(&lieu));
            numero.map(|numero| self.ficher_un_ecran(numero).adresse())
        });
        let ailleurs = filtre
            .champ("monitor")
            .is_some_and(|moniteur| !self.est_le_moniteur(moniteur))
            || logique("mapped") == Some(false);
        let fiches = self.ficher_les_fenetres().filter(|fiche| {
            !ailleurs
                && classe.as_ref().is_none_or(|m| m.convient(&fiche.classe))
                && titre.as_ref().is_none_or(|m| m.convient(&fiche.titre))
                && etiquette
                    .as_ref()
                    .is_none_or(|m| fiche.etiquettes.iter().any(|mot| m.convient(mot)))
                && logique("floating").is_none_or(|voulu| voulu == fiche.flotte)
                && ecran
                    .as_ref()
                    .is_none_or(|voulu| *voulu == Some(fiche.ecran.adresse()))
        });
        Valeur::suite(fiches.map(|fiche| self.decrire(&fiche)))
    }

    fn decrire(&self, fiche: &FicheFenetre) -> Valeur {
        let paire = |(x, y): (i32, i32)| point(x.into(), y.into());
        let rang = i64::try_from(fiche.rang).unwrap_or(i64::MAX);
        let etiquettes = fiche.etiquettes.iter();
        Valeur::champs([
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
                Valeur::suite(etiquettes.map(|mot| mot.clone().into())),
            ),
            ("mapped", true.into()),
            ("hidden", false.into()),
            ("visible", fiche.visible.into()),
            ("accepts_input", fiche.accepte.into()),
            ("xwayland", false.into()),
            ("pid", i64::from(fiche.pid).into()),
            ("focus_history_id", rang.into()),
            ("stable_id", fiche.identite.clone().into()),
            ("inhibiting_idle", false.into()),
            ("tearing_hint", false.into()),
            ("content_type", "none".into()),
            ("xdg_tag", "".into()),
            ("xdg_description", "".into()),
            ("workspace", self.decrire_un_ecran(&fiche.ecran)),
            ("monitor", self.decrire_le_moniteur()),
        ])
    }

    fn decrire_un_ecran(&self, fiche: &FicheEcran) -> Valeur {
        let nombre = i64::try_from(fiche.fenetres).unwrap_or(i64::MAX);
        let numero = fiche.numero.map_or(Valeur::Rien, |n| i64::from(n).into());
        let mut description = Valeur::champs([
            ("id", numero),
            ("name", fiche.nom.clone().into()),
            ("addressable_name", fiche.adresse().into()),
            ("active", fiche.actif.into()),
            ("visible", fiche.actif.into()),
            ("special", false.into()),
            ("windows", nombre.into()),
            ("is_empty", (nombre == 0).into()),
            ("is_persistent", fiche.permanent.into()),
            ("has_urgent", false.into()),
            ("has_fullscreen", (fiche.plein != 0).into()),
            ("fullscreen_mode", i64::from(fiche.plein).into()),
            ("tiled_layout", fiche.rangement.into()),
            ("monitor", self.decrire_le_moniteur()),
        ]);
        if let Valeur::Table(champs) = &mut description {
            champs.retain(|(_, valeur)| *valeur != Valeur::Rien);
        }
        description
    }

    fn decrire_le_moniteur(&self) -> Valeur {
        let fiche = self.ficher_le_moniteur();
        let (l, h) = fiche.taille;
        Valeur::champs([
            ("id", 0.into()),
            ("name", fiche.nom.into()),
            ("description", fiche.description.into()),
            ("serial", fiche.serie.into()),
            ("x", 0.into()),
            ("y", 0.into()),
            ("position", point(0.0, 0.0)),
            ("width", i64::from(l).into()),
            ("height", i64::from(h).into()),
            ("size", point(l.into(), h.into())),
            ("physical_width", i64::from(fiche.physique.0).into()),
            ("physical_height", i64::from(fiche.physique.1).into()),
            ("scale", fiche.echelle.into()),
            ("refresh_rate", fiche.cadence.into()),
            ("transform", 0.into()),
            ("focused", true.into()),
            ("enabled", true.into()),
            ("dpms_status", true.into()),
            ("vrr_active", false.into()),
            ("is_mirror", false.into()),
        ])
    }

    fn decrire_les_peripheriques(&mut self) -> Valeur {
        let (souris, claviers) = self.ficher_les_peripheriques();
        let disposition = self.ficher_la_disposition();
        let reglee = self.valeur_de("input.kb_layout");
        let souris = souris
            .into_iter()
            .map(|nom| Valeur::champs([("type", "pointer".into()), ("name", nom.into())]));
        let claviers = claviers.into_iter().map(|clavier| {
            Valeur::champs([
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
        Valeur::suite(souris.chain(claviers))
    }
}

fn point(x: f64, y: f64) -> Valeur {
    // Un entier reste un entier : « 800 », pas « 800.0 ».
    #[allow(clippy::cast_possible_truncation)]
    let nombre = |n: f64| {
        if n.fract() == 0.0 {
            Valeur::Entier(n as i64)
        } else {
            n.into()
        }
    };
    Valeur::champs([("x", nombre(x)), ("y", nombre(y))])
}
