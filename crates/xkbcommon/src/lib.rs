//! La partie de l'API `xkbcommon` que Smithay utilise, en Rust pur.
//!
//! Smithay dépend de `libxkbcommon`, écrite en C. Cette crate prend sa place
//! par `[patch.crates-io]`, sans modifier Smithay : `kbvm` compile les
//! dispositions, `etat` suit les touches. Les noms publics sont donc ceux de
//! la crate d'origine.

mod composition;
mod disposition;
mod etat;

pub mod xkb {
    pub use xkeysym::{KeyCode as Keycode, Keysym};

    pub use crate::composition::{ComposeFeed, ComposeState, ComposeTable};
    pub use crate::disposition::{Context, Keymap};
    pub use crate::etat::{KeyDirection, State};

    /// Les symboles de touches, nommés.
    pub use xkeysym::key as keysyms;

    pub mod ffi {
        pub const XKB_STATE_LAYOUT_EFFECTIVE: u32 = super::STATE_LAYOUT_EFFECTIVE;
    }

    pub type LayoutIndex = u32;
    pub type LevelIndex = u32;
    pub type ModIndex = u32;
    pub type ModMask = u32;
    pub type LedIndex = u32;
    pub type ContextFlags = u32;
    pub type KeymapCompileFlags = u32;
    pub type KeymapFormat = u32;
    pub type StateComponent = u32;

    pub const LAYOUT_INVALID: u32 = u32::MAX;
    pub const MOD_INVALID: u32 = u32::MAX;
    pub const LED_INVALID: u32 = u32::MAX;

    pub const CONTEXT_NO_FLAGS: u32 = 0;
    pub const CONTEXT_NO_DEFAULT_INCLUDES: u32 = 1 << 0;
    pub const CONTEXT_NO_ENVIRONMENT_NAMES: u32 = 1 << 1;
    pub const KEYMAP_COMPILE_NO_FLAGS: u32 = 0;
    pub const KEYMAP_FORMAT_TEXT_V1: u32 = 1;

    pub const STATE_MODS_DEPRESSED: u32 = 1 << 0;
    pub const STATE_MODS_LATCHED: u32 = 1 << 1;
    pub const STATE_MODS_LOCKED: u32 = 1 << 2;
    pub const STATE_MODS_EFFECTIVE: u32 = 1 << 3;
    pub const STATE_LAYOUT_DEPRESSED: u32 = 1 << 4;
    pub const STATE_LAYOUT_LATCHED: u32 = 1 << 5;
    pub const STATE_LAYOUT_LOCKED: u32 = 1 << 6;
    pub const STATE_LAYOUT_EFFECTIVE: u32 = 1 << 7;
    pub const STATE_LEDS: u32 = 1 << 8;

    pub const MOD_NAME_SHIFT: &str = "Shift";
    pub const MOD_NAME_CAPS: &str = "Lock";
    pub const MOD_NAME_CTRL: &str = "Control";
    pub const MOD_NAME_ALT: &str = "Mod1";
    pub const MOD_NAME_NUM: &str = "Mod2";
    pub const MOD_NAME_MOD3: &str = "Mod3";
    pub const MOD_NAME_LOGO: &str = "Mod4";
    pub const MOD_NAME_ISO_LEVEL3_SHIFT: &str = "Mod5";

    pub const KEYSYM_NO_FLAGS: u32 = 0;
    pub const KEYSYM_CASE_INSENSITIVE: u32 = 1 << 0;

    pub const LED_NAME_CAPS: &str = "Caps Lock";
    pub const LED_NAME_NUM: &str = "Num Lock";
    pub const LED_NAME_SCROLL: &str = "Scroll Lock";

    /// Le symbole de ce nom. La crate d'origine rend `NoSymbol` s'il n'existe
    /// pas ; ici, rien.
    #[must_use]
    pub fn keysym_from_name(nom: &str, drapeaux: u32) -> Option<Keysym> {
        let symbole = if drapeaux & KEYSYM_CASE_INSENSITIVE == 0 {
            kbvm::Keysym::from_str(nom)
        } else {
            kbvm::Keysym::from_str_insensitive(nom)
        };
        symbole.map(|symbole| Keysym::new(symbole.0))
    }

    /// Le nom d'un symbole, comme `Return` ou `eacute`.
    #[must_use]
    pub fn keysym_get_name(symbole: Keysym) -> String {
        let symbole = kbvm::Keysym(symbole.raw());
        match symbole.name() {
            Some(nom) => nom.to_owned(),
            None if symbole.is_in_unicode_range() => format!("U{:04X}", symbole.0 & 0x00ff_ffff),
            None => format!("0x{:08x}", symbole.0),
        }
    }
}
