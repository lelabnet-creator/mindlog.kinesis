//! Les dispositions de clavier, compilées par `kbvm` puis mises à plat.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::sync::Arc;

use kbvm::builder::Redirect;
use kbvm::xkb::diagnostic::{Diagnostic, DiagnosticHandler, DiagnosticKind};
use kbvm::xkb::keymap::{Action as ActionXkb, GroupChange, IndicatorMatcher};
use kbvm::xkb::rmlvo::Group;
use kbvm::xkb::{self, Keymap as DispositionXkb};
use xkeysym::{KeyCode, Keysym};

use crate::xkb as api;

/// Les huit modificateurs réels, dans l'ordre de leurs bits.
const MODIFICATEURS: [&str; 8] = [
    "Shift", "Lock", "Control", "Mod1", "Mod2", "Mod3", "Mod4", "Mod5",
];

/// Une disposition plus lourde n'est pas une disposition.
const POIDS_MAXIMAL: usize = 16 << 20;

/// D'où viennent les dispositions : dossiers et variables d'environnement.
#[derive(Clone)]
pub struct Context(Arc<xkb::Context>);

impl Context {
    #[must_use]
    pub fn new(options: api::ContextFlags) -> Self {
        let mut contexte = xkb::Context::builder();
        contexte.enable_default_includes(options & api::CONTEXT_NO_DEFAULT_INCLUDES == 0);
        if options & api::CONTEXT_NO_ENVIRONMENT_NAMES != 0 {
            contexte.enable_environment(false);
        }
        Self(Arc::new(contexte.build()))
    }

    /// Une adresse qui distingue ce contexte d'un autre, pour les journaux.
    #[must_use]
    pub fn get_raw_ptr(&self) -> *const () {
        Arc::as_ptr(&self.0).cast()
    }
}

/// Retient si un fichier demandé manque : `kbvm` compile alors une disposition
/// vide, là où l'on veut un refus.
#[derive(Default)]
struct Erreurs(bool);

impl DiagnosticHandler for &mut Erreurs {
    fn handle(&mut self, message: Diagnostic) {
        self.0 |= matches!(message.kind(), DiagnosticKind::FileNotFound);
    }
}

/// Une disposition compilée.
#[derive(Clone)]
pub struct Keymap(pub(crate) Arc<Disposition>);

pub(crate) struct Disposition {
    touches: HashMap<u32, Touche>,
    /// Chaque voyant et sa condition.
    pub(crate) voyants: Vec<(String, IndicatorMatcher)>,
    noms: Vec<String>,
    texte: String,
}

pub(crate) struct Touche {
    repete: bool,
    redirection: Redirect,
    pub(crate) groupes: Vec<Groupe>,
}

#[derive(Default)]
pub(crate) struct Groupe {
    /// Les modificateurs que ce groupe regarde.
    masque: u32,
    entrees: Vec<Entree>,
    pub(crate) niveaux: Vec<Niveau>,
    /// Les niveaux du type, y compris ceux sans symbole.
    combien: usize,
}

struct Entree {
    masque: u32,
    preserves: u32,
    niveau: usize,
}

#[derive(Default)]
pub(crate) struct Niveau {
    pub(crate) symboles: Box<[Keysym]>,
    /// Les mêmes, quand Verr. Maj. s'applique.
    pub(crate) majuscules: Box<[Keysym]>,
    pub(crate) actions: Vec<Action>,
}

/// Ce que fait une touche à l'état du clavier.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Maintien {
        mods: u32,
        libere: bool,
    },
    Loquet {
        mods: u32,
        libere: bool,
        verrou: bool,
    },
    Verrou {
        mods: u32,
        pose: bool,
        retire: bool,
    },
    GroupeMaintien {
        groupe: Changement,
        libere: bool,
    },
    GroupeLoquet {
        groupe: Changement,
        libere: bool,
        verrou: bool,
    },
    GroupeVerrou {
        groupe: Changement,
    },
    /// Sans effet ici, mais met fin à un loquet.
    Autre,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Changement {
    Absolu(i32),
    Relatif(i32),
}

impl Changement {
    /// Le groupe obtenu en partant de `depuis`.
    pub(crate) fn depuis(self, depuis: i32) -> i32 {
        match self {
            Self::Absolu(groupe) => groupe,
            Self::Relatif(ecart) => depuis.wrapping_add(ecart),
        }
    }
}

impl Keymap {
    /// Compile la disposition nommée. Un nom vide prend la valeur par défaut.
    pub fn new_from_names<S: Borrow<str> + ?Sized>(
        contexte: &Context,
        regles: &S,
        modele: &S,
        disposition: &S,
        variante: &S,
        options: Option<String>,
        _: api::KeymapCompileFlags,
    ) -> Option<Self> {
        fn donne(texte: &str) -> Option<&str> {
            Some(texte).filter(|texte| !texte.is_empty())
        }
        let groupes: Option<Vec<_>> = donne(disposition.borrow())
            .map(|noms| Group::from_layouts_and_variants(noms, variante.borrow()).collect());
        let options: Option<Vec<_>> = options
            .as_deref()
            .map(|noms| noms.split(',').filter(|nom| !nom.is_empty()).collect());
        let mut erreurs = Erreurs::default();
        let etendue = contexte.0.expand_names(
            &mut erreurs,
            donne(regles.borrow()),
            donne(modele.borrow()),
            groupes.as_deref(),
            options.as_deref(),
        );
        let source = etendue.format().to_string();
        let compilee = contexte
            .0
            .keymap_from_bytes(&mut erreurs, None, &source)
            .ok()?;
        if erreurs.0 {
            return None;
        }
        // `kbvm` laisse sans bit les modificateurs virtuels qu'aucune touche ne
        // lie, comme celui d'Arrêt défil : ils n'auraient aucun effet. On leur
        // en donne un et on recompile, comme le fait `libxkbcommon`.
        let bits = bits_manquants(&compilee);
        if bits.is_empty() {
            return Some(Self::aplatir(&compilee));
        }
        let source = source
            .replacen("xkb_types {", &format!("xkb_types {{ {bits}"), 1)
            .replacen("xkb_compat {", &format!("xkb_compat {{ {bits}"), 1)
            .replacen(
                "xkb_compatibility {",
                &format!("xkb_compatibility {{ {bits}"),
                1,
            );
        let compilee = contexte
            .0
            .keymap_from_bytes(&mut erreurs, None, source)
            .unwrap_or(compilee);
        Some(Self::aplatir(&compilee))
    }

    #[must_use]
    pub fn new_from_string(
        contexte: &Context,
        texte: String,
        format: api::KeymapFormat,
        _: api::KeymapCompileFlags,
    ) -> Option<Self> {
        if format != api::KEYMAP_FORMAT_TEXT_V1 {
            return None;
        }
        let texte = texte.trim_end_matches('\0');
        let compilee = contexte
            .0
            .keymap_from_bytes(&mut Erreurs::default(), None, texte)
            .ok()?;
        Some(Self::aplatir(&compilee))
    }

    /// Lit la disposition envoyée par un client.
    ///
    /// # Safety
    ///
    /// Aucune condition : le fichier est lu, pas projeté en mémoire. La
    /// signature est celle de la crate d'origine.
    #[allow(unsafe_code)]
    pub unsafe fn new_from_fd(
        contexte: &Context,
        fichier: OwnedFd,
        poids: usize,
        format: api::KeymapFormat,
        options: api::KeymapCompileFlags,
    ) -> std::io::Result<Option<Self>> {
        if poids > POIDS_MAXIMAL {
            return Ok(None);
        }
        let mut contenu = vec![0; poids];
        // Sans déplacer la position, que le client partage.
        File::from(fichier).read_exact_at(&mut contenu, 0)?;
        Ok(String::from_utf8(contenu)
            .ok()
            .and_then(|texte| Self::new_from_string(contexte, texte, format, options)))
    }

    fn aplatir(compilee: &DispositionXkb) -> Self {
        let texte = compilee.format().to_string();
        let touches: HashMap<_, _> = compilee
            .keys()
            .map(|touche| {
                // Un groupe vide au milieu des autres reprend le premier.
                let premier = touche.groups().next().flatten();
                let groupes = touche
                    .groups()
                    .map(|groupe| Groupe::aplatir(groupe.or(premier)))
                    .collect();
                let redirection = touche.redirect();
                (
                    touche.keycode().to_x11(),
                    Touche {
                        repete: touche.repeats(),
                        redirection,
                        groupes,
                    },
                )
            })
            .collect();
        let combien = touches.values().map(|t: &Touche| t.groupes.len()).max();
        Self(Arc::new(Disposition {
            noms: noms_des_groupes(&texte, combien.unwrap_or(0)),
            touches,
            voyants: compilee
                .indicators()
                .map(|v| (v.name().to_owned(), v.matcher()))
                .collect(),
            texte,
        }))
    }

    /// Une adresse qui distingue cette disposition d'une autre, pour les journaux.
    #[must_use]
    pub fn get_raw_ptr(&self) -> *const () {
        Arc::as_ptr(&self.0).cast()
    }

    #[must_use]
    pub fn get_as_string(&self, _: api::KeymapFormat) -> String {
        self.0.texte.clone()
    }

    #[must_use]
    pub fn mod_get_index<S: Borrow<str> + ?Sized>(&self, nom: &S) -> api::ModIndex {
        rang(MODIFICATEURS.iter().position(|m| *m == nom.borrow()))
    }

    pub fn layouts(&self) -> impl Iterator<Item = &str> {
        self.0.noms.iter().map(String::as_str)
    }

    #[must_use]
    pub fn num_layouts(&self) -> api::LayoutIndex {
        rang(Some(self.0.noms.len()))
    }

    #[must_use]
    pub fn layout_get_name(&self, groupe: api::LayoutIndex) -> &str {
        self.0.noms.get(groupe as usize).map_or("", String::as_str)
    }

    #[must_use]
    pub fn led_get_index<S: Borrow<str> + ?Sized>(&self, nom: &S) -> api::LedIndex {
        rang(self.0.voyants.iter().position(|(v, _)| v == nom.borrow()))
    }

    #[must_use]
    pub fn min_keycode(&self) -> KeyCode {
        KeyCode::new(self.0.touches.keys().min().copied().unwrap_or(u32::MAX))
    }

    #[must_use]
    pub fn max_keycode(&self) -> KeyCode {
        KeyCode::new(self.0.touches.keys().max().copied().unwrap_or(0))
    }

    /// Vrai si la touche se répète tant qu'elle est enfoncée.
    #[must_use]
    pub fn key_repeats(&self, touche: KeyCode) -> bool {
        self.0
            .touche(touche.raw())
            .is_some_and(|touche| touche.repete)
    }

    #[must_use]
    pub fn num_levels_for_key(&self, touche: KeyCode, groupe: api::LayoutIndex) -> api::LevelIndex {
        let groupe = self.0.touche(touche.raw()).and_then(|touche| {
            let groupe = touche.groupe(i64::from(groupe))?;
            Some(&touche.groupes[groupe])
        });
        groupe.map_or(0, |groupe| rang(Some(groupe.combien)))
    }

    #[must_use]
    pub fn key_get_syms_by_level(
        &self,
        touche: KeyCode,
        groupe: api::LayoutIndex,
        niveau: api::LevelIndex,
    ) -> &[Keysym] {
        let Some(touche) = self.0.touche(touche.raw()) else {
            return &[];
        };
        touche
            .groupe(i64::from(groupe))
            .and_then(|groupe| touche.groupes[groupe].niveaux.get(niveau as usize))
            .map_or(&[], |niveau| &niveau.symboles)
    }
}

/// Déclare un bit libre pour chaque modificateur virtuel qui n'en a pas.
fn bits_manquants(compilee: &DispositionXkb) -> String {
    let pris = compilee
        .virtual_modifiers()
        .fold(0xff, |pris, modificateur| pris | modificateur.mask().0);
    let mut libres = (8..32)
        .map(|rang| 1_u32 << rang)
        .filter(|bit| pris & bit == 0);
    compilee
        .virtual_modifiers()
        .filter(|modificateur| modificateur.mask().0 == 0)
        .filter_map(|modificateur| {
            let bit = libres.next()?;
            Some(format!(
                "virtual_modifiers {} = {bit:#x}; ",
                modificateur.name()
            ))
        })
        .collect()
}

/// Un rang au format de l'API, qui dit « absent » par la plus grande valeur.
pub(crate) fn rang(rang: Option<usize>) -> u32 {
    rang.and_then(|rang| u32::try_from(rang).ok())
        .unwrap_or(u32::MAX)
}

/// `kbvm` ne donne les noms des groupes que dans le texte de la disposition.
fn noms_des_groupes(texte: &str, combien: usize) -> Vec<String> {
    let mut noms = vec![String::new(); combien];
    for ligne in texte.lines() {
        let nom = ligne
            .trim()
            .strip_prefix("name[Group")
            .and_then(|reste| reste.split_once("] = \""))
            .and_then(|(rang, nom)| Some((rang.parse::<usize>().ok()?, nom.strip_suffix("\";")?)));
        if let Some((rang, nom)) = nom
            && let Some(place) = rang.checked_sub(1).and_then(|rang| noms.get_mut(rang))
        {
            nom.clone_into(place);
        }
    }
    noms
}

impl Disposition {
    pub(crate) fn touche(&self, code: u32) -> Option<&Touche> {
        self.touches.get(&code)
    }

    pub(crate) fn groupes(&self) -> usize {
        self.noms.len()
    }
}

impl Touche {
    /// Le groupe de cette touche pour un groupe du clavier : une touche peut
    /// en avoir moins que les autres.
    pub(crate) fn groupe(&self, groupe: i64) -> Option<usize> {
        let combien = self.groupes.len();
        let dernier = i64::try_from(combien)
            .ok()?
            .checked_sub(1)
            .filter(|d| *d >= 0)?;
        let choisi = match self.redirection {
            _ if (0..=dernier).contains(&groupe) => groupe,
            Redirect::Clamp => groupe.clamp(0, dernier),
            Redirect::Fixed(fixe) if fixe < combien => return Some(fixe),
            Redirect::Fixed(_) => 0,
            _ => groupe.rem_euclid(dernier + 1),
        };
        usize::try_from(choisi).ok()
    }
}

impl Groupe {
    fn aplatir(groupe: Option<&xkb::keymap::KeyGroup>) -> Self {
        let Some(groupe) = groupe else {
            return Self::default();
        };
        // Un symbole au-delà des niveaux du type est inatteignable.
        let dernier = groupe.ty().mappings().map(|entree| entree.level()).max();
        let combien = dernier.unwrap_or(0) + 1;
        Self {
            combien,
            masque: groupe.ty().mask().0,
            entrees: groupe
                .ty()
                .mappings()
                .map(|entree| Entree {
                    masque: entree.mask().0,
                    preserves: entree.preserved().0,
                    niveau: entree.level(),
                })
                .collect(),
            niveaux: groupe
                .levels()
                .take(combien)
                .map(|niveau| {
                    let symboles = niveau.symbols().iter();
                    Niveau {
                        symboles: symboles.clone().map(|s| Keysym::new(s.0)).collect(),
                        majuscules: symboles.map(|s| Keysym::new(s.to_uppercase().0)).collect(),
                        actions: niveau.actions().iter().map(Action::depuis).collect(),
                    }
                })
                .collect(),
        }
    }

    fn entree(&self, mods: u32) -> Option<&Entree> {
        let actifs = mods & self.masque;
        self.entrees.iter().find(|entree| entree.masque == actifs)
    }

    pub(crate) fn niveau(&self, mods: u32) -> Option<&Niveau> {
        let niveau = self.entree(mods).map_or(0, |entree| entree.niveau);
        self.niveaux.get(niveau)
    }

    /// Les modificateurs qui ont déjà servi à choisir le niveau.
    pub(crate) fn consommes(&self, mods: u32) -> u32 {
        self.masque & !self.entree(mods).map_or(0, |entree| entree.preserves)
    }
}

impl Action {
    fn depuis(action: &ActionXkb) -> Self {
        match action {
            ActionXkb::ModsSet(a) => Self::Maintien {
                mods: a.mask().0,
                libere: a.clear_locks(),
            },
            ActionXkb::ModsLatch(a) => Self::Loquet {
                mods: a.mask().0,
                libere: a.clear_locks(),
                verrou: a.latch_to_lock(),
            },
            ActionXkb::ModsLock(a) => Self::Verrou {
                mods: a.mask().0,
                pose: a.lock(),
                retire: a.unlock(),
            },
            ActionXkb::GroupSet(a) => Self::GroupeMaintien {
                groupe: Changement::du(a.group()),
                libere: a.clear_locks(),
            },
            ActionXkb::GroupLatch(a) => Self::GroupeLoquet {
                groupe: Changement::du(a.group()),
                libere: a.clear_locks(),
                verrou: a.latch_to_lock(),
            },
            ActionXkb::GroupLock(a) => Self::GroupeVerrou {
                groupe: Changement::du(a.group()),
            },
            _ => Self::Autre,
        }
    }
}

impl Changement {
    fn du(changement: GroupChange) -> Self {
        match changement {
            GroupChange::Absolute(groupe) => Self::Absolu(groupe.0.cast_signed()),
            GroupChange::Relative(ecart) => Self::Relatif(ecart.0.cast_signed()),
        }
    }
}
