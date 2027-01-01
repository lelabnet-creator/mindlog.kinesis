//! `kinesis.db`, in Turso Database: the Lua, the settings, and what the tools
//! declare without Lua.
//!
//! A single process opens the database: the compositor. The others go through
//! it. Within that process, each thread takes its own [`Base::access`].

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZero;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use turso_core::{
    Connection, Database, LimboError, Numeric, OpenFlags, OpenOptions, SqliteDialect, Statement,
    Value,
};

#[derive(Debug, thiserror::Error)]
pub enum Erreur {
    #[error("base de réglages : {0}")]
    Turso(#[from] LimboError),
    #[error("chemin de la base illisible")]
    Chemin,
    #[error("la base vient d'un Kinesis plus récent (schéma {base}, connu {connu})")]
    TropRecente { base: usize, connu: usize },
    /// Undoing the batch would erase what a later one said of these.
    #[error("changé depuis, à défaire d'abord : {0}")]
    Depasse(String),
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
    "CREATE TABLE domaine (nom TEXT PRIMARY KEY NOT NULL, version INTEGER NOT NULL)",
    "CREATE TABLE valeur (\
         domaine TEXT NOT NULL, \
         nom TEXT NOT NULL, \
         valeur TEXT NOT NULL, \
         PRIMARY KEY (domaine, nom))",
    "ALTER TABLE changement ADD COLUMN domaine TEXT NOT NULL DEFAULT 'kinesis'",
    "ALTER TABLE changement ADD COLUMN programme TEXT NOT NULL DEFAULT ''",
    "CREATE INDEX changement_lot ON changement (lot)",
    // A number never comes back, even that of an undone batch: whoever
    // follows the changes compares them.
    "CREATE TABLE compteur (dernier INTEGER NOT NULL)",
    "INSERT INTO compteur (dernier) SELECT IFNULL(MAX(lot), 0) FROM changement",
    // The batches that come undone by themselves if no one confirms them.
    "CREATE TABLE attente (lot INTEGER PRIMARY KEY NOT NULL)",
];

/// The domain of the compositor itself. The others are those of its clients
/// (QUO-26): a version of their own, and values it keeps without reading them.
pub const COMPOSITEUR: &str = "kinesis";

/// The two kinds of what another domain keeps: a value by its name, and the
/// version of its schema, without a name.
pub const VALEUR: &str = "value";
pub const VERSION: &str = "version";

/// Where the landmarks of the planes without an edge are, among what the
/// session keeps. No table of their own: an older Kinesis would no longer open
/// the database.
pub const REPERES: &str = "reperes";

/// The kind of what the `reglage` table keeps: a setting, by its path. The
/// other kinds of the compositor are in `declaration`.
pub const REGLAGE: &str = "setting";

/// How many times a reading that a writer cuts across starts over.
const RELECTURES: u64 = 20;

/// How many batches of changes are kept for each domain, and every how many
/// the oldest leave.
const LOTS: usize = 1000;
const MENAGE: i64 = 50;

/// One thing the database keeps, or no longer keeps: its domain, its kind,
/// its name in this kind, and its value as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub domaine: String,
    pub espece: String,
    pub nom: String,
    /// None, the database has nothing to say of it.
    pub valeur: Option<String>,
}

/// Who changes something: the program, and its number at that moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Auteur {
    pub pid: i64,
    pub programme: String,
}

/// Several things changed at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    /// Greater than that of any batch before, undone ones included.
    pub numero: i64,
    /// The batch this one takes back, for an undo.
    pub defait: Option<i64>,
    /// In seconds since 1970.
    pub instant: i64,
    pub auteur: Auteur,
    pub motif: String,
    pub lignes: Vec<Ligne>,
}

/// What a batch changed: from what, to what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ligne {
    pub domaine: String,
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

    /// Reads this in an existing database without opening it for good:
    /// nothing is created nor written, whoever owns it, and whoever holds it.
    /// None, its schema is not of today: only [`Self::open`] brings it up to
    /// date.
    ///
    /// Nothing holds back who writes in it meanwhile. A reading they cut
    /// across fails, and never lies (80 000 readings under a writer that
    /// never stops: 0 false, 1 in 200 cut): it starts over.
    pub fn look<T>(fichier: &Path, lire: impl Fn(&Self) -> Resultat<T>) -> Resultat<Option<T>> {
        let mut essais = 0;
        loop {
            let lu = Self::open_read_only(fichier)
                .and_then(|base| base.map(|base| lire(&base)).transpose());
            essais += 1;
            match lu {
                Err(Erreur::Turso(_)) if essais < RELECTURES && fichier.exists() => {
                    std::thread::sleep(Duration::from_millis(essais));
                }
                lu => return lu,
            }
        }
    }

    fn open_read_only(fichier: &Path) -> Resultat<Option<Self>> {
        let fichier = fichier.to_str().ok_or(Erreur::Chemin)?;
        let options = OpenOptions::new(Arc::new(SqliteDialect)).flags(OpenFlags::ReadOnly);
        let base = Database::open(Database::io_for_path(fichier)?, fichier, options)?;
        let acces = Self::connect(base, Arc::default())?;
        let version = acces.schema_version()?;
        if version > SCHEMA.len() {
            return Err(Erreur::TropRecente {
                base: version,
                connu: SCHEMA.len(),
            });
        }
        Ok((version == SCHEMA.len()).then_some(acces))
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

    /// Everything the tools declared to the compositor: the settings, then
    /// the rest in the order it came.
    pub fn declarations(&self) -> Resultat<Vec<Declaration>> {
        let reglages = self.rows()?.into_iter();
        let mut toutes: Vec<_> = reglages
            .map(|(nom, valeur)| Declaration {
                domaine: COMPOSITEUR.to_owned(),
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
                domaine: COMPOSITEUR.to_owned(),
                espece: text_at(ligne, 0)?,
                nom: text_at(ligne, 1)?,
                valeur: text_at(ligne, 2),
            })
        }));
        Ok(toutes)
    }

    /// The domains of the clients, and the version of each.
    pub fn domains(&self) -> Resultat<BTreeMap<String, u32>> {
        let lignes = self.ask("SELECT nom, version FROM domaine", &[])?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| Some((text_at(ligne, 0)?, number_at(ligne, 1)?)))
            .collect())
    }

    /// The version this domain has reached; 0, it was never declared.
    pub fn domain_version(&self, domaine: &str) -> Resultat<u32> {
        let lignes = self.ask(
            "SELECT version FROM domaine WHERE nom = ?1",
            &[text(domaine)],
        )?;
        Ok(lignes
            .first()
            .and_then(|ligne| number_at(ligne, 0))
            .unwrap_or(0))
    }

    /// The version this domain has reached, and everything it keeps.
    pub fn domain(&self, domaine: &str) -> Resultat<(u32, BTreeMap<String, String>)> {
        let version = self.domain_version(domaine)?;
        let lignes = self.ask(
            "SELECT nom, valeur FROM valeur WHERE domaine = ?1",
            &[text(domaine)],
        )?;
        let valeurs = lignes
            .iter()
            .filter_map(|ligne| Some((text_at(ligne, 0)?, text_at(ligne, 1)?)))
            .collect();
        Ok((version, valeurs))
    }

    /// Changes several things at once: all of them, or none. The history
    /// tells who and why. On return, everything is on disk.
    ///
    /// What already was so is not a change: when nothing else was asked, the
    /// batch is empty, and its number is the one of the last.
    pub fn amend(&self, auteur: &Auteur, motif: &str, voulues: &[Declaration]) -> Resultat<Lot> {
        self.write_batch(auteur, motif, voulues, false)
    }

    /// The same, but this batch waits for [`Self::confirm`]: until then,
    /// [`Self::revert`] takes it back whatever happened since, a crash
    /// included.
    pub fn amend_to_confirm(
        &self,
        auteur: &Auteur,
        motif: &str,
        voulues: &[Declaration],
    ) -> Resultat<Lot> {
        self.write_batch(auteur, motif, voulues, true)
    }

    fn write_batch(
        &self,
        auteur: &Auteur,
        motif: &str,
        voulues: &[Declaration],
        attend: bool,
    ) -> Resultat<Lot> {
        let mut lot = Lot {
            numero: 0,
            defait: None,
            instant: now(),
            auteur: auteur.clone(),
            motif: motif.to_owned(),
            lignes: Vec::new(),
        };
        self.with_transaction(|| {
            let dernier = self.last_batch()?;
            lot.numero = dernier + 1;
            for voulue in voulues {
                let ligne = Ligne {
                    domaine: voulue.domaine.clone(),
                    espece: voulue.espece.clone(),
                    nom: voulue.nom.clone(),
                    ancienne: self.current(&voulue.domaine, &voulue.espece, &voulue.nom)?,
                    nouvelle: voulue.valeur.clone(),
                };
                if ligne.ancienne == ligne.nouvelle {
                    continue;
                }
                self.put(voulue)?;
                self.write_line(&lot, &ligne)?;
                lot.lignes.push(ligne);
            }
            if lot.lignes.is_empty() {
                lot.numero = dernier;
                return Ok(());
            }
            self.count(lot.numero)?;
            if attend {
                self.play(
                    "INSERT INTO attente (lot) VALUES (?1)",
                    &[integer(lot.numero)],
                )?;
            }
            if lot.numero % MENAGE == 0 {
                self.trim_history()?;
            }
            Ok(())
        })?;
        Ok(lot)
    }

    fn write_line(&self, lot: &Lot, ligne: &Ligne) -> Resultat<()> {
        self.play(
            "INSERT INTO changement \
             (lot, instant, qui, programme, motif, domaine, espece, nom, ancienne, nouvelle) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            &[
                integer(lot.numero),
                integer(lot.instant),
                integer(lot.auteur.pid),
                text(&lot.auteur.programme),
                text(&lot.motif),
                text(&ligne.domaine),
                text(&ligne.espece),
                text(&ligne.nom),
                text_or_null(ligne.ancienne.as_deref()),
                text_or_null(ligne.nouvelle.as_deref()),
            ],
        )
    }

    /// Each domain has its own share of the history: one that writes all the
    /// time does not push the others out. A batch leaves whole, once it is
    /// too old for each domain it touches.
    fn trim_history(&self) -> Resultat<()> {
        let lignes = self.ask(
            "SELECT DISTINCT lot, domaine FROM changement ORDER BY lot DESC",
            &[],
        )?;
        let mut parts: BTreeMap<String, usize> = BTreeMap::new();
        // One that waits may still have to come undone.
        let mut gardes: BTreeSet<i64> = self.awaiting()?.into_iter().collect();
        let mut vus = BTreeSet::new();
        for ligne in &lignes {
            let (Some(lot), Some(domaine)) = (number_at::<i64>(ligne, 0), text_at(ligne, 1)) else {
                continue;
            };
            vus.insert(lot);
            let part = parts.entry(domaine).or_default();
            *part += 1;
            if *part <= LOTS {
                gardes.insert(lot);
            }
        }
        for lot in vus.difference(&gardes) {
            self.play("DELETE FROM changement WHERE lot = ?1", &[integer(*lot)])?;
        }
        Ok(())
    }

    /// The numbers of the last batches that touch this domain, before this
    /// one, the most recent first.
    fn batches_of(&self, domaine: &str, avant: i64, combien: i64) -> Resultat<Vec<i64>> {
        let lignes = self.ask(
            "SELECT DISTINCT lot FROM changement WHERE domaine = ?1 AND lot < ?2 \
             ORDER BY lot DESC LIMIT ?3",
            &[text(domaine), integer(avant), integer(combien)],
        )?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| number_at(ligne, 0))
            .collect())
    }

    /// The last batches that touch this domain, before this one if there is
    /// one, the most recent first. Each is whole, other domains included.
    pub fn history(&self, domaine: &str, avant: Option<i64>, combien: u32) -> Resultat<Vec<Lot>> {
        self.batches_of(domaine, avant.unwrap_or(i64::MAX), combien.into())?
            .into_iter()
            .map(|numero| self.batch(numero))
            .collect()
    }

    fn batch(&self, numero: i64) -> Resultat<Lot> {
        let lignes = self.ask(
            "SELECT domaine, espece, nom, ancienne, nouvelle, instant, qui, programme, motif \
             FROM changement WHERE lot = ?1 ORDER BY rang",
            &[integer(numero)],
        )?;
        let premiere = lignes.first();
        let dit = |rang| premiere.and_then(|ligne| text_at(ligne, rang));
        let compte = |rang| premiere.and_then(|ligne| number_at(ligne, rang));
        Ok(Lot {
            numero,
            defait: None,
            instant: compte(5).unwrap_or(0),
            auteur: Auteur {
                pid: compte(6).unwrap_or(0),
                programme: dit(7).unwrap_or_default(),
            },
            motif: dit(8).unwrap_or_default(),
            lignes: lignes
                .iter()
                .filter_map(|ligne| {
                    Some(Ligne {
                        domaine: text_at(ligne, 0)?,
                        espece: text_at(ligne, 1)?,
                        nom: text_at(ligne, 2)?,
                        ancienne: text_at(ligne, 3),
                        nouvelle: text_at(ligne, 4),
                    })
                })
                .collect(),
        })
    }

    /// Puts back what the last batch of this domain had changed, all of it,
    /// other domains included, and takes it out of the history. Returns what
    /// that changes: the same batch the other way round, under a number of
    /// its own. None, there is nothing to undo.
    pub fn undo(&self, domaine: &str, auteur: &Auteur) -> Resultat<Option<Lot>> {
        let mut fait = None;
        self.with_transaction(|| {
            let Some(mut lot) = self.history(domaine, None, 1)?.pop() else {
                return Ok(());
            };
            self.nothing_since(&lot)?;
            self.take_back(&mut lot, auteur)?;
            fait = Some(lot);
            Ok(())
        })?;
        Ok(fait)
    }

    /// Puts these lines back the way they were, and takes the batch out of
    /// the history. It then tells the undo itself.
    fn take_back(&self, lot: &mut Lot, auteur: &Auteur) -> Resultat<()> {
        lot.lignes.reverse();
        for ligne in &mut lot.lignes {
            std::mem::swap(&mut ligne.ancienne, &mut ligne.nouvelle);
            self.put(&Declaration {
                domaine: ligne.domaine.clone(),
                espece: ligne.espece.clone(),
                nom: ligne.nom.clone(),
                valeur: ligne.nouvelle.clone(),
            })?;
        }
        for oublier in [
            "DELETE FROM changement WHERE lot = ?1",
            "DELETE FROM attente WHERE lot = ?1",
        ] {
            self.play(oublier, &[integer(lot.numero)])?;
        }
        lot.auteur = auteur.clone();
        lot.instant = now();
        lot.defait = Some(lot.numero);
        lot.numero = self.last_batch()? + 1;
        self.count(lot.numero)
    }

    /// The batches that wait to be confirmed.
    pub fn awaiting(&self) -> Resultat<Vec<i64>> {
        let lignes = self.ask("SELECT lot FROM attente ORDER BY lot", &[])?;
        Ok(lignes
            .iter()
            .filter_map(|ligne| number_at(ligne, 0))
            .collect())
    }

    /// The batch that waits and that writing this would cross: the same
    /// thing, or the version of the domain.
    pub fn held_by(&self, voulue: &Declaration) -> Resultat<Option<i64>> {
        let lignes = self.ask(
            "SELECT lot FROM changement \
             WHERE lot IN (SELECT lot FROM attente) AND domaine = ?1 \
             AND ((espece = ?2 AND nom = ?3) OR espece = ?4 OR ?2 = ?4) LIMIT 1",
            &[
                text(&voulue.domaine),
                text(&voulue.espece),
                text(&voulue.nom),
                text(VERSION),
            ],
        )?;
        Ok(lignes.first().and_then(|ligne| number_at(ligne, 0)))
    }

    /// Keeps this batch for good; none, all those that wait. False, there
    /// was nothing to confirm.
    pub fn confirm(&self, lot: Option<i64>) -> Resultat<bool> {
        let mut confirmes = self.awaiting()?;
        confirmes.retain(|un| lot.is_none_or(|voulu| voulu == *un));
        self.with_transaction(|| {
            for un in &confirmes {
                self.play("DELETE FROM attente WHERE lot = ?1", &[integer(*un)])?;
            }
            Ok(())
        })?;
        Ok(!confirmes.is_empty())
    }

    /// Takes back this batch no one confirmed. Nothing holds it back: what
    /// was changed again since stays the way it is, and all the rest returns.
    /// None, it does not wait, or no longer.
    pub fn revert(&self, numero: i64, auteur: &Auteur) -> Resultat<Option<Lot>> {
        let mut fait = None;
        self.with_transaction(|| {
            if !self.awaiting()?.contains(&numero) {
                return Ok(());
            }
            let mut lot = self.batch(numero)?;
            for ligne in std::mem::take(&mut lot.lignes) {
                if self.current(&ligne.domaine, &ligne.espece, &ligne.nom)? == ligne.nouvelle {
                    lot.lignes.push(ligne);
                } else {
                    self.relink(numero, &ligne)?;
                }
            }
            self.take_back(&mut lot, auteur)?;
            fait = Some(lot);
            Ok(())
        })?;
        Ok(fait)
    }

    /// The change that came after this line follows what was before it:
    /// undone in turn, it must not bring back what no one confirmed.
    fn relink(&self, numero: i64, ligne: &Ligne) -> Resultat<()> {
        self.play(
            "UPDATE changement SET ancienne = ?1 WHERE rang = (\
                 SELECT MIN(rang) FROM changement \
                 WHERE lot > ?2 AND domaine = ?3 AND espece = ?4 AND nom = ?5)",
            &[
                text_or_null(ligne.ancienne.as_deref()),
                integer(numero),
                text(&ligne.domaine),
                text(&ligne.espece),
                text(&ligne.nom),
            ],
        )
    }

    /// Refuses if a later batch, of another domain, touched the same things,
    /// or if one of the two changed the version of a domain the other touches:
    /// values of one version would end up in the other.
    fn nothing_since(&self, lot: &Lot) -> Resultat<()> {
        let mut depasses = Vec::new();
        for ligne in &lot.lignes {
            let depuis = self.ask(
                "SELECT lot FROM changement \
                 WHERE lot > ?1 AND domaine = ?2 \
                 AND ((espece = ?3 AND nom = ?4) OR espece = ?5 OR ?3 = ?5) LIMIT 1",
                &[
                    integer(lot.numero),
                    text(&ligne.domaine),
                    text(&ligne.espece),
                    text(&ligne.nom),
                    text(VERSION),
                ],
            )?;
            if !depuis.is_empty() {
                let Ligne { domaine, nom, .. } = ligne;
                depasses.push(if ligne.espece == VERSION {
                    format!("{domaine}, sa version")
                } else {
                    format!("{domaine} « {nom} »")
                });
            }
        }
        if depasses.is_empty() {
            Ok(())
        } else {
            Err(Erreur::Depasse(depasses.join(", ")))
        }
    }

    /// The number of the last change, undos included; 0, none yet. What is
    /// read now holds everything up to it.
    pub fn last_batch(&self) -> Resultat<i64> {
        let lignes = self.ask("SELECT dernier FROM compteur", &[])?;
        Ok(lignes
            .first()
            .and_then(|ligne| number_at(ligne, 0))
            .unwrap_or(0))
    }

    fn count(&self, numero: i64) -> Resultat<()> {
        self.play("UPDATE compteur SET dernier = ?1", &[integer(numero)])
    }

    fn current(&self, domaine: &str, espece: &str, nom: &str) -> Resultat<Option<String>> {
        let lignes = match (domaine, espece) {
            (COMPOSITEUR, REGLAGE) => return self.read(nom),
            (COMPOSITEUR, _) => self.ask(
                "SELECT valeur FROM declaration WHERE espece = ?1 AND nom = ?2",
                &[text(espece), text(nom)],
            )?,
            (_, VERSION) => {
                let version = self.domain_version(domaine)?;
                return Ok((version > 0).then(|| version.to_string()));
            }
            _ => self.ask(
                "SELECT valeur FROM valeur WHERE domaine = ?1 AND nom = ?2",
                &[text(domaine), text(nom)],
            )?,
        };
        Ok(lignes.first().and_then(|ligne| text_at(ligne, 0)))
    }

    /// Writes this, or forgets it. A forgotten declaration keeps its rank:
    /// an undo gives it back its place among the others.
    fn put(&self, voulue: &Declaration) -> Resultat<()> {
        let Declaration {
            domaine,
            espece,
            nom,
            valeur,
        } = voulue;
        if domaine != COMPOSITEUR {
            return self.put_elsewhere(domaine, espece, nom, valeur.as_deref());
        }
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

    /// The same, in the domain of a client.
    fn put_elsewhere(
        &self,
        domaine: &str,
        espece: &str,
        nom: &str,
        valeur: Option<&str>,
    ) -> Resultat<()> {
        match (espece, valeur) {
            (VERSION, None) => self.play("DELETE FROM domaine WHERE nom = ?1", &[text(domaine)]),
            (VERSION, Some(version)) => {
                let version = version
                    .parse()
                    .map_err(|_| Erreur::Interne(format!("version illisible : {version}")))?;
                self.play(
                    "INSERT INTO domaine (nom, version) VALUES (?1, ?2) \
                     ON CONFLICT (nom) DO UPDATE SET version = excluded.version",
                    &[text(domaine), integer(version)],
                )
            }
            (_, None) => self.play(
                "DELETE FROM valeur WHERE domaine = ?1 AND nom = ?2",
                &[text(domaine), text(nom)],
            ),
            (_, Some(valeur)) => self.play(
                "INSERT INTO valeur (domaine, nom, valeur) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (domaine, nom) DO UPDATE SET valeur = excluded.valeur",
                &[text(domaine), text(nom), text(valeur)],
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

    /// Forgets the whole session, but the landmarks: they are no window that
    /// could prevent the next one from starting.
    pub fn forget_session(&self) -> Resultat<()> {
        self.with_transaction(|| {
            let mut requete = self
                .connexion
                .prepare("DELETE FROM session WHERE cle <> ?1")?;
            bind(&mut requete, &[REPERES])?;
            requete.run_ignore_rows()?;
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

fn number_at<T: std::str::FromStr>(ligne: &[Value], rang: usize) -> Option<T> {
    ligne.get(rang)?.to_string().parse().ok()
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
