//! L'état du clavier : quels modificateurs et quel groupe sont actifs.
//!
//! Les règles sont celles de `libxkbcommon`, que l'essai `oracle` compare
//! touche par touche : un modificateur est maintenu, en loquet (pour la frappe
//! suivante) ou verrouillé.

use std::borrow::Borrow;

use kbvm::{Components, GroupDelta, GroupIndex, ModifierMask};
use xkeysym::{KeyCode, Keysym};

use crate::disposition::{Action, Changement, Disposition, Keymap, Niveau, Touche, rang};
use crate::xkb as api;

const VERR_MAJ: u32 = 1 << 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDirection {
    Up,
    Down,
}

/// L'état du clavier pour une disposition.
pub struct State {
    disposition: Keymap,
    composantes: Composantes,
    /// Combien de touches maintiennent chaque modificateur.
    maintiens: [u32; 32],
    a_poser: u32,
    a_relacher: u32,
    /// Les touches dont l'effet n'est pas terminé.
    filtres: Vec<Filtre>,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Composantes {
    maintenus: u32,
    loquets: u32,
    verrous: u32,
    groupe_maintenu: i32,
    groupe_loquet: i32,
    groupe_verrou: i32,
    /// Le groupe qui en résulte, ramené dans la disposition.
    groupe: u32,
    voyants: u32,
}

impl Composantes {
    fn mods(&self) -> u32 {
        self.maintenus | self.loquets | self.verrous
    }
}

struct Filtre {
    touche: u32,
    appuis: u32,
    action: Action,
    memoire: Memoire,
}

/// Ce qu'un filtre doit savoir pour défaire son effet.
#[derive(Clone, Copy, PartialEq)]
enum Memoire {
    Rien,
    /// Les modificateurs déjà verrouillés à l'appui.
    Verrous(u32),
    /// Le groupe maintenu avant l'appui.
    Groupe(i32),
    Loquet {
        phase: Phase,
        /// L'écart de groupe, nul pour un modificateur.
        ecart: i32,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Appuye,
    /// Une autre touche a été frappée : au relâchement, pas de loquet.
    Rompu,
    /// Relâché : attend la frappe suivante.
    Arme,
}

/// Ce que devient un filtre après une touche.
struct Suite {
    garde: bool,
    /// Vrai si la touche ne doit rien déclencher d'autre.
    absorbe: bool,
}

const CONTINUE: Suite = Suite {
    garde: true,
    absorbe: false,
};
const ABSORBE: Suite = Suite {
    garde: true,
    absorbe: true,
};
const FINI: Suite = Suite {
    garde: false,
    absorbe: false,
};

impl State {
    #[must_use]
    pub fn new(disposition: &Keymap) -> Self {
        let mut etat = Self {
            disposition: disposition.clone(),
            composantes: Composantes::default(),
            maintiens: [0; 32],
            a_poser: 0,
            a_relacher: 0,
            filtres: Vec::new(),
        };
        etat.composantes.deduire(&disposition.0);
        etat
    }

    /// Une adresse qui distingue cet état d'un autre, pour les journaux.
    #[must_use]
    pub fn get_raw_ptr(&self) -> *const () {
        std::ptr::from_ref(self).cast()
    }

    #[must_use]
    pub fn get_keymap(&self) -> Keymap {
        self.disposition.clone()
    }

    /// Suit une touche. Rend ce qui a changé.
    pub fn update_key(&mut self, touche: KeyCode, sens: KeyDirection) -> api::StateComponent {
        let avant = self.composantes;
        let disposition = self.disposition.0.clone();
        let code = touche.raw();
        let actions = self
            .niveau(&disposition, code)
            .map_or(&[][..], |niveau| &niveau.actions);

        let mut absorbe = false;
        for mut filtre in std::mem::take(&mut self.filtres) {
            let suite = self.suivre(&mut filtre, code, sens, actions);
            absorbe |= suite.absorbe;
            if suite.garde {
                self.filtres.push(filtre);
            }
        }
        if !absorbe && sens == KeyDirection::Down {
            for action in actions {
                self.declencher(code, *action);
            }
        }
        self.appliquer();
        self.composantes.deduire(&disposition);
        self.composantes.difference(&avant)
    }

    /// Impose l'état reçu d'ailleurs. Rend ce qui a changé.
    pub fn update_mask(
        &mut self,
        maintenus: api::ModMask,
        loquets: api::ModMask,
        verrous: api::ModMask,
        groupe_maintenu: api::LayoutIndex,
        groupe_loquet: api::LayoutIndex,
        groupe_verrou: api::LayoutIndex,
    ) -> api::StateComponent {
        let avant = self.composantes;
        self.composantes = Composantes {
            maintenus,
            loquets,
            verrous,
            groupe_maintenu: groupe_maintenu.cast_signed(),
            groupe_loquet: groupe_loquet.cast_signed(),
            groupe_verrou: groupe_verrou.cast_signed(),
            ..avant
        };
        self.composantes.deduire(&self.disposition.0);
        self.composantes.difference(&avant)
    }

    #[must_use]
    pub fn key_get_syms(&self, touche: KeyCode) -> &[Keysym] {
        let mods = self.composantes.mods();
        self.groupe(&self.disposition.0, touche.raw())
            .and_then(|(touche, groupe)| {
                let groupe = &touche.groupes[groupe];
                let niveau = groupe.niveau(mods)?;
                let majuscules = mods & VERR_MAJ & !groupe.consommes(mods) != 0;
                Some(if majuscules {
                    &*niveau.majuscules
                } else {
                    &*niveau.symboles
                })
            })
            .unwrap_or(&[])
    }

    #[must_use]
    pub fn key_get_one_sym(&self, touche: KeyCode) -> Keysym {
        match self.key_get_syms(touche) {
            [symbole] => *symbole,
            _ => Keysym::NoSymbol,
        }
    }

    #[must_use]
    pub fn key_get_layout(&self, touche: KeyCode) -> api::LayoutIndex {
        rang(
            self.groupe(&self.disposition.0, touche.raw())
                .map(|(_, groupe)| groupe),
        )
    }

    #[must_use]
    pub fn serialize_mods(&self, lesquels: api::StateComponent) -> api::ModMask {
        let c = &self.composantes;
        [
            (api::STATE_MODS_EFFECTIVE, c.mods()),
            (api::STATE_MODS_DEPRESSED, c.maintenus),
            (api::STATE_MODS_LATCHED, c.loquets),
            (api::STATE_MODS_LOCKED, c.verrous),
        ]
        .iter()
        .filter(|(drapeau, _)| lesquels & drapeau != 0)
        .fold(0, |total, (_, mods)| total | mods)
    }

    #[must_use]
    pub fn serialize_layout(&self, lesquels: api::StateComponent) -> api::LayoutIndex {
        let c = &self.composantes;
        if lesquels & api::STATE_LAYOUT_EFFECTIVE != 0 {
            return c.groupe;
        }
        [
            (api::STATE_LAYOUT_DEPRESSED, c.groupe_maintenu),
            (api::STATE_LAYOUT_LATCHED, c.groupe_loquet),
            (api::STATE_LAYOUT_LOCKED, c.groupe_verrou),
        ]
        .iter()
        .filter(|(drapeau, _)| lesquels & drapeau != 0)
        .fold(0_i32, |total, (_, groupe)| total.wrapping_add(*groupe))
        .cast_unsigned()
    }

    pub fn mod_name_is_active<S: Borrow<str> + ?Sized>(
        &self,
        nom: &S,
        lesquels: api::StateComponent,
    ) -> bool {
        let rang = self.disposition.mod_get_index(nom);
        rang != api::MOD_INVALID && self.serialize_mods(lesquels) & (1 << rang) != 0
    }

    #[must_use]
    pub fn layout_index_is_active(
        &self,
        groupe: api::LayoutIndex,
        lesquels: api::StateComponent,
    ) -> bool {
        self.serialize_layout(lesquels) == groupe
    }

    #[must_use]
    pub fn led_index_is_active(&self, voyant: api::LedIndex) -> bool {
        voyant < u32::BITS && self.composantes.voyants & (1 << voyant) != 0
    }

    fn groupe<'d>(&self, disposition: &'d Disposition, code: u32) -> Option<(&'d Touche, usize)> {
        let touche = disposition.touche(code)?;
        let groupe = touche.groupe(i64::from(self.composantes.groupe))?;
        Some((touche, groupe))
    }

    fn niveau<'d>(&self, disposition: &'d Disposition, code: u32) -> Option<&'d Niveau> {
        let (touche, groupe) = self.groupe(disposition, code)?;
        touche.groupes[groupe].niveau(self.composantes.mods())
    }

    /// Une touche s'enfonce : son action commence.
    fn declencher(&mut self, touche: u32, action: Action) {
        let memoire = match action {
            Action::Maintien { mods, .. } => {
                self.maintenir(mods);
                Memoire::Rien
            }
            Action::Loquet { mods, .. } => {
                self.maintenir(mods);
                Memoire::Loquet {
                    phase: Phase::Appuye,
                    ecart: 0,
                }
            }
            Action::Verrou { mods, pose, .. } => {
                let deja = self.composantes.verrous & mods;
                self.maintenir(mods);
                if pose {
                    self.composantes.verrous |= mods;
                }
                Memoire::Verrous(deja)
            }
            Action::GroupeMaintien { groupe, .. } => {
                let avant = self.composantes.groupe_maintenu;
                self.composantes.groupe_maintenu = groupe.depuis(avant);
                Memoire::Groupe(avant)
            }
            Action::GroupeLoquet { groupe, .. } => {
                let avant = self.composantes.groupe_maintenu;
                self.composantes.groupe_maintenu = groupe.depuis(avant);
                let ecart = self.composantes.groupe_maintenu.wrapping_sub(avant);
                Memoire::Loquet {
                    phase: Phase::Appuye,
                    ecart,
                }
            }
            Action::GroupeVerrou { groupe } => {
                let c = &mut self.composantes;
                c.groupe_verrou = groupe.depuis(c.groupe_verrou);
                Memoire::Rien
            }
            Action::Autre => return,
        };
        self.filtres.push(Filtre {
            touche,
            appuis: 1,
            action,
            memoire,
        });
    }

    /// Une touche bouge pendant qu'une action est en cours.
    fn suivre(
        &mut self,
        filtre: &mut Filtre,
        touche: u32,
        sens: KeyDirection,
        actions: &[Action],
    ) -> Suite {
        if let Memoire::Loquet { phase, ecart } = filtre.memoire {
            return self.suivre_loquet(filtre, phase, ecart, touche, sens, actions);
        }
        if touche != filtre.touche {
            // Une autre touche a servi : le relâchement ne libère plus les verrous.
            if let Action::Maintien { libere, .. } | Action::GroupeMaintien { libere, .. } =
                &mut filtre.action
            {
                *libere = false;
            }
            return CONTINUE;
        }
        if sens == KeyDirection::Down {
            filtre.appuis += 1;
            return ABSORBE;
        }
        filtre.appuis -= 1;
        if filtre.appuis > 0 {
            return ABSORBE;
        }
        match (filtre.action, filtre.memoire) {
            (Action::Maintien { mods, libere }, _) => {
                self.relacher(mods);
                if libere {
                    self.composantes.verrous &= !mods;
                }
            }
            (Action::Verrou { mods, retire, .. }, Memoire::Verrous(deja)) => {
                self.relacher(mods);
                if retire {
                    self.composantes.verrous &= !deja;
                }
            }
            (Action::GroupeMaintien { libere, .. }, Memoire::Groupe(avant)) => {
                self.composantes.groupe_maintenu = avant;
                if libere {
                    self.composantes.groupe_verrou = 0;
                }
            }
            _ => {}
        }
        FINI
    }

    fn suivre_loquet(
        &mut self,
        filtre: &mut Filtre,
        phase: Phase,
        ecart: i32,
        touche: u32,
        sens: KeyDirection,
        actions: &[Action],
    ) -> Suite {
        let (mods, libere) = match filtre.action {
            Action::Loquet { mods, libere, .. } => (mods, libere),
            Action::GroupeLoquet { libere, .. } => (0, libere),
            _ => return FINI,
        };
        if sens == KeyDirection::Down {
            match phase {
                Phase::Appuye => {
                    filtre.memoire = Memoire::Loquet {
                        phase: Phase::Rompu,
                        ecart,
                    };
                }
                Phase::Rompu => {}
                Phase::Arme if actions.contains(&filtre.action) => {
                    if self.redoubler(filtre) {
                        self.desarmer(mods, ecart);
                        filtre.touche = touche;
                        filtre.appuis = 1;
                        return ABSORBE;
                    }
                }
                Phase::Arme if actions.is_empty() || actions.contains(&Action::Autre) => {
                    self.desarmer(mods, ecart);
                    return FINI;
                }
                Phase::Arme => {}
            }
            return CONTINUE;
        }
        if touche != filtre.touche {
            return CONTINUE;
        }
        let de_groupe = matches!(filtre.action, Action::GroupeLoquet { .. });
        let c = &self.composantes;
        let verrouille = if de_groupe {
            c.groupe_verrou != 0
        } else {
            c.verrous & mods == mods
        };
        if libere && verrouille {
            // La touche libère le verrou, sans laisser de loquet.
            if phase == Phase::Arme {
                self.desarmer(mods, ecart);
            } else {
                self.lacher(mods, ecart);
            }
            if de_groupe {
                self.composantes.groupe_verrou = 0;
            } else {
                self.composantes.verrous &= !mods;
            }
            return FINI;
        }
        if phase == Phase::Rompu {
            self.lacher(mods, ecart);
            return FINI;
        }
        if phase == Phase::Appuye || !de_groupe {
            self.lacher(mods, ecart);
            let c = &mut self.composantes;
            c.loquets |= mods;
            c.groupe_loquet = c.groupe_loquet.wrapping_add(ecart);
            filtre.memoire = Memoire::Loquet {
                phase: Phase::Arme,
                ecart,
            };
        }
        CONTINUE
    }

    /// Cesse de maintenir ce qu'un loquet maintenait pendant l'appui.
    fn lacher(&mut self, mods: u32, ecart: i32) {
        self.relacher(mods);
        let c = &mut self.composantes;
        c.groupe_maintenu = c.groupe_maintenu.wrapping_sub(ecart);
    }

    /// Retire un loquet armé.
    fn desarmer(&mut self, mods: u32, ecart: i32) {
        self.composantes.loquets &= !mods;
        self.composantes.groupe_loquet = self.composantes.groupe_loquet.wrapping_sub(ecart);
    }

    /// Un loquet armé est frappé une seconde fois : il devient un verrou, ou un
    /// maintien. Faux s'il reste un loquet.
    fn redoubler(&mut self, filtre: &mut Filtre) -> bool {
        (filtre.action, filtre.memoire) = match filtre.action {
            Action::Loquet {
                mods, verrou: true, ..
            } => {
                let deja = self.composantes.verrous & mods;
                self.maintenir(mods);
                self.composantes.verrous |= mods;
                (
                    Action::Verrou {
                        mods,
                        pose: true,
                        retire: true,
                    },
                    Memoire::Verrous(deja),
                )
            }
            Action::Loquet { mods, libere, .. } => {
                self.maintenir(mods);
                (Action::Maintien { mods, libere }, Memoire::Rien)
            }
            Action::GroupeLoquet {
                groupe,
                verrou: true,
                ..
            } if !matches!(groupe, Changement::Absolu(0) | Changement::Relatif(0)) => {
                let c = &mut self.composantes;
                c.groupe_verrou = groupe.depuis(c.groupe_verrou);
                (Action::GroupeVerrou { groupe }, Memoire::Rien)
            }
            _ => return false,
        };
        true
    }

    /// Les poses et les relâchements d'une même touche s'appliquent ensemble,
    /// une fois toutes les actions vues.
    fn maintenir(&mut self, mods: u32) {
        self.a_poser |= mods;
    }

    fn relacher(&mut self, mods: u32) {
        self.a_relacher |= mods;
    }

    fn appliquer(&mut self) {
        let poser = std::mem::take(&mut self.a_poser);
        let relacher = std::mem::take(&mut self.a_relacher);
        for (rang, appuis) in self.maintiens.iter_mut().enumerate() {
            let bit = 1 << rang;
            if poser & bit != 0 {
                *appuis += 1;
                self.composantes.maintenus |= bit;
            }
            if relacher & bit != 0 {
                *appuis = appuis.saturating_sub(1);
                if *appuis == 0 {
                    self.composantes.maintenus &= !bit;
                }
            }
        }
    }
}

impl Composantes {
    /// Recalcule ce qui découle du reste : groupe effectif et voyants.
    fn deduire(&mut self, disposition: &Disposition) {
        let ramener = |groupe: i32| {
            let combien = i32::try_from(disposition.groupes()).unwrap_or(i32::MAX);
            if combien == 0 {
                0
            } else {
                groupe.rem_euclid(combien)
            }
        };
        self.groupe_verrou = ramener(self.groupe_verrou);
        let somme = self
            .groupe_maintenu
            .wrapping_add(self.groupe_loquet)
            .wrapping_add(self.groupe_verrou);
        self.groupe = ramener(somme).cast_unsigned();

        let mut composantes = Components::default();
        composantes.mods_pressed = ModifierMask(self.maintenus);
        composantes.mods_latched = ModifierMask(self.loquets);
        composantes.mods_locked = ModifierMask(self.verrous);
        composantes.mods = ModifierMask(self.mods());
        composantes.group_pressed = GroupDelta(self.groupe_maintenu.cast_unsigned());
        composantes.group_latched = GroupDelta(self.groupe_loquet.cast_unsigned());
        composantes.group_locked = GroupIndex(self.groupe_verrou.cast_unsigned());
        composantes.group = GroupIndex(self.groupe);
        self.voyants = disposition
            .voyants
            .iter()
            .take(32)
            .enumerate()
            .filter(|(_, (_, voyant))| voyant.matches(&composantes))
            .fold(0, |allumes, (rang, _)| allumes | 1 << rang);
    }

    fn difference(&self, avant: &Self) -> api::StateComponent {
        [
            (api::STATE_MODS_DEPRESSED, self.maintenus != avant.maintenus),
            (api::STATE_MODS_LATCHED, self.loquets != avant.loquets),
            (api::STATE_MODS_LOCKED, self.verrous != avant.verrous),
            (api::STATE_MODS_EFFECTIVE, self.mods() != avant.mods()),
            (
                api::STATE_LAYOUT_DEPRESSED,
                self.groupe_maintenu != avant.groupe_maintenu,
            ),
            (
                api::STATE_LAYOUT_LATCHED,
                self.groupe_loquet != avant.groupe_loquet,
            ),
            (
                api::STATE_LAYOUT_LOCKED,
                self.groupe_verrou != avant.groupe_verrou,
            ),
            (api::STATE_LAYOUT_EFFECTIVE, self.groupe != avant.groupe),
            (api::STATE_LEDS, self.voyants != avant.voyants),
        ]
        .iter()
        .filter(|(_, change)| *change)
        .fold(0, |total, (drapeau, _)| total | drapeau)
    }
}
