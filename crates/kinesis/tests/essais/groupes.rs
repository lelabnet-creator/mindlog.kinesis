//! The tabbed groups and the special workspaces, played in Kinesis itself:
//! one window visible, the others behind it; a hidden workspace that holds
//! its windows and gives them back.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use kinesis_banc::{Fenetre, Taille};
use kinesis_ipc::{Demande, Reponse};

use crate::banc::{Banc, wait_for};

/// Opens a tiled window: it takes the size it is given.
pub(crate) fn tuilee(banc: &Banc, nom: &str) -> Fenetre {
    let fenetre = Fenetre::open(
        &banc.dossier.join("wayland-1"),
        nom,
        Taille::Suivie(400, 300),
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(150));
    fenetre
}

/// Kinesis's request socket, as `hyprctl` uses it.
pub(crate) struct Instance(PathBuf);

impl Instance {
    pub(crate) fn from_kinesis(dossier: &Path) -> Self {
        let mut instances = fs::read_dir(dossier.join("hypr")).unwrap().flatten();
        let instance = instances
            .find(|instance| {
                instance
                    .file_name()
                    .to_string_lossy()
                    .starts_with("kinesis")
            })
            .unwrap();
        Self(instance.path())
    }

    pub(crate) fn request(&self, demande: &str) -> String {
        let mut flux = UnixStream::connect(self.0.join(".socket.sock")).unwrap();
        flux.write_all(demande.as_bytes()).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reponse = String::new();
        flux.read_to_string(&mut reponse).unwrap();
        reponse
    }

    /// The windows, as JSON, with what says each one.
    fn clients(&self) -> Vec<Value> {
        let reponse = self.request("j/clients");
        serde_json::from_str(&reponse).unwrap()
    }

    fn ouvre(&self, quoi: &str) {
        assert_eq!(
            self.request(&format!("dispatch {quoi}")),
            "ok",
            "{quoi} refuse"
        );
    }
}

/// The classes of the windows still there, and how many of them.
fn classes(fenetres: &[Value]) -> Vec<String> {
    fenetres
        .iter()
        .filter(|fenetre| fenetre["mapped"].as_bool().unwrap_or(false))
        .map(|fenetre| fenetre["class"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The group of this window, as the addresses it is tabbed with.
fn groupe(fenetre: &Value) -> Vec<String> {
    fenetre["grouped"]
        .as_array()
        .map(|membres| {
            membres
                .iter()
                .map(|adresse| adresse.as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn un_groupe_tient_ses_fenetres_et_les_rend() {
    let banc = Banc::new();
    let kinesis = Instance::from_kinesis(&banc.dossier);
    let _a = tuilee(&banc, "a");
    let _b = tuilee(&banc, "b");
    wait_for("les fenêtres", || kinesis.clients().len() == 2);

    // The group opens around the focused one: one tile, one window visible.
    kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
    kinesis.ouvre("hl.dsp.group.toggle()");
    let fenetres = kinesis.clients();
    assert_eq!(classes(&fenetres), ["a", "b"], "rien n'est perdu");
    let a = fenetres
        .iter()
        .find(|fenetre| fenetre["class"] == "a")
        .unwrap();
    let b = fenetres
        .iter()
        .find(|fenetre| fenetre["class"] == "b")
        .unwrap();
    let groupe_a = groupe(a);
    assert_eq!(groupe_a.len(), 1, "a fait un groupe seul : {groupe_a:?}");
    assert_eq!(a["visible"], true, "a se voit");
    assert_eq!(groupe(b), Vec::<String>::new(), "b est à part");
    let adresse_a = a["address"].as_str().unwrap().to_owned();

    // b joins the group of a: one visible, one behind it.
    kinesis.ouvre("hl.dsp.focus({ direction = \"right\" })");
    kinesis.ouvre("hl.dsp.window.move({ into_group = \"left\" })");
    let fenetres = kinesis.clients();
    let a = fenetres.iter().find(|f| f["class"] == "a").unwrap();
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    let membres = groupe(a);
    assert_eq!(membres.len(), 2, "deux fenêtres tablées : {membres:?}");
    assert_eq!(groupe(b), membres, "b voit le même groupe");
    assert_eq!(b["visible"], true, "b vient d'arriver, il se voit");
    assert_eq!(a["visible"], false, "a est derrière b");
    // Their place: the tile is one, the two tell it.
    assert_eq!(a["at"], b["at"], "même tuile");
    assert_eq!(a["size"], b["size"], "même tuile");
    // The workspaces count one: the layout sees one occupant.
    let espaces: Value = serde_json::from_str(&kinesis.request("j/workspaces")).unwrap();
    assert_eq!(espaces[0]["windows"], 1, "un occupant, pas deux");

    // The cycle shows the other one, and the keyboard follows.
    kinesis.ouvre("hl.dsp.group.next()");
    let fenetres = kinesis.clients();
    let a = fenetres.iter().find(|f| f["class"] == "a").unwrap();
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(a["visible"], true, "a passe devant");
    assert_eq!(b["visible"], false);
    let active: Value = serde_json::from_str(&kinesis.request("j/activewindow")).unwrap();
    assert_eq!(active["class"], "a", "le clavier suit l'onglet montré");
    kinesis.ouvre("hl.dsp.group.prev()");
    let active: Value = serde_json::from_str(&kinesis.request("j/activewindow")).unwrap();
    assert_eq!(active["class"], "b");
    assert_eq!(classes(&kinesis.clients()).len(), 2, "rien n'est perdu");

    // The global lock refuses a newcomer.
    kinesis.ouvre("hl.dsp.group.lock({ all = true })");
    let _c = tuilee(&banc, "c");
    wait_for("c est là", || kinesis.clients().len() == 3);
    let fenetres = kinesis.clients();
    let c = fenetres.iter().find(|f| f["class"] == "c").unwrap();
    assert_eq!(
        groupe(c),
        Vec::<String>::new(),
        "verrouillé, c reste à part"
    );
    assert_eq!(classes(&kinesis.clients()).len(), 3);
    kinesis.ouvre("hl.dsp.group.lock({ all = true })");

    // b leaves the group, and comes back next to it: the two are visible.
    // c took the keyboard when it opened: it goes back to b first.
    kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
    kinesis.ouvre("hl.dsp.window.move({ out_of_group = \"right\" })");
    let fenetres = kinesis.clients();
    let a = fenetres.iter().find(|f| f["class"] == "a").unwrap();
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(
        groupe(a),
        [adresse_a.as_str()],
        "a reste seule dans le sien"
    );
    assert_eq!(groupe(b), Vec::<String>::new(), "b est sortie");
    assert_eq!(a["visible"], true);
    assert_eq!(b["visible"], true);
    assert_ne!(a["at"], b["at"], "chacune sa tuile");
    assert_eq!(classes(&kinesis.clients()).len(), 3, "rien n'est perdu");

    // The group closes around a: everyone tiles again, nothing is lost. The
    // tile was higher than wide: b came out under a.
    kinesis.ouvre("hl.dsp.focus({ direction = \"up\" })");
    kinesis.ouvre("hl.dsp.group.toggle()");
    let fenetres = kinesis.clients();
    assert_eq!(classes(&fenetres), ["a", "b", "c"], "rien n'est perdu");
    for fenetre in &fenetres {
        assert!(
            groupe(fenetre).is_empty(),
            "plus aucun groupe : {fenetres:#?}"
        );
    }
}

#[test]
fn l_espace_special_va_et_vient_sans_rien_perdre() {
    let banc = Banc::new();
    let kinesis = Instance::from_kinesis(&banc.dossier);
    let _a = tuilee(&banc, "a");
    let _b = tuilee(&banc, "b");
    wait_for("les fenêtres", || kinesis.clients().len() == 2);

    // b goes to the special workspace: it opens, and it takes the screen.
    kinesis.ouvre("hl.dsp.window.move({ workspace = \"special:magic\" })");
    let fenetres = kinesis.clients();
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(b["workspace"]["name"], "special:magic");
    let moniteurs: Value = serde_json::from_str(&kinesis.request("j/monitors")).unwrap();
    assert_eq!(moniteurs[0]["specialWorkspace"]["name"], "special:magic");
    let active: Value = serde_json::from_str(&kinesis.request("j/activewindow")).unwrap();
    assert_eq!(active["class"], "b", "b a le clavier");

    // Hidden, it keeps its windows at their place.
    kinesis.ouvre("hl.dsp.workspace.toggle_special(\"magic\")");
    let fenetres = kinesis.clients();
    assert_eq!(classes(&fenetres), ["a", "b"], "rien n'est perdu");
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(b["workspace"]["name"], "special:magic", "b y reste");
    assert_eq!(b["visible"], true, "comme chez l'oracle : dite visible");
    let moniteurs: Value = serde_json::from_str(&kinesis.request("j/monitors")).unwrap();
    assert_eq!(
        moniteurs[0]["specialWorkspace"]["name"], "",
        "plus rien de montré"
    );
    let active: Value = serde_json::from_str(&kinesis.request("j/activewindow")).unwrap();
    assert_eq!(active["class"], "a", "l'écran reprend son sien");

    // Shown again: b takes the keyboard back, where it was.
    kinesis.ouvre("hl.dsp.workspace.toggle_special(\"magic\")");
    let active: Value = serde_json::from_str(&kinesis.request("j/activewindow")).unwrap();
    assert_eq!(active["class"], "b");
    assert_eq!(classes(&kinesis.clients()).len(), 2, "rien n'est perdu");

    // A second special, filled without being shown, waits for its turn.
    kinesis.ouvre("hl.dsp.window.move({ workspace = \"special:deux\", window = \"class:a\", follow = false })");
    let fenetres = kinesis.clients();
    let a = fenetres.iter().find(|f| f["class"] == "a").unwrap();
    assert_eq!(a["workspace"]["name"], "special:deux", "a y attend");
    let moniteurs: Value = serde_json::from_str(&kinesis.request("j/monitors")).unwrap();
    assert_eq!(
        moniteurs[0]["specialWorkspace"]["name"], "special:magic",
        "magic reste montré"
    );
    kinesis.ouvre("hl.dsp.workspace.toggle_special(\"deux\")");
    let moniteurs: Value = serde_json::from_str(&kinesis.request("j/monitors")).unwrap();
    assert_eq!(
        moniteurs[0]["specialWorkspace"]["name"], "special:deux",
        "deux remplace magic, sans le vider"
    );
    let fenetres = kinesis.clients();
    assert_eq!(classes(&fenetres), ["a", "b"], "rien n'est perdu");
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(b["workspace"]["name"], "special:magic", "magic garde b");

    // b closes: its special dies with it, and nothing follows it away.
    let _ = kinesis.request("dispatch hl.dsp.window.close({ window = \"class:b\" })");
    wait_for("b est partie", || kinesis.clients().len() == 1);
    let moniteurs: Value = serde_json::from_str(&kinesis.request("j/monitors")).unwrap();
    assert_eq!(
        moniteurs[0]["specialWorkspace"]["name"], "special:deux",
        "l'autre special n'a pas bougé"
    );
    let espaces: Value = serde_json::from_str(&kinesis.request("j/workspaces")).unwrap();
    assert!(
        espaces
            .as_array()
            .unwrap()
            .iter()
            .all(|espace| espace["name"] != "special:magic"),
        "magic vide n'existe plus : {espaces}"
    );

    // a closes too: the last special goes with it. Nothing was lost.
    let _ = kinesis.request("dispatch hl.dsp.window.close({ window = \"class:a\" })");
    wait_for("a est partie", || kinesis.clients().is_empty());
    let espaces: Value = serde_json::from_str(&kinesis.request("j/workspaces")).unwrap();
    assert!(
        espaces
            .as_array()
            .unwrap()
            .iter()
            .all(|espace| !espace["name"]
                .as_str()
                .unwrap_or_default()
                .starts_with("special")),
        "plus aucun special : {espaces}"
    );
}

/// A `group` rule opens the window as a group of its own, locked.
#[test]
fn une_fenetre_reglee_groupee_ouvre_grouped() {
    let banc = Banc::with_config(
        "1280x800",
        r#"
hl.window_rule({ name = "groupes", match = { class = "a" }, group = "group set lock" })
"#,
    );
    let kinesis = Instance::from_kinesis(&banc.dossier);
    let _a = tuilee(&banc, "a");
    wait_for("la fenêtre", || kinesis.clients().len() == 1);
    let fenetres = kinesis.clients();
    let a = fenetres.first().unwrap();
    let membres = groupe(a);
    assert_eq!(membres.len(), 1, "la règle l'a groupée : {membres:?}");
    assert_eq!(a["visible"], true);
    // Locked: a newcomer does not join it.
    let _b = tuilee(&banc, "b");
    wait_for("la deuxième", || kinesis.clients().len() == 2);
    let fenetres = kinesis.clients();
    let b = fenetres.iter().find(|f| f["class"] == "b").unwrap();
    assert_eq!(
        groupe(b),
        Vec::<String>::new(),
        "verrouillée : b reste à part"
    );
    assert_eq!(classes(&fenetres), ["a", "b"], "rien n'est perdu");
}

/// The gestures of Hyprland on the strip of tabs (QUO-9): the wheel shows
/// another tab, a middle click closes the window of its tab, a tab dragged
/// away leaves the group, a window dropped on a group enters it.
#[test]
fn la_bande_des_onglets_repond_a_la_souris() {
    const ALT: u32 = 56;
    const MAJ: u32 = 42;
    const GAUCHE: u32 = 0x110;
    const MILIEU: u32 = 0x112;
    let banc = Banc::new();
    let kinesis = Instance::from_kinesis(&banc.dossier);
    let _a = tuilee(&banc, "a");
    let b = tuilee(&banc, "b");
    wait_for("les fenêtres", || kinesis.clients().len() == 2);
    kinesis.ouvre("hl.dsp.group.toggle()");
    kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
    kinesis.ouvre("hl.dsp.window.move({ into_group = \"right\" })");
    let onglets = |nom: &str| -> Vec<String> {
        let fenetres = kinesis.clients();
        let nom_de = |adresse: String| {
            let fenetre = fenetres.iter().find(|f| f["address"] == *adresse).unwrap();
            fenetre["class"].as_str().unwrap().to_owned()
        };
        let sienne = fenetres.iter().find(|f| f["class"] == nom).unwrap();
        groupe(sienne).into_iter().map(nom_de).collect()
    };
    assert_eq!(onglets("a"), ["b", "a"]);
    // The middle of the tab at this rank, in the strip over the tile.
    let onglet = |rang: i32| {
        let [x, y, l, _] = banc.place(&banc.active().unwrap());
        (f64::from(x + l * (2 * rang + 1) / 4), f64::from(y - 10))
    };

    // The wheel: a turn shows the next one, and it goes around.
    let (x, y) = onglet(0);
    banc.move_mouse(x, y);
    for montree in ["b", "a"] {
        assert_eq!(banc.request(&Demande::Molette(1)), Reponse::Fait);
        assert_eq!(banc.active().as_deref(), Some(montree));
    }

    // Taken by its tab, a leaves the group: let go on c, which has none, it
    // tiles next to it.
    let _c = tuilee(&banc, "c");
    if onglets("c").len() > 1 {
        kinesis.ouvre("hl.dsp.window.move({ out_of_group = \"right\" })");
        kinesis.ouvre("hl.dsp.focus({ direction = \"left\" })");
        assert_eq!(banc.active().as_deref(), Some("a"));
    }
    let glisse = |depuis: (f64, f64), vers: (f64, f64)| {
        banc.move_mouse(depuis.0, depuis.1);
        banc.key(ALT, true);
        banc.key(MAJ, true);
        banc.button(GAUCHE, true);
        banc.move_mouse(depuis.0 + 30.0, depuis.1 + 60.0);
        banc.move_mouse(vers.0, vers.1);
        banc.button(GAUCHE, false);
        banc.key(MAJ, false);
        banc.key(ALT, false);
    };
    let milieu = |nom: &str| {
        let [x, y, l, h] = banc.place(nom);
        (f64::from(x + l / 2), f64::from(y + h / 2))
    };
    glisse(onglet(1), milieu("c"));
    assert_eq!(onglets("b"), ["b"], "b garde son groupe, seule");
    assert_eq!(onglets("a"), Vec::<String>::new(), "a en est sortie");
    assert_eq!(banc.active().as_deref(), Some("a"));

    // Dropped on the window of the group, it comes back; on its strip, it
    // takes the place it is let go at.
    glisse(milieu("a"), milieu("b"));
    assert_eq!(onglets("a"), ["b", "a"], "a lâchée sur b entre");
    glisse(onglet(1), milieu("c"));
    assert_eq!(onglets("a"), Vec::<String>::new());
    let [x, y, ..] = banc.place("b");
    glisse(milieu("a"), (f64::from(x + 20), f64::from(y - 10)));
    assert_eq!(
        onglets("a"),
        ["a", "b"],
        "lâchée devant b, elle passe devant"
    );

    // A floating window does not enter a tiled group: it stays over it.
    glisse(onglet(0), milieu("c"));
    kinesis.ouvre("hl.dsp.window.float({ action = \"toggle\" })");
    glisse(milieu("a"), milieu("b"));
    assert_eq!(onglets("a"), Vec::<String>::new(), "a flotte au-dessus");
    kinesis.ouvre("hl.dsp.window.float({ action = \"toggle\" })");
    glisse(milieu("a"), milieu("b"));
    assert_eq!(onglets("a"), ["b", "a"]);

    // A middle click closes the window of the tab, not the one shown.
    assert_eq!(banc.active().as_deref(), Some("a"));
    let (x, y) = onglet(0);
    banc.move_mouse(x, y);
    banc.button(MILIEU, true);
    banc.button(MILIEU, false);
    wait_for("b est priée de fermer", || b.is_closed());
    assert_eq!(banc.active().as_deref(), Some("a"));
}
