//! A real X11 client of the tests: a window, keys it echoes into its title,
//! and the selections of the clipboard. Pure Rust (`x11rb`), it talks to
//! Xwayland alone.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureNotifyEvent, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask,
    ExposeEvent, KeyPressEvent, PropMode, Rectangle, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
    SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
// The convenience properties and the serialization of the raw events.
use x11rb::wrapper::ConnectionExt as _;
use x11rb::x11_utils::Serialize as _;

/// The keys of the tests: the evdev codes of the lowercase letters, mapped
/// back from the X keycodes (an X keycode is its evdev code plus 8).
const TOUCHES: &[(u32, char)] = &[
    (30, 'a'),
    (48, 'b'),
    (46, 'c'),
    (32, 'd'),
    (18, 'e'),
    (33, 'f'),
    (34, 'g'),
    (35, 'h'),
    (27, 'i'),
    (36, 'j'),
    (37, 'k'),
    (38, 'l'),
    (39, 'm'),
    (49, 'n'),
    (24, 'o'),
    (25, 'p'),
    (16, 'q'),
    (19, 'r'),
    (31, 's'),
    (20, 't'),
    (22, 'u'),
    (47, 'v'),
    (17, 'w'),
    (45, 'x'),
    (21, 'y'),
    (44, 'z'),
];

/// The table the essai turns words into evdev codes with.
pub fn touches() -> &'static [(u32, char)] {
    TOUCHES
}

/// What the client lives through, read by the test.
#[derive(Default)]
pub struct Partage {
    /// The letters its keyboard gave it, in order.
    pub frappe: String,
    /// The size the server knows of its window (the raw X11 pixels).
    pub taille: Option<(u32, u32)>,
    /// What it last received from the clipboard.
    pub presse: String,
    /// True once the clipboard request came back with an answer.
    pub presse_repondu: bool,
}

/// What the test asks the client to do.
enum Ordre {
    /// Offers this text on the clipboard.
    Offrir(String),
    /// Asks the clipboard for its content.
    Demander,
    /// Destroys the window: the polite way to close.
    Fermer,
}

pub struct ClientX11 {
    pub partage: Arc<Mutex<Partage>>,
    ordres: std::sync::mpsc::Sender<Ordre>,
    fil: Option<std::thread::JoinHandle<()>>,
}

impl ClientX11 {
    /// Opens a window on this X display. When it returns, the window is
    /// mapped, named, and drawn.
    pub fn open(display: u32, classe: &str) -> Result<Self, String> {
        let (connexion, ecran) = x11rb::connect(Some(&format!(":{display}")))
            .map_err(|erreur| format!("connexion au display :{display} : {erreur}"))?;
        let racine = connexion.setup().roots[ecran].root;
        let fond = connexion.setup().roots[ecran].white_pixel;

        let fenetre = connexion.generate_id().map_err(|e| e.to_string())?;
        connexion
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                fenetre,
                racine,
                0,
                0,
                300,
                200,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new().background_pixel(fond).event_mask(
                    EventMask::KEY_PRESS
                        | EventMask::EXPOSURE
                        | EventMask::STRUCTURE_NOTIFY
                        | EventMask::PROPERTY_CHANGE,
                ),
            )
            .map_err(|e| e.to_string())?;
        // Its class, so the compositor sees it like a program of its own.
        connexion
            .change_property8(
                PropMode::REPLACE,
                fenetre,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                format!("{classe}\0{classe}\0").as_bytes(),
            )
            .map_err(|e| e.to_string())?;
        connexion
            .change_property8(
                PropMode::REPLACE,
                fenetre,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                classe.as_bytes(),
            )
            .map_err(|e| e.to_string())?;

        let crayon = connexion.generate_id().map_err(|e| e.to_string())?;
        connexion
            .create_gc(crayon, fenetre, &CreateGCAux::new().foreground(!fond))
            .map_err(|e| e.to_string())?;

        let presse_papiers = atome(&connexion, "CLIPBOARD")?;
        let cibles = atome(&connexion, "TARGETS")?;
        let utf8 = atome(&connexion, "UTF8_STRING")?;
        let recu = atome(&connexion, "TEXTE_RECU")?;

        connexion.map_window(fenetre).map_err(|e| e.to_string())?;
        // Painted at once: the content makes the compositor open the window.
        connexion
            .poly_fill_rectangle(
                fenetre,
                crayon,
                &[Rectangle {
                    x: 0,
                    y: 0,
                    width: 300,
                    height: 200,
                }],
            )
            .map_err(|e| e.to_string())?;
        connexion.flush().map_err(|e| e.to_string())?;

        let partage: Arc<Mutex<Partage>> = Default::default();
        let (envoi, reception) = std::sync::mpsc::channel::<Ordre>();
        let partage_du_fil = partage.clone();
        let fil = std::thread::spawn(move || {
            let mut offre = String::new();
            let mut frappe = String::new();
            let mut vivante = true;
            // Set once asked, done once another window owns the selection:
            // the compositor's bridge takes it within a few milliseconds.
            let mut demande_en_cours = false;
            while vivante {
                if demande_en_cours
                    && let Ok(reponse) = connexion.get_selection_owner(presse_papiers)
                    && let Ok(proprietaire) = reponse.reply()
                    && proprietaire.owner != fenetre
                {
                    let _ = connexion.convert_selection(
                        fenetre,
                        presse_papiers,
                        utf8,
                        recu,
                        x11rb::CURRENT_TIME,
                    );
                    demande_en_cours = false;
                }
                while let Ok(ordre) = reception.try_recv() {
                    match ordre {
                        Ordre::Offrir(texte) => {
                            offre = texte;
                            // Owning the selection: the requests will come
                            // as events, wherever the keyboard is.
                            let _ = connexion.set_selection_owner(
                                fenetre,
                                presse_papiers,
                                x11rb::CURRENT_TIME,
                            );
                        }
                        Ordre::Demander => {
                            demande_en_cours = true;
                        }
                        Ordre::Fermer => {
                            let _ = connexion.destroy_window(fenetre);
                            vivante = false;
                        }
                    }
                    let _ = connexion.flush();
                }
                match connexion.poll_for_event() {
                    Ok(Some(evenement)) => {
                        traiter(
                            &connexion,
                            evenement,
                            fenetre,
                            crayon,
                            (presse_papiers, cibles, utf8, recu),
                            &offre,
                            &mut frappe,
                            &partage_du_fil,
                        );
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                    Err(_) => break,
                }
                let _ = connexion.flush();
            }
        });
        Ok(Self {
            partage,
            ordres: envoi,
            fil: Some(fil),
        })
    }

    /// Offers this text on the clipboard.
    pub fn offre(&self, texte: &str) {
        let _ = self.ordres.send(Ordre::Offrir(texte.to_owned()));
    }

    /// Asks the clipboard for its content.
    pub fn demande_presse(&self) {
        let _ = self.ordres.send(Ordre::Demander);
    }

    /// Closes the window the polite way, and waits for the client to end.
    pub fn ferme(&mut self) {
        let _ = self.ordres.send(Ordre::Fermer);
        if let Some(fil) = self.fil.take() {
            let _ = fil.join();
        }
    }
}

impl Drop for ClientX11 {
    fn drop(&mut self) {
        let _ = self.ordres.send(Ordre::Fermer);
        if let Some(fil) = self.fil.take() {
            let _ = fil.join();
        }
    }
}

pub fn atome(connexion: &RustConnection, nom: &str) -> Result<u32, String> {
    connexion
        .intern_atom(false, nom.as_bytes())
        .map_err(|e| e.to_string())?
        .reply()
        .map(|reponse| reponse.atom)
        .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn traiter(
    connexion: &RustConnection,
    evenement: Event,
    fenetre: u32,
    crayon: u32,
    atomes: (u32, u32, u32, u32),
    offre: &str,
    frappe: &mut String,
    partage: &Arc<Mutex<Partage>>,
) {
    let (_, cibles, utf8, recu) = atomes;
    match evenement {
        Event::Expose(ExposeEvent { window, count, .. }) if window == fenetre && count == 0 => {
            let _ = connexion.poly_fill_rectangle(
                fenetre,
                crayon,
                &[Rectangle {
                    x: 0,
                    y: 0,
                    width: 300,
                    height: 200,
                }],
            );
        }
        Event::KeyPress(KeyPressEvent { detail, .. }) => {
            // The X keycode is the evdev code plus 8: back to the letter.
            let Some((_, lettre)) = TOUCHES
                .iter()
                .find(|(code, _)| code + 8 == u32::from(detail))
            else {
                return;
            };
            frappe.push(*lettre);
            partage.lock().unwrap().frappe = frappe.clone();
            // It echoes into its title: the compositor sees the change.
            let _ = connexion.change_property8(
                PropMode::REPLACE,
                fenetre,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                frappe.as_bytes(),
            );
        }
        Event::ConfigureNotify(ConfigureNotifyEvent { window, .. }) if window == fenetre => {
            if let Ok(reponse) = connexion.get_geometry(fenetre)
                && let Ok(geometrie) = reponse.reply()
            {
                partage.lock().unwrap().taille =
                    Some((u32::from(geometrie.width), u32::from(geometrie.height)));
            }
        }
        Event::SelectionRequest(requete) => {
            repondre(connexion, &requete, cibles, utf8, offre);
        }
        Event::SelectionNotify(notify) => {
            if notify.property == x11rb::NONE {
                partage.lock().unwrap().presse_repondu = true;
                return;
            }
            let Ok(reponse) =
                connexion.get_property(false, notify.requestor, notify.property, utf8, 0, 8192)
            else {
                return;
            };
            let Ok(propriete) = reponse.reply() else {
                return;
            };
            let texte = String::from_utf8_lossy(&propriete.value).to_string();
            let mut partage = partage.lock().unwrap();
            partage.presse = texte;
            partage.presse_repondu = true;
            let _ = connexion.delete_property(notify.requestor, recu);
        }
        _ => {}
    }
}

/// Answers a selection request of the compositor: it wants what we offered.
fn repondre(
    connexion: &RustConnection,
    requete: &SelectionRequestEvent,
    cibles: u32,
    utf8: u32,
    offre: &str,
) {
    let cible = requete.target;
    // ICCCM: without a property of its own, the target is the property.
    let propriete = if requete.property == x11rb::NONE {
        cible
    } else {
        requete.property
    };
    if cible == cibles {
        // What we can give, the way a clipboard manager asks.
        let _ = connexion.change_property32(
            PropMode::REPLACE,
            requete.requestor,
            propriete,
            AtomEnum::ATOM,
            &[utf8, u32::from(AtomEnum::STRING)],
        );
        envoi(connexion, requete, propriete);
    } else if !offre.is_empty() && (cible == utf8 || cible == u32::from(AtomEnum::STRING)) {
        let _ = connexion.change_property8(
            PropMode::REPLACE,
            requete.requestor,
            propriete,
            AtomEnum::STRING,
            offre.as_bytes(),
        );
        envoi(connexion, requete, propriete);
    } else {
        // Nothing to give: no property says so.
        envoi(connexion, requete, x11rb::NONE);
    }
}

/// Tells the requester that the answer stands in its property.
pub fn envoi(connexion: &RustConnection, requete: &SelectionRequestEvent, propriete: u32) {
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: x11rb::CURRENT_TIME,
        requestor: requete.requestor,
        selection: requete.selection,
        target: requete.target,
        property: propriete,
    };
    // The event goes on the wire as its raw bytes.
    let mut octets = [0u8; 32];
    octets[..notify.serialize().len()].copy_from_slice(&notify.serialize());
    let _ = connexion.send_event(false, requete.requestor, EventMask::NO_EVENT, octets);
    let _ = connexion.flush();
}
