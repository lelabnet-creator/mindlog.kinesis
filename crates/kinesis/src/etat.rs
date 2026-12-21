//! L'état du compositeur, et ce qui le fait vivre.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use kinesis_core::{Case, Plan, Point as PointDuPlan};
use kinesis_motion::Ressort;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::desktop::{PopupManager, Space, Window, WindowSurfaceType};
use smithay::input::{Seat, SeatState, keyboard::XkbConfig};
use smithay::output::Output;
use smithay::reexports::calloop::{
    EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, generic::Generic,
};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::viewporter::ViewporterState;
use tracing::{info, warn};

use crate::curseur::Curseur;
use crate::reglages::Reglages;
use crate::rendu::Fond;
use crate::session::Acces;
use crate::surface::Surface;

/// Un déplacement de la vue à la souris, bouton tenu.
pub struct Glisse {
    /// Où la souris était sur la vue au dernier mouvement.
    pub souris: Point<f64, Logical>,
    pub instant: Instant,
    /// Vitesse lissée de la vue, en pixels par seconde.
    pub vitesse: (f64, f64),
}

pub struct Kinesis {
    pub demarrage: Instant,
    pub affichage: DisplayHandle,
    pub arret: LoopSignal,
    pub boucle: LoopHandle<'static, Self>,
    /// Ce qui nous prête l'écran et les claviers, si Kinesis est la session.
    pub acces: Option<Acces>,
    pub socket_wayland: OsString,
    pub socket_ipc: PathBuf,
    programmes: Vec<Child>,

    // Rendu.
    pub surface: Surface,
    pub sortie: Output,
    pub degats: OutputDamageTracker,
    pub fond: Fond,
    pub images: u64,

    // L'espace.
    pub reglages: Reglages,
    pub espace: Space<Window>,
    /// Fenêtres qui n'ont encore rien montré : leur taille n'est pas connue.
    pub a_centrer: Vec<Window>,
    pub menus: PopupManager,
    pub case: Case,
    pub camera: [Ressort; 2],
    pub derniere_image: Option<Instant>,
    pub glisse: Option<Glisse>,
    /// Le curseur, si c'est à nous de le dessiner.
    pub curseur: Option<Curseur>,

    // Protocoles.
    pub compositeur: CompositorState,
    pub xdg: XdgShellState,
    pub shm: ShmState,
    pub dmabuf: DmabufState,
    pub dmabuf_global: DmabufGlobal,
    pub sieges: SeatState<Self>,
    pub siege: Seat<Self>,
    pub presse_papiers: DataDeviceState,
    // Gardés en vie pour que leurs objets globaux restent annoncés.
    _sorties: OutputManagerState,
    _decorations: XdgDecorationState,
    _curseurs: CursorShapeManagerState,
    _vues: ViewporterState,
    _echelles: FractionalScaleManagerState,
}

impl Kinesis {
    pub fn new(
        boucle: &EventLoop<'static, Self>,
        affichage: Display<Self>,
        mut surface: Surface,
    ) -> Result<Self> {
        let poignee = affichage.handle();
        let sortie = crate::sortie::sortie(&poignee, &surface);
        let degats = OutputDamageTracker::from_output(&sortie);
        let fond = Fond::new(surface.moteur())?;
        let (dmabuf, dmabuf_global) = crate::sortie::dmabuf(&poignee, &mut surface)?;

        let reglages = Reglages::default();
        let ressort = Ressort::immobile(0.0, reglages.mouvement.raideur);

        let mut sieges = SeatState::new();
        let mut siege = sieges.new_wl_seat(&poignee, "kinesis");
        siege
            .add_keyboard(XkbConfig::default(), 400, 30)
            .context("clavier")?;
        siege.add_pointer();

        let mut espace = Space::default();
        espace.map_output(&sortie, (0, 0));

        let socket_wayland = ecouter(boucle, affichage)?;
        let dossier = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
        let socket_ipc = PathBuf::from(dossier)
            .join(format!("kinesis-{}.sock", socket_wayland.to_string_lossy()));

        Ok(Self {
            demarrage: Instant::now(),
            arret: boucle.get_signal(),
            boucle: boucle.handle(),
            acces: None,
            socket_wayland,
            socket_ipc,
            programmes: Vec::new(),
            surface,
            sortie,
            degats,
            fond,
            images: 0,
            espace,
            a_centrer: Vec::new(),
            menus: PopupManager::default(),
            case: Case::default(),
            reglages,
            camera: [ressort; 2],
            derniere_image: None,
            glisse: None,
            curseur: None,
            compositeur: CompositorState::new_v6::<Self>(&poignee),
            xdg: XdgShellState::new::<Self>(&poignee),
            shm: ShmState::new::<Self>(&poignee, vec![]),
            dmabuf,
            dmabuf_global,
            sieges,
            siege,
            presse_papiers: DataDeviceState::new::<Self>(&poignee),
            _sorties: OutputManagerState::new_with_xdg_output::<Self>(&poignee),
            _decorations: XdgDecorationState::new::<Self>(&poignee),
            _curseurs: CursorShapeManagerState::new::<Self>(&poignee),
            _vues: ViewporterState::new::<Self>(&poignee),
            _echelles: FractionalScaleManagerState::new::<Self>(&poignee),
            affichage: poignee,
        })
    }

    /// Demande une image. Sans appel, rien n'est rendu.
    pub fn redessiner(&self) {
        self.surface.redessiner();
    }

    /// Lance un programme comme client de Kinesis, et de lui seul.
    pub fn lancer(&mut self, commande: &[String]) -> Result<()> {
        self.programmes
            .retain_mut(|programme| matches!(programme.try_wait(), Ok(None)));
        let (programme, arguments) = commande.split_first().context("commande vide")?;
        let enfant = Command::new(programme)
            .args(arguments)
            .env("WAYLAND_DISPLAY", &self.socket_wayland)
            .env(kinesis_ipc::VARIABLE, &self.socket_ipc)
            .env("XDG_CURRENT_DESKTOP", "kinesis")
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove("DISPLAY")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| format!("lancement de {programme}"))?;
        info!(programme, pid = enfant.id(), "lancé");
        self.programmes.push(enfant);
        Ok(())
    }

    /// La taille de la vue, en pixels logiques.
    pub fn taille_vue(&self) -> Size<i32, Logical> {
        self.espace
            .output_geometry(&self.sortie)
            .map_or_else(|| (1, 1).into(), |vue| vue.size)
    }

    /// Le plan : une case a la taille de la vue.
    pub fn plan(&self) -> Plan {
        let taille = self.taille_vue();
        Plan {
            largeur: f64::from(taille.w),
            hauteur: f64::from(taille.h),
            ecart: self.reglages.espace.ecart,
        }
    }

    /// Le coin haut gauche de la vue sur le plan, au pixel : une vue posée
    /// entre deux pixels rendrait tout le texte flou.
    pub fn vue(&self) -> Point<i32, Logical> {
        (
            self.camera[0].position.round() as i32,
            self.camera[1].position.round() as i32,
        )
            .into()
    }

    /// Applique de nouveaux réglages sans rien interrompre.
    pub fn regler(&mut self, reglages: Reglages) {
        self.reglages = reglages;
        for ressort in &mut self.camera {
            ressort.raideur = self.reglages.mouvement.raideur;
        }
        self.fond.oublier();
        self.aller(self.case);
    }

    /// Mène la vue à un écran, en glissant depuis là où elle est.
    pub fn aller(&mut self, case: Case) {
        self.case = case;
        let but = self.plan().origine(case);
        self.camera[0].cible = but.x;
        self.camera[1].cible = but.y;
        self.derniere_image = None;
        self.redessiner();
    }

    /// Relâche la vue : elle rejoint l'écran vers lequel son élan la porte.
    pub fn relacher(&mut self, vitesse: (f64, f64)) {
        let elan = self.reglages.mouvement.elan;
        let portee = |ressort: &Ressort, v: f64| ressort.position + v * elan;
        let vise = PointDuPlan {
            x: portee(&self.camera[0], vitesse.0),
            y: portee(&self.camera[1], vitesse.1),
        };
        self.camera[0].vitesse = vitesse.0;
        self.camera[1].vitesse = vitesse.1;
        self.aller(self.plan().plus_proche(vise));
    }

    /// Avance l'animation de la vue. Vrai s'il reste du chemin.
    pub fn avancer(&mut self) -> bool {
        if self.glisse.is_some() {
            return false;
        }
        let maintenant = Instant::now();
        let dt = self
            .derniere_image
            .map_or(1.0 / 120.0, |avant| (maintenant - avant).as_secs_f64());
        let mut en_route = false;
        for ressort in &mut self.camera {
            ressort.avancer(dt);
            en_route |= !ressort.conclure();
        }
        self.derniere_image = en_route.then_some(maintenant);
        en_route
    }

    /// Vrai tant que la vue n'a pas rejoint son écran.
    pub fn en_mouvement(&self) -> bool {
        self.glisse.is_some()
            || self
                .camera
                .iter()
                .any(|ressort| ressort.position != ressort.cible)
    }

    /// Propose sa taille à une nouvelle fenêtre et la pose sur l'écran courant.
    pub fn placer(&mut self, fenetre: Window) {
        let taille = self.taille_vue();
        let place: Size<i32, Logical> = (taille.w * 6 / 10, taille.h * 65 / 100).into();
        if let Some(surface) = fenetre.toplevel() {
            surface.with_pending_state(|etat| etat.size = Some(place));
        }
        let position = self.centre(place, &fenetre);
        self.espace.map_element(fenetre.clone(), position, true);
        self.a_centrer.push(fenetre);
    }

    /// Recentre une fenêtre à sa première image : beaucoup de dialogues
    /// choisissent leur propre taille.
    pub fn centrer(&mut self, fenetre: &Window) {
        let taille = fenetre.geometry().size;
        if taille.is_empty() {
            return;
        }
        let Some(rang) = self.a_centrer.iter().position(|autre| autre == fenetre) else {
            return;
        };
        self.a_centrer.swap_remove(rang);
        let position = self.centre(taille, fenetre);
        self.espace.relocate_element(fenetre, position);
    }

    /// Le milieu de l'écran courant pour une fenêtre de cette taille, décalé
    /// de celles qui s'y trouvent déjà.
    fn centre(&self, place: Size<i32, Logical>, fenetre: &Window) -> Point<i32, Logical> {
        let taille = self.taille_vue();
        let origine = self.plan().origine(self.case);
        let ecran = Rectangle::new((origine.x as i32, origine.y as i32).into(), taille);
        let deja = self.espace.elements().filter(|autre| {
            *autre != fenetre
                && self
                    .espace
                    .element_location(autre)
                    .is_some_and(|position| ecran.contains(position))
        });
        let decalage = (deja.count() as i32 % 6) * 36;
        ecran.loc
            + Point::from((
                (taille.w - place.w) / 2 + decalage,
                (taille.h - place.h) / 2 + decalage,
            ))
    }

    /// Donne le clavier à une fenêtre, ou à aucune.
    pub fn activer(&mut self, fenetre: Option<&Window>) {
        let surface = fenetre
            .and_then(Window::toplevel)
            .map(|surface| surface.wl_surface().clone());
        for autre in self.espace.elements() {
            autre.set_activated(Some(autre) == fenetre);
            if let Some(surface) = autre.toplevel() {
                surface.send_pending_configure();
            }
        }
        if let Some(fenetre) = fenetre {
            self.espace.raise_element(fenetre, true);
        }
        if let Some(clavier) = self.siege.get_keyboard() {
            clavier.set_focus(self, surface, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.redessiner();
    }

    /// La surface sous un point du plan, et sa position.
    pub fn surface_sous(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (fenetre, position) = self.espace.element_under(point)?;
        fenetre
            .surface_under(point - position.to_f64(), WindowSurfaceType::ALL)
            .map(|(surface, decalage)| (surface, (decalage + position).to_f64()))
    }
}

/// Ouvre le socket Wayland de Kinesis et sert ses clients.
fn ecouter(boucle: &EventLoop<'static, Kinesis>, affichage: Display<Kinesis>) -> Result<OsString> {
    let source = ListeningSocketSource::new_auto().context("socket Wayland")?;
    let nom = source.socket_name().to_os_string();
    let poignee = boucle.handle();
    poignee
        .insert_source(source, |flux, (), kinesis| {
            if let Err(erreur) = kinesis
                .affichage
                .insert_client(flux, Arc::new(Client::default()))
            {
                warn!(%erreur, "client refusé");
            }
        })
        .map_err(|erreur| erreur.error)?;
    poignee
        .insert_source(
            Generic::new(affichage, Interest::READ, Mode::Level),
            |_, affichage, kinesis| {
                // SAFETY: la source garde l'affichage jusqu'à la fin de la boucle ;
                // on ne le remplace ni ne le ferme ici.
                #[allow(unsafe_code)]
                let affichage = unsafe { affichage.get_mut() };
                affichage.dispatch_clients(kinesis)?;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(nom)
}

/// Ce que Kinesis retient de chaque client.
#[derive(Default)]
pub struct Client {
    pub compositeur: CompositorClientState,
}

impl ClientData for Client {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}
