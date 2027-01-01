//! The spatial groups of the free plan (DISP-10): windows that go together
//! under a name, wherever they stand, and that may have a layout of their
//! own.

use kinesis_core::tuiles::{Rangement, Refus, Regles};
use kinesis_core::{Choix, Ecran, Etat, Fenetre, GesteIlot, IlotVu, Marges, Rect, Sens};

const ECRAN: Rect = Rect::new(0.0, 0.0, 1280.0, 800.0);

fn libre() -> Regles {
    Regles {
        rangement: Rangement::Libre,
        bordure: 0.0,
        ..Regles::default()
    }
}

const A: Rect = Rect::new(100.0, 100.0, 200.0, 100.0);
const B: Rect = Rect::new(500.0, 300.0, 200.0, 100.0);
const C: Rect = Rect::new(900.0, 600.0, 200.0, 100.0);

/// Three windows far apart, the first two of the island `travail`, the
/// first one with the keyboard.
fn trois(regles: &Regles) -> Ecran {
    let mut ecran = Ecran::new(ECRAN, Marges::default(), regles);
    for (numero, boite) in [(1, A), (2, B), (3, C)] {
        ecran.open_floating(Fenetre(numero), (boite.l, boite.h), regles);
        ecran.set_floating_box(Fenetre(numero), boite);
    }
    ecran.focus(Fenetre(1));
    fais(
        &mut ecran,
        GesteIlot::Creer("travail".into(), Choix::Active),
        regles,
    );
    ecran.focus(Fenetre(2));
    fais(&mut ecran, GesteIlot::Ajouter("travail".into()), regles);
    ecran.focus(Fenetre(1));
    ecran
}

fn fais(ecran: &mut Ecran, geste: GesteIlot, regles: &Regles) {
    assert_eq!(ecran.island(&geste, regles), Ok(()), "{geste:?}");
}

fn boite(ecran: &Ecran, fenetre: u64) -> Rect {
    ecran.floating_box(Fenetre(fenetre)).unwrap()
}

fn seul(ecran: &Ecran, regles: &Regles) -> IlotVu {
    let mut ilots = ecran.islands(regles);
    assert_eq!(ilots.len(), 1);
    ilots.remove(0)
}

fn range(ecran: &mut Ecran, rangement: Rangement, regles: &Regles) {
    fais(ecran, GesteIlot::Ranger(None, Some(rangement)), regles);
}

#[test]
fn an_island_moves_whole_and_alone() {
    let regles = libre();
    let mut ecran = trois(&regles);
    let vu = seul(&ecran, &regles);
    assert_eq!(vu.nom, "travail");
    assert_eq!(vu.membres, [Fenetre(1), Fenetre(2)]);
    assert_eq!(vu.cadre, Rect::new(100.0, 100.0, 600.0, 300.0));
    assert!(vu.actif);
    fais(
        &mut ecran,
        GesteIlot::Deplacer(None, (30.0, -40.0)),
        &regles,
    );
    assert_eq!(boite(&ecran, 1), A.translate(30.0, -40.0));
    assert_eq!(boite(&ecran, 2), B.translate(30.0, -40.0));
    assert_eq!(boite(&ecran, 3), C);
}

#[test]
fn to_snap_is_not_to_group() {
    let regles = libre();
    let mut ecran = trois(&regles);
    // A window of an island, dragged, goes alone: its island is no glue.
    ecran.drag((0.0, 60.0), (0.0, 0.0), None, &regles);
    assert_eq!(boite(&ecran, 1), A.translate(0.0, 60.0));
    assert_eq!(boite(&ecran, 2), B);
    // And one glued to it is not of its island.
    ecran.set_floating_box(Fenetre(3), boite(&ecran, 1).translate(210.0, 0.0));
    ecran.drag((0.0, 15.0), (0.0, 0.0), None, &regles);
    assert_eq!(boite(&ecran, 3), A.translate(210.0, 75.0));
    assert_eq!(ecran.island_of(Fenetre(3)), None);
    assert_eq!(ecran.island_of(Fenetre(1)), Some("travail"));
}

#[test]
fn made_of_the_glued_or_of_the_seen() {
    let regles = libre();
    let mut ecran = trois(&regles);
    ecran.set_floating_box(Fenetre(3), A.translate(210.0, 0.0));
    // A window is of one island at most: these leave the other.
    let collees = GesteIlot::Creer("collées".into(), Choix::Collees);
    fais(&mut ecran, collees, &regles);
    let ilots = ecran.islands(&regles);
    assert_eq!(ilots[0].membres, [Fenetre(2)]);
    assert_eq!(ilots[1].membres, [Fenetre(1), Fenetre(3)]);
    let vues = Choix::Vues(Rect::new(0.0, 0.0, 450.0, 400.0));
    fais(&mut ecran, GesteIlot::Creer("vues".into(), vues), &regles);
    // Without any window left, an island is gone.
    let noms: Vec<_> = ecran.islands(&regles).into_iter().map(|i| i.nom).collect();
    assert_eq!(noms, ["travail", "vues"]);
}

#[test]
fn stretched_centered_renamed_dissolved() {
    let regles = libre();
    let mut ecran = trois(&regles);
    fais(&mut ecran, GesteIlot::Agrandir(None, (600.0, 0.0)), &regles);
    assert_eq!(boite(&ecran, 1), Rect::new(100.0, 100.0, 400.0, 100.0));
    assert_eq!(boite(&ecran, 2), Rect::new(900.0, 300.0, 400.0, 100.0));
    let vue = Rect::new(0.0, 0.0, 2000.0, 1000.0);
    fais(&mut ecran, GesteIlot::Centrer(None, vue), &regles);
    assert_eq!(seul(&ecran, &regles).cadre.center(), vue.center());
    fais(
        &mut ecran,
        GesteIlot::Renommer(None, "lecture".into()),
        &regles,
    );
    assert_eq!(ecran.island_of(Fenetre(2)), Some("lecture"));
    let avant = [boite(&ecran, 1), boite(&ecran, 2)];
    let dissoudre = GesteIlot::Dissoudre(Some("lecture".into()));
    fais(&mut ecran, dissoudre, &regles);
    assert_eq!(ecran.islands(&regles), []);
    assert_eq!([boite(&ecran, 1), boite(&ecran, 2)], avant);
}

#[test]
fn what_cannot_be_says_so() {
    let regles = libre();
    let mut ecran = trois(&regles);
    for geste in [
        GesteIlot::Creer("travail".into(), Choix::Active),
        GesteIlot::Creer(" ".into(), Choix::Active),
        GesteIlot::Ajouter("ailleurs".into()),
        GesteIlot::Deplacer(Some("ailleurs".into()), (1.0, 1.0)),
        GesteIlot::Renommer(None, String::new()),
    ] {
        assert!(ecran.island(&geste, &regles).is_err(), "{geste:?}");
    }
    ecran.focus(Fenetre(3));
    assert!(matches!(
        ecran.island(&GesteIlot::Retirer, &regles),
        Err(Refus::Etat(_))
    ));
    let tuiles = Regles::default();
    ecran.relayout(ECRAN, Marges::default(), &tuiles);
    let geste = GesteIlot::Dissoudre(Some("travail".into()));
    assert!(ecran.island(&geste, &tuiles).is_err());
}

#[test]
fn an_island_tiles_its_windows_in_its_frame() {
    let regles = libre();
    let mut ecran = trois(&regles);
    range(&mut ecran, Rangement::Dwindle, &regles);
    let cadre = Rect::new(100.0, 100.0, 600.0, 300.0);
    assert_eq!(boite(&ecran, 1), Rect::new(100.0, 100.0, 295.0, 300.0));
    assert_eq!(boite(&ecran, 2), Rect::new(405.0, 100.0, 295.0, 300.0));
    assert_eq!(boite(&ecran, 3), C);
    assert_eq!(seul(&ecran, &regles).rangement, Some(Rangement::Dwindle));
    // The split moves, the frame stays.
    ecran.resize((60.0, 0.0), None, &regles);
    assert_eq!(boite(&ecran, 1).l, 355.0);
    assert_eq!(boite(&ecran, 2).right(), cadre.right());
    // The two swap, inside.
    assert!(ecran.move_active(Sens::Droite, &regles));
    assert!(boite(&ecran, 1).x > boite(&ecran, 2).x);
    assert_eq!(seul(&ecran, &regles).cadre, cadre);
    // The mouse drags the whole island.
    let avant = boite(&ecran, 2);
    ecran.drag((0.0, 50.0), (0.0, 0.0), None, &regles);
    assert_eq!(boite(&ecran, 2), avant.translate(0.0, 50.0));
    // And the boxes of before come back, moved as it was.
    fais(&mut ecran, GesteIlot::Ranger(None, None), &regles);
    assert_eq!(boite(&ecran, 1), A.translate(0.0, 50.0));
    assert_eq!(boite(&ecran, 2), B.translate(0.0, 50.0));
}

#[test]
fn each_layout_serves_in_an_island() {
    let regles = libre();
    for rangement in [Rangement::Maitre, Rangement::Defilant, Rangement::Monocle] {
        let mut ecran = trois(&regles);
        ecran.focus(Fenetre(3));
        fais(&mut ecran, GesteIlot::Ajouter("travail".into()), &regles);
        let cadre = seul(&ecran, &regles).cadre;
        range(&mut ecran, rangement, &regles);
        assert_eq!(seul(&ecran, &regles).cadre, cadre, "{rangement:?}");
        let vues = ecran.placements(&regles);
        let vues: Vec<_> = vues.iter().filter(|pose| !pose.cachee).collect();
        assert!(vues.iter().any(|pose| pose.fenetre == Fenetre(3)));
        for pose in &vues {
            assert_eq!(pose.etat, Etat::Flottante);
            assert_eq!(pose.boite.clamped_to(&cadre), pose.boite, "{rangement:?}");
        }
        if rangement == Rangement::Monocle {
            assert_eq!(vues.len(), 1);
            assert_eq!(vues[0].boite, cadre);
            // Its messages speak to the island.
            assert_eq!(ecran.handle_message("focus last", &regles), Ok(()));
            assert_eq!(ecran.active(), Some(Fenetre(1)));
        }
    }
}

#[test]
fn one_that_joins_or_leaves_shares_again() {
    let regles = libre();
    let mut ecran = trois(&regles);
    range(&mut ecran, Rangement::Maitre, &regles);
    ecran.join_island("travail", Fenetre(3));
    let cadre = seul(&ecran, &regles).cadre;
    assert_eq!(boite(&ecran, 3).clamped_to(&cadre), boite(&ecran, 3));
    ecran.focus(Fenetre(1));
    fais(&mut ecran, GesteIlot::Retirer, &regles);
    assert_eq!(ecran.island_of(Fenetre(1)), None);
    ecran.close(Fenetre(2), &regles);
    assert_eq!(boite(&ecran, 3), cadre);
    ecran.close(Fenetre(3), &regles);
    assert_eq!(ecran.islands(&regles), []);
}

#[test]
fn it_comes_back_with_the_session_and_with_the_free_plan() {
    let regles = libre();
    let mut ecran = trois(&regles);
    range(&mut ecran, Rangement::Dwindle, &regles);
    let texte = serde_json::to_string(&ecran).unwrap();
    let mut rendu: Ecran = serde_json::from_str(&texte).unwrap();
    rendu.relayout(ECRAN, Marges::default(), &regles);
    assert_eq!(rendu.islands(&regles), ecran.islands(&regles));
    let avant = ecran.placements(&regles);
    assert_eq!(rendu.placements(&regles), avant);
    // Another layout for the whole screen, and back.
    let tuiles = Regles::default();
    ecran.relayout(ECRAN, Marges::default(), &tuiles);
    assert_eq!(ecran.islands(&tuiles), []);
    ecran.relayout(ECRAN, Marges::default(), &regles);
    assert_eq!(ecran.placements(&regles), avant);
}

#[test]
fn saved_it_comes_back_with_other_windows() {
    let regles = libre();
    let mut ecran = trois(&regles);
    range(&mut ecran, Rangement::Dwindle, &regles);
    ecran.resize((60.0, 0.0), None, &regles);
    let places = [boite(&ecran, 1), boite(&ecran, 2)];
    let garde = ecran.saved_island(None).unwrap();
    assert_eq!(garde.name(), "travail");
    assert_eq!(garde.windows(), [Fenetre(1), Fenetre(2)]);
    // Moved and broken since, one window gone for another.
    fais(&mut ecran, GesteIlot::Deplacer(None, (90.0, 90.0)), &regles);
    ecran.close(Fenetre(1), &regles);
    ecran.open_floating(Fenetre(4), (300.0, 300.0), &regles);
    // The two trade their numbers, which must not mix them up.
    let qui = [(Fenetre(1), Fenetre(2)), (Fenetre(2), Fenetre(4))];
    ecran.restore_island(&garde, &qui, &regles).unwrap();
    assert_eq!([boite(&ecran, 2), boite(&ecran, 4)], places);
    assert_eq!(seul(&ecran, &regles).membres, [Fenetre(2), Fenetre(4)]);
    // Only one is there: it has the frame for itself.
    let qui = [(Fenetre(2), Fenetre(4))];
    ecran.restore_island(&garde, &qui, &regles).unwrap();
    assert_eq!(boite(&ecran, 4), Rect::new(100.0, 100.0, 600.0, 300.0));
    assert_eq!(ecran.island_of(Fenetre(2)), None);
    assert!(ecran.restore_island(&garde, &[], &regles).is_err());
}

/// The state of a generator, and a number under this one.
fn tirage(graine: &mut u64, sous: u64) -> u64 {
    *graine ^= *graine << 13;
    *graine ^= *graine >> 7;
    *graine ^= *graine << 17;
    *graine % sous
}

/// Whatever one does, a window is of one island at most, no window is lost,
/// and those an island tiles stay in its frame.
#[test]
fn the_islands_survive_the_gestures() {
    let regles = libre();
    let tuiles = Regles::default();
    for graine in 1..=60_u64 {
        let mut hasard = graine.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut ecran = Ecran::new(ECRAN, Marges::default(), &regles);
        let mut ouvertes: Vec<Fenetre> = Vec::new();
        for coup in 0..150_u64 {
            let mut pas = || tirage(&mut hasard, 161) as f64 - 80.0;
            let delta = (pas(), pas());
            let lequel = ouvertes.len() as u64;
            let une = (lequel > 0).then(|| ouvertes[tirage(&mut hasard, lequel) as usize]);
            let nom = format!("i{}", tirage(&mut hasard, 3));
            let geste = match tirage(&mut hasard, 20) {
                0..=2 if ouvertes.len() < 9 => {
                    let fenetre = Fenetre(coup + 1);
                    ecran.open_floating(fenetre, (200.0, 150.0), &regles);
                    ecran.push((delta.0 * 4.0, delta.1 * 4.0));
                    ouvertes.push(fenetre);
                    None
                }
                3 => {
                    if let Some(une) = une {
                        ecran.close(une, &regles);
                        ouvertes.retain(|f| *f != une);
                    }
                    None
                }
                4 | 5 => {
                    une.into_iter().for_each(|une| ecran.focus(une));
                    None
                }
                6 => {
                    ecran.resize(delta, None, &regles);
                    None
                }
                7 | 8 => {
                    ecran.drag(delta, (0.0, 0.0), None, &regles);
                    None
                }
                9 => {
                    if let Some(une) = une {
                        ecran.toggle_group(une, une_place(&ecran, une), &regles);
                    }
                    None
                }
                10 => {
                    ecran.move_active(Sens::Droite, &regles);
                    ecran.swap(Sens::Bas, &regles);
                    None
                }
                11 => {
                    ecran.relayout(ECRAN, Marges::default(), &tuiles);
                    ecran.relayout(ECRAN, Marges::default(), &regles);
                    None
                }
                12 => Some(GesteIlot::Creer(nom, Choix::Active)),
                13 => Some(GesteIlot::Creer(nom, Choix::Vues(ECRAN))),
                14 => Some(GesteIlot::Ajouter(nom)),
                15 => Some(GesteIlot::Retirer),
                16 => Some(GesteIlot::Agrandir(None, delta)),
                17 => Some(GesteIlot::Centrer(None, ECRAN)),
                _ => {
                    let rang = tirage(&mut hasard, Rangement::TOUS.len() as u64);
                    Some(GesteIlot::Ranger(
                        None,
                        Some(Rangement::TOUS[rang as usize]),
                    ))
                }
            };
            if let Some(geste) = &geste {
                // Refused or not, the rest must hold.
                let _ = ecran.island(geste, &regles);
            }
            let ou = format!("graine {graine}, coup {coup}, {geste:?}");
            let poses = ecran.placements(&regles);
            assert_eq!(poses.len(), ouvertes.len(), "{ou}");
            let mut vues = Vec::new();
            for ilot in ecran.islands(&regles) {
                assert!(!ilot.membres.is_empty(), "{ou}");
                for membre in ilot.membres {
                    assert!(!vues.contains(&membre), "{ou}");
                    vues.push(membre);
                    let boite = ecran.floating_box(membre).expect(&ou);
                    assert!(boite.l >= 1.0 && boite.h >= 1.0, "{ou} {boite:?}");
                    if matches!(ilot.rangement, None | Some(Rangement::Defilant)) {
                        continue;
                    }
                    let autour = ilot.cadre.inset((-1.0).into());
                    assert_eq!(boite.clamped_to(&autour), boite, "{ou} {:?}", ilot.cadre);
                }
            }
        }
    }
}

fn une_place(ecran: &Ecran, fenetre: Fenetre) -> kinesis_core::Point {
    ecran.floating_box(fenetre).unwrap_or(ECRAN).center()
}
