//! Le socket de requêtes d'Hyprland, pour `hyprctl` et les programmes qui lui
//! parlent. Une demande arrive d'un bloc, sa réponse suit, et le flux se ferme.
//!
//! Les réponses ont les mots et la forme de celles d'Hyprland 0.57.2 ; un vrai
//! Hyprland les vérifie dans `tests/essais/hyprctl.rs`.

use std::collections::VecDeque;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use kinesis_config::options;
use smithay::input::keyboard::Layout;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
use tracing::warn;

use crate::etat::Kinesis;
use crate::hl::Cible;
use crate::reponses;

/// Au-delà, ce n'est pas une demande : on coupe.
const DEMANDE_MAX: usize = 1 << 20;
/// Ce qui sépare les réponses d'un lot.
const ENTRE_REPONSES: &str = "\n\n\n";

/// Le dossier où `hyprctl` nous trouve, effacé à la fin.
pub struct Maison {
    dossier: PathBuf,
}

impl Maison {
    /// Ce que les programmes lancés reçoivent dans
    /// `HYPRLAND_INSTANCE_SIGNATURE`.
    pub fn signature(&self) -> &std::ffi::OsStr {
        self.dossier.file_name().unwrap_or_default()
    }

    /// Le dossier de l'instance, où vit aussi le socket des événements.
    pub fn dossier(&self) -> &Path {
        &self.dossier
    }
}

impl Drop for Maison {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Ouvre le socket et sert les demandes sans jamais bloquer la boucle.
pub fn ecouter(boucle: &EventLoop<'static, Kinesis>, kinesis: &Kinesis) -> Result<Maison> {
    let racine = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
    let racine = Path::new(&racine).join("hypr");
    balayer(&racine);
    let pid = std::process::id();
    let en_session = kinesis.acces.is_some();
    let nom = if en_session {
        let date = SystemTime::now().duration_since(UNIX_EPOCH);
        format!("kinesis_{}_{pid}", date.unwrap_or_default().as_secs())
    } else {
        // Sans date, `hyprctl` ne le compte pas parmi les Hyprland : dans une
        // fenêtre, Kinesis ne doit pas répondre à la place de celui de
        // l'utilisateur.
        format!("kinesis-{pid}")
    };
    let dossier = racine.join(nom);
    fs::create_dir_all(&dossier).with_context(|| format!("dossier {}", dossier.display()))?;
    let maison = Maison { dossier };
    let ecoute = UnixListener::bind(maison.dossier.join(".socket.sock"))?;
    ecoute.set_nonblocking(true)?;
    let affichage = kinesis.socket_wayland.to_string_lossy();
    fs::write(
        maison.dossier.join("hyprland.lock"),
        format!("{pid}\n{affichage}\n"),
    )?;
    if !en_session {
        // D'autres programmes prennent le dossier le plus récent.
        fs::File::open(&maison.dossier)?.set_modified(UNIX_EPOCH)?;
    }
    let poignee = boucle.handle();
    boucle
        .handle()
        .insert_source(
            Generic::new(ecoute, Interest::READ, Mode::Level),
            move |_, ecoute, _| {
                while let Ok((flux, _)) = ecoute.accept() {
                    if let Err(erreur) = recevoir(&poignee, flux) {
                        warn!("hyprctl : {erreur:#}");
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(maison)
}

/// Efface les dossiers des Kinesis arrêtés trop vite pour le faire.
fn balayer(racine: &Path) {
    let dossiers = fs::read_dir(racine).into_iter().flatten().flatten();
    for dossier in dossiers {
        let nom = dossier.file_name();
        let nom = nom.to_string_lossy();
        let pid = nom.strip_prefix("kinesis").and_then(|reste| {
            let pid = reste.rsplit(['-', '_']).next()?;
            pid.parse::<u32>().ok()
        });
        if pid.is_some_and(|pid| !Path::new(&format!("/proc/{pid}")).exists()) {
            let _ = fs::remove_dir_all(dossier.path());
        }
    }
}

/// Lit une demande. Rien n'en marque la fin : elle tient dans ce qui est arrivé.
fn recevoir(poignee: &LoopHandle<'static, Kinesis>, flux: UnixStream) -> Result<()> {
    // Qui parle, dit par le système : c'est lui qui signera ce qu'il écrit.
    let qui = rustix::net::sockopt::socket_peercred(&flux)
        .map(|cred| i64::from(cred.pid.as_raw_pid()))
        .unwrap_or_else(|_| i64::from(rustix::process::getpid().as_raw_pid()));
    flux.set_nonblocking(true)?;
    poignee
        .insert_source(
            Generic::new(flux, Interest::READ, Mode::Level),
            move |_, flux, kinesis| {
                let mut recu = Vec::new();
                let mut morceau = [0; 8192];
                loop {
                    match (&**flux).read(&mut morceau) {
                        Ok(0) => break,
                        Ok(lus) => recu.extend_from_slice(&morceau[..lus]),
                        Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                    if recu.len() > DEMANDE_MAX {
                        return Ok(PostAction::Remove);
                    }
                }
                if !recu.is_empty()
                    && let Ok(flux) = flux.try_clone()
                {
                    let demande = String::from_utf8_lossy(&recu);
                    kinesis.qui_ecrit = Some(qui);
                    kinesis.poursuivre(Echange::new(flux, &demande));
                    kinesis.qui_ecrit = None;
                }
                Ok(PostAction::Remove)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// Une demande en cours : ce qui reste à faire, et ce qu'on a répondu.
pub struct Echange {
    flux: UnixStream,
    reste: VecDeque<String>,
    reponses: Vec<String>,
}

impl Echange {
    fn new(flux: UnixStream, demande: &str) -> Self {
        let reste = match demande.strip_prefix("[[BATCH]]") {
            Some(lot) => couper(lot),
            None => [demande.to_owned()].into(),
        };
        Self {
            flux,
            reste,
            reponses: Vec::new(),
        }
    }

    fn finir(self, boucle: &LoopHandle<'static, Kinesis>) {
        envoyer(boucle, self.flux, self.reponses.join(ENTRE_REPONSES));
    }
}

/// Les demandes d'un lot. `\;` est un point-virgule, `\\` une barre.
fn couper(lot: &str) -> VecDeque<String> {
    let mut demandes = VecDeque::from([String::new()]);
    let mut lettres = lot.chars().peekable();
    while let Some(lettre) = lettres.next() {
        let Some(demande) = demandes.back_mut() else {
            break;
        };
        match lettre {
            ';' => demandes.push_back(String::new()),
            '\\' => demande.push(lettres.next_if(|l| matches!(l, '\\' | ';')).unwrap_or('\\')),
            _ => demande.push(lettre),
        }
    }
    for demande in &mut demandes {
        demande.truncate(demande.trim_end().len());
        demande.drain(..demande.len() - demande.trim_start().len());
    }
    demandes
}

/// Écrit une réponse, en plusieurs fois si celui qui la lit est lent.
fn envoyer(boucle: &LoopHandle<'static, Kinesis>, flux: UnixStream, reponse: String) {
    let mut reste = VecDeque::from(reponse.into_bytes());
    // Vrai s'il faut y revenir. Un demandeur parti n'est pas notre affaire.
    let mut ecrire = move |mut flux: &UnixStream| {
        while !reste.is_empty() {
            match flux.write(reste.as_slices().0) {
                Ok(0) => return false,
                Ok(ecrits) => drop(reste.drain(..ecrits)),
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                Err(erreur) => return erreur.kind() == ErrorKind::WouldBlock,
            }
        }
        false
    };
    if !ecrire(&flux) {
        return;
    }
    let source = Generic::new(flux, Interest::WRITE, Mode::Level);
    let source = boucle.insert_source(source, move |_, flux, _| {
        Ok(if ecrire(flux) {
            PostAction::Continue
        } else {
            PostAction::Remove
        })
    });
    if let Err(erreur) = source {
        warn!("hyprctl : {erreur}");
    }
}

/// Celles qu'on reconnaît à leur nom entier.
const ENTIERES: &[&str] = &[
    "workspaces",
    "workspacerules",
    "activeworkspace",
    "clients",
    "kill",
    "activewindow",
    "layers",
    "version",
    "devices",
    "splash",
    "cursorpos",
    "binds",
    "globalshortcuts",
    "systeminfo",
    "animations",
    "rollinglog",
    "configerrors",
    "locked",
    "descriptions",
    "submap",
    "status",
    "deprecated-config",
];

/// Celles dont seul le début compte, dans l'ordre où Hyprland les essaie.
const DEBUTS: &[&str] = &[
    "reloadshaders",
    "monitors",
    "reload",
    "plugin",
    "notify",
    "dismissnotify",
    "getprop",
    "seterror",
    "switchxkblayout",
    "output",
    "dispatch",
    "setcursor",
    "getoption",
    "decorations",
    "eval",
    "repl",
];

/// Une demande, et si l'on veut du JSON : `j/clients`.
fn lire(demande: &str) -> (bool, &str) {
    match demande.split_once('/') {
        Some((marques, reste)) if !marques.contains(' ') => (marques.contains('j'), reste),
        // La barre appartient à la demande.
        _ => {
            let premier = demande.split(' ').next().unwrap_or_default();
            (demande.contains('/') && premier.contains('j'), demande)
        }
    }
}

impl Kinesis {
    /// Avance un échange jusqu'à sa réponse, ou jusqu'à ce qui le fait attendre.
    fn poursuivre(&mut self, mut echange: Echange) {
        while let Some(demande) = echange.reste.pop_front() {
            let (json, demande) = lire(&demande);
            let nom = ENTIERES.iter().find(|nom| **nom == demande);
            let nom = nom.or_else(|| DEBUTS.iter().find(|nom| demande.starts_with(**nom)));
            if nom == Some(&"reload") {
                echange.reponses.push("ok".into());
                if self.relire() {
                    // Celui qui la demande veut la trouver en place.
                    self.en_attente.push(echange);
                    return;
                }
                continue;
            }
            let reponse = nom.map(|nom| self.repondre_a_hyprctl(nom, demande, json));
            let reponse = reponse.unwrap_or_else(|| "unknown request".into());
            echange.reponses.push(reponse);
        }
        echange.finir(&self.boucle);
    }

    /// La configuration vient d'être relue : ceux qui l'ont demandé l'apprennent.
    pub fn servir_ceux_qui_attendent(&mut self) {
        for echange in std::mem::take(&mut self.en_attente) {
            self.poursuivre(echange);
        }
    }

    fn repondre_a_hyprctl(&mut self, nom: &str, demande: &str, json: bool) -> String {
        // Comme Hyprland : le nom, puis des mots.
        let mots: Vec<&str> = demande.split(' ').filter(|mot| !mot.is_empty()).collect();
        let suite = demande.split_once(' ').map_or(demande, |(_, suite)| suite);
        match nom {
            "clients" => {
                let fiches: Vec<_> = self.ficher_les_fenetres().collect();
                reponses::fenetres(&fiches, json)
            }
            "activewindow" => {
                let active = self.active().and_then(|active| self.ficher(active));
                reponses::active(active.as_ref(), json)
            }
            "workspaces" => {
                let fiches: Vec<_> = self.ficher_les_ecrans().collect();
                reponses::ecrans(&fiches, &self.sortie.name(), json)
            }
            "activeworkspace" => {
                let fiche = self.ficher_un_ecran(self.monde.actif());
                reponses::ecran(&fiche, &self.sortie.name(), json)
            }
            "workspacerules" => reponses::regles(&self.configuration.regles.ecrans, json),
            "monitors" if mots.len() > 2 => "too many args".into(),
            "monitors" => {
                let actif = self.ficher_un_ecran(self.monde.actif());
                reponses::moniteur(&self.ficher_le_moniteur(), &actif, json)
            }
            "layers" => reponses::couches(&self.sortie.name(), json, &self.ficher_les_couches()),
            "devices" => {
                let (souris, claviers) = self.ficher_les_peripheriques();
                let disposition = self.ficher_la_disposition();
                let reglages = ["rules", "model", "layout", "variant", "options"]
                    .map(|nom| self.valeur_de(&format!("input.kb_{nom}")))
                    .map(|valeur| valeur.map_or(String::new(), |v| v.texte().unwrap_or("").into()));
                reponses::peripheriques(&souris, &claviers, &reglages, &disposition, json)
            }
            "binds" => reponses::raccourcis(&self.configuration.raccourcis, json),
            "cursorpos" => {
                let souris = self.souris_ou_milieu();
                reponses::souris(souris.x.floor() as i32, souris.y.floor() as i32, json)
            }
            "version" => reponses::version(json),
            "systeminfo" => reponses::machine(),
            "status" => reponses::statut(self.surface.nature(), json),
            "submap" => reponses::sous_mode(&self.sous_mode, json),
            "configerrors" => reponses::fautes(&self.fautes, json),
            "descriptions" => reponses::descriptions(&self.configuration),
            "getoption" => self.dire_un_reglage(mots.get(1).copied().unwrap_or_default(), json),
            "eval" => {
                let evaluation = self.evaluer(suite);
                reponses::evaluation(&evaluation)
            }
            "repl" => {
                let evaluation = self.evaluer(suite);
                match (&evaluation.valeur, &evaluation.fautes[..]) {
                    (valeur, []) if valeur.is_some() || !evaluation.imprime.is_empty() => {
                        let lignes = evaluation.imprime.iter().chain(valeur);
                        lignes.cloned().collect::<Vec<_>>().join("\n")
                    }
                    _ => reponses::evaluation(&evaluation),
                }
            }
            "dispatch" => {
                let evaluation = self.evaluer(&format!("hl.dispatch({suite})"));
                let reponse = reponses::evaluation(&evaluation);
                if reponse == "ok" || suite.contains('(') {
                    return reponse;
                }
                // Sans doute un ordre à l'ancienne mode.
                format!(
                    "{reponse}\n\n → Note: dispatch in lua is a shorthand for hl.dispatch(...), \
                     your syntax might need to be updated."
                )
            }
            "notify" => self.notifier(&mots),
            "dismissnotify" => match mots.get(1) {
                Some(nombre) if nombre.parse::<i32>().is_err() => "invalid arg 1".into(),
                _ => {
                    self.taire_l_avis();
                    "ok".into()
                }
            },
            "seterror" if mots.len() < 3 => {
                self.taire_l_avis();
                match mots.get(1) {
                    Some(mot) if !mot.contains("dis") => "var 1 not color or disable".into(),
                    _ => "ok".into(),
                }
            }
            "seterror" => {
                let teinte = options::argb(mots[1]).unwrap_or(0xff_e5_48_4d);
                self.aviser(mots[2..].join(" "), rvb(teinte), None);
                "ok".into()
            }
            "switchxkblayout" => self.changer_de_disposition(&mots),
            "getprop" | "decorations" if mots.len() < 2 => "not enough args".into(),
            "decorations" => match self.fenetre_nommee(mots[1]) {
                Some(_) => reponses::decorations(json),
                None => "none".into(),
            },
            "getprop" if mots.len() < 3 => "not enough args".into(),
            "getprop" => match self.fenetre_nommee(mots[1]) {
                Some(suivie) => reponses::propriete(suivie, mots[2], json),
                None => "window not found".into(),
            },
            "kill" => {
                self.a_tuer = true;
                "ok".into()
            }
            "setcursor" => {
                let taille = mots.last().and_then(|mot| mot.parse::<i32>().ok());
                match taille {
                    None => "size not int".into(),
                    Some(..=0) => "size not positive".into(),
                    Some(taille) => {
                        let theme = mots[1..mots.len() - 1].join(" ");
                        // Dans une fenêtre, l'hôte dessine le curseur.
                        if let Some(curseur) = &mut self.curseur {
                            curseur.changer(&theme, taille.unsigned_abs());
                            self.redessiner();
                        }
                        "ok".into()
                    }
                }
            }
            "plugin" => match mots.get(1) {
                None => "not enough args".into(),
                Some(&"list") if json => "[]".into(),
                Some(&"list") => "no plugins loaded".into(),
                Some(_) => reponses::pas_encore("les greffons d'Hyprland", "aucun ticket"),
            },
            "output" if mots.len() < 2 => "not enough args".into(),
            "output" => reponses::pas_encore("créer un écran", "AFF-2"),
            "rollinglog" => reponses::pas_encore("rendre son journal", "voir journalctl"),
            "reloadshaders" if json => "{\"ok\": true}".into(),
            "reloadshaders" => "ok".into(),
            "locked" if json => "\n{\n    \"locked\": false\n}\n".into(),
            "locked" => "false".into(),
            "globalshortcuts" if json => "[]\n".into(),
            "globalshortcuts" => "none".into(),
            // Les courbes et leurs vitesses viendront avec REN-1.
            "animations" if json => "[[\n],\n[\n]]\n".into(),
            "animations" => "animations:\n\n\nbeziers:\n\n".into(),
            "deprecated-config" => reponses::perimes(&self.configuration.regles.ecrans, json),
            "splash" => "Kinesis, là où sont les choses".into(),
            _ => "unknown request".into(),
        }
    }

    fn fenetre_nommee(&self, texte: &str) -> Option<&crate::fenetres::Suivie> {
        let cible = Cible::designee(&texte.into()).ok()?;
        self.trouver_une_fenetre(&cible)
    }

    fn dire_un_reglage(&self, cle: &str, json: bool) -> String {
        let Some(valeur) = self.valeur_de(cle) else {
            return "no such option".into();
        };
        let dite = options::dire(&cle.replace(':', "."), &valeur);
        let posee = self.configuration.est_posee(cle);
        if json {
            let cle = reponses::en_json(cle);
            format!("{{\"option\": {cle}, {}, \"set\": {posee} }}", dite.json)
        } else {
            format!("{}\nset: {posee}", dite.texte)
        }
    }

    /// `notify ICONE MILLISECONDES COULEUR MESSAGE`.
    fn notifier(&mut self, mots: &[&str]) -> String {
        let [_, icone, duree, teinte, message @ ..] = mots else {
            return "not enough args".into();
        };
        if message.is_empty() {
            return "not enough args".into();
        }
        let Ok(icone) = icone.parse::<i32>() else {
            return "invalid arg 1".into();
        };
        let Ok(duree) = duree.parse::<i32>() else {
            return "invalid arg 2".into();
        };
        let Some(teinte) = options::argb(teinte) else {
            return "invalid arg 3".into();
        };
        let message = match message {
            [corps, reste @ ..] if corps.starts_with("fontsize:") => {
                if corps[9..].parse::<f32>().is_err() {
                    return "invalid fontsize kwarg".into();
                }
                reste
            }
            _ => message,
        };
        if message.is_empty() {
            return "not enough args".into();
        }
        // 0 laisse la couleur à l'icône : avertissement, information, conseil,
        // erreur, question, réussite.
        let teintes = [
            [0xff, 0xcc, 0x66],
            [0x80, 0xff, 0xff],
            [0xb3, 0xff, 0xcc],
            [0xff, 0x4d, 0x4d],
            [0xff, 0xcc, 0x99],
            [0x80, 0xff, 0x80],
        ];
        let sienne = usize::try_from(icone).ok().and_then(|i| teintes.get(i));
        let teinte = match sienne {
            Some(sienne) if teinte == 0 => *sienne,
            None if teinte == 0 => [0xec, 0xed, 0xee],
            _ => rvb(teinte),
        };
        let duree = Duration::from_millis(u64::try_from(duree).unwrap_or(0));
        self.aviser(message.join(" "), teinte, Some(duree));
        "ok".into()
    }

    /// `switchxkblayout CLAVIER next|prev|RANG`. Tous les claviers partagent la
    /// même disposition.
    fn changer_de_disposition(&mut self, mots: &[&str]) -> String {
        let (nom, ordre) = (mots.get(1).copied(), mots.get(2).copied());
        let nom = nom.unwrap_or_default().to_lowercase();
        let (_, claviers) = self.ficher_les_peripheriques();
        let connu = matches!(nom.as_str(), "main" | "active" | "current" | "all")
            || claviers.iter().any(|clavier| clavier.nom == nom);
        if !connu {
            return "device not found".into();
        }
        let nombre = self.ficher_la_disposition().nombre;
        let Some(clavier) = self.siege.get_keyboard() else {
            return "no device".into();
        };
        match (ordre, ordre.map(str::parse::<i64>)) {
            (Some("next"), _) => clavier.with_xkb_state(self, |mut xkb| xkb.cycle_next_layout()),
            (Some("prev"), _) => clavier.with_xkb_state(self, |mut xkb| xkb.cycle_prev_layout()),
            (_, Some(Ok(rang))) => match u32::try_from(rang) {
                Ok(rang) if (rang as usize) < nombre => {
                    clavier.with_xkb_state(self, |mut xkb| xkb.set_layout(Layout(rang)));
                }
                _ => return format!("layout idx out of range of {nombre}"),
            },
            _ => return "invalid arg 2".into(),
        }
        "ok".into()
    }
}

fn rvb(argb: u32) -> [u8; 3] {
    let [_, r, g, b] = argb.to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_demandes_se_lisent_comme_chez_hyprland() {
        assert_eq!(lire("j/clients"), (true, "clients"));
        assert_eq!(lire("/eval 1/2"), (false, "eval 1/2"));
        assert_eq!(lire("ja/monitors"), (true, "monitors"));
        assert_eq!(lire("eval 1/2"), (false, "eval 1/2"));
        assert_eq!(lire("clients"), (false, "clients"));
        assert_eq!(couper(r"a ; b\;c;\\;\d"), ["a", "b;c", r"\", r"\d"]);
    }
}
