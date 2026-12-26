//! `hyprctl`, the one Kinesis provides.
//!
//! Kinesis serves the request dialect of Hyprland on the `.socket.sock` of
//! its instance directory; this binary is the program itself, with the same
//! sub-commands, the same flags and the same exit codes as the client of
//! Hyprland 0.57.2. hyprdesk calls it as a subprocess, about twenty times,
//! and its doctor looks for it in the PATH. The help texts are Hyprland's,
//! kept as they are: scripts read them (see CREDITS.md).
//!
//! The same split as Hyprland's client: `instances` and the help are local,
//! `hyprpaper` and `hyprsunset` go to their own sockets, and everything
//! else — `version`, `reload`, `monitors`, `keyword`, `dispatch`… — is
//! transmitted as text to the request socket, flags first, as in
//! `j/monitors`.
//!
//! One deliberate addition, asked by IPC-4: when no
//! `HYPRLAND_INSTANCE_SIGNATURE` names an instance, the most recent
//! directory holding a `.socket.sock` answers, so a bench or a script
//! without the variable still reaches the compositor that runs.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, UNIX_EPOCH};

/// How long a reply may take, as Hyprland's client waits.
const PATIENCE: Duration = Duration::from_secs(5);

const USAGE: &str = r#"usage: hyprctl [flags] <command> [args...|--help]

commands:
    activewindow        → Gets the active window name and its properties
    activeworkspace     → Gets the active workspace and its properties
    animations          → Gets the current config'd info about animations
                          and beziers
    binds               → Lists all registered binds
    clients             → Lists all windows with their properties
    configerrors        → Lists all current config parsing errors
    cursorpos           → Gets the current cursor position in global layout
                          coordinates
    decorations <window_regex> → Lists all decorations and their info
    devices             → Lists all connected keyboards and mice
    dismissnotify [amount] → Dismisses all or up to AMOUNT notifications
    dispatch <dispatcher> [args] → Issue a dispatch to call a keybind
                          dispatcher with arguments
    eval <code>         → Issue a Lua string to execute
    getoption <option>  → Gets the config option status (values)
    globalshortcuts     → Lists all global shortcuts
    hyprpaper ...       → Issue a hyprpaper request
    hyprsunset ...      → Issue a hyprsunset request
    instances           → Lists all running instances of Hyprland with
                          their info
    keyword <name> <value> → Issue a keyword to call a config keyword
                          dynamically
    kill                → Issue a kill to get into a kill mode, where you can
                          kill an app by clicking on it. You can exit it
                          with ESCAPE
    layers              → Lists all the surface layers
    layouts             → Lists all layouts available (including plugin'd ones)
    monitors            → Lists active outputs with their properties,
                          'monitors all' lists active and inactive outputs
    notify ...          → Sends a notification using the built-in Hyprland
                          notification system
    output ...          → Allows you to add and remove fake outputs to your
                          preferred backend
    plugin ...          → Issue a plugin request
    reload [config-only] → Issue a reload to force reload the config. Pass
                          'config-only' to disable monitor reload
    repl [code]         → Enter interactive Lua REPL mode (^D to exit)
                          or issue a Lua string and print the result
    rollinglog          → Prints tail of the log. Also supports -f/--follow
                          option
    setcursor <theme> <size> → Sets the cursor theme and reloads the cursor
                          manager
    seterror <color> <message...> → Sets the hyprctl error string. Color has
                          the same format as in colors in config. Will reset
                          when Hyprland's config is reloaded
    setprop ...         → Sets a window property
    getprop ...         → Gets a window property
    splash              → Get the current splash
    status              → Get internal status information
    switchxkblayout ... → Sets the xkb layout index for a keyboard
    systeminfo          → Get system info
    version             → Prints the hyprland version, meaning flags, commit
                          and branch of build.
    workspacerules      → Lists all workspace rules
    workspaces          → Lists all workspaces with their properties

flags:
    -j                  → Output in JSON
    -r                  → Refresh state after issuing command (e.g. for
                          updating variables)
    --batch             → Execute a batch of commands, separated by ';'
    --instance (-i)     → use a specific instance. Can be either signature or
                          index in hyprctl instances (0, 1, etc)
    --quiet (-q)        → Disable the output of hyprctl

--help:
    Can be used to print command's arguments that did not fit into this page
    (three dots)"#;

const HYPRPAPER_HELP: &str = r#"usage: hyprctl [flags] hyprpaper <request>

requests:
    wallpaper       → Issue a wallpaper to call a config wallpaper dynamically.
                      Arguments are [mon],[path],[fit_mode]. Fit mode is optional.

flags:
    See 'hyprctl --help')"#;

const HYPRSUNSET_HELP: &str = r#"usage: hyprctl [flags] hyprsunset <request>

requests:
    temperature <temp> → Enable blue-light filter
    identity           → Disable blue-light filter
    gamma <gamma>      → Enable gamma filter

flags:
    See 'hyprctl --help')"#;

const NOTIFY_HELP: &str = r#"usage: hyprctl [flags] notify <icon> <time_ms> <color> <message...>

icon:
    Integer of value:
        0       → Warning
        1       → Info
        2       → Hint
        3       → Error
        4       → Confused
        5       → Ok
        6 or -1 → No icon

time_ms:
    Time to display notification in milliseconds

color:
    Notification color. Format is the same as for colors in hyprland.lua. Use
    0 for default color for icon

message:
    Notification message

flags:
    See 'hyprctl --help')"#;

const OUTPUT_HELP: &str = r#"usage: hyprctl [flags] output <create <backend> | remove <name>>

create <backend>:
    Creates new virtual output. Possible values for backend: wayland, x11,
    headless or auto.

remove <name>:
    Removes virtual output. Pass the output's name, as found in
    'hyprctl monitors'

flags:
    See 'hyprctl --help')"#;

const PLUGIN_HELP: &str = r#"usage: hyprctl [flags] plugin <request>

requests:
    load <path>     → Loads a plugin. Path must be absolute
    unload <path>   → Unloads a plugin. Path must be absolute
    list            → Lists all loaded plugins

flags:
    See 'hyprctl --help')"#;

const SETPROP_HELP: &str = r#"usage: hyprctl [flags] setprop <regex> <property> <value> [lock]

regex:
    Regular expression by which a window will be searched

property:
    See the wiki for a list of properties

value:
    Property value

lock:
    Optional argument. If lock is not added, will be unlocked. Locking means a
    dynamic windowrule cannot override this setting.

flags:
    See 'hyprctl --help')"#;

const GETPROP_HELP: &str = r#"usage: hyprctl [flags] getprop <regex> <property>

regex:
    Regular expression by which a window will be searched

property:
    See the wiki for a list of properties

flags:
    See 'hyprctl --help')"#;

const SWITCHXKBLAYOUT_HELP: &str = r#"usage: [flags] switchxkblayout <device> <cmd>

device:
    You can find the device using 'hyprctl devices' command

cmd:
    'next' for next, 'prev' for previous, or ID for a specific one. IDs are
    assigned based on their order in config file (keyboard_layout),
    starting from 0

flags:
    See 'hyprctl --help')"#;

/// A Hyprland instance: what its directory name and its `hyprland.lock` say.
#[derive(Debug)]
struct Instance {
    id: String,
    time: u64,
    pid: u64,
    wl_socket: String,
}

/// Everything a transmitted request needs: the instance to talk to, and
/// whether `-q` asked for silence.
struct Client {
    signature: String,
    quiet: bool,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!("{USAGE}");
        return status(1);
    }

    let mut full_request = String::new();
    let mut flags = String::new();
    let mut json = false;
    let mut need_roll = false;
    let mut quiet = false;
    let mut override_instance = String::new();
    // Nothing after `--` is a flag, even when it starts with a dash.
    let mut parse_args = true;

    let mut rank = 0;
    while rank < args.len() {
        let arg = &args[rank];
        if arg == "--" {
            parse_args = false;
            rank += 1;
            continue;
        }
        // Negative numbers, as `-2` or `-2,`, are words of the request.
        let flag = parse_args
            && arg.starts_with('-')
            && !is_number(arg, true)
            && !is_number(&without_last_letter(arg), true);
        if flag {
            if arg == "-j" && !flags.contains('j') {
                flags.push('j');
                json = true;
            } else if arg == "-r" && !flags.contains('r') {
                flags.push('r');
            } else if arg == "-a" && !flags.contains('a') {
                flags.push('a');
            } else if (arg == "-c" || arg == "--config") && !flags.contains('c') {
                flags.push('c');
            } else if (arg == "-f" || arg == "--follow") && !flags.contains('f') {
                flags.push('f');
                need_roll = true;
            } else if arg == "--batch" {
                full_request = "--batch ".to_owned();
            } else if arg == "--instance" || arg == "-i" {
                rank += 1;
                if rank >= args.len() {
                    println!("{USAGE}");
                    return status(1);
                }
                override_instance = args[rank].clone();
            } else if arg == "-q" || arg == "--quiet" {
                quiet = true;
            } else if arg == "--help" {
                println!("{}", help_of(&args[0]));
                return status(1);
            } else {
                println!("{USAGE}");
                return status(1);
            }
            rank += 1;
            continue;
        }
        full_request.push_str(arg);
        full_request.push(' ');
        rank += 1;
    }

    if full_request.is_empty() {
        println!("{USAGE}");
        return status(1);
    }
    full_request.pop();
    // The flags travel in front of the request, separated by a slash: this
    // is what the compositor reads, as `j/monitors`.
    let full_request = format!("{flags}/{full_request}");

    // `instances` speaks for itself, whatever instance is named.
    if full_request.contains("/instances") {
        instances_request(json, quiet);
        return status(0);
    }

    if need_roll && !full_request.contains("/rollinglog") {
        println!("only 'rollinglog' command supports '--follow' option");
        return status(1);
    }

    let client = match instance_client(&override_instance, quiet) {
        Some(client) => client,
        None => return status(1),
    };

    // The transmitted sub-commands and the least arguments each one wants,
    // in the order Hyprland's client tries them: the first whose name is in
    // the request carries it.
    const TRANSMISES: &[(&str, usize)] = &[
        ("/switchxkblayout", 2),
        ("/seterror", 1),
        ("/setprop", 3),
        ("/plugin", 1),
        ("/dismissnotify", 0),
        ("/notify", 2),
        ("/output", 2),
        ("/setcursor", 1),
        ("/dispatch", 1),
        ("/keyword", 2),
        ("/decorations", 1),
        ("/eval", 1),
    ];

    let code = if full_request.contains("/--batch") {
        client.batch_request(&full_request, json)
    } else if full_request.contains("/hyprpaper") {
        client.request_ipc(".hyprpaper.sock", &full_request)
    } else if full_request.contains("/hyprsunset") {
        client.request_ipc(".hyprsunset.sock", &full_request)
    } else if let Some((_, min_args)) = TRANSMISES
        .iter()
        .find(|(nom, _)| full_request.contains(nom))
    {
        client.request(&full_request, *min_args, false, false)
    } else if full_request.contains("/--help") {
        println!("{USAGE}");
        0
    } else if full_request.contains("/rollinglog") && need_roll {
        client.request(&full_request, 0, true, false)
    } else if let Some(place) = full_request.find("/repl") {
        if full_request.len() > place + 5 {
            client.request(&full_request, 1, false, true)
        } else {
            client.repl()
        }
    } else {
        client.request(&full_request, 0, false, false)
    };
    status(code)
}

/// Which instance the client talks to: the one `-i` names, else
/// `HYPRLAND_INSTANCE_SIGNATURE`, else the most recent directory holding a
/// request socket. `None` when none can be found, word of Hyprland said.
fn instance_client(demandee: &str, quiet: bool) -> Option<Client> {
    let signature = if demandee.contains('_') {
        // A signature, as the names of the instances carry one.
        demandee.to_owned()
    } else if !demandee.is_empty() {
        if !is_number(demandee, false) {
            log("instance invalid\n", quiet);
            return None;
        }
        let Ok(index) = demandee.parse::<i32>() else {
            log("no such instance\n", quiet);
            return None;
        };
        let liste = instances(&runtime_dir());
        match liste.get(usize::try_from(index).unwrap_or(usize::MAX)) {
            Some(instance) => instance.id.clone(),
            None => {
                log("no such instance\n", quiet);
                return None;
            }
        }
    } else if let Some(dite) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
        dite.to_string_lossy().into_owned()
    } else {
        // Kinesis's addition: nothing names an instance, so the most recent
        // directory holding a request socket speaks.
        match newest_with_socket(&runtime_dir()) {
            Some(recente) => recente,
            None => {
                log(
                    "HYPRLAND_INSTANCE_SIGNATURE not set! (is hyprland running?)\n",
                    quiet,
                );
                return None;
            }
        }
    };
    Some(Client { signature, quiet })
}

/// The exit code, as the shell reads it: the low byte of Hyprland's, so its
/// `-1` for too few arguments comes out as 255.
fn status(code: i32) -> ExitCode {
    ExitCode::from((code & 0xff) as u8)
}

/// Which help text `--help` tells: the one of the sub-command in front, as
/// Hyprland's client does with its first argument.
fn help_of(premier: &str) -> &'static str {
    match premier {
        "hyprpaper" => HYPRPAPER_HELP,
        "hyprsunset" => HYPRSUNSET_HELP,
        "notify" => NOTIFY_HELP,
        "output" => OUTPUT_HELP,
        "plugin" => PLUGIN_HELP,
        "setprop" => SETPROP_HELP,
        "getprop" => GETPROP_HELP,
        "switchxkblayout" => SWITCHXKBLAYOUT_HELP,
        _ => USAGE,
    }
}

/// Where the instances live: `$XDG_RUNTIME_DIR/hypr`, as Hyprland's client
/// sees it.
fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => Path::new(&dir).join("hypr"),
        None => Path::new("/run/user").join(uid().to_string()).join("hypr"),
    }
}

/// The real user id: the owner of what `/proc/self` points to.
fn uid() -> u32 {
    fs::metadata("/proc/self").map_or(0, |meta| meta.uid())
}

/// The instances that run, oldest first: directories named the way Hyprland
/// names them, holding a lock file of two lines, and a live process.
fn instances(racine: &Path) -> Vec<Instance> {
    let Ok(entries) = fs::read_dir(racine) else {
        return Vec::new();
    };
    let mut liste: Vec<Instance> = entries
        .filter_map(Result::ok)
        .filter_map(parse_instance)
        .filter(|instance| Path::new(&format!("/proc/{}", instance.pid)).exists())
        .collect();
    liste.sort_by_key(|instance| instance.time);
    liste
}

/// One directory of the runtime root, if it names an instance the way
/// Hyprland does: `anything_time_pid`, with a lock file holding the pid,
/// then the Wayland socket, and nothing more.
fn parse_instance(entry: fs::DirEntry) -> Option<Instance> {
    if !entry.file_type().ok()?.is_dir() {
        return None;
    }
    let id = entry.file_name().to_string_lossy().into_owned();
    let premier = id.find('_')?;
    let dernier = id.rfind('_')?;
    if dernier <= premier {
        return None;
    }
    let time = id[premier + 1..dernier].parse::<u64>().ok()?;
    let lock = fs::read_to_string(entry.path().join("hyprland.lock")).ok()?;
    let mut lignes = lock.lines();
    let pid = lignes.next()?.parse::<u64>().ok()?;
    let wl_socket = lignes.next()?.to_owned();
    if let Some(troisieme) = lignes.next()
        && !troisieme.is_empty()
    {
        return None;
    }
    Some(Instance {
        id,
        time,
        pid,
        wl_socket,
    })
}

/// Nothing names an instance: the most recent directory with a request
/// socket answers.
fn newest_with_socket(racine: &Path) -> Option<String> {
    fs::read_dir(racine)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join(".socket.sock").exists())
        .max_by_key(|entry| {
            entry
                .path()
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(UNIX_EPOCH)
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
}

/// `instances`: what runs, read from the runtime root, without talking to
/// any of them.
fn instances_request(json: bool, quiet: bool) {
    let mut result = String::new();
    let liste = instances(&runtime_dir());
    if !json {
        for instance in &liste {
            result.push_str(&format!(
                "instance {}:\n\ttime: {}\n\tpid: {}\n\twl socket: {}\n\n",
                instance.id, instance.time, instance.pid, instance.wl_socket
            ));
        }
    } else {
        result += "[";
        for instance in &liste {
            result.push_str(&format!(
                "\n{{\n    \"instance\": \"{}\",\n    \"time\": {},\n    \"pid\": {},\n    \"wl_socket\": \"{}\"\n}},",
                instance.id, instance.time, instance.pid, instance.wl_socket
            ));
        }
        result.pop();
        result += "\n]";
    }
    log(&format!("{result}\n"), quiet);
}

/// Hyprland's client reads a number as digits with one leading dash and,
/// when floats are allowed, at most one dot: `-2`, `-2,` (without its last
/// letter), `-2.5` and `-2.` pass, `-`, `--5`, `-2.5.5` and `-i` do not —
/// the words of the request, not flags.
fn is_number(texte: &str, floats: bool) -> bool {
    let corps = texte.strip_prefix('-').unwrap_or(texte);
    if corps.is_empty() {
        return false;
    }
    if floats {
        return corps.chars().all(|c| c.is_ascii_digit() || c == '.')
            && corps.matches('.').count() <= 1;
    }
    corps.chars().all(|c| c.is_ascii_digit())
}

/// The word without its last letter, as Hyprland's check of `-2,` reads it.
fn without_last_letter(mot: &str) -> String {
    mot.chars()
        .take(mot.chars().count().saturating_sub(1))
        .collect()
}

/// The rewrite of a JSON batch: `;` followed by blanks becomes `;j/`, and
/// the first command gets its prefix too.
fn json_batch(commandes: &str) -> String {
    let mut reecrites = String::new();
    let mut lettres = commandes.chars().peekable();
    while let Some(lettre) = lettres.next() {
        if lettre == ';' {
            reecrites.push_str(";j/");
            while lettres.peek().is_some_and(|lettre| lettre.is_whitespace()) {
                lettres.next();
            }
        } else {
            reecrites.push(lettre);
        }
    }
    format!("j/{reecrites}")
}

/// Everything Hyprland's client says but its help texts: `-q` silences it.
fn log(texte: &str, quiet: bool) {
    if !quiet {
        println!("{texte}");
    }
}

impl Client {
    fn log(&self, texte: &str) {
        log(texte, self.quiet);
    }

    /// Sends the request as text, reads the reply until the compositor
    /// closes the stream, prints it. The exit codes are Hyprland's: 1 to 6
    /// for the local faults, 7 for a reply starting with `error:`, 8 for an
    /// incomplete Lua line, and too few arguments as 255.
    fn request(&self, demande: &str, min_args: usize, need_roll: bool, is_repl: bool) -> i32 {
        if demande.matches(' ').count() < min_args {
            self.log(&format!(
                "Not enough arguments in '{demande}', expected at least {min_args}"
            ));
            return 255;
        }
        let chemin = runtime_dir().join(&self.signature).join(".socket.sock");
        // A socket that cannot even be opened is a connect fault, like the
        // (4) of Hyprland's client.
        let mut flux = match UnixStream::connect(&chemin) {
            Ok(flux) => flux,
            Err(_) => {
                self.log(&format!("Couldn't connect to {}. (4)", chemin.display()));
                return 4;
            }
        };
        if flux.set_read_timeout(Some(PATIENCE)).is_err() {
            self.log("Couldn't set socket timeout (2)");
            return 2;
        }
        if flux.write_all(demande.as_bytes()).is_err() {
            self.log("Couldn't write (5)");
            return 5;
        }
        if need_roll {
            return rolling_read(flux);
        }
        let mut reponse = Vec::new();
        let mut morceau = [0; 8192];
        loop {
            match flux.read(&mut morceau) {
                Ok(0) => break,
                Ok(lus) => reponse.extend_from_slice(&morceau[..lus]),
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => {
                    self.log("Hyprland IPC didn't respond in time\n");
                    self.log("Couldn't read (6)");
                    return 6;
                }
                Err(_) => {
                    self.log("Couldn't read (6)");
                    return 6;
                }
            }
        }
        let reponse = String::from_utf8_lossy(&reponse).into_owned();
        if is_repl && reponse.starts_with("error: 3 ") && reponse.ends_with("<eof>") {
            return 8;
        }
        self.log(&reponse);
        if reponse.starts_with("error:") {
            return 7;
        }
        0
    }

    /// `--batch`: the commands, separated by `;`, go in one request that the
    /// compositor splits. JSON wanted, each one gets its `j/` prefix, as
    /// Hyprland's client writes it.
    fn batch_request(&self, demande: &str, json: bool) -> i32 {
        let commandes = match demande.split_once(' ') {
            Some((_, suite)) => suite,
            None => demande,
        };
        let lot = if json {
            json_batch(commandes)
        } else {
            commandes.to_owned()
        };
        self.request(&format!("[[BATCH]]{lot}"), 0, false, false)
    }

    /// `hyprpaper` and `hyprsunset` hold their own socket in the instance
    /// directory: one line goes there, one read comes back.
    fn request_ipc(&self, socket: &str, demande: &str) -> i32 {
        if self.signature.is_empty() {
            self.log("HYPRLAND_INSTANCE_SIGNATURE was not set! (Is Hyprland running?)");
            return 2;
        }
        let chemin = runtime_dir().join(&self.signature).join(socket);
        let mut flux = match UnixStream::connect(&chemin) {
            Ok(flux) => flux,
            Err(_) => {
                self.log(&format!("Couldn't connect to {}. (3)", chemin.display()));
                return 3;
            }
        };
        // The flags then the sub-command word go away: only the request
        // stays, as Hyprland's client sends it.
        let reste = demande.split_once('/').map_or(demande, |(_, reste)| reste);
        let reste = reste.split_once(' ').map_or(reste, |(_, reste)| reste);
        if flux.write_all(reste.as_bytes()).is_err() {
            self.log("Couldn't write (4)");
            return 4;
        }
        let mut morceau = [0; 8192];
        let lus = loop {
            match flux.read(&mut morceau) {
                Ok(lus) => break lus,
                Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
                Err(_) => {
                    self.log("Couldn't read (5)");
                    return 5;
                }
            }
        };
        self.log(&String::from_utf8_lossy(&morceau[..lus]));
        0
    }

    /// `repl` alone: a loop of lines, each one a request. Hyprland's client
    /// edits its lines with readline; ours reads them plainly, and keeps the
    /// composition going while the compositor sees an incomplete Lua line.
    fn repl(&self) -> i32 {
        let mut composition = String::new();
        let mut suite = false;
        let mut code = 0;
        loop {
            print!("{}", if suite { ">> " } else { "> " });
            let _ = std::io::stdout().flush();
            let mut lue = String::new();
            match std::io::stdin().read_line(&mut lue) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let lue = lue.trim_end_matches(['\n', '\r']);
            if suite {
                composition.push('\n');
                composition.push_str(lue);
            } else {
                composition.clear();
                composition.push_str(lue);
            }
            if !composition.is_empty() {
                code = self.request(&format!("/repl {composition}"), 0, false, true);
                suite = code == 8;
            }
        }
        code
    }
}

/// `--follow`: the chunks go out as they come, until the compositor closes
/// the stream. Hyprland's client answers Ctrl-C with a note and a clean
/// exit; ours dies of the signal, like any reader — a deviation without
/// consequence for hyprdesk, which never follows.
fn rolling_read(mut flux: UnixStream) -> i32 {
    println!("[hyprctl] reading from socket following up log:");
    let mut morceau = [0; 8192];
    loop {
        match flux.read(&mut morceau) {
            Ok(0) => return 0,
            Ok(lus) => println!("{}", String::from_utf8_lossy(&morceau[..lus])),
            Err(erreur) if erreur.kind() == ErrorKind::Interrupted => {}
            Err(erreur) if erreur.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(erreur) => {
                println!(
                    "Couldn't read (5): {}: {}",
                    erreur,
                    erreur.raw_os_error().unwrap_or(0)
                );
                return 5;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_batch_marks_each_command() {
        // The blank before the semicolon stays, the ones after it go away:
        // this is what the replacement of Hyprland's client keeps.
        assert_eq!(
            json_batch("submap ; getoption general:border_size"),
            "j/submap ;j/getoption general:border_size"
        );
        assert_eq!(json_batch("a;;b"), "j/a;j/;j/b");
        assert_eq!(json_batch(""), "j/");
    }

    #[test]
    fn the_numbers_of_the_flags_are_read_like_hyprland_ones() {
        for nombre in ["-2", "2", "-2.5", "-2.", "2.5"] {
            assert!(is_number(nombre, true), "{nombre}");
        }
        for autre in ["-", "--5", "-2,", "-2.5.5", "-i", "", "abc"] {
            assert!(!is_number(autre, true), "{autre}");
        }
        for entier in ["2", "-2"] {
            assert!(is_number(entier, false), "{entier}");
        }
        for flottant in ["2.5", "-2.", "1.5", "-"] {
            assert!(!is_number(flottant, false), "{flottant}");
        }
    }

    #[test]
    fn an_instance_is_read_from_its_name_and_its_lock() {
        let racine = std::env::temp_dir().join(format!("hyprctl-{}-essai", std::process::id()));
        let _ = fs::remove_dir_all(&racine);
        let vivante = racine.join("signe_1700000000_123");
        fs::create_dir_all(&vivante).unwrap();
        fs::write(
            vivante.join("hyprland.lock"),
            format!("{}\nwayland-1\n", std::process::id()),
        )
        .unwrap();
        // A directory that names nothing, a lock with too many lines.
        let muette = racine.join("kinesis-123");
        fs::create_dir_all(&muette).unwrap();
        let trop = racine.join("signe_1700000001_124");
        fs::create_dir_all(&trop).unwrap();
        fs::write(trop.join("hyprland.lock"), "124\nwayland-1\nencore\n").unwrap();

        let liste = instances(&racine);
        assert_eq!(liste.len(), 1, "{liste:?}");
        assert_eq!(liste[0].id, "signe_1700000000_123");
        assert_eq!(liste[0].time, 1700000000);
        assert_eq!(liste[0].pid, u64::from(std::process::id()));
        assert_eq!(liste[0].wl_socket, "wayland-1");
        fs::remove_dir_all(&racine).unwrap();
    }

    #[test]
    fn the_newest_directory_with_a_socket_is_taken() {
        let racine = std::env::temp_dir().join(format!("hyprctl-{}-recente", std::process::id()));
        let _ = fs::remove_dir_all(&racine);
        let vieille = racine.join("signe_1_1");
        fs::create_dir_all(&vieille).unwrap();
        fs::write(vieille.join(".socket.sock"), "").unwrap();
        // Les dates de modification avancent par tick: une pause pour que
        // la seconde création soit vraiment la plus récente, même quand le
        // processeur sert plusieurs paquets à la fois.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let recente = racine.join("signe_2_2");
        fs::create_dir_all(&recente).unwrap();
        fs::write(recente.join(".socket.sock"), "").unwrap();
        assert_eq!(newest_with_socket(&racine).as_deref(), Some("signe_2_2"));
        assert_eq!(newest_with_socket(&racine.join("absente")), None);
        fs::remove_dir_all(&racine).unwrap();
    }
}
