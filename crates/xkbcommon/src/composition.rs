//! The compose table: what dead keys become.
//!
//! `libxkbcommon` leaves the `Compose` table to the client: every application
//! composes by itself. Kinesis writes text into its clients (`text-input`),
//! so the table is loaded on the compositor side, by `kbvm`, from the same
//! X11 `Compose` files. A dead key opens a sequence there; the next key ends
//! it into one character.

use kbvm::xkb::compose::{ComposeTable as Table, FeedResult, State as TableState};
use kbvm::xkb::diagnostic::{Diagnostic, DiagnosticHandler};
use xkeysym::Keysym;

/// The locale of the `Compose` files: the American one, which carries the
/// most common accents and depends on nothing installed.
const LOCALE: &str = "en_US.UTF-8";

/// What a pending dead key shows, when its symbol has no character of its
/// own: the accent it is about to place, as an on-screen hint.
const MORTES: [(u32, char); 12] = [
    (0xfe50, '`'), // dead_grave
    (0xfe51, '´'), // dead_acute
    (0xfe52, '^'), // dead_circumflex
    (0xfe53, '~'), // dead_tilde
    (0xfe54, '¯'), // dead_macron
    (0xfe55, '˘'), // dead_breve
    (0xfe56, '˙'), // dead_abovedot
    (0xfe57, '¨'), // dead_diaeresis
    (0xfe58, '˚'), // dead_abovering
    (0xfe59, '˝'), // dead_doubleacute
    (0xfe5b, '¸'), // dead_cedilla
    (0xfe5c, '˛'), // dead_ogonek
];

/// The compose table, loaded once for the seat.
pub struct ComposeTable {
    table: Table,
}

/// An ongoing composition, one for the seat.
pub struct ComposeState {
    inner: TableState,
    /// A sequence is open: its preedit waits for its end.
    pub composing: bool,
}

/// What a key did to the ongoing composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeFeed {
    /// This key composes nothing: it speaks for itself.
    Nothing,
    /// The sequence opens, or goes on: what is shown meanwhile.
    Pending { preedit: String },
    /// The sequence composed: what gets written.
    Composed { string: String },
}

/// Never report diagnostics: a missing or faulty table leaves the composing
/// to the input-method path.
struct Silent;

impl DiagnosticHandler for Silent {
    fn handle(&mut self, _: Diagnostic) {}
}

/// What a pending dead key shows: its own character, or the accent.
fn preedit_of(sym: Keysym) -> String {
    if let Some(c) = sym.key_char() {
        return c.to_string();
    }
    MORTES
        .iter()
        .find(|(brut, _)| *brut == sym.raw())
        .map(|(_, c)| c.to_string())
        .unwrap_or_default()
}

/// What a finished sequence writes: its string, or its symbol's character.
fn composed_of(string: Option<&str>, sym: Option<kbvm::Keysym>) -> String {
    string
        .map(String::from)
        .or_else(|| sym.and_then(|sym| Keysym::new(sym.0).key_char().map(String::from)))
        .unwrap_or_default()
}

impl ComposeTable {
    /// Reads the table of this locale. `None`: no `Compose` file found.
    pub fn new_from_locale(locale: &str) -> Option<Self> {
        Self::load(locale).or_else(|| Self::load(LOCALE))
    }

    /// The table of the system locale: the X11 files, with no environment
    /// that would decide otherwise. `None`: they are missing.
    pub fn new_default() -> Option<Self> {
        Self::load("C")
    }

    fn load(locale: &str) -> Option<Self> {
        let mut context = kbvm::xkb::Context::builder();
        context.enable_environment(false);
        let context = context.build();
        let mut builder = context.compose_table_builder();
        builder.locale(locale);
        let table = builder.build(&mut Silent)?;
        Some(Self { table })
    }

    /// A composition that starts.
    pub fn create_state(&self) -> ComposeState {
        ComposeState {
            inner: self.table.create_state(),
            composing: false,
        }
    }

    /// A key enters the composition.
    ///
    /// A key that continues no sequence cancels it: it is then fed again,
    /// as if it came fresh — this is what `libxkbcommon` does when its table
    /// reports a cancellation. Another dead key may open its own sequence
    /// this way.
    pub fn feed(&self, state: &mut ComposeState, sym: Keysym) -> ComposeFeed {
        match self.table.feed(&mut state.inner, kbvm::Keysym(sym.raw())) {
            None => ComposeFeed::Nothing,
            Some(FeedResult::Pending) => {
                state.composing = true;
                ComposeFeed::Pending {
                    preedit: preedit_of(sym),
                }
            }
            Some(FeedResult::Composed { string, keysym }) => {
                state.composing = false;
                ComposeFeed::Composed {
                    string: composed_of(string, keysym),
                }
            }
            Some(FeedResult::Aborted) => {
                state.composing = false;
                // The table is already back to its start: the cancelling key
                // is fed a second time, as if it arrived fresh.
                match self.table.feed(&mut state.inner, kbvm::Keysym(sym.raw())) {
                    Some(FeedResult::Pending) => {
                        state.composing = true;
                        ComposeFeed::Pending {
                            preedit: preedit_of(sym),
                        }
                    }
                    Some(FeedResult::Composed { string, keysym }) => {
                        state.composing = false;
                        ComposeFeed::Composed {
                            string: composed_of(string, keysym),
                        }
                    }
                    _ => ComposeFeed::Nothing,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ComposeFeed, ComposeTable};
    use xkeysym::Keysym;

    fn sym(name: &str) -> Keysym {
        Keysym::new(kbvm::Keysym::from_str(name).unwrap().0)
    }

    /// « ' » then « e » composes « é », as on an international keyboard.
    #[test]
    fn a_dead_key_composes() {
        let Some(table) = ComposeTable::new_default() else {
            // No Compose files on this machine: nothing to judge here, the
            // compositor's trial writes the gap.
            return;
        };
        let mut state = table.create_state();
        assert_eq!(
            table.feed(&mut state, sym("dead_acute")),
            ComposeFeed::Pending {
                preedit: "´".into()
            }
        );
        assert!(state.composing);
        assert_eq!(
            table.feed(&mut state, sym("e")),
            ComposeFeed::Composed {
                string: "é".into()
            }
        );
        assert!(!state.composing);
    }

    /// A key that continues nothing cancels: the sequence stops.
    #[test]
    fn a_cancelled_sequence_stops() {
        let Some(table) = ComposeTable::new_default() else {
            return;
        };
        let mut state = table.create_state();
        assert!(matches!(
            table.feed(&mut state, sym("dead_acute")),
            ComposeFeed::Pending { .. }
        ));
        assert_eq!(table.feed(&mut state, sym("q")), ComposeFeed::Nothing);
        assert!(!state.composing);
    }

    /// A dead key that follows another opens its own sequence: the grave
    /// accent does not continue the acute one, it starts over.
    #[test]
    fn a_cancelled_dead_key_starts_again() {
        let Some(table) = ComposeTable::new_default() else {
            return;
        };
        let mut state = table.create_state();
        assert!(matches!(
            table.feed(&mut state, sym("dead_acute")),
            ComposeFeed::Pending { .. }
        ));
        assert!(matches!(
            table.feed(&mut state, sym("dead_grave")),
            ComposeFeed::Pending { .. }
        ));
        assert_eq!(
            table.feed(&mut state, sym("e")),
            ComposeFeed::Composed {
                string: "è".into()
            }
        );
    }

    /// Keys that compose nothing leave the sequence alone: modifiers go
    /// through, the dead key keeps waiting.
    #[test]
    fn a_foreign_key_does_not_disturb() {
        let Some(table) = ComposeTable::new_default() else {
            return;
        };
        let mut state = table.create_state();
        assert!(matches!(
            table.feed(&mut state, sym("dead_circumflex")),
            ComposeFeed::Pending { .. }
        ));
        assert_eq!(table.feed(&mut state, sym("Shift_L")), ComposeFeed::Nothing);
        assert!(state.composing);
        assert_eq!(
            table.feed(&mut state, sym("e")),
            ComposeFeed::Composed {
                string: "ê".into()
            }
        );
    }
}
