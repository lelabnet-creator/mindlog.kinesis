//! The plane without an edge: the universe `pan`.
//!
//! The monitor has no screens there, but one plane that never ends. Every
//! window floats on it, where it was put; the monitor is a camera over it,
//! and goes anywhere. The idea, and most of the gestures, come from driftwm.
//!
//! The rest of the desktop speaks of workspaces. The numbers of the monitor
//! are therefore places on the plane, where the screens of a grid would
//! stand, until somebody puts them where they want: a shortcut leads the view
//! to one, a window is in the one it is the closest to, and so is the view.

use std::collections::BTreeMap;
use std::time::Duration;

use kinesis_core::univers::{join, split, step};
use kinesis_core::{Fenetre as Numero, Point as PointDuPlan, Rect, Sens};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, Rectangle, Size};
use tracing::warn;

use crate::etat::{FenetrePrise, Kinesis};

/// How close to the edge of the monitor a window in hand takes the view
/// along, in pixels, and how fast at the edge itself, in pixels per second.
const BORD: f64 = 24.0;
const ALLURE: f64 = 1400.0;
const IMAGE: Duration = Duration::from_millis(16);

/// The places somebody chose, by the name of the monitor and their rank from 0:
/// a monitor finds its own again, whatever it is plugged after.
pub type Reperes = BTreeMap<(String, u32), PointDuPlan>;

/// How fast the view goes along an axis, from the place of the mouse on it.
fn push(souris: f64, longueur: f64) -> f64 {
    let part = |distance: f64| (1.0 - distance.max(0.0) / BORD).max(0.0);
    let (debut, fin) = (part(souris), part(longueur - 1.0 - souris));
    ALLURE * (fin * fin - debut * debut)
}

impl Kinesis {
    /// The number this output shows: its screen, or the closest place to its
    /// view.
    pub fn shown_number(&self, rang: usize) -> u32 {
        let numero = self.screen_on(rang);
        self.monde.place_near(numero, self.drift_of(rang))
    }

    /// The number one is at, the way the rest of the desktop counts them.
    pub fn active_number(&self) -> u32 {
        let numero = self.monde.active_screen();
        self.monde.place_near(numero, self.drift_on(numero))
    }

    /// Puts this place in front of the eyes, or back where a grid would have
    /// it. False when no monitor shows its plane, or for a screen.
    pub fn set_landmark_here(&mut self, numero: u32, poser: bool) -> bool {
        let hote = self.monde.host(numero);
        let rang = (0..self.sorties.len()).find(|rang| self.screen_on(*rang) == hote);
        let (Some(rang), Some(_)) = (rang, self.monde.place(numero)) else {
            return false;
        };
        let la = poser.then(|| self.looked_at(rang));
        self.put_landmark(numero, la)
    }

    /// Puts this place there, or back where a grid would have it, and keeps
    /// it for the next sessions.
    pub fn put_landmark(&mut self, numero: u32, la: Option<PointDuPlan>) -> bool {
        let moniteur = self.monde.monitor_of(self.monde.host(numero));
        let (Some(moniteur), Some((_, rang))) = (moniteur, split(numero)) else {
            return false;
        };
        let cle = (moniteur.to_owned(), rang);
        match la {
            Some(la) => self.reperes.insert(cle, la),
            None => self.reperes.remove(&cle),
        };
        self.monde.set_landmark(numero, la);
        self.write_landmarks();
        self.arrange();
        true
    }

    /// Tells the plan the places that are known, each in the block its monitor
    /// has today.
    pub fn tell_landmarks(&mut self) {
        for ((moniteur, rang), la) in &self.reperes {
            if let Some(bloc) = self.monde.known_block(moniteur) {
                self.monde.set_landmark(join(bloc, *rang), Some(*la));
            }
        }
    }

    fn write_landmarks(&self) {
        let Some(base) = &self.base else {
            return;
        };
        let lignes: Vec<_> = (self.reperes.iter())
            .map(|((moniteur, rang), la)| (moniteur, rang, la.x, la.y))
            .collect();
        let ecrit = serde_json::to_string(&lignes).map_err(|erreur| erreur.to_string());
        let ecrit = ecrit.and_then(|texte| {
            base.write_session(kinesis_base::REPERES, &texte)
                .map_err(|erreur| erreur.to_string())
        });
        if let Err(erreur) = ecrit {
            warn!("repères non écrits dans la base : {erreur}");
        }
    }

    /// Takes back the places of the sessions before.
    pub fn read_landmarks(&mut self) {
        let Some(base) = &self.base else {
            return;
        };
        let lignes = match base.read_session(kinesis_base::REPERES) {
            Ok(Some(texte)) => serde_json::from_str::<Vec<(String, u32, f64, f64)>>(&texte)
                .map_err(|erreur| erreur.to_string()),
            Ok(None) => return,
            Err(erreur) => Err(erreur.to_string()),
        };
        match lignes {
            Ok(lignes) => {
                let poses = lignes.into_iter();
                self.reperes = poses
                    .map(|(moniteur, rang, x, y)| ((moniteur, rang), PointDuPlan { x, y }))
                    .collect();
                self.tell_landmarks();
            }
            Err(erreur) => warn!("repères illisibles : {erreur}"),
        }
    }

    /// True for a screen that is there, or a place of a plane.
    pub fn number_exists(&self, numero: u32) -> bool {
        let present = self.monde.screen(self.monde.host(numero)).is_some();
        present && (!self.monde.is_boundless(numero) || self.monde.place(numero).is_some())
    }

    /// The last window one used among those at this number.
    pub fn last_window_at(&self, numero: u32) -> Option<Numero> {
        if !self.monde.is_boundless(numero) {
            return self.monde.screen(numero)?.active();
        }
        let ici = |fenetre: &&Numero| self.monde.number_of(**fenetre) == Some(numero);
        self.recentes.iter().find(ici).copied()
    }

    /// How many windows are at this number; a group counts for one.
    pub fn occupants_at(&self, numero: u32) -> usize {
        if !self.monde.is_boundless(numero) {
            return self.monde.occupants_of(numero);
        }
        let hote = self.monde.screen(self.monde.host(numero));
        let siennes = hote.map(kinesis_core::Ecran::windows).unwrap_or_default();
        siennes
            .iter()
            .filter(|f| self.monde.number_of(**f) == Some(numero))
            .filter(|f| !self.monde.is_grouped_behind(**f))
            .count()
    }

    /// Where this number is on its plane, past the last one being the last
    /// one. None for an ordinary screen.
    fn place_at(&self, numero: u32) -> Option<PointDuPlan> {
        let dernier = self.monde.places_of(numero)?.last()?;
        self.monde.place(numero.min(dernier))
    }

    /// Goes to this number. On the plane without an edge, the view glides to
    /// the place, or to the last window used there if the place does not show
    /// it whole, and the keyboard to this window; with none, it stays where
    /// it is.
    pub fn go_to(&mut self, numero: u32) {
        let Some(la) = self.place_at(numero) else {
            let deja = numero == self.monde.active_screen();
            self.monde.goto(numero);
            if deja {
                self.come_back();
            }
            return;
        };
        let hote = self.monde.host(numero);
        let derniere = self.last_window_at(numero);
        self.monde.goto(hote);
        self.follow_active_screen();
        self.uncover(hote);
        if let Some(derniere) = derniere {
            self.monde.focus(derniere);
        }
        self.look_at(la);
        if derniere.is_some() {
            self.bring_active();
            self.arrange();
        }
    }

    /// A window that covers a plane covers what one looks at: going
    /// elsewhere ends it.
    pub fn uncover(&mut self, hote: u32) {
        let couvre = self.monde.screen(hote).and_then(|e| e.fullscreen());
        if let Some((fenetre, _)) = couvre {
            self.monde.cover(fenetre, None);
        }
    }

    /// Leads the view of the focused output to this point of its plane,
    /// counted from the first place.
    pub fn look_at(&mut self, la: PointDuPlan) {
        // The window that takes the keyboard does not lead the view: first
        // let it, then go.
        self.arrange();
        let rang = self.focused_output();
        let la = PointDuPlan {
            x: la.x.round(),
            y: la.y.round(),
        };
        self.sorties[rang].derive = Some((self.screen_on(rang), la));
        self.derniere_image = None;
        self.arrange();
    }

    /// Somebody asked for this window, and it has the keyboard already: the
    /// view may have left it behind.
    pub fn bring_active(&mut self) {
        if self.monde.is_boundless(self.monde.active_screen()) {
            self.arrange();
            self.show_active(false);
        }
    }

    /// Leads the view right over the active window, seen whole already or
    /// not. False where there are screens, and for a window that is in front
    /// of the view.
    pub fn center_view(&mut self) -> bool {
        let hote = self.monde.active_screen();
        let active = self.monde.active();
        let posee = active.is_some_and(|f| {
            self.monde.screen_of(f) == Some(hote) && self.monde.special_of(f).is_none()
        });
        let couvert = self.monde.screen(hote).and_then(|e| e.fullscreen());
        if !self.monde.is_boundless(hote) || !posee || couvert.is_some() {
            return false;
        }
        self.arrange();
        self.lead_to_active(true);
        true
    }

    /// One view further on the plane, with the active window or without it.
    /// False where there are screens.
    pub fn pan_beside(&mut self, sens: Sens, emporter: bool) -> bool {
        let hote = self.monde.active_screen();
        if !self.monde.is_boundless(hote) {
            return false;
        }
        let (dc, dl) = step(sens);
        let plan = self.monde.plan();
        let pas = (
            f64::from(dc) * (plan.largeur + plan.ecart),
            f64::from(dl) * (plan.hauteur + plan.ecart),
        );
        let ici = self.drift_on(hote);
        self.uncover(hote);
        let tenue = self.monde.active().filter(|_| emporter);
        let tenue = tenue.or(self.carried());
        if let Some(tenue) = tenue.filter(|f| self.monde.special_of(*f).is_none()) {
            self.monde.shift(tenue, pas);
        }
        self.look_at(PointDuPlan {
            x: ici.x + pas.0,
            y: ici.y + pas.1,
        });
        true
    }

    /// Goes to this number with the window in the hand: it stays under it.
    pub fn go_with(&mut self, tenue: Numero, numero: u32) {
        let Some(la) = self.place_at(numero) else {
            self.monde.send_to(tenue, numero);
            self.monde.focus(tenue);
            return;
        };
        self.move_to_view(tenue, self.monde.host(numero), la);
        self.monde.focus(tenue);
        self.look_at(la);
    }

    /// Sends a window to this screen: where one sees it in the view it
    /// leaves is where one sees it in the other, looking from `la`.
    pub fn move_to_view(&mut self, fenetre: Numero, numero: u32, la: PointDuPlan) {
        let depuis = self.monde.screen_of(fenetre);
        // A special workspace is in front of the view, not on the plane.
        let special = self.monde.special_of(fenetre).is_some();
        let ici = depuis.filter(|_| !special).map(|n| self.drift_on(n));
        let ici = ici.unwrap_or_default();
        let boite = self.monde.floating_box(fenetre);
        if depuis != Some(numero) || special {
            self.monde.send_to(fenetre, numero);
        }
        if let Some(boite) = boite {
            let boite = boite.translate(la.x - ici.x, la.y - ici.y);
            self.monde.set_floating_box(fenetre, boite);
        }
    }

    /// Sends a window to this number, without going there. On the plane, it
    /// lands at the place, or in the view of who looks at it, over no other.
    pub fn send_to_number(&mut self, fenetre: Numero, numero: u32) {
        let Some(la) = self.place_at(numero) else {
            self.monde.send_to(fenetre, numero);
            return;
        };
        let hote = self.monde.host(numero);
        let depuis = self.monde.number_of(fenetre);
        let meme = self.monde.screen_of(fenetre) == Some(hote);
        let special = self.monde.special_of(fenetre).is_some();
        if meme && !special && depuis == Some(numero) {
            return;
        }
        // Around its new place as it was around the one it leaves.
        let avant = depuis
            .filter(|_| meme && !special)
            .and_then(|depuis| self.monde.place(depuis))
            .unwrap_or_default();
        self.monde.send_to(fenetre, hote);
        let vue = (0..self.sorties.len()).find(|rang| self.shown_number(*rang) == numero);
        let la = vue.map_or(la, |rang| self.drift_of(rang));
        if let Some(boite) = self.monde.floating_box(fenetre) {
            let boite = boite.translate(la.x - avant.x, la.y - avant.y);
            let boite = self.monde.free_spot(hote, boite, fenetre, None);
            self.monde.set_floating_box(fenetre, boite);
        }
    }

    /// Moves the active window against the edge of the view; when it is
    /// there already, one view further, and the view goes along. False where
    /// there are screens.
    pub fn move_on_plane(&mut self, sens: Sens) -> bool {
        let hote = self.monde.active_screen();
        let active = self.monde.active();
        let Some(active) = active.filter(|f| self.monde.screen_of(*f) == Some(hote)) else {
            return false;
        };
        let couvert = self.monde.screen(hote).and_then(|e| e.fullscreen());
        let special = self.monde.special_of(active).is_some();
        if !self.monde.is_boundless(hote) || special || couvert.is_some() {
            return false;
        }
        let Some(avant) = self.monde.floating_box(active) else {
            return false;
        };
        // The edges are those of the view, and the screen knows its own.
        let ici = self.drift_on(hote);
        self.monde.shift(active, (-ici.x, -ici.y));
        self.monde.move_active(sens);
        self.monde.shift(active, (ici.x, ici.y));
        if self.monde.floating_box(active) == Some(avant) {
            self.pan_beside(sens, true);
        }
        true
    }

    /// Where the windows of this plane are, all together. None without any.
    pub fn plane_extent(&self, numero: u32) -> Option<Rectangle<f64, Logical>> {
        let coin = self.monde.plan().origin(self.monde.cell_of(numero)?);
        let boites = self.monde.screen(numero)?.windows().iter();
        boites
            .filter_map(|fenetre| self.monde.floating_box(*fenetre))
            .map(|boite| Rectangle::new((boite.x, boite.y).into(), (boite.l, boite.h).into()))
            .reduce(Rectangle::merge)
            .map(|tout| Rectangle::new(tout.loc + Point::from((coin.x, coin.y)), tout.size))
    }

    /// Where a window that just opened stands on the plane: over no other
    /// one, as close as possible to where it landed.
    pub fn beside_the_others(&self, ecran: u32, boite: Rect, fenetre: Numero) -> Rect {
        if self.monde.is_boundless(ecran) {
            self.monde.free_spot(ecran, boite, fenetre, None)
        } else {
            boite
        }
    }

    /// True when the hand brought this window to a plane from another monitor.
    pub fn comes_from_elsewhere(&self, prise: &FenetrePrise) -> bool {
        let ici = self.monde.screen_of(prise.numero);
        ici.is_some_and(|ici| {
            self.monde.is_boundless(ici) && prise.depuis.is_some_and(|depuis| depuis != ici)
        })
    }

    /// A window that just came to the plane, where it was let go: beside
    /// those it would cover, and the view follows it there.
    pub fn settle_beside(&mut self, fenetre: Numero) {
        let (Some(ecran), Some(boite)) = (
            self.monde.screen_of(fenetre),
            self.monde.floating_box(fenetre),
        ) else {
            return;
        };
        let libre = self.beside_the_others(ecran, boite, fenetre);
        if libre != boite {
            self.monde.set_floating_box(fenetre, libre);
            self.bring_active();
        }
    }

    /// How fast the window in hand takes the view along, near an edge of the
    /// monitor no other one is beyond.
    fn edge_push(&self) -> Option<(f64, f64)> {
        let tenue = self.carried()?;
        if self.monde.special_of(tenue).is_some() || self.monde.is_pinned(tenue) {
            return None;
        }
        let rang = self.mouse_output();
        if !self.monde.is_boundless(self.screen_on(rang)) || self.plane_factor(rang) != 1.0 {
            return None;
        }
        let souris = self.souris?;
        let vue: Size<f64, Logical> = self.sorties[rang].vue().to_f64();
        let ouvert = |avant, apres, v: f64| {
            let sens = if v < 0.0 { avant } else { apres };
            if v == 0.0 || self.output_beside(rang, sens).is_some() {
                0.0
            } else {
                v
            }
        };
        let x = ouvert(Sens::Gauche, Sens::Droite, push(souris.x, vue.w));
        let y = ouvert(Sens::Haut, Sens::Bas, push(souris.y, vue.h));
        (x != 0.0 || y != 0.0).then_some((x, y))
    }

    /// The window in hand came near an edge, or moved there: from now on the
    /// view goes along, until it leaves it.
    pub fn watch_carried(&mut self) {
        if self.pousse_au_bord || self.edge_push().is_none() {
            return;
        }
        let source = Timer::from_duration(IMAGE);
        let pose = self.boucle.insert_source(source, |_, (), kinesis| {
            if kinesis.push_view() {
                TimeoutAction::ToDuration(IMAGE)
            } else {
                kinesis.pousse_au_bord = false;
                TimeoutAction::Drop
            }
        });
        self.pousse_au_bord = pose.is_ok();
    }

    /// One image of the way along an edge. False when it is over.
    fn push_view(&mut self) -> bool {
        let (Some((x, y)), Some(tenue)) = (self.edge_push(), self.carried()) else {
            return false;
        };
        let dt = IMAGE.as_secs_f64();
        // Whole pixels: the window and the view keep step.
        let (dx, dy) = ((x * dt).round(), (y * dt).round());
        let rang = self.mouse_output();
        let hote = self.screen_on(rang);
        let ici = self.drift_of(rang);
        self.monde.shift(tenue, (dx, dy));
        let la = PointDuPlan {
            x: ici.x + dx,
            y: ici.y + dy,
        };
        self.sorties[rang].derive = Some((hote, la));
        let [cx, cy] = &mut self.sorties[rang].camera;
        cx.poser(cx.position + dx, 0.0);
        cy.poser(cy.position + dy, 0.0);
        self.arrange();
        true
    }

    /// The rank this number says to a person, from 1.
    pub fn rank_of(&self, numero: u32) -> Option<u32> {
        self.monde.universe_of(self.monde.host(numero))?;
        split(numero).map(|(_, rang)| rang + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closer_to_the_edge_the_faster() {
        assert_eq!(push(640.0, 1280.0), 0.0);
        assert_eq!(push(BORD, 1280.0), 0.0);
        assert!(push(10.0, 1280.0) < 0.0);
        assert!(push(2.0, 1280.0) < push(10.0, 1280.0));
        assert_eq!(push(0.0, 1280.0), -ALLURE);
        assert_eq!(push(1279.0, 1280.0), ALLURE);
    }
}
