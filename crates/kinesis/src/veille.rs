//! The sleeping windows (DRI-5): a program one no longer needs right now is
//! closed, and its last image stays at its place. A click starts the program
//! again, in that very place.
//!
//! The image keeps the number of the window in the plan. The plan knows
//! nothing of all this: it goes on tiling, moving and focusing a window like
//! any other, and the window that wakes up takes the number back.
//!
//! The program is asked to close, never forced: one that asks whether to save
//! stays there, whole, and only a window that is really gone leaves an image.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use kinesis_core::{Etat, Fenetre as Numero};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Offscreen};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use tracing::{info, warn};

use crate::annonce::Annonce;
use crate::etat::Kinesis;
use crate::fenetres::{Cadre, Place, Suivie};
use crate::hl::Cible;
use crate::rendu::Element;

/// The longest side of a kept image, in pixels.
const COTE: usize = 1024;
/// How much of the image shows: enough to recognize it, not enough to take
/// it for the window.
const PRESENCE: f32 = 0.45;
/// What stands behind the image.
const NUIT: Color32F = Color32F::new(0.05, 0.06, 0.07, 1.0);
/// A window that did not close in that time has something to ask: it is no
/// longer going to sleep.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a program that hands its window over to another process (a
/// browser already running) is waited for.
const RELAIS: Duration = Duration::from_secs(30);

/// How to start a program again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relance {
    pub commande: Vec<String>,
    pub dossier: Option<PathBuf>,
}

/// The last image of a window, reduced: RGBA pixels.
#[derive(Debug, Clone)]
pub struct Vignette {
    pub taille: Size<i32, Logical>,
    pub pixels: Vec<u8>,
}

/// A sleeping window.
pub struct Veilleuse {
    /// The one the window had, and will have again.
    pub numero: Numero,
    pub classe: String,
    pub titre: String,
    pub relance: Relance,
    /// Its size and its image. Absent, the background alone stands there.
    image: Option<(Size<i32, Logical>, MemoryRenderBuffer)>,
    /// Told by the plan, like the one of a window.
    pub place: Option<Place>,
    /// Its rank in the pile, among the windows.
    pub hauteur: usize,
    pub bord: i32,
    pub cadre: Cadre,
    fond: Id,
    etiquette: Annonce,
    /// The program that is starting to take the place back.
    pub reveil: Option<(u32, Instant)>,
}

/// A window asked to close, to leave its image.
pub struct Coucher {
    veilleuse: Veilleuse,
    demande: Instant,
}

impl Veilleuse {
    pub fn new(
        numero: Numero,
        (classe, titre): (String, String),
        relance: Relance,
        vignette: Option<Vignette>,
    ) -> Self {
        let image = vignette.map(|vignette| {
            let tampon = MemoryRenderBuffer::from_slice(
                &vignette.pixels,
                Fourcc::Abgr8888,
                (vignette.taille.w, vignette.taille.h),
                1,
                Transform::Normal,
                None,
            );
            (vignette.taille, tampon)
        });
        let nom = if titre.is_empty() { &classe } else { &titre };
        let etiquette = Annonce::label(format!("En veille : {nom}"));
        Self {
            numero,
            classe,
            titre,
            relance,
            image,
            place: None,
            hauteur: 0,
            bord: 0,
            cadre: Cadre::default(),
            fond: Id::new(),
            etiquette,
            reveil: None,
        }
    }

    /// True while its program is starting.
    pub fn wakes_up(&self) -> bool {
        self.reveil.is_some()
    }

    /// Where it is seen, if it is.
    pub fn visible_place(&self) -> Option<Place> {
        self.place.filter(|place| !place.cachee && !place.masquee)
    }

    /// Prepares what is written on it, for the box it has.
    pub fn render_label(&mut self, echelle: f64) {
        if let Some(place) = self.place {
            let largeur = f64::from(place.boite.size.w) * echelle;
            self.etiquette.render(largeur.round() as i32, echelle);
        }
    }

    /// What draws it, from the closest to the farthest.
    pub(crate) fn elements(
        &self,
        moteur: &mut GlesRenderer,
        vue: Point<i32, Physical>,
        echelle: f64,
    ) -> Vec<Element> {
        let Some(place) = self.visible_place() else {
            return Vec::new();
        };
        let fois = Scale::from(echelle);
        let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
        let boite = Rectangle::new(
            coin - vue,
            place.boite.size.to_physical_precise_round::<_, i32>(fois),
        );
        let mut elements = Vec::new();
        let mut pose = |tampon: &MemoryRenderBuffer, coin: Point<f64, Physical>, force, taille| {
            let element = MemoryRenderBufferRenderElement::from_buffer(
                moteur,
                coin,
                tampon,
                force,
                None,
                taille,
                Kind::Unspecified,
            );
            elements.extend(element.ok().map(Element::Annonce));
        };
        if let Some((tampon, decalage)) = self.etiquette.drawing() {
            // Too small a box keeps its image alone.
            if boite.size.h > 4 * decalage.y {
                pose(tampon, (boite.loc + *decalage).to_f64(), None, None);
            }
        }
        if let Some((taille, tampon)) = &self.image {
            let (place, taille) = fit(place.boite.size, *taille);
            let coin = boite.loc.to_f64() + place.to_f64().to_physical(fois);
            pose(tampon, coin, Some(PRESENCE), Some(taille));
        }
        let bord = (f64::from(self.bord) * echelle).round() as i32;
        elements.extend(self.cadre.elements(boite, bord).map(Element::from));
        elements.push(Element::from(SolidColorRenderElement::new(
            self.fond.clone(),
            boite,
            CommitCounter::default(),
            NUIT,
            Kind::Unspecified,
        )));
        elements
    }
}

/// The biggest box of this shape inside that one, centered: its corner and
/// its size.
fn fit(
    boite: Size<i32, Logical>,
    image: Size<i32, Logical>,
) -> (Point<i32, Logical>, Size<i32, Logical>) {
    let (l, h) = (f64::from(image.w.max(1)), f64::from(image.h.max(1)));
    let part = (f64::from(boite.w) / l).min(f64::from(boite.h) / h);
    let taille = Size::from((
        ((l * part).round() as i32).clamp(1, boite.w.max(1)),
        ((h * part).round() as i32).clamp(1, boite.h.max(1)),
    ));
    let coin = Point::from(((boite.w - taille.w) / 2, (boite.h - taille.h) / 2));
    (coin, taille)
}

/// Reduces an RGBA image by a whole factor, each pixel the mean of those it
/// replaces, until its longest side fits.
fn reduce((l, h): (usize, usize), pixels: &[u8]) -> Vignette {
    let pas = l.max(h).div_ceil(COTE).max(1);
    let (petite_l, petite_h) = ((l / pas).max(1), (h / pas).max(1));
    let mut reduits = Vec::with_capacity(petite_l * petite_h * 4);
    for y in 0..petite_h {
        for x in 0..petite_l {
            let mut somme = [0_u32; 4];
            let mut nombre = 0;
            for ligne in y * pas..((y + 1) * pas).min(h) {
                for colonne in x * pas..((x + 1) * pas).min(l) {
                    let debut = (ligne * l + colonne) * 4;
                    let Some(pixel) = pixels.get(debut..debut + 4) else {
                        continue;
                    };
                    for (total, valeur) in somme.iter_mut().zip(pixel) {
                        *total += u32::from(*valeur);
                    }
                    nombre += 1;
                }
            }
            reduits.extend(somme.map(|total| (total / nombre.max(1)) as u8));
        }
    }
    Vignette {
        taille: Size::from((petite_l as i32, petite_h as i32)),
        pixels: reduits,
    }
}

/// The last image of a window, drawn apart: even hidden, it has one.
fn thumbnail(
    moteur: &mut GlesRenderer,
    suivie: &Suivie,
    place: Place,
    echelle: f64,
) -> Result<Vignette> {
    let fois = Scale::from(echelle);
    let taille: Size<i32, Physical> = place.boite.size.to_physical_precise_round(fois);
    if taille.w < 1 || taille.h < 1 {
        bail!("fenêtre sans taille");
    }
    let place = Place {
        epinglee: false,
        ..place
    };
    let coin: Point<i32, Physical> = place.boite.loc.to_physical_precise_round(fois);
    let pieces = crate::direct::fenetre_elements_sous(moteur, suivie, place, coin, echelle, true);
    let mut texture: GlesTexture =
        moteur.create_buffer(Fourcc::Abgr8888, (taille.w, taille.h).into())?;
    let mut cible = moteur.bind(&mut texture)?;
    OutputDamageTracker::new(taille, echelle, Transform::Normal)
        .render_output(moteur, &mut cible, 0, &pieces, [0.0; 4])
        .map_err(|erreur| anyhow::anyhow!("{erreur}"))?;
    let copie = moteur.copy_framebuffer(
        &cible,
        Rectangle::from_size((taille.w, taille.h).into()),
        Fourcc::Abgr8888,
    )?;
    let pixels = moteur.map_texture(&copie)?;
    Ok(reduce((taille.w as usize, taille.h as usize), pixels))
}

/// How this process was started, read while it lives.
pub fn command_of(pid: u32) -> Option<Relance> {
    let brute = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mots = brute.strip_suffix(&[0]).unwrap_or(&brute);
    let mut commande: Vec<String> = mots
        .split(|octet| *octet == 0)
        .map(|mot| String::from_utf8(mot.to_vec()).ok())
        .collect::<Option<_>>()?;
    // Some programs rewrite their command line in one piece (Chromium): its
    // spaces are then the only separators left.
    if let [seul] = commande.as_slice()
        && seul.contains(' ')
        && !Path::new(seul).exists()
    {
        commande = seul.split_whitespace().map(str::to_owned).collect();
    }
    if commande.first().is_none_or(String::is_empty) {
        return None;
    }
    let dossier = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    // A folder deleted since is said so by the system: it cannot be gone to.
    let dossier = dossier.filter(|dossier| dossier.is_dir());
    Some(Relance { commande, dossier })
}

impl Kinesis {
    /// The process that owns this window: the X11 ones say theirs
    /// themselves, their Wayland client is Xwayland.
    pub fn owner_of(&self, suivie: &Suivie) -> Option<u32> {
        match suivie.fenetre.x11_surface() {
            Some(x11) => x11.pid().or(suivie.pid_x11),
            None => u32::try_from(self.pid(suivie)).ok().filter(|pid| *pid > 0),
        }
    }

    /// Puts a window to sleep: its image and its command are taken now, while
    /// it lives, and it is asked to close.
    pub fn put_to_sleep(&mut self, cible: &Cible) -> Result<()> {
        let suivie = self.find_window(cible);
        let Some(suivie) = suivie else {
            // Nothing active, or already asleep.
            if *cible == Cible::Active {
                return Ok(());
            }
            bail!("window not found");
        };
        let numero = suivie.numero;
        let pid = self.owner_of(suivie);
        let relance = pid
            .and_then(command_of)
            .context("ce programme ne dit pas comment le relancer : il reste ouvert")?;
        let place = suivie.place.context("window not found")?;
        let noms = suivie.names();
        let echelle = self.scale();
        let rang = self.fenetres.iter().position(|f| f.numero == numero);
        let suivie = &self.fenetres[rang.context("window not found")?];
        let vignette = thumbnail(self.surface.renderer(), suivie, place, echelle)
            .inspect_err(|erreur| warn!("fenêtre en veille sans vignette : {erreur:#}"))
            .ok();
        let veilleuse = Veilleuse::new(numero, noms, relance, vignette);
        if let Some(suivie) = self.by_number(numero) {
            suivie.coucher = Some(Coucher {
                veilleuse,
                demande: Instant::now(),
            });
            suivie.ask_close();
        }
        Ok(())
    }

    /// A window is going away. If it was going to sleep, its image takes its
    /// number, and the window another one: what follows closes that one, and
    /// the plan sees nothing.
    pub fn leave_image(&mut self, numero: Numero) {
        let neuf = Numero(self.prochain + 1);
        let Some(suivie) = self.by_number(numero) else {
            return;
        };
        let Some(coucher) = suivie.coucher.take() else {
            return;
        };
        if coucher.demande.elapsed() > PATIENCE || suivie.ouverte.take().is_none() {
            return;
        }
        let adresse = suivie.event_address();
        suivie.numero = neuf;
        suivie.place = None;
        let fenetre = suivie.fenetre.clone();
        self.prochain += 1;
        self.espace.unmap_elem(&fenetre);
        self.emit_event("closewindow", &adresse);
        self.forget_foreign_window(numero);
        self.recentes.retain(|recente| *recente != numero);
        info!(classe = coucher.veilleuse.classe, "fenêtre en veille");
        self.veilleuses.push(coucher.veilleuse);
    }

    /// The sleeping window designated.
    fn find_sleeper(&self, cible: &Cible) -> Option<Numero> {
        let mut veilleuses = self.veilleuses.iter();
        let trouvee = match cible {
            Cible::Active => {
                let active = self.monde.active()?;
                veilleuses.find(|v| v.numero == active)
            }
            Cible::Numero(numero) => veilleuses.find(|v| v.numero.0 == *numero),
            Cible::Choisie(texte) => {
                let (quoi, voulu) = texte.split_once(':').unwrap_or(("class", texte));
                let motif = crate::regles::Motif::parse(voulu);
                match quoi {
                    "class" => veilleuses.find(|v| motif.matches(&v.classe)),
                    "title" => veilleuses.find(|v| motif.matches(&v.titre)),
                    _ => None,
                }
            }
        };
        trouvee.map(|v| v.numero)
    }

    /// Starts the program of a sleeping window again. Asked twice, it starts
    /// once, unless the first try died without a window, or is late to show it.
    pub fn wake_up(&mut self, cible: &Cible) -> Result<()> {
        let Some(numero) = self.find_sleeper(cible) else {
            if *cible == Cible::Active {
                return Ok(());
            }
            bail!("aucune fenêtre en veille ne répond à cette description");
        };
        let Some(rang) = self.veilleuses.iter().position(|v| v.numero == numero) else {
            return Ok(());
        };
        if let Some((pid, depuis)) = self.veilleuses[rang].reveil
            && depuis.elapsed() < RELAIS
            && (self.still_runs(pid) || depuis.elapsed() < Duration::from_secs(1))
        {
            return Ok(());
        }
        let Relance { commande, dossier } = self.veilleuses[rang].relance.clone();
        let pid = self.launch_in(&commande, Vec::new(), dossier.as_deref())?;
        self.veilleuses[rang].reveil = Some((pid, Instant::now()));
        Ok(())
    }

    fn still_runs(&mut self, pid: u32) -> bool {
        self.programmes
            .iter_mut()
            .find(|programme| programme.id() == pid)
            .is_some_and(|programme| matches!(programme.try_wait(), Ok(None)))
    }

    /// Forgets a sleeping window: its place goes to the others.
    pub fn dismiss_sleeper(&mut self, cible: &Cible) -> bool {
        let Some(numero) = self.find_sleeper(cible) else {
            return false;
        };
        self.veilleuses.retain(|v| v.numero != numero);
        self.monde.close(numero);
        self.arrange();
        true
    }

    /// The place a window that has shown nothing yet takes back, if it comes
    /// from a program woken up.
    pub fn sleeper_for(&mut self, rang: usize) -> Option<Numero> {
        if self.veilleuses.iter().all(|v| v.reveil.is_none()) {
            return None;
        }
        let suivie = &self.fenetres[rang];
        if suivie.is_dialog() {
            return None;
        }
        let (classe, titre) = suivie.names();
        let pid = self.owner_of(suivie);
        let reveils: Vec<_> = self
            .veilleuses
            .iter()
            .filter_map(|v| {
                let (lance, depuis) = v.reveil?;
                let ressemblance = (v.classe == classe, v.titre == titre);
                Some((v.numero, ressemblance, lance, depuis))
            })
            .collect();
        // The windows of one program come back in the order it likes: each
        // takes the place of the one it looks like most (QUO-12), and of the
        // first one, all being equal.
        let siennes = reveils.iter().filter(|(_, _, lance, _)| {
            pid.is_some_and(|pid| crate::etat::descends_from(pid, *lance))
        });
        if let Some((numero, ..)) = siennes
            .rev()
            .max_by_key(|(_, ressemblance, ..)| *ressemblance)
        {
            return Some(*numero);
        }
        // A program already running took the request over, and the one we
        // started is gone: the class tells whose window it is.
        reveils
            .into_iter()
            .find(|(_, (meme, _), lance, depuis)| {
                *meme && depuis.elapsed() < RELAIS && !self.still_runs(*lance)
            })
            .map(|(numero, ..)| numero)
    }

    /// The state and the size a woken window will have.
    pub fn place_kept(&self, numero: Numero) -> Option<(Etat, Size<i32, Logical>)> {
        let veilleuse = self.veilleuses.iter().find(|v| v.numero == numero)?;
        veilleuse.place.map(|place| (place.etat, place.boite.size))
    }

    /// The sleeping window under this point, above this rank of the pile.
    pub fn sleeper_beneath(
        &self,
        point: Point<f64, Logical>,
        sur: Option<usize>,
    ) -> Option<&Veilleuse> {
        self.veilleuses
            .iter()
            .filter(|v| sur.is_none_or(|sur| v.hauteur > sur))
            .filter(|v| {
                v.visible_place().is_some_and(|place| {
                    let mut boite = place.boite;
                    boite.loc -= (v.bord, v.bord).into();
                    boite.size += (2 * v.bord, 2 * v.bord).into();
                    boite.to_f64().contains(point)
                })
            })
            .max_by_key(|v| v.hauteur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_reduced_to_the_mean_of_its_pixels() {
        // Two columns, black and white, twice too wide.
        let (l, h) = (2 * COTE, 4);
        let pixels: Vec<u8> = (0..l * h)
            .flat_map(|n| [if n % 2 == 0 { 0 } else { 255 }; 4])
            .collect();
        let vignette = reduce((l, h), &pixels);
        assert_eq!(vignette.taille, Size::from((COTE as i32, 2)));
        assert_eq!(vignette.pixels.len(), COTE * 2 * 4);
        assert!(vignette.pixels.iter().all(|valeur| *valeur == 127));
    }

    #[test]
    fn an_image_keeps_its_shape_in_its_box() {
        let (coin, taille) = fit((400, 300).into(), (200, 100).into());
        assert_eq!((taille.w, taille.h), (400, 200));
        assert_eq!((coin.x, coin.y), (0, 50));
    }

    #[test]
    fn a_process_says_how_it_was_started() {
        let relance = command_of(std::process::id()).unwrap();
        assert_eq!(relance.commande, std::env::args().collect::<Vec<_>>());
        assert_eq!(relance.dossier, std::env::current_dir().ok());
        assert_eq!(command_of(u32::MAX), None);
    }
}
