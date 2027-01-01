//! The shortcuts: what `hl.bind` says, and which one answers a key.
//!
//! The rules are those of Hyprland 0.57.2, ported from its `keybinds`: exact
//! modifiers, locks ignored, the key read without modifier in the first
//! layout; several keys make a chord, held in order, which silences the
//! shorter ones it holds.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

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

    /// Every modifier this text names, whatever separates them: the reading
    /// `hl.gesture` makes of its `mods`.
    pub fn from_text(texte: &str) -> Self {
        let texte = texte.to_ascii_uppercase();
        let noms = [
            "SHIFT", "CAPS", "CTRL", "CONTROL", "ALT", "MOD1", "MOD2", "MOD3", "SUPER", "WIN",
            "LOGO", "META", "MOD4", "MOD5",
        ];
        let nommes = noms.iter().filter(|nom| texte.contains(*nom));
        Self(
            nommes
                .filter_map(|nom| Self::parse(nom))
                .fold(0, |bits, m| bits | m.0),
        )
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

    /// True if all of these are among them. Of none, never.
    pub fn include(self, autres: Self) -> bool {
        autres.0 != 0 && self.0 & autres.0 == autres.0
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
    /// A modifier of one side, like `SUPER_L`: it also counts among the
    /// modifiers.
    Cote(u32, Keysym),
    /// A place on the keyboard, numbered like by XKB.
    Code(u32),
    Bouton(u32),
    Molette(Cran),
    /// Any key without another shortcut, in a sub-mode.
    Toutes,
    /// A switch, like the lid: not followed yet (ENT-1).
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
    /// Plays once held as long as a repeat waits.
    pub appui_long: bool,
    /// On release, if the pointer did not go away.
    pub clic: bool,
    /// On release, if it did.
    pub glisse: bool,
    /// The client receives the key when the action is refused.
    pub avale_si_reussi: bool,
    /// Another shortcut never silences it.
    pub transparent: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Raccourci {
    /// The call that laid it down.
    pub numero: u64,
    /// What the configuration wrote.
    pub ecrit: String,
    pub modificateurs: Modificateurs,
    /// Its keys, in the order they go down; the last one triggers.
    pub touches: Vec<Declencheur>,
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
    /// The key that triggers it.
    pub fn trigger_key(&self) -> Declencheur {
        self.touches.last().copied().unwrap_or(Declencheur::Jamais)
    }

    /// How many keys it holds, the modifiers left out.
    fn chord_size(&self) -> usize {
        self.touches.iter().filter(|t| t.side().is_none()).count()
    }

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
    let parties: Vec<_> = parties.filter(|partie| !partie.is_empty()).collect();
    for (rang, partie) in parties.iter().enumerate() {
        if parties[..rang]
            .iter()
            .any(|avant| avant.eq_ignore_ascii_case(partie))
        {
            return Err(format!("{ecrit} : {partie} y est deux fois"));
        }
        let cote = one_side(partie);
        let modificateur = Modificateurs::parse(partie).or(cote.and_then(|cote| {
            let (bit, _) = cote.side()?;
            Some(Modificateurs(bit))
        }));
        if let Some(modificateur) = modificateur {
            if declencheurs
                .iter()
                .any(|d: &Declencheur| d.side().is_none())
            {
                return Err(format!("{ecrit} : les modificateurs vont avant la touche"));
            }
            modificateurs.0 |= modificateur.0;
            declencheurs.extend(cote);
        } else {
            let declencheur = trigger(partie);
            declencheurs.push(declencheur.ok_or_else(|| format!("touche inconnue : {partie}"))?);
        }
    }
    let dehors = declencheurs.iter().filter(|d| d.is_external()).count();
    let touches = declencheurs.iter().filter(|d| d.side().is_none()).count();
    if dehors > 0 && touches > 1 {
        return Err(format!(
            "{ecrit} : un bouton ou la molette ne se combine pas à une autre touche"
        ));
    }
    if declencheurs.is_empty() {
        return Err(format!("{ecrit} : il manque une touche"));
    }
    Ok((modificateurs, declencheurs))
}

/// A modifier named with its side.
fn one_side(nom: &str) -> Option<Declencheur> {
    let nom = nom.to_ascii_uppercase();
    let nom = match nom.as_str() {
        "CTRL_L" => "CONTROL_L",
        "CTRL_R" => "CONTROL_R",
        nom => nom,
    };
    let (famille, cote) = nom.rsplit_once('_')?;
    let bit = match famille {
        "SHIFT" => 1,
        "CONTROL" => 4,
        "ALT" => 8,
        "SUPER" => 64,
        _ => return None,
    };
    if !matches!(cote, "L" | "R") {
        return None;
    }
    let symbole = xkb::keysym_from_name(nom, xkb::KEYSYM_CASE_INSENSITIVE)?;
    Some(Declencheur::Cote(bit, symbole))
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
            // A click or a drag is judged when the button goes up.
            relache: mises("release") || mises("click") || mises("drag"),
            transmet: mises("non_consuming"),
            ignore_modificateurs: mises("ignore_mods"),
            partout: mises("submap_universal"),
            appui_long: mises("long_press"),
            clic: mises("click"),
            glisse: mises("drag"),
            avale_si_reussi: mises("auto_consuming"),
            transparent: mises("transparent"),
        };
        let mut a_venir: Vec<_> = ["dont_inhibit", "allow_input_capture"]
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
}

/// How a shortcut meets the held keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accord {
    Aucun,
    /// It waits for a key more, or for the release.
    Partiel,
    Entier,
}

/// A key or a button not released yet.
#[derive(Debug, Clone)]
pub struct Tenue {
    /// Its number: the one of XKB for a key, of evdev for a button.
    cle: u32,
    touche: Touche,
    /// The modifiers when it was pressed.
    modificateurs: Modificateurs,
    sous_mode: String,
    /// The client knows nothing of it.
    avalee: bool,
    depuis: Instant,
    /// Where the pointer was.
    ou: (f64, f64),
    /// The shortcuts a longer one may replace: they wait for the release.
    differes: Vec<u64>,
    /// The chords this key completed, which play on release.
    armes: Vec<u64>,
    /// Those a longer one took the place of.
    etouffes: Vec<u64>,
}

/// What a key plays.
#[derive(Debug, Default)]
pub struct Reponse {
    /// The shortcuts to play now.
    pub joues: Vec<u64>,
    /// Those to play if the key stays held.
    pub longs: Vec<u64>,
    /// The key stops there, whatever the shortcuts played say.
    pub retenue: bool,
}

/// The held keys, and what they silence.
#[derive(Debug, Default)]
pub struct Clavier {
    tenues: Vec<Tenue>,
    /// The shortcuts that keep silent until the next release: their keys
    /// were already held when another one played.
    ombres: BTreeSet<u64>,
}

impl Clavier {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn find(&mut self, cle: u32) -> Option<&mut Tenue> {
        self.tenues.iter_mut().find(|tenue| tenue.cle == cle)
    }

    /// Is this key held, and hidden from the client?
    pub fn swallowed(&self, cle: u32) -> Option<bool> {
        let tenue = self.tenues.iter().find(|tenue| tenue.cle == cle);
        tenue.map(|tenue| tenue.avalee)
    }

    /// The state of the keyboard when this held key went down.
    pub fn pressed_with(&self, cle: u32) -> Option<(Modificateurs, String)> {
        let tenue = self.tenues.iter().find(|tenue| tenue.cle == cle)?;
        Some((tenue.modificateurs, tenue.sous_mode.clone()))
    }

    /// How far the pointer went since this key was pressed.
    pub fn distance(&self, cle: u32, (x, y): (f64, f64)) -> f64 {
        let tenue = self.tenues.iter().find(|tenue| tenue.cle == cle);
        tenue.map_or(0.0, |tenue| (tenue.ou.0 - x).hypot(tenue.ou.1 - y))
    }

    pub fn press(&mut self, cle: u32, frappe: &Frappe, ou: (f64, f64)) {
        self.tenues.push(Tenue {
            cle,
            touche: frappe.touche,
            modificateurs: frappe.modificateurs,
            sous_mode: frappe.sous_mode.to_owned(),
            avalee: false,
            depuis: Instant::now(),
            ou,
            differes: Vec::new(),
            armes: Vec::new(),
            etouffes: Vec::new(),
        });
    }

    /// The press is over: does the client see it? If not, the shortcuts of
    /// the other held keys keep silent.
    pub fn settle(
        &mut self,
        cle: u32,
        avalee: bool,
        raccourcis: &[Raccourci],
        modificateurs: Modificateurs,
    ) {
        if let Some(tenue) = self.find(cle) {
            tenue.avalee = avalee;
        }
        if avalee {
            self.shadow(raccourcis, modificateurs, Some(cle));
        }
    }

    pub fn release(&mut self, cle: u32, raccourcis: &[Raccourci], modificateurs: Modificateurs) {
        self.tenues.retain(|tenue| tenue.cle != cle);
        self.shadow(raccourcis, modificateurs, None);
    }

    fn held_keys(&self) -> Vec<Touche> {
        self.tenues.iter().map(|tenue| tenue.touche).collect()
    }

    /// The shortcuts that waited for the release of this key, no longer one
    /// having come: they play now.
    pub fn take_deferred(
        &mut self,
        cle: u32,
        raccourcis: &[Raccourci],
        appui_long: Duration,
    ) -> Vec<u64> {
        let Some(tenue) = self.find(cle) else {
            return Vec::new();
        };
        let assez = tenue.depuis.elapsed() >= appui_long;
        let mut differes = std::mem::take(&mut tenue.differes);
        differes.retain(|numero| {
            let raccourci = raccourcis.iter().find(|r| r.numero == *numero);
            raccourci.is_some_and(|r| self.may_play(r) && (assez || !r.options.appui_long))
        });
        for numero in &differes {
            if let Some(raccourci) = raccourcis.iter().find(|r| r.numero == *numero)
                && raccourci.chord_size() > 1
            {
                self.silence_shorter(raccourci, raccourcis);
            }
        }
        differes
    }

    pub fn may_play(&self, raccourci: &Raccourci) -> bool {
        raccourci.actif && !self.ombres.contains(&raccourci.numero)
    }

    /// What this key, or this notch of the wheel (no `cle`), plays. `loin`:
    /// the pointer went away since the press.
    pub fn respond(
        &mut self,
        raccourcis: &[Raccourci],
        frappe: &Frappe,
        cle: Option<u32>,
        loin: bool,
    ) -> Reponse {
        let tenues = self.held_keys();
        let tenue = cle.and_then(|cle| self.tenues.iter().position(|t| t.cle == cle));
        let mut reponse = Reponse::default();
        let mut entiers: Vec<&Raccourci> = Vec::new();
        let mut partiels: Vec<&Raccourci> = Vec::new();
        for raccourci in raccourcis.iter().filter(|r| self.may_play(r)) {
            let options = &raccourci.options;
            if let Some(tenue) = tenue.map(|rang| &self.tenues[rang])
                && !frappe.enfoncee
                && tenue.etouffes.contains(&raccourci.numero)
            {
                continue;
            }
            // A chord of several keys only plays on release if it was held
            // whole.
            let arme = tenue.is_some_and(|t| self.tenues[t].armes.contains(&raccourci.numero));
            if !frappe.enfoncee && options.relache && raccourci.chord_size() > 1 && !arme {
                continue;
            }
            if raccourci.trigger_key() == Declencheur::Toutes {
                continue;
            }
            match raccourci.meets(frappe, &tenues) {
                Accord::Aucun => {}
                Accord::Partiel => partiels.push(raccourci),
                Accord::Entier => {
                    let juge = !frappe.enfoncee && tenue.is_some();
                    if juge && ((options.clic && loin) || (options.glisse && !loin)) {
                        continue;
                    }
                    entiers.push(raccourci);
                }
            }
        }
        for raccourci in &partiels {
            if let Some(rang) = tenue
                && frappe.enfoncee
                && raccourci.options.relache
                && raccourci.chord_size() > 1
                && raccourci.is_fully_held(frappe, &tenues)
            {
                self.tenues[rang].armes.push(raccourci.numero);
                self.silence_shorter(raccourci, raccourcis);
            }
            let options = &raccourci.options;
            reponse.retenue |= !(frappe.enfoncee && (options.transmet || options.avale_si_reussi));
        }
        for raccourci in &entiers {
            let plus_court = |autre: &Raccourci| raccourci.is_within(autre, &tenues);
            if entiers.iter().any(|autre| plus_court(autre)) {
                continue;
            }
            if raccourci.chord_size() > 1 {
                self.silence_shorter(raccourci, raccourcis);
            }
            // A longer one is on its way: this one waits for the release.
            let attend = frappe.enfoncee && partiels.iter().any(|autre| plus_court(autre));
            if attend {
                if let Some(rang) = tenue {
                    self.tenues[rang].differes.push(raccourci.numero);
                    reponse.retenue = true;
                }
            } else if frappe.enfoncee && raccourci.options.appui_long {
                reponse.longs.push(raccourci.numero);
            } else {
                reponse.joues.push(raccourci.numero);
            }
        }
        if entiers.is_empty() && partiels.is_empty() && frappe.enfoncee {
            let toutes = raccourcis.iter().filter(|r| {
                r.trigger_key() == Declencheur::Toutes && self.may_play(r) && r.holds_here(frappe)
            });
            reponse.joues.extend(toutes.map(|r| r.numero));
        }
        reponse
    }

    /// A chord is held whole: the shorter ones it holds will not play when
    /// its keys go up.
    fn silence_shorter(&mut self, entier: &Raccourci, raccourcis: &[Raccourci]) {
        let tenues = self.held_keys();
        let courts: Vec<_> = raccourcis
            .iter()
            .filter(|r| r.numero != entier.numero && r.is_within(entier, &tenues))
            .collect();
        for tenue in &mut self.tenues {
            if !entier.holds_key(tenue.touche) {
                continue;
            }
            for court in courts.iter().filter(|r| r.holds_key(tenue.touche)) {
                tenue.differes.retain(|numero| *numero != court.numero);
                tenue.etouffes.push(court.numero);
            }
        }
    }

    /// Silences the shortcuts of the held keys, this one left out.
    fn shadow(
        &mut self,
        raccourcis: &[Raccourci],
        modificateurs: Modificateurs,
        sauf: Option<u32>,
    ) {
        let tenues = self.held_keys();
        let touches = || {
            let claviers = |tenue: &&Tenue| matches!(tenue.touche, Touche::Clavier { .. });
            self.tenues.iter().filter(claviers)
        };
        let vise = |raccourci: &&Raccourci| {
            if !raccourci.actif
                || raccourci.options.transparent
                || self
                    .tenues
                    .iter()
                    .any(|tenue| tenue.differes.contains(&raccourci.numero))
            {
                return false;
            }
            // The chords that play on release keep their own account.
            let relache = raccourci.options.relache && raccourci.chord_size() <= 1;
            touches().filter(|t| Some(t.cle) != sauf).any(|tenue| {
                let frappe = Frappe {
                    touche: tenue.touche,
                    enfoncee: !relache,
                    modificateurs: if relache {
                        tenue.modificateurs
                    } else {
                        modificateurs
                    },
                    sous_mode: &tenue.sous_mode,
                };
                raccourci.meets(&frappe, &tenues) == Accord::Entier
            })
        };
        self.ombres = raccourcis.iter().filter(vise).map(|r| r.numero).collect();
    }
}

impl Raccourci {
    /// The sub-mode and the modifiers are those it asks for.
    fn holds_here(&self, frappe: &Frappe) -> bool {
        // A key of its own counts among the modifiers: `SUPER + SUPER_L` and
        // `SUPER_L` say the same thing.
        let modificateurs = frappe.modificateurs.0 | frappe.touche.modifier_bit();
        self.actif
            && (self.options.partout || self.sous_mode == frappe.sous_mode)
            && (self.options.ignore_modificateurs || self.modificateurs.0 == modificateurs)
    }

    /// The held keys it looks at, apart: the modifiers whose side it names,
    /// and the ordinary keys.
    fn sort_keys(&self, tenues: &[Touche]) -> [Vec<Touche>; 2] {
        let nomme = |bit: u32| {
            let mut cotes = self.touches.iter().filter_map(|t| t.side());
            cotes.any(|(le_sien, _)| le_sien == bit)
        };
        let claviers = tenues
            .iter()
            .filter(|t| matches!(t, Touche::Clavier { .. }))
            .copied();
        let (cotes, touches): (Vec<_>, Vec<_>) = claviers.partition(|t| t.modifier_bit() != 0);
        [
            cotes
                .into_iter()
                .filter(|t| nomme(t.modifier_bit()))
                .collect(),
            touches,
        ]
    }

    fn own_keys(&self) -> [Vec<Declencheur>; 2] {
        let (cotes, touches) = self.touches.iter().partition(|t| t.side().is_some());
        [cotes, touches]
    }

    fn meets(&self, frappe: &Frappe, tenues: &[Touche]) -> Accord {
        if !self.holds_here(frappe) {
            return Accord::Aucun;
        }
        let ([cotes, touches], [cotes_tenus, touches_tenues]) =
            (self.own_keys(), self.sort_keys(tenues));
        if !cotes.is_empty() && match_sets(&cotes, &cotes_tenus) != Accord::Entier {
            return Accord::Aucun;
        }
        let accord = if touches.len() > 1 && frappe.touche.modifier_bit() == 0 {
            match_chord(&touches, &touches_tenues, frappe.touche)
        } else {
            match_sets(&touches, &touches_tenues)
        };
        let declenche = self.trigger_key().matches_key(frappe.touche);
        let relache = self.options.relache;
        let elle_seule =
            touches.len() == 1 || (relache && (touches.is_empty() || !frappe.enfoncee));
        if accord == Accord::Aucun && cotes.iter().any(|c| c.matches_key(frappe.touche)) {
            return Accord::Partiel;
        }
        if accord != Accord::Entier && !(elle_seule && declenche) {
            return accord;
        }
        match declenche {
            false => Accord::Aucun,
            true if relache && frappe.enfoncee => Accord::Partiel,
            true if relache || frappe.enfoncee => Accord::Entier,
            true => Accord::Aucun,
        }
    }

    fn is_fully_held(&self, frappe: &Frappe, tenues: &[Touche]) -> bool {
        let ([cotes, touches], [cotes_tenus, touches_tenues]) =
            (self.own_keys(), self.sort_keys(tenues));
        let accord = if touches.len() > 1 {
            match_chord(&touches, &touches_tenues, frappe.touche)
        } else {
            match_sets(&touches, &touches_tenues)
        };
        self.holds_here(frappe)
            && self.trigger_key().matches_key(frappe.touche)
            && match_sets(&cotes, &cotes_tenus) == Accord::Entier
            && accord == Accord::Entier
    }

    /// Every key of this one, held, is also a key of the other, longer.
    fn is_within(&self, autre: &Raccourci, tenues: &[Touche]) -> bool {
        if self.chord_size() >= autre.chord_size() {
            return false;
        }
        let ordinaires = tenues.iter().filter(|t| t.modifier_bit() == 0);
        let mut libres: Vec<_> = ordinaires.copied().collect();
        let mut siennes = autre.own_keys()[1].clone();
        self.own_keys()[1].iter().all(|touche| {
            let place = libres.iter().enumerate().find_map(|(rang, tenue)| {
                let sienne = siennes.iter().position(|s| s.matches_key(*tenue))?;
                touche.matches_key(*tenue).then_some((rang, sienne))
            });
            if let Some((rang, sienne)) = place {
                libres.remove(rang);
                siennes.remove(sienne);
            }
            place.is_some()
        })
    }

    fn holds_key(&self, touche: Touche) -> bool {
        self.touches.iter().any(|t| t.matches_key(touche))
    }
}

/// The keys of a shortcut against the held ones, in any order.
fn match_sets(voulues: &[Declencheur], tenues: &[Touche]) -> Accord {
    /// Finds a held key for this one, moving the others if needed.
    fn pair(
        voulue: usize,
        voulues: &[Declencheur],
        tenues: &[Touche],
        prises: &mut [Option<usize>],
        vues: &mut [bool],
    ) -> bool {
        for (rang, tenue) in tenues.iter().enumerate() {
            if vues[rang] || !voulues[voulue].matches_key(*tenue) {
                continue;
            }
            vues[rang] = true;
            if prises[rang].is_none_or(|autre| pair(autre, voulues, tenues, prises, vues)) {
                prises[rang] = Some(voulue);
                return true;
            }
        }
        false
    }
    let mut prises = vec![None; tenues.len()];
    let trouvees = (0..voulues.len())
        .filter(|voulue| {
            let mut vues = vec![false; tenues.len()];
            pair(*voulue, voulues, tenues, &mut prises, &mut vues)
        })
        .count();
    if trouvees == voulues.len() && trouvees == tenues.len() {
        Accord::Entier
    } else if trouvees > 0 {
        Accord::Partiel
    } else {
        Accord::Aucun
    }
}

/// A chord against the held keys, in the order they went down. Only the key
/// that makes it progress may keep it going.
fn match_chord(voulues: &[Declencheur], tenues: &[Touche], frappee: Touche) -> Accord {
    let mut trouvees = 0;
    let mut avance = false;
    for tenue in tenues {
        let Some(voulue) = voulues.get(trouvees) else {
            break;
        };
        if voulue.matches_key(*tenue) {
            trouvees += 1;
            avance = *tenue == frappee;
        }
    }
    if !avance {
        Accord::Aucun
    } else if trouvees == voulues.len() && trouvees == tenues.len() {
        Accord::Entier
    } else {
        Accord::Partiel
    }
}

impl Touche {
    /// What it is worth among the modifiers; zero, an ordinary key.
    fn modifier_bit(self) -> u32 {
        let Self::Clavier { symbole, .. } = self else {
            return 0;
        };
        match symbole {
            Keysym::Shift_L | Keysym::Shift_R => 1,
            Keysym::Caps_Lock => 2,
            Keysym::Control_L | Keysym::Control_R => 4,
            Keysym::Alt_L | Keysym::Alt_R => 8,
            Keysym::Num_Lock => 16,
            Keysym::Super_L | Keysym::Super_R => 64,
            _ => 0,
        }
    }
}

impl Declencheur {
    /// The modifier, and which one of its two keys.
    fn side(self) -> Option<(u32, Keysym)> {
        match self {
            Self::Cote(bit, symbole) => Some((bit, symbole)),
            _ => None,
        }
    }

    /// It does not come from a keyboard.
    fn is_external(self) -> bool {
        matches!(
            self,
            Self::Bouton(_) | Self::Molette(_) | Self::Toutes | Self::Jamais
        )
    }

    fn matches_key(self, touche: Touche) -> bool {
        match (self, touche) {
            (Self::Symbole(exact, proche), Touche::Clavier { symbole, .. }) => {
                exact == Some(symbole) || proche == symbole
            }
            (Self::Cote(_, voulu), Touche::Clavier { symbole, .. }) => voulu == symbole,
            (Self::Code(voulu), Touche::Clavier { code, .. }) => voulu == code,
            (Self::Bouton(voulu), Touche::Bouton(bouton)) => voulu == bouton,
            (Self::Molette(voulu), Touche::Molette(cran)) => voulu == cran,
            _ => false,
        }
    }
}
