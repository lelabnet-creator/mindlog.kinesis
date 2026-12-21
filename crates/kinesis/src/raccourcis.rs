//! Les raccourcis : ce que dit `hl.bind`, et lequel répond à une touche.
//!
//! Les règles sont celles d'Hyprland : modificateurs exacts, verrouillages
//! ignorés, et la touche lue sans modificateur dans la première disposition.

use kinesis_config::Valeur;
use smithay::input::keyboard::{Keysym, ModifiersState, xkb};

use crate::hl::Action;

/// Des modificateurs tenus ensemble, avec les valeurs qu'Hyprland leur donne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modificateurs(u32);

impl Modificateurs {
    /// Leur valeur pour Hyprland.
    pub fn valeur(self) -> u32 {
        self.0
    }

    fn lire(nom: &str) -> Option<Self> {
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

    /// Ctrl et Alt, qui mènent à une console avec F1 à F12.
    pub fn menent_a_une_console(self) -> bool {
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

/// Ce qui déclenche un raccourci.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declencheur {
    /// Le nom, tel quel et sans égard aux majuscules.
    Symbole(Option<Keysym>, Keysym),
    /// Une place sur le clavier, numérotée comme par XKB.
    Code(u32),
    Bouton(u32),
    Molette(Cran),
    /// Toute touche sans autre raccourci, dans un sous-mode.
    Toutes,
    /// Un interrupteur, comme le capot, ou plusieurs touches ensemble : pas
    /// encore suivi (ENT-1).
    Jamais,
}

/// Un cran de molette. Les noms sont ceux d'Hyprland, où `mouse_down` remonte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cran {
    Haut,
    Bas,
    Gauche,
    Droite,
}

/// Ce qui vient d'être touché.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touche {
    Clavier { code: u32, symbole: Keysym },
    Bouton(u32),
    Molette(Cran),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// Recommence tant que la touche est tenue.
    pub repete: bool,
    /// Au relâchement.
    pub relache: bool,
    /// Le client reçoit aussi la touche.
    pub transmet: bool,
    pub ignore_modificateurs: bool,
    /// Vaut dans tous les sous-modes.
    pub partout: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Raccourci {
    /// L'appel qui l'a posé.
    pub numero: u64,
    /// Ce que la configuration a écrit.
    pub ecrit: String,
    pub modificateurs: Modificateurs,
    pub declencheur: Declencheur,
    pub action: Action,
    pub options: Options,
    pub sous_mode: String,
    pub actif: bool,
    /// L'action, telle que la montre `hyprctl binds`.
    pub geste: String,
    pub description: Option<String>,
    /// Ses options, sous les noms et dans l'ordre d'Hyprland.
    pub marques: Vec<&'static str>,
}

impl Raccourci {
    /// Sa dernière touche, comme on l'a écrite.
    pub fn touche(&self) -> &str {
        self.ecrit.rsplit('+').next().unwrap_or_default().trim()
    }
}

/// Une option de `hl.bind`, et le nom que lui donne `hyprctl binds`.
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

/// Les marques d'un raccourci, d'après ses options et ce qui le déclenche.
pub fn marques(options: &Valeur, declencheur: Declencheur) -> Vec<&'static str> {
    let mise = |nom: &str| options.champ(nom) == Some(&Valeur::Logique(true));
    // Un clic ou un glissement se juge quand le bouton remonte.
    let relache = mise("click") || mise("drag");
    let mises = MARQUES.iter().filter(|(option, _)| match *option {
        "catch_all" => declencheur == Declencheur::Toutes,
        "release" => mise("release") || relache,
        option => mise(option),
    });
    mises.map(|(_, marque)| *marque).collect()
}

/// Une ou plusieurs touches, écrites comme `SUPER + SHIFT + S`.
pub fn lire(ecrit: &str) -> Result<(Modificateurs, Vec<Declencheur>), String> {
    let mut modificateurs = Modificateurs::default();
    let mut declencheurs = Vec::new();
    let parties = ecrit.split('+').map(str::trim);
    for partie in parties.filter(|partie| !partie.is_empty()) {
        if let Some(modificateur) = Modificateurs::lire(partie) {
            if !declencheurs.is_empty() {
                return Err(format!("{ecrit} : les modificateurs vont avant la touche"));
            }
            modificateurs.0 |= modificateur.0;
        } else {
            let declencheur = declencheur(partie);
            declencheurs.push(declencheur.ok_or_else(|| format!("touche inconnue : {partie}"))?);
        }
    }
    if declencheurs.is_empty() {
        return Err(format!("{ecrit} : il manque une touche"));
    }
    Ok((modificateurs, declencheurs))
}

fn declencheur(nom: &str) -> Option<Declencheur> {
    let numero = |prefixe: &str| nom.strip_prefix(prefixe)?.parse().ok();
    if let Some(code) = numero("code:") {
        return Some(Declencheur::Code(code));
    }
    if nom.starts_with("mouse:") {
        // Aucun bouton ne porte le numéro 0 : mal écrit, il ne répond jamais.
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
    /// Les options de `hl.bind`, et celles qui n'ont pas encore d'effet.
    pub fn lire(table: &Valeur) -> (Self, Vec<&'static str>) {
        let mises = |nom: &str| table.champ(nom) == Some(&Valeur::Logique(true));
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
        a_venir.extend(table.champ("device").map(|_| "device"));
        (options, a_venir)
    }
}

/// Une touche qui bouge, et dans quel état du clavier.
#[derive(Debug, Clone, Copy)]
pub struct Frappe<'a> {
    pub touche: Touche,
    pub enfoncee: bool,
    /// Pour un relâchement, ceux de l'appui, comme le sous-mode.
    pub modificateurs: Modificateurs,
    pub sous_mode: &'a str,
    /// Les touches dont les raccourcis se taisent : déjà tenues quand une
    /// autre s'est enfoncée.
    pub masquees: &'a [Touche],
    /// Une touche ordinaire est tenue en même temps.
    pub accompagnee: bool,
}

/// Les raccourcis qui répondent, et si la touche s'arrête là.
pub fn repondre(raccourcis: &[Raccourci], frappe: &Frappe) -> (Vec<u64>, bool) {
    let mut repondent = Vec::new();
    let mut arretee = false;
    // Entrée tenue, puis Super : ce Super-là accompagne Entrée, et ne joue
    // rien.
    if frappe.accompagnee && frappe.touche.est_un_modificateur() {
        return (repondent, arretee);
    }
    // Un modificateur compte parmi les siens, ou non : `SUPER + SUPER_L` et
    // `SUPER_L` disent la même chose.
    let sans_lui = |modificateurs: Modificateurs| modificateurs.0 & !frappe.touche.bit();
    let modificateurs = sans_lui(frappe.modificateurs);
    for raccourci in raccourcis {
        let options = &raccourci.options;
        let toutes = raccourci.declencheur == Declencheur::Toutes;
        let a_sa_place = raccourci.actif
            && (options.partout || raccourci.sous_mode == frappe.sous_mode)
            && (options.ignore_modificateurs || sans_lui(raccourci.modificateurs) == modificateurs)
            && !(toutes && arretee);
        let vaut = |touche: &Touche| raccourci.declencheur.est(*touche);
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

/// Vrai si cette frappe fait taire les touches déjà tenues, même sans jouer de
/// raccourci : elles sont plusieurs avec elle, et l'une en a un. La règle vient
/// d'essais sur Hyprland 0.57.2, pas de sa documentation.
pub fn fait_taire(raccourcis: &[Raccourci], frappe: &Frappe, tenues: &[Touche]) -> bool {
    let retient = |touche: Touche, modificateurs: Modificateurs| {
        let frappe = Frappe {
            touche,
            modificateurs,
            accompagnee: false,
            ..*frappe
        };
        repondre(raccourcis, &frappe).1
    };
    let ordinaires: Vec<_> = tenues.iter().filter(|t| t.est_ordinaire()).collect();
    let mut autres = ordinaires.iter().filter(|t| ***t != frappe.touche);
    let avec_elle = Modificateurs(frappe.modificateurs.0 | frappe.touche.bit());
    // Un modificateur accompagné ne joue pas son raccourci, mais le garde.
    retient(frappe.touche, frappe.modificateurs)
        || (ordinaires.len() > 1 && autres.any(|touche| retient(**touche, avec_elle)))
}

impl Touche {
    fn est_un_modificateur(self) -> bool {
        matches!(self, Self::Clavier { symbole, .. } if symbole.is_modifier_key())
    }

    /// Ce qu'elle vaut parmi les modificateurs.
    fn bit(self) -> u32 {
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

    /// Une touche du clavier qui n'est pas un modificateur.
    pub fn est_ordinaire(self) -> bool {
        matches!(self, Self::Clavier { .. }) && !self.est_un_modificateur()
    }
}

impl Declencheur {
    fn est(self, touche: Touche) -> bool {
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
