//! The settings that tools write, in Turso Database.
//!
//! A single process opens the database: the compositor. The others go through
//! it. Within that process, each thread takes its own [`Base::access`].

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

/// The schema steps, in order. One is never modified: steps are only added.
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
    "CREATE TABLE favori (\
         nom TEXT PRIMARY KEY NOT NULL, \
         numero INTEGER NOT NULL, \
         colonne INTEGER NOT NULL, \
         ligne INTEGER NOT NULL, \
         zoom REAL NOT NULL)",
    "CREATE TABLE session (cle TEXT PRIMARY KEY NOT NULL, valeur TEXT NOT NULL)",
];

/// A favorite of place: a name, its screen, its cell and the lens.
#[derive(Debug, Clone, PartialEq)]
pub struct Favori {
    pub nom: String,
    pub numero: u32,
    pub colonne: i32,
    pub ligne: i32,
    pub zoom: f64,
}

/// An access to the settings database.
pub struct Base {
    base: Arc<Database>,
    connexion: Arc<Connection>,
    /// Only one thread writes at a time. Turso makes the others wait with no
    /// ordering: under load, one of them could never get through.
    tour: Arc<Mutex<()>>,
}

impl Base {
    /// Opens the database, creates it as needed and brings its schema up to date.
    pub fn open(fichier: &Path) -> Resultat<Self> {
        Self::open_with(fichier, SCHEMA)
    }

    /// Like [`Self::open`], with a different schema. Reserved for tests.
    #[doc(hidden)]
    pub fn open_with(fichier: &Path, schema: &[&str]) -> Resultat<Self> {
        let fichier = fichier.to_str().ok_or(Erreur::Chemin)?;
        let base = Database::open(
            Database::io_for_path(fichier)?,
            fichier,
            OpenOptions::new(Arc::new(SqliteDialect)),
        )?;
        let acces = Self::connect(base, Arc::default())?;
        acces.migrate(schema)?;
        Ok(acces)
    }

    /// A second access to the same database, for another thread.
    pub fn access(&self) -> Resultat<Self> {
        Self::connect(self.base.clone(), self.tour.clone())
    }

    fn connect(base: Arc<Database>, tour: Arc<Mutex<()>>) -> Resultat<Self> {
        let connexion = base.connect()?;
        connexion.set_busy_timeout(Duration::from_secs(5));
        // Otherwise Turso drops a file in /tmp, where a power cut would leave it.
        connexion.execute("PRAGMA temp_store = MEMORY")?;
        // A committed setting is on disk, even if the power goes out.
        connexion.execute("PRAGMA synchronous = FULL")?;
        Ok(Self {
            base,
            connexion,
            tour,
        })
    }

    fn migrate(&self, schema: &[&str]) -> Resultat<()> {
        let version = self.schema_version()?;
        if version > schema.len() {
            return Err(Erreur::TropRecente {
                base: version,
                connu: schema.len(),
            });
        }
        for (rang, etape) in schema.iter().enumerate().skip(version) {
            self.with_transaction(|| {
                self.connexion.execute(etape)?;
                self.connexion
                    .execute(format!("PRAGMA user_version = {}", rang + 1))?;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The schema step the database has reached.
    pub fn schema_version(&self) -> Resultat<usize> {
        let lignes = self
            .connexion
            .prepare("PRAGMA user_version")?
            .run_collect_rows()?;
        let version = lignes.first().and_then(|ligne| ligne.first());
        Ok(version
            .and_then(|valeur| valeur.to_string().parse().ok())
            .unwrap_or(0))
    }

    /// The value of one setting.
    pub fn read(&self, cle: &str) -> Resultat<Option<String>> {
        let mut requete = self
            .connexion
            .prepare("SELECT valeur FROM reglage WHERE cle = ?1")?;
        bind(&mut requete, &[cle])?;
        let lignes = requete.run_collect_rows()?;
        let valeur = lignes.first().and_then(|ligne| ligne.first());
        Ok(valeur.and_then(Value::to_text).map(str::to_owned))
    }

    /// Every row, in database order.
    pub fn rows(&self) -> Resultat<Vec<(String, String)>> {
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

    /// Writes settings: all of them, or none. On return, they are on disk.
    pub fn write(&self, reglages: &[(&str, &str)]) -> Resultat<()> {
        self.with_transaction(|| {
            for (cle, valeur) in reglages {
                let mut requete = self.connexion.prepare(
                    "INSERT INTO reglage (cle, valeur) VALUES (?1, ?2) \
                     ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                )?;
                bind(&mut requete, &[cle, valeur])?;
                requete.run_ignore_rows()?;
            }
            Ok(())
        })
    }

    /// Writes one batch of history: who, when, old and new value.
    /// Returns its batch number.
    pub fn write_history(
        &self,
        qui: i64,
        entrees: &[(String, Option<String>, String)],
    ) -> Resultat<i64> {
        let instant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0i64, |duree| duree.as_secs() as i64);
        let mut lot = None;
        self.with_transaction(|| {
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

    /// The last written batch, if any.
    pub fn latest_batch(&self) -> Resultat<Option<i64>> {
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

    /// The rows of the batch, from last to first: in that order, they undo
    /// one another.
    pub fn batch_rows(&self, lot: i64) -> Resultat<Vec<(String, Option<String>, String)>> {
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

    /// Forgets a batch: it has just been undone.
    pub fn forget_batch(&self, lot: i64) -> Resultat<()> {
        self.with_transaction(|| {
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

    /// What the last session left under this name.
    pub fn read_session(&self, cle: &str) -> Resultat<Option<String>> {
        let mut requete = self
            .connexion
            .prepare("SELECT valeur FROM session WHERE cle = ?1")?;
        bind(&mut requete, &[cle])?;
        let lignes = requete.run_collect_rows()?;
        let valeur = lignes.first().and_then(|ligne| ligne.first());
        Ok(valeur.and_then(Value::to_text).map(str::to_owned))
    }

    /// Keeps this of the session. On return, it is on disk.
    pub fn write_session(&self, cle: &str, valeur: &str) -> Resultat<()> {
        self.with_transaction(|| {
            let mut requete = self.connexion.prepare(
                "INSERT INTO session (cle, valeur) VALUES (?1, ?2) \
                 ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
            )?;
            bind(&mut requete, &[cle, valeur])?;
            requete.run_ignore_rows()?;
            Ok(())
        })
    }

    /// Forgets this of the session.
    pub fn forget_session_key(&self, cle: &str) -> Resultat<()> {
        self.with_transaction(|| {
            let mut requete = self
                .connexion
                .prepare("DELETE FROM session WHERE cle = ?1")?;
            bind(&mut requete, &[cle])?;
            requete.run_ignore_rows()?;
            Ok(())
        })
    }

    /// Forgets the whole session.
    pub fn forget_session(&self) -> Resultat<()> {
        self.with_transaction(|| {
            self.connexion.execute("DELETE FROM session")?;
            Ok(())
        })
    }

    /// Replaces the favorites by these: all of them, or none.
    pub fn write_favorites(&self, favoris: &[Favori]) -> Resultat<()> {
        self.with_transaction(|| {
            self.connexion.execute("DELETE FROM favori")?;
            for favori in favoris {
                let mut requete = self.connexion.prepare(
                    "INSERT INTO favori (nom, numero, colonne, ligne, zoom) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )?;
                let entier = |valeur: i64| Value::Numeric(Numeric::Integer(valeur));
                let valeurs = [
                    Value::build_text(favori.nom.clone()),
                    entier(favori.numero.into()),
                    entier(favori.colonne.into()),
                    entier(favori.ligne.into()),
                    Value::from_f64(favori.zoom),
                ];
                for (rang, valeur) in (1..).zip(valeurs) {
                    if let Some(rang) = NonZero::new(rang) {
                        requete.bind_at(rang, valeur)?;
                    }
                }
                requete.run_ignore_rows()?;
            }
            Ok(())
        })
    }

    /// The favorites, by name.
    pub fn favorites(&self) -> Resultat<Vec<Favori>> {
        let lignes = self
            .connexion
            .prepare("SELECT nom, numero, colonne, ligne, zoom FROM favori ORDER BY nom")?
            .run_collect_rows()?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| {
                Some(Favori {
                    nom: ligne.first()?.to_text()?.to_owned(),
                    numero: ligne.get(1)?.to_string().parse().ok()?,
                    colonne: ligne.get(2)?.to_string().parse().ok()?,
                    ligne: ligne.get(3)?.to_string().parse().ok()?,
                    zoom: ligne.get(4)?.to_string().parse().ok()?,
                })
            })
            .collect())
    }

    /// Writes the whole database as text: one `key = value` line per
    /// setting, in database order. Empty lines and `#` comments are
    /// skipped on import.
    pub fn to_text(&self) -> Resultat<String> {
        let mut texte = String::new();
        for (cle, valeur) in self.rows()? {
            texte.push_str(&format!("{cle} = {valeur}\n"));
        }
        Ok(texte)
    }

    /// Loads back a text written by [`Self::to_text`]: each line replaces its
    /// key, all within a transaction. Unknown keys are created.
    pub fn from_text(&self, texte: &str) -> Resultat<()> {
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
        self.write(&references)
    }

    /// Checks the database. Returns the defects found.
    pub fn check(&self) -> Resultat<Vec<String>> {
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

    /// Runs all the work inside a transaction.
    fn with_transaction(&self, travail: impl FnOnce() -> Resultat<()>) -> Resultat<()> {
        // A thread that panicked left nothing behind that Turso has not rolled back.
        let _tour = self.tour.lock().unwrap_or_else(PoisonError::into_inner);
        // Take the lock right away: waiting for one's turn is fine here, not
        // in the middle of a transaction already started in read.
        self.connexion.execute("BEGIN IMMEDIATE")?;
        let resultat = travail().and_then(|()| Ok(self.connexion.execute("COMMIT")?));
        if resultat.is_err() {
            // The useful error is the first one.
            let _ = self.connexion.execute("ROLLBACK");
        }
        resultat
    }
}

fn bind(requete: &mut Statement, valeurs: &[&str]) -> Resultat<()> {
    for (rang, valeur) in (1..).zip(valeurs) {
        if let Some(rang) = NonZero::new(rang) {
            requete.bind_at(rang, Value::build_text((*valeur).to_owned()))?;
        }
    }
    Ok(())
}
