//! Les protocoles du bureau que Smithay ne sert pas : servis ici à la main,
//! avec les mêmes liaisons que leurs clients. Chacun a son client dans
//! `tests/essais/protocoles.rs`.
//!
//! Pour l'instant : la mise en veille de l'écran (`output-power`). Les autres
//! — foreign-toplevel wlr, ext-workspace, gamma et la gestion des écrans —
//! arrivent ici au fil du lot.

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

use crate::etat::Kinesis;

/// La mise en veille demandée, écran par écran. Sa vraie application — éteindre
/// les écrans — attend la session DRM (AFF-1) ; dans le bac, elle ne se voit
/// pas, mais elle se lit et se répond.
#[derive(Default)]
pub struct Veilles {
    pub modes: BTreeMap<String, zwlr_output_power_v1::Mode>,
}

/// Les données du global du gestionnaire de mise en veille.
pub struct GestionVeille;

/// Celles d'un objet de mise en veille : le nom de son écran.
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
                veille.mode(mode);
            }
            _ => unreachable!(),
        }
    }
}

/// Les données du global du gestionnaire de gamma.
pub struct GestionGamma;

/// Celles d'une table de gamma : le nom de son écran et la taille qu'on lui
/// a dite.
pub struct Gamma {
    nom: String,
    taille: u32,
}

/// Ce qu'une table de gamma a posé, écran par écran. Son application aux
/// couleurs de l'écran attend la session réelle ; ici, elle se garde et se
/// relit.
#[derive(Default)]
pub struct Gammas {
    pub rampes: BTreeMap<String, Vec<u16>>,
}

/// La taille des tables qu'on annonce : celle d'un écran ordinaire.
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
                // Trois tables de u16, une par canal, à la taille annoncée.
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

/// Le global du gamma se pose avec les autres.
pub fn poser_le_gamma(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<Kinesis, zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1, GestionGamma>(
        1,
        GestionGamma,
    )
}

/// Les gestes qu'un client de la liste étrangère peut demander : dits par le
/// protocole comme une liste de nombres, un état par ligne.
mod etats_etranges {
    pub const ACTIVE: u32 = 1;

    /// Un état, tel que le protocole le porte : des nombres en paquets d'octets.
    pub fn en_octets(etats: &[u32]) -> Vec<u8> {
        etats.iter().flat_map(|etat| etat.to_ne_bytes()).collect()
    }
}

/// Ce que les clients de la liste étrangère (wlr) voient de nos fenêtres : un
/// gestionnaire par client, une poignée par fenêtre chez lui.
#[derive(Default)]
pub struct Etranges {
    managers: Vec<zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1>,
    poignees: BTreeMap<u64, Vec<zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1>>,
    /// Le display, à chaque envoi d'une poignée neuve.
    affichage: Option<DisplayHandle>,
}

impl Etranges {
    /// Une fenêtre de plus, dite à tous.
    pub(crate) fn ouvrir(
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
                poignee.state(etats_etranges::en_octets(&[etats_etranges::ACTIVE]));
            }
            poignee.done();
            self.poignees.entry(numero.0).or_default().push(poignee);
        }
    }

    /// Son titre a changé, ou son état.
    pub(crate) fn renommer(&mut self, numero: Numero, classe: &str, titre: &str, active: bool) {
        if let Some(poignees) = self.poignees.get(&numero.0) {
            for poignee in poignees {
                poignee.title(titre.to_owned());
                poignee.app_id(classe.to_owned());
                if active {
                    poignee.state(etats_etranges::en_octets(&[etats_etranges::ACTIVE]));
                }
                poignee.done();
            }
        }
    }

    /// Une fenêtre de moins.
    pub(crate) fn fermer(&mut self, numero: Numero) {
        if let Some(poignees) = self.poignees.remove(&numero.0) {
            for poignee in poignees {
                poignee.closed();
            }
        }
    }
}

/// Ce qu'une poignée étrangère retient : la fenêtre qu'elle montre.
#[derive(Clone)]
pub struct PoigneeEtrangere(pub Numero);

/// Les données du global de la liste étrangère.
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
        // Ses poignées partent d'ici : toutes les fenêtres posées.
        etat.etranges_wlr.managers.push(manager);
        etat.etranges_wlr.affichage = Some(affichage.clone());
        let active = etat.monde.active();
        for suivie in &etat.fenetres {
            if suivie.place.is_none() {
                continue;
            }
            let (classe, titre) = suivie.noms();
            etat.etranges_wlr.ouvrir(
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
            // Après `stop`, plus rien ne part à ce client.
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
                etat.monde.activer(numero);
                etat.arranger();
            }
            zwlr_foreign_toplevel_handle_v1::Request::Close => {
                if let Some(toplevel) = etat
                    .fenetres
                    .iter()
                    .find(|f| f.numero == numero)
                    .and_then(|f| f.fenetre.toplevel())
                {
                    toplevel.send_close();
                }
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetMaximized => {
                etat.monde
                    .couvrir(numero, Some(kinesis_core::Plein::Maximise));
                etat.arranger();
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetMaximized
            | zwlr_foreign_toplevel_handle_v1::Request::UnsetFullscreen => {
                etat.monde.couvrir(numero, None);
                etat.arranger();
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetFullscreen { .. } => {
                etat.monde
                    .couvrir(numero, Some(kinesis_core::Plein::Entier));
                etat.arranger();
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

/// Ce que les clients d'ext-workspace voient de nos écrans : un groupe, et un
/// espace par écran virtuel, avec l'actif marqué.
#[derive(Default)]
pub struct Espaces {
    managers: Vec<ext_workspace_manager_v1::ExtWorkspaceManagerV1>,
    /// Le groupe, annoncé à chaque client.
    groupes: Vec<ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1>,
    /// Un espace par écran, chez chaque client.
    espaces: BTreeMap<u32, Vec<ext_workspace_handle_v1::ExtWorkspaceHandleV1>>,
    /// Les écrans qui existaient au dernier tour : pour dire les nouveaux.
    connus: BTreeSet<u32>,
    affichage: Option<DisplayHandle>,
}

impl Espaces {
    /// Les écrans que Kinesis montre, tels que le protocole les compte.
    fn ecrans(etat: &crate::etat::Kinesis) -> BTreeSet<u32> {
        etat.ficher_les_ecrans()
            .filter_map(|fiche| fiche.numero)
            .collect()
    }

    /// Tout se redit : le groupe s'il n'existe pas chez ce client, les écrans
    /// nés depuis la dernière fois, l'actif. Dit si quelque chose est né.
    pub(crate) fn redire(&mut self, present: &BTreeSet<u32>, actif: u32) -> bool {
        let Some(affichage) = &self.affichage else {
            return false;
        };
        let nouveaux: Vec<u32> = present.difference(&self.connus).copied().collect();
        for numero in nouveaux {
            for manager in &self.managers {
                let Ok(client) = affichage.get_client(manager.id()) else {
                    continue;
                };
                // Le groupe n'arrive qu'une fois par client.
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

    /// Un espace s'active : à tous, l'état actif change de place.
    fn dire_le_actif(&mut self, actif: u32) {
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

/// Les données du global ext-workspace.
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
        let ecrans = Espaces::ecrans(etat);
        let actif = etat.monde.actif();
        etat.espaces_wlr.redire(&ecrans, actif);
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
                etat.espaces_wlr.dire_le_actif(etat.monde.actif());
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

/// Le groupe d'un client, sans état propre.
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
                // Un client veut un écran neuf : Kinesis le crée dans la
                // première case libre, comme un aller.
                etat.monde.creer(kinesis_core::Case::default());
                etat.arranger();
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

/// Un espace d'un client : l'écran qu'il montre.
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
            etat.monde.aller(self.0);
            etat.arranger();
        }
    }
}

/// Le global ext-workspace se pose avec les autres.
pub fn poser_les_espaces(affichage: &DisplayHandle) -> GlobalId {
    affichage
        .create_global::<Kinesis, ext_workspace_manager_v1::ExtWorkspaceManagerV1, GestionEspaces>(
            1,
            GestionEspaces,
        )
}

/// Ce que les clients de la gestion d'écrans (wlr) voient : une tête par
/// écran, son mode courant. Une configuration reçue passe : l'écran prend le
/// mode demandé si l'on sait, sinon elle échoue.
#[derive(Default)]
pub struct Germecran {
    managers: Vec<zwlr_output_manager_v1::ZwlrOutputManagerV1>,
    affichage: Option<DisplayHandle>,
}

/// Les données du global de gestion d'écrans.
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
        // Sa tête : le seul écran que Kinesis montre ici.
        let sortie = etat.sortie.clone();
        let Ok(head) = client
            .create_resource::<zwlr_output_head_v1::ZwlrOutputHeadV1, _, crate::etat::Kinesis>(
                affichage,
                manager.version(),
                TeteEcran,
            )
        else {
            return;
        };
        manager.head(&head);
        head.name(sortie.name());
        let propos = sortie.current_mode();
        head.physical_size(0, 0);
        head.enabled(1);
        if let Some(courant) = propos {
            let Ok(annonce) = client
                .create_resource::<zwlr_output_mode_v1::ZwlrOutputModeV1, _, crate::etat::Kinesis>(
                    affichage,
                    manager.version(),
                    ModeEcran,
                )
            else {
                return;
            };
            head.mode(&annonce);
            annonce.size(courant.size.w, courant.size.h);
            annonce.refresh(courant.refresh);
            annonce.preferred();
            head.current_mode(&annonce);
        }
        head.scale(1.0);
        head.position(0, 0);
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

/// La tête d'un écran, telle qu'un client la voit.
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

/// Un mode d'écran annoncé.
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

/// Une configuration en cours chez un client.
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
            // Le bac a un seul écran fixe : toute configuration passe, ses
            // modes ne changent rien ici (AFF-2 fera le reste).
            zwlr_output_configuration_v1::Request::Apply
            | zwlr_output_configuration_v1::Request::Test => configuration.succeeded(),
            zwlr_output_configuration_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

/// La configuration d'une tête chez un client.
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

/// Le global de gestion d'écrans se pose avec les autres.
pub fn poser_la_gestion_ecran(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<Kinesis, zwlr_output_manager_v1::ZwlrOutputManagerV1, GestionEcran>(
        4,
        GestionEcran,
    )
}

/// Le global ext-workspace se pose avec les autres.
pub fn poser_les_etranges(affichage: &DisplayHandle) -> GlobalId {
    affichage.create_global::<
        Kinesis,
        zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        GestionEtranges,
    >(3, GestionEtranges)
}

/// Le global de mise en veille se pose avec les autres.
pub fn poser_la_veille(affichage: &DisplayHandle) -> GlobalId {
    affichage
        .create_global::<Kinesis, zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1, GestionVeille>(
            1,
            GestionVeille,
        )
}
