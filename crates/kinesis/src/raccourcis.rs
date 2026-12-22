//! The shortcuts: what `hl.bind` says, and which one answers a key.
//!
//! The rules are those of Hyprland: exact modifiers, locks ignored, and the
//! key read without modifier in the first layout.

use kinesis_config::Valeur;
use smithay::input::keyboard::{Keysym, ModifiersState, xkb};

use crate::hl::Action;

/// Modifiers held together, with the values Hyprland gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modificateurs(u32);

impl Modificateurs {
    /// Their value for Hyprland.
    pub fn value(self) -> u32 {
        self.0
    }

    fn parse(nom: &str) -> Option<Self> {
        Some(Self(match nom.to_ascii_uppercase().as_str() {
            "SHIFT" => 1,
            "CAPS" => 2,
            "CTRL" | "CONTROL" => 4,
            "ALT" | "MOD1" => 8,
            "MOD2" => 16,
            "MOD3" => 32,
            "SUPER" | "WIN" | "LOGO" | "META" | "MOD4" => 64,
            "MOD5" => 128,
            _ => return None,
        }))
    }

    /// Ctrl and Alt, which lead to a console with F1 to F12.
    pub fn lead_to_console(self) -> bool {
        self.0 & 12 == 12
    }
}

impl From<&ModifiersState> for Modificateurs {
    fn from(etat: &ModifiersState) -> Self {
        let tenus = [
            (etat.shift, 1),
            (etat.ctrl, 4),
            (etat.alt, 8),
            (etat.logo, 64),
            (etat.iso_level3_shift, 128),
        ];
        Self(
            tenus
                .iter()
                .filter(|(tenu, _)| *tenu)
                .map(|(_, bit)| bit)
                .sum(),
        )
    }
}

/// What triggers a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declencheur {
    /// The name, as such and regardless of case.
    Symbole(Option<Keysym>, Keysym),
    /// A place on the keyboard, numbered like by XKB.
    Code(u32),
    Bouton(u32),
    Molette(Cran),
    /// Any key without another shortcut, in a sub-mode.
    Toutes,
    /// A switch, like the lid, or several keys together: not followed yet
    /// (ENT-1).
    Jamais,
}

/// A wheel notch. The names are those of Hyprland, where `mouse_down` goes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cran {
    Haut,
    Bas,
    Gauche,
    Droite,
}

/// What was just touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touche {
    Clavier { code: u32, symbole: Keysym },
    Bouton(u32),
    Molette(Cran),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// Repeats as long as the key is held.
    pub repete: bool,
    /// On release.
    pub relache: bool,
    /// The client also receives the key.
    pub transmet: bool,
    pub ignore_modificateurs: bool,
    /// Holds in every sub-mode.
    pub partout: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Raccourci {
    /// The call that laid it down.
    pub numero: u64,
    /// What the configuration wrote.
    pub ecrit: String,
    pub modificateurs: Modificateurs,
    pub declencheur: Declencheur,
    pub action: Action,
    pub options: Options,
    pub sous_mode: String,
    pub actif: bool,
    /// The action, the way `hyprctl binds` shows it.
    pub geste: String,
    pub description: Option<String>,
    /// Its options, under the names and in the order of Hyprland.
    pub marques: Vec<&'static str>,
}

impl Raccourci {
    /// Its last key, the way it was written.
    pub fn last_key(&self) -> &str {
        self.ecrit.rsplit('+').next().unwrap_or_default().trim()
    }
}

/// An option of `hl.bind`, and the name `hyprctl binds` gives it.
const MARQUES: &[(&str, &str)] = &[
    ("locked", "locked"),
    ("release", "release"),
    ("repeating", "repeat"),
    ("long_press", "long_press"),
    ("non_consuming", "non_consuming"),
    ("auto_consuming", "auto_consuming"),
    ("transparent", "transparent"),
    ("ignore_mods", "ignore_mods"),
    ("dont_inhibit", "dont_inhibit"),
    ("click", "click"),
    ("drag", "drag"),
    ("submap_universal", "submap_universal"),
    ("allow_input_capture", "allow_input_capture"),
    ("catch_all", "catch_all"),
    ("mouse", "mouse"),
];

/// The flags of a shortcut, from its options and what triggers it.
pub fn flags(options: &Valeur, declencheur: Declencheur) -> Vec<&'static str> {
    let mise = |nom: &str| options.field(nom) == Some(&Valeur::Logique(true));
    // A click or a drag is judged when the button goes up.
    let relache = mise("click") || mise("drag");
    let mises = MARQUES.iter().filter(|(option, _)| match *option {
        "catch_all" => declencheur == Declencheur::Toutes,
        "release" => mise("release") || relache,
        option => mise(option),
    });
    mises.map(|(_, marque)| *marque).collect()
}

/// One or several keys, written like `SUPER + SHIFT + S`.
pub fn parse(ecrit: &str) -> Result<(Modificateurs, Vec<Declencheur>), String> {
    let mut modificateurs = Modificateurs::default();
    let mut declencheurs = Vec::new();
    let parties = ecrit.split('+').map(str::trim);
    for partie in parties.filter(|partie| !partie.is_empty()) {
        if let Some(modificateur) = Modificateurs::parse(partie) {
            if !declencheurs.is_empty() {
                return Err(format!("{ecrit} : les modificateurs vont avant la touche"));
            }
            modificateurs.0 |= modificateur.0;
        } else {
            let declencheur = trigger(partie);
            declencheurs.push(declencheur.ok_or_else(|| format!("touche inconnue : {partie}"))?);
        }
    }
    if declencheurs.is_empty() {
        return Err(format!("{ecrit} : il manque une touche"));
    }
    Ok((modificateurs, declencheurs))
}

fn trigger(nom: &str) -> Option<Declencheur> {
    let numero = |prefixe: &str| nom.strip_prefix(prefixe)?.parse().ok();
    if let Some(code) = numero("code:") {
        return Some(Declencheur::Code(code));
    }
    if nom.starts_with("mouse:") {
        // No button carries the number 0: badly written, it never answers.
        return Some(Declencheur::Bouton(numero("mouse:").unwrap_or(0)));
    }
    if nom.starts_with("switch:") {
        return Some(Declencheur::Jamais);
    }
    Some(match nom {
        "mouse_down" => Declencheur::Molette(Cran::Haut),
        "mouse_up" => Declencheur::Molette(Cran::Bas),
        "mouse_left" => Declencheur::Molette(Cran::Gauche),
        "mouse_right" => Declencheur::Molette(Cran::Droite),
        "catchall" => Declencheur::Toutes,
        _ => Declencheur::Symbole(
            xkb::keysym_from_name(nom, xkb::KEYSYM_NO_FLAGS),
            xkb::keysym_from_name(nom, xkb::KEYSYM_CASE_INSENSITIVE)?,
        ),
    })
}

impl Options {
    /// The options of `hl.bind`, and those that have no effect yet.
    pub fn parse(table: &Valeur) -> (Self, Vec<&'static str>) {
        let mises = |nom: &str| table.field(nom) == Some(&Valeur::Logique(true));
        let options = Self {
            repete: mises("repeating"),
            relache: mises("release"),
            transmet: mises("non_consuming"),
            ignore_modificateurs: mises("ignore_mods"),
            partout: mises("submap_universal"),
        };
        let mut a_venir: Vec<_> = [
            "transparent",
            "dont_inhibit",
            "long_press",
            "click",
            "drag",
            "allow_input_capture",
        ]
        .into_iter()
        .filter(|nom| mises(nom))
        .collect();
        a_venir.extend(table.field("device").map(|_| "device"));
        (options, a_venir)
    }
}

/// A key that moves, and in which state of the keyboard.
#[derive(Debug, Clone, Copy)]
pub struct Frappe<'a> {
    pub touche: Touche,
    pub enfoncee: bool,
    /// For a release, those of the press, like the sub-mode.
    pub modificateurs: Modificateurs,
    pub sous_mode: &'a str,
    /// The keys whose shortcuts keep silent: already held when another one
    /// went down.
    pub masquees: &'a [Touche],
    /// An ordinary key is held at the same time.
    pub accompagnee: bool,
}

/// The shortcuts that answer, and whether the key stops there.
pub fn respond(raccourcis: &[Raccourci], frappe: &Frappe) -> (Vec<u64>, bool) {
    let mut repondent = Vec::new();
    let mut arretee = false;
    // Enter held, then Super: this Super accompanies Enter, and plays nothing.
    if frappe.accompagnee && frappe.touche.is_modifier() {
        return (repondent, arretee);
    }
    // A modifier counts among its own, or not: `SUPER + SUPER_L` and
    // `SUPER_L` say the same thing.
    let sans_lui = |modificateurs: Modificateurs| modificateurs.0 & !frappe.touche.modifier_bit();
    let modificateurs = sans_lui(frappe.modificateurs);
    for raccourci in raccourcis {
        let options = &raccourci.options;
        let toutes = raccourci.declencheur == Declencheur::Toutes;
        let a_sa_place = raccourci.actif
            && (options.partout || raccourci.sous_mode == frappe.sous_mode)
            && (options.ignore_modificateurs || sans_lui(raccourci.modificateurs) == modificateurs)
            && !(toutes && arretee);
        let vaut = |touche: &Touche| raccourci.declencheur.matches_key(*touche);
        let masque = !toutes && frappe.masquees.iter().any(vaut);
        if !a_sa_place || masque || !vaut(&frappe.touche) {
            continue;
        }
        if options.relache != frappe.enfoncee {
            repondent.push(raccourci.numero);
        }
        arretee |= !options.transmet;
    }
    (repondent, arretee)
}

/// True if this stroke silences the already held keys, even without playing a
/// shortcut: they are several with it, and one of them has one. The rule
/// comes from tests on Hyprland 0.57.2, not from its documentation.
pub fn mutes_held_keys(raccourcis: &[Raccourci], frappe: &Frappe, tenues: &[Touche]) -> bool {
    let retient = |touche: Touche, modificateurs: Modificateurs| {
        let frappe = Frappe {
            touche,
            modificateurs,
            accompagnee: false,
            ..*frappe
        };
        respond(raccourcis, &frappe).1
    };
    let ordinaires: Vec<_> = tenues.iter().filter(|t| t.is_ordinary()).collect();
    let mut autres = ordinaires.iter().filter(|t| ***t != frappe.touche);
    let avec_elle = Modificateurs(frappe.modificateurs.0 | frappe.touche.modifier_bit());
    // An accompanied modifier does not play its shortcut, but keeps it.
    retient(frappe.touche, frappe.modificateurs)
        || (ordinaires.len() > 1 && autres.any(|touche| retient(**touche, avec_elle)))
}

impl Touche {
    fn is_modifier(self) -> bool {
        matches!(self, Self::Clavier { symbole, .. } if symbole.is_modifier_key())
    }

    /// What it is worth among the modifiers.
    fn modifier_bit(self) -> u32 {
        let Self::Clavier { symbole, .. } = self else {
            return 0;
        };
        match symbole {
            Keysym::Shift_L | Keysym::Shift_R => 1,
            Keysym::Control_L | Keysym::Control_R => 4,
            Keysym::Alt_L | Keysym::Alt_R => 8,
            Keysym::Super_L | Keysym::Super_R => 64,
            Keysym::ISO_Level3_Shift => 128,
            _ => 0,
        }
    }

    /// A keyboard key that is not a modifier.
    pub fn is_ordinary(self) -> bool {
        matches!(self, Self::Clavier { .. }) && !self.is_modifier()
    }
}

impl Declencheur {
    fn matches_key(self, touche: Touche) -> bool {
        match (self, touche) {
            (Self::Symbole(exact, proche), Touche::Clavier { symbole, .. }) => {
                exact == Some(symbole) || proche == symbole
            }
            (Self::Code(voulu), Touche::Clavier { code, .. }) => voulu == code,
            (Self::Toutes, Touche::Clavier { .. }) => true,
            (Self::Bouton(voulu), Touche::Bouton(bouton)) => voulu == bouton,
            (Self::Molette(voulu), Touche::Molette(cran)) => voulu == cran,
            _ => false,
        }
    }
}
