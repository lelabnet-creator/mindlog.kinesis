//! The universe of each monitor: how many screens it has, how they stand, and
//! which numbers they answer to.
//!
//! The rule of a monitor says it: `hl.workspace_rule({ workspace = "m[DP-4]",
//! layout = "master", workspaces = 6, universe = "grid" })`. From then on the
//! monitor counts its screens from 1. A shortcut says these numbers; a program
//! says the ones of the plan, where the third screen of the second monitor is
//! 103.

use kinesis_core::Case;
use kinesis_core::univers::{AU_PLUS, Forme, Univers, join, split};
use tracing::info;

use crate::etat::Kinesis;
use crate::hl::{Action, Lieu};

impl Kinesis {
    /// Puts every monitor in accord with its rule. The windows of a monitor
    /// stay on it: those of a screen it no longer has go to its last one.
    pub fn apply_universes(&mut self) {
        let mut change = false;
        let mut voulus = Vec::new();
        for rang in 0..self.sorties.len() {
            if self.sorties[rang].miroir {
                continue;
            }
            let nom = self.sorties[rang].nom();
            let voulu = self.configuration.regles.universe_of(&nom);
            // Without a rule, no block either: the numbers stay as they were.
            let Some(voulu) = voulu else {
                if let Some(bloc) = self.monde.known_block(&nom) {
                    change |= self.monde.set_universe(bloc, None);
                }
                continue;
            };
            let bloc = self.monde.block_of(&nom);
            change |= self.adopt_screens(rang, bloc, voulu);
            voulus.push((rang, bloc, voulu));
        }
        // Once every monitor has its own screens: one that counts less than
        // before would otherwise take in those of its neighbor.
        for (rang, bloc, voulu) in voulus {
            // What one looked at on a plane is a screen from now on.
            let vu = self.shown_number(rang);
            let etait_plan = self.monde.is_boundless(vu);
            change |= self.monde.set_universe(bloc, Some(voulu));
            self.tell_landmarks();
            change |= self.drop_surplus(rang, bloc, voulu);
            if etait_plan && voulu.forme != Forme::Libre {
                let dernier = join(bloc, voulu.count() - 1);
                self.sorties[rang].derive = None;
                self.show_instead(join(bloc, 0), vu.min(dernier));
            }
        }
        if change {
            self.derniere_image = None;
            self.arrange();
            self.aim_cameras(true);
        }
    }

    /// The screens this monitor has under numbers that are not its own take
    /// the first free ones of its block.
    fn adopt_screens(&mut self, rang: usize, bloc: u32, univers: Univers) -> bool {
        let montre = self.sorties[rang].numero;
        let etranger = |numero: u32| split(numero).is_none_or(|(autre, _)| autre != bloc);
        // The one it shows comes first: it becomes its first screen.
        let mut siens = vec![montre];
        siens.extend(self.monde.screens().map(|(numero, ..)| numero).filter(|n| {
            *n != montre
                && self.monde.occupants_of(*n) > 0
                && self.output_for(*n) == rang
                && self.monde.monitor_of(*n).is_none()
        }));
        siens.retain(|numero| etranger(*numero));
        let adoptes = !siens.is_empty();
        for numero in siens {
            let libre = (0..AU_PLUS)
                .map(|rang| join(bloc, rang))
                .find(|n| self.monde.occupants_of(*n) == 0 && !self.is_shown(*n));
            let vers = libre.unwrap_or(join(bloc, univers.count() - 1));
            if self.monde.screen(vers).is_none() && self.monde.monitor_of(numero).is_none() {
                self.renumber_screen(numero, vers);
            } else {
                self.monde.exchange(numero, vers);
                self.show_instead(numero, vers);
            }
        }
        adoptes
    }

    /// The screens over the count: their windows join the last one.
    fn drop_surplus(&mut self, rang: usize, bloc: u32, univers: Univers) -> bool {
        let surplus = self.monde.surplus(bloc);
        let dernier = join(bloc, univers.count() - 1);
        for numero in &surplus {
            // Gathered on a plane, the windows do not move, and neither does
            // the view: it is at the place this screen was.
            if univers.forme == Forme::Libre
                && let Some(une) = (0..self.sorties.len()).find(|r| self.screen_on(*r) == *numero)
            {
                let plan = self.monde.plan();
                let coin = |n| plan.origin(self.monde.cell_of(n).unwrap_or_default());
                let (ici, la, avant) = (coin(*numero), coin(dernier), self.drift_of(une));
                let derive = kinesis_core::Point {
                    x: ici.x - la.x + avant.x,
                    y: ici.y - la.y + avant.y,
                };
                self.sorties[une].derive = Some((dernier, derive));
            }
            self.monde.evacuate_screen(*numero, dernier);
            self.show_instead(*numero, dernier);
            self.monde.remove_screen(*numero);
            self.foyers.remove(numero);
        }
        if !surplus.is_empty() {
            info!(moniteur = self.sorties[rang].nom(), "écrans en trop réunis");
        }
        !surplus.is_empty()
    }

    fn is_shown(&self, numero: u32) -> bool {
        self.sorties.iter().any(|une| une.numero == numero)
    }

    /// Whoever looked at this screen looks at that one.
    fn show_instead(&mut self, avant: u32, apres: u32) {
        for une in &mut self.sorties {
            if une.numero == avant {
                une.numero = apres;
            }
        }
        for vu in [&mut self.precedent, &mut self.dernier] {
            if *vu == avant {
                *vu = apres;
            }
        }
        if self.monde.active_screen() == avant {
            self.monde.goto(apres);
        }
    }

    /// The screen of this rank on the monitor that has the focus, counted
    /// from 1. None past the last one.
    pub fn local_screen(&self, rang: u32) -> Option<u32> {
        let (bloc, _, univers) = self.monde.universe_of(self.monde.active_screen())?;
        (1..=univers.places())
            .contains(&rang)
            .then(|| join(bloc, rang - 1))
    }

    /// What a person calls this screen: its rank on its monitor.
    pub fn local_name(&self, numero: u32) -> String {
        self.rank_of(numero).unwrap_or(numero).to_string()
    }

    /// So many screens further on the same monitor.
    pub fn further_screen(&self, ecart: i32) -> Option<u32> {
        let (bloc, _, univers) = self.monde.universe_of(self.monde.active_screen())?;
        let (_, rang) = split(self.active_number())?;
        Some(join(bloc, univers.further(rang, ecart)))
    }

    /// What a shortcut says, in the numbers of the plan. None: it names a
    /// screen this monitor does not have, and does nothing.
    pub fn localize(&self, action: &Action) -> Option<Action> {
        if self.monde.universe_of(self.monde.active_screen()).is_none() {
            return Some(action.clone());
        }
        let local = |lieu: &Lieu| match lieu {
            Lieu::Numero(rang) if *rang <= AU_PLUS => self.local_screen(*rang).map(Lieu::Numero),
            autre => Some(autre.clone()),
        };
        Some(match action {
            Action::Aller(lieu) => Action::Aller(local(lieu)?),
            Action::Envoyer {
                cible,
                lieu,
                suivre,
            } => Action::Envoyer {
                cible: cible.clone(),
                lieu: local(lieu)?,
                suivre: *suivre,
            },
            Action::Reperer { lieu, voulu } => Action::Reperer {
                lieu: local(lieu)?,
                voulu: *voulu,
            },
            autre => autre.clone(),
        })
    }

    /// Keeps the screens of every globe around the ones that show. Not while
    /// a view glides: what it leaves behind would change sides in front of it.
    /// True when a screen changed sides.
    pub fn unroll_globes(&mut self) -> bool {
        let loin = |une: &crate::sortie::Sortie| une.camera.iter().any(|r| !r.arrive());
        // On the ball every side shows, and a screen only has one place.
        if self.atlas_weight() == 0.0 && self.sorties.iter().any(loin) {
            return false;
        }
        let montres: Vec<_> = (0..self.sorties.len()).map(|r| self.screen_on(r)).collect();
        self.monde.unroll(&montres)
    }

    /// The globe this monitor shows, and the cell its first screen would have
    /// if it were unrolled from the one that shows.
    pub fn globe_of(&self, rang: usize) -> Option<(Case, Univers)> {
        let montre = self.screen_on(rang);
        let (_, depuis, univers) = self.monde.universe_of(montre)?;
        let ici = self.monde.cell_of(montre)?;
        let la = univers.cell(depuis);
        (univers.forme == Forme::Globe).then(|| (ici.offset(-la.colonne, -la.ligne), univers))
    }
}
