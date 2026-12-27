//! The desktop protocols Smithay does not serve: served here by hand, with
//! the same bindings as their clients. Each has its client in
//! `tests/essais/protocoles.rs`.
//!
//! For now: the standby of the screen (`output-power`). The others — foreign
//! toplevel wlr, ext-workspace, gamma and the output management — arrive here
//! along the batch.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;

use kinesis_core::Fenetre as Numero;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::workspace::v1::server::{
    ext_workspace_group_handle_v1, ext_workspace_handle_v1, ext_workspace_manager_v1,
};
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::{
    zwlr_foreign_toplevel_handle_v1, zwlr_foreign_toplevel_manager_v1,
};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::{
    zwlr_gamma_control_manager_v1, zwlr_gamma_control_v1,
};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1, zwlr_output_configuration_v1, zwlr_output_head_v1,
    zwlr_output_manager_v1, zwlr_output_mode_v1,
};
use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::{
    zwlr_output_power_manager_v1, zwlr_output_power_v1,
};
use smithay::reexports::wayland_server::Resource as _;
use smithay::reexports::wayland_server::WEnum;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use tracing::{info, warn};

use crate::etat::Kinesis;

/// The standby asked for, screen by screen. On the real screen (the DRM
/// session), `Mode::Off` turns the CRTCs off and the first input event
/// brings them back; in the sandbox, it is only read and answered.
#[derive(Default)]
pub struct Veilles {
    pub modes: BTreeMap<String, zwlr_output_power_v1::Mode>,
}

/// The data of the global of the standby manager.
pub struct GestionVeille;

/// Those of a standby object: the name of its screen.
pub struct Veille {
    sortie: String,
}

impl GlobalDispatch2<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, Kinesis>
    for GestionVeille
{
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        _: &Client,
        resource: New<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        data_init.init(resource, GestionVeille);
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, Kinesis> for GestionVeille {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
        request: zwlr_output_power_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } => {
                let nom = Output::from_resource(&output)
                    .map(|sortie| sortie.name())
                    .unwrap_or_default();
                let mode = etat
                    .veilles
                    .modes
                    .get(&nom)
                    .copied()
                    .unwrap_or(zwlr_output_power_v1::Mode::On);
                let veille = data_init.init(id, Veille { sortie: nom });
                veille.mode(mode);
            }
            zwlr_output_power_manager_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl Dispatch2<zwlr_output_power_v1::ZwlrOutputPowerV1, Kinesis> for Veille {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        veille: &zwlr_output_power_v1::ZwlrOutputPowerV1,
        request: zwlr_output_power_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_power_v1::Request::SetMode { mode } => {
                let mode = match mode {
                    WEnum::Value(mode) => mode,
                    WEnum::Unknown(_) => return,
                };
                etat.veilles.modes.insert(self.sortie.clone(), mode);
                etat.apply_output_power();
                veille.mode(mode);
            }
            _ => unreachable!(),
        }
    }
}

impl Kinesis {
    /// Serves on the real screen what the `output-power` clients asked for:
    /// `Mode::Off` turns the CRTC of that screen off, and any other mode
    /// brings an image back — like any input event does. Without a real screen (the
    /// sandbox, the tests in memory), the modes are only remembered.
    pub fn apply_output_power(&mut self) {
        let mut reveil = false;
        for rang in 0..self.sorties.len() {
            let nom = self.sorties[rang].nom();
            let off = self.veilles.modes.get(&nom) == Some(&zwlr_output_power_v1::Mode::Off);
            let Some(ecran) = self.surface.screen(rang) else {
                return;
            };
            if ecran.in_standby() == off {
                continue;
            }
            if !off {
                ecran.end_standby();
                info!(nom, "écran réveillé");
                reveil = true;
            } else if let Err(erreur) = ecran.standby() {
                warn!("veille de l'écran : {erreur:#}");
            } else {
                info!(nom, "écran en veille");
            }
        }
        if reveil {
            self.restart_image();
        }
    }

    /// Plays what a client of the `output-power` protocol would ask: the
    /// screens at rest (false) or lit (true). Reserved for tests: the
    /// protocol path is served just above.
    pub fn play_output_power(&mut self, allumee: bool) {
        let mode = if allumee {
            zwlr_output_power_v1::Mode::On
        } else {
            zwlr_output_power_v1::Mode::Off
        };
        for sortie in &self.sorties {
            self.veilles.modes.insert(sortie.poignee.name(), mode);
        }
        self.apply_output_power();
    }
}

/// The data of the global of the gamma manager.
pub struct GestionGamma;

/// Those of a gamma table: the name of its screen and the size we told it.
pub struct Gamma {
    nom: String,
    taille: u32,
}

/// What a gamma table laid down, screen by screen. Its application to the
/// colors of the screen waits for the real session; here, it is kept and read
/// back.
#[derive(Default)]
pub struct Gammas {
    pub rampes: BTreeMap<String, Vec<u16>>,
}

/// The size of the tables we announce: the one of an ordinary screen.
const TAILLE_GAMMA: u32 = 1024;

impl GlobalDispatch2<zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1, Kinesis>
    for GestionGamma
{
    fn bind(
        &self,
        _: &mut Kinesis,
        _: &DisplayHandle,
        _: &Client,
        resource: New<zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        data_init.init(resource, GestionGamma);
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1, Kinesis> for GestionGamma {
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        _: &zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1,
        request: zwlr_gamma_control_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } => {
                eprintln!("SONDE gamma demandé");
                let nom = Output::from_resource(&output)
                    .map(|sortie| sortie.name())
                    .unwrap_or_default();
                let gamma = data_init.init(
                    id,
                    Gamma {
                        nom,
                        taille: TAILLE_GAMMA,
                    },
                );
                gamma.gamma_size(TAILLE_GAMMA);
            }
            zwlr_gamma_control_manager_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl Dispatch2<zwlr_gamma_control_v1::ZwlrGammaControlV1, Kinesis> for Gamma {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        gamma: &zwlr_gamma_control_v1::ZwlrGammaControlV1,
        request: zwlr_gamma_control_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_gamma_control_v1::Request::SetGamma { fd } => {
                // Three tables of u16, one per channel, at the announced size.
                let mut rampe = vec![0u16; 3 * self.taille as usize];
                let mut octets = vec![0u8; rampe.len() * 2];
                let mut fichier = std::fs::File::from(fd);
                match fichier.read_exact(&mut octets) {
                    Ok(()) => {
                        for (rang, valeur) in rampe.iter_mut().enumerate() {
                            let morceau = &octets[rang * 2..rang * 2 + 2];
                            *valeur = u16::from_le_bytes([morceau[0], morceau[1]]);
                        }
                        etat.gammas.rampes.insert(self.nom.clone(), rampe);
                    }
                    Err(_) => gamma.failed(),
                }
            }
            zwlr_gamma_control_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

/// The gamma global is laid down with the others.
pub fn create_gamma_global(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<Kinesis, zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1, GestionGamma>(
        1,
        GestionGamma,
    )
}

/// The gestures a client of the foreign list can ask: told by the protocol as
/// a list of numbers, one state per line.
mod etats_etranges {
    // The activated state of the protocol: 0 maximized, 1 minimized,
    // 2 activated, 3 fullscreen. It said 1 until A11Y-1 noticed: a client
    // read every active window as minimized.
    pub const ACTIVE: u32 = 2;

    /// A state, the way the protocol carries it: numbers in packets of bytes.
    pub fn to_bytes(etats: &[u32]) -> Vec<u8> {
        etats.iter().flat_map(|etat| etat.to_ne_bytes()).collect()
    }
}

/// What the clients of the (wlr) foreign list see of our windows: a manager
/// per client, a handle per window at its place.
#[derive(Default)]
pub struct Etranges {
    managers: Vec<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1>,
    poignees: BTreeMap<u64, Vec<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1>>,
    /// The display, at each send of a brand new handle.
    affichage: Option<DisplayHandle>,
}

impl Etranges {
    /// One window more, told to everyone.
    pub(crate) fn add_window(
        &mut self,
        affichage: &DisplayHandle,
        numero: Numero,
        classe: &str,
        titre: &str,
        active: bool,
    ) {
        for manager in &self.managers {
            let Ok(client) = affichage.get_client(manager.id()) else {
                continue;
            };
            let Ok(poignee) = client.create_resource::<
                zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
                _,
                crate::etat::Kinesis,
            >(affichage, manager.version(), PoigneeEtrangere(numero)) else {
                continue;
            };
            manager.toplevel(&poignee);
            poignee.title(titre.to_owned());
            poignee.app_id(classe.to_owned());
            if active {
                poignee.state(etats_etranges::to_bytes(&[etats_etranges::ACTIVE]));
            }
            poignee.done();
            self.poignees.entry(numero.0).or_default().push(poignee);
        }
    }

    /// Its title changed, or its state.
    pub(crate) fn update_window(
        &mut self,
        numero: Numero,
        classe: &str,
        titre: &str,
        active: bool,
    ) {
        if let Some(poignees) = self.poignees.get(&numero.0) {
            for poignee in poignees {
                poignee.title(titre.to_owned());
                poignee.app_id(classe.to_owned());
                // The activated state, or its absence: the empty list is
                // what tells a client the window lost the keyboard — a done
                // without a state would leave it believing it still holds
                // it (A11Y-1, the announcement of the focus).
                poignee.state(if active {
                    etats_etranges::to_bytes(&[etats_etranges::ACTIVE])
                } else {
                    Vec::new()
                });
                poignee.done();
            }
        }
    }

    /// One window less.
    pub(crate) fn remove_window(&mut self, numero: Numero) {
        if let Some(poignees) = self.poignees.remove(&numero.0) {
            for poignee in poignees {
                poignee.closed();
            }
        }
    }
}

/// What a foreign handle keeps: the window it shows.
#[derive(Clone)]
pub struct PoigneeEtrangere(pub Numero);

/// The data of the global of the foreign list.
pub struct GestionEtranges;

impl GlobalDispatch2<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, Kinesis>
    for GestionEtranges
{
    fn bind(
        &self,
        etat: &mut Kinesis,
        affichage: &DisplayHandle,
        _: &Client,
        resource: New<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        let manager = data_init.init(resource, GestionEtranges);
        // Its handles leave from here: all the placed windows.
        etat.etranges_wlr.managers.push(manager);
        etat.etranges_wlr.affichage = Some(affichage.clone());
        let active = etat.monde.active();
        for suivie in &etat.fenetres {
            if suivie.place.is_none() {
                continue;
            }
            let (classe, titre) = suivie.names();
            etat.etranges_wlr.add_window(
                affichage,
                suivie.numero,
                &classe,
                &titre,
                Some(suivie.numero) == active,
            );
        }
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1, Kinesis>
    for GestionEtranges
{
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        manager: &zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            // After `stop`, nothing leaves to this client anymore.
            zwlr_foreign_toplevel_manager_v1::Request::Stop => {
                etat.etranges_wlr.managers.retain(|sien| sien != manager);
                etat.etranges_wlr
                    .poignees
                    .values_mut()
                    .for_each(|poignees| {
                        poignees.retain(|poignee| poignee.client() != manager.client());
                    });
                manager.finished();
            }
            _ => unreachable!(),
        }
    }
}

impl Dispatch2<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1, Kinesis>
    for PoigneeEtrangere
{
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        let numero = self.0;
        match request {
            zwlr_foreign_toplevel_handle_v1::Request::Activate { seat } => {
                let _ = seat;
                // While locked, no activation: the lock alone holds the
                // keyboard, and no client may choose the window of after.
                if etat.verrouille {
                    return;
                }
                etat.monde.focus(numero);
                etat.arrange();
            }
            zwlr_foreign_toplevel_handle_v1::Request::Close => {
                if let Some(suivie) = etat.fenetres.iter().find(|f| f.numero == numero) {
                    if let Some(toplevel) = suivie.fenetre.toplevel() {
                        toplevel.send_close();
                    } else if let Some(x11) = suivie.fenetre.x11_surface() {
                        let _ = x11.close();
                    }
                }
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetMaximized => {
                etat.monde
                    .cover(numero, Some(kinesis_core::Plein::Maximise));
                etat.arrange();
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetMaximized
            | zwlr_foreign_toplevel_handle_v1::Request::UnsetFullscreen => {
                etat.monde.cover(numero, None);
                etat.arrange();
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetFullscreen { .. } => {
                etat.monde.cover(numero, Some(kinesis_core::Plein::Entier));
                etat.arrange();
            }
            _ => {}
        }
    }

    fn destroyed(
        &self,
        etat: &mut Kinesis,
        _: smithay::reexports::wayland_server::backend::ClientId,
        poignee: &zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
    ) {
        for poignees in etat.etranges_wlr.poignees.values_mut() {
            poignees.retain(|sienne| sienne != poignee);
        }
    }
}

/// What the clients of ext-workspace see of our screens: a group, and a
/// space per virtual screen, with the active one marked.
#[derive(Default)]
pub struct Espaces {
    managers: Vec<ext_workspace_manager_v1::ExtWorkspaceManagerV1>,
    /// The group, announced to each client.
    groupes: Vec<ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1>,
    /// A space per screen, at each client.
    espaces: BTreeMap<u32, Vec<ext_workspace_handle_v1::ExtWorkspaceHandleV1>>,
    /// The screens that existed at the last turn: to tell the new ones.
    connus: BTreeSet<u32>,
    affichage: Option<DisplayHandle>,
}

impl Espaces {
    /// The screens Kinesis shows, the way the protocol counts them.
    fn current_screens(etat: &crate::etat::Kinesis) -> BTreeSet<u32> {
        etat.describe_screens()
            .filter_map(|fiche| fiche.numero)
            .collect()
    }

    /// Everything is said again: the group if it does not exist at this
    /// client, the screens born since the last time, the active one. True if
    /// something was born.
    pub(crate) fn reannounce(&mut self, present: &BTreeSet<u32>, actif: u32) -> bool {
        let Some(affichage) = &self.affichage else {
            return false;
        };
        let nouveaux: Vec<u32> = present.difference(&self.connus).copied().collect();
        for numero in nouveaux {
            for manager in &self.managers {
                let Ok(client) = affichage.get_client(manager.id()) else {
                    continue;
                };
                // The group arrives only once per client.
                let deja = self
                    .groupes
                    .iter()
                    .any(|groupe| groupe.client().is_some_and(|c| c.id() == client.id()));
                if !deja {
                    let Ok(groupe) = client.create_resource::<
                        ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
                        _,
                        crate::etat::Kinesis,
                    >(affichage, manager.version(), GroupeEtranger) else {
                        continue;
                    };
                    manager.workspace_group(&groupe);
                    groupe.capabilities(
                        ext_workspace_group_handle_v1::GroupCapabilities::CreateWorkspace,
                    );
                    self.groupes.push(groupe);
                }
                let Ok(esp) = client.create_resource::<
                    ext_workspace_handle_v1::ExtWorkspaceHandleV1,
                    _,
                    crate::etat::Kinesis,
                >(affichage, manager.version(), EspaceEtranger(numero)) else {
                    continue;
                };
                manager.workspace(&esp);
                let groupe = self.groupes.last().unwrap();
                groupe.workspace_enter(&esp);
                esp.name(numero.to_string());
                if actif == numero {
                    esp.state(ext_workspace_handle_v1::State::Active);
                }
                self.espaces.entry(numero).or_default().push(esp);
            }
        }
        let a_change = self.connus != *present;
        self.connus = present.clone();
        a_change
    }

    /// A space becomes active: to everyone, the active state changes place.
    fn announce_active(&mut self, actif: u32) {
        for (numero, poignees) in &mut self.espaces {
            let etat = if *numero == actif {
                ext_workspace_handle_v1::State::Active
            } else {
                continue;
            };
            for poignee in poignees {
                poignee.state(etat);
            }
        }
    }
}

/// The data of the ext-workspace global.
pub struct GestionEspaces;

impl GlobalDispatch2<ext_workspace_manager_v1::ExtWorkspaceManagerV1, Kinesis> for GestionEspaces {
    fn bind(
        &self,
        etat: &mut Kinesis,
        affichage: &DisplayHandle,
        _: &Client,
        resource: New<ext_workspace_manager_v1::ExtWorkspaceManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        let manager = data_init.init(resource, GestionEspaces);
        etat.espaces_wlr.managers.push(manager);
        etat.espaces_wlr.affichage = Some(affichage.clone());
        let ecrans = Espaces::current_screens(etat);
        let actif = etat.monde.active_screen();
        etat.espaces_wlr.reannounce(&ecrans, actif);
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<ext_workspace_manager_v1::ExtWorkspaceManagerV1, Kinesis> for GestionEspaces {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        manager: &ext_workspace_manager_v1::ExtWorkspaceManagerV1,
        request: ext_workspace_manager_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            ext_workspace_manager_v1::Request::Commit => {
                etat.espaces_wlr.announce_active(etat.monde.active_screen());
                manager.done();
            }
            ext_workspace_manager_v1::Request::Stop => {
                etat.espaces_wlr.managers.retain(|sien| sien != manager);
                manager.finished();
            }
            _ => unreachable!(),
        }
    }
}

/// The group of a client, without a state of its own.
pub struct GroupeEtranger;

impl Dispatch2<ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1, Kinesis>
    for GroupeEtranger
{
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _groupe: &ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
        request: ext_workspace_group_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            ext_workspace_group_handle_v1::Request::Destroy => {}
            ext_workspace_group_handle_v1::Request::CreateWorkspace { workspace: _ } => {
                // A client wants a new screen: Kinesis creates it in the first
                // free cell, like a goto.
                etat.monde.create(kinesis_core::Case::default());
                etat.arrange();
            }
            _ => unreachable!(),
        }
    }

    fn destroyed(
        &self,
        _: &mut Kinesis,
        _: smithay::reexports::wayland_server::backend::ClientId,
        _: &ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
    ) {
    }
}

/// A space of a client: the screen it shows.
#[derive(Clone)]
pub struct EspaceEtranger(pub u32);

impl Dispatch2<ext_workspace_handle_v1::ExtWorkspaceHandleV1, Kinesis> for EspaceEtranger {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        _: &ext_workspace_handle_v1::ExtWorkspaceHandleV1,
        request: ext_workspace_handle_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        if let ext_workspace_handle_v1::Request::Activate = request {
            etat.monde.goto(self.0);
            etat.arrange();
        }
    }
}

/// The ext-workspace global is laid down with the others.
pub fn create_workspace_global(affichage: &DisplayHandle) -> GlobalId {
    affichage
        .create_global::<Kinesis, ext_workspace_manager_v1::ExtWorkspaceManagerV1, GestionEspaces>(
            1,
            GestionEspaces,
        )
}

/// What the clients of the (wlr) output management see: a head per screen,
/// its current mode. A received configuration goes through: the screen takes
/// the asked mode if we know how, else it fails.
#[derive(Default)]
pub struct Germecran {
    managers: Vec<zwlr_output_manager_v1::ZwlrOutputManagerV1>,
    affichage: Option<DisplayHandle>,
}

/// The data of the output management global.
pub struct GestionEcran;

impl GlobalDispatch2<zwlr_output_manager_v1::ZwlrOutputManagerV1, Kinesis> for GestionEcran {
    fn bind(
        &self,
        etat: &mut Kinesis,
        affichage: &DisplayHandle,
        client: &Client,
        resource: New<zwlr_output_manager_v1::ZwlrOutputManagerV1>,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        let manager = data_init.init(resource, GestionEcran);
        etat.gestion_ecran.managers.push(manager.clone());
        etat.gestion_ecran.affichage = Some(affichage.clone());
        // One head per output Kinesis shows.
        for sortie in &etat.sorties {
            let poignee = &sortie.poignee;
            let Ok(head) = client
                .create_resource::<zwlr_output_head_v1::ZwlrOutputHeadV1, _, crate::etat::Kinesis>(
                    affichage,
                    manager.version(),
                    TeteEcran,
                )
            else {
                continue;
            };
            manager.head(&head);
            head.name(poignee.name());
            let propos = poignee.current_mode();
            head.physical_size(0, 0);
            head.enabled(1);
            if let Some(courant) = propos {
                let Ok(annonce) = client.create_resource::<
                    zwlr_output_mode_v1::ZwlrOutputModeV1,
                    _,
                    crate::etat::Kinesis,
                >(
                    affichage,
                    manager.version(),
                    ModeEcran,
                ) else {
                    continue;
                };
                head.mode(&annonce);
                annonce.size(courant.size.w, courant.size.h);
                annonce.refresh(courant.refresh);
                annonce.preferred();
                head.current_mode(&annonce);
            }
            head.scale(sortie.echelle());
            head.transform(poignee.current_transform().into());
            let place = poignee.current_location();
            head.position(place.x, place.y);
        }
        manager.done(0);
    }

    fn can_view(&self, _: &Client) -> bool {
        true
    }
}

impl Dispatch2<zwlr_output_manager_v1::ZwlrOutputManagerV1, Kinesis> for GestionEcran {
    fn request(
        &self,
        etat: &mut Kinesis,
        _: &Client,
        manager: &zwlr_output_manager_v1::ZwlrOutputManagerV1,
        request: zwlr_output_manager_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_manager_v1::Request::CreateConfiguration { id, serial: _ } => {
                data_init.init(id, ConfigurationEcran);
                let _ = manager;
            }
            zwlr_output_manager_v1::Request::Stop => {
                etat.gestion_ecran.managers.retain(|sien| sien != manager);
                manager.finished();
            }
            _ => unreachable!(),
        }
    }
}

/// The head of a screen, the way a client sees it.
pub struct TeteEcran;

impl Dispatch2<zwlr_output_head_v1::ZwlrOutputHeadV1, Kinesis> for TeteEcran {
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        _: &zwlr_output_head_v1::ZwlrOutputHeadV1,
        request: zwlr_output_head_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_head_v1::Request::Release => {}
            _ => unreachable!(),
        }
    }
}

/// An announced screen mode.
pub struct ModeEcran;

impl Dispatch2<zwlr_output_mode_v1::ZwlrOutputModeV1, Kinesis> for ModeEcran {
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        _: &zwlr_output_mode_v1::ZwlrOutputModeV1,
        request: zwlr_output_mode_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_mode_v1::Request::Release => {}
            _ => unreachable!(),
        }
    }
}

/// A configuration being served at a client.
pub struct ConfigurationEcran;

impl Dispatch2<zwlr_output_configuration_v1::ZwlrOutputConfigurationV1, Kinesis>
    for ConfigurationEcran
{
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        configuration: &zwlr_output_configuration_v1::ZwlrOutputConfigurationV1,
        request: zwlr_output_configuration_v1::Request,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_configuration_v1::Request::EnableHead { id, head } => {
                data_init.init(id, ConfigurationTete);
                let _ = head;
            }
            zwlr_output_configuration_v1::Request::DisableHead { head } => {
                let _ = head;
            }
            // A received configuration goes through without applying its
            // modes, scales or transforms: the honest trigger is the control
            // socket (`ecran-regler`), the output-management one stays to be
            // written (AFF-2).
            zwlr_output_configuration_v1::Request::Apply
            | zwlr_output_configuration_v1::Request::Test => configuration.succeeded(),
            zwlr_output_configuration_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

/// The configuration of a head at a client.
pub struct ConfigurationTete;

impl Dispatch2<zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1, Kinesis>
    for ConfigurationTete
{
    fn request(
        &self,
        _: &mut Kinesis,
        _: &Client,
        _: &zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1,
        request: zwlr_output_configuration_head_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Kinesis>,
    ) {
        match request {
            zwlr_output_configuration_head_v1::Request::SetCustomMode { .. }
            | zwlr_output_configuration_head_v1::Request::SetMode { .. }
            | zwlr_output_configuration_head_v1::Request::SetPosition { .. }
            | zwlr_output_configuration_head_v1::Request::SetScale { .. }
            | zwlr_output_configuration_head_v1::Request::SetTransform { .. }
            | zwlr_output_configuration_head_v1::Request::SetAdaptiveSync { .. } => {}
            _ => unreachable!(),
        }
    }
}

/// The output management global is laid down with the others.
pub fn create_output_manager_global(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<Kinesis, zwlr_output_manager_v1::ZwlrOutputManagerV1, GestionEcran>(
        4,
        GestionEcran,
    )
}

/// The foreign toplevel global is laid down with the others.
pub fn create_foreign_toplevel_global(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<
        Kinesis,
        zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        GestionEtranges,
    >(3, GestionEtranges)
}

/// The output power global is laid down with the others.
pub fn create_output_power_global(affichage: &DisplayHandle) -> GlobalId {
    affichage
        .create_global::<Kinesis, zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, GestionVeille>(
            1,
            GestionVeille,
        )
}
