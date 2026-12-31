//! The outputs: what clients know of the screens.
//!
//! One output per screen of the plan: the first one carries the view (the
//! camera that follows the focus), the others show their cell, fixed and
//! centered. They are born at startup (`--screens`) or live, at the request of
//! the control socket; taking one away loses no window. Two outputs may also
//! mirror the same screen of the plan, each one into its own buffer.

use anyhow::{Context, Result, bail};
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use tracing::{info, warn};

use kinesis_motion::Ressort;

use crate::ecran::Panneau;
use crate::etat::Kinesis;
use crate::surface::Surface;

/// One output of Kinesis, and what it takes to serve and to unplug it.
pub struct Sortie {
    /// Its rank among the outputs: the `KINESIS-<rang>` it is named with,
    /// and what the control socket designates it by.
    pub rang: u32,
    /// The screen of the plan it shows. Two outputs may share it: a mirror.
    pub numero: u32,
    pub poignee: Output,
    /// True for a mirror: it follows the output whose screen it shares.
    pub miroir: bool,
    /// Where it looks on the plane, gliding (QUO-23).
    pub camera: [Ressort; 2],
    /// On the free plan, how far it looks from the middle of a screen: the
    /// hand left the view there. It is forgotten once another screen shows.
    pub derive: Option<(u32, kinesis_core::Point)>,
    /// The global to remove when the screen is unplugged.
    pub global: GlobalId,
    /// Its own follow-up of the damage: each output ages its own buffers.
    pub degats: OutputDamageTracker,
    /// The scale and the rotation it had before a rule spoke of them: it
    /// takes them back once no rule does.
    pub avant_regle: (Option<f64>, Option<u32>),
}

impl Sortie {
    /// The name `hyprctl monitors` says.
    pub fn nom(&self) -> String {
        self.poignee.name()
    }

    /// Its scale, fractional or not.
    pub fn echelle(&self) -> f64 {
        self.poignee.current_scale().fractional_scale()
    }

    /// Its rotation or mirror.
    pub fn transform(&self) -> Transform {
        self.poignee.current_transform()
    }

    /// Its mode: the size of the panel, before rotation.
    pub fn mode(&self) -> Mode {
        self.poignee.current_mode().unwrap_or(Mode {
            size: (0, 0).into(),
            refresh: 60_000,
        })
    }

    /// The size of the panel, in pixels of the panel.
    pub fn taille(&self) -> Size<i32, Physical> {
        self.mode().size
    }

    /// The size of the plane it sees, in logical pixels: the panel, turned
    /// the way it stands, seen through its scale.
    pub fn vue(&self) -> Size<i32, Logical> {
        let taille = self.vue_pixels().to_f64();
        taille.to_logical(self.echelle()).to_i32_ceil()
    }

    /// The size of its view, in pixels: the sides of the panel, swapped by a
    /// quarter turn. The image it shows is always the size of the panel.
    pub fn vue_pixels(&self) -> Size<i32, Physical> {
        self.transform().transform_size(self.taille())
    }

    /// Where a place of its view lands in the image of the panel.
    pub fn on_panel(&self, rect: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        let tour = self.transform().invert();
        tour.transform_rect_in(rect, &self.vue_pixels())
    }

    /// Its place in the layout, in logical pixels.
    pub fn place(&self) -> Point<i32, Logical> {
        self.poignee.current_location()
    }
}

/// The Wayland output clients see, stood at this place of the layout: a real
/// screen bears the name of its connector, the others `KINESIS-<rang>`.
/// `position` is its rank among the outputs.
pub fn create_output(
    affichage: &DisplayHandle,
    surface: &Surface,
    position: usize,
    rang: u32,
    place: Point<i32, Logical>,
) -> (Output, GlobalId) {
    let fiche = surface.panel(position).cloned().unwrap_or_else(|| Panneau {
        nom: format!("KINESIS-{rang}"),
        fabricant: "Kinesis".into(),
        modele: "Bac à sable".into(),
        serie: rang.to_string(),
        ..Panneau::default()
    });
    let sortie = Output::new(
        fiche.nom,
        PhysicalProperties {
            size: fiche.millimetres.into(),
            subpixel: Subpixel::Unknown,
            make: fiche.fabricant,
            model: fiche.modele,
            serial_number: fiche.serie,
        },
    );
    let global = sortie.create_global::<Kinesis>(affichage);
    let mode = output_mode(surface, position);
    for propose in fiche.modes {
        sortie.add_mode(propose);
    }
    sortie.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Fractional(surface.scale())),
        Some(place),
    );
    sortie.set_preferred(mode);
    (sortie, global)
}

/// The sharing of textures between clients and compositor, without a copy.
pub fn dmabuf(
    affichage: &DisplayHandle,
    surface: &mut Surface,
) -> Result<(DmabufState, DmabufGlobal)> {
    let formats = surface.renderer().dmabuf_formats();
    let noeud = EGLDevice::device_for_display(surface.renderer().egl_context().display())
        .and_then(|carte| carte.try_get_render_node());
    let mut etat = DmabufState::new();
    let global = if let Ok(Some(noeud)) = noeud {
        let retour = DmabufFeedbackBuilder::new(noeud.dev_id(), formats)
            .build()
            .context("formats dmabuf")?;
        etat.create_global_with_default_feedback::<Kinesis>(affichage, &retour)
    } else {
        warn!("carte graphique non identifiée : dmabuf en version 3");
        etat.create_global::<Kinesis>(affichage, formats)
    };
    Ok((etat, global))
}

impl Kinesis {
    /// Follows a new size of the surface.
    pub fn resize_output(&mut self) {
        let mode = output_mode(&self.surface, 0);
        let echelle = Scale::Fractional(self.surface.scale());
        self.sorties[0]
            .poignee
            .change_current_state(Some(mode), None, Some(echelle), None);
        self.sorties[0].poignee.set_preferred(mode);
        // The cells follow the size of the view: we stay on its own.
        self.remeasure();
        self.aim_cameras(true);
        self.redraw();
    }

    /// The output of this rank, the way the control socket designates it.
    pub fn sortie_de_rang(&self, rang: u32) -> Option<&Sortie> {
        self.sorties.iter().find(|une| une.rang == rang)
    }

    /// The output that shows this screen of the plan; none, when it is a
    /// cell of the plane no screen looks at.
    pub fn sortie_de(&self, numero: u32) -> Option<&Sortie> {
        self.sorties.iter().find(|une| une.numero == numero)
    }

    /// The name of the output of this screen of the plan: see
    /// `monitor_rank_of`.
    pub fn monitor_name_of(&self, numero: u32) -> String {
        self.sorties[self.monitor_rank_of(numero)].nom()
    }

    /// The rank in `sorties` of the output that shows this screen, or that
    /// it waits on; 0, the main one, when it never was on any.
    pub fn monitor_rank_of(&self, numero: u32) -> usize {
        self.sorties
            .iter()
            .position(|une| une.numero == numero)
            .or_else(|| {
                let rang = self.home_of(numero)?;
                self.sorties.iter().position(|une| une.rang == rang)
            })
            .unwrap_or(0)
    }

    /// The rank in `sorties` of the output this screen shows on, or would
    /// show on: the one showing it, the one a hidden screen was last on, or
    /// for a new one the output that has the focus — the way a workspace of
    /// Hyprland keeps its monitor.
    pub fn output_for(&self, numero: u32) -> usize {
        let montre = |une: &Sortie| une.numero == numero && !une.miroir;
        let rang = |rang: u32| self.sorties.iter().position(|une| une.rang == rang);
        self.sorties
            .iter()
            .position(montre)
            .or_else(|| rang(self.home_of(numero)?))
            .or_else(|| rang(self.sortie_active))
            .unwrap_or(0)
    }

    /// The output a hidden screen waits on. An empty one waits nowhere:
    /// Hyprland would have destroyed it.
    fn home_of(&self, numero: u32) -> Option<u32> {
        // A screen counted by a monitor that is there is nowhere else.
        if let Some(nom) = self.monde.monitor_of(numero)
            && let Some(une) = self.sorties.iter().find(|une| une.nom() == nom)
        {
            return Some(une.rang);
        }
        let occupe = self.monde.occupants_of(numero) > 0;
        self.foyers.get(&numero).copied().filter(|_| occupe)
    }

    /// The rank in `sorties` of the output that has the focus.
    pub fn focused_output(&self) -> usize {
        self.output_for(self.monde.active_screen())
    }

    /// The screen of the plan the main output looks at: the active one,
    /// unless the focus is on another monitor. The first one then keeps what
    /// it showed.
    pub fn main_screen(&self) -> u32 {
        if self.focused_output() == 0 {
            self.monde.active_screen()
        } else {
            self.sorties[0].numero
        }
    }

    /// The active screen shows on its output, the main one or another.
    pub fn follow_active_screen(&mut self) {
        let actif = self.monde.active_screen();
        let rang = self.focused_output();
        self.sortie_active = self.sorties[rang].rang;
        if self.sorties[rang].numero != actif {
            self.show_on_output(rang, actif);
        }
    }

    /// Takes a screen of the plan to another output, like
    /// `moveWorkspaceToMonitor`. The output that loses it shows another one
    /// of its own, or a new one. The active screen shows on its new output
    /// and keeps the focus; another one waits there, hidden.
    pub fn move_screen_to_output(&mut self, numero: u32, vers: usize) {
        let depuis = self.output_for(numero);
        if depuis == vers {
            return;
        }
        let actif = self.monde.active_screen() == numero;
        if self.sorties[depuis].numero == numero {
            let ici = self.sorties[depuis].rang;
            let libre = |autre: &u32| self.sorties.iter().all(|une| une.numero != *autre);
            let sien = self
                .monde
                .screens()
                .map(|(autre, ..)| autre)
                .find(|autre| libre(autre) && self.home_of(*autre) == Some(ici));
            let neuf = |autre: &u32| libre(autre) && self.monde.occupants_of(*autre) == 0;
            let Some(suivant) = sien.or_else(|| (1..).find(neuf)) else {
                return;
            };
            self.monde.prepare(suivant);
            self.show_on_output(depuis, suivant);
        }
        if actif {
            // Hyprland names the screen the monitor showed until now.
            let remplace = self.describe_screen(self.sorties[vers].numero).address();
            let moniteur = self.sorties[vers].nom();
            self.dit_apres_focus("focusedmon", &format!("{moniteur},{remplace}"));
            self.dit_apres_focus("focusedmonv2", &format!("{moniteur},{remplace}"));
            self.show_on_output(vers, numero);
        }
        self.foyers.insert(numero, self.sorties[vers].rang);
        self.say_screen_moved(numero, vers);
    }

    /// Exchanges the screens two outputs show, like `swapActiveWorkspaces`.
    pub fn swap_outputs(&mut self, un: usize, autre: usize) {
        let (a, b) = (self.sorties[un].numero, self.sorties[autre].numero);
        if a == b {
            return;
        }
        // The focused monitor keeps the focus: it is the screen that changes.
        let focus = self.focused_output();
        self.show_on_output(un, b);
        self.show_on_output(autre, a);
        if focus == un || focus == autre {
            self.monde.goto(self.sorties[focus].numero);
        }
        for (ecran, vers) in [(a, autre), (b, un)] {
            self.say_screen_moved(ecran, vers);
        }
    }

    fn say_screen_moved(&mut self, numero: u32, vers: usize) {
        let moniteur = self.sorties[vers].nom();
        let nom = self.describe_screen(numero).address();
        self.dit_apres_focus("moveworkspace", &format!("{nom},{moniteur}"));
        self.dit_apres_focus("moveworkspacev2", &format!("{nom},{nom},{moniteur}"));
    }

    /// This output shows this screen, and so do its mirrors.
    fn show_on_output(&mut self, rang: usize, numero: u32) {
        let avant = self.sorties[rang].numero;
        for (place, une) in self.sorties.iter_mut().enumerate() {
            if place == rang || (une.miroir && une.numero == avant) {
                une.numero = numero;
            }
        }
        // The one that leaves will come back here.
        let rang = self.sorties[rang].rang;
        self.foyers.insert(avant, rang);
        self.foyers.insert(numero, rang);
        self.announce_scale(numero);
    }

    /// Plugs one more output in, at the bench: a real screen comes with its
    /// cable. Returns the screen of the plan it shows.
    pub fn connect_output(&mut self) -> Result<u32> {
        if !self.surface.en_memoire() {
            bail!("un écran ne s'ajoute à la main que sans fenêtre");
        }
        self.add_output()
    }

    /// Plugs a new output in: it shows the screen of the plan it showed when
    /// it left, or a new one.
    pub(crate) fn add_output(&mut self) -> Result<u32> {
        let position = self.sorties.len();
        let nom = match self.surface.panel(position) {
            Some(fiche) => fiche.nom.clone(),
            None => format!("KINESIS-{}", self.free_rank()),
        };
        let libre = |numero: u32| self.sorties.iter().all(|une| une.numero != numero);
        let siens = self.partis.remove(&nom).unwrap_or_default();
        let siens: Vec<u32> = siens
            .into_iter()
            .filter(|numero| libre(*numero) && self.monde.occupants_of(*numero) > 0)
            .collect();
        let neuf = |numero: &u32| libre(*numero) && self.monde.occupants_of(*numero) == 0;
        let numero = siens
            .first()
            .copied()
            .or_else(|| (1..).find(neuf))
            .context("aucun numéro libre")?;
        // Its screen of the plan: beside the others, in the first free cell.
        self.monde.prepare(numero);
        self.arrange();
        self.plug_output(numero, false);
        let rang = self.sorties[position].rang;
        self.foyers
            .extend(siens.into_iter().map(|numero| (numero, rang)));
        self.remeasure();
        self.apply_universes();
        Ok(self.sorties[position].numero)
    }

    /// The first rank no output has.
    fn free_rank(&self) -> u32 {
        let libre = |rang: &u32| self.sortie_de_rang(*rang).is_none();
        (1..).find(libre).unwrap_or(1)
    }

    /// Plugs a mirror in: another output showing the same screen as the one
    /// of this rank. Each output renders into its own buffer.
    pub fn mirror_output(&mut self, rang: u32) -> Result<u32> {
        if !self.surface.en_memoire() {
            bail!("un miroir ne s'ajoute à la main que sans fenêtre");
        }
        let numero = self
            .sortie_de_rang(rang)
            .map(|une| une.numero)
            .context("écran inconnu")?;
        self.plug_output(numero, true);
        Ok(numero)
    }

    /// The common part of plugging an output in: the Wayland output, its
    /// global, its buffer, its place.
    fn plug_output(&mut self, numero: u32, miroir: bool) {
        let rang = self.free_rank();
        let position = self.sorties.len();
        let bord = self.layout().loc.x + self.layout().size.w;
        let (poignee, global) = create_output(
            &self.affichage,
            &self.surface,
            position,
            rang,
            (bord, 0).into(),
        );
        let nom = poignee.name();
        let degats = OutputDamageTracker::from_output(&poignee);
        let taille = output_mode(&self.surface, position).size;
        if let Err(erreur) = self.surface.add_memory_texture(taille) {
            warn!("tampon de la sortie non créé : {erreur:#}");
        }
        // Its own background: it looks elsewhere than the others.
        match crate::rendu::Fond::new(self.surface.renderer()) {
            Ok(fond) => self.fond.push(fond),
            Err(erreur) => warn!("fond de la sortie non créé : {erreur:#}"),
        }
        let raideur = self.configuration.reglages.camera_stiffness();
        self.sorties.push(Sortie {
            rang,
            numero,
            miroir,
            camera: [Ressort::immobile(0.0, raideur); 2],
            derive: None,
            poignee,
            global,
            degats,
            avant_regle: (None, None),
        });
        self.rendus.push(Default::default());
        self.arrange_layout();
        self.remeasure();
        let place = self.sorties.len() - 1;
        let but = self.target_of(place);
        let [x, y] = &mut self.sorties[place].camera;
        x.poser(but.x, 0.0);
        y.poser(but.y, 0.0);
        self.emit_event("monitoradded", &nom);
        self.redraw();
        info!(nom, rang, numero, "écran branché");
    }

    /// Unplugs the output of this rank, at the bench.
    pub fn disconnect_output(&mut self, rang: u32) -> Result<()> {
        if !self.surface.en_memoire() {
            bail!("un écran ne se retire à la main que sans fenêtre");
        }
        let position = self
            .sorties
            .iter()
            .position(|une| une.rang == rang)
            .context("écran inconnu")?;
        self.remove_output(position)
    }

    /// Unplugs an output. Its screens wait, hidden, on another output, and
    /// come back with it, like the workspaces of Hyprland; the focus stays on
    /// a living one. A mirror leaves without touching the screen it mirrored.
    pub(crate) fn remove_output(&mut self, position: usize) -> Result<()> {
        if self.sorties.len() == 1 {
            bail!("le dernier écran ne se débranche pas");
        }
        let rang = self.sorties[position].rang;
        let nom = self.sorties[position].nom();
        let numero = self.sorties[position].numero;
        let mut partis = Vec::new();
        let miroir = self
            .sorties
            .iter()
            .filter(|une| une.numero == numero)
            .count()
            > 1;
        if !miroir {
            // Where its windows go: the screen of the first output that
            // stays.
            let (refuge, chez) = self
                .sorties
                .iter()
                .find(|une| une.numero != numero)
                .map(|une| (une.numero, une.rang))
                .context("dernier écran")?;
            let actif = self.monde.active_screen();
            if self.output_for(actif) == position {
                self.monde.goto(refuge);
                self.sortie_active = chez;
            }
            // The one it showed comes first: it will show it again.
            let caches = self.foyers.iter().filter(|(_, ou)| **ou == rang);
            let caches = caches.map(|(cache, _)| *cache).filter(|un| *un != numero);
            let siens: Vec<u32> = std::iter::once(numero)
                .chain(caches)
                .filter(|un| self.monde.occupants_of(*un) > 0)
                .collect();
            for sien in &siens {
                self.foyers.insert(*sien, chez);
                // Its windows see the scale of the output that receives them.
                partis.push(*sien);
            }
            if self.monde.occupants_of(numero) == 0 {
                self.monde.evacuate_screen(numero, refuge);
                self.monde.remove_screen(numero);
            }
        }
        self.leave_output(position);
        let sortie = self.sorties.remove(position);
        self.foyers.retain(|_, ou| *ou != sortie.rang);
        for numero in &partis {
            self.announce_scale(*numero);
        }
        if !partis.is_empty() {
            self.partis.insert(nom.clone(), partis);
        }
        self.espace.unmap_output(&sortie.poignee);
        // A mirror left alone shows the screen on its own account.
        if !sortie.miroir
            && let Some(seule) = self.sorties.iter_mut().find(|une| une.numero == numero)
        {
            seule.miroir = false;
        }
        self.fond.remove(position);
        self.rendus.remove(position);
        self.tables.lose(&nom);
        self.affichage.remove_global::<Self>(sortie.global);
        self.surface.remove_image(position);
        self.arrange_layout();
        self.emit_event("monitorremoved", &nom);
        self.remeasure();
        self.aim_cameras(true);
        self.redraw();
        info!(nom, rang, numero, "écran débranché");
        Ok(())
    }

    /// Changes this output's scale and/or its rotation or mirror. The image
    /// follows: text stays sharp, each pixel of a client falls onto one
    /// pixel of the screen.
    pub fn regler_ecran(
        &mut self,
        rang: u32,
        echelle: Option<f64>,
        transform: Option<u32>,
    ) -> Result<()> {
        if self.surface.host().is_some() {
            bail!("la session hôte règle sa fenêtre");
        }
        let position = self
            .sorties
            .iter()
            .position(|une| une.rang == rang)
            .context("écran inconnu")?;
        let transform = transform.map(parse_transform);
        let echelle = echelle.map(|echelle| Scale::Fractional(echelle.max(0.1)));
        let poignee = &self.sorties[position].poignee;
        poignee.change_current_state(None, transform, echelle, None);
        // The outputs stand side by side: the widths moved.
        self.arrange_layout();
        if echelle.is_some() || transform.is_some() {
            // The cells take the size of the largest view: it may change.
            self.arrange_layers();
            self.remeasure();
            self.aim_cameras(true);
        }
        if echelle.is_some() {
            // The clients of this screen render themselves again at the new
            // density.
            let numero = self.sorties[position].numero;
            self.announce_scale(numero);
        }
        self.redraw();
        Ok(())
    }

    /// Stands every output at its place: where its rule says, and the others
    /// side by side at the right of those, like Hyprland.
    pub(crate) fn arrange_layout(&mut self) {
        let voulue = |une: &Sortie| -> Option<Point<i32, Logical>> {
            let regle = self.configuration.regle_moniteur(&une.nom())?;
            regle.place.map(Point::from)
        };
        let voulues: Vec<_> = self.sorties.iter().map(voulue).collect();
        let bouts = self.sorties.iter().zip(&voulues);
        let mut bord = bouts
            .filter_map(|(une, place)| Some((*place)?.x + une.vue().w))
            .max()
            .unwrap_or(0);
        for (une, voulue) in self.sorties.iter().zip(voulues) {
            let place = voulue.unwrap_or_else(|| {
                let libre = bord;
                bord += une.vue().w;
                (libre, 0).into()
            });
            if place != une.place() {
                une.poignee
                    .change_current_state(None, None, None, Some(place));
            }
        }
    }

    /// Puts the monitor rules of the configuration in place (AFF-2): the
    /// one that names an output decides its scale and its rotation, and —
    /// in a session — its variable refresh rate, its color mode and its bit
    /// depth ride the decisions of the image. The rules of screens that are
    /// not there wait: `hyprctl monitors` says what was asked of them.
    pub fn apply_monitor_rules(&mut self) {
        // Which screens are lit first, and in what mode.
        self.recheck_screens(false);
        // What each output reads of its rule, decided before anything moves:
        // the scale follows the place of every output, and a rotation swaps
        // its buffer.
        let demandes: Vec<(u32, Option<f64>, Option<u32>)> = self
            .sorties
            .iter_mut()
            .filter_map(|une| {
                let regle = self.configuration.regle_moniteur(&une.nom());
                // `auto` leaves the choice to the screen.
                let echelle = regle.and_then(|regle| regle.echelle.flatten());
                let transform = regle.and_then(|regle| regle.transform);
                let la = (une.echelle(), write_transform(une.transform()));
                let (avant_echelle, avant_transform) = &mut une.avant_regle;
                let echelle = obey_or_return(echelle, la.0, avant_echelle);
                let transform = obey_or_return(transform, la.1, avant_transform);
                (echelle.is_some() || transform.is_some()).then_some((une.rang, echelle, transform))
            })
            .collect();
        for (rang, echelle, transform) in demandes {
            if let Err(erreur) = self.regler_ecran(rang, echelle, transform) {
                warn!("règle d'écran non appliquée : {erreur:#}");
            }
        }
        self.arrange_layout();
    }
}

/// What to set: what the rule says, else what was there before a rule spoke,
/// else nothing.
fn obey_or_return<T: Copy>(dit: Option<T>, la: T, avant: &mut Option<T>) -> Option<T> {
    if dit.is_some() {
        avant.get_or_insert(la);
        dit
    } else {
        avant.take()
    }
}

/// The `wl_output` number of a rotation or a mirror.
#[must_use]
pub fn parse_transform(valeur: u32) -> Transform {
    match valeur {
        1 => Transform::_90,
        2 => Transform::_180,
        3 => Transform::_270,
        4 => Transform::Flipped,
        5 => Transform::Flipped90,
        6 => Transform::Flipped180,
        7 => Transform::Flipped270,
        _ => Transform::Normal,
    }
}

/// The `wl_output` number of this transform, the way `hyprctl monitors` says
/// it.
#[must_use]
pub fn write_transform(transform: Transform) -> u32 {
    match transform {
        Transform::Normal => 0,
        Transform::_90 => 1,
        Transform::_180 => 2,
        Transform::_270 => 3,
        Transform::Flipped => 4,
        Transform::Flipped90 => 5,
        Transform::Flipped180 => 6,
        Transform::Flipped270 => 7,
    }
}

pub(crate) fn output_mode(surface: &Surface, position: usize) -> Mode {
    Mode {
        size: surface.size(position),
        refresh: surface.refresh_rate(position),
    }
}
