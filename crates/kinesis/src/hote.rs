//! La fenêtre hôte : Kinesis imbriqué, client de la session en cours.
//!
//! Les images sont dessinées dans des textures que la session hôte lit
//! directement (dmabuf), sans copie. Le clavier et la souris viennent d'elle.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use anyhow::{Context, Result, ensure};
use calloop_wayland_source::WaylandSource;
use smithay::backend::allocator::Buffer;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::egl::ffi::egl as ffi;
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTarget, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::input::keyboard::Keycode;
use smithay::input::pointer::{AxisFrame, CursorIcon, CursorImageStatus};
use smithay::reexports::calloop::EventLoop;
use smithay::utils::{Logical, Physical, Size};
use tracing::warn;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat,
    wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::{
    Flags, ZwpLinuxBufferParamsV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::etat::Kinesis;
use crate::surface::texture;

/// La taille de la fenêtre si la session hôte n'en impose pas.
const TAILLE: (i32, i32) = (1440, 900);

/// Une image à l'écran, une en attente, une à dessiner.
const TAMPONS: usize = 3;

pub struct Hote {
    file: QueueHandle<Kinesis>,
    surface: wl_surface::WlSurface,
    dmabuf: ZwpLinuxDmabufV1,
    vue: Option<WpViewport>,
    curseurs: Option<WpCursorShapeManagerV1>,
    clavier: Option<wl_keyboard::WlKeyboard>,
    souris: Option<Souris>,

    logique: Size<i32, Logical>,
    echelle: f64,
    /// La session hôte a donné la première taille.
    configuree: bool,
    /// Une image est partie et n'est pas encore à l'écran.
    trame: bool,
    /// Le clavier vient d'arriver : ses verrous restent à reprendre.
    arrivee: bool,
    tampons: Vec<Tampon>,
}

struct Souris {
    pointeur: wl_pointer::WlPointer,
    forme: Option<WpCursorShapeDeviceV1>,
    entree: u32,
    defilement: Option<AxisFrame>,
}

struct Tampon {
    texture: GlesTexture,
    objet: wl_buffer::WlBuffer,
    libre: bool,
}

impl Drop for Tampon {
    fn drop(&mut self) {
        self.objet.destroy();
    }
}

impl Hote {
    pub fn ouvrir(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
        let connexion = Connection::connect_to_env().context("aucune session Wayland hôte")?;
        let (objets, evenements) = registry_queue_init::<Kinesis>(&connexion)?;
        let file = evenements.handle();
        let compositeur: wl_compositor::WlCompositor = objets.bind(&file, 4..=6, ())?;
        let base: xdg_wm_base::XdgWmBase = objets.bind(&file, 1..=6, ())?;
        let dmabuf = objets.bind(&file, 3..=5, ()).context("dmabuf de l'hôte")?;
        let _: wl_seat::WlSeat = objets.bind(&file, 5..=8, ())?;
        let vues: Option<WpViewporter> = objets.bind(&file, 1..=1, ()).ok();
        let echelles: Option<WpFractionalScaleManagerV1> = objets.bind(&file, 1..=1, ()).ok();
        let curseurs = objets.bind(&file, 1..=1, ()).ok();

        let surface = compositeur.create_surface(&file, ());
        let vue = vues.map(|vues| vues.get_viewport(&surface, &file, ()));
        if let (Some(_), Some(echelles)) = (&vue, echelles) {
            echelles.get_fractional_scale(&surface, &file, ());
        }
        let toplevel = base
            .get_xdg_surface(&surface, &file, ())
            .get_toplevel(&file, ());
        toplevel.set_app_id("kinesis".into());
        toplevel.set_title("Kinesis — bac à sable".into());
        surface.commit();

        WaylandSource::new(connexion, evenements)
            .insert(boucle.handle())
            .map_err(|erreur| erreur.error)?;
        Ok(Self {
            file,
            surface,
            dmabuf,
            vue,
            curseurs,
            clavier: None,
            souris: None,
            logique: TAILLE.into(),
            echelle: 1.0,
            configuree: false,
            trame: false,
            arrivee: false,
            tampons: Vec::new(),
        })
    }

    pub fn taille(&self) -> Size<i32, Physical> {
        self.logique
            .to_f64()
            .to_physical(self.echelle)
            .to_i32_round()
    }

    pub fn echelle(&self) -> f64 {
        self.echelle
    }

    /// Vrai si une image peut partir maintenant.
    pub fn pret(&self) -> bool {
        self.configuree
            && !self.trame
            && (self.tampons.len() < TAMPONS || self.tampons.iter().any(|tampon| tampon.libre))
    }

    pub fn dessiner(
        &mut self,
        moteur: &mut GlesRenderer,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        let taille = self.taille();
        let rang = match self.tampons.iter().position(|tampon| tampon.libre) {
            Some(rang) => rang,
            None => {
                self.tampons.push(self.tampon(moteur, taille)?);
                self.tampons.len() - 1
            }
        };
        let tampon = &mut self.tampons[rang];
        let fini = {
            let mut cible = moteur.bind(&mut tampon.texture)?;
            dessin(moteur, &mut cible)?
        };
        let Some(fini) = fini else {
            return Ok(false);
        };
        // Rien ne dit à l'hôte quand la carte a fini de dessiner : l'attendre,
        // sinon il montrerait une image incomplète.
        fini.wait()?;
        tampon.libre = false;
        self.surface.attach(Some(&tampon.objet), 0, 0);
        self.surface.damage_buffer(0, 0, taille.w, taille.h);
        if let Some(vue) = &self.vue {
            vue.set_destination(self.logique.w, self.logique.h);
        }
        self.surface.frame(&self.file, ());
        self.surface.commit();
        self.trame = true;
        Ok(true)
    }

    /// Une texture, et le tampon Wayland qui la partage avec l'hôte.
    fn tampon(&self, moteur: &mut GlesRenderer, taille: Size<i32, Physical>) -> Result<Tampon> {
        let texture = texture(moteur, taille)?;
        let partage = exporter(moteur, &texture, taille).context("partage de l'image")?;
        let plans = self.dmabuf.create_params(&self.file, ());
        let modificateur = u64::from(partage.format().modifier);
        for (rang, ((plan, debut), ligne)) in partage
            .handles()
            .zip(partage.offsets())
            .zip(partage.strides())
            .enumerate()
        {
            plans.add(
                plan.as_fd(),
                u32::try_from(rang)?,
                debut,
                ligne,
                (modificateur >> 32) as u32,
                modificateur as u32,
            );
        }
        let format = partage.format().code as u32;
        let objet = plans.create_immed(taille.w, taille.h, format, Flags::empty(), &self.file, ());
        plans.destroy();
        Ok(Tampon {
            texture,
            objet,
            libre: true,
        })
    }

    pub fn curseur(&self, image: &CursorImageStatus) {
        let Some(souris) = &self.souris else {
            return;
        };
        match image {
            CursorImageStatus::Hidden => souris.pointeur.set_cursor(souris.entree, None, 0, 0),
            CursorImageStatus::Named(icone) => {
                if let Some(forme) = &souris.forme {
                    forme.set_shape(souris.entree, forme_du_curseur(*icone));
                }
            }
            CursorImageStatus::Surface(_) => {}
        }
    }
}

/// Partage une texture hors de ce processus.
fn exporter(
    moteur: &mut GlesRenderer,
    texture: &GlesTexture,
    taille: Size<i32, Physical>,
) -> Result<Dmabuf> {
    let affichage = moteur.egl_context().display().clone();
    let contexte = moteur.egl_context().get_context_handle();
    let brut = affichage.get_display_handle();
    let numero = texture.tex_id();
    // SAFETY: la texture vit dans ce contexte, rendu courant par
    // `with_context` ; l'image EGL n'est libérée qu'après l'export.
    #[allow(unsafe_code)]
    moteur.with_context(|_| unsafe {
        let image = ffi::CreateImageKHR(
            **brut,
            contexte,
            ffi::GL_TEXTURE_2D,
            numero as usize as *const _,
            std::ptr::null(),
        );
        ensure!(image != ffi::NO_IMAGE_KHR, "image EGL refusée");
        let partage = affichage.create_dmabuf_from_image(image, (taille.w, taille.h).into(), false);
        ffi::DestroyImageKHR(**brut, image);
        Ok(partage?)
    })?
}

fn forme_du_curseur(icone: CursorIcon) -> Shape {
    match icone {
        CursorIcon::ContextMenu => Shape::ContextMenu,
        CursorIcon::Help => Shape::Help,
        CursorIcon::Pointer => Shape::Pointer,
        CursorIcon::Progress => Shape::Progress,
        CursorIcon::Wait => Shape::Wait,
        CursorIcon::Cell => Shape::Cell,
        CursorIcon::Crosshair => Shape::Crosshair,
        CursorIcon::Text => Shape::Text,
        CursorIcon::VerticalText => Shape::VerticalText,
        CursorIcon::Alias => Shape::Alias,
        CursorIcon::Copy => Shape::Copy,
        CursorIcon::Move => Shape::Move,
        CursorIcon::NoDrop => Shape::NoDrop,
        CursorIcon::NotAllowed => Shape::NotAllowed,
        CursorIcon::Grab => Shape::Grab,
        CursorIcon::Grabbing => Shape::Grabbing,
        CursorIcon::EResize => Shape::EResize,
        CursorIcon::NResize => Shape::NResize,
        CursorIcon::NeResize => Shape::NeResize,
        CursorIcon::NwResize => Shape::NwResize,
        CursorIcon::SResize => Shape::SResize,
        CursorIcon::SeResize => Shape::SeResize,
        CursorIcon::SwResize => Shape::SwResize,
        CursorIcon::WResize => Shape::WResize,
        CursorIcon::EwResize => Shape::EwResize,
        CursorIcon::NsResize => Shape::NsResize,
        CursorIcon::NeswResize => Shape::NeswResize,
        CursorIcon::NwseResize => Shape::NwseResize,
        CursorIcon::ColResize => Shape::ColResize,
        CursorIcon::RowResize => Shape::RowResize,
        CursorIcon::AllScroll => Shape::AllScroll,
        CursorIcon::ZoomIn => Shape::ZoomIn,
        CursorIcon::ZoomOut => Shape::ZoomOut,
        _ => Shape::Default,
    }
}

impl Kinesis {
    /// Change la taille ou l'échelle de la fenêtre hôte.
    fn ajuster(&mut self, logique: Size<i32, Logical>, echelle: f64) {
        let Some(hote) = self.surface.hote() else {
            return;
        };
        if hote.logique != logique || hote.echelle != echelle {
            hote.logique = logique;
            hote.echelle = echelle;
            hote.tampons.clear();
            self.redimensionner();
        }
    }

    /// Reprend la disposition de la session hôte.
    fn disposition(&mut self, fichier: File, poids: u32) -> Result<()> {
        let mut texte = vec![0; poids as usize];
        fichier.read_exact_at(&mut texte, 0)?;
        let texte = String::from_utf8(texte)?;
        let clavier = self.siege.get_keyboard().context("clavier")?;
        clavier.set_keymap_from_string(self, texte)?;
        Ok(())
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        surface: &xdg_surface::XdgSurface,
        evenement: xdg_surface::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = evenement {
            surface.ack_configure(serial);
            if let Some(hote) = kinesis.surface.hote() {
                hote.configuree = true;
            }
            kinesis.redessiner();
            kinesis.image_voulue();
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        evenement: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                let echelle = kinesis.surface.echelle();
                kinesis.ajuster((width, height).into(), echelle);
            }
            xdg_toplevel::Event::Close => kinesis.arret.stop(),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        _: &WpFractionalScaleV1,
        evenement: wp_fractional_scale_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = evenement
            && let Some(hote) = kinesis.surface.hote()
        {
            let logique = hote.logique;
            kinesis.ajuster(logique, f64::from(scale) / 120.0);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(hote) = kinesis.surface.hote() {
            hote.trame = false;
        }
        kinesis.image_voulue();
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        objet: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(hote) = kinesis.surface.hote() {
            for tampon in &mut hote.tampons {
                tampon.libre |= tampon.objet == *objet;
            }
        }
        kinesis.image_voulue();
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Kinesis {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        evenement: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = evenement {
            base.pong(serial);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        siege: &wl_seat::WlSeat,
        evenement: wl_seat::Event,
        (): &(),
        _: &Connection,
        file: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capacites),
        } = evenement
        else {
            return;
        };
        let Some(hote) = kinesis.surface.hote() else {
            return;
        };
        if capacites.contains(wl_seat::Capability::Keyboard) && hote.clavier.is_none() {
            hote.clavier = Some(siege.get_keyboard(file, ()));
        }
        if capacites.contains(wl_seat::Capability::Pointer) && hote.souris.is_none() {
            let pointeur = siege.get_pointer(file, ());
            hote.souris = Some(Souris {
                forme: hote
                    .curseurs
                    .as_ref()
                    .map(|curseurs| curseurs.get_pointer(&pointeur, file, ())),
                pointeur,
                entree: 0,
                defilement: None,
            });
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        evenement: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                if let Err(erreur) = kinesis.disposition(fd.into(), size) {
                    warn!("disposition de l'hôte ignorée : {erreur:#}");
                }
            }
            wl_keyboard::Event::Key {
                time,
                key,
                state: WEnum::Value(etat),
                ..
            } => {
                let etat = if etat == wl_keyboard::KeyState::Released {
                    KeyState::Released
                } else {
                    KeyState::Pressed
                };
                // XKB numérote les touches à partir de 8.
                let code = Keycode::new(key.saturating_add(8));
                kinesis.frapper(code, etat, InputTime::from_millis(time));
            }
            wl_keyboard::Event::Enter { .. } => {
                if let Some(hote) = kinesis.surface.hote() {
                    hote.arrivee = true;
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_locked, group, ..
            } => {
                let arrivee = kinesis
                    .surface
                    .hote()
                    .is_some_and(|hote| std::mem::take(&mut hote.arrivee));
                if arrivee && let Some(clavier) = kinesis.siege.get_keyboard() {
                    clavier.with_xkb_state(kinesis, |mut etat| {
                        etat.set_modifier_mask(0, 0, mods_locked, group);
                    });
                }
            }
            wl_keyboard::Event::Leave { .. } => kinesis.lacher(),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Kinesis {
    fn event(
        kinesis: &mut Self,
        _: &wl_pointer::WlPointer,
        evenement: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                if let Some(hote) = kinesis.surface.hote() {
                    if let Some(souris) = &mut hote.souris {
                        souris.entree = serial;
                    }
                    hote.curseur(&CursorImageStatus::default_named());
                }
                kinesis.souris((surface_x, surface_y).into(), InputTime::now());
            }
            wl_pointer::Event::Motion {
                time,
                surface_x,
                surface_y,
            } => kinesis.souris((surface_x, surface_y).into(), InputTime::from_millis(time)),
            wl_pointer::Event::Button {
                time,
                button,
                state: WEnum::Value(etat),
                ..
            } => {
                let etat = if etat == wl_pointer::ButtonState::Pressed {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                kinesis.bouton(button, etat, InputTime::from_millis(time));
            }
            wl_pointer::Event::Frame => {
                let defilement = kinesis
                    .surface
                    .hote()
                    .and_then(|hote| hote.souris.as_mut()?.defilement.take());
                if let Some(trame) = defilement {
                    kinesis.molette(trame);
                }
            }
            _ => {
                let souris = kinesis.surface.hote().and_then(|hote| hote.souris.as_mut());
                if let Some(souris) = souris {
                    souris.defiler(&evenement);
                }
            }
        }
    }
}

impl Souris {
    /// Accumule un défilement jusqu'à la fin de sa trame.
    fn defiler(&mut self, evenement: &wl_pointer::Event) {
        let sens = |axe: &WEnum<wl_pointer::Axis>| match axe {
            WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Axis::Horizontal,
            _ => Axis::Vertical,
        };
        let temps = match evenement {
            wl_pointer::Event::Axis { time, .. } | wl_pointer::Event::AxisStop { time, .. } => {
                InputTime::from_millis(*time)
            }
            wl_pointer::Event::AxisSource { .. } | wl_pointer::Event::AxisValue120 { .. } => {
                InputTime::now()
            }
            _ => return,
        };
        let trame = self
            .defilement
            .take()
            .unwrap_or_else(|| AxisFrame::new(temps));
        self.defilement = Some(match evenement {
            wl_pointer::Event::Axis { axis, value, .. } => trame.value(sens(axis), *value),
            wl_pointer::Event::AxisStop { axis, .. } => trame.stop(sens(axis)),
            wl_pointer::Event::AxisValue120 { axis, value120 } => trame.v120(sens(axis), *value120),
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(source),
            } => trame.source(match source {
                wl_pointer::AxisSource::Finger => AxisSource::Finger,
                wl_pointer::AxisSource::Continuous => AxisSource::Continuous,
                wl_pointer::AxisSource::WheelTilt => AxisSource::WheelTilt,
                _ => AxisSource::Wheel,
            }),
            _ => trame,
        });
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Kinesis {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Kinesis: ignore wl_compositor::WlCompositor);
delegate_noop!(Kinesis: ignore wl_surface::WlSurface);
delegate_noop!(Kinesis: ignore ZwpLinuxDmabufV1);
delegate_noop!(Kinesis: ignore ZwpLinuxBufferParamsV1);
delegate_noop!(Kinesis: ignore WpViewporter);
delegate_noop!(Kinesis: ignore WpViewport);
delegate_noop!(Kinesis: ignore WpFractionalScaleManagerV1);
delegate_noop!(Kinesis: ignore WpCursorShapeManagerV1);
delegate_noop!(Kinesis: ignore WpCursorShapeDeviceV1);
