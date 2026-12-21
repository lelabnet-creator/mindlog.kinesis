//! Ce que tout rangement respecte, quels que soient les gestes.

use kinesis_core::tuiles::{Coin, Orientation, Rangement, Regles};
use kinesis_core::{Ecran, Etat, Fenetre, Marges, Plein, Point, Rect, Sens};

const ZONE: Rect = Rect::new(100.0, -50.0, 1920.0, 1080.0);

struct Hasard(u64);

impl Hasard {
    fn sous(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }

    fn reel(&mut self, borne: f64) -> f64 {
        self.sous(1 << 20) as f64 / f64::from(1 << 20) * borne
    }
}

/// Les tuiles couvrent toute la zone sans se chevaucher.
fn couvrent(ecran: &Ecran, regles: &Regles, quoi: &str) {
    let nues = Regles {
        bordure: 0.0,
        entre: 0.0.into(),
        ..regles.clone()
    };
    let tuiles: Vec<Rect> = ecran
        .poses(&nues)
        .iter()
        .filter(|pose| pose.etat == Etat::Rangee)
        .map(|pose| pose.boite)
        .collect();
    if tuiles.is_empty() {
        return;
    }
    let aire: f64 = tuiles.iter().map(|t| t.l * t.h).sum();
    assert_eq!(aire, ZONE.l * ZONE.h, "{quoi} : {tuiles:?}");
    for (rang, a) in tuiles.iter().enumerate() {
        assert!(a.x >= ZONE.x && a.y >= ZONE.y, "{quoi} : {a:?} sort");
        assert!(a.droite() <= ZONE.droite() && a.bas() <= ZONE.bas());
        for b in &tuiles[rang + 1..] {
            let l = a.droite().min(b.droite()) - a.x.max(b.x);
            let h = a.bas().min(b.bas()) - a.y.max(b.y);
            assert!(l <= 0.0 || h <= 0.0, "{quoi} : {a:?} et {b:?}");
        }
    }
}

fn secouer(rangement: Rangement, graine: u64) {
    let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut regles = Regles {
        rangement,
        autour: 0.0.into(),
        ..Regles::default()
    };
    regles.dwindle.garder_sens = graine.is_multiple_of(2);
    regles.dwindle.redimension_fine = !graine.is_multiple_of(3);
    regles.maitre.redimension_fine = !graine.is_multiple_of(3);
    regles.maitre.orientation = [
        Orientation::Gauche,
        Orientation::Haut,
        Orientation::Droite,
        Orientation::Bas,
        Orientation::Centre,
    ][graine as usize % 5];
    let mut ecran = Ecran::new(ZONE, Marges::default(), &regles);
    let mut ouvertes = Vec::new();
    for tour in 0..400 {
        let sens = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas][hasard.sous(4) as usize];
        let souris = Point {
            x: ZONE.x + hasard.reel(ZONE.l),
            y: ZONE.y + hasard.reel(ZONE.h),
        };
        let geste = hasard.sous(10);
        match geste {
            0..3 if ouvertes.len() < 9 => {
                ouvertes.push(Fenetre(tour));
                ecran.ouvrir(Fenetre(tour), souris, &regles);
            }
            3 if !ouvertes.is_empty() => {
                let rang = hasard.sous(ouvertes.len() as u64) as usize;
                ecran.fermer(ouvertes.swap_remove(rang), &regles);
            }
            4 => {
                ecran.deplacer(sens, &regles);
            }
            5 => {
                ecran.echanger(sens, &regles);
            }
            6 | 7 => {
                let coin = (geste == 7).then(|| Coin {
                    gauche: hasard.sous(2) == 0,
                    haut: hasard.sous(2) == 0,
                });
                let d = (hasard.reel(400.0) - 200.0, hasard.reel(400.0) - 200.0);
                ecran.redimensionner(d, coin, &regles);
            }
            8 => ecran.flotter((500.0, 400.0), souris, &regles),
            _ => {
                if let Some(voisine) = ecran.voisine(sens) {
                    ecran.activer(voisine);
                }
            }
        }
        assert_eq!(ecran.poses(&regles).len(), ouvertes.len());
        assert_eq!(ecran.active().is_none(), ouvertes.is_empty());
        couvrent(&ecran, &regles, &format!("graine {graine}, tour {tour}"));
    }
}

#[test]
fn les_tuiles_couvrent_toujours_l_ecran() {
    for graine in 1..=60 {
        secouer(Rangement::Dwindle, graine);
        secouer(Rangement::Maitre, graine);
    }
}

fn boite(ecran: &Ecran, regles: &Regles, fenetre: u64) -> Rect {
    let poses = ecran.poses(regles);
    let pose = poses.iter().find(|pose| pose.fenetre == Fenetre(fenetre));
    pose.unwrap().boite
}

fn trois(regles: &Regles) -> Ecran {
    let mut ecran = Ecran::new(ZONE, Marges::default(), regles);
    for fenetre in 1..=3 {
        ecran.ouvrir(Fenetre(fenetre), ZONE.milieu(), regles);
    }
    ecran
}

#[test]
fn le_plein_ecran_rend_la_place_d_avant() {
    let regles = Regles::default();
    let mut ecran = trois(&regles);
    let avant = ecran.poses(&regles);
    for plein in [Plein::Entier, Plein::Maximise] {
        ecran.remplir(plein);
        assert_ne!(ecran.poses(&regles), avant);
        ecran.remplir(plein);
        assert_eq!(ecran.poses(&regles), avant);
    }
    ecran.remplir(Plein::Entier);
    assert_eq!(boite(&ecran, &regles, 3), ZONE);
}

#[test]
fn une_flottante_retrouve_sa_taille() {
    let regles = Regles::default();
    let mut ecran = trois(&regles);
    ecran.flotter((500.0, 400.0), ZONE.milieu(), &regles);
    ecran.redimensionner((60.0, 30.0), None, &regles);
    ecran.flotter((500.0, 400.0), ZONE.milieu(), &regles);
    assert_ne!(boite(&ecran, &regles, 3).l, 560.0);
    ecran.flotter((500.0, 400.0), ZONE.milieu(), &regles);
    let rendue = boite(&ecran, &regles, 3);
    assert_eq!((rendue.l, rendue.h), (560.0, 430.0));
}

#[test]
fn changer_de_rangement_ne_perd_personne() {
    let mut regles = Regles::default();
    let mut ecran = trois(&regles);
    let avant = ecran.poses(&regles).len();
    regles.rangement = Rangement::Maitre;
    ecran.disposer(ZONE, Marges::default(), &regles);
    assert_eq!(ecran.poses(&regles).len(), avant);
}
