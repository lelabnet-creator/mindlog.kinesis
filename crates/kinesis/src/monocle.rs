//! What `monocle` adds to one window at a time (DISP-8): how a window takes
//! the place of another, and the label that says which one it is.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use kinesis_core::Posee;
use kinesis_core::{Etat, Fenetre as Numero, Marges, Rect};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Rectangle};

use crate::animations::{Boite, leaf};
use crate::etat::Kinesis;
use crate::reglages::Relais;

/// How much of its width a window slides by.
const GLISSE: f64 = 0.2;
/// The part of its size a window grows from.
const TAILLE: f64 = 0.94;
const FONDU: Duration = Duration::from_millis(180);
/// Beyond it, a title says no more.
const LETTRES: usize = 60;

/// Which window one sees, among how many.
#[derive(Debug, Default)]
pub(crate) struct Indicateur {
    /// The last thing told: the screen, the window, its rank, how many.
    dit: Option<(u32, Numero, usize, usize)>,
    /// Until when it stays whole.
    fin: Option<Instant>,
    minuterie: Option<RegistrationToken>,
}

/// A label at the bottom of a screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pastille {
    pub texte: String,
    /// The room it stands at the bottom of, on the plan; or the frame it
    /// stands on, at its corner.
    pub libre: Rect,
    /// Its rank among the labels of the frames; none, at the bottom.
    pub sur: Option<usize>,
    /// The color of its plate; none, the dark one.
    pub couleur: Option<[f32; 3]>,
    /// What the bars take of the view: a name one is to grab stops there.
    pub barres: Marges,
    pub alpha: f32,
}

/// From where a window comes, and where the one it replaces goes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Passage {
    relais: Relais,
    /// 1 when it comes from the right, -1 from the left.
    sens: f64,
}

impl Passage {
    pub fn origin(self, but: Boite) -> Boite {
        match self.relais {
            Relais::Glisse => Rectangle::new(but.loc - self.drift(but), but.size),
            Relais::Echelle => {
                let taille = but.size.upscale(TAILLE);
                let marge = (but.size - taille).downscale(2.0);
                Rectangle::new(but.loc + marge.to_point(), taille)
            }
            Relais::Fondu | Relais::Aucun => but,
        }
    }

    /// How far the other one goes.
    fn drift(self, but: Boite) -> Point<f64, Logical> {
        let part = if self.relais == Relais::Glisse {
            GLISSE
        } else {
            0.0
        };
        Point::from((-self.sens * part * but.size.w, 0.0))
    }
}

impl Kinesis {
    /// Who takes the place of whom in this placing, before it is done. The
    /// image of each window that leaves is taken here.
    pub(crate) fn monocle_passages(&mut self, poses: &[Posee]) -> BTreeMap<Numero, Passage> {
        let mut passages = BTreeMap::new();
        let reglages = &self.configuration.reglages;
        let relais = reglages.monocle.transition;
        if relais == Relais::Aucun
            || self.verrouille
            || leaf(&reglages.animations, "monocle").is_none()
        {
            return passages;
        }
        // Hidden before and seen now, or the other way around: only what
        // `monocle` stacks does that without changing screen.
        let (mut vient, mut part) = (BTreeMap::new(), BTreeMap::new());
        let mut rangs: BTreeMap<u32, usize> = BTreeMap::new();
        for (hauteur, posee) in poses.iter().enumerate() {
            let Some(ecran) = posee.ecran.filter(|_| posee.pose.etat == Etat::Rangee) else {
                continue;
            };
            let rang = rangs.entry(ecran).or_default();
            *rang += 1;
            let numero = posee.pose.fenetre;
            let suivie = self.fenetres.iter().find(|f| f.numero == numero);
            let Some(avant) = suivie.and_then(|suivie| suivie.place) else {
                continue;
            };
            if posee.pose.masquee || avant.masquee || avant.etat != Etat::Rangee {
                continue;
            }
            match (avant.cachee, posee.pose.cachee) {
                (true, false) => vient.insert(ecran, (numero, *rang, hauteur)),
                (false, true) => part.insert(ecran, (numero, *rang, hauteur)),
                _ => None,
            };
        }
        for (ecran, (arrivante, la, hauteur)) in vient {
            let Some((sortante, ici, _)) = part.get(&ecran).copied() else {
                continue;
            };
            // Two tabs of a group trade places too: that is not ours.
            let ensemble = self.monde.group_of_anywhere(arrivante);
            let muette = |numero| {
                let suivie = self.fenetres.iter().find(|f| f.numero == numero);
                suivie.is_none_or(|suivie| suivie.jugement.sans_animation)
            };
            if ensemble.contains(&sortante) || muette(arrivante) || muette(sortante) {
                continue;
            }
            // By the shorter way around.
            let combien = rangs[&ecran];
            let en_avant = (la + combien - ici) % combien <= combien / 2;
            let passage = Passage {
                relais,
                sens: if en_avant { 1.0 } else { -1.0 },
            };
            let boite = self.fenetres.iter().find(|f| f.numero == sortante);
            let boite = boite.and_then(|suivie| suivie.place).map(|p| p.boite);
            let decalage = passage.drift(boite.unwrap_or_default().to_f64());
            self.leave_image_under(sortante, hauteur, decalage);
            passages.insert(arrivante, passage);
        }
        passages
    }

    /// Tells which window `monocle` shows, when it has changed.
    pub(crate) fn follow_monocle(&mut self) {
        let reglages = &self.configuration.reglages.monocle;
        let (voulu, duree) = (reglages.indicateur, reglages.duree);
        let ecran = self.monde.active_screen();
        let position = self.monde.monocle_position();
        let dit = position.map(|(fenetre, rang, total, _)| (ecran, fenetre, rang, total));
        if dit == self.indicateur.dit {
            return;
        }
        self.indicateur.dit = dit;
        if let Some(jeton) = self.indicateur.minuterie.take() {
            self.boucle.remove(jeton);
        }
        // Alone, there is nothing to go through.
        let seule = dit.is_none_or(|(.., total)| total < 2);
        if seule || !voulu || duree == 0 {
            self.indicateur.fin = None;
            return;
        }
        let duree = Duration::from_millis(duree.into());
        self.indicateur.fin = Some(Instant::now() + duree);
        let minuterie = Timer::from_duration(duree);
        let posee = self.boucle.insert_source(minuterie, |_, (), kinesis| {
            kinesis.indicateur.minuterie = None;
            kinesis.redraw();
            TimeoutAction::Drop
        });
        self.indicateur.minuterie = posee.ok();
    }

    /// The label to draw now.
    pub(crate) fn label(&self) -> Option<Pastille> {
        let alpha = self.label_strength(Instant::now())?;
        let (fenetre, rang, total, libre) = self.monde.monocle_position()?;
        let suivie = self.fenetres.iter().find(|f| f.numero == fenetre);
        let (classe, titre) = suivie.map(|suivie| suivie.names()).unwrap_or_default();
        let nom = if titre.is_empty() { classe } else { titre };
        Some(Pastille {
            couleur: None,
            barres: Marges::default(),
            texte: label_text(rang, total, &nom),
            libre,
            sur: None,
            alpha,
        })
    }

    /// How much of the label shows; none once it is gone.
    fn label_strength(&self, maintenant: Instant) -> Option<f32> {
        let animations = &self.configuration.reglages.animations;
        fading(self.indicateur.fin?, maintenant, animations)
    }

    /// True while the label fades out.
    pub(crate) fn label_fades(&self, maintenant: Instant) -> bool {
        self.label_strength(maintenant)
            .is_some_and(|part| part < 1.0)
    }
}

/// How much still shows of what stays whole until this moment, then fades.
pub(crate) fn fading(
    fin: Instant,
    maintenant: Instant,
    animations: &crate::reglages::Animations,
) -> Option<f32> {
    let passe = maintenant.saturating_duration_since(fin);
    if passe.is_zero() {
        return Some(1.0);
    }
    let anime = animations.actives && !animations.still();
    let reste = 1.0 - passe.as_secs_f32() / FONDU.as_secs_f32();
    (anime && reste > 0.0).then_some(reste)
}

/// `03 / 07 — title`, both numbers as long as each other.
fn label_text(rang: usize, total: usize, nom: &str) -> String {
    let chiffres = total.to_string().len().max(2);
    let position = format!("{rang:0chiffres$} / {total:0chiffres$}");
    if nom.is_empty() {
        return position;
    }
    let mut court: String = nom.chars().take(LETTRES).collect();
    if court.len() < nom.len() {
        court.pop();
        court.push('…');
    }
    format!("{position} — {court}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_says_where_one_is() {
        assert_eq!(label_text(3, 7, "Éditeur"), "03 / 07 — Éditeur");
        assert_eq!(label_text(12, 130, ""), "012 / 130");
        let long = label_text(1, 2, &"é".repeat(200));
        assert_eq!(long.chars().count(), 10 + LETTRES);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_passage_comes_from_the_side_it_is_on() {
        let but = Rectangle::new((100.0, 50.0).into(), (1000.0, 500.0).into());
        let passage = |relais, sens| Passage { relais, sens }.origin(but);
        assert_eq!(passage(Relais::Glisse, 1.0).loc, (300.0, 50.0).into());
        assert_eq!(passage(Relais::Glisse, -1.0).loc, (-100.0, 50.0).into());
        assert_eq!(passage(Relais::Echelle, 1.0).loc, (130.0, 65.0).into());
        assert_eq!(passage(Relais::Fondu, 1.0), but);
    }
}
