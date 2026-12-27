//! A small input method, for the demonstration of QUO-8: it proposes words
//! as fcitx5 proposes characters, for the machines that do not have it.
//!
//! It takes the keyboard while a text field is open. What is typed stays
//! underlined in the field; the words that begin like it stand in the
//! candidate window. A click or a digit chooses one, space keeps the letters.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use anyhow::Result;
use noto_sans_mono_bitmap::{FontWeight, RasterHeight, get_raster, get_raster_width};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_keyboard_grab_v2, zwp_input_method_manager_v2, zwp_input_method_v2,
    zwp_input_popup_surface_v2,
};
use xkbcommon::xkb;

const MOTS: &[&str] = &[
    "bonjour",
    "bonsoir",
    "bonne nuit",
    "bonbon",
    "kinesis",
    "merci",
    "salut",
    "fenetre",
    "ecran",
];
const LIGNE: i32 = 34;
const LARGEUR: i32 = 220;
const FOND: [u8; 3] = [0x1b, 0x20, 0x2b];
const SURVOL: [u8; 3] = [0x2f, 0x5d, 0x8a];
const TEXTE: [u8; 3] = [0xec, 0xed, 0xee];

struct Etat {
    poignee: QueueHandle<Etat>,
    shm: wl_shm::WlShm,
    methode: zwp_input_method_v2::ZwpInputMethodV2,
    fenetre: wl_surface::WlSurface,
    prise: Option<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2>,
    clavier: Option<xkb::State>,
    active: bool,
    serie: u32,
    frappe: String,
    /// The row under the mouse.
    ligne: Option<usize>,
    y: f64,
}

fn main() -> Result<()> {
    let connexion = Connection::connect_to_env()?;
    let (objets, mut file) = registry_queue_init::<Etat>(&connexion)?;
    let poignee = file.handle();
    let compositeur: wl_compositor::WlCompositor = objets.bind(&poignee, 4..=6, ())?;
    let siege: wl_seat::WlSeat = objets.bind(&poignee, 1..=5, ())?;
    let gerant: zwp_input_method_manager_v2::ZwpInputMethodManagerV2 =
        objets.bind(&poignee, 1..=1, ())?;
    let methode = gerant.get_input_method(&siege, &poignee, ());
    let fenetre = compositeur.create_surface(&poignee, ());
    methode.get_input_popup_surface(&fenetre, &poignee, ());
    siege.get_pointer(&poignee, ());
    let mut etat = Etat {
        shm: objets.bind(&poignee, 1..=1, ())?,
        poignee,
        methode,
        fenetre,
        prise: None,
        clavier: None,
        active: false,
        serie: 0,
        frappe: String::new(),
        ligne: None,
        y: 0.0,
    };
    loop {
        file.blocking_dispatch(&mut etat)?;
    }
}

impl Etat {
    fn proposes(&self) -> Vec<&'static str> {
        let commence = |mot: &&&str| !self.frappe.is_empty() && mot.starts_with(&self.frappe);
        MOTS.iter().filter(commence).copied().collect()
    }

    fn press(&mut self, lettre: char) {
        let choix = lettre.to_digit(10).and_then(|n| n.checked_sub(1));
        match lettre {
            '\u{8}' => {
                self.frappe.pop();
            }
            ' ' | '\r' => return self.write(&(self.frappe.clone() + " ")),
            _ if choix.is_some() => return self.choose(choix.unwrap_or_default() as usize),
            _ if lettre.is_control() => return,
            _ => self.frappe.push(lettre),
        }
        let fin = self.frappe.len() as i32;
        self.methode
            .set_preedit_string(self.frappe.clone(), fin, fin);
        self.methode.commit(self.serie);
        self.draw();
    }

    fn choose(&mut self, rang: usize) {
        if let Some(mot) = self.proposes().get(rang) {
            self.write(mot);
        }
    }

    fn write(&mut self, texte: &str) {
        self.methode.commit_string(texte.to_owned());
        self.methode.commit(self.serie);
        self.frappe.clear();
        self.draw();
    }

    /// Shows the words, or nothing when there is none.
    fn draw(&self) {
        let mots = self.proposes();
        if mots.is_empty() || !self.active {
            self.fenetre.attach(None, 0, 0);
            self.fenetre.commit();
            return;
        }
        let hauteur = LIGNE * mots.len() as i32;
        let mut pixels = Vec::with_capacity((LARGEUR * hauteur * 4) as usize);
        for y in 0..hauteur {
            let sous = self.ligne == Some((y / LIGNE) as usize);
            let [r, v, b] = if sous { SURVOL } else { FOND };
            pixels.extend([b, v, r, 255].repeat(LARGEUR as usize));
        }
        let corps = RasterHeight::Size20;
        let pas = get_raster_width(FontWeight::Regular, corps);
        for (rang, mot) in mots.iter().enumerate() {
            let texte = format!("{} {mot}", rang + 1);
            for (colonne, lettre) in texte.chars().enumerate() {
                let Some(dessin) = get_raster(lettre, FontWeight::Regular, corps) else {
                    continue;
                };
                for (dy, ligne) in dessin.rows().enumerate() {
                    for (dx, force) in ligne.iter().enumerate() {
                        let x = 12 + colonne * pas + dx;
                        let y = rang * LIGNE as usize + 7 + dy;
                        let debut = (y * LARGEUR as usize + x) * 4;
                        let voulu = [TEXTE[2], TEXTE[1], TEXTE[0]];
                        for (pixel, voulu) in pixels[debut..debut + 3].iter_mut().zip(voulu) {
                            let force = u16::from(*force);
                            let mele = u16::from(*pixel) * (255 - force) + u16::from(voulu) * force;
                            *pixel = (mele / 255) as u8;
                        }
                    }
                }
            }
        }
        if let Err(erreur) = self.show(&pixels, hauteur) {
            eprintln!("candidats : {erreur:#}");
        }
    }

    fn show(&self, pixels: &[u8], hauteur: i32) -> Result<()> {
        let chemin = std::env::temp_dir().join(format!("kinesis-candidats-{}", std::process::id()));
        let mut fichier = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&chemin)?;
        std::fs::remove_file(&chemin)?;
        fichier.write_all(pixels)?;
        let reserve = self
            .shm
            .create_pool(fichier.as_fd(), pixels.len() as i32, &self.poignee, ());
        let format = wl_shm::Format::Argb8888;
        let tampon =
            reserve.create_buffer(0, LARGEUR, hauteur, LARGEUR * 4, format, &self.poignee, ());
        reserve.destroy();
        self.fenetre.attach(Some(&tampon), 0, 0);
        self.fenetre.damage_buffer(0, 0, LARGEUR, hauteur);
        self.fenetre.commit();
        Ok(())
    }

    fn point(&mut self, y: f64) {
        self.y = y;
        let ligne = Some((y / f64::from(LIGNE)) as usize);
        if self.ligne != ligne {
            self.ligne = ligne;
            self.draw();
        }
    }
}

impl Dispatch<zwp_input_method_v2::ZwpInputMethodV2, ()> for Etat {
    fn event(
        etat: &mut Self,
        methode: &zwp_input_method_v2::ZwpInputMethodV2,
        evenement: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        poignee: &QueueHandle<Self>,
    ) {
        match evenement {
            zwp_input_method_v2::Event::Activate => etat.active = true,
            zwp_input_method_v2::Event::Deactivate => etat.active = false,
            zwp_input_method_v2::Event::Unavailable => {
                eprintln!("candidats : une autre méthode de saisie tient déjà le siège");
                std::process::exit(1);
            }
            zwp_input_method_v2::Event::Done => {
                etat.serie += 1;
                if etat.active && etat.prise.is_none() {
                    etat.prise = Some(methode.grab_keyboard(poignee, ()));
                } else if !etat.active
                    && let Some(prise) = etat.prise.take()
                {
                    prise.release();
                    etat.frappe.clear();
                    etat.draw();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
        evenement: zwp_input_method_keyboard_grab_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_keyboard_grab_v2::Event;
        match evenement {
            Event::Keymap { fd, size, .. } => {
                // SAFETY: the crate of the workspace reads the file, it maps
                // nothing.
                #[allow(unsafe_code)]
                let carte = unsafe {
                    xkb::Keymap::new_from_fd(&xkb::Context::new(0), fd, size as usize, 1, 0)
                };
                etat.clavier = carte.ok().flatten().map(|carte| xkb::State::new(&carte));
            }
            Event::Key {
                key,
                state: WEnum::Value(sens),
                ..
            } => {
                let Some(clavier) = &mut etat.clavier else {
                    return;
                };
                let touche = xkb::Keycode::new(key + 8);
                let lettre = clavier.key_get_one_sym(touche).key_char();
                let enfoncee = sens == wl_keyboard::KeyState::Pressed;
                clavier.update_key(
                    touche,
                    if enfoncee {
                        xkb::KeyDirection::Down
                    } else {
                        xkb::KeyDirection::Up
                    },
                );
                if let Some(lettre) = lettre.filter(|_| enfoncee) {
                    etat.press(lettre);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Etat {
    fn event(
        etat: &mut Self,
        _: &wl_pointer::WlPointer,
        evenement: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match evenement {
            wl_pointer::Event::Enter { surface_y, .. }
            | wl_pointer::Event::Motion { surface_y, .. } => etat.point(surface_y),
            wl_pointer::Event::Leave { .. } => {
                etat.ligne = None;
                etat.draw();
            }
            wl_pointer::Event::Button {
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => etat.choose((etat.y / f64::from(LIGNE)) as usize),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Etat {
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

delegate_noop!(Etat: ignore wl_buffer::WlBuffer);
delegate_noop!(Etat: ignore wl_compositor::WlCompositor);
delegate_noop!(Etat: ignore wl_seat::WlSeat);
delegate_noop!(Etat: ignore wl_shm::WlShm);
delegate_noop!(Etat: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Etat: ignore wl_surface::WlSurface);
delegate_noop!(Etat: ignore zwp_input_method_manager_v2::ZwpInputMethodManagerV2);
delegate_noop!(Etat: ignore zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2);
