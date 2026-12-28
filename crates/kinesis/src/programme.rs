//! The Lua of the user, kept in `kinesis.db` (QUO-24): what puts it there from
//! files, takes it out, and opens it in an editor.
//!
//! Kinesis alone opens the database while it runs: these commands then go
//! through it, and the Lua is tried before it is kept. Outside any session,
//! they open it themselves.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use kinesis_base::{Base, Injection};
use kinesis_ipc::{Declaration, Demande, Programme, Reponse};

use crate::base;
use crate::configuration::{self, DOMAINE, Verdict};
use crate::etat::Kinesis;
use crate::pilotage::Rendre;
use crate::{declarations, domaines, procedures};

const USAGE: &str = "\
usage: kinesis lua inject FILE.lua   puts this file and the modules it loads in kinesis.db
       kinesis lua edit [NAME]       opens it in the editor (VISUAL or EDITOR), then puts it back
       kinesis lua extract FOLDER    writes its files in this folder, empty or new
       kinesis lua list              tells what the database keeps
       kinesis lua undo              goes back to the one before";

/// Where the sources from outside the folder go, once taken out.
const AILLEURS: &str = "_outside";

pub fn from_injection(injection: Injection) -> Programme {
    Programme {
        dossier: injection.dossier,
        entree: injection.entree,
        sources: injection.sources,
    }
}

/// `kinesis lua …`
pub fn run_command(arguments: &[String]) -> Result<()> {
    let mots: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match mots[..] {
        ["inject", fichier] => {
            let declarees = declarations::read(&Acces::look()?, None)?;
            let programme = collect(Path::new(fichier), &declarees)?;
            inject(&Acces::open()?, programme, &format!("inject {fichier}"))
        }
        ["edit"] => edit(None),
        ["edit", nom] => edit(Some(nom)),
        ["extract", dossier] => {
            let programme = Acces::look()?
                .read()?
                .context("kinesis.db ne garde aucun Lua")?;
            let dossier = Path::new(dossier);
            let vide = std::fs::read_dir(dossier).map_or(true, |mut noms| noms.next().is_none());
            ensure!(vide, "{} n'est pas vide", dossier.display());
            write_out(&programme, dossier)?;
            say(&format!(
                "{} fichier(s) dans {}",
                programme.sources.len(),
                dossier.display()
            ));
            Ok(())
        }
        ["list"] => {
            match Acces::look()?.read()? {
                Some(programme) => say(&describe(&programme)),
                None => say("kinesis.db ne garde aucun Lua : la configuration livrée s'applique"),
            }
            Ok(())
        }
        ["undo"] => {
            Acces::look()?.undo()?;
            say("revenu au Lua d'avant");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

/// `| head` closes the pipe before the end: it is not an error.
pub fn say(texte: &str) {
    let _ = writeln!(std::io::stdout(), "{texte}");
}

fn describe(programme: &Programme) -> String {
    let mut lignes = vec![format!("venu de {}", programme.dossier)];
    for (nom, texte) in &programme.sources {
        let marque = if *nom == programme.entree { "*" } else { " " };
        lignes.push(format!(
            "{marque} {nom}, {} ligne(s)",
            texte.lines().count()
        ));
    }
    lignes.join("\n")
}

/// What the database declares, for a file read beside it: held by a session
/// that does not say its socket, it is not what the file is judged on.
pub fn declared_if_any() -> Vec<Declaration> {
    let lues = Acces::look().and_then(|acces| declarations::read(&acces, None));
    lues.unwrap_or_default()
}

/// The configuration as it stands, judged without applying anything.
pub fn check_current() -> Result<(String, Verdict)> {
    if let Some(fichier) = configuration::config_file() {
        let verdict = configuration::check_config(&fichier, &declared_if_any())?;
        return Ok((fichier.display().to_string(), verdict));
    }
    let acces = Acces::look()?;
    let declarees = declarations::read(&acces, None)?;
    let (quoi, mut verdict) = match acces.read()? {
        Some(programme) => (
            "kinesis.db",
            configuration::check_programme(&programme, &declarees)?,
        ),
        None => (
            "configuration livrée",
            configuration::check_programme(&configuration::delivered(), &declarees)?,
        ),
    };
    // They were judged when they came in, perhaps by another Kinesis.
    verdict
        .fautes
        .extend(procedures::judge_all(&declarees, None));
    for declaree in declarees {
        match declarations::judge(&[declaree]) {
            Ok(remarques) => verdict.a_voir.extend(remarques),
            Err(fautes) => verdict
                .fautes
                .extend(fautes.iter().map(ToString::to_string)),
        }
    }
    Ok((quoi.into(), verdict))
}

/// How we reach the database.
pub enum Acces {
    /// Kinesis holds it: we ask it.
    Session(PathBuf),
    /// No one holds it.
    Direct(Base),
    /// It does not exist, and reading it is no reason to create it.
    Absente,
}

impl Acces {
    /// To read it only.
    pub fn look() -> Result<Self> {
        let absente = configuration::database_file().is_none_or(|chemin| !chemin.exists());
        if absente && std::env::var_os(kinesis_ipc::VARIABLE).is_none() {
            return Ok(Self::Absente);
        }
        Self::open()
    }

    pub fn open() -> Result<Self> {
        if let Some(socket) = std::env::var_os(kinesis_ipc::VARIABLE) {
            return Ok(Self::Session(socket.into()));
        }
        let chemin = configuration::database_file().context("ni HOME ni XDG_CONFIG_HOME")?;
        let base = base::open_at(&chemin).with_context(|| {
            format!(
                "{} ne s'ouvre pas ; si Kinesis tourne, lancer la commande depuis sa session",
                chemin.display()
            )
        })?;
        Ok(Self::Direct(base))
    }

    fn ask(socket: &Path, demande: &Demande) -> Result<Option<Programme>> {
        match kinesis_ipc::request(socket, demande)? {
            Reponse::Lua(programme) => Ok(programme),
            Reponse::Erreur(erreur) => bail!(erreur),
            _ => Ok(None),
        }
    }

    pub fn read(&self) -> Result<Option<Programme>> {
        match self {
            Self::Session(socket) => Self::ask(
                socket,
                &Demande::LireLua {
                    domaine: DOMAINE.into(),
                },
            ),
            Self::Direct(base) => Ok(base.injection(DOMAINE, 0)?.map(from_injection)),
            Self::Absente => Ok(None),
        }
    }

    fn write(&self, programme: Programme, motif: &str, perimes: Vec<String>) -> Result<()> {
        match self {
            Self::Session(socket) => Self::ask(
                socket,
                &Demande::Injecter {
                    domaine: DOMAINE.into(),
                    motif: motif.into(),
                    programme,
                    perimes,
                },
            )
            .map(|_| ()),
            Self::Direct(base) => Ok(base.inject(
                DOMAINE,
                motif,
                (&programme.dossier, &programme.entree, &programme.sources),
                &perimes,
            )?),
            Self::Absente => bail!("kinesis.db n'existe pas"),
        }
    }

    fn undo(&self) -> Result<()> {
        match self {
            Self::Session(socket) => Self::ask(
                socket,
                &Demande::AnnulerLua {
                    domaine: DOMAINE.into(),
                },
            )
            .map(|_| ()),
            Self::Direct(base) => {
                ensure!(base.injection(DOMAINE, 0)?.is_some(), "rien à annuler");
                let avant = base.injection(DOMAINE, 1)?.map(from_injection);
                check_calls(base, avant.as_ref()).map_err(anyhow::Error::msg)?;
                Ok(base.undo_injection(DOMAINE)?)
            }
            Self::Absente => bail!("rien à annuler"),
        }
    }
}

/// This file and those it loads, the way the database will keep them.
fn collect(fichier: &Path, declarees: &[Declaration]) -> Result<Programme> {
    let fichier = std::path::absolute(fichier)?;
    let dossier = fichier.parent().context("un fichier est attendu")?;
    let verdict = configuration::check_config(&fichier, declarees)?;
    let mut sources = BTreeMap::new();
    for lu in std::iter::once(&fichier).chain(&verdict.lus) {
        let lu = std::path::absolute(lu)?;
        // Named but absent: whoever loads it will say so.
        if !lu.exists() {
            continue;
        }
        let texte = std::fs::read(&lu).with_context(|| format!("lecture de {}", lu.display()))?;
        let texte = String::from_utf8(texte)
            .with_context(|| format!("{} n'est pas du texte UTF-8", lu.display()))?;
        sources.insert(name_of(&lu, dossier), texte);
    }
    Ok(Programme {
        dossier: dossier.to_string_lossy().into_owned(),
        entree: name_of(&fichier, dossier),
        sources,
    })
}

fn name_of(fichier: &Path, dossier: &Path) -> String {
    let nom = fichier.strip_prefix(dossier).unwrap_or(fichier);
    nom.to_string_lossy().into_owned()
}

/// Judges this Lua alone, away from its files, then puts it in the database.
fn inject(acces: &Acces, programme: Programme, motif: &str) -> Result<()> {
    let declarees = declarations::read(acces, None)?;
    let verdict = configuration::check_programme(&programme, &declarees)?;
    if !verdict.fautes.is_empty() {
        bail!("rien n'est changé :\n{}", verdict.fautes.join("\n"));
    }
    let avant = acces.read()?.unwrap_or_else(configuration::delivered);
    let avant = configuration::check_programme(&avant, &declarees)?
        .configuration
        .reglages;
    let perimes = base::changed_settings(&avant, &verdict.configuration.reglages);
    let fait = describe(&programme);
    acces.write(programme, motif, perimes)?;
    for remarque in &verdict.a_voir {
        say(&format!("à voir : {remarque}"));
    }
    for declaree in declarees {
        if verdict.configuration.also_says(&declaree) {
            let titre = declarations::title(&declaree);
            say(&format!("à voir : la base garde le dernier mot : {titre}"));
        }
    }
    say(&format!("rangé dans kinesis.db, {fait}"));
    Ok(())
}

/// Where a source goes in this folder, and never out of it.
fn place_of(nom: &str, dossier: &Path) -> PathBuf {
    let nom = Path::new(nom);
    let base = if nom.is_absolute() {
        dossier.join(AILLEURS)
    } else {
        dossier.to_owned()
    };
    nom.components()
        .filter(|morceau| matches!(morceau, Component::Normal(_)))
        .fold(base, |chemin, morceau| chemin.join(morceau))
}

fn write_out(programme: &Programme, dossier: &Path) -> Result<()> {
    for (nom, texte) in &programme.sources {
        let chemin = place_of(nom, dossier);
        if let Some(parent) = chemin.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&chemin, texte).with_context(|| format!("{}", chemin.display()))?;
    }
    Ok(())
}

/// Takes back what the editor left: the sources we had written, those still
/// there, and the Lua files it added.
fn read_back(programme: &Programme, dossier: &Path) -> Result<Programme> {
    let mut sources = BTreeMap::new();
    for nom in programme.sources.keys() {
        let chemin = place_of(nom, dossier);
        if chemin.exists() {
            sources.insert(nom.clone(), std::fs::read_to_string(chemin)?);
        }
    }
    let mut a_voir = vec![dossier.to_owned()];
    while let Some(ici) = a_voir.pop() {
        for entree in std::fs::read_dir(&ici)?.filter_map(Result::ok) {
            let chemin = entree.path();
            if entree.file_type()?.is_dir() {
                if chemin != dossier.join(AILLEURS) {
                    a_voir.push(chemin);
                }
            } else if chemin.extension().is_some_and(|fin| fin == "lua") {
                let texte = std::fs::read_to_string(&chemin)?;
                sources.insert(name_of(&chemin, dossier), texte);
            }
        }
    }
    Ok(Programme {
        sources,
        ..programme.clone()
    })
}

/// Opens this file in the editor of the user, and waits for its end.
pub fn open_editor(fichier: &Path) -> Result<()> {
    let editeur = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok())
        .filter(|editeur| !editeur.trim().is_empty())
        .context("ni VISUAL ni EDITOR ne nomme un éditeur")?;
    let mut mots = editeur.split_whitespace();
    let etat = Command::new(mots.next().unwrap_or_default())
        .args(mots)
        .arg(fichier)
        .status()
        .with_context(|| format!("{editeur} ne se lance pas"))?;
    let reste = fichier.parent().unwrap_or(fichier).display();
    ensure!(
        etat.success(),
        "l'éditeur a échoué ; les fichiers restent dans {reste}"
    );
    Ok(())
}

/// `kinesis lua edit`: the sources in a folder, the editor, and back. A
/// fault keeps the folder: nothing typed is lost.
fn edit(nom: Option<&str>) -> Result<()> {
    let acces = Acces::open()?;
    let programme = match acces.read()? {
        Some(programme) => programme,
        None => configuration::delivered(),
    };
    let nom = nom.unwrap_or(&programme.entree);
    let dossier = std::env::temp_dir().join(format!("kinesis-lua-{}", std::process::id()));
    std::fs::create_dir(&dossier).with_context(|| format!("{}", dossier.display()))?;
    write_out(&programme, &dossier)?;
    open_editor(&place_of(nom, &dossier))?;
    let apres = read_back(&programme, &dossier)?;
    if apres == programme {
        say("rien n'a changé");
    } else {
        inject(&acces, apres, &format!("edit {nom}")).with_context(|| {
            format!(
                "les fichiers restent dans {} : les corriger, puis « kinesis lua inject »",
                dossier.display()
            )
        })?;
    }
    std::fs::remove_dir_all(&dossier)?;
    Ok(())
}

/// Refuses a Lua that calls a procedure the database does not have: `None`,
/// the delivered one calls nothing.
fn check_calls(base: &Base, programme: Option<&Programme>) -> Result<(), String> {
    let Some(programme) = programme else {
        return Ok(());
    };
    let declarees = base.declarations().map_err(|erreur| erreur.to_string())?;
    let manques = procedures::missing_in(programme, &declarations::from_base(declarees));
    if manques.is_empty() {
        Ok(())
    } else {
        Err(format!("rien n'est changé :\n{}", manques.join("\n")))
    }
}

impl Kinesis {
    /// The database, if it is the one the Lua of this domain comes from.
    fn lua_base(&self, domaine: &str) -> Result<&Base, String> {
        domaines::check_name(domaine)?;
        if domaine == DOMAINE
            && let Some(fichier) = configuration::config_file()
        {
            return Err(format!(
                "cette session lit {} ({}), pas kinesis.db",
                fichier.display(),
                configuration::VARIABLE
            ));
        }
        self.base
            .as_ref()
            .ok_or_else(|| declarations::SANS_BASE.into())
    }

    pub fn read_lua(&self, domaine: &str) -> Reponse {
        let lire = |base: &Base| {
            let lu = base.injection(domaine, 0).map_err(|e| e.to_string())?;
            Ok(lu.map(from_injection))
        };
        self.lua_base(domaine)
            .and_then(lire)
            .map_or_else(Reponse::Erreur, Reponse::Lua)
    }

    /// Keeps the Lua of a client, which alone knows how to run it.
    fn keep_lua(
        &self,
        domaine: &str,
        motif: &str,
        programme: &Programme,
        perimes: &[String],
    ) -> Result<(), String> {
        let base = self.lua_base(domaine)?;
        if !perimes.is_empty() {
            return Err("« obsolete » ne vaut que pour le Lua du compositeur".into());
        }
        let Programme {
            dossier,
            entree,
            sources,
        } = programme;
        if !sources.contains_key(entree) {
            return Err(format!("« {entree} » n'est pas dans les sources"));
        }
        base.inject(domaine, motif, (dossier, entree, sources), &[])
            .map_err(|erreur| erreur.to_string())
    }

    /// Goes back to the Lua a client had before.
    fn forget_lua(&self, domaine: &str) -> Result<(), String> {
        let base = self.lua_base(domaine)?;
        let dire = |erreur: kinesis_base::Erreur| erreur.to_string();
        base.injection(domaine, 0)
            .map_err(dire)?
            .ok_or("rien à annuler")?;
        base.undo_injection(domaine).map_err(dire)
    }

    /// Tries this Lua, then keeps it.
    pub fn inject_lua(
        &mut self,
        domaine: &str,
        motif: String,
        programme: Programme,
        perimes: Vec<String>,
        rendre: Rendre,
    ) {
        if domaine != DOMAINE {
            let fait = self.keep_lua(domaine, &motif, &programme, &perimes);
            return self.answer_lua(domaine, fait, rendre);
        }
        let lisible = self.lua_base(domaine);
        if let Err(erreur) = lisible.and_then(|base| check_calls(base, Some(&programme))) {
            return rendre(&Reponse::Erreur(erreur));
        }
        let a_garder = programme.clone();
        self.try_programme(
            programme,
            Box::new(move |kinesis, bien| {
                let bien = bien
                    .map_err(|fautes| format!("rien n'est changé :\n{fautes}"))
                    .and_then(|()| {
                        let Programme {
                            dossier,
                            entree,
                            sources,
                        } = &a_garder;
                        let base = kinesis.lua_base(DOMAINE)?;
                        base.inject(DOMAINE, &motif, (dossier, entree, sources), &perimes)
                            .map_err(|erreur| format!("appliqué, mais pas gardé : {erreur}"))
                    });
                kinesis.answer_lua(DOMAINE, bien, rendre);
            }),
        );
    }

    /// Answers, and tells who watches if it is another one.
    fn answer_lua(&mut self, domaine: &str, fait: Result<(), String>, rendre: Rendre) {
        if fait.is_ok() {
            self.announce_lua(domaine);
        }
        rendre(&fait.map_or_else(Reponse::Erreur, |()| Reponse::Fait));
    }

    /// Tries the Lua of before, then forgets the last one.
    pub fn undo_lua(&mut self, domaine: &str, rendre: Rendre) {
        if domaine != DOMAINE {
            let fait = self.forget_lua(domaine);
            return self.answer_lua(domaine, fait, rendre);
        }
        let avant = self.lua_base(domaine).and_then(|base| {
            let lire = |rang| {
                base.injection(DOMAINE, rang)
                    .map_err(|erreur| erreur.to_string())
            };
            lire(0)?.ok_or("rien à annuler")?;
            let avant = lire(1)?.map(from_injection);
            check_calls(base, avant.as_ref())?;
            Ok(avant)
        });
        let avant = match avant {
            Ok(avant) => avant.unwrap_or_else(configuration::delivered),
            Err(erreur) => return rendre(&Reponse::Erreur(erreur)),
        };
        self.try_programme(
            avant,
            Box::new(move |kinesis, bien| {
                let bien = bien.and_then(|()| {
                    let base = kinesis.lua_base(DOMAINE)?;
                    base.undo_injection(DOMAINE)
                        .map_err(|erreur| erreur.to_string())
                });
                kinesis.answer_lua(DOMAINE, bien, rendre);
            }),
        );
    }
}
