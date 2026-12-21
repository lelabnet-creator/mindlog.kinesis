//! Un scénario : une suite d'actions, une par ligne.
//!
//! ```text
//! # deux fenêtres côte à côte
//! ouvrir a
//! ouvrir b
//! faire hl.dsp.focus({ direction = "left" })
//! regler hl.config({ general = { gaps_in = 0 } })
//! fermer a
//! ```

use anyhow::{Context, Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Ouvre une fenêtre d'essai de ce nom.
    Ouvrir(String),
    /// Ouvre une fenêtre qui garde sa taille, quoi qu'on lui propose.
    OuvrirFixe(String),
    /// Ferme cette fenêtre d'essai.
    Fermer(String),
    /// Exécute une commande de l'API `hl.dsp`.
    Faire(String),
    /// Exécute du Lua de configuration.
    Regler(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    /// Chaque action, avec la ligne qui l'a écrite.
    pub actions: Vec<(String, Action)>,
}

impl Scenario {
    pub fn lire(texte: &str) -> Result<Self> {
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
    fn lit_les_actions_et_saute_les_commentaires() {
        let scenario = Scenario::lire("# note\n\n ouvrir a\nfaire hl.dsp.window.close()\n");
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
    fn dit_quelle_ligne_est_fausse() {
        let erreur = Scenario::lire("ouvrir a\ndanser b").unwrap_err();
        assert!(erreur.to_string().contains("ligne 2"));
        assert!(Scenario::lire("ouvrir").is_err());
    }
}
