//! X11 applications, served through XWayland.
//!
//! XWayland is an external program of the system: Kinesis spawns it, hands it
//! one of its own Wayland sockets, and plays the X11 window manager beside it
//! (`X11Wm`). The X11 windows then come to us as ordinary `Window`s of the
//! space, and the selections cross the bridge here.

use std::process::Stdio;

use kinesis_core::tuiles::Coin;
use kinesis_core::{Etat, Plein};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Client as ClientWayland;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata,
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
    set_primary_selection,
};
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, XwmId};
use smithay::xwayland::{
    X11Surface, X11Wm, XWayland, XWaylandClientData, XWaylandEvent, XwmHandler,
};
use tracing::{info, warn};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::etat::Kinesis;
use crate::fenetres::{Place, Suivie};
use crate::hl::Prise;

/// What Kinesis keeps of the X11 world while Xwayland lives.
pub struct X11 {
    /// The X11 window manager, playing beside Xwayland.
    pub wm: X11Wm,
    /// The Wayland client Xwayland itself is: the X11 windows are its
    /// surfaces.
    pub client: ClientWayland,
    /// Our own line to the server, for what the window manager leaves unsaid.
    cadres: Option<Cadres>,
}

/// Tells each window that its frame is empty (`_NET_FRAME_EXTENTS`). Smithay
/// puts the windows in a frame and does not say its width: a Java program
/// then guesses one, cuts the top of its window by as much, and may miss the
/// size it is given — it stays gray (QUO-21).
struct Cadres {
    serveur: RustConnection,
    propriete: u32,
}

impl Cadres {
    fn open(display: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let (serveur, _) = x11rb::connect(Some(&format!(":{display}")))?;
        let propriete = serveur.intern_atom(false, b"_NET_FRAME_EXTENTS")?;
        let propriete = propriete.reply()?.atom;
        Ok(Self { serveur, propriete })
    }

    /// Told at the birth of the window, before it is shown.
    fn announce(&self, fenetre: u32) {
        let dit = self.serveur.change_property32(
            PropMode::REPLACE,
            fenetre,
            self.propriete,
            AtomEnum::CARDINAL,
            &[0; 4],
        );
        // Waited for: the program must read it when it is framed. A window
        // already gone answers with an error, of no consequence.
        let _ = dit.map(|dit| dit.check());
    }
}

impl X11 {
    /// The scale at which Xwayland draws its clients: 1 unless the
    /// configuration asked for Xwayland's own scaling of the X11 pixels
    /// (Hyprland's `force_zero_scaling = false`). Raw pixels stay sharp,
    /// and Kinesis places the window on the pixel grid.
    pub(crate) fn client_scale(kinesis: &Kinesis) -> f64 {
        if kinesis.configuration.reglages.xwayland.pixels_bruts {
            1.0
        } else {
            kinesis.scale()
        }
    }
}

/// Spawns Xwayland and installs its window manager. Without the `Xwayland`
/// program on the machine, Kinesis serves Wayland only: a warning, no more.
pub fn start(kinesis: &mut Kinesis) {
    if !where_xwayland().exists() {
        warn!("X11 indisponible : le programme Xwayland est absent");
        return;
    }
    // `Xwayland` usually stands in `/usr/sbin`, often missing from the
    // `PATH` of a user session: the spawn looks it up there too.
    // Last: where it is `/usr/bin` itself, ahead it would hide what the
    // session put before, its own `hyprctl` first (QUO-2).
    let dossier = where_xwayland()
        .parent()
        .map(|dossier| dossier.display().to_string())
        .unwrap_or_default();
    let chemin = std::env::var("PATH").unwrap_or_default();
    if !chemin
        .split(':')
        .any(|un| std::path::Path::new(un) == dossier.as_str())
    {
        // SAFETY: at startup, before any client or program of ours is
        // spawned, and while no other thread of this process runs.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("PATH", format!("{chemin}:{dossier}"));
        }
    }

    let Ok((xwayland, client)) = XWayland::spawn(
        &kinesis.affichage,
        None,
        std::iter::empty::<(String, String)>(),
        std::iter::empty::<String>(),
        true,
        Stdio::null(),
        Stdio::null(),
        |_| (),
    ) else {
        warn!("X11 indisponible : Xwayland n'a pas pu être lancé");
        return;
    };
    kinesis.ecran_x11 = Some(xwayland.display_number());
    let affichage = kinesis.affichage.clone();
    // The client goes to the state once only: Xwayland becomes ready once.
    let mut client_a_venir = Some(client);
    if let Err(erreur) = kinesis
        .boucle
        .insert_source(xwayland, move |evenement, (), kinesis| match evenement {
            XWaylandEvent::Ready {
                x11_socket,
                display_number,
            } => {
                let Some(client) = client_a_venir.take() else {
                    return;
                };
                let echelle = X11::client_scale(kinesis);
                crate::protocoles::scale_of_client(kinesis, &client).set_client_scale(echelle);
                let wm = X11Wm::start_wm(
                    kinesis.boucle.clone(),
                    &affichage,
                    x11_socket,
                    client.clone(),
                );
                let mut wm = match wm {
                    Ok(wm) => wm,
                    Err(erreur) => {
                        warn!("X11 indisponible : pas de gestionnaire de fenêtres : {erreur}");
                        return;
                    }
                };
                if let Err(erreur) = install_default_cursor(&mut wm) {
                    warn!("curseur X11 par défaut manquant : {erreur:#}");
                }
                let cadres = Cadres::open(display_number)
                    .inspect_err(|erreur| warn!("cadres X11 non annoncés : {erreur}"))
                    .ok();
                info!("X11 servi sur le display :{display_number}");
                kinesis.x11 = Some(X11 { wm, client, cadres });
            }
            XWaylandEvent::Error => {
                kinesis.ecran_x11 = None;
                warn!("X11 : Xwayland est mort au démarrage");
            }
        })
    {
        kinesis.ecran_x11 = None;
        warn!(%erreur, "X11 : la source de Xwayland ne sert pas");
    }
}

/// Where the `Xwayland` program stands, if it stands anywhere.
fn where_xwayland() -> std::path::PathBuf {
    ["/usr/sbin/Xwayland", "/usr/bin/Xwayland"]
        .iter()
        .map(std::path::PathBuf::from)
        .find(|chemin| chemin.exists())
        .unwrap_or_else(|| "/usr/sbin/Xwayland".into())
}

/// Puts a real arrow cursor in front of the X11 clients, until they draw
/// their own.
fn install_default_cursor(wm: &mut X11Wm) -> Result<(), Box<dyn std::error::Error>> {
    let theme = xcursor::CursorTheme::load(
        &std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into()),
    );
    let Some(chemin) = theme.load_icon("left_ptr") else {
        return Err("aucun thème de curseur".into());
    };
    let Some(image) = xcursor::parser::parse_xcursor(&std::fs::read(chemin)?) else {
        return Err("curseur illisible".into());
    };
    let image = image
        .iter()
        .min_by_key(|image| image.size)
        .ok_or("curseur vide")?;
    wm.set_cursor(
        &image.pixels_rgba,
        Size::from((image.width as u16, image.height as u16)),
        Point::from((image.xhot as u16, image.yhot as u16)),
    )?;
    Ok(())
}

/// The compositor state smithay gave Xwayland at the spawn, if this client
/// is Xwayland.
pub(crate) fn compositor_state_of(
    client: &ClientWayland,
) -> Option<&smithay::wayland::compositor::CompositorClientState> {
    client
        .get_data::<XWaylandClientData>()
        .map(|donnees| &donnees.compositor_state)
}

impl Kinesis {
    /// The tracked window of this X11 surface, if there is one.
    pub fn by_x11(&self, surface: &X11Surface) -> Option<&Suivie> {
        self.fenetres
            .iter()
            .find(|f| f.fenetre.x11_surface().is_some_and(|s| s == surface))
    }

    pub fn by_x11_mut(&mut self, surface: &X11Surface) -> Option<&mut Suivie> {
        self.fenetres
            .iter_mut()
            .find(|f| f.fenetre.x11_surface().is_some_and(|s| s == surface))
    }

    /// The number of the tracked window of this X11 surface.
    fn numero_of(&self, surface: &X11Surface) -> Option<kinesis_core::Fenetre> {
        self.by_x11(surface).map(|suivie| suivie.numero)
    }

    /// A window asks to cover the screen, or to stop doing it.
    fn x11_request_fullscreen(&mut self, surface: &X11Surface, plein: Option<Plein>) {
        let Some(numero) = self.numero_of(surface) else {
            return;
        };
        if self
            .by_x11(surface)
            .is_some_and(|suivie| suivie.place.is_none())
        {
            if let Some(suivie) = self.by_x11_mut(surface) {
                suivie.demande = plein;
            }
        } else {
            self.monde.cover(numero, plein);
            self.arrange();
        }
    }

    /// A floating window goes where it asks, on its own screen.
    fn configure_floating(
        &mut self,
        numero: kinesis_core::Fenetre,
        place: Place,
        boite: Rectangle<i32, Logical>,
    ) {
        let ecran = self.monde.screen_of(numero);
        let coin = self.corner_of(ecran.unwrap_or(self.monde.active_screen()));
        let pas = (boite.loc + coin - place.boite.loc).to_f64();
        let taille = boite.size.to_f64();
        match self.monde.floating_box(numero) {
            Some(mut locale) => {
                locale.x += pas.x;
                locale.y += pas.y;
                (locale.l, locale.h) = (taille.w, taille.h);
                self.monde.set_floating_box(numero, locale);
            }
            None => self.monde.set_size(numero, (taille.w, taille.h)),
        }
        self.arrange();
    }

    /// A window asks for the keyboard.
    fn x11_activate(&mut self, surface: &X11Surface) {
        let Some(numero) = self.numero_of(surface) else {
            return;
        };
        let suivie = self.by_x11(surface);
        if suivie.is_some_and(|suivie| !suivie.jugement.ignores("activate")) {
            self.ask_keyboard(numero, true);
        }
    }

    /// The client drags its window by its own decorations: the same take as
    /// a gesture of ours, driven by the pointer we keep reading.
    fn x11_grab(&mut self, surface: &X11Surface, bouton: u32, coin: bool) {
        if self.siege.get_pointer().is_some_and(|p| p.is_grabbed()) {
            return;
        }
        let Some(numero) = self.numero_of(surface) else {
            return;
        };
        let souris = self.mouse_or_center();
        self.monde.focus(numero);
        self.arrange();
        let Some(place) = self.active_window().and_then(|suivie| suivie.place) else {
            return;
        };
        let milieu = place.boite.to_f64().loc + place.boite.size.to_f64().downscale(2.0).to_point();
        self.impose_size();
        self.prise = Some(crate::etat::FenetrePrise {
            numero,
            bouton,
            sorte: if coin { Prise::Coin } else { Prise::Fenetre },
            souris,
            coin: Coin {
                gauche: souris.x + self.mouse_view().x < milieu.x,
                haut: souris.y + self.mouse_view().y < milieu.y,
            },
            axes: (1.0, 1.0),
            rangee: place.etat == kinesis_core::Etat::Rangee,
            retenue: (0.0, 0.0),
            // The client asked for it: it is a drag already.
            partie: true,
            depuis: None,
        });
    }

    /// True while an X11 window holds the keyboard: only then may an X11
    /// client read the selections of the session.
    fn x11_holds_keyboard(&self, xwm: XwmId) -> bool {
        self.siege
            .get_keyboard()
            .and_then(|clavier| clavier.current_focus())
            .and_then(|surface| self.by_surface(&surface))
            .and_then(|suivie| suivie.fenetre.x11_surface().cloned())
            .and_then(|surface| surface.xwm_id())
            .is_some_and(|sien| sien == xwm)
    }

    /// Tells the bridge the mime types of a Wayland selection, or that it is
    /// gone (`None`).
    pub fn x11_new_selection(&mut self, cible: SelectionTarget, mimes: Option<Vec<String>>) {
        let Some(x11) = &mut self.x11 else {
            return;
        };
        let resultat = x11.wm.new_selection(cible, mimes);
        // The requests of the X11 window manager are buffered on its
        // connection, and `X11Wm::new_selection` does not flush it (a gap
        // upstream, that our fork will close; see P6): without traffic, the
        // ownership change would wait there forever. A reading on the root
        // window is a roundtrip, and a roundtrip flushes.
        let _ = x11.wm.get_randr_primary_output();
        if let Err(erreur) = resultat {
            warn!(%erreur, ?cible, "sélection X11 non servie");
        }
    }

    /// The X11 selection is gone: the bridge gives it back only if the seat
    /// still serves ours, and not a fresher Wayland one.
    pub fn x11_cleared_selection(&mut self, cible: SelectionTarget) {
        match cible {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.siege).is_some() {
                    clear_data_device_selection(&self.affichage, &self.siege);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.siege).is_some() {
                    clear_primary_selection(&self.affichage, &self.siege);
                }
            }
        }
    }
}

impl XWaylandShellHandler for Kinesis {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.coquille_x11
    }

    /// Xwayland linked an X11 window to its surface. Its first image may
    /// have landed before the link: the window opens now, like at a commit.
    fn surface_associated(
        &mut self,
        _xwm: XwmId,
        wl_surface: smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
        surface: X11Surface,
    ) {
        self.window_committed(&wl_surface);
        self.serve_menu(&surface);
    }
}

impl XwmHandler for Kinesis {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.x11
            .as_mut()
            .map(|x11| &mut x11.wm)
            .expect("gestionnaire X11 parti avant ses événements")
    }

    fn new_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(cadres) = self.x11.as_ref().and_then(|x11| x11.cadres.as_ref()) {
            cadres.announce(surface.window_id());
        }
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, _surface: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        let classe = surface.class();
        let titre = surface.title();
        if let Err(erreur) = surface.set_mapped(true) {
            warn!(%erreur, classe = %classe, "fenêtre X11 non affichée");
            return;
        }
        // The plan opens it at its first commit, like every other window; its
        // names are known from the start, so the rules see them at once.
        let fenetre = Window::new_x11_window(surface);
        self.track(fenetre);
        if let Some(suivie) = self.fenetres.last_mut() {
            suivie.initiale = (classe, titre);
        }
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.open_menu(surface);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        if self.close_menu(&surface) {
            return;
        }
        let (numero, ouverte) = match self.by_x11(&surface) {
            Some(suivie) => (suivie.numero, suivie.ouverte.is_some()),
            None => return,
        };
        if ouverte {
            self.keep_window_image(numero);
            self.leave_image(numero);
            self.recentes.retain(|recente| *recente != numero);
            self.monde.close(numero);
        }
        if let Some(suivie) = self.by_x11_mut(&surface) {
            suivie.place = None;
        }
        let posee = self
            .espace
            .elements()
            .find(|f| f.x11_surface().is_some_and(|s| s == &surface))
            .cloned();
        if let Some(fenetre) = posee {
            self.espace.unmap_elem(&fenetre);
        }
        if !surface.is_override_redirect() {
            let _ = surface.set_mapped(false);
        }
        self.arrange();
    }

    fn destroyed_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        if self.close_menu(&surface) {
            return;
        }
        let Some(rang) = self
            .fenetres
            .iter()
            .position(|f| f.fenetre.x11_surface().is_some_and(|s| s == &surface))
        else {
            return;
        };
        self.keep_window_image(self.fenetres[rang].numero);
        self.leave_image(self.fenetres[rang].numero);
        let suivie = self.fenetres.remove(rang);
        if suivie.ouverte.is_some() {
            self.emit_event("closewindow", &suivie.event_address());
        }
        self.forget_foreign_window(suivie.numero);
        self.espace.unmap_elem(&suivie.fenetre);
        self.monde.close(suivie.numero);
        self.recentes.retain(|recente| *recente != suivie.numero);
        self.arrange();
    }

    fn property_notify(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        propriete: smithay::xwayland::xwm::WmWindowProperty,
    ) {
        use smithay::xwayland::xwm::WmWindowProperty;
        if matches!(propriete, WmWindowProperty::Title | WmWindowProperty::Class) {
            self.rename_x11(&surface);
        }
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        l: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        let mut boite = surface.last_configure();
        if let Some(x) = x {
            boite.loc.x = x;
        }
        if let Some(y) = y {
            boite.loc.y = y;
        }
        if let Some(l) = l {
            boite.size.w = l as i32;
        }
        if let Some(h) = h {
            boite.size.h = h as i32;
        }
        let place = self.by_x11(&surface).map(|suivie| {
            let tenue = self
                .prise
                .as_ref()
                .is_some_and(|p| p.numero == suivie.numero);
            (suivie.numero, suivie.place, tenue)
        });
        match place {
            Some((numero, Some(place), false)) if place.etat == Etat::Flottante => {
                self.configure_floating(numero, place, boite);
            }
            // The plan holds its place: it is told the one it has, or X11
            // would believe it elsewhere than where it is drawn.
            // Smithay says it, after every request.
            Some((_, Some(_), _)) => {}
            _ => {
                let _ = surface.configure(boite);
            }
        }
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        geometrie: Rectangle<i32, Logical>,
        _above: Option<smithay::xwayland::xwm::X11Window>,
    ) {
        self.move_menu(&surface, geometrie.loc);
        self.redraw();
    }

    fn maximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11_request_fullscreen(&surface, Some(Plein::Maximise));
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11_request_fullscreen(&surface, None);
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11_request_fullscreen(&surface, Some(Plein::Entier));
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11_request_fullscreen(&surface, None);
    }

    fn active_window_request(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        _timestamp: u32,
        _deja_active: Option<X11Surface>,
    ) {
        self.x11_activate(&surface);
    }

    fn modal_request(&mut self, _xwm: XwmId, _surface: X11Surface) {
        // A modal dialog floats onto its parent: this is already what
        // `open_window` does for a window transient for another one.
    }

    fn move_request(&mut self, _xwm: XwmId, surface: X11Surface, bouton: u32) {
        self.x11_grab(&surface, bouton, false);
    }

    fn resize_request(&mut self, _xwm: XwmId, surface: X11Surface, bouton: u32, bord: ResizeEdge) {
        let _ = bord;
        // The corner comes from where the pointer stands, like in a gesture.
        self.x11_grab(&surface, bouton, true);
    }

    fn allow_selection_access(&mut self, xwm: XwmId, _cible: SelectionTarget) -> bool {
        self.x11_holds_keyboard(xwm)
    }

    /// An X11 client reads a Wayland selection: the Wayland side writes it
    /// into the descriptor Xwayland gave us.
    fn send_selection(
        &mut self,
        _xwm: XwmId,
        cible: SelectionTarget,
        mime: String,
        fd: std::os::fd::OwnedFd,
    ) {
        let erreur = match cible {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection(&self.siege, mime, fd)
                    .err()
                    .map(|erreur| erreur.to_string())
            }
            SelectionTarget::Primary => request_primary_client_selection(&self.siege, mime, fd)
                .err()
                .map(|erreur| erreur.to_string()),
        };
        if let Some(erreur) = erreur {
            warn!(%erreur, ?cible, "lecture du presse-papiers Wayland impossible");
        }
    }

    /// An X11 client offers a selection: the Wayland clients see it at once.
    fn new_selection(&mut self, _xwm: XwmId, cible: SelectionTarget, mimes: Vec<String>) {
        match cible {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.affichage, &self.siege, mimes, ())
            }
            SelectionTarget::Primary => {
                set_primary_selection(&self.affichage, &self.siege, mimes, ())
            }
        }
    }

    /// The X11 selection is gone.
    fn cleared_selection(&mut self, _xwm: XwmId, cible: SelectionTarget) {
        self.x11_cleared_selection(cible);
    }

    fn disconnected(&mut self, _xwm: XwmId) {
        info!("X11 : Xwayland est parti");
        self.x11 = None;
    }
}
