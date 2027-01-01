//! Clusters of floating windows glued edge to edge (DRI-3).
//!
//! On the free plan, a window dragged near another snaps onto it: its
//! facing edge comes at the gap the layout keeps between two tiles, and
//! its ends align with the ends of the other. Snapped windows form a
//! cluster: while one of them is dragged, the rest follows — carried
//! ahead when the drag comes toward them, sideways when it slides along
//! them, and torn off when it pulls too far. The clusters live nowhere:
//! they are recomputed at every move from the boxes alone.

use crate::{Fenetre, Rect};

/// The magnetism of the free plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Aimant {
    /// How close an edge must come to snap onto another, in pixels. Zero,
    /// nothing attracts anything.
    pub seuil: f64,
    /// The gap kept, on x, between the facing edges of two glued windows:
    /// the one the layouts leave between two tiles.
    pub ecart_x: f64,
    /// The same gap, on y.
    pub ecart_y: f64,
}

impl Aimant {
    /// The gap of this axis.
    fn ecart(&self, axe: Axe) -> f64 {
        match axe {
            Axe::X => self.ecart_x,
            Axe::Y => self.ecart_y,
        }
    }

    /// The greatest distance two glued edges may stand at: the gap,
    /// stretched by a pull that has not torn the glue yet.
    fn tendue(&self, axe: Axe) -> f64 {
        self.ecart(axe) + self.seuil
    }
}

/// The axis a glue runs across: `X` when a vertical edge of one window
/// faces a vertical edge of the other, `Y` for the horizontal edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axe {
    X,
    Y,
}

impl Axe {
    /// The other one.
    fn other(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }

    /// Where this axis lives in a `(dx, dy)` pair.
    fn rang(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
        }
    }
}

/// The range a box covers on this axis: its start, then its end.
fn portee(boite: &Rect, axe: Axe) -> (f64, f64) {
    match axe {
        Axe::X => (boite.x, boite.right()),
        Axe::Y => (boite.y, boite.bottom()),
    }
}

/// The gap between the boxes on this axis: positive when a facing pair,
/// negative when they already overlap there.
fn manque(a: &Rect, b: &Rect, axe: Axe) -> f64 {
    let (a1, a2) = portee(a, axe);
    let (b1, b2) = portee(b, axe);
    (b1 - a2).max(a1 - b2)
}

/// How much the boxes share on this axis: the strip they cover together.
fn partage(a: &Rect, b: &Rect, axe: Axe) -> f64 {
    let (a1, a2) = portee(a, axe);
    let (b1, b2) = portee(b, axe);
    (a2.min(b2) - a1.max(b1)).max(0.0)
}

/// The axis two windows are glued along, if they are: their facing edges
/// stand no farther apart than a glue stretched by a pull, they do not
/// cover each other on it, and they still share a strip of the other
/// axis — an edge in common of more than a pixel, the way the layouts
/// tell a neighbor.
fn colle(a: &Rect, b: &Rect, aimant: &Aimant) -> Option<Axe> {
    [Axe::X, Axe::Y].into_iter().find(|&axe| {
        let jeu = manque(a, b, axe);
        jeu >= 0.0 && jeu <= aimant.tendue(axe) && partage(a, b, axe.other()) > 1.0
    })
}

/// Every glue of the screen: the pairs of windows glued, and along which
/// axis.
fn aretes(fenetres: &[(Fenetre, Rect)], aimant: &Aimant) -> Vec<(usize, usize, Axe)> {
    let mut aretes = Vec::new();
    for (i, (_, a)) in fenetres.iter().enumerate() {
        for (j, (_, b)) in fenetres.iter().enumerate().skip(i + 1) {
            if let Some(axe) = colle(a, b, aimant) {
                aretes.push((i, j, axe));
            }
        }
    }
    aretes
}

/// The cluster of `menee`: it, and everything glued to it through other
/// glued ones, marked in a mask of `fenetres.len()` flags.
fn grappe_de(nombre: usize, aretes: &[(usize, usize, Axe)], menee: usize) -> Vec<bool> {
    let mut pris = vec![false; nombre];
    pris[menee] = true;
    loop {
        let mut nouveau = false;
        for &(i, j, _) in aretes {
            if pris[i] != pris[j] {
                pris[i] = true;
                pris[j] = true;
                nouveau = true;
            }
        }
        if !nouveau {
            return pris;
        }
    }
}

/// How the cluster follows the dragged one: each member takes the
/// movement of whoever drags it, less what pulls its glue apart. Pushed —
/// the drag comes toward it — or carried sideways, it keeps step; on the
/// axis of a glue being pulled, it stands, and the glue stretches until
/// it tears. The decision travels along the glue, so a push crosses a
/// whole row: the middle one shoved carries the far end with it.
fn entrainees(
    fenetres: &[(Fenetre, Rect)],
    aretes: &[(usize, usize, Axe)],
    grappe: &[bool],
    menee: usize,
    delta: (f64, f64),
) -> Vec<[f64; 2]> {
    let mut pas = vec![[0.0, 0.0]; fenetres.len()];
    let mut decide = vec![[false, false]; fenetres.len()];
    pas[menee] = [delta.0, delta.1];
    decide[menee] = [true, true];
    loop {
        let mut nouveau = false;
        for &(i, j, axe) in aretes {
            if !grappe[i] || !grappe[j] {
                continue;
            }
            for (suivie, meneur) in [(i, j), (j, i)] {
                for axe_prenue in [axe, axe.other()] {
                    let rang = axe_prenue.rang();
                    if decide[suivie] == [true, true]
                        || decide[suivie][rang]
                        || !decide[meneur][rang]
                    {
                        continue;
                    }
                    let mouvement = pas[meneur][rang];
                    // On the axis of the glue itself, only a push — or a
                    // drag that stays level — carries the follower; a
                    // pull leaves it where it stands.
                    let pris = if axe_prenue == axe {
                        let (m1, _) = portee(&fenetres[meneur].1, axe);
                        let (s1, _) = portee(&fenetres[suivie].1, axe);
                        let cote = if s1 >= m1 { 1.0 } else { -1.0 };
                        if mouvement * cote >= 0.0 {
                            mouvement
                        } else {
                            0.0
                        }
                    } else {
                        mouvement
                    };
                    pas[suivie][rang] = pris;
                    decide[suivie][rang] = true;
                    nouveau = true;
                }
            }
        }
        if !nouveau {
            return pas;
        }
    }
}

/// The best snap of the dragged box on this axis, against one other
/// window: its facing edges come at the gap the tiles keep, and each of
/// its ends aligns with each end of the other — starts together, ends
/// together, its top with their bottom, its bottom with their top. None
/// beyond the threshold; at equal distance, the first in this order wins.
fn alignement(boite: &Rect, autre: &Rect, axe: Axe, aimant: &Aimant) -> Option<f64> {
    let (d1, d2) = portee(boite, axe);
    let (a1, a2) = portee(autre, axe);
    let ecart = aimant.ecart(axe);
    [
        a1 - ecart - d2, // its end against the other's start, at the gap
        a2 + ecart - d1, // its start against the other's end, at the gap
        a1 - d1,         // their starts together
        a2 - d1,         // its start against the other's end
        a1 - d2,         // its end against the other's start
        a2 - d2,         // their ends together
    ]
    .into_iter()
    .filter(|d| d.abs() <= aimant.seuil)
    .min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

/// True if the cluster, moved by these steps, would cover one of the
/// others: snapping aligns, it never superimposes.
fn recouvrirait(fenetres: &[(Fenetre, Rect)], grappe: &[bool], pas: &[[f64; 2]]) -> bool {
    for (i, (_, boite)) in fenetres.iter().enumerate() {
        if !grappe[i] {
            continue;
        }
        let menee = boite.translate(pas[i][0], pas[i][1]);
        for (j, (_, autre)) in fenetres.iter().enumerate() {
            if grappe[j] {
                continue;
            }
            if partage(&menee, autre, Axe::X) > 0.0 && partage(&menee, autre, Axe::Y) > 0.0 {
                return true;
            }
        }
    }
    false
}

/// The best snap of this box on each axis, against every window outside
/// the cluster: the glued ones already follow it, and a glue being pulled
/// must be left to tear.
fn aimantation(
    fenetres: &[(Fenetre, Rect)],
    grappe: &[bool],
    boite: &Rect,
    aimant: &Aimant,
) -> [Option<f64>; 2] {
    let mut mieux: [Option<f64>; 2] = [None, None];
    for (i, (_, autre)) in fenetres.iter().enumerate() {
        if grappe[i] {
            continue;
        }
        for axe in [Axe::X, Axe::Y] {
            let trouve = alignement(boite, autre, axe, aimant);
            let rang = axe.rang();
            if trouve.is_some_and(|d| mieux[rang].is_none_or(|tenue| d.abs() < tenue.abs())) {
                mieux[rang] = trouve;
            }
        }
    }
    mieux
}

/// Carries `menee` by `delta`, snaps it, and has its cluster follow: the
/// one gesture the free plan makes of a drag. The glue is read from the
/// boxes before the move; a pull stretched beyond the threshold has torn
/// by the next move.
///
/// `retenue` is what the magnet had added at the previous move of the same
/// gesture, zero at the first one; the new one is returned. The window is
/// judged from where the mouse alone would have put it: a mouse going a
/// pixel at a time would otherwise be brought back at every move, and
/// never get away from an alignment.
pub(crate) fn drag(
    fenetres: &mut [(Fenetre, Rect)],
    menee: Fenetre,
    delta: (f64, f64),
    retenue: (f64, f64),
    aimant: &Aimant,
) -> (f64, f64) {
    let Some(rang) = fenetres.iter().position(|(f, _)| *f == menee) else {
        return (0.0, 0.0);
    };
    let retenue = [retenue.0, retenue.1];
    let mut libre = [delta.0 - retenue[0], delta.1 - retenue[1]];
    if aimant.seuil <= 0.0 {
        fenetres[rang].1 = fenetres[rang].1.translate(libre[0], libre[1]);
        return (0.0, 0.0);
    }
    let aretes = aretes(fenetres, aimant);
    let grappe = grappe_de(fenetres.len(), &aretes, rang);
    // The snap that glued it made the neighbor one of the cluster: it no
    // longer attracts. Until the mouse has caught up with that snap, or
    // gone back past the threshold, the glue itself holds the window.
    let mut tenue = [0.0, 0.0];
    for axe in [Axe::X, Axe::Y] {
        let r = axe.rang();
        let collee = aretes
            .iter()
            .any(|&(i, j, a)| a == axe && (i == rang || j == rang));
        if collee && libre[r] * retenue[r] < 0.0 && libre[r].abs() <= aimant.seuil {
            tenue[r] = -libre[r];
            libre[r] = 0.0;
        }
    }
    let boite = fenetres[rang].1.translate(libre[0], libre[1]);
    let mut mieux = aimantation(fenetres, &grappe, &boite, aimant);
    for r in [0, 1] {
        if tenue[r] != 0.0 {
            mieux[r] = None;
        }
    }
    let suivre = |(dx, dy): (f64, f64)| {
        let mouvement = (libre[0] + dx, libre[1] + dy);
        entrainees(fenetres, &aretes, &grappe, rang, mouvement)
    };
    // The one on y first: the candidate on x is judged with it in place,
    // so the pair finally applied is the pair last checked.
    let accepte = |d: (f64, f64)| !recouvrirait(fenetres, &grappe, &suivre(d));
    let dy = mieux[1].filter(|&d| accepte((0.0, d))).unwrap_or(0.0);
    let dx = mieux[0].filter(|&d| accepte((d, dy))).unwrap_or(0.0);
    let pas = suivre((dx, dy));
    for (i, (_, boite)) in fenetres.iter_mut().enumerate() {
        if grappe[i] {
            *boite = boite.translate(pas[i][0], pas[i][1]);
        }
    }
    (tenue[0] + dx, tenue[1] + dy)
}

/// Gives `menee` this box, and has its cluster make room: what stands wholly
/// past an edge that moves goes with it, so the glue holds and nothing gets
/// covered. An edge that comes back pulls them along, unless that would push
/// one over a window that stayed.
pub(crate) fn resize(
    fenetres: &mut [(Fenetre, Rect)],
    menee: usize,
    voulue: Rect,
    aimant: &Aimant,
) {
    let avant = std::mem::replace(&mut fenetres[menee].1, voulue);
    if aimant.seuil <= 0.0 {
        return;
    }
    // The glue as it was before.
    fenetres[menee].1 = avant;
    let aretes = aretes(fenetres, aimant);
    let grappe = grappe_de(fenetres.len(), &aretes, menee);
    fenetres[menee].1 = voulue;
    for axe in [Axe::X, Axe::Y] {
        let (debut, fin) = portee(&avant, axe);
        let (nouveau_debut, nouvelle_fin) = portee(&voulue, axe);
        for (pas, apres) in [(nouvelle_fin - fin, true), (nouveau_debut - debut, false)] {
            if pas == 0.0 {
                continue;
            }
            let pousses: Vec<bool> = (fenetres.iter().enumerate())
                .map(|(i, (_, boite))| {
                    let (d, f) = portee(boite, axe);
                    let au_dela = if apres { d >= fin } else { f <= debut };
                    i != menee && grappe[i] && au_dela
                })
                .collect();
            let mut chemin = [0.0, 0.0];
            chemin[axe.rang()] = pas;
            let recule = (pas < 0.0) == apres;
            if recule && recouvrirait(fenetres, &pousses, &vec![chemin; fenetres.len()]) {
                continue;
            }
            for (i, (_, boite)) in fenetres.iter_mut().enumerate() {
                if pousses[i] {
                    *boite = boite.translate(chemin[0], chemin[1]);
                }
            }
        }
    }
}

/// The closest place to this box where it covers no window: itself, or
/// against one of them, at the gap the tiles keep. Itself again if every
/// place is taken.
pub(crate) fn free_spot(fenetres: &[(Fenetre, Rect)], boite: Rect, aimant: &Aimant) -> Rect {
    let couvre = |a: &Rect, b: &Rect| partage(a, b, Axe::X) > 0.0 && partage(a, b, Axe::Y) > 0.0;
    let libre = |ici: &Rect| !fenetres.iter().any(|(_, autre)| couvre(ici, autre));
    if libre(&boite) {
        return boite;
    }
    let (l, h) = (boite.l, boite.h);
    let places = fenetres.iter().flat_map(|(_, autre)| {
        let droite = autre.right() + aimant.ecart_x;
        let gauche = autre.x - aimant.ecart_x - l;
        let bas = autre.bottom() + aimant.ecart_y;
        let haut = autre.y - aimant.ecart_y - h;
        // Level with its start, or with its end.
        [
            (droite, autre.y),
            (gauche, autre.y),
            (autre.x, bas),
            (autre.x, haut),
            (droite, autre.bottom() - h),
            (gauche, autre.bottom() - h),
            (autre.right() - l, bas),
            (autre.right() - l, haut),
        ]
    });
    let loin = |ici: &Rect| (ici.x - boite.x).hypot(ici.y - boite.y);
    places
        .map(|(x, y)| Rect::new(x, y, l, h))
        .filter(libre)
        .min_by(|a, b| loin(a).total_cmp(&loin(b)))
        .unwrap_or(boite)
}

#[cfg(test)]
mod essais {
    use super::*;

    /// The magnet of the tests: eight pixels of capture, the gap of the
    /// tiles between two glued windows.
    const AIMANT: Aimant = Aimant {
        seuil: 8.0,
        ecart_x: 10.0,
        ecart_y: 10.0,
    };

    /// Windows numbered from one, at these boxes.
    fn fenetres(boites: &[Rect]) -> Vec<(Fenetre, Rect)> {
        boites
            .iter()
            .enumerate()
            .map(|(i, &boite)| (Fenetre(i as u64 + 1), boite))
            .collect()
    }

    fn boite(fenetres: &[(Fenetre, Rect)], rang: usize) -> Rect {
        fenetres[rang].1
    }

    /// A row glued on x, at the gap: three windows side by side.
    fn rangee() -> Vec<(Fenetre, Rect)> {
        fenetres(&[
            Rect::new(100.0, 100.0, 100.0, 80.0),
            Rect::new(210.0, 100.0, 100.0, 80.0),
            Rect::new(320.0, 100.0, 100.0, 80.0),
        ])
    }

    #[test]
    fn a_push_crosses_a_whole_row() {
        let mut fenetres = rangee();
        drag(&mut fenetres, Fenetre(2), (25.0, 0.0), (0.0, 0.0), &AIMANT);
        // The middle one shoved carries the far end with it; the near one,
        // pulled, stands and lets the glue stretch.
        assert_eq!(boite(&fenetres, 1), Rect::new(235.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(345.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 0), Rect::new(100.0, 100.0, 100.0, 80.0));
    }

    #[test]
    fn a_lateral_drag_moves_the_row_as_a_block() {
        let mut fenetres = rangee();
        drag(&mut fenetres, Fenetre(2), (0.0, 40.0), (0.0, 0.0), &AIMANT);
        for rang in 0..3 {
            let boite = boite(&fenetres, rang);
            assert_eq!(boite.y, 140.0, "rang {rang}");
            assert_eq!(boite.x, [100.0, 210.0, 320.0][rang], "rang {rang}");
        }
    }

    #[test]
    fn a_pull_beyond_the_threshold_tears_the_glue() {
        let mut fenetres = rangee();
        // A pull the glue survives: the follower only keeps the sideways
        // part, and the glue stretches without tearing.
        drag(&mut fenetres, Fenetre(1), (-6.0, 4.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 0), Rect::new(94.0, 104.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 1), Rect::new(210.0, 104.0, 100.0, 80.0));
        // A pull too far: torn — the dragged one goes alone from now on.
        drag(&mut fenetres, Fenetre(1), (-50.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 0), Rect::new(44.0, 104.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 1), Rect::new(210.0, 104.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(320.0, 104.0, 100.0, 80.0));
        drag(&mut fenetres, Fenetre(1), (-30.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 0), Rect::new(14.0, 104.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 1), Rect::new(210.0, 104.0, 100.0, 80.0));
    }

    #[test]
    fn a_chain_tears_member_by_member() {
        let mut fenetres = rangee();
        // The first pair torn, the second one still holds its two.
        drag(&mut fenetres, Fenetre(1), (-30.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 1), Rect::new(210.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(320.0, 100.0, 100.0, 80.0));
        // Dragging the middle one pulls it off the far end, at its own
        // pace: a stretch the glue survives, then the tear.
        drag(&mut fenetres, Fenetre(2), (-6.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 1), Rect::new(204.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(320.0, 100.0, 100.0, 80.0));
        drag(&mut fenetres, Fenetre(2), (-6.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 1), Rect::new(198.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(320.0, 100.0, 100.0, 80.0));
        drag(&mut fenetres, Fenetre(2), (-50.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 1), Rect::new(148.0, 100.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 2), Rect::new(320.0, 100.0, 100.0, 80.0));
    }

    #[test]
    fn the_magnet_gives_up_rather_than_superimpose() {
        let mut fenetres = fenetres(&[
            Rect::new(396.0, 220.0, 100.0, 80.0),
            Rect::new(400.0, 200.0, 100.0, 80.0),
        ]);
        // Lining the starts up would lay the dragged one on the other.
        drag(&mut fenetres, Fenetre(1), (0.0, 0.0), (0.0, 0.0), &AIMANT);
        assert_eq!(boite(&fenetres, 0), Rect::new(396.0, 220.0, 100.0, 80.0));
    }

    #[test]
    fn a_threshold_of_zero_only_carries_the_dragged_one() {
        let mut fenetres = rangee();
        drag(
            &mut fenetres,
            Fenetre(1),
            (5.0, 6.0),
            (0.0, 0.0),
            &Aimant {
                seuil: 0.0,
                ecart_x: 10.0,
                ecart_y: 10.0,
            },
        );
        assert_eq!(boite(&fenetres, 0), Rect::new(105.0, 106.0, 100.0, 80.0));
        assert_eq!(boite(&fenetres, 1), Rect::new(210.0, 100.0, 100.0, 80.0));
    }

    #[test]
    fn growing_pushes_the_row_and_shrinking_pulls_it_back() {
        let mut fenetres = rangee();
        let avant = fenetres.clone();
        resize(
            &mut fenetres,
            0,
            Rect::new(100.0, 100.0, 140.0, 80.0),
            &AIMANT,
        );
        assert_eq!(boite(&fenetres, 1).x, 250.0);
        assert_eq!(boite(&fenetres, 2).x, 360.0);
        resize(&mut fenetres, 0, avant[0].1, &AIMANT);
        assert_eq!(fenetres, avant);
        // By its start, it is the ones before that make room.
        resize(
            &mut fenetres,
            2,
            Rect::new(300.0, 100.0, 120.0, 80.0),
            &AIMANT,
        );
        assert_eq!(boite(&fenetres, 0).x, 80.0);
        assert_eq!(boite(&fenetres, 1).x, 190.0);
    }

    #[test]
    fn a_resize_never_pulls_one_over_another() {
        // 1 2
        // 3-- 4, and 3 goes under 2.
        let mut fenetres = fenetres(&[
            Rect::new(0.0, 0.0, 100.0, 80.0),
            Rect::new(110.0, 0.0, 100.0, 200.0),
            Rect::new(0.0, 90.0, 100.0, 80.0),
        ]);
        resize(&mut fenetres, 0, Rect::new(0.0, 0.0, 60.0, 80.0), &AIMANT);
        // Pulled by 40, the second would cover the third.
        assert_eq!(boite(&fenetres, 1).x, 110.0);
        assert_eq!(boite(&fenetres, 2).x, 0.0);
    }

    #[test]
    fn a_resize_leaves_the_others_alone() {
        let mut fenetres = fenetres(&[
            Rect::new(0.0, 0.0, 100.0, 80.0),
            Rect::new(400.0, 0.0, 100.0, 80.0),
        ]);
        resize(&mut fenetres, 0, Rect::new(0.0, 0.0, 200.0, 80.0), &AIMANT);
        assert_eq!(boite(&fenetres, 1).x, 400.0);
    }

    #[test]
    fn a_newcomer_goes_beside_what_it_would_cover() {
        let fenetres = fenetres(&[Rect::new(0.0, 0.0, 100.0, 80.0)]);
        let libre = Rect::new(300.0, 0.0, 100.0, 80.0);
        assert_eq!(free_spot(&fenetres, libre, &AIMANT), libre);
        let dessus = Rect::new(40.0, 10.0, 100.0, 80.0);
        let posee = free_spot(&fenetres, dessus, &AIMANT);
        assert_eq!(posee, Rect::new(110.0, 0.0, 100.0, 80.0));
    }
}
