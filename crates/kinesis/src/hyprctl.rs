//! The request socket of Hyprland, for `hyprctl` and the programs that talk
//! to it. A request arrives whole, its answer follows, and the stream closes.
//!
//! The answers have the words and the shape of those of Hyprland 0.57.2; a
//! real Hyprland checks them in `tests/essais/hyprctl.rs`.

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

/// Beyond this, it is not a request: we cut.
const DEMANDE_MAX: usize = 1 << 20;
/// What separates the answers of a batch.
const ENTRE_REPONSES: &str = "\n\n\n";

/// The directory where `hyprctl` finds us, erased at the end.
pub struct Maison {
    dossier: PathBuf,
}

impl Maison {
    /// What the launched programs receive in
    /// `HYPRLAND_INSTANCE_SIGNATURE`.
    pub fn signature(&self) -> &std::ffi::OsStr {
        self.dossier.file_name().unwrap_or_default()
    }

    /// Says which card makes the images (QUO-17): one line, its node. The
    /// desktop draws on the same one, and has no other way to know it than
    /// the journal of Hyprland, which we do not write.
    pub fn name_card(&self, noeud: &Path) -> std::io::Result<()> {
        fs::write(self.dossier.join("carte"), format!("{}\n", noeud.display()))
    }

    /// The directory of the instance, where the event socket lives too.
    pub fn directory(&self) -> &Path {
        &self.dossier
    }
}

impl Drop for Maison {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Opens the socket and serves the requests without ever blocking the loop.
pub fn listen_hyprctl(boucle: &EventLoop<'static, Kinesis>, kinesis: &Kinesis) -> Result<Maison> {
    let racine = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR absent")?;
    let racine = Path::new(&racine).join("hypr");
    cleanup_stale(&racine);
    let pid = std::process::id();
    let en_session = kinesis.acces.is_some();
    let nom = if en_session {
        let date = SystemTime::now().duration_since(UNIX_EPOCH);
        format!("kinesis_{}_{pid}", date.unwrap_or_default().as_secs())
    } else {
        // Without a date, `hyprctl` does not count it among the Hyprlands: in
        // a window, Kinesis must not answer in the place of the user's one.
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
        // Other programs take the most recent directory.
        fs::File::open(&maison.dossier)?.set_modified(UNIX_EPOCH)?;
    }
    let poignee = boucle.handle();
    boucle
        .handle()
        .insert_source(
            Generic::new(ecoute, Interest::READ, Mode::Level),
            move |_, ecoute, _| {
                while let Ok((flux, _)) = ecoute.accept() {
                    if let Err(erreur) = receive_request(&poignee, flux) {
                        warn!("hyprctl : {erreur:#}");
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(maison)
}

/// Erases the directories of the Kinesis that stopped too fast to do it
/// themselves.
fn cleanup_stale(racine: &Path) {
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

/// Reads a request. Nothing marks its end: it fits in what arrived.
fn receive_request(poignee: &LoopHandle<'static, Kinesis>, flux: UnixStream) -> Result<()> {
    // Whoever speaks, the system says it: it is the one that will sign what it
    // writes.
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
                    kinesis.advance_exchange(Echange::new(flux, &demande));
                    kinesis.qui_ecrit = None;
                }
                Ok(PostAction::Remove)
            },
        )
        .map_err(|erreur| erreur.error)?;
    Ok(())
}

/// A request being served: what remains to be done, and what we answered.
pub struct Echange {
    flux: UnixStream,
    reste: VecDeque<String>,
    reponses: Vec<String>,
}

impl Echange {
    fn new(flux: UnixStream, demande: &str) -> Self {
        let reste = match demande.strip_prefix("[[BATCH]]") {
            Some(lot) => split_batch(lot),
            None => [demande.to_owned()].into(),
        };
        Self {
            flux,
            reste,
            reponses: Vec::new(),
        }
    }

    fn finish(self, boucle: &LoopHandle<'static, Kinesis>) {
        write_response(boucle, self.flux, self.reponses.join(ENTRE_REPONSES));
    }
}

/// The requests of a batch. `\;` is a semicolon, `\\` a backslash.
fn split_batch(lot: &str) -> VecDeque<String> {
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

/// Writes an answer, several times if whoever reads it is slow.
fn write_response(boucle: &LoopHandle<'static, Kinesis>, flux: UnixStream, reponse: String) {
    let mut reste = VecDeque::from(reponse.into_bytes());
    // True if we must come back to it. A requester gone is not our business.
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

/// Those we recognize by their whole name.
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
    // Ours alone: what `kinesis.get_islands()` says to a script.
    "islands",
];

/// Those of which only the beginning counts, in the order Hyprland tries
/// them.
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

/// A request, and whether JSON is wanted: `j/clients`.
fn parse_request(demande: &str) -> (bool, &str) {
    match demande.split_once('/') {
        Some((marques, reste)) if !marques.contains(' ') => (marques.contains('j'), reste),
        // The slash belongs to the request.
        _ => {
            let premier = demande.split(' ').next().unwrap_or_default();
            (demande.contains('/') && premier.contains('j'), demande)
        }
    }
}

impl Kinesis {
    /// Advances an exchange up to its answer, or up to what makes it wait.
    fn advance_exchange(&mut self, mut echange: Echange) {
        while let Some(demande) = echange.reste.pop_front() {
            let (json, demande) = parse_request(&demande);
            let nom = ENTIERES.iter().find(|nom| **nom == demande);
            let nom = nom.or_else(|| DEBUTS.iter().find(|nom| demande.starts_with(**nom)));
            if nom == Some(&"reload") {
                echange.reponses.push("ok".into());
                if self.reload_config() {
                    // Whoever asks it wants to find it in place.
                    self.en_attente.push(echange);
                    return;
                }
                continue;
            }
            let reponse = nom.map(|nom| self.answer_hyprctl(nom, demande, json));
            let reponse = reponse.unwrap_or_else(|| "unknown request".into());
            echange.reponses.push(reponse);
        }
        echange.finish(&self.boucle);
    }

    /// The configuration was just re-read: those who asked it learn it.
    pub fn serve_waiting(&mut self) {
        for echange in std::mem::take(&mut self.en_attente) {
            self.advance_exchange(echange);
        }
    }

    fn answer_hyprctl(&mut self, nom: &str, demande: &str, json: bool) -> String {
        // Like Hyprland: the name, then words.
        let mots: Vec<&str> = demande.split(' ').filter(|mot| !mot.is_empty()).collect();
        let suite = demande.split_once(' ').map_or(demande, |(_, suite)| suite);
        match nom {
            "clients" => {
                let fiches: Vec<_> = self.describe_windows().collect();
                reponses::windows_text(&fiches, json)
            }
            "activewindow" => {
                let active = self
                    .active_window()
                    .and_then(|active| self.describe_window(active));
                reponses::active_text(active.as_ref(), json)
            }
            "workspaces" => {
                let fiches: Vec<_> = self.describe_screens().collect();
                reponses::screens_text(&fiches, json)
            }
            "activeworkspace" => {
                let fiche = self.describe_screen(self.active_number());
                reponses::screen_text(&fiche, json)
            }
            "islands" => self.islands_json(),
            "workspacerules" => {
                reponses::screen_rules_text(&self.configuration.regles.ecrans, json)
            }
            "monitors" if mots.len() > 2 => "too many args".into(),
            "monitors" => reponses::monitors_text(&self.describe_monitors(), json),
            "layers" => {
                let sorties = self.sorties.iter().enumerate();
                let couches: Vec<_> = sorties
                    .map(|(rang, une)| (une.nom(), self.describe_layers(rang)))
                    .collect();
                reponses::layers_text(json, &couches)
            }
            "devices" => {
                let (souris, claviers) = self.describe_devices();
                let disposition = self.describe_layout();
                let reglages = ["rules", "model", "layout", "variant", "options"]
                    .map(|nom| self.value_of(&format!("input.kb_{nom}")))
                    .map(|valeur| {
                        valeur.map_or(String::new(), |v| v.as_text().unwrap_or("").into())
                    });
                let tactiles = self.describe_touchscreens();
                let noms = [souris, tactiles];
                reponses::devices_text(&noms, &claviers, &reglages, &disposition, json)
            }
            "binds" => reponses::shortcuts_text(&self.configuration.raccourcis, json),
            "cursorpos" => {
                let souris = self.mouse_in_layout();
                reponses::mouse_text(souris.x.floor() as i32, souris.y.floor() as i32, json)
            }
            "version" => reponses::version_text(json),
            "systeminfo" => reponses::machine_text(),
            "status" => reponses::status_text(self.surface.backend_name(), json),
            "submap" => reponses::submode_text(&self.sous_mode, json),
            "configerrors" => reponses::faults_text(&self.fautes, json),
            "descriptions" => reponses::settings_descriptions(&self.configuration),
            "getoption" => self.answer_option(mots.get(1).copied().unwrap_or_default(), json),
            "eval" => {
                let evaluation = self.evaluate(suite);
                reponses::evaluation_text(&evaluation)
            }
            "repl" => {
                let evaluation = self.evaluate(suite);
                match (&evaluation.valeur, &evaluation.fautes[..]) {
                    (valeur, []) if valeur.is_some() || !evaluation.imprime.is_empty() => {
                        let lignes = evaluation.imprime.iter().chain(valeur);
                        lignes.cloned().collect::<Vec<_>>().join("\n")
                    }
                    _ => reponses::evaluation_text(&evaluation),
                }
            }
            "dispatch" => {
                let evaluation = self.evaluate(&format!("hl.dispatch({suite})"));
                let reponse = reponses::evaluation_text(&evaluation);
                if reponse == "ok" || suite.contains('(') {
                    return reponse;
                }
                // Probably an order of the old fashion.
                format!(
                    "{reponse}\n\n → Note: dispatch in lua is a shorthand for hl.dispatch(...), \
                     your syntax might need to be updated."
                )
            }
            "notify" => self.notify(&mots),
            "dismissnotify" => match mots.get(1) {
                Some(nombre) if nombre.parse::<i32>().is_err() => "invalid arg 1".into(),
                _ => {
                    self.clear_notice();
                    "ok".into()
                }
            },
            "seterror" if mots.len() < 3 => {
                self.clear_notice();
                match mots.get(1) {
                    Some(mot) if !mot.contains("dis") => "var 1 not color or disable".into(),
                    _ => "ok".into(),
                }
            }
            "seterror" => {
                let teinte = options::argb(mots[1]).unwrap_or(0xff_e5_48_4d);
                self.show_notice(mots[2..].join(" "), rgb_of(teinte), None);
                "ok".into()
            }
            "switchxkblayout" => self.switch_layout(&mots),
            "getprop" | "decorations" if mots.len() < 2 => "not enough args".into(),
            "decorations" => match self.named_window(mots[1]) {
                Some(_) => reponses::decorations_text(json),
                None => "none".into(),
            },
            "getprop" if mots.len() < 3 => "not enough args".into(),
            "getprop" => match self.named_window(mots[1]) {
                Some(suivie) => reponses::property_text(suivie, mots[2], json),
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
                        // In a window, the host draws the cursor.
                        if let Some(curseur) = &mut self.curseur {
                            curseur.switch_theme(&theme, taille.unsigned_abs());
                            self.redraw();
                        }
                        "ok".into()
                    }
                }
            }
            "plugin" => match mots.get(1) {
                None => "not enough args".into(),
                Some(&"list") if json => "[]".into(),
                Some(&"list") => "no plugins loaded".into(),
                Some(_) => reponses::not_yet("les greffons d'Hyprland", "aucun ticket"),
            },
            "output" if mots.len() < 2 => "not enough args".into(),
            "output" => reponses::not_yet("créer un écran", "AFF-2"),
            "rollinglog" => reponses::not_yet("rendre son journal", "voir journalctl"),
            "reloadshaders" if json => "{\"ok\": true}".into(),
            "reloadshaders" => "ok".into(),
            "locked" if json => "\n{\n    \"locked\": false\n}\n".into(),
            "locked" => "false".into(),
            "globalshortcuts" if json => "[]\n".into(),
            "globalshortcuts" => "none".into(),
            // The curves and their speeds will come with REN-1.
            "animations" if json => "[[\n],\n[\n]]\n".into(),
            "animations" => "animations:\n\n\nbeziers:\n\n".into(),
            "deprecated-config" => {
                reponses::deprecated_text(&self.configuration.regles.ecrans, json)
            }
            "splash" => "Kinesis, là où sont les choses".into(),
            _ => "unknown request".into(),
        }
    }

    fn named_window(&self, texte: &str) -> Option<&crate::fenetres::Suivie> {
        let cible = Cible::designated(&texte.into()).ok()?;
        self.find_window(&cible)
    }

    fn answer_option(&self, cle: &str, json: bool) -> String {
        let Some(valeur) = self.value_of(cle) else {
            return "no such option".into();
        };
        let dite = options::as_getoption(&cle.replace(':', "."), &valeur);
        let posee = self.configuration.is_set(cle);
        if json {
            let cle = reponses::json_string(cle);
            format!("{{\"option\": {cle}, {}, \"set\": {posee} }}", dite.json)
        } else {
            format!("{}\nset: {posee}", dite.texte)
        }
    }

    /// `notify ICONE MILLISECONDES COULEUR MESSAGE`.
    fn notify(&mut self, mots: &[&str]) -> String {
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
        // 0 leaves the color to the icon: warning, information, hint, error,
        // question, success.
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
            _ => rgb_of(teinte),
        };
        let duree = Duration::from_millis(u64::try_from(duree).unwrap_or(0));
        self.show_notice(message.join(" "), teinte, Some(duree));
        "ok".into()
    }

    /// `switchxkblayout CLAVIER next|prev|RANG`. All the keyboards share the
    /// same keymap.
    fn switch_layout(&mut self, mots: &[&str]) -> String {
        let (nom, ordre) = (mots.get(1).copied(), mots.get(2).copied());
        let nom = nom.unwrap_or_default().to_lowercase();
        let (_, claviers) = self.describe_devices();
        let connu = matches!(nom.as_str(), "main" | "active" | "current" | "all")
            || claviers.iter().any(|clavier| clavier.nom == nom);
        if !connu {
            return "device not found".into();
        }
        let nombre = self.describe_layout().nombre;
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

fn rgb_of(argb: u32) -> [u8; 3] {
    let [_, r, g, b] = argb.to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_demandes_se_lisent_comme_chez_hyprland() {
        assert_eq!(parse_request("j/clients"), (true, "clients"));
        assert_eq!(parse_request("/eval 1/2"), (false, "eval 1/2"));
        assert_eq!(parse_request("ja/monitors"), (true, "monitors"));
        assert_eq!(parse_request("eval 1/2"), (false, "eval 1/2"));
        assert_eq!(parse_request("clients"), (false, "clients"));
        assert_eq!(split_batch(r"a ; b\;c;\\;\d"), ["a", "b;c", r"\", r"\d"]);
    }
}
