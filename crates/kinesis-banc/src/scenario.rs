//! A scenario: a sequence of actions, one per line.
//!
//! ```text
//! # two windows side by side
//! ouvrir a
//! ouvrir b
//! faire hl.dsp.focus({ direction = "left" })
//! regler hl.config({ general = { gaps_in = 0 } })
//! fermer a
//! ```

use anyhow::{Context, Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Opens a test window of this name.
    Ouvrir(String),
    /// Opens a window that keeps its size, whatever it is offered.
    OuvrirFixe(String),
    /// Closes this test window.
    Fermer(String),
    /// Runs a command of the `hl.dsp` API.
    Faire(String),
    /// Runs configuration Lua.
    Regler(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    /// Each action, with the line that wrote it.
    pub actions: Vec<(String, Action)>,
}

impl Scenario {
    pub fn parse(texte: &str) -> Result<Self> {
        let mut actions = Vec::new();
        for (rang, ligne) in texte.lines().enumerate() {
            let ligne = ligne.trim();
            if ligne.is_empty() || ligne.starts_with('#') {
                continue;
            }
            let (verbe, reste) = ligne
                .split_once(' ')
                .with_context(|| format!("ligne {} : il manque un argument", rang + 1))?;
            let reste = reste.trim().to_owned();
            let action = match verbe {
                "ouvrir" => Action::Ouvrir(reste),
                "ouvrir-fixe" => Action::OuvrirFixe(reste),
                "fermer" => Action::Fermer(reste),
                "faire" => Action::Faire(reste),
                "regler" => Action::Regler(reste),
                _ => bail!("ligne {} : action inconnue « {verbe} »", rang + 1),
            };
            actions.push((ligne.to_owned(), action));
        }
        Ok(Self { actions })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_actions_and_skips_comments() {
        let scenario = Scenario::parse("# note\n\n ouvrir a\nfaire hl.dsp.window.close()\n");
        let actions: Vec<_> = scenario.unwrap().actions.into_iter().map(|a| a.1).collect();
        assert_eq!(
            actions,
            [
                Action::Ouvrir("a".into()),
                Action::Faire("hl.dsp.window.close()".into())
            ]
        );
    }

    #[test]
    fn reports_the_bad_line() {
        let erreur = Scenario::parse("ouvrir a\ndanser b").unwrap_err();
        assert!(erreur.to_string().contains("ligne 2"));
        assert!(Scenario::parse("ouvrir").is_err());
    }
}
