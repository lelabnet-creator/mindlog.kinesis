//! The favorites of place (DRI-4): a name for what one is looking at, and
//! the way back to it.
//!
//! A favorite keeps the screen as it is — its windows, where each one
//! stands, which one has the keyboard — with its cell on the plan and the
//! level of the lens. Its name becomes the one of the screen: the rest of
//! the desktop then sees an ordinary named workspace, in `hyprctl
//! workspaces`, on the event socket and in `ext-workspace`, and
//! `workspace = "name:…"` goes there. Going there that way moves the view
//! alone; the favorite puts the windows back too.
//!
//! A screen carries one name, hence one favorite: the last one wins. The
//! windows die with the session; the place, the name and the lens are kept
//! in the database of settings, and the screen is there at the next start.

use anyhow::{Context, Result, bail};
use kinesis_core::{Case, Favori as Lieu};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::regles::NOMMES;

/// What a name leads back to.
#[derive(Debug, Clone)]
pub struct Favori {
    pub lieu: Lieu,
    /// The level of the lens, 1.0 when closed.
    pub zoom: f64,
}

/// What is asked of a favorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geste {
    Garder,
    Rappeler,
    Oublier,
}

impl Kinesis {
    /// Does this gesture on the favorite of this name.
    pub fn play_favorite(&mut self, geste: Geste, nom: &str) -> Result<()> {
        match geste {
            Geste::Garder => self.keep_favorite(nom),
            Geste::Rappeler => self.recall_favorite(nom),
            Geste::Oublier => self.forget_favorite(nom),
        }
    }

    fn keep_favorite(&mut self, nom: &str) -> Result<()> {
        let lieu = self.monde.bookmark();
        // The plane without an edge holds them all: there, a favorite is the
        // place one is at.
        let lieu = match self.monde.is_boundless(lieu.numero) {
            true => {
                let numero = self.place_for(nom).context("tous les repères sont pris")?;
                Lieu::bare(numero, lieu.case)
            }
            false => lieu,
        };
        let numero = lieu.numero;
        // The name of another workspace is not up for grabs, unless it is
        // the one of this favorite, which then moves here.
        let ancien = self.favoris.get(nom).map(|favori| favori.lieu.numero);
        let porteur = self.find_screen(&crate::hl::Lieu::Nomme(nom.to_owned()));
        if porteur.is_some_and(|autre| autre != numero && Some(autre) != ancien) {
            bail!("un autre espace de travail porte déjà le nom {nom}");
        }
        if let Some(ancien) = ancien.filter(|ancien| *ancien != numero) {
            self.unname_screen(ancien);
        }
        self.favoris
            .retain(|_, favori| favori.lieu.numero != numero);
        self.noms.insert(numero, nom.to_owned());
        if self.monde.is_boundless(numero) {
            self.set_landmark_here(numero, true);
        }
        let zoom = self.zoom.facteur;
        self.favoris.insert(nom.to_owned(), Favori { lieu, zoom });
        self.write_favorites();
        Ok(())
    }

    /// The place of the plane this favorite takes: its own, or the closest one
    /// nobody chose yet.
    fn place_for(&self, nom: &str) -> Option<u32> {
        let hote = self.monde.active_screen();
        let places = self.monde.places_of(hote)?;
        let sien = self.favoris.get(nom).map(|favori| favori.lieu.numero);
        if let Some(sien) = sien.filter(|n| self.monde.host(*n) == hote) {
            return Some(sien);
        }
        let ici = self.drift_on(hote);
        let loin = |numero: &u32| {
            let la = self.monde.place(*numero).unwrap_or_default();
            (la.x - ici.x).hypot(la.y - ici.y)
        };
        places
            .filter(|n| self.monde.landmark(*n).is_none() && !self.noms.contains_key(n))
            .min_by(|a, b| loin(a).total_cmp(&loin(b)))
    }

    fn recall_favorite(&mut self, nom: &str) -> Result<()> {
        let favori = self.favoris.get(nom).cloned();
        let favori = favori.with_context(|| format!("favori inconnu : {nom}"))?;
        self.cache_special_dit();
        if self.monde.is_boundless(favori.lieu.numero) {
            self.go_to(favori.lieu.numero);
        } else {
            self.monde.recall(&favori.lieu);
        }
        self.set_zoom(favori.zoom);
        Ok(())
    }

    fn forget_favorite(&mut self, nom: &str) -> Result<()> {
        let favori = self.favoris.remove(nom);
        let favori = favori.with_context(|| format!("favori inconnu : {nom}"))?;
        self.unname_screen(favori.lieu.numero);
        if self.monde.landmark(favori.lieu.numero).is_some() {
            self.put_landmark(favori.lieu.numero, None);
        }
        self.write_favorites();
        Ok(())
    }

    /// Takes its name back from a screen. One that only lives by its name
    /// keeps it: it has no number to show instead.
    fn unname_screen(&mut self, numero: u32) {
        if numero < NOMMES {
            self.noms.remove(&numero);
        }
    }

    /// A workspace took another name: its favorite follows. Without a name,
    /// there is no favorite left.
    pub fn rename_favorite(&mut self, numero: u32, nom: &str) {
        let ancien = self.favoris.iter().find(|(_, f)| f.lieu.numero == numero);
        let Some(ancien) = ancien.map(|(ancien, _)| ancien.clone()) else {
            return;
        };
        if let Some(favori) = self.favoris.remove(&ancien)
            && !nom.is_empty()
        {
            self.favoris.insert(nom.to_owned(), favori);
        }
        self.write_favorites();
    }

    /// A workspace took another number: its favorite follows.
    pub fn renumber_favorite(&mut self, numero: u32, voulu: u32) {
        let mut favoris = self.favoris.values_mut();
        if let Some(favori) = favoris.find(|favori| favori.lieu.numero == numero) {
            favori.lieu.numero = voulu;
            self.write_favorites();
        }
    }

    /// Writes them all: they are few, and this way the disk never holds the
    /// name of yesterday.
    fn write_favorites(&self) {
        let Some(base) = &self.base else {
            return;
        };
        let lignes: Vec<_> = self
            .favoris
            .iter()
            .map(|(nom, favori)| kinesis_base::Favori {
                nom: nom.clone(),
                numero: favori.lieu.numero,
                colonne: favori.lieu.case.colonne,
                ligne: favori.lieu.case.ligne,
                zoom: favori.zoom,
            })
            .collect();
        if let Err(erreur) = base.write_favorites(&lignes) {
            warn!("favoris non écrits dans la base : {erreur}");
        }
    }

    /// Takes back the favorites of the sessions before: each one has its
    /// screen again, in its cell, under its name.
    pub fn read_favorites(&mut self) {
        let Some(base) = &self.base else {
            return;
        };
        let lignes = match base.favorites() {
            Ok(lignes) => lignes,
            Err(erreur) => {
                warn!("favoris illisibles : {erreur}");
                return;
            }
        };
        info!("favoris repris : {}", lignes.len());
        for ligne in lignes {
            let case = Case {
                colonne: ligne.colonne,
                ligne: ligne.ligne,
            };
            let lieu = Lieu::bare(ligne.numero, case);
            self.monde.prepare_favorite(&lieu);
            self.noms.insert(ligne.numero, ligne.nom.clone());
            let zoom = ligne.zoom;
            self.favoris.insert(ligne.nom, Favori { lieu, zoom });
        }
    }
}
