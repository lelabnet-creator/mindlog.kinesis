//! La configuration Lua de Kinesis : son chargement, et ce qu'elle demande.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, OsStr, OsString};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use kinesis_config::{Appel, Erreur, Hote, Moteur, Pouvoir, Valeur, au_repos};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use tracing::{info, warn};

use crate::etat::Kinesis;
use crate::reglages::Reglages;

/// Variable d'environnement qui nomme la configuration.
pub const VARIABLE: &str = "KINESIS_CONFIG";

/// La configuration à lire : celle qu'on nomme, ou celle de l'utilisateur.
pub fn fichier() -> Option<PathBuf> {
    if let Some(fichier) = std::env::var_os(VARIABLE) {
        return Some(fichier.into());
    }
    let dossier = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))?;
    Some(dossier.join("kinesis/kinesis.lua"))
}

/// Ce qu'une configuration construit. Rien n'est appliqué avant la fin : une
/// faute laisse l'ancienne en place.
#[derive(Default)]
struct Chargement {
    reglages: Reglages,
}

impl Hote for Chargement {
    fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
        let premier = appel.arguments.first().unwrap_or(&Valeur::Rien);
        match appel.nom.as_str() {
            "kinesis.config" => {
                self.reglages.appliquer(premier)?;
                Ok(Valeur::Rien)
            }
            "kinesis.get_config" => {
                let chemin = premier.texte().ok_or("le nom d'un réglage est attendu")?;
                self.reglages.lire(chemin)
            }
            "print" => {
                info!("{} : {:?}", appel.fichier.display(), appel.arguments);
                Ok(Valeur::Rien)
            }
            // Une action ne fait rien tant qu'on ne la lance pas.
            nom if nom.starts_with("hl.dsp.") => Ok(Valeur::Rien),
            nom => {
                let (fichier, ligne) = (appel.fichier.display(), appel.ligne);
                warn!("{fichier}:{ligne}: {nom} n'est pas encore appliqué");
                Ok(au_repos(nom))
            }
        }
    }
}

/// Ce qui change dans un dossier quand un éditeur enregistre : une écriture
/// finie, ou un nouveau fichier mis à la place de l'ancien.
const CHANGEMENTS: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::ONLYDIR);

/// Prévient quand un fichier de la configuration change. On surveille les
/// dossiers : un éditeur remplace souvent le fichier au lieu de l'écrire.
struct Guet {
    inotify: OwnedFd,
    /// Les noms attendus, pour chaque dossier surveillé.
    noms: HashMap<i32, HashSet<OsString>>,
}

impl Guet {
    fn new() -> Result<Self> {
        let drapeaux = CreateFlags::NONBLOCK | CreateFlags::CLOEXEC;
        Ok(Self {
            inotify: inotify::init(drapeaux)?,
            noms: HashMap::new(),
        })
    }

    /// Surveille ces fichiers, et là où mènent leurs liens.
    fn suivre(&mut self, fichiers: &[PathBuf]) {
        let vrais = fichiers.iter().filter_map(|f| f.canonicalize().ok());
        let tous: Vec<_> = fichiers.iter().cloned().chain(vrais).collect();
        self.noms.clear();
        for fichier in &tous {
            let (Some(dossier), Some(nom)) = (fichier.parent(), fichier.file_name()) else {
                continue;
            };
            // Déjà surveillé, un dossier garde son numéro. Absent, il n'y a
            // rien à surveiller.
            if let Ok(numero) = inotify::add_watch(&self.inotify, dossier, CHANGEMENTS) {
                self.noms.entry(numero).or_default().insert(nom.to_owned());
            }
        }
    }

    /// Vide ce qui est arrivé. Vrai si l'un des fichiers a changé.
    fn change(&self) -> bool {
        let mut tampon = [MaybeUninit::uninit(); 4096];
        let mut evenements = inotify::Reader::new(&self.inotify, &mut tampon);
        let mut change = false;
        while let Ok(evenement) = evenements.next() {
            // File pleine : on ne sait plus, donc on relit.
            change |= evenement.events().contains(ReadFlags::QUEUE_OVERFLOW)
                || self.noms.get(&evenement.wd()).is_some_and(|noms| {
                    let nom = evenement.file_name().map(CStr::to_bytes);
                    nom.is_some_and(|nom| noms.contains(OsStr::from_bytes(nom)))
                });
        }
        change
    }
}

/// Lit la configuration, puis la relit à chaque changement de l'un de ses
/// fichiers.
pub fn surveiller(boucle: &EventLoop<'static, Kinesis>, kinesis: &mut Kinesis) -> Result<()> {
    let Some(fichier) = fichier() else {
        return Ok(());
    };
    let mut guet = Guet::new()?;
    // Avant de lire : une écriture pendant la lecture ne se perd pas.
    guet.suivre(std::slice::from_ref(&fichier));
    if fichier.exists() {
        guet.suivre(&kinesis.configurer_avec(&fichier));
    }
    let source = guet.inotify.try_clone()?;
    boucle
        .handle()
        .insert_source(
            Generic::new(source, Interest::READ, Mode::Level),
            move |_, _, kinesis| {
                if guet.change() && fichier.exists() {
                    guet.suivre(&kinesis.configurer_avec(&fichier));
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

impl Kinesis {
    /// Charge une configuration et l'applique, si elle est sans faute. Rend les
    /// fichiers dont elle dépend.
    fn configurer_avec(&mut self, fichier: &Path) -> Vec<PathBuf> {
        let depart = Instant::now();
        let mut lus = vec![fichier.to_owned()];
        let mut chargement = Chargement::default();
        let charge = Moteur::new(Pouvoir::Entier).and_then(|mut moteur| {
            let charge = moteur.charger(fichier, &mut chargement);
            lus.extend(moteur.fichiers());
            charge.map(|()| moteur)
        });
        match charge {
            Ok(moteur) => {
                self.moteur = Some(moteur);
                self.annoncer(None);
                if chargement.reglages != self.reglages {
                    self.regler(chargement.reglages);
                }
                info!("configuration appliquée en {:?}", depart.elapsed());
            }
            Err(erreur) => {
                // Les derniers réglages valides restent.
                let cause = match &erreur {
                    Erreur::Fichier(_, cause) => format!(" : {cause}"),
                    _ => String::new(),
                };
                warn!("configuration ignorée : {erreur}{cause}");
                self.annoncer(Some(format!("{erreur}{cause}")));
            }
        }
        lus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La configuration livrée dit les réglages d'origine, tous.
    #[test]
    fn la_configuration_livree_reprend_les_reglages_d_origine() {
        struct Livree(Valeur);
        impl Hote for Livree {
            fn appel(&mut self, appel: &Appel) -> Result<Valeur, String> {
                assert_eq!(appel.nom, "kinesis.config");
                self.0 = appel.arguments[0].clone();
                Ok(Valeur::Rien)
            }
        }
        let fichier = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kinesis.lua");
        let mut livree = Livree(Valeur::Rien);
        let mut moteur = Moteur::new(Pouvoir::Entier).unwrap();
        moteur.charger(&fichier, &mut livree).unwrap();

        let mut reglages = Reglages::default();
        reglages.appliquer(&livree.0).unwrap();
        assert_eq!(reglages, Reglages::default());
        let origine = serde_json::to_value(&reglages).unwrap();
        for (groupe, contenu) in origine.as_object().unwrap() {
            for (nom, valeur) in contenu.as_object().unwrap() {
                let dite = livree.0.champ(groupe).and_then(|g| g.champ(nom));
                assert!(dite.is_some() || valeur.is_null(), "{groupe}.{nom} manque");
            }
        }
    }
}
