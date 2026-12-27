//! The settings that tools write, in Turso Database.
//!
//! A single process opens the database: the compositor. The others go through
//! it. Within that process, each thread takes its own [`Base::access`].

use std::collections::BTreeMap;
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
    "CREATE TABLE injection (\
         lot INTEGER PRIMARY KEY AUTOINCREMENT, \
         domaine TEXT NOT NULL, \
         instant INTEGER NOT NULL, \
         motif TEXT NOT NULL, \
         dossier TEXT NOT NULL, \
         entree TEXT NOT NULL)",
    "CREATE TABLE source (\
         lot INTEGER NOT NULL, \
         nom TEXT NOT NULL, \
         texte TEXT NOT NULL, \
         PRIMARY KEY (lot, nom))",
];

/// How many injections of a domain are kept: beyond it, the oldest leave.
const INJECTIONS: i64 = 50;

/// The Lua of a domain, as it was injected at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Injection {
    pub lot: i64,
    /// In seconds since 1970.
    pub instant: i64,
    pub motif: String,
    /// The folder it came from: what it names by a relative path is there.
    pub dossier: String,
    /// The source that runs first; the others are called by it.
    pub entree: String,
    /// The text of each source, by its path in the folder.
    pub sources: BTreeMap<String, String>,
}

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

    /// Keeps this Lua as the one of the domain, and forgets these settings:
    /// it says otherwise since then. All of it, or nothing.
    pub fn inject(
        &self,
        domaine: &str,
        motif: &str,
        (dossier, entree, sources): (&str, &str, &BTreeMap<String, String>),
        perimes: &[String],
    ) -> Resultat<()> {
        let instant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0i64, |duree| duree.as_secs() as i64);
        self.with_transaction(|| {
            self.play(
                "INSERT INTO injection (domaine, instant, motif, dossier, entree) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                &[
                    text(domaine),
                    integer(instant),
                    text(motif),
                    text(dossier),
                    text(entree),
                ],
            )?;
            let lot = self
                .latest_injections(domaine, 1)?
                .pop()
                .ok_or_else(|| Erreur::Interne("aucune injection écrite".to_owned()))?;
            for (nom, texte) in sources {
                self.play(
                    "INSERT INTO source (lot, nom, texte) VALUES (?1, ?2, ?3)",
                    &[integer(lot), text(nom), text(texte)],
                )?;
            }
            for cle in perimes {
                self.play("DELETE FROM reglage WHERE cle = ?1", &[text(cle)])?;
            }
            let gardees = self.latest_injections(domaine, INJECTIONS)?;
            if let Some(&plus_ancienne) = gardees.last() {
                self.play(
                    "DELETE FROM source WHERE lot IN \
                     (SELECT lot FROM injection WHERE domaine = ?1 AND lot < ?2)",
                    &[text(domaine), integer(plus_ancienne)],
                )?;
                self.play(
                    "DELETE FROM injection WHERE domaine = ?1 AND lot < ?2",
                    &[text(domaine), integer(plus_ancienne)],
                )?;
            }
            Ok(())
        })
    }

    /// The Lua of the domain; `avant` goes back that many injections.
    pub fn injection(&self, domaine: &str, avant: usize) -> Resultat<Option<Injection>> {
        let lots = self.latest_injections(domaine, avant as i64 + 1)?;
        let Some(&lot) = lots.get(avant) else {
            return Ok(None);
        };
        let fiche = self.ask(
            "SELECT instant, motif, dossier, entree FROM injection WHERE lot = ?1",
            &[integer(lot)],
        )?;
        let texte = |ligne: &[Value], rang: usize| {
            ligne.get(rang).and_then(Value::to_text).map(str::to_owned)
        };
        let Some(fiche) = fiche.first() else {
            return Ok(None);
        };
        let sources = self.ask(
            "SELECT nom, texte FROM source WHERE lot = ?1",
            &[integer(lot)],
        )?;
        Ok(Some(Injection {
            lot,
            instant: fiche
                .first()
                .and_then(|instant| instant.to_string().parse().ok())
                .unwrap_or(0),
            motif: texte(fiche, 1).unwrap_or_default(),
            dossier: texte(fiche, 2).unwrap_or_default(),
            entree: texte(fiche, 3).unwrap_or_default(),
            sources: sources
                .iter()
                .filter_map(|ligne| Some((texte(ligne, 0)?, texte(ligne, 1)?)))
                .collect(),
        }))
    }

    /// Forgets the last injection of the domain: the one before is back.
    pub fn undo_injection(&self, domaine: &str) -> Resultat<()> {
        self.with_transaction(|| {
            if let Some(lot) = self.latest_injections(domaine, 1)?.pop() {
                self.play("DELETE FROM source WHERE lot = ?1", &[integer(lot)])?;
                self.play("DELETE FROM injection WHERE lot = ?1", &[integer(lot)])?;
            }
            Ok(())
        })
    }

    /// The numbers of its last injections, the most recent first.
    fn latest_injections(&self, domaine: &str, nombre: i64) -> Resultat<Vec<i64>> {
        let lignes = self.ask(
            "SELECT lot FROM injection WHERE domaine = ?1 ORDER BY lot DESC LIMIT ?2",
            &[text(domaine), integer(nombre)],
        )?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| ligne.first()?.to_string().parse().ok())
            .collect())
    }

    /// The rows this request gives.
    fn ask(&self, requete: &str, valeurs: &[Value]) -> Resultat<Vec<Vec<Value>>> {
        let mut requete = self.connexion.prepare(requete)?;
        bind_values(&mut requete, valeurs)?;
        Ok(requete.run_collect_rows()?)
    }

    /// Plays this request, which gives nothing.
    fn play(&self, requete: &str, valeurs: &[Value]) -> Resultat<()> {
        let mut requete = self.connexion.prepare(requete)?;
        bind_values(&mut requete, valeurs)?;
        Ok(requete.run_ignore_rows()?)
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

fn text(texte: &str) -> Value {
    Value::build_text(texte.to_owned())
}

fn integer(entier: i64) -> Value {
    Value::Numeric(Numeric::Integer(entier))
}

fn bind(requete: &mut Statement, valeurs: &[&str]) -> Resultat<()> {
    let valeurs: Vec<_> = valeurs.iter().map(|valeur| text(valeur)).collect();
    bind_values(requete, &valeurs)
}

fn bind_values(requete: &mut Statement, valeurs: &[Value]) -> Resultat<()> {
    for (rang, valeur) in (1..).zip(valeurs) {
        if let Some(rang) = NonZero::new(rang) {
            requete.bind_at(rang, valeur.clone())?;
        }
    }
    Ok(())
}
