//! Le protocole de pilotage de Kinesis.
//!
//! Un message JSON par ligne sur un socket Unix : une demande, une réponse.
//! Le compositeur donne le chemin du socket à ses clients par la variable
//! [`VARIABLE`].

#![forbid(unsafe_code)]

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Variable d'environnement qui porte le chemin du socket.
pub const VARIABLE: &str = "KINESIS_SOCKET";

/// Ce qu'on peut demander au compositeur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Demande {
    /// L'état complet : caméra, écran, fenêtres.
    Etat,
    /// Lance un programme dans le compositeur.
    Lancer(Vec<String>),
    /// Mène la vue à un écran virtuel, en glissant.
    Ecran { colonne: i32, ligne: i32 },
    /// Joue un raccourci : touches enfoncées dans l'ordre, puis relâchées.
    /// Les codes sont ceux d'evdev. Réservé aux essais.
    Touches(Vec<u32>),
    /// Enfoncer ou relâcher une touche (code evdev).
    Touche { code: u32, enfoncee: bool },
    /// Mener la souris à ce point de la vue, puis bouger le bouton gauche.
    Souris {
        x: f64,
        y: f64,
        bouton: Option<bool>,
    },
    /// Enfoncer ou relâcher un bouton de la souris (code evdev), sans la bouger.
    Bouton { code: u32, enfonce: bool },
    /// Annule le dernier changement de réglage écrit par un outil.
    Annuler,
    /// Suit la vue : la connexion reste ouverte et l'état y part à chaque
    /// changement de caméra ou d'écran, sans qu'on ait à demander.
    Abonner,
    /// Écrit la base des réglages en texte dans ce fichier.
    Exporter(std::path::PathBuf),
    /// Reprend une base écrite par [`Demande::Exporter`].
    Importer(std::path::PathBuf),
    /// Tourner la molette de tant de crans ; vers le bas si c'est positif.
    Molette(i32),
    /// Capture la prochaine image en PNG, à ce chemin absolu.
    Capture(PathBuf),
    /// Arrête le compositeur.
    Quitter,
}

/// La réponse à une demande.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reponse {
    Fait,
    Etat(Etat),
    Erreur(String),
}

/// L'état du compositeur au moment de la demande.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Etat {
    /// Position de la caméra sur le plan, en pixels logiques.
    pub camera: (f64, f64),
    /// L'écran virtuel visé : (colonne, ligne).
    pub ecran: (i32, i32),
    /// Son numéro.
    pub numero: u32,
    /// Le sous-mode de raccourcis ; vide, aucun.
    pub sous_mode: String,
    /// Vrai pendant un déplacement.
    pub en_mouvement: bool,
    /// Nombre d'images rendues depuis le démarrage.
    pub images: u64,
    /// Pourquoi la dernière configuration a été ignorée, si elle l'a été.
    pub erreur: Option<String>,
    pub fenetres: Vec<Fenetre>,
}

/// Une fenêtre et sa place sur le plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fenetre {
    pub application: String,
    pub titre: String,
    pub position: (i32, i32),
    pub taille: (i32, i32),
    /// Le numéro de son écran ; aucun si elle est épinglée à la vue.
    pub ecran: Option<u32>,
    pub etat: EtatFenetre,
    pub active: bool,
    /// Ses menus ouverts, position puis taille.
    pub menus: Vec<((i32, i32), (i32, i32))>,
}

/// Comment une fenêtre tient sa place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EtatFenetre {
    Rangee,
    Flottante,
    PleinEcran,
    Maximisee,
}

/// Envoie une demande et attend sa réponse.
pub fn demander(socket: &Path, demande: &Demande) -> io::Result<Reponse> {
    patienter(socket, demande, Duration::from_secs(5))
}

/// Comme [`demander`], en laissant ce temps à la réponse.
pub fn patienter(socket: &Path, demande: &Demande, patience: Duration) -> io::Result<Reponse> {
    let mut flux = UnixStream::connect(socket)?;
    flux.set_read_timeout(Some(patience))?;
    let mut ligne = serde_json::to_vec(demande)?;
    ligne.push(b'\n');
    flux.write_all(&ligne)?;
    let mut reponse = String::new();
    BufReader::new(flux).read_line(&mut reponse)?;
    if reponse.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Kinesis a fermé la connexion sans répondre",
        ));
    }
    Ok(serde_json::from_str(&reponse)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_demande_fait_l_aller_retour() {
        for demande in [
            Demande::Etat,
            Demande::Lancer(vec!["kitty".into(), "--hold".into()]),
            Demande::Ecran {
                colonne: -1,
                ligne: 2,
            },
            Demande::Capture("/tmp/a.png".into()),
        ] {
            let texte = serde_json::to_string(&demande).unwrap();
            assert!(!texte.contains('\n'));
            assert_eq!(serde_json::from_str::<Demande>(&texte).unwrap(), demande);
        }
    }
}
