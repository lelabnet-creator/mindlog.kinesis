//! Les réglages que les outils écrivent, dans Turso Database.
//!
//! Un seul processus ouvre la base : le compositeur. Les autres passent par
//! lui. Dans ce processus, chaque fil prend son propre [`Base::acces`].

use std::num::NonZero;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use turso_core::{
    Connection, Database, LimboError, Numeric, OpenOptions, SqliteDialect, Statement, Value,
};

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("base de réglages : {0}")]
    Turso(#[from] LimboError),
    #[error("chemin de la base illisible")]
    Chemin,
    #[error("la base vient d'un Kinesis plus récent (schéma {base}, connu {connu})")]
    TropRecente { base: usize, connu: usize },
    #[error("{0}")]
    Interne(String),
}

type Resultat<T> = Result<T, Erreur>;

/// Les étapes du schéma, dans l'ordre. On n'en modifie jamais une : on ajoute.
const SCHEMA: &[&str] = &[
    "CREATE TABLE reglage (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)",
    "CREATE TABLE historique (\
         rang INTEGER PRIMARY KEY AUTOINCREMENT, \
         lot INTEGER NOT NULL, \
         instant INTEGER NOT NULL, \
         qui INTEGER NOT NULL, \
         cle TEXT NOT NULL, \
         ancienne TEXT, \
         nouvelle TEXT NOT NULL)",
];

/// Un accès à la base de réglages.
pub struct Base {
    base: Arc<Database>,
    connexion: Arc<Connection>,
    /// Un seul fil écrit à la fois. Turso fait patienter les autres sans ordre :
    /// sous la charge, l'un d'eux pouvait ne jamais passer.
    tour: Arc<Mutex<()>>,
}

impl Base {
    /// Ouvre la base, la crée au besoin et met son schéma à jour.
    pub fn ouvrir(fichier: &Path) -> Resultat<Self> {
        Self::ouvrir_avec(fichier, SCHEMA)
    }

    /// Comme [`Self::ouvrir`], avec un autre schéma. Réservé aux essais.
    #[doc(hidden)]
    pub fn ouvrir_avec(fichier: &Path, schema: &[&str]) -> Resultat<Self> {
        let fichier = fichier.to_str().ok_or(Erreur::Chemin)?;
        let base = Database::open(
            Database::io_for_path(fichier)?,
            fichier,
            OpenOptions::new(Arc::new(SqliteDialect)),
        )?;
        let acces = Self::relier(base, Arc::default())?;
        acces.migrer(schema)?;
        Ok(acces)
    }

    /// Un second accès à la même base, pour un autre fil.
    pub fn acces(&self) -> Resultat<Self> {
        Self::relier(self.base.clone(), self.tour.clone())
    }

    fn relier(base: Arc<Database>, tour: Arc<Mutex<()>>) -> Resultat<Self> {
        let connexion = base.connect()?;
        connexion.set_busy_timeout(Duration::from_secs(5));
        // Sinon Turso pose un fichier dans /tmp, qu'une coupure y laisserait.
        connexion.execute("PRAGMA temp_store = MEMORY")?;
        // Un réglage validé est sur le disque, même si le courant saute.
        connexion.execute("PRAGMA synchronous = FULL")?;
        Ok(Self {
            base,
            connexion,
            tour,
        })
    }

    fn migrer(&self, schema: &[&str]) -> Resultat<()> {
        let version = self.version()?;
        if version > schema.len() {
            return Err(Erreur::TropRecente {
                base: version,
                connu: schema.len(),
            });
        }
        for (rang, etape) in schema.iter().enumerate().skip(version) {
            self.ensemble(|| {
                self.connexion.execute(etape)?;
                self.connexion
                    .execute(format!("PRAGMA user_version = {}", rang + 1))?;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// L'étape du schéma où en est la base.
    pub fn version(&self) -> Resultat<usize> {
        let lignes = self
            .connexion
            .prepare("PRAGMA user_version")?
            .run_collect_rows()?;
        let version = lignes.first().and_then(|ligne| ligne.first());
        Ok(version
            .and_then(|valeur| valeur.to_string().parse().ok())
            .unwrap_or(0))
    }

    /// La valeur d'un réglage.
    pub fn lire(&self, cle: &str) -> Resultat<Option<String>> {
        let mut requete = self
            .connexion
            .prepare("SELECT valeur FROM reglage WHERE cle = ?1")?;
        lier(&mut requete, &[cle])?;
        let lignes = requete.run_collect_rows()?;
        let valeur = lignes.first().and_then(|ligne| ligne.first());
        Ok(valeur.and_then(Value::to_text).map(str::to_owned))
    }

    /// Toutes les lignes, dans l'ordre de la base.
    pub fn lignes(&self) -> Resultat<Vec<(String, String)>> {
        let mut requete = self.connexion.prepare("SELECT cle, valeur FROM reglage")?;
        let lignes = requete.run_collect_rows()?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| {
                Some((
                    ligne.first()?.to_text()?.to_owned(),
                    ligne.get(1)?.to_text()?.to_owned(),
                ))
            })
            .collect())
    }

    /// Écrit des réglages : tous, ou aucun. Au retour, ils sont sur le disque.
    pub fn ecrire(&self, reglages: &[(&str, &str)]) -> Resultat<()> {
        self.ensemble(|| {
            for (cle, valeur) in reglages {
                let mut requete = self.connexion.prepare(
                    "INSERT INTO reglage (cle, valeur) VALUES (?1, ?2) \
                     ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                )?;
                lier(&mut requete, &[cle, valeur])?;
                requete.run_ignore_rows()?;
            }
            Ok(())
        })
    }

    /// Écrit un lot de l'historique : qui, quand, ancienne et nouvelle valeur.
    /// Rend son numéro de lot.
    pub fn ecrire_historique(
        &self,
        qui: i64,
        entrees: &[(String, Option<String>, String)],
    ) -> Resultat<i64> {
        let instant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0i64, |duree| duree.as_secs() as i64);
        let mut lot = None;
        self.ensemble(|| {
            let deja = self
                .connexion
                .prepare("SELECT COALESCE(MAX(lot), 0) FROM historique")?
                .run_collect_rows()?;
            let suivant = deja
                .first()
                .and_then(|ligne| ligne.first())
                .and_then(|valeur| valeur.to_string().parse::<i64>().ok())
                .unwrap_or(0)
                + 1;
            for (cle, ancienne, nouvelle) in entrees {
                let mut requete = self.connexion.prepare(
                    "INSERT INTO historique (lot, instant, qui, cle, ancienne, nouvelle) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?;
                requete.bind_at(
                    NonZero::new(1).unwrap(),
                    Value::Numeric(Numeric::Integer(suivant)),
                )?;
                requete.bind_at(
                    NonZero::new(2).unwrap(),
                    Value::Numeric(Numeric::Integer(instant)),
                )?;
                requete.bind_at(
                    NonZero::new(3).unwrap(),
                    Value::Numeric(Numeric::Integer(qui)),
                )?;
                requete.bind_at(NonZero::new(4).unwrap(), Value::build_text(cle.clone()))?;
                match ancienne {
                    Some(ancienne) => requete.bind_at(
                        NonZero::new(5).unwrap(),
                        Value::build_text(ancienne.clone()),
                    )?,
                    None => requete.bind_at(NonZero::new(5).unwrap(), Value::Null)?,
                }
                requete.bind_at(
                    NonZero::new(6).unwrap(),
                    Value::build_text(nouvelle.clone()),
                )?;
                requete.run_ignore_rows()?;
            }
            lot = Some(suivant);
            Ok(())
        })?;
        lot.ok_or_else(|| Erreur::Interne("aucun lot écrit".to_owned()))
    }

    /// Le dernier lot écrit, s'il y en a un.
    pub fn dernier_lot(&self) -> Resultat<Option<i64>> {
        let lignes = self
            .connexion
            .prepare("SELECT MAX(lot) FROM historique")?
            .run_collect_rows()?;
        Ok(lignes
            .first()
            .and_then(|ligne| ligne.first())
            .and_then(|valeur| valeur.to_string().parse::<i64>().ok())
            .filter(|lot| *lot > 0))
    }

    /// Les lignes du lot, de la dernière à la première : dans cet ordre, elles
    /// s'annulent.
    pub fn lignes_du_lot(&self, lot: i64) -> Resultat<Vec<(String, Option<String>, String)>> {
        let mut requete = self.connexion.prepare(
            "SELECT cle, ancienne, nouvelle FROM historique \
             WHERE lot = ?1 ORDER BY rang DESC",
        )?;
        requete.bind_at(
            NonZero::new(1).unwrap(),
            Value::Numeric(Numeric::Integer(lot)),
        )?;
        let lignes = requete.run_collect_rows()?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| {
                Some((
                    ligne.first()?.to_text()?.to_owned(),
                    ligne.get(1).and_then(Value::to_text).map(str::to_owned),
                    ligne.get(2)?.to_text()?.to_owned(),
                ))
            })
            .collect())
    }

    /// Oublie un lot : il vient d'être annulé.
    pub fn oublier_lot(&self, lot: i64) -> Resultat<()> {
        self.ensemble(|| {
            let mut requete = self
                .connexion
                .prepare("DELETE FROM historique WHERE lot = ?1")?;
            requete.bind_at(
                NonZero::new(1).unwrap(),
                Value::Numeric(Numeric::Integer(lot)),
            )?;
            requete.run_ignore_rows()?;
            Ok(())
        })
    }

    /// Écrit toute la base en texte : une ligne « cle = valeur », dans
    /// l'ordre de la base. Les lignes vides et les commentaires `#` sont
    /// sautés à l'import.
    pub fn en_texte(&self) -> Resultat<String> {
        let mut texte = String::new();
        for (cle, valeur) in self.lignes()? {
            texte.push_str(&format!("{cle} = {valeur}\n"));
        }
        Ok(texte)
    }

    /// Reprend un texte écrit par [`Self::en_texte`] : chaque ligne remplace
    /// sa clé, tout dans une transaction. Les clés inconnues sont créées.
    pub fn de_texte(&self, texte: &str) -> Resultat<()> {
        let mut reglages = Vec::new();
        for ligne in texte.lines() {
            let ligne = ligne.trim();
            if ligne.is_empty() || ligne.starts_with('#') {
                continue;
            }
            let Some((cle, valeur)) = ligne.split_once('=') else {
                return Err(Erreur::Interne(format!("ligne sans '=' : {ligne}")));
            };
            reglages.push((cle.trim().to_owned(), valeur.trim().to_owned()));
        }
        let references: Vec<_> = reglages
            .iter()
            .map(|(cle, valeur)| (cle.as_str(), valeur.as_str()))
            .collect();
        self.ecrire(&references)
    }

    /// Vérifie la base. Rend les défauts trouvés.
    pub fn controler(&self) -> Resultat<Vec<String>> {
        let lignes = self
            .connexion
            .prepare("PRAGMA integrity_check")?
            .run_collect_rows()?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| ligne.first().map(ToString::to_string))
            .filter(|ligne| ligne != "ok")
            .collect())
    }

    /// Fait tout le travail dans une transaction.
    fn ensemble(&self, travail: impl FnOnce() -> Resultat<()>) -> Resultat<()> {
        // Un fil qui a paniqué n'a rien laissé derrière lui que Turso n'annule.
        let _tour = self.tour.lock().unwrap_or_else(PoisonError::into_inner);
        // Prendre la main d'emblée : attendre son tour est possible ici, pas
        // au milieu d'une transaction commencée en lecture.
        self.connexion.execute("BEGIN IMMEDIATE")?;
        let resultat = travail().and_then(|()| Ok(self.connexion.execute("COMMIT")?));
        if resultat.is_err() {
            // L'erreur utile est la première.
            let _ = self.connexion.execute("ROLLBACK");
        }
        resultat
    }
}

fn lier(requete: &mut Statement, valeurs: &[&str]) -> Resultat<()> {
    for (rang, valeur) in (1..).zip(valeurs) {
        if let Some(rang) = NonZero::new(rang) {
            requete.bind_at(rang, Value::build_text((*valeur).to_owned()))?;
        }
    }
    Ok(())
}
