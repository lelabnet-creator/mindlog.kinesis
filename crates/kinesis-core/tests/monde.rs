//! Ce que le plan promet : rien n'y bouge sans qu'on le demande.

use std::collections::{BTreeMap, BTreeSet};

use kinesis_core::tuiles::Regles;
use kinesis_core::{Case, Fenetre, Marges, Monde, Numero, Plan, Plein, Point, Rect, Sens};

const PLAN: Plan = Plan {
    largeur: 1280.0,
    hauteur: 800.0,
    ecart: 120.0,
};
const SENS: [Sens; 4] = [Sens::Gauche, Sens::Droite, Sens::Haut, Sens::Bas];
/// La bordure d'Hyprland par défaut.
const BORD: f64 = 1.0;
const MILIEU: Point = Point { x: 640.0, y: 400.0 };

struct Hasard(u64);

impl Hasard {
    fn sous(&mut self, borne: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % borne
    }
}

fn case(colonne: i32, ligne: i32) -> Case {
    Case { colonne, ligne }
}

fn cases(monde: &Monde) -> BTreeMap<Numero, Case> {
    monde.ecrans().map(|e| (e.0, e.1)).collect()
}

/// ECR-1 : aucune action automatique ne déplace un écran.
#[test]
fn rien_d_automatique_ne_deplace_un_ecran() {
    for graine in 1..=100u64 {
        let mut hasard = Hasard(graine.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut monde = Monde::new(PLAN, Regles::default());
        let mut ouvertes: Vec<Fenetre> = Vec::new();
        let mut connues = cases(&monde);
        for tour in 0..300 {
            let sens = SENS[hasard.sous(4) as usize];
            let numero = 1 + hasard.sous(8) as Numero;
            let une = ouvertes
                .get(hasard.sous(ouvertes.len().max(1) as u64) as usize)
                .copied();
            match hasard.sous(16) {
                0..4 => {
                    ouvertes.push(Fenetre(tour));
                    monde.ouvrir(Fenetre(tour), MILIEU);
                }
                4 => {
                    ouvertes.push(Fenetre(tour));
                    monde.ouvrir_flottante(Fenetre(tour), (300.0, 200.0));
                }
                5 | 6 => {
                    if let Some(une) = une {
                        monde.fermer(une);
                        ouvertes.retain(|f| *f != une);
                    }
                }
                7 => monde.aller(numero),
                8 => monde.naviguer(sens),
                9 => monde.deplacer(sens),
                10 => {
                    if let Some(une) = une {
                        monde.envoyer(une, numero);
                    }
                }
                11 => monde.flotter((400.0, 300.0), MILIEU),
                12 => monde.remplir(Plein::Entier),
                13 => monde.epingler(),
                14 => {
                    if let Some(une) = une {
                        monde.activer(une);
                        assert_eq!(monde.active(), Some(une));
                    }
                }
                _ => {
                    let hauteur = 600.0 + hasard.sous(900) as f64;
                    let barre = Marges {
                        haut: hasard.sous(60) as f64,
                        ..Marges::default()
                    };
                    monde.regler(Plan { hauteur, ..PLAN }, barre, Regles::default());
                }
            }
            // Un écran connu garde sa case ; aucune n'en porte deux.
            let maintenant = cases(&monde);
            for (numero, case) in &connues {
                assert_eq!(maintenant.get(numero), Some(case), "graine {graine}");
            }
            let occupees: BTreeSet<_> = maintenant
                .values()
                .map(|case| (case.colonne, case.ligne))
                .collect();
            assert_eq!(occupees.len(), maintenant.len());
            connues = maintenant;
            // Chaque fenêtre est à une place, et une seule.
            let mut posees: Vec<_> = monde
                .poses(Point::default())
                .iter()
                .map(|posee| posee.pose.fenetre)
                .collect();
            posees.sort();
            assert_eq!(posees, ouvertes, "graine {graine}, tour {tour}");
        }
    }
}

/// Un plan à trous : `1 . 2` sur une ligne, `3` en dessous et de travers.
fn trois_ecrans() -> Monde {
    let mut monde = Monde::new(PLAN, Regles::default());
    assert_eq!(monde.creer(case(2, 0)), Some(2));
    assert_eq!(monde.creer(case(1, 1)), Some(3));
    assert_eq!(monde.creer(case(2, 0)), None);
    // Un écran vide n'est pas un voisin : chacun a sa fenêtre.
    for numero in 1..=3 {
        monde.aller(numero);
        monde.ouvrir(Fenetre(100 + u64::from(numero)), MILIEU);
    }
    monde.aller(1);
    monde
}

fn place(monde: &Monde, fenetre: u64, vue: Point) -> Rect {
    let poses = monde.poses(vue);
    let posee = poses.iter().find(|p| p.pose.fenetre == Fenetre(fenetre));
    posee.unwrap().pose.boite
}

#[test]
fn un_ecran_vide_garde_sa_case_sans_etre_un_voisin() {
    let mut monde = trois_ecrans();
    monde.fermer(Fenetre(102));
    assert_eq!(monde.voisin(Sens::Droite), Some(3));
    monde.aller(2);
    assert_eq!(monde.case(2), Some(case(2, 0)));
}

#[test]
fn les_fleches_sautent_les_trous_et_menent_partout() {
    let mut monde = trois_ecrans();
    let mut suite = |sens| {
        monde.naviguer(sens);
        monde.actif()
    };
    assert_eq!(suite(Sens::Droite), 2);
    assert_eq!(suite(Sens::Droite), 2);
    assert_eq!(suite(Sens::Gauche), 1);
    assert_eq!(suite(Sens::Bas), 3);
    assert_eq!(suite(Sens::Droite), 2);
}

#[test]
fn les_fleches_passent_de_fenetre_en_fenetre_puis_a_l_ecran_voisin() {
    let mut monde = trois_ecrans();
    // Deux fenêtres côte à côte dans le premier écran, deux dans le second.
    for (numero, fenetres) in [(1, [1, 2]), (2, [3, 4])] {
        monde.aller(numero);
        monde.fermer(Fenetre(100 + u64::from(numero)));
        for fenetre in fenetres {
            monde.ouvrir(Fenetre(fenetre), MILIEU);
        }
    }
    monde.activer(Fenetre(1));
    let mut vues = vec![1];
    for _ in 0..3 {
        monde.naviguer(Sens::Droite);
        vues.push(monde.active().unwrap().0);
    }
    assert_eq!(vues, [1, 2, 3, 4]);
    for _ in 0..3 {
        monde.naviguer(Sens::Gauche);
        vues.push(monde.active().unwrap().0);
    }
    assert_eq!(vues[4..], [3, 2, 1]);
}

#[test]
fn une_fenetre_au_bord_passe_dans_l_ecran_voisin() {
    for flotte in [false, true] {
        let mut monde = trois_ecrans();
        monde.ouvrir(Fenetre(1), MILIEU);
        if flotte {
            monde.flotter((400.0, 300.0), MILIEU);
            // D'abord contre le bord, puis au-delà.
            monde.deplacer(Sens::Droite);
            assert_eq!(monde.ou(Fenetre(1)), Some(1));
        }
        monde.deplacer(Sens::Droite);
        assert_eq!(monde.ou(Fenetre(1)), Some(2), "flotte : {flotte}");
        assert_eq!((monde.actif(), monde.active()), (2, Some(Fenetre(1))));
        let entree = place(&monde, 1, Point::default()).x;
        assert!(entree - PLAN.origine(case(2, 0)).x < 25.0);
    }
}

#[test]
fn une_epinglee_suit_la_vue_et_revient_ou_on_la_voit() {
    let mut monde = trois_ecrans();
    monde.ouvrir_flottante(Fenetre(9), (300.0, 200.0));
    let avant = place(&monde, 9, Point::default());
    monde.epingler();
    assert_eq!(monde.active(), Some(Fenetre(9)));
    assert_eq!(
        (monde.ou(Fenetre(9)), monde.epinglee(Fenetre(9))),
        (None, true)
    );
    monde.aller(2);
    let vue = PLAN.origine(case(2, 0));
    assert_eq!(place(&monde, 9, vue), avant.decale(vue.x, vue.y));
    monde.activer(Fenetre(9));
    monde.epingler();
    assert_eq!(monde.ou(Fenetre(9)), Some(2));
    assert_eq!(place(&monde, 9, vue), avant.decale(vue.x, vue.y));
}

#[test]
fn deplacer_un_ecran_echange_les_cases_prises() {
    let mut monde = trois_ecrans();
    monde.deplacer_ecran(1, case(2, 0));
    assert_eq!(
        (monde.case(1), monde.case(2)),
        (Some(case(2, 0)), Some(case(0, 0)))
    );
    assert!(!monde.retirer_ecran(1), "l'écran actif ne se retire pas");
    assert!(!monde.retirer_ecran(3), "un écran occupé non plus");
    monde.fermer(Fenetre(103));
    assert!(monde.retirer_ecran(3));
    assert_eq!(monde.a(case(1, 1)), None);
}

#[test]
fn un_dialogue_s_ouvre_sur_son_parent() {
    let mut monde = trois_ecrans();
    monde.aller(2);
    // Le parent n'est pas dans l'écran qu'on regarde : la vue reste là.
    monde.ouvrir_sur(Fenetre(9), Fenetre(101), (300.0, 200.0));
    assert_eq!((monde.actif(), monde.ou(Fenetre(9))), (2, Some(1)));
    let milieu = |n| place(&monde, n, Point::default()).milieu();
    assert_eq!(milieu(9), milieu(101));

    // Un parent étroit, au bord : le dialogue reste entier dans l'écran.
    monde.aller(1);
    monde.ouvrir(
        Fenetre(10),
        Point {
            x: 1000.0,
            y: 400.0,
        },
    );
    monde.ouvrir_sur(Fenetre(11), Fenetre(10), (900.0, 700.0));
    assert_eq!(place(&monde, 11, Point::default()).droite(), 1280.0 - BORD);
    // Trop grand pour l'écran : son début reste visible.
    monde.mesurer(Fenetre(11), (2000.0, 900.0));
    let place = place(&monde, 11, Point::default());
    assert_eq!((place.x, place.y), (BORD, BORD));
}

#[test]
fn un_dialogue_se_voit_sur_un_plein_ecran() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.ouvrir(Fenetre(1), MILIEU);
    monde.ouvrir_flottante(Fenetre(2), (300.0, 200.0));
    monde.activer(Fenetre(1));
    monde.remplir(Plein::Entier);
    monde.ouvrir_sur(Fenetre(3), Fenetre(1), (300.0, 200.0));
    let visibles = |monde: &Monde| -> Vec<u64> {
        let poses = monde.poses(Point::default()).into_iter();
        poses
            .filter(|p| !p.pose.cachee)
            .map(|p| p.pose.fenetre.0)
            .collect()
    };
    // La flottante d'avant reste dessous, le dialogue est au-dessus.
    assert_eq!(visibles(&monde), [1, 3]);
    assert_eq!(monde.active(), Some(Fenetre(3)));
    monde.fermer(Fenetre(3));
    assert_eq!(monde.active(), Some(Fenetre(1)));
}

#[test]
fn viser_une_fenetre_ne_deplace_pas_le_clavier() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.ouvrir(Fenetre(1), MILIEU);
    monde.ouvrir(Fenetre(2), MILIEU);
    monde.aller(2);
    monde.ouvrir(Fenetre(3), MILIEU);
    let avant = (monde.actif(), monde.active());
    let visee = monde.viser(Fenetre(1)).unwrap();
    assert_eq!(monde.active(), Some(Fenetre(1)));
    monde.revenir(visee);
    assert_eq!((monde.actif(), monde.active()), avant);
    monde.aller(1);
    assert_eq!(monde.active(), Some(Fenetre(2)));
    assert!(monde.viser(Fenetre(9)).is_none());
}

#[test]
fn un_ecran_change_de_numero_avec_ses_fenetres() {
    let mut monde = Monde::new(PLAN, Regles::default());
    monde.ouvrir(Fenetre(1), MILIEU);
    monde.aller(2);
    monde.ouvrir(Fenetre(2), MILIEU);
    assert!(!monde.renumeroter(2, 1));
    assert!(!monde.renumeroter(7, 8));
    assert!(monde.renumeroter(2, 5));
    assert_eq!((monde.actif(), monde.ou(Fenetre(2))), (5, Some(5)));
    assert_eq!(monde.ou(Fenetre(1)), Some(1));
}
