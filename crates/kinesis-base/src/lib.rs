//! `kinesis.db`, in Turso Database: the Lua, the settings, and what the tools
//! declare without Lua.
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

pub type Resultat<T> = Result<T, Erreur>;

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
    "CREATE TABLE declaration (\
         rang INTEGER PRIMARY KEY AUTOINCREMENT, \
         espece TEXT NOT NULL, \
         nom TEXT NOT NULL, \
         valeur TEXT, \
         UNIQUE (espece, nom))",
    "CREATE TABLE changement (\
         rang INTEGER PRIMARY KEY AUTOINCREMENT, \
         lot INTEGER NOT NULL, \
         instant INTEGER NOT NULL, \
         qui INTEGER NOT NULL, \
         motif TEXT NOT NULL, \
         espece TEXT NOT NULL, \
         nom TEXT NOT NULL, \
         ancienne TEXT, \
         nouvelle TEXT)",
    "INSERT INTO changement (lot, instant, qui, motif, espece, nom, ancienne, nouvelle) \
         SELECT lot, instant, qui, '', 'setting', cle, ancienne, nouvelle \
         FROM historique ORDER BY rang",
    "DROP TABLE historique",
];

/// The kind of what the `reglage` table keeps: a setting, by its path. The
/// others are in `declaration`.
pub const REGLAGE: &str = "setting";

/// How many batches of changes are kept.
const LOTS: i64 = 1000;

/// One thing the database keeps, or no longer keeps: its kind, its name in
/// this kind, and its value as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub espece: String,
    pub nom: String,
    /// None, the database has nothing to say of it.
    pub valeur: Option<String>,
}

/// What a batch changed: from what, to what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ligne {
    pub espece: String,
    pub nom: String,
    pub ancienne: Option<String>,
    pub nouvelle: Option<String>,
}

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

    /// Everything the tools declared: the settings, then the rest in the
    /// order it came.
    pub fn declarations(&self) -> Resultat<Vec<Declaration>> {
        let reglages = self.rows()?.into_iter();
        let mut toutes: Vec<_> = reglages
            .map(|(nom, valeur)| Declaration {
                espece: REGLAGE.to_owned(),
                nom,
                valeur: Some(valeur),
            })
            .collect();
        let lignes = self.ask(
            "SELECT espece, nom, valeur FROM declaration \
             WHERE valeur IS NOT NULL ORDER BY rang",
            &[],
        )?;
        toutes.extend(lignes.iter().filter_map(|ligne| {
            Some(Declaration {
                espece: text_at(ligne, 0)?,
                nom: text_at(ligne, 1)?,
                valeur: text_at(ligne, 2),
            })
        }));
        Ok(toutes)
    }

    /// Changes several things at once: all of them, or none. The history
    /// tells who and why. Returns the number of the batch; on return,
    /// everything is on disk.
    pub fn amend(&self, qui: i64, motif: &str, voulues: &[Declaration]) -> Resultat<i64> {
        let mut lot = 0;
        self.with_transaction(|| {
            lot = self.batch_number()?.unwrap_or(0) + 1;
            let instant = now();
            for voulue in voulues {
                let ancienne = self.current(&voulue.espece, &voulue.nom)?;
                self.put(voulue)?;
                self.play(
                    "INSERT INTO changement \
                     (lot, instant, qui, motif, espece, nom, ancienne, nouvelle) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    &[
                        integer(lot),
                        integer(instant),
                        integer(qui),
                        text(motif),
                        text(&voulue.espece),
                        text(&voulue.nom),
                        text_or_null(ancienne.as_deref()),
                        text_or_null(voulue.valeur.as_deref()),
                    ],
                )?;
            }
            self.play(
                "DELETE FROM changement WHERE lot <= ?1",
                &[integer(lot - LOTS)],
            )
        })?;
        Ok(lot)
    }

    /// The last batch, if there is one, and what it changed.
    pub fn latest_batch(&self) -> Resultat<Option<(i64, Vec<Ligne>)>> {
        let Some(lot) = self.batch_number()? else {
            return Ok(None);
        };
        let lignes = self.ask(
            "SELECT espece, nom, ancienne, nouvelle FROM changement \
             WHERE lot = ?1 ORDER BY rang",
            &[integer(lot)],
        )?;
        let lignes = lignes.iter().filter_map(|ligne| {
            Some(Ligne {
                espece: text_at(ligne, 0)?,
                nom: text_at(ligne, 1)?,
                ancienne: text_at(ligne, 2),
                nouvelle: text_at(ligne, 3),
            })
        });
        Ok(Some((lot, lignes.collect())))
    }

    /// Puts back what this batch had changed, and forgets it.
    pub fn undo_batch(&self, lot: i64, lignes: &[Ligne]) -> Resultat<()> {
        self.with_transaction(|| {
            for ligne in lignes.iter().rev() {
                self.put(&Declaration {
                    espece: ligne.espece.clone(),
                    nom: ligne.nom.clone(),
                    valeur: ligne.ancienne.clone(),
                })?;
            }
            self.play("DELETE FROM changement WHERE lot = ?1", &[integer(lot)])
        })
    }

    fn batch_number(&self) -> Resultat<Option<i64>> {
        let lignes = self.ask("SELECT MAX(lot) FROM changement", &[])?;
        Ok(lignes
            .first()
            .and_then(|ligne| ligne.first())
            .and_then(|valeur| valeur.to_string().parse().ok()))
    }

    fn current(&self, espece: &str, nom: &str) -> Resultat<Option<String>> {
        if espece == REGLAGE {
            return self.read(nom);
        }
        let lignes = self.ask(
            "SELECT valeur FROM declaration WHERE espece = ?1 AND nom = ?2",
            &[text(espece), text(nom)],
        )?;
        Ok(lignes.first().and_then(|ligne| text_at(ligne, 0)))
    }

    /// Writes this, or forgets it. A forgotten declaration keeps its rank:
    /// an undo gives it back its place among the others.
    fn put(&self, voulue: &Declaration) -> Resultat<()> {
        let Declaration {
            espece,
            nom,
            valeur,
        } = voulue;
        match valeur {
            None if espece == REGLAGE => {
                self.play("DELETE FROM reglage WHERE cle = ?1", &[text(nom)])
            }
            None => self.play(
                "UPDATE declaration SET valeur = NULL WHERE espece = ?1 AND nom = ?2",
                &[text(espece), text(nom)],
            ),
            Some(valeur) if espece == REGLAGE => self.play(
                "INSERT INTO reglage (cle, valeur) VALUES (?1, ?2) \
                 ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                &[text(nom), text(valeur)],
            ),
            Some(valeur) => self.play(
                "INSERT INTO declaration (espece, nom, valeur) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (espece, nom) DO UPDATE SET valeur = excluded.valeur",
                &[text(espece), text(nom), text(valeur)],
            ),
        }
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
        let instant = now();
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
            motif: text_at(fiche, 1).unwrap_or_default(),
            dossier: text_at(fiche, 2).unwrap_or_default(),
            entree: text_at(fiche, 3).unwrap_or_default(),
            sources: sources
                .iter()
                .filter_map(|ligne| Some((text_at(ligne, 0)?, text_at(ligne, 1)?)))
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

/// In seconds since 1970.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duree| duree.as_secs() as i64)
}

fn text_at(ligne: &[Value], rang: usize) -> Option<String> {
    ligne.get(rang)?.to_text().map(str::to_owned)
}

fn text_or_null(texte: Option<&str>) -> Value {
    texte.map_or(Value::Null, text)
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
