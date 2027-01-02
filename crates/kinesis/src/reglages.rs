//! The settings of Kinesis, and `kinesis.config` that changes them.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use kinesis_config::Valeur;
use kinesis_core::tuiles::{
    self, Regles, ReglesDefilant, ReglesDwindle, ReglesGroupes, ReglesMaitre,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value as Json;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reglages {
    #[serde(rename = "motion")]
    pub mouvement: Mouvement,
    #[serde(rename = "space")]
    pub espace: Espace,
    #[serde(rename = "windows")]
    pub fenetres: Fenetres,
    pub dwindle: ReglesDwindle,
    #[serde(rename = "master")]
    pub maitre: ReglesMaitre,
    #[serde(rename = "scrolling")]
    pub defilant: ReglesDefilant,
    pub monocle: Monocle,
    #[serde(rename = "free")]
    pub libre: Libre,
    #[serde(rename = "groups")]
    pub groupes: Groupes,
    #[serde(rename = "background")]
    pub fond: Fond,
    pub session: Session,
    #[serde(rename = "edges")]
    pub bords: Bords,
    #[serde(rename = "decoration")]
    pub decor: Decor,
    pub animations: Animations,
    pub zoom: Zoom,
    #[serde(rename = "keyboard")]
    pub clavier: Clavier,
    #[serde(rename = "mouse")]
    pub souris: Souris,
    #[serde(rename = "touchpad")]
    pub pave: Pave,
    #[serde(rename = "touchscreen")]
    pub tactile: Tactile,
    #[serde(rename = "gestures")]
    pub gestes: Gestes,
    pub xwayland: Xwayland,
    #[serde(rename = "display")]
    pub affichage: Affichage,
    #[serde(rename = "render")]
    pub rendu: Rendu,
    pub permissions: Permissions,
}

/// The free plan: what attracts a window one drags, and where a new one goes
/// (DISP-9). How close it must come is `windows.snap`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Libre {
    /// How far the mouse must go from a caught window before it lets go, in
    /// pixels of the glass. Never less than `windows.snap`.
    #[serde(rename = "detach_distance")]
    pub decrochage: u8,
    #[serde(rename = "snap_to_centers")]
    pub centres: bool,
    #[serde(rename = "snap_to_view")]
    pub vue: bool,
    /// The step of the grid, in logical pixels. Zero, there is none.
    #[serde(rename = "grid")]
    pub grille: u16,
    /// Lines show what the window lines up with.
    pub guides: bool,
    /// The modifiers that silence the magnet while they are held.
    #[serde(rename = "bypass")]
    pub sans_aimant: String,
    pub placement: Placement,
    /// When the frame of an island shows, with its name.
    #[serde(rename = "island_frame")]
    pub cadre_ilot: CadreIlot,
    #[serde(rename = "minimap")]
    pub carte: Carte,
}

/// The map of the plane, in a corner of the view (DISP-11). The plane is bare
/// unless somebody asks for it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Carte {
    #[serde(rename = "show")]
    pub montrer: MontrerCarte,
    #[serde(rename = "corner")]
    pub coin: CoinDeCarte,
    /// How wide it is, in logical pixels; its height follows the view.
    #[serde(rename = "size", deserialize_with = "map_width")]
    pub taille: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum MontrerCarte {
    #[serde(rename = "never")]
    Jamais,
    /// While the view moves, and a moment after.
    #[serde(rename = "moving")]
    EnChemin,
    #[serde(rename = "always")]
    Toujours,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum CoinDeCarte {
    #[serde(rename = "top_left")]
    HautGauche,
    #[serde(rename = "top_right")]
    HautDroite,
    #[serde(rename = "bottom_left")]
    BasGauche,
    #[serde(rename = "bottom_right")]
    BasDroite,
}

impl Default for Carte {
    fn default() -> Self {
        Self {
            montrer: MontrerCarte::Jamais,
            coin: CoinDeCarte::BasDroite,
            taille: 220,
        }
    }
}

/// Smaller, one could not aim at anything in it.
fn map_width<'de, D: Deserializer<'de>>(source: D) -> Result<u16, D::Error> {
    let taille = u16::deserialize(source)?;
    if (80..=800).contains(&taille) {
        return Ok(taille);
    }
    Err(serde::de::Error::custom("entre 80 et 800 est attendu"))
}

/// When the frame of an island shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum CadreIlot {
    #[serde(rename = "never")]
    Jamais,
    /// While the hand holds it or a window of it, and for a moment after an
    /// action on it.
    #[serde(rename = "touched")]
    Touche,
    /// As long as the active window is of it.
    #[serde(rename = "active")]
    Actif,
    #[serde(rename = "always")]
    Toujours,
}

impl Default for Libre {
    fn default() -> Self {
        Self {
            decrochage: 20,
            centres: true,
            vue: true,
            grille: 0,
            guides: true,
            sans_aimant: "CTRL".into(),
            placement: Placement::Centre,
            cadre_ilot: CadreIlot::Toujours,
            carte: Carte::default(),
        }
    }
}

/// Where a new window of the free plan goes. Each time, beside what it would
/// cover if there is room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Placement {
    /// In the middle of what one sees.
    #[serde(rename = "center")]
    Centre,
    /// Against the active window.
    #[serde(rename = "near")]
    Pres,
    /// In the first free place one sees, as one reads.
    #[serde(rename = "free")]
    Vide,
    /// Under the mouse.
    #[serde(rename = "pointer")]
    Souris,
    /// Where its program last had one.
    #[serde(rename = "last")]
    Derniere,
    /// Against the active window, and into its island.
    #[serde(rename = "island")]
    Ilot,
}

/// The `monocle` layout: what one goes through, and what says where one is
/// (DISP-8).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Monocle {
    /// After the last window comes the first.
    #[serde(rename = "wrap")]
    pub boucle: bool,
    /// How a window takes the place of another. How long it lasts is the
    /// leaf `monocle` of the animations.
    pub transition: Relais,
    /// Says which window one sees, among how many, when it changes.
    #[serde(rename = "indicator")]
    pub indicateur: bool,
    /// How long it stays, in milliseconds.
    #[serde(rename = "indicator_timeout")]
    pub duree: u32,
}

impl Default for Monocle {
    fn default() -> Self {
        Self {
            boucle: true,
            transition: Relais::Fondu,
            indicateur: true,
            duree: 1200,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Relais {
    /// It appears over the other.
    #[serde(rename = "fade")]
    Fondu,
    /// The same, coming from the side it is on in the list.
    #[serde(rename = "slide")]
    Glisse,
    /// The same, growing a little.
    #[serde(rename = "scale")]
    Echelle,
    #[serde(rename = "none")]
    Aucun,
}

/// Who draws (DISP-6, docs/WGPU.md). Read at the start: a session keeps the
/// renderer it began with.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rendu {
    /// `gles`, or `wgpu` on Vulkan. Without Vulkan, GLES draws anyway.
    #[serde(rename = "backend")]
    pub moteur: crate::moteur::Choix,
}

/// What the screens may do with their scan (AFF-5), and what a fullscreen
/// window may arm by itself (AFF-6). The defaults are Hyprland's:
/// `misc:vrr` is 0, `general:allow_tearing` is false, and `render:cm_auto_hdr`
/// is 1 — the duel of the verdicts reads it on the real 0.57.2.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Affichage {
    /// The variable refresh rate asked of every screen, Hyprland's
    /// `misc.vrr`: 0 off, 1 always on, 2 on a fullscreen window, 3 the same
    /// when that window declares game or video content
    /// (`wp_content_type_v1`).
    pub vrr: u8,
    /// The asynchronous page flips of a fullscreen window that asks for
    /// them, by the `tearing-control` protocol or the `immediate` rule —
    /// Hyprland's `general.allow_tearing`. Off, every frame waits for its
    /// scan, whatever the clients say.
    #[serde(rename = "allow_tearing")]
    pub tearing_autorise: bool,
    /// The HDR a fullscreen window arms by itself (AFF-6), Hyprland's
    /// `render.cm_auto_hdr`: 0 never, 1 when the window claims an HDR image
    /// by the color-management protocol, 2 the same where the EDID says
    /// HDR. Neither input exists yet — the protocol is not served at the
    /// pinned smithay revision, and Kinesis reads no EDID — so no window
    /// arms it on its own for now (PARITE.md, AFF-6).
    pub auto_hdr: u8,
}

/// The X11 windows, through Xwayland.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Xwayland {
    /// True: the X11 windows keep their raw pixels, placed on the pixel grid
    /// of the screen, and stay sharp (Hyprland's `force_zero_scaling`).
    /// False: Xwayland scales them itself by the scale of the screen.
    #[serde(rename = "raw_pixels")]
    pub pixels_bruts: bool,
}

/// The doors of the sensitive protocols (SEC-2): what a client of the
/// compositor may ask for. The decision is read at the connection of each
/// client — those already there keep theirs, the next ones get the new one —
/// and every refusal is journaled. The defaults follow Hyprland, whose
/// permission control (`ecosystem:enforce_permissions`) is off: everything
/// is allowed, the capture of the inputs included since it is served (ENT-3,
/// the InputCapture portal of hyprdesk asks for it).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// The capture of the screens and of the windows (PRO-2):
    /// `zwlr_screencopy_manager_v1` and the `ext-image-copy-capture` family.
    pub capture: Permission,
    /// The virtual keyboards of the input methods (PRO-1):
    /// `zwp_virtual_keyboard_manager_v1`.
    #[serde(rename = "virtual_keyboard")]
    pub clavier_virtuel: Permission,
    /// The virtual pointers (PRO-1): `zwlr_virtual_pointer_manager_v1`.
    #[serde(rename = "virtual_pointer")]
    pub pointeur_virtuel: Permission,
    /// The capture of the inputs (ENT-3): `hyprland_input_capture_manager_v1`,
    /// the manager the InputCapture portal of hyprdesk binds. A refused
    /// client does not see the global, and the journal says who tried.
    #[serde(rename = "input_capture")]
    pub entrees: Permission,
}

/// What one permission says: everything allowed, or refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Permission {
    /// The protocol is served to every client.
    #[serde(rename = "allow")]
    Allow,
    /// The clients are refused, and each refusal is journaled (SEC-2).
    #[serde(rename = "deny")]
    Deny,
}

impl Permission {
    /// True when this permission lets a client through.
    pub fn granted(self) -> bool {
        matches!(self, Permission::Allow)
    }
}

/// The keymap. Empty, a field leaves the choice to XKB.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Clavier {
    #[serde(rename = "layout")]
    pub disposition: String,
    #[serde(rename = "variant")]
    pub variante: String,
    #[serde(rename = "model")]
    pub modele: String,
    pub options: String,
    #[serde(rename = "rules")]
    pub regles: String,
    /// Repetitions per second of a held key, and the time before the first.
    #[serde(rename = "repeat_rate")]
    pub cadence: u16,
    #[serde(rename = "repeat_delay")]
    pub delai: u16,
    #[serde(rename = "numlock")]
    pub verr_num: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Souris {
    /// The hovered window becomes active.
    #[serde(rename = "follow")]
    pub suivre: bool,
    /// The wheel follows the content: a notch down scrolls up.
    #[serde(rename = "natural_scroll")]
    pub molette_naturelle: bool,
    /// The speed of the pointer, from -1 (slow) to 1 (fast).
    #[serde(rename = "sensitivity")]
    pub sensibilite: f64,
    /// How much a notch of the wheel scrolls, 1 being a notch.
    #[serde(rename = "scroll_factor")]
    pub facteur_molette: f64,
    /// The two main buttons of the mouse are swapped.
    #[serde(rename = "left_handed")]
    pub main_gauche: bool,
    /// The mouse stays on its monitor when an action leads the focus to
    /// another one.
    #[serde(rename = "no_warps")]
    pub sans_saut: bool,
    /// How far the mouse goes, a button held, before it is a drag and no
    /// longer a click, in pixels.
    #[serde(rename = "drag_threshold")]
    pub seuil_de_glisse: u16,
    /// `accel_profile` of Hyprland: "adaptive", "flat", or "custom" with its
    /// step and its points. Empty, the choice of libinput: adaptive.
    pub acceleration: String,
    /// The pointer follows the raw moves of the mouse, whatever the rest.
    #[serde(rename = "no_acceleration")]
    pub sans_acceleration: bool,
}

/// The touchpads, before a rule of their own says otherwise.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pave {
    /// The fingers follow the content: a swipe down scrolls up.
    #[serde(rename = "natural_scroll")]
    pub molette_naturelle: bool,
    /// How much a swipe across the pad scrolls.
    #[serde(rename = "scroll_factor")]
    pub facteur_molette: f64,
    /// A brief contact of one to three fingers clicks.
    pub tap: bool,
    #[serde(rename = "flip_x")]
    pub axe_x_inverse: bool,
    #[serde(rename = "flip_y")]
    pub axe_y_inverse: bool,
}

/// The touchscreen.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tactile {
    #[serde(rename = "enabled")]
    pub actif: bool,
    /// The monitor its panel covers, by name; `[[Auto]]` finds it: the one
    /// built in the machine, or the first.
    #[serde(rename = "output")]
    pub sortie: String,
    /// How the panel is turned, like the `transform` of a monitor; 0, with
    /// its monitor.
    #[serde(rename = "transform")]
    pub rotation: u32,
}

/// How the fingers lead the view, with a `hl.gesture` of action `workspace`
/// (QUO-4). The defaults are those of Hyprland.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Gestes {
    /// The course of the fingers from one screen to the next, in pixels.
    pub distance: u16,
    /// The view goes against the fingers, as if they held it.
    #[serde(rename = "invert")]
    pub inverser: bool,
    /// The share of the distance beyond which the screen changes.
    #[serde(rename = "switch_ratio")]
    pub part_pour_changer: f64,
    /// The speed that changes the screen before that; zero, none does.
    #[serde(rename = "switch_speed")]
    pub vitesse_pour_changer: u16,
    /// Beyond the last screen, a new one opens.
    #[serde(rename = "create_new")]
    pub creer: bool,
    /// Once gone one way, the fingers do not go the other.
    #[serde(rename = "lock_direction")]
    pub garder_le_sens: bool,
    #[serde(rename = "lock_threshold")]
    pub seuil_du_sens: u16,
    /// The fingers cross several screens without leaving the pad.
    #[serde(rename = "endless")]
    pub sans_fin: bool,
    /// Also the numbers that have no window.
    #[serde(rename = "all_numbers")]
    pub tous_les_numeros: bool,
    /// The tape of columns rests on a column when the fingers leave it.
    #[serde(rename = "snap_to_columns")]
    pub caler_la_bande: bool,
    /// How fast the fingers lead the view over the plane without an edge
    /// (MLG-852): 1, the whole pad is one view. Zero, they do not.
    #[serde(rename = "plane_speed")]
    pub vitesse_du_plan: f64,
}

impl Default for Gestes {
    fn default() -> Self {
        Self {
            distance: 300,
            inverser: true,
            part_pour_changer: 0.5,
            vitesse_pour_changer: 30,
            creer: true,
            garder_le_sens: true,
            seuil_du_sens: 10,
            sans_fin: false,
            tous_les_numeros: false,
            caler_la_bande: true,
            vitesse_du_plan: 1.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mouvement {
    #[serde(deserialize_with = "positive")]
    #[serde(rename = "stiffness")]
    pub raideur: f64,
    #[serde(rename = "momentum")]
    pub elan: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Espace {
    #[serde(deserialize_with = "positive")]
    #[serde(rename = "gap")]
    pub ecart: f64,
    /// The size of a virtual screen, in logical pixels: the one of the main
    /// monitor. Failing that, the one of the view.
    #[serde(rename = "cell")]
    pub case: Option<(NonZeroU16, NonZeroU16)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fenetres {
    #[serde(rename = "layout")]
    pub rangement: Rangement,
    #[serde(rename = "border")]
    pub bordure: u8,
    #[serde(rename = "gaps_in")]
    pub entre: u8,
    #[serde(rename = "gaps_out")]
    pub autour: u8,
    /// The capture distance of the free plan magnetism (DRI-3), in pixels:
    /// how close the edge of a dragged window must come to another's before
    /// they snap together. Zero, no magnetism; the tiled layouts never look at it.
    #[serde(rename = "snap")]
    pub aimant: u8,
    /// No tile is smaller than what its window announces it needs, as long
    /// as they fit together (DISP-3). Off, they are shared as Hyprland does.
    #[serde(rename = "respect_min_size")]
    pub minimums_tenus: bool,
    /// How long the tiles wait for one another before they change size
    /// together, in milliseconds (DISP-4). Zero, each goes in its own time.
    #[serde(rename = "sync_timeout")]
    pub patience: u16,
    /// A window that asks for the keyboard gets it. Off, it only becomes
    /// urgent: Hyprland's `misc.focus_on_activate`.
    #[serde(rename = "focus_on_request")]
    pub clavier_sur_demande: bool,
    /// The edges of a window are pulled with the left button, to resize it:
    /// Hyprland's `general.resize_on_border`.
    #[serde(rename = "resize_on_border")]
    pub bords_tirables: bool,
    /// How far around the border it is still taken, in logical pixels
    /// (`general.extend_border_grab_area`).
    #[serde(rename = "border_grab_area")]
    pub portee_des_bords: u8,
    /// The cursor shows which way the edge goes
    /// (`general.hover_icon_on_border`).
    #[serde(rename = "border_cursor")]
    pub curseur_des_bords: bool,
    pub active: Degrade,
    pub inactive: Degrade,
}

/// The name of a layout, like in the configuration of Hyprland. `free` is
/// ours alone: the free plan of driftwm (DRI-1), which Hyprland does not
/// know.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rangement {
    Dwindle,
    Master,
    Scrolling,
    Monocle,
    #[serde(rename = "free")]
    Libre,
}

impl Reglages {
    pub fn rules(&self) -> Regles {
        let fenetres = &self.fenetres;
        Regles {
            rangement: match fenetres.rangement {
                Rangement::Dwindle => tuiles::Rangement::Dwindle,
                Rangement::Master => tuiles::Rangement::Maitre,
                Rangement::Scrolling => tuiles::Rangement::Defilant,
                Rangement::Monocle => tuiles::Rangement::Monocle,
                Rangement::Libre => tuiles::Rangement::Libre,
            },
            bordure: fenetres.bordure.into(),
            entre: f64::from(fenetres.entre).into(),
            autour: f64::from(fenetres.autour).into(),
            aimant: f64::from(fenetres.aimant),
            dwindle: self.dwindle.clone(),
            maitre: self.maitre.clone(),
            defilant: self.defilant.clone(),
            libre: kinesis_core::ReglesLibre {
                decrochage: self.libre.decrochage.into(),
                centres: self.libre.centres,
                vue: self.libre.vue,
                grille: self.libre.grille.into(),
            },
            monocle: tuiles::ReglesMonocle {
                boucle: self.monocle.boucle,
            },
            groupes: ReglesGroupes {
                automatique: self.groupes.automatique,
                apres_courante: self.groupes.apres_courante,
                suivre_la_sortie: self.groupes.suivre_la_sortie,
                a_l_envoi: self.groupes.a_l_envoi,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fond {
    #[serde(rename = "top")]
    pub haut: Couleur,
    #[serde(rename = "bottom")]
    pub bas: Couleur,
    #[serde(rename = "far_dots")]
    pub points_lointains: Couleur,
    #[serde(rename = "near_dots")]
    pub points_proches: Couleur,
    #[serde(rename = "outline")]
    pub contour: Couleur,
    #[serde(rename = "outline_strength")]
    pub force_contour: f32,
    #[serde(rename = "parallax")]
    pub parallaxe: f32,
}

/// The tabbed groups, with the defaults of Hyprland's `group` (QUO-9).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Groupes {
    /// See [`ReglesGroupes`] for these four.
    #[serde(rename = "auto_group")]
    pub automatique: bool,
    #[serde(rename = "insert_after_current")]
    pub apres_courante: bool,
    #[serde(rename = "focus_removed_window")]
    pub suivre_la_sortie: bool,
    #[serde(rename = "group_on_move")]
    pub a_l_envoi: bool,
    /// A window dropped on a group enters it: 0 never, 1 anywhere on it, 2
    /// on its strip of tabs only.
    #[serde(rename = "drag_into")]
    pub glisser: u8,
    /// A group can be dropped into another one, and onto its strip.
    #[serde(rename = "merge")]
    pub fondre: bool,
    #[serde(rename = "merge_on_bar")]
    pub fondre_sur_la_bande: bool,
    /// A floating window dropped on the strip of a tiled group enters it.
    #[serde(rename = "floating_into_bar")]
    pub flottante_sur_la_bande: bool,
    /// The border of a grouped window, and of one of a locked group.
    pub active: Degrade,
    pub inactive: Degrade,
    #[serde(rename = "active_locked")]
    pub active_verrouillee: Degrade,
    #[serde(rename = "inactive_locked")]
    pub inactive_verrouillee: Degrade,
    #[serde(rename = "bar")]
    pub bande: BandeGroupe,
}

/// The strip of tabs of a group, Hyprland's `group:groupbar`. The lengths
/// are in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BandeGroupe {
    #[serde(rename = "enabled")]
    pub actif: bool,
    /// No strip for a group of one.
    #[serde(rename = "hide_single")]
    pub cachee_si_seule: bool,
    /// The height of a title, without the indicator nor the gaps.
    #[serde(rename = "height")]
    pub hauteur: u8,
    /// The line that tells the active tab, and its gap to the title.
    #[serde(rename = "indicator")]
    pub indicateur: u8,
    #[serde(rename = "indicator_gap")]
    pub ecart_indicateur: u8,
    /// Below the strip, and above it if `gap_above`.
    #[serde(rename = "gaps_out")]
    pub ecart_dehors: u8,
    #[serde(rename = "gap_above")]
    pub ecart_du_haut: bool,
    #[serde(rename = "gaps_in")]
    pub ecart_entre: u8,
    /// One tab above the other.
    #[serde(rename = "stacked")]
    pub empilee: bool,
    #[serde(rename = "titles")]
    pub titres: bool,
    #[serde(rename = "text_size")]
    pub taille_texte: u8,
    #[serde(rename = "text_padding")]
    pub marge_texte: u8,
    /// Up if positive.
    #[serde(rename = "text_offset")]
    pub decalage_texte: i8,
    #[serde(rename = "text_color")]
    pub texte: CouleurAlpha,
    /// None, the one of the active tab; then the same for a locked group.
    #[serde(rename = "text_color_inactive")]
    pub texte_inactive: Option<CouleurAlpha>,
    #[serde(rename = "text_color_active_locked")]
    pub texte_active_verrouillee: Option<CouleurAlpha>,
    #[serde(rename = "text_color_inactive_locked")]
    pub texte_inactive_verrouillee: Option<CouleurAlpha>,
    /// A background behind the titles, of the color of the indicator.
    #[serde(rename = "fill")]
    pub fonds: bool,
    #[serde(rename = "rounding")]
    pub arrondis: u8,
    /// Only the two ends of the strip are rounded.
    #[serde(rename = "round_ends_only")]
    pub arrondis_aux_bouts: bool,
    #[serde(rename = "fill_rounding")]
    pub arrondis_fonds: u8,
    #[serde(rename = "fill_round_ends_only")]
    pub arrondis_fonds_aux_bouts: bool,
    pub active: CouleurAlpha,
    pub inactive: CouleurAlpha,
    #[serde(rename = "active_locked")]
    pub active_verrouillee: CouleurAlpha,
    #[serde(rename = "inactive_locked")]
    pub inactive_verrouillee: CouleurAlpha,
    /// The wheel over the strip shows another tab.
    #[serde(rename = "scroll")]
    pub molette: bool,
    /// A middle click closes the window of the tab.
    #[serde(rename = "middle_click_close")]
    pub fermer_au_milieu: bool,
}

impl Default for Groupes {
    fn default() -> Self {
        let regles = ReglesGroupes::default();
        Self {
            automatique: regles.automatique,
            apres_courante: regles.apres_courante,
            suivre_la_sortie: regles.suivre_la_sortie,
            a_l_envoi: regles.a_l_envoi,
            glisser: 1,
            fondre: true,
            fondre_sur_la_bande: true,
            flottante_sur_la_bande: false,
            active: CouleurAlpha::argb(0x66, 0xff, 0xff, 0x00).into(),
            inactive: CouleurAlpha::argb(0x66, 0x77, 0x77, 0x00).into(),
            active_verrouillee: CouleurAlpha::argb(0x66, 0x77, 0x55, 0x00).into(),
            inactive_verrouillee: CouleurAlpha::argb(0x66, 0xff, 0x55, 0x00).into(),
            bande: BandeGroupe::default(),
        }
    }
}

impl Default for BandeGroupe {
    fn default() -> Self {
        Self {
            actif: true,
            cachee_si_seule: false,
            hauteur: 14,
            indicateur: 3,
            ecart_indicateur: 0,
            ecart_dehors: 2,
            ecart_du_haut: true,
            ecart_entre: 2,
            empilee: false,
            titres: true,
            taille_texte: 8,
            marge_texte: 0,
            decalage_texte: 0,
            texte: CouleurAlpha::argb(0xff, 0xff, 0xff, 0xff),
            texte_inactive: None,
            texte_active_verrouillee: None,
            texte_inactive_verrouillee: None,
            fonds: false,
            arrondis: 1,
            arrondis_aux_bouts: true,
            arrondis_fonds: 2,
            arrondis_fonds_aux_bouts: true,
            active: CouleurAlpha::argb(0x66, 0xff, 0xff, 0x00),
            inactive: CouleurAlpha::argb(0x66, 0x77, 0x77, 0x00),
            active_verrouillee: CouleurAlpha::argb(0x66, 0xff, 0x55, 0x00),
            inactive_verrouillee: CouleurAlpha::argb(0x66, 0x77, 0x55, 0x00),
            molette: true,
            fermer_au_milieu: true,
        }
    }
}

impl BandeGroupe {
    /// What one tab takes from top to bottom, with the gap under it.
    fn tab_height(&self) -> u32 {
        let titre = if self.titres || self.fonds {
            self.hauteur
        } else {
            0
        };
        [
            titre,
            self.ecart_indicateur,
            self.indicateur,
            self.ecart_dehors,
        ]
        .into_iter()
        .map(u32::from)
        .sum()
    }

    /// The height of the whole strip, for this number of tabs.
    pub fn height(&self, nombre: usize) -> u32 {
        if !self.actif || nombre == 0 || (nombre == 1 && self.cachee_si_seule) {
            return 0;
        }
        let etages = if self.empilee { nombre as u32 } else { 1 };
        let haut = if self.ecart_du_haut {
            u32::from(self.ecart_dehors)
        } else {
            0
        };
        self.tab_height() * etages + haut
    }

    /// What each tab takes of a strip of this size, in logical pixels: all
    /// of it, its title, its indicator. Hyprland's own computation, a stack
    /// being counted from the bottom.
    pub fn tabs(&self, nombre: usize, (l, h): (f64, f64)) -> Vec<[kinesis_core::Rect; 3]> {
        use kinesis_core::Rect;
        let onglet = f64::from(self.tab_height());
        let dehors = f64::from(self.ecart_dehors);
        let indicateur = f64::from(self.indicateur);
        let titre = onglet - dehors - indicateur - f64::from(self.ecart_indicateur);
        let entre = f64::from(self.ecart_entre);
        (0..nombre)
            .map(|rang| {
                let (x, largeur, bas) = if self.empilee {
                    (0.0, l, h - onglet * (nombre - 1 - rang) as f64)
                } else {
                    let nombre = nombre as f64;
                    let largeur = ((l - entre * (nombre - 1.0)) / nombre).max(0.0);
                    (rang as f64 * (largeur + entre), largeur, h)
                };
                let tout = if self.empilee {
                    Rect::new(x, bas - onglet, largeur, onglet - dehors)
                } else {
                    Rect::new(x, 0.0, largeur, h)
                };
                [
                    tout,
                    Rect::new(x, bas - onglet, largeur, titre),
                    Rect::new(x, bas - dehors - indicateur, largeur, indicateur),
                ]
            })
            .collect()
    }

    /// The colors of a tab: its indicator, and its title.
    pub fn colors(&self, active: bool, verrou: bool) -> (CouleurAlpha, CouleurAlpha) {
        let inactive = self.texte_inactive.unwrap_or(self.texte);
        match (active, verrou) {
            (true, false) => (self.active, self.texte),
            (false, false) => (self.inactive, inactive),
            (true, true) => (
                self.active_verrouillee,
                self.texte_active_verrouillee.unwrap_or(self.texte),
            ),
            (false, true) => (
                self.inactive_verrouillee,
                self.texte_inactive_verrouillee.unwrap_or(inactive),
            ),
        }
    }
}

/// How the windows are dressed: rounded corners, opacity, shadow (REN-1).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Decor {
    /// The radius of the rounded corners of every window, in logical pixels.
    #[serde(rename = "rounding")]
    pub arrondis: u32,
    /// How the corners bend: 2 draws a circle, more a squarer one
    /// (Hyprland's `rounding_power`).
    #[serde(rename = "rounding_power")]
    pub puissance_arrondis: f32,
    /// The opacity of the active window, of the others, and of one full
    /// screen. A rule of a window takes over.
    #[serde(rename = "active_opacity")]
    pub opacite_active: f32,
    #[serde(rename = "inactive_opacity")]
    pub opacite_inactive: f32,
    #[serde(rename = "fullscreen_opacity")]
    pub opacite_pleine: f32,
    /// The shadow cast behind every window, floating or tiled.
    #[serde(rename = "shadow")]
    pub ombre: Ombre,
    /// The blur of what lies behind a translucent window (REN-1).
    #[serde(rename = "blur")]
    pub flou: Flou,
    /// The title bars drawn over the windows (REN-2), the way `hyprbars`
    /// draws them.
    #[serde(rename = "title_bar")]
    pub barre: Barre,
    /// What calls the eye to a window (VIV-2).
    #[serde(rename = "highlights")]
    pub reperes: Reperes,
}

/// A title bar (REN-2): a band over each window, carrying its title and two
/// buttons, the way the `hyprbars` module of Hyprland draws and handles
/// them. Off, the windows keep the plain look of before.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Barre {
    #[serde(rename = "enabled")]
    pub actif: bool,
    /// The height of the band, in logical pixels (hyprbars `bar_height`).
    #[serde(rename = "height")]
    pub hauteur: u32,
    /// The buttons, in the order they line up from the aligned edge.
    #[serde(rename = "buttons")]
    pub boutons: Vec<BoutonBarre>,
    /// The background of the band, alpha allowed (hyprbars `bar_color`).
    #[serde(rename = "background_color")]
    pub couleur_fond: CouleurAlpha,
    /// The color of the title text (hyprbars `col.text`).
    #[serde(rename = "text_color")]
    pub couleur_texte: Couleur,
    /// The size of the title text, in logical pixels (`bar_text_size`).
    #[serde(rename = "text_size")]
    pub taille_texte: u32,
    /// False, the band carries no title (`bar_title_enabled`).
    #[serde(rename = "title")]
    pub texte: bool,
    /// The side of a square button, in logical pixels (button `size`).
    #[serde(rename = "button_size")]
    pub taille_bouton: u32,
    /// The padding at the ends of the band (hyprbars `bar_padding`).
    #[serde(rename = "padding")]
    pub marge: u32,
    /// The padding between two buttons (`bar_button_padding`).
    #[serde(rename = "button_padding")]
    pub marge_boutons: u32,
    /// The edge the buttons line up from (`bar_buttons_alignment`).
    #[serde(rename = "buttons_side")]
    pub cote_boutons: CoteBarre,
    /// How the buttons are drawn.
    #[serde(rename = "button_style")]
    pub allure: AllureBoutons,
    /// Where the title stands (`bar_text_align`).
    #[serde(rename = "title_align")]
    pub alignement: AlignementTitre,
    /// What the `minimize` button runs: Kinesis has no place of its own for
    /// a window put away, the desktop has one. Empty, the button is not shown.
    #[serde(rename = "minimize_command")]
    pub commande_reduire: String,
}

impl Barre {
    /// The buttons that do something, in their order.
    pub fn boutons_utiles(&self) -> impl Iterator<Item = BoutonBarre> {
        let sans_reduire = self.commande_reduire.trim().is_empty();
        let boutons = self.boutons.iter().copied();
        boutons.filter(move |bouton| *bouton != BoutonBarre::Reduire || !sans_reduire)
    }
}

/// An end of the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum CoteBarre {
    #[serde(rename = "left")]
    Gauche,
    #[serde(rename = "right")]
    Droite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum AlignementTitre {
    #[serde(rename = "left")]
    Gauche,
    #[serde(rename = "center")]
    Centre,
}

/// The look of the buttons of a title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum AllureBoutons {
    /// A colored disc carrying its sign: the example of hyprbars.
    #[serde(rename = "disc")]
    Disque,
    /// The sign alone, in the color of the title: Windows.
    #[serde(rename = "symbol")]
    Signe,
    /// Red, yellow and green lights: macOS.
    #[serde(rename = "lights")]
    Feux,
}

/// A button of a title bar. The two of hyprbars' own example: closing the
/// window, and covering its screen maximized — then the ones a desktop adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BoutonBarre {
    #[serde(rename = "close")]
    Fermer,
    #[serde(rename = "maximize")]
    Maximiser,
    #[serde(rename = "fullscreen")]
    PleinEcran,
    /// Runs [`Barre::commande_reduire`].
    #[serde(rename = "minimize")]
    Reduire,
}

/// The shadow of a window, the way Hyprland draws it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ombre {
    #[serde(rename = "enabled")]
    pub actif: bool,
    /// How far the shadow reaches beyond the window, in logical pixels.
    #[serde(rename = "range")]
    pub portee: u32,
    /// How fast it fades away with the distance.
    #[serde(rename = "power")]
    pub puissance: f32,
    /// Where it stands, compared to right behind the window.
    #[serde(rename = "offset")]
    pub decalage: [i32; 2],
    /// The size of the shadow, compared to the window's own.
    #[serde(rename = "scale")]
    pub echelle: f32,
    /// Of the active window; the other one, absent, falls back to it.
    #[serde(rename = "color")]
    pub couleur: CouleurAlpha,
    #[serde(rename = "color_inactive")]
    pub couleur_inactive: Option<CouleurAlpha>,
    /// True, the shadow keeps a hard edge instead of fading.
    #[serde(rename = "sharp")]
    pub brut: bool,
}

/// The blur of what lies behind a translucent window.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Flou {
    #[serde(rename = "enabled")]
    pub actif: bool,
    #[serde(rename = "size")]
    pub taille: u32,
    pub passes: u32,
    #[serde(rename = "brightness")]
    pub luminosite: f32,
    #[serde(rename = "contrast")]
    pub contraste: f32,
    #[serde(rename = "noise")]
    pub bruit: f32,
    #[serde(rename = "vibrancy")]
    pub vibrance: f32,
    #[serde(rename = "vibrancy_darkness")]
    pub vibrance_sombre: f32,
    pub special: bool,
    #[serde(rename = "new_optimizations")]
    pub nouvelles_optimisations: bool,
    #[serde(rename = "ignore_opacity")]
    pub ignore_opacite: bool,
    pub xray: bool,
    pub popups: bool,
    pub popups_ignorealpha: f32,
    #[serde(rename = "input_methods")]
    pub saisie: bool,
    #[serde(rename = "input_methods_ignorealpha")]
    pub saisie_ignorealpha: f32,
}

/// The declared animations: the curves of `hl.curve`, and the leaves of
/// `hl.animation` that name one. The opening of the windows runs on them
/// (REN-1).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Animations {
    /// How much moves, all of it at once (VIV-3).
    #[serde(rename = "level")]
    pub niveau: Niveau,
    #[serde(rename = "enabled")]
    pub actives: bool,
    /// The reduced motion of the accessibility (A11Y-1): true, nothing
    /// glides — a window that opens stands at once at its place, whatever
    /// the leaves of `hl.animation` say, and the camera poses itself on its
    /// screen without waiting. It adds to `enabled`, which it spares: the
    /// curves stay declared, nothing runs on them.
    #[serde(rename = "reduced_motion")]
    pub mouvement_reduit: bool,
    #[serde(rename = "curves")]
    pub courbes: BTreeMap<String, Courbe>,
    #[serde(rename = "leaves")]
    pub feuilles: BTreeMap<String, Feuille>,
}

/// How much moves on the screen (VIV-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Niveau {
    /// Nothing but what the hand leads.
    #[serde(rename = "calm")]
    Calme,
    /// What the settings say, at their pace.
    #[serde(rename = "lively")]
    Vivant,
    /// The same, taking its time.
    Cinema,
}

impl Animations {
    /// True when nothing may move by itself: the calm level, or the reduced
    /// motion of the accessibility.
    pub fn still(&self) -> bool {
        self.mouvement_reduit || self.niveau == Niveau::Calme
    }

    /// How many times longer than told every motion lasts.
    pub fn slowness(&self) -> f32 {
        match self.niveau {
            Niveau::Cinema => 1.6,
            _ => 1.0,
        }
    }
}

impl Reglages {
    /// The stiffness of the spring that leads the camera.
    pub fn camera_stiffness(&self) -> f64 {
        self.mouvement.raideur / f64::from(self.animations.slowness())
    }

    /// How fast the far layer of the background follows the view. In calm,
    /// as fast as the near one: neither slides over the other.
    pub fn parallax(&self) -> f32 {
        if self.animations.still() {
            1.0
        } else {
            self.fond.parallaxe
        }
    }
}

/// The screen magnifier of the accessibility (A11Y-1): the view drawn again,
/// enlarged around the pointer, at the steps a shortcut walks through.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    /// The level the lens opens at — Hyprland's `cursor.zoom_factor`, said
    /// from 1 to 10. A shortcut moves it besides: the dispatchers walk
    /// through the steps, the setting alone stays what the configuration
    /// says.
    #[serde(rename = "factor")]
    pub facteur: f64,
    /// The magnifications a `zoom_in` walks through, in percents, and which
    /// a `zoom_out` walks back. Above the last one, nothing grows anymore;
    /// under the first one, the lens closes.
    #[serde(rename = "steps")]
    pub etapes: Vec<u32>,
    /// The steps of the semantic zoom of the plane, in percents (ZOO-1).
    #[serde(rename = "plane")]
    pub plan: Vec<u32>,
}

/// A curve: a bezier, told by its two control points, or a spring, told by
/// its stiffness, its damping and its mass.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Courbe {
    Bezier([(f64, f64); 2]),
    #[serde(rename = "spring")]
    Ressort {
        #[serde(rename = "stiffness")]
        raideur: f32,
        #[serde(rename = "dampening")]
        frein: f32,
        #[serde(rename = "mass")]
        masse: f32,
    },
}

/// One animation of Hyprland: a leaf of the tree, its curve and its speed.
/// What a leaf leaves out, the parent says — `None` here, and the opening
/// walks up to `windows`, then `global`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Feuille {
    #[serde(rename = "enabled")]
    pub actif: Option<bool>,
    #[serde(rename = "speed")]
    pub vitesse: Option<f32>,
    #[serde(rename = "curve")]
    pub courbe: Option<String>,
    pub style: Option<String>,
}

/// A color `#rrggbb`, in components from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Couleur(pub [f32; 3]);

/// A color `#rrggbbaa`, with its opacity.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct CouleurAlpha(pub [f32; 4]);

/// The color of a border: one, or several that melt into one another at this
/// angle, in degrees. One is written as a text, `#rrggbb` or `#rrggbbaa`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "DegradeEcrit", into = "DegradeEcrit")]
pub struct Degrade {
    pub couleurs: Vec<CouleurAlpha>,
    pub angle: f32,
}

/// As many colors as Hyprland takes.
pub const COULEURS_AU_PLUS: usize = 10;

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum DegradeEcrit {
    Unie(String),
    Plusieurs {
        #[serde(rename = "colors")]
        couleurs: Vec<String>,
        #[serde(default)]
        angle: f32,
    },
}

impl From<CouleurAlpha> for Degrade {
    fn from(couleur: CouleurAlpha) -> Self {
        Self {
            couleurs: vec![couleur],
            angle: 0.0,
        }
    }
}

impl From<Couleur> for Degrade {
    fn from(Couleur([r, g, b]): Couleur) -> Self {
        CouleurAlpha([r, g, b, 1.0]).into()
    }
}

impl TryFrom<DegradeEcrit> for Degrade {
    type Error = String;

    fn try_from(ecrit: DegradeEcrit) -> Result<Self, String> {
        let lire = |texte: String| match texte.len() {
            7 => CouleurAlpha::try_from(format!("{texte}ff")),
            _ => texte.try_into(),
        };
        let (couleurs, angle) = match ecrit {
            DegradeEcrit::Unie(texte) => (vec![texte], 0.0),
            DegradeEcrit::Plusieurs { couleurs, angle } => (couleurs, angle),
        };
        if couleurs.is_empty() || couleurs.len() > COULEURS_AU_PLUS {
            return Err(format!("de 1 à {COULEURS_AU_PLUS} couleurs sont attendues"));
        }
        let couleurs = couleurs.into_iter().map(lire).collect::<Result<_, _>>()?;
        Ok(Self { couleurs, angle })
    }
}

impl From<Degrade> for DegradeEcrit {
    fn from(degrade: Degrade) -> Self {
        let ecrire = |couleur: &CouleurAlpha| {
            let mut texte = String::from(*couleur);
            if texte.ends_with("ff") {
                texte.truncate(7);
            }
            texte
        };
        match &degrade.couleurs[..] {
            [seule] => Self::Unie(ecrire(seule)),
            toutes => Self::Plusieurs {
                couleurs: toutes.iter().map(ecrire).collect(),
                angle: degrade.angle,
            },
        }
    }
}

impl CouleurAlpha {
    /// In OkLab, where Hyprland melts its colors; the alpha last.
    pub fn oklab(self) -> [f32; 4] {
        let [r, g, b, a] = self.0;
        let lineaire = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b] = [r, g, b].map(lineaire);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        [
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
            a,
        ]
    }

    pub fn from_oklab([l, a, b, alpha]: [f32; 4]) -> Self {
        let cube = |c: f32| c * c * c;
        let l_ = cube(l + 0.396_337_78 * a + 0.215_803_76 * b);
        let m_ = cube(l - 0.105_561_346 * a - 0.063_854_17 * b);
        let s_ = cube(l - 0.089_484_18 * a - 1.291_485_5 * b);
        let ecrit = |c: f32| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        let r = ecrit(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_);
        let g = ecrit(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_);
        let b = ecrit(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_);
        Self([r, g, b, alpha])
    }
}

impl From<Couleur> for String {
    fn from(Couleur(composantes): Couleur) -> Self {
        let [r, g, b] = composantes.map(|c| (c * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

impl TryFrom<String> for Couleur {
    type Error = String;

    fn try_from(texte: String) -> Result<Self, String> {
        let erreur = || format!("couleur attendue sous la forme #rrggbb, reçu « {texte} »");
        let chiffres = texte.strip_prefix('#').filter(|c| c.len() == 6);
        let valeur = u32::from_str_radix(chiffres.ok_or_else(erreur)?, 16).map_err(|_| erreur())?;
        let [_, r, g, b] = valeur.to_be_bytes();
        Ok(Self([r, g, b].map(|c| f32::from(c) / 255.0)))
    }
}

impl From<CouleurAlpha> for String {
    fn from(CouleurAlpha(composantes): CouleurAlpha) -> Self {
        let [r, g, b, a] = composantes.map(|c| (c * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

impl TryFrom<String> for CouleurAlpha {
    type Error = String;

    fn try_from(texte: String) -> Result<Self, String> {
        let erreur = || format!("couleur attendue sous la forme #rrggbbaa, reçu « {texte} »");
        let chiffres = texte.strip_prefix('#').filter(|c| c.len() == 8);
        let valeur = u32::from_str_radix(chiffres.ok_or_else(erreur)?, 16).map_err(|_| erreur())?;
        let [r, g, b, a] = valeur.to_be_bytes();
        Ok(Self([r, g, b, a].map(|c| f32::from(c) / 255.0)))
    }
}

/// A spring without stiffness never arrives; a negative gap superimposes the
/// screens.
fn positive<'de, D: Deserializer<'de>>(source: D) -> Result<f64, D::Error> {
    let valeur = f64::deserialize(source)?;
    if valeur.is_finite() && valeur > 0.0 {
        Ok(valeur)
    } else {
        Err(serde::de::Error::custom("un nombre positif est attendu"))
    }
}

// The original settings. `kinesis.lua`, at the root of the repository, takes
// them all up.
impl Default for Reglages {
    fn default() -> Self {
        Self {
            mouvement: Mouvement::default(),
            espace: Espace::default(),
            fenetres: Fenetres::default(),
            // Without this, changing the side of a share by hand would have no
            // effect.
            dwindle: ReglesDwindle {
                garder_sens: true,
                ..ReglesDwindle::default()
            },
            maitre: ReglesMaitre::default(),
            defilant: ReglesDefilant::default(),
            monocle: Monocle::default(),
            libre: Libre::default(),
            groupes: Groupes::default(),
            fond: Fond::default(),
            session: Session::default(),
            bords: Bords::default(),
            decor: Decor::default(),
            animations: Animations::default(),
            zoom: Zoom::default(),
            clavier: Clavier::default(),
            souris: Souris::default(),
            pave: Pave::default(),
            tactile: Tactile::default(),
            gestes: Gestes::default(),
            xwayland: Xwayland::default(),
            affichage: Affichage::default(),
            rendu: Rendu::default(),
            permissions: Permissions::default(),
        }
    }
}

// Everything allowed: Hyprland reads its permission control off
// (`ecosystem:enforce_permissions`, false), and the capture of the inputs
// is served since ENT-3.
impl Default for Permissions {
    fn default() -> Self {
        Self {
            capture: Permission::Allow,
            clavier_virtuel: Permission::Allow,
            pointeur_virtuel: Permission::Allow,
            entrees: Permission::Allow,
        }
    }
}

impl Default for Souris {
    fn default() -> Self {
        Self {
            suivre: false,
            molette_naturelle: false,
            sensibilite: 0.0,
            facteur_molette: 1.0,
            main_gauche: false,
            sans_saut: false,
            seuil_de_glisse: 0,
            acceleration: String::new(),
            sans_acceleration: false,
        }
    }
}

impl Default for Pave {
    fn default() -> Self {
        Self {
            // Like Hyprland: the finger drags the view (a swipe down scrolls
            // down), and a brief contact of one to three fingers clicks.
            molette_naturelle: false,
            facteur_molette: 1.0,
            tap: true,
            axe_x_inverse: false,
            axe_y_inverse: false,
        }
    }
}

impl Default for Tactile {
    fn default() -> Self {
        Self {
            actif: true,
            sortie: "[[Auto]]".into(),
            rotation: 0,
        }
    }
}

impl Default for Xwayland {
    fn default() -> Self {
        // Unlike Hyprland, whose `force_zero_scaling` is false: the raw
        // pixels of an X11 window fall on the pixels of the screen, and its
        // text never blurs. Asking for the scaling of Xwayland itself is the
        // exception, not the rule.
        Self { pixels_bruts: true }
    }
}

impl Default for Clavier {
    fn default() -> Self {
        Self {
            disposition: String::new(),
            variante: String::new(),
            modele: String::new(),
            options: String::new(),
            regles: String::new(),
            cadence: 30,
            delai: 400,
            verr_num: false,
        }
    }
}

// The defaults of Hyprland 0.57.2: the vrr is off, the tearing refused, and
// the auto HDR armed on a window that claims an HDR image (read on the
// oracle by the duel of the verdicts, AFF-6).
impl Default for Affichage {
    fn default() -> Self {
        Self {
            vrr: 0,
            tearing_autorise: false,
            auto_hdr: 1,
        }
    }
}

/// What the edges and the corners of the screen do under a resting mouse
/// (DRI-8). Nothing by default: a bar or a scrollbar lives there.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bords {
    /// An edge moves the view to the screen beyond it.
    #[serde(rename = "scroll")]
    pub defiler: bool,
    /// How long the mouse rests before the view leaves, in milliseconds, and
    /// between two screens.
    #[serde(deserialize_with = "rest_time")]
    #[serde(rename = "delay")]
    pub delai: u16,
    #[serde(rename = "corners")]
    pub coins: Coins,
}

/// Where each corner leads, told like a `workspace`: `"1"`, `"previous"`,
/// `"name:web"`, `"special:magic"`. Empty, nowhere.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Coins {
    #[serde(deserialize_with = "place")]
    #[serde(rename = "top_left")]
    pub haut_gauche: String,
    #[serde(deserialize_with = "place")]
    #[serde(rename = "top_right")]
    pub haut_droite: String,
    #[serde(deserialize_with = "place")]
    #[serde(rename = "bottom_left")]
    pub bas_gauche: String,
    #[serde(deserialize_with = "place")]
    #[serde(rename = "bottom_right")]
    pub bas_droite: String,
}

impl Default for Bords {
    fn default() -> Self {
        Self {
            defiler: false,
            delai: 400,
            coins: Coins::default(),
        }
    }
}

/// Under 50 ms the view would run through the screens.
fn rest_time<'de, D: Deserializer<'de>>(source: D) -> Result<u16, D::Error> {
    let delai = u16::deserialize(source)?;
    if delai >= 50 {
        Ok(delai)
    } else {
        Err(serde::de::Error::custom("au moins 50 ms sont attendues"))
    }
}

fn place<'de, D: Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    let texte = String::deserialize(source)?;
    if texte.is_empty() || crate::hl::Lieu::parse(&Valeur::Texte(texte.clone())).is_ok() {
        Ok(texte)
    } else {
        Err(serde::de::Error::custom("un espace de travail est attendu"))
    }
}

/// What a restart finds back (DRI-6).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    /// The windows come back to their place, their programs started again.
    #[serde(rename = "restore")]
    pub reprendre: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self { reprendre: true }
    }
}

impl Default for Mouvement {
    fn default() -> Self {
        Self {
            raideur: 13.0,
            elan: 0.18,
        }
    }
}

impl Default for Espace {
    fn default() -> Self {
        Self {
            ecart: 120.0,
            case: None,
        }
    }
}

impl Default for Fenetres {
    fn default() -> Self {
        Self {
            rangement: Rangement::Dwindle,
            bordure: 2,
            entre: 5,
            autour: 20,
            aimant: 12,
            clavier_sur_demande: false,
            minimums_tenus: true,
            patience: 150,
            bords_tirables: false,
            portee_des_bords: 15,
            curseur_des_bords: true,
            active: CouleurAlpha::argb(0xff, 0x73, 0xed, 0xc2).into(),
            inactive: CouleurAlpha::argb(0xff, 0x2a, 0x31, 0x34).into(),
        }
    }
}

impl Default for Fond {
    fn default() -> Self {
        Self {
            haut: Couleur::rgb(0x10, 0x12, 0x14),
            bas: Couleur::rgb(0x0a, 0x0c, 0x0e),
            points_lointains: Couleur::rgb(0x0e, 0x12, 0x14),
            points_proches: Couleur::rgb(0x18, 0x1c, 0x1f),
            contour: Couleur::rgb(0x73, 0xed, 0xc2),
            force_contour: 0.30,
            parallaxe: 0.45,
        }
    }
}

// The values of Hyprland 0.57.2, which Kinesis renders like (REN-1).
impl Default for Decor {
    fn default() -> Self {
        Self {
            arrondis: 0,
            puissance_arrondis: 2.0,
            opacite_active: 1.0,
            opacite_inactive: 1.0,
            opacite_pleine: 1.0,
            ombre: Ombre::default(),
            flou: Flou::default(),
            barre: Barre::default(),
            reperes: Reperes::default(),
        }
    }
}

/// What calls the eye to a window (VIV-2).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reperes {
    /// Brackets close on the corners of the window that takes the keyboard.
    #[serde(rename = "brackets")]
    pub crochets: bool,
    /// A wave leaves the window that opens.
    #[serde(rename = "ripple")]
    pub onde: bool,
    /// A glow stays around the window that asks to be seen.
    #[serde(rename = "glow")]
    pub lueur: bool,
    /// The color of the brackets and of the wave.
    #[serde(rename = "color")]
    pub couleur: Couleur,
    #[serde(rename = "glow_color")]
    pub couleur_lueur: Couleur,
}

impl Default for Reperes {
    fn default() -> Self {
        Self {
            crochets: true,
            onde: true,
            lueur: true,
            couleur: Couleur::rgb(0x73, 0xed, 0xc2),
            couleur_lueur: Couleur::rgb(0xff, 0xb0, 0x20),
        }
    }
}

// The defaults of hyprbars (main.cpp of the module), the bar itself off:
// the plain windows of before stay the rule.
impl Default for Barre {
    fn default() -> Self {
        Self {
            actif: false,
            hauteur: 15,
            boutons: vec![BoutonBarre::Fermer, BoutonBarre::Maximiser],
            couleur_fond: CouleurAlpha::argb(0x88, 0x33, 0x33, 0x33),
            couleur_texte: Couleur::rgb(0xff, 0xff, 0xff),
            taille_texte: 10,
            texte: true,
            taille_bouton: 10,
            marge: 7,
            marge_boutons: 5,
            cote_boutons: CoteBarre::Droite,
            allure: AllureBoutons::Disque,
            alignement: AlignementTitre::Centre,
            commande_reduire: String::new(),
        }
    }
}

impl Default for Ombre {
    fn default() -> Self {
        Self {
            actif: true,
            portee: 4,
            puissance: 3.0,
            decalage: [0, 0],
            echelle: 1.0,
            couleur: CouleurAlpha::argb(0xee, 0x1a, 0x1a, 0x1a),
            couleur_inactive: None,
            brut: false,
        }
    }
}

// Les valeurs de Hyprland 0.57.2 (ConfigValues.cpp), qui Kinesis rend.
impl Default for Flou {
    fn default() -> Self {
        Self {
            actif: true,
            taille: 8,
            passes: 1,
            luminosite: 1.0,
            contraste: 0.8916,
            bruit: 0.0117,
            vibrance: 0.1696,
            vibrance_sombre: 0.0,
            special: false,
            nouvelles_optimisations: true,
            ignore_opacite: true,
            xray: false,
            popups: false,
            popups_ignorealpha: 0.2,
            saisie: false,
            saisie_ignorealpha: 0.2,
        }
    }
}

impl Default for Animations {
    fn default() -> Self {
        let courbes = [
            ("default", (0.25, 0.1, 0.25, 1.0)),
            ("linear", (0.0, 0.0, 1.0, 1.0)),
        ]
        .into_iter()
        .map(|(nom, (x1, y1, x2, y2))| (nom.to_owned(), Courbe::Bezier([(x1, y1), (x2, y2)])))
        .collect();
        Self {
            actives: true,
            niveau: Niveau::Vivant,
            mouvement_reduit: false,
            courbes,
            feuilles: BTreeMap::new(),
        }
    }
}

// The steps an accessibility magnifier walks through, like the ones of the
// screen readers: one and a half, twice, three times. The lens starts
// closed, the way the `zoom_factor` of Hyprland starts at 1.
impl Default for Zoom {
    fn default() -> Self {
        Self {
            facteur: 1.0,
            etapes: vec![150, 200, 300],
            plan: vec![10, 25, 50, 75, 150],
        }
    }
}

impl Couleur {
    fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b].map(|c| f32::from(c) / 255.0))
    }
}

impl CouleurAlpha {
    fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, a].map(|c| f32::from(c) / 255.0))
    }
}

impl Reglages {
    /// `kinesis.config(table)`. Everything goes through, or nothing changes.
    pub fn apply(&mut self, table: &Valeur) -> Result<(), String> {
        let mut voulus = Vec::new();
        let tout = serde_json::to_value(&*self).map_err(|erreur| erreur.to_string())?;
        leaves(&Json::try_from(table)?, &tout, "", &mut voulus)?;
        self.set(voulus)
    }

    /// Changes these settings, named by their path. All, or none.
    pub fn set(&mut self, voulus: Vec<(String, Json)>) -> Result<(), String> {
        let mut tout = serde_json::to_value(&*self).map_err(|erreur| erreur.to_string())?;
        let mut resultat = self.clone();
        for (chemin, valeur) in voulus {
            if let Some(place) = tout.pointer_mut(&json_pointer(&chemin)) {
                *place = valeur.clone();
            } else if let Some((table, nom)) = open_entry(&chemin)
                && let Some(Json::Object(entrees)) = tout.pointer_mut(&json_pointer(table))
            {
                entrees.insert(nom.to_owned(), valeur.clone());
            }
            // One at a time: the error says so which one.
            resultat = serde_json::from_value(tout.clone()).map_err(|erreur| {
                format!("{chemin} : {}", reword_error(&erreur.to_string(), &valeur))
            })?;
        }
        *self = resultat;
        Ok(())
    }

    /// Every setting, by its path.
    pub fn leaves(&self) -> BTreeMap<String, Json> {
        fn descend(json: &Json, chemin: &str, trouvees: &mut BTreeMap<String, Json>) {
            let groupe = json.as_object().filter(|_| !is_whole(json, chemin));
            let Some(champs) = groupe else {
                trouvees.insert(chemin.to_owned(), json.clone());
                return;
            };
            for (nom, valeur) in champs {
                let chemin = match chemin {
                    "" => nom.clone(),
                    _ => format!("{chemin}.{nom}"),
                };
                descend(valeur, &chemin, trouvees);
            }
        }
        let mut trouvees = BTreeMap::new();
        if let Ok(tout) = serde_json::to_value(self) {
            descend(&tout, "", &mut trouvees);
        }
        trouvees
    }

    /// Changes this setting, and it alone.
    pub fn lay(&mut self, chemin: &str, valeur: Json) -> Result<(), String> {
        if open_entry(chemin).is_none() {
            let emboite = chemin.rsplit('.').fold(valeur.clone(), |json, nom| {
                Json::Object([(nom.to_owned(), json)].into_iter().collect())
            });
            let tout = serde_json::to_value(&*self).map_err(|erreur| erreur.to_string())?;
            let mut trouvees = Vec::new();
            leaves(&emboite, &tout, "", &mut trouvees)?;
            if !matches!(&trouvees[..], [(trouve, _)] if trouve == chemin) {
                return Err(format!(
                    "{chemin} : c'est un groupe, un réglage est attendu"
                ));
            }
        }
        self.set(vec![(chemin.to_owned(), valeur)])
    }

    /// Gives this setting back the value it has there.
    pub fn put_back(&mut self, chemin: &str, socle: &Self) -> Result<(), String> {
        let dire = |erreur: serde_json::Error| erreur.to_string();
        let la = serde_json::to_value(socle).map_err(dire)?;
        if let Some(valeur) = la.pointer(&json_pointer(chemin)) {
            return self.set(vec![(chemin.to_owned(), valeur.clone())]);
        }
        let Some((table, nom)) = open_entry(chemin) else {
            return Err(format!("réglage inconnu : {chemin}"));
        };
        let mut tout = serde_json::to_value(&*self).map_err(dire)?;
        if let Some(Json::Object(entrees)) = tout.pointer_mut(&json_pointer(table)) {
            entrees.remove(nom);
        }
        *self = serde_json::from_value(tout).map_err(dire)?;
        Ok(())
    }

    /// `kinesis.get_config("background.top")`.
    pub fn read(&self, chemin: &str) -> Result<Valeur, String> {
        let tout = serde_json::to_value(self).map_err(|erreur| erreur.to_string())?;
        tout.pointer(&json_pointer(chemin))
            .map(|valeur| valeur.clone().into())
            .ok_or_else(|| format!("réglage inconnu : {chemin}"))
    }
}

/// The refusals of `serde` are in English and speak of Rust types.
fn reword_error(erreur: &str, valeur: &Json) -> String {
    let Some((_, attendu)) = erreur.split_once(", expected ") else {
        return erreur.to_owned();
    };
    let attendu = match attendu {
        "f32" | "f64" => "un nombre".to_owned(),
        "u8" => "un entier de 0 à 255".to_owned(),
        "u16" => "un entier de 0 à 65535".to_owned(),
        "usize" => "un entier".to_owned(),
        "a boolean" => "true ou false".to_owned(),
        "a string" => "un texte".to_owned(),
        "a nonzero u16" => "un entier de 1 à 65535".to_owned(),
        "a tuple of size 2" => "deux entiers".to_owned(),
        autre => autre
            .replace("one of ", "")
            .replace(" or ", " ou ")
            .replace(", ", " ou "),
    };
    format!("{valeur} ne convient pas, il faut {attendu}")
}

/// The tables whose names are chosen by the configuration: the curves, and the
/// leaves of the animations. An entry of theirs is one setting.
const OUVERTES: [&str; 2] = ["animations.curves", "animations.leaves"];

/// The open table this path leads into, and the name in it.
fn open_entry(chemin: &str) -> Option<(&'static str, &str)> {
    OUVERTES.into_iter().find_map(|table| {
        let nom = chemin.strip_prefix(table)?.strip_prefix('.')?;
        (!nom.is_empty()).then_some((table, nom))
    })
}

/// A table that is one setting: the colors of a border, however they are
/// written, or an entry of an open table.
fn is_whole(json: &Json, chemin: &str) -> bool {
    json.get("colors").is_some() || open_entry(chemin).is_some()
}

fn json_pointer(chemin: &str) -> String {
    format!("/{}", chemin.replace('.', "/"))
}

/// What `voulu` changes in `connu`, setting by setting.
fn leaves(
    voulu: &Json,
    connu: &Json,
    prefixe: &str,
    trouvees: &mut Vec<(String, Json)>,
) -> Result<(), String> {
    // The colors of a border are one setting, however they are written.
    let entier = |json: &Json| json.get("colors").is_some();
    let Some(connus) = connu.as_object().filter(|_| !entier(connu)) else {
        trouvees.push((prefixe.to_owned(), voulu.clone()));
        return Ok(());
    };
    let Json::Object(voulus) = voulu else {
        let ou = if prefixe.is_empty() {
            "kinesis.config"
        } else {
            prefixe
        };
        return Err(format!("{ou} : une table de réglages est attendue"));
    };
    for (nom, valeur) in voulus {
        let chemin = match prefixe {
            "" => nom.clone(),
            _ => format!("{prefixe}.{nom}"),
        };
        let connu = connus.get(nom).ok_or_else(|| {
            let noms: Vec<_> = connus.keys().map(String::as_str).collect();
            format!(
                "réglage inconnu : {chemin} (possibles : {})",
                noms.join(", ")
            )
        })?;
        leaves(valeur, connu, &chemin, trouvees)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn to_valeur(json: Json) -> Valeur {
        json.into()
    }

    #[test]
    fn a_color_goes_to_oklab_and_back() {
        for octets in [
            0x00_00_00,
            0xff_ff_ff,
            0x33_cc_ff,
            0x12_80_f0,
            0xff_00_00u32,
        ] {
            let [_, r, g, b] = octets.to_be_bytes();
            let couleur = CouleurAlpha::argb(0xee, r, g, b);
            let retour = CouleurAlpha::from_oklab(couleur.oklab());
            assert_eq!(String::from(retour), String::from(couleur));
        }
    }

    #[test]
    fn a_border_takes_one_color_or_several() {
        let mut reglages = Reglages::default();
        let deux = json!({ "colors": ["#ff0000", "#00ff0080"], "angle": 45.0 });
        for voulu in [json!("#123456"), deux.clone(), json!("#12345678"), deux] {
            let table = json!({ "windows": { "active": voulu } });
            reglages.apply(&to_valeur(table.clone())).unwrap();
            let lu = serde_json::to_value(&reglages.fenetres.active).unwrap();
            assert_eq!(lu, table["windows"]["active"]);
        }
        assert_eq!(reglages.fenetres.active.couleurs.len(), 2);
        let vide = json!({ "windows": { "active": { "colors": [] } } });
        assert!(reglages.apply(&to_valeur(vide)).is_err());
    }

    /// The strip as measured at Hyprland's: 21 pixels, and its cells.
    #[test]
    fn the_strip_of_tabs_has_the_measures_of_hyprland() {
        let bande = BandeGroupe::default();
        assert_eq!([bande.height(1), bande.height(2)], [21, 21]);
        let [[_, titre, trait_], [tout, ..]] = bande.tabs(2, (102.0, 21.0))[..] else {
            panic!("deux onglets");
        };
        let boite = |r: kinesis_core::Rect| (r.x, r.y, r.l, r.h);
        assert_eq!(boite(titre), (0.0, 2.0, 50.0, 14.0));
        assert_eq!(boite(trait_), (0.0, 16.0, 50.0, 3.0));
        assert_eq!(boite(tout), (52.0, 0.0, 50.0, 21.0));

        // Stacked, the last one is at the bottom, and each one has its row.
        let bande = BandeGroupe {
            empilee: true,
            cachee_si_seule: true,
            ..bande
        };
        assert_eq!([bande.height(1), bande.height(2)], [0, 40]);
        let onglets = bande.tabs(2, (102.0, 40.0));
        assert_eq!(boite(onglets[0][1]), (0.0, 2.0, 102.0, 14.0));
        assert_eq!(boite(onglets[1][1]), (0.0, 21.0, 102.0, 14.0));
    }

    #[test]
    fn un_reglage_ne_change_que_lui() {
        let mut reglages = Reglages::default();
        let voulus = to_valeur(serde_json::json!({
            "background": { "top": "#ff0080" },
            "motion": { "stiffness": 9 },
            "space": { "cell": [1920, 1080] },
        }));
        reglages.apply(&voulus).unwrap();
        assert_eq!(reglages.fond.haut.0[..2], [1.0, 0.0]);
        assert_eq!(reglages.mouvement.raideur, 9.0);
        assert_eq!(
            reglages.read("space.cell").unwrap(),
            to_valeur(serde_json::json!([1920, 1080]))
        );
        assert_eq!(reglages.fond.bas, Reglages::default().fond.bas);
        assert_eq!(reglages.read("background.top").unwrap(), "#ff0080".into());
    }

    #[test]
    fn une_faute_nomme_le_reglage_et_ne_change_rien() {
        for (json, attendu) in [
            (
                r#"{"motion": {"momentum": 1, "stiffness": -1}}"#,
                "motion.stiffness : un nombre positif",
            ),
            (
                r#"{"motion": {"stiffnes": 1}}"#,
                "réglage inconnu : motion.stiffnes (possibles : ",
            ),
            (
                r#"{"background": {"top": "rouge"}}"#,
                "background.top : couleur attendue",
            ),
            (
                r#"{"motion": {"stiffness": "vite"}}"#,
                "motion.stiffness : \"vite\" ne convient pas, il faut un nombre",
            ),
            (
                r#"{"windows": {"layout": "grille"}}"#,
                "windows.layout : \"grille\" ne convient pas, il faut `dwindle` ou `master` ou \
                 `scrolling` ou `monocle` ou `free`",
            ),
            (
                r#"{"space": {"cell": [0, 5]}}"#,
                "space.cell : [0,5] ne convient pas, il faut un entier de 1 à 65535",
            ),
            (
                r#"{"space": {"cell": [5]}}"#,
                "space.cell : [5] ne convient pas, il faut deux entiers",
            ),
            (r#"{"background": 3}"#, "background : une table"),
            (
                r#"{"windows": {"border": 300}}"#,
                "windows.border : 300 ne convient pas, il faut un entier de 0 à 255",
            ),
        ] {
            let mut reglages = Reglages::default();
            let voulus = to_valeur(serde_json::from_str(json).unwrap());
            let erreur = reglages.apply(&voulus).unwrap_err();
            assert!(erreur.starts_with(attendu), "{erreur}");
            assert_eq!(reglages, Reglages::default());
        }
        assert!(Couleur::try_from("#12345é".to_owned()).is_err());
    }

    /// The types file follows the settings: same groups, same names.
    #[test]
    fn les_types_decrivent_chaque_reglage() {
        let types = include_str!("../../../types/kinesis.meta.lua");
        let champs = |classe: &str| -> Vec<String> {
            let debut = format!("---@class kinesis.{classe}\n");
            let suite = types.split(&debut).nth(1).unwrap_or_default();
            let mut noms: Vec<_> = suite
                .lines()
                .take_while(|ligne| ligne.starts_with("---"))
                .filter_map(|ligne| ligne.strip_prefix("---@field ")?.split('?').next())
                .map(str::to_owned)
                .collect();
            noms.sort();
            noms
        };
        let Json::Object(tout) = serde_json::to_value(Reglages::default()).unwrap() else {
            unreachable!()
        };
        let noms = |objet: &serde_json::Map<String, Json>| {
            let mut noms: Vec<_> = objet.keys().cloned().collect();
            noms.sort();
            noms
        };
        assert_eq!(champs("Settings"), noms(&tout));
        for (groupe, contenu) in &tout {
            let classe = groupe[..1].to_uppercase() + &groupe[1..];
            assert_eq!(
                champs(&classe),
                noms(contenu.as_object().unwrap()),
                "{groupe}"
            );
        }
    }
}
