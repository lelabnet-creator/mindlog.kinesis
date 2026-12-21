//! Les mouvements de Kinesis.
//!
//! Un ressort amorti au point critique, résolu exactement plutôt que pas à
//! pas : la trajectoire ne dépend pas de la fréquence d'affichage. Changer la
//! cible en plein mouvement garde la position et la vitesse, donc aucun saut.

#![forbid(unsafe_code)]

/// Une valeur animée par un ressort amorti au point critique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ressort {
    pub position: f64,
    pub vitesse: f64,
    pub cible: f64,
    /// Pulsation propre, en rad/s : plus elle est grande, plus c'est vif.
    pub raideur: f64,
}

impl Ressort {
    /// Un ressort au repos.
    #[must_use]
    pub fn immobile(position: f64, raideur: f64) -> Self {
        Self {
            position,
            vitesse: 0.0,
            cible: position,
            raideur,
        }
    }

    /// Avance de `dt` secondes.
    pub fn avancer(&mut self, dt: f64) {
        let ecart = self.position - self.cible;
        let elan = self.vitesse + self.raideur * ecart;
        let chute = (-self.raideur * dt).exp();
        self.position = self.cible + (ecart + elan * dt) * chute;
        self.vitesse = (self.vitesse - self.raideur * elan * dt) * chute;
    }

    /// Pose la valeur sans animation, avec la vitesse donnée.
    pub fn poser(&mut self, position: f64, vitesse: f64) {
        self.position = position;
        self.vitesse = vitesse;
        self.cible = position;
    }

    /// Vrai quand le mouvement n'est plus visible : moins d'un dixième de
    /// pixel à parcourir, presque sans vitesse.
    #[must_use]
    pub fn arrive(&self) -> bool {
        (self.position - self.cible).abs() < 0.1 && self.vitesse.abs() < 1.0
    }

    /// Termine le mouvement s'il n'est plus visible, et dit s'il est fini.
    pub fn conclure(&mut self) -> bool {
        let fini = self.arrive();
        if fini {
            self.position = self.cible;
            self.vitesse = 0.0;
        }
        fini
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jouer(mut ressort: Ressort, hz: u32, secondes: f64) -> Ressort {
        let images = (secondes * f64::from(hz)).round() as u32;
        for _ in 0..images {
            ressort.avancer(1.0 / f64::from(hz));
        }
        ressort
    }

    #[test]
    fn meme_trajet_a_60_et_144_hz() {
        let depart = Ressort {
            cible: 1400.0,
            ..Ressort::immobile(0.0, 12.0)
        };
        for dixiemes in 1..10 {
            let t = f64::from(dixiemes) / 10.0;
            let (a, b) = (jouer(depart, 60, t), jouer(depart, 144, t));
            // Les deux fréquences ne tombent pas toujours sur le même instant :
            // au plus une demi-image d'écart de temps, comparée à la vitesse.
            let tolerance = 1.0 + a.vitesse.abs() * 0.5 / 144.0;
            assert!(
                (a.position - b.position).abs() < tolerance,
                "à {t} s : {a:?} / {b:?}"
            );
        }
    }

    #[test]
    fn arrive_sans_depasser() {
        let mut ressort = Ressort {
            cible: 1000.0,
            ..Ressort::immobile(0.0, 14.0)
        };
        for _ in 0..240 {
            ressort.avancer(1.0 / 60.0);
            assert!(ressort.position <= 1000.0 + 1e-6);
        }
        assert!(ressort.conclure());
        assert_eq!(ressort.position, 1000.0);
    }

    #[test]
    fn changer_de_cible_ne_fait_pas_sauter() {
        let mut ressort = jouer(
            Ressort {
                cible: 1000.0,
                ..Ressort::immobile(0.0, 12.0)
            },
            60,
            0.1,
        );
        let (avant, vitesse) = (ressort.position, ressort.vitesse);
        ressort.cible = -1000.0;
        ressort.avancer(0.000_1);
        // Le premier pas suit la vitesse acquise, pas la nouvelle cible.
        assert!((ressort.position - avant).abs() <= vitesse.abs() * 0.000_1 * 1.1);
        assert!((ressort.vitesse - vitesse).abs() < vitesse.abs() * 0.05 + 50.0);
    }
}
