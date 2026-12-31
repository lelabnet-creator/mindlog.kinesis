//! The host window: Kinesis nested, a client of the running session.
//!
//! Images are drawn into textures the host session reads directly (dmabuf),
//! without a copy. The keyboard and the mouse come from it.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use anyhow::{Context, Result};
use calloop_wayland_source::WaylandSource;
use smithay::backend::allocator::Buffer;
use smithay::backend::allocator::Fourcc;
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
use crate::partage::export;
use crate::surface::{DIX_BITS, FORMAT, texture};

/// The size of the window if the host session does not impose one.
const TAILLE: (i32, i32) = (1440, 900);

/// One image on screen, one waiting, one being drawn.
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
    /// The format of the images sent to the host (AFF-6): 8-bit unless the
    /// decision asked for ten bits, and the host session took them — the
    /// exported dmabufs carry the format of the textures, the host imports
    /// what it knows of. A host that refuses the wide format shows nothing
    /// of the window: asking for ten bits here is the decision of a host
    /// that can.
    format: Fourcc,
    /// The host session gave the first size.
    configuree: bool,
    /// An image left and is not on screen yet.
    trame: bool,
    /// The keyboard just arrived, with these keys held: they and its locks
    /// remain to be taken up.
    arrivee: Option<Vec<Keycode>>,
    /// The modifiers that were already held then. Their release plays
    /// nothing: their press was for another window.
    reprises: Vec<Keycode>,
    tampons: Vec<Tampon>,
    /// How many images were drawn: what says how old the one of a buffer is.
    dessinees: u64,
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
    /// Which of the images it holds, if it holds one whole.
    tenue: Option<u64>,
}

impl Drop for Tampon {
    fn drop(&mut self) {
        self.objet.destroy();
    }
}

impl Hote {
    pub fn open(boucle: &EventLoop<'static, Kinesis>) -> Result<Self> {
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
            format: FORMAT,
            configuree: false,
            trame: false,
            arrivee: None,
            reprises: Vec::new(),
            tampons: Vec::new(),
            dessinees: 0,
        })
    }

    /// Asks for the bit depth of the images sent to the host (AFF-6), the
    /// way a screen of the session takes its own. The buffers already built
    /// carry the old format: they are dropped, the next image rebuilds them.
    pub fn demander_profondeur(&mut self, dix_bits: bool) {
        let voulu = if dix_bits { DIX_BITS } else { FORMAT };
        if self.format == voulu {
            return;
        }
        self.format = voulu;
        self.tampons.clear();
    }

    pub fn size(&self) -> Size<i32, Physical> {
        self.logique
            .to_f64()
            .to_physical(self.echelle)
            .to_i32_round()
    }

    pub fn scale(&self) -> f64 {
        self.echelle
    }

    /// True if an image can leave now.
    pub fn ready(&self) -> bool {
        self.configuree
            && !self.trame
            && (self.tampons.len() < TAMPONS || self.tampons.iter().any(|tampon| tampon.libre))
    }

    pub fn draw(
        &mut self,
        moteur: &mut GlesRenderer,
        dessin: impl FnOnce(&mut GlesRenderer, &mut GlesTarget<'_>, usize) -> Result<Option<SyncPoint>>,
    ) -> Result<bool> {
        let taille = self.size();
        let libres = (0..self.tampons.len()).filter(|&rang| self.tampons[rang].libre);
        let rang = match libres.max_by_key(|&rang| self.tampons[rang].tenue) {
            Some(rang) => rang,
            None => {
                self.tampons.push(self.create_buffer(moteur, taille)?);
                self.tampons.len() - 1
            }
        };
        let tampon = &mut self.tampons[rang];
        // A drawing that fails leaves a buffer nobody can tell anything of.
        let tenue = tampon.tenue.take();
        let age = tenue.map_or(0, |tenue| self.dessinees - tenue + 1);
        let fini = {
            let mut cible = moteur.bind(&mut tampon.texture)?;
            dessin(moteur, &mut cible, age as usize)?
        };
        let Some(fini) = fini else {
            tampon.tenue = tenue;
            return Ok(false);
        };
        self.dessinees += 1;
        tampon.tenue = Some(self.dessinees);
        // Nothing tells the host when the card is done drawing: wait for it,
        // or it would show an incomplete image.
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

    /// A texture, and the Wayland buffer sharing it with the host.
    fn create_buffer(
        &self,
        moteur: &mut GlesRenderer,
        taille: Size<i32, Physical>,
    ) -> Result<Tampon> {
        let texture = texture(moteur, self.format, taille)?;
        let partage = export(moteur, &texture, taille).context("partage de l'image")?;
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
            tenue: None,
        })
    }

    pub fn set_cursor(&self, image: &CursorImageStatus) {
        let Some(souris) = &self.souris else {
            return;
        };
        match image {
            CursorImageStatus::Hidden => souris.pointeur.set_cursor(souris.entree, None, 0, 0),
            CursorImageStatus::Named(icone) => {
                if let Some(forme) = &souris.forme {
                    forme.set_shape(souris.entree, cursor_shape(*icone));
                }
            }
            CursorImageStatus::Surface(_) => {}
        }
    }
}

fn cursor_shape(icone: CursorIcon) -> Shape {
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
    /// Changes the size or the scale of the host window.
    fn resize_host(&mut self, logique: Size<i32, Logical>, echelle: f64) {
        let Some(hote) = self.surface.host() else {
            return;
        };
        if hote.logique != logique || hote.echelle != echelle {
            hote.logique = logique;
            hote.echelle = echelle;
            hote.tampons.clear();
            self.resize_output();
        }
    }

    /// Takes up the keymap of the host session.
    fn apply_keymap(&mut self, fichier: File, poids: u32) -> Result<()> {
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
            if let Some(hote) = kinesis.surface.host() {
                hote.configuree = true;
            }
            kinesis.redraw();
            kinesis.render_if_ready();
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
                let echelle = kinesis.surface.scale();
                kinesis.resize_host((width, height).into(), echelle);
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
            && let Some(hote) = kinesis.surface.host()
        {
            let logique = hote.logique;
            kinesis.resize_host(logique, f64::from(scale) / 120.0);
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
        if let Some(hote) = kinesis.surface.host() {
            hote.trame = false;
        }
        kinesis.render_if_ready();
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
        if let Some(hote) = kinesis.surface.host() {
            for tampon in &mut hote.tampons {
                tampon.libre |= tampon.objet == *objet;
            }
        }
        kinesis.render_if_ready();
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
        let Some(hote) = kinesis.surface.host() else {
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
                if let Err(erreur) = kinesis.apply_keymap(fd.into(), size) {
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
                // XKB numbers keys from 8 up.
                let code = Keycode::new(key.saturating_add(8));
                let temps = InputTime::from_millis(time);
                let reprise = kinesis.surface.host().and_then(|hote| {
                    let rang = hote.reprises.iter().position(|tenue| *tenue == code)?;
                    Some(hote.reprises.swap_remove(rang))
                });
                if reprise.is_some() && etat == KeyState::Released {
                    kinesis.let_go_modifier(code, temps);
                } else {
                    kinesis.press_key(code, etat, temps, true);
                }
            }
            wl_keyboard::Event::Enter { keys, .. } => {
                if let Some(hote) = kinesis.surface.host() {
                    let (codes, _) = keys.as_chunks::<4>();
                    let codes = codes.iter().map(|code| u32::from_ne_bytes(*code));
                    hote.arrivee = Some(
                        codes
                            .map(|code| Keycode::new(code.saturating_add(8)))
                            .collect(),
                    );
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_locked, group, ..
            } => {
                let arrivee = kinesis.surface.host().and_then(|hote| hote.arrivee.take());
                if let Some(tenues) = arrivee {
                    let reprises = kinesis.take_up_keyboard(tenues, mods_locked, group);
                    if let Some(hote) = kinesis.surface.host() {
                        hote.reprises = reprises;
                    }
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                if let Some(hote) = kinesis.surface.host() {
                    hote.arrivee = None;
                    hote.reprises.clear();
                }
                kinesis.release_all();
            }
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
                if let Some(hote) = kinesis.surface.host() {
                    if let Some(souris) = &mut hote.souris {
                        souris.entree = serial;
                    }
                    hote.set_cursor(&CursorImageStatus::default_named());
                }
                kinesis.move_pointer((surface_x, surface_y).into(), InputTime::now());
            }
            wl_pointer::Event::Motion {
                time,
                surface_x,
                surface_y,
            } => kinesis.move_pointer((surface_x, surface_y).into(), InputTime::from_millis(time)),
            // The mouse went to the windows of the host: no edge holds it.
            wl_pointer::Event::Leave { .. } => kinesis.leave_edges(),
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
                kinesis.button(button, etat, InputTime::from_millis(time));
            }
            wl_pointer::Event::Frame => {
                let defilement = kinesis
                    .surface
                    .host()
                    .and_then(|hote| hote.souris.as_mut()?.defilement.take());
                if let Some(trame) = defilement {
                    kinesis.wheel(trame);
                }
            }
            _ => {
                let souris = kinesis.surface.host().and_then(|hote| hote.souris.as_mut());
                if let Some(souris) = souris {
                    souris.accumulate_scroll(&evenement);
                }
            }
        }
    }
}

impl Souris {
    /// Accumulates a scroll until the end of its frame.
    fn accumulate_scroll(&mut self, evenement: &wl_pointer::Event) {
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
