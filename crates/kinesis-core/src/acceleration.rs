//! The speed of the mouse, as libinput 1.33 gives it (`filter-mouse.c`,
//! `filter-low-dpi.c`, `filter-flat.c`, `filter-custom.c`), in Rust: slow
//! moves are held back, fast ones go further. Times are microseconds of the
//! kernel, speeds are units of the mouse per millisecond.

/// Past this, the move before says nothing of this one.
const SILENCE: u64 = 1_000_000;
/// What a custom curve takes for the time of a first move.
const PREMIER: u64 = 7_000;
/// The resolution of a mouse that says none.
pub const DPI: u32 = 1000;

/// `accel_profile` of Hyprland.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Profil {
    /// What libinput gives to a mouse by itself.
    #[default]
    Adaptatif,
    Plat,
    /// The speed out for each step of speed in.
    Points {
        pas: f64,
        points: Vec<f64>,
    },
}

impl Profil {
    /// `None` for what libinput refuses: it then keeps its own.
    pub fn read(texte: &str) -> Option<Self> {
        let mut mots = texte.split_whitespace();
        match mots.next() {
            None | Some("adaptive") => Some(Self::Adaptatif),
            Some("flat") => Some(Self::Plat),
            Some("custom") => {
                let nombres: Vec<f64> = mots.map(str::parse).collect::<Result<_, _>>().ok()?;
                let (&pas, points) = nombres.split_first()?;
                let juste = (0.0..=10_000.0).contains(&pas)
                    && (2..=64).contains(&points.len())
                    && points.iter().all(|point| (0.0..=10_000.0).contains(point));
                juste.then(|| Self::Points {
                    pas,
                    points: points.to_vec(),
                })
            }
            Some(_) => None,
        }
    }
}

/// The memory of one mouse.
#[derive(Debug, Clone)]
pub struct Acceleration {
    dpi: f64,
    profil: Profil,
    /// The time of the last move, and its speed.
    vu: u64,
    vitesse: f64,
    /// The time the last move took.
    duree: u64,
}

impl Acceleration {
    pub fn new(dpi: u32) -> Self {
        Self {
            dpi: f64::from(dpi),
            profil: Profil::default(),
            vu: 0,
            vitesse: 0.0,
            duree: PREMIER,
        }
    }

    /// What a move becomes, at this sensitivity (-1 to 1).
    pub fn filter(
        &mut self,
        profil: &Profil,
        sensibilite: f64,
        (x, y): (f64, f64),
        instant: u64,
    ) -> (f64, f64) {
        // Another curve starts without memory.
        if self.profil != *profil {
            *self = Self {
                profil: profil.clone(),
                ..Self::new(self.dpi as u32)
            };
        }
        let sensibilite = sensibilite.clamp(-1.0, 1.0);
        let facteur = match profil {
            Profil::Plat => (1.0 + sensibilite).max(0.005),
            Profil::Adaptatif => return self.adapt(sensibilite, (x, y), instant),
            Profil::Points { pas, points } => {
                let distance = x.hypot(y);
                if distance == 0.0 {
                    return (0.0, 0.0);
                }
                let mut duree = instant.saturating_sub(self.vu);
                if duree == 0 {
                    duree = self.duree;
                }
                if duree > SILENCE {
                    duree = PREMIER;
                }
                (self.vu, self.duree) = (instant, duree);
                let vitesse = distance / (duree as f64 / 1000.0);
                interpolate(*pas, points, vitesse) / vitesse
            }
        };
        (x * facteur, y * facteur)
    }

    fn adapt(&mut self, sensibilite: f64, (x, y): (f64, f64), instant: u64) -> (f64, f64) {
        // A fine mouse is brought back to 1000 dpi; a coarse one keeps its
        // units, and takes off earlier and higher.
        let echelle = (f64::from(DPI) / self.dpi).min(1.0);
        let reste = (self.dpi / f64::from(DPI)).min(1.0);
        let (x, y) = (x * echelle, y * echelle);
        let vitesse = match instant.checked_sub(self.vu) {
            // The clock went back.
            None => 0.0,
            Some(duree) => x.hypot(y) * 1000.0 / (duree.min(SILENCE) + 1) as f64,
        };
        let seuil = (0.4 - 0.25 * sensibilite).max(0.2) * reste;
        let sommet = (2.0 + 1.5 * sensibilite) / reste;
        let pente = 1.1 + 0.75 * sensibilite;
        let courbe = |vitesse: f64| {
            let facteur = if vitesse < 0.07 {
                10.0 * vitesse + 0.3
            } else if vitesse < seuil {
                1.0
            } else {
                pente * (vitesse - seuil) + 1.0
            };
            facteur.min(sommet)
        };
        // The mean between the last speed and this one (Simpson).
        let milieu = f64::midpoint(self.vitesse, vitesse);
        let facteur = (courbe(vitesse) + courbe(self.vitesse) + 4.0 * courbe(milieu)) / 6.0;
        (self.vu, self.vitesse) = (instant, vitesse);
        (x * facteur, y * facteur)
    }
}

/// The speed out of a custom curve; past its last point, it goes on straight.
fn interpolate(pas: f64, points: &[f64], vitesse: f64) -> f64 {
    let rang = (vitesse / pas).min((points.len() - 2) as f64) as usize;
    let (x0, x1) = (pas * rang as f64, pas * (rang + 1) as f64);
    (points[rang] * (x1 - vitesse) + points[rang + 1] * (vitesse - x0)) / pas
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The profiles as Hyprland writes them. The curves themselves are
    /// compared with the real libinput in the virtual machine
    /// (`the_mouse_goes_as_fast_as_with_libinput`).
    #[test]
    fn a_profile_is_read_as_hyprland_writes_it() {
        assert_eq!(Profil::read(""), Some(Profil::Adaptatif));
        assert_eq!(Profil::read("adaptive"), Some(Profil::Adaptatif));
        assert_eq!(Profil::read("flat"), Some(Profil::Plat));
        let points = Profil::Points {
            pas: 0.5,
            points: vec![0.0, 1.0, 3.0],
        };
        assert_eq!(Profil::read("custom 0.5 0 1 3"), Some(points));
        for faux in [
            "rapide",
            "custom",
            "custom 1 2",
            "custom 1 2 x",
            "custom -1 0 1",
        ] {
            assert_eq!(Profil::read(faux), None, "{faux}");
        }
    }

    #[test]
    fn a_slow_mouse_is_held_back_and_a_fast_one_goes_further() {
        let joue = |pas: f64| {
            let mut souris = Acceleration::new(DPI);
            let mut parcours = 0.0;
            for rang in 1..=100 {
                let instant = 5_000_000 + rang * 8_000;
                parcours += souris
                    .filter(&Profil::Adaptatif, 0.0, (pas, 0.0), instant)
                    .0;
            }
            parcours / (100.0 * pas)
        };
        assert!(joue(0.1) < 0.5, "{}", joue(0.1));
        assert!(joue(20.0) > 1.9, "{}", joue(20.0));
    }
}
