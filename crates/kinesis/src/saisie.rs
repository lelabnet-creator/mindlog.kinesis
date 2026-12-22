//! Text entry: the protocols that write into the clients, and the dead keys
//! of the keyboard.
//!
//! A client declares a text field with `zwp_text_input_v3`; an input method
//! like fcitx5 connects as `zwp_input_method_v2`. While a field of the
//! focused surface is enabled:
//!
//! - with a connected input method, the method is the master: the keys reach
//!   its grabbed keyboard, and it writes through the text input of the
//!   field. Kinesis composes nothing itself;
//! - without one, Kinesis is the input method: the compose table of the
//!   keyboard turns the dead keys and the accented keys into characters,
//!   written by `preedit_string` and `commit_string`, while the plain keys
//!   and the special keys still flow to the client.

use std::collections::HashSet;

use xkbcommon::xkb::{ComposeFeed, ComposeState, ComposeTable, Keysym};

/// The text entry of the seat: the compose table, its state, and the keys
/// the entry ate (their release follows the fate of their press).
pub struct Saisie {
    table: Option<ComposeTable>,
    etat: Option<ComposeState>,
    /// A preedit is on display in the field: the commit clears it.
    preedit_affichee: bool,
    /// The evdev codes whose press was eaten.
    mangees: HashSet<u32>,
}

/// The fate of a key that met an enabled field.
pub enum Ecrit {
    /// The key flows to the client, as ever.
    Passe,
    /// The key is eaten: what replaces it is on its way to the field.
    Ecrit {
        /// The preedit to show, or an empty string to clear the one shown.
        preedit: Option<String>,
        /// The text to commit into the field.
        commit: Option<String>,
    },
}

impl Saisie {
    /// Loads the compose table of the system. Without one, the dead keys
    /// stay what the keymap says they are, as before.
    pub fn new() -> Self {
        let table = ComposeTable::new_default();
        if table.is_none() {
            tracing::warn!("table Compose introuvable : les touches mortes restent brutes");
        }
        Self {
            table,
            etat: None,
            preedit_affichee: false,
            mangees: HashSet::new(),
        }
    }

    /// A new field, or a field closed: the composition starts over.
    pub fn reset(&mut self) {
        self.etat = None;
        self.preedit_affichee = false;
        self.mangees.clear();
    }

    /// Decides what a pressed key does to the enabled field of the focused
    /// surface. Nothing if no field is enabled, or if an input method is
    /// connected: it is the master then, Kinesis writes nothing itself.
    pub fn press(&mut self, symbole: Keysym, code: u32, champ_actif: bool) -> Ecrit {
        if !champ_actif || self.table.is_none() {
            return Ecrit::Passe;
        }
        // The compose state is built at the first key of a field.
        let table = self.table.as_ref().expect("table vérifiée au-dessus");
        if self.etat.is_none() {
            self.etat = Some(table.create_state());
        }
        let etat = self.etat.as_mut().expect("état posé au-dessus");
        match table.feed(etat, symbole) {
            ComposeFeed::Nothing => {
                // Not part of any sequence. A character the layout produces
                // by itself, beyond ASCII, is written here; the plain keys
                // still flow, and the special keys always do.
                match symbole.key_char() {
                    Some(c) if !c.is_ascii() => {
                        self.mangees.insert(code);
                        Ecrit::Ecrit {
                            preedit: self.efface_preedit(),
                            commit: Some(c.to_string()),
                        }
                    }
                    _ => Ecrit::Passe,
                }
            }
            ComposeFeed::Pending { preedit } => {
                // The dead key waits, showing its accent when it has one.
                self.mangees.insert(code);
                if preedit.is_empty() {
                    Ecrit::Ecrit {
                        preedit: None,
                        commit: None,
                    }
                } else {
                    self.preedit_affichee = true;
                    Ecrit::Ecrit {
                        preedit: Some(preedit),
                        commit: None,
                    }
                }
            }
            ComposeFeed::Composed { string } => {
                // The sequence ended: its character is written, and the
                // preedit of the dead key goes away.
                self.mangees.insert(code);
                Ecrit::Ecrit {
                    preedit: self.efface_preedit(),
                    commit: Some(string),
                }
            }
        }
    }

    /// The release of a key: eaten when its press was.
    pub fn release(&mut self, code: u32) -> bool {
        self.mangees.remove(&code)
    }

    /// An empty preedit, when one is on display.
    fn efface_preedit(&mut self) -> Option<String> {
        if self.preedit_affichee {
            self.preedit_affichee = false;
            Some(String::new())
        } else {
            None
        }
    }
}

impl Default for Saisie {
    fn default() -> Self {
        Self::new()
    }
}
