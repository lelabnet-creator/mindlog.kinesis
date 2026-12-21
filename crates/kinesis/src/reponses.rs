//! Les réponses de `hyprctl`, en texte et en JSON, écrites comme par Hyprland.

use std::fmt::Write;

use kinesis_config::{Valeur, options};

use crate::configuration::{Configuration, Evaluation};
use crate::fenetres::{Suivie, plein};
use crate::fiches::{FicheClavier, FicheDisposition, FicheEcran, FicheFenetre, FicheMoniteur};
use crate::raccourcis::{Declencheur, Raccourci};
use crate::regles::RegleEcran;

/// L'Hyprland dont Kinesis parle la langue.
const VERSION: &str = "0.57.2";

/// Un texte entre guillemets, prêt pour du JSON.
pub fn en_json(texte: &str) -> String {
    serde_json::Value::from(texte).to_string()
}

fn liste(objets: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", objets.into_iter().collect::<Vec<_>>().join(","))
}

/// Ce qu'on demande à Kinesis et qu'il ne sait pas faire.
pub fn pas_encore(quoi: &str, ou: &str) -> String {
    format!("Kinesis ne sait pas encore {quoi} ({ou})")
}

/// Un écran, là où une fenêtre ou un moniteur en parle.
fn renvoi(ecran: &FicheEcran) -> String {
    let numero = ecran
        .numero
        .map_or(String::new(), |n| format!("\n        \"id\": {n},"));
    format!(
        r#"{{
        "address": {},{numero}
        "type": "normal",
        "name": {}
    }}"#,
        en_json(&ecran.adresse()),
        en_json(&ecran.nom),
    )
}

fn fenetre(f: &FicheFenetre, json: bool) -> String {
    let (x, y) = f.place;
    let (l, h) = f.taille;
    if json {
        let etiquettes = f.etiquettes.iter().map(|mot| en_json(mot));
        let etiquettes = etiquettes.collect::<Vec<_>>().join(", ");
        return format!(
            r#"{{
    "address": "{}",
    "mapped": true,
    "hidden": false,
    "visible": {},
    "acceptsInput": {},
    "at": [{x}, {y}],
    "size": [{l}, {h}],
    "workspace": {},
    "floating": {},
    "monitor": 0,
    "class": {},
    "title": {},
    "initialClass": {},
    "initialTitle": {},
    "pid": {},
    "xwayland": false,
    "pinned": {},
    "pinFullscreened": false,
    "fullscreen": {},
    "fullscreenClient": {},
    "fullscreenHandler": "default",
    "allowedOverFullscreen": {},
    "grouped": [],
    "tags": [{etiquettes}],
    "swallowing": "0x0",
    "focusHistoryID": {},
    "inhibitingIdle": false,
    "xdgTag": "",
    "xdgDescription": "",
    "contentType": "none",
    "tearingHint": false,
    "stableId": "{}"
}}"#,
            f.adresse,
            f.visible,
            f.accepte,
            renvoi(&f.ecran),
            f.flotte,
            en_json(&f.classe),
            en_json(&f.titre),
            en_json(&f.initiale.0),
            en_json(&f.initiale.1),
            f.pid,
            f.epinglee,
            f.plein,
            f.dit,
            f.dessus,
            f.rang,
            f.identite,
        );
    }
    let un = |vrai: bool| i32::from(vrai);
    format!(
        "Window {} -> {}:\n\tmapped: 1\n\thidden: 0\n\tvisible: {}\n\tacceptsInput: {}\n\t\
         at: {x},{y}\n\tsize: {l},{h}\n\tworkspace: {} ({})\n\tfloating: {}\n\tmonitor: 0\n\t\
         class: {}\n\ttitle: {}\n\tinitialClass: {}\n\tinitialTitle: {}\n\tpid: {}\n\t\
         xwayland: 0\n\tpinned: {}\n\tpinFullscreened: 0\n\tfullscreen: {}\n\t\
         fullscreenClient: {}\n\tfullscreenHandler: default\n\tallowedOverFullscreen: {}\n\t\
         grouped: 0\n\ttags: {}\n\tswallowing: 0\n\tfocusHistoryID: {}\n\tinhibitingIdle: 0\n\t\
         xdgTag: \n\txdgDescription: \n\tcontentType: none\n\ttearingHint: 0\n\tstableID: {}\n\n",
        f.adresse.trim_start_matches("0x"),
        f.titre,
        un(f.visible),
        un(f.accepte),
        f.ecran.adresse(),
        f.ecran.nom,
        un(f.flotte),
        f.classe,
        f.titre,
        f.initiale.0,
        f.initiale.1,
        f.pid,
        un(f.epinglee),
        f.plein,
        f.dit,
        un(f.dessus),
        f.etiquettes.join(","),
        f.rang,
        f.identite,
    )
}

pub fn fenetres(fiches: &[FicheFenetre], json: bool) -> String {
    let dites = fiches.iter().map(|f| fenetre(f, json));
    match (json, fiches) {
        (true, _) => liste(dites),
        (false, []) => "no open windows".into(),
        (false, _) => dites.collect(),
    }
}

pub fn active(fiche: Option<&FicheFenetre>, json: bool) -> String {
    match (fiche, json) {
        (Some(fiche), _) => fenetre(fiche, json),
        (None, true) => "{}".into(),
        (None, false) => "Invalid".into(),
    }
}

pub fn ecran(e: &FicheEcran, moniteur: &str, json: bool) -> String {
    let (adresse, titre) = e.derniere.clone().unwrap_or(("0x0".into(), String::new()));
    if json {
        let numero = e
            .numero
            .map_or(String::new(), |n| format!("\n    \"id\": {n},"));
        return format!(
            r#"{{
    "address": {},{numero}
    "type": "normal",
    "name": {},
    "monitor": {},
    "monitorID": 0,
    "windows": {},
    "hasfullscreen": {},
    "lastwindow": "{adresse}",
    "lastwindowtitle": {},
    "ispersistent": {},
    "tiledLayout": "{}"
}}"#,
            en_json(&e.adresse()),
            en_json(&e.nom),
            en_json(moniteur),
            e.fenetres,
            e.plein != 0,
            en_json(&titre),
            e.permanent,
            e.rangement,
        );
    }
    format!(
        "workspace {} ({}) on monitor {moniteur}:\n\tmonitorID: 0\n\twindows: {}\n\t\
         hasfullscreen: {}\n\tlastwindow: {adresse}\n\tlastwindowtitle: {titre}\n\t\
         ispersistent: {}\n\ttiledLayout: {}\n\n",
        e.adresse(),
        e.nom,
        e.fenetres,
        i32::from(e.plein != 0),
        i32::from(e.permanent),
        e.rangement,
    )
}

pub fn ecrans(fiches: &[FicheEcran], moniteur: &str, json: bool) -> String {
    let dits = fiches.iter().map(|e| ecran(e, moniteur, json));
    if json { liste(dits) } else { dits.collect() }
}

/// Les règles d'écrans : le titre en texte, la clé en JSON, et la valeur.
pub fn regles(regles: &[RegleEcran], json: bool) -> String {
    let une = |regle: &RegleEcran| {
        let dit = |nom: &str| {
            let mut dits = regle.dits.iter();
            dits.find(|(dit, _)| dit == nom).map(|(_, valeur)| valeur)
        };
        let logique = |nom: &str| {
            dit(nom).and_then(|valeur| match valeur {
                Valeur::Logique(vrai) => Some(*vrai),
                Valeur::Entier(entier) => Some(*entier != 0),
                _ => None,
            })
        };
        let vrai = |nom: &str| logique(nom).map(|vrai| vrai.to_string());
        let contraire = |nom: &str| logique(nom).map(|vrai| (!vrai).to_string());
        let texte = |nom: &str| {
            let texte = dit(nom).and_then(Valeur::texte);
            texte.map(|texte| {
                if json {
                    en_json(texte)
                } else {
                    texte.to_owned()
                }
            })
        };
        let marges = |nom: &str| {
            dit(nom).map(|valeur| {
                // Les écarts d'une règle s'écrivent comme ceux de `hl.config`.
                let rendue = options::rendue("general.gaps_in", valeur);
                let cotes = ["top", "right", "bottom", "left"].map(|cote| {
                    let cote = rendue.champ(cote);
                    match cote {
                        Some(Valeur::Entier(ecart)) => ecart.to_string(),
                        _ => "0".into(),
                    }
                });
                if json {
                    format!("[{}]", cotes.join(", "))
                } else {
                    cotes.join(" ")
                }
            })
        };
        let entier = dit("border_size").and_then(|valeur| match valeur {
            Valeur::Entier(entier) => Some(entier.to_string()),
            Valeur::Nombre(nombre) => Some(format!("{}", nombre.trunc())),
            _ => None,
        });
        let champs = [
            ("enabled", Some(regle.actif.to_string())),
            ("monitor", texte("monitor")),
            ("default", vrai("default")),
            ("persistent", vrai("persistent")),
            ("gapsIn", marges("gaps_in")),
            ("gapsOut", marges("gaps_out")),
            ("borderSize", entier),
            ("border", contraire("no_border")),
            ("rounding", contraire("no_rounding")),
            ("decorate", vrai("decorate")),
            ("shadow", contraire("no_shadow")),
            ("defaultName", texte("default_name")),
            ("onCreatedEmpty", texte("on_created_empty")),
        ];
        if json {
            let mut champs: Vec<_> = champs
                .into_iter()
                .filter_map(|(nom, valeur)| Some(format!("    \"{nom}\": {}", valeur?)))
                .collect();
            champs.insert(
                0,
                format!("    \"workspaceString\": {}", en_json(&regle.ecrit)),
            );
            return format!("{{\n{}\n}}", champs.join(",\n"));
        }
        let mut dite = format!("Workspace rule {}:\n", regle.ecrit);
        for (nom, valeur) in champs {
            let valeur = valeur.unwrap_or_else(|| "<unset>".into());
            let _ = writeln!(dite, "\t{nom}: {valeur}");
        }
        dite + "\n"
    };
    match (json, regles) {
        (true, _) => liste(regles.iter().map(une)),
        (false, []) => "no workspace rules".into(),
        (false, _) => regles.iter().map(une).collect(),
    }
}

pub fn moniteur(m: &FicheMoniteur, actif: &FicheEcran, json: bool) -> String {
    let (l, h) = m.taille;
    let (large, haut) = m.physique;
    if json {
        let modes = m.modes.iter().map(|mode| en_json(mode));
        return format!(
            r#"[{{
    "id": 0,
    "name": {},
    "description": {},
    "make": {},
    "model": {},
    "serial": {},
    "width": {l},
    "height": {h},
    "physicalWidth": {large},
    "physicalHeight": {haut},
    "refreshRate": {:.5},
    "x": 0,
    "y": 0,
    "activeWorkspace": {},
    "specialWorkspace": {{
        "address": "",
        "type": "",
        "name": ""
    }},
    "reserved": [0, 0, 0, 0],
    "scale": {},
    "transform": 0,
    "focused": true,
    "dpmsStatus": true,
    "vrr": false,
    "solitary": "0",
    "solitaryBlockedBy": null,
    "activelyTearing": false,
    "tearingBlockedBy": ["NOT_TORN","USER","SUPPORT","CANDIDATE"],
    "directScanoutTo": "0",
    "directScanoutBlockedBy": ["USER","CANDIDATE"],
    "disabled": false,
    "currentFormat": "XRGB8888",
    "mirrorOf": "none",
    "availableModes": {},
    "colorManagementPreset": "srgb",
    "sdrBrightness": 1,
    "sdrSaturation": 1,
    "sdrMinLuminance": 0.2,
    "sdrMaxLuminance": 80,
    "hardwareCursorsInUse": false,
    "hardwareDetails": {{
        "backend": "{}",
        "hdr": false,
        "chroma": false,
        "bt2020": false,
        "vrrCapable": false
    }}
}}]"#,
            en_json(&m.nom),
            en_json(&m.description),
            en_json(&m.fabricant),
            en_json(&m.modele),
            en_json(&m.serie),
            m.cadence,
            renvoi(actif),
            m.echelle,
            liste(modes),
            m.nature,
        );
    }
    let modes = m.modes.iter().map(|mode| format!("{mode} "));
    format!(
        "Monitor {} (ID 0):\n\t{l}x{h}@{:.5} at 0x0\n\tdescription: {}\n\tmake: {}\n\t\
         model: {}\n\tphysical size (mm): {large}x{haut}\n\tserial: {}\n\t\
         active workspace: {} ({})\n\tspecial workspace:  ()\n\treserved: 0 0 0 0\n\t\
         scale: {}\n\ttransform: 0\n\tfocused: yes\n\tdpmsStatus: 1\n\tvrr: false\n\t\
         solitary: 0\n\tsolitaryBlockedBy: null\n\tactivelyTearing: false\n\t\
         tearingBlockedBy: next frame is not torn,user settings,not supported by monitor,\
         missing candidate\n\tdirectScanoutTo: 0\n\t\
         directScanoutBlockedBy: user settings,missing candidate\n\tdisabled: false\n\t\
         currentFormat: XRGB8888\n\tmirrorOf: none\n\tavailableModes: {}\n\t\
         colorManagementPreset: srgb\n\tsdrBrightness: 1\n\tsdrSaturation: 1\n\t\
         sdrMinLuminance: 0.2\n\tsdrMaxLuminance: 80\n\thardwareCursorsInUse: false\n\t\
         hardwareDetails:\n\t\tbackend: {}\n\t\thdr: no\n\t\tchroma: no\n\t\tbt2020: no\n\t\t\
         vrrCapable: no\n\n",
        m.nom,
        m.cadence,
        m.description,
        m.fabricant,
        m.modele,
        m.serie,
        actif.adresse(),
        actif.nom,
        m.echelle,
        modes.collect::<String>(),
        m.nature,
    )
}

/// Les barres et les fonds : aucun, jusqu'à PRO-1.
pub fn couches(moniteur: &str, json: bool, couches: &[crate::couches::FicheCouche]) -> String {
    // Par niveau, du plus bas au plus haut : namespace, place et taille.
    let mut dites = format!("Monitor {moniteur}:\n");
    let mut json_niveaux = Vec::new();
    for (niveau, nom) in ["background", "bottom", "top", "overlay"]
        .iter()
        .enumerate()
    {
        dites += &format!("\tLayer level {niveau} ({nom}):\n");
        let ici_niveau = niveau as u8;
        let ici: Vec<_> = couches
            .iter()
            .filter(|couche| couche.niveau == ici_niveau)
            .collect();
        let mut en_json_niveau = Vec::new();
        for (rang, couche) in ici.iter().enumerate() {
            let _ = writeln!(
                dites,
                "\t\tLayer {} ({}): {}x{} at {},{}",
                rang + 1,
                couche.namespace,
                couche.place.size.w,
                couche.place.size.h,
                couche.place.loc.x,
                couche.place.loc.y
            );
            en_json_niveau.push(format!(
                r#"            {{
                "namespace": {},
                "geometry": {{
                    "x": {},
                    "y": {},
                    "width": {},
                    "height": {}
                }}
            }}"#,
                en_json(&couche.namespace),
                couche.place.loc.x,
                couche.place.loc.y,
                couche.place.size.w,
                couche.place.size.h
            ));
        }
        json_niveaux.push(format!(
            "        \"{niveau}\": [\n{}\n        ]",
            en_json_niveau.join(",\n")
        ));
    }
    if json {
        return format!(
            "{{\n{}: {{\n    \"levels\": {{\n\n{}\n    }}\n}}\n}}\n",
            en_json(moniteur),
            json_niveaux.join(",\n")
        );
    }
    dites + "\n\n"
}

pub fn peripheriques(
    souris: &[String],
    claviers: &[FicheClavier],
    [regles, modele, disposition, variante, choix]: &[String; 5],
    etat: &FicheDisposition,
    json: bool,
) -> String {
    let adresse = |rang: usize| crate::hl::Cible::adresse(0x1000 + rang as u64);
    if json {
        let souris = souris.iter().enumerate().map(|(rang, nom)| {
            format!(
                r#"    {{
        "address": "{}",
        "name": {},
        "defaultSpeed": 0.00000,
        "scrollFactor": -1.00
    }}"#,
                adresse(rang),
                en_json(nom)
            )
        });
        let claviers = claviers.iter().enumerate().map(|(rang, clavier)| {
            format!(
                r#"    {{
        "address": "{}",
        "name": {},
        "rules": {},
        "model": {},
        "layout": {},
        "variant": {},
        "options": {},
        "active_layout_index": {},
        "active_keymap": {},
        "capsLock": {},
        "numLock": {},
        "main": {}
    }}"#,
                adresse(0x100 + rang),
                en_json(&clavier.nom),
                en_json(regles),
                en_json(modele),
                en_json(disposition),
                en_json(variante),
                en_json(choix),
                etat.rang,
                en_json(&etat.nom),
                etat.majuscules,
                etat.chiffres,
                clavier.principal,
            )
        });
        let (souris, claviers): (Vec<_>, Vec<_>) = (souris.collect(), claviers.collect());
        return format!(
            "{{\n\"mice\": [\n{}\n],\n\"keyboards\": [\n{}\n],\n\"tablets\": [\n\n],\n\
             \"touch\": [\n\n],\n\"switches\": [\n\n]\n}}\n",
            souris.join(",\n"),
            claviers.join(",\n")
        );
    }
    let oui = |vrai: bool| if vrai { "yes" } else { "no" };
    let mut dits = String::from("mice:\n");
    for (rang, nom) in souris.iter().enumerate() {
        let _ = write!(
            dits,
            "\tMouse at {}:\n\t\t{nom}\n\t\t\tdefault speed: 0.00000\n\t\t\tscroll factor: -1.00\n",
            adresse(rang).trim_start_matches("0x"),
        );
    }
    dits += "\n\nKeyboards:\n";
    for (rang, clavier) in claviers.iter().enumerate() {
        let _ = write!(
            dits,
            "\tKeyboard at {}:\n\t\t{}\n\t\t\trules: r \"{regles}\", m \"{modele}\", \
             l \"{disposition}\", v \"{variante}\", o \"{choix}\"\n\t\t\t\
             active layout index: {}\n\t\t\tactive keymap: {}\n\t\t\tcapsLock: {}\n\t\t\t\
             numLock: {}\n\t\t\tmain: {}\n",
            adresse(0x100 + rang).trim_start_matches("0x"),
            clavier.nom,
            etat.rang,
            etat.nom,
            oui(etat.majuscules),
            oui(etat.chiffres),
            oui(clavier.principal),
        );
    }
    dits + "\n\nTablets:\n\n\nTouch:\n\n\nSwitches:\n"
}

pub fn raccourcis(raccourcis: &[Raccourci], json: bool) -> String {
    let un = |r: &Raccourci| {
        let (toutes, code) = match r.declencheur {
            Declencheur::Toutes => (true, 0),
            Declencheur::Code(code) => (false, code),
            _ => (false, 0),
        };
        let modificateurs = r.modificateurs.valeur();
        let description = r.description.as_deref().unwrap_or_default();
        if json {
            let mise = |marque: &str| r.marques.contains(&marque);
            // Un code n'a pas de nom, ni « toutes ».
            let touche = if toutes || code != 0 { "" } else { r.touche() };
            return format!(
                r#"
{{
    "locked": {},
    "mouse": {},
    "release": {},
    "repeat": {},
    "longPress": {},
    "non_consuming": {},
    "auto_consuming": {},
    "has_description": {},
    "modmask": {modificateurs},
    "submap": {},
    "submap_universal": "{}",
    "key": {},
    "keycode": {code},
    "catch_all": {toutes},
    "description": {},
    "allow_input_capture": {},
    "dispatcher": {},
    "arg": "{}"
}}"#,
                mise("locked"),
                mise("mouse"),
                mise("release"),
                mise("repeat"),
                mise("long_press"),
                mise("non_consuming"),
                mise("auto_consuming"),
                r.description.is_some(),
                en_json(&r.sous_mode),
                mise("submap_universal"),
                en_json(touche),
                en_json(description),
                mise("allow_input_capture"),
                en_json(&r.geste),
                r.numero,
            );
        }
        format!(
            "bind\n\tflags: {}\n\tmodmask: {modificateurs}\n\tsubmap: {}\n\tkey: {}\n\t\
             keycode: {code}\n\tcatchall: {toutes}\n\tdescription: {description}\n\t\
             dispatcher: {}\n\targ: {}\n\n",
            r.marques.join(", "),
            r.sous_mode,
            r.touche(),
            r.geste,
            r.numero,
        )
    };
    let dits = raccourcis.iter().map(un);
    if json { liste(dits) } else { dits.collect() }
}

pub fn souris(x: i32, y: i32, json: bool) -> String {
    if json {
        format!("\n{{\n    \"x\": {x},\n    \"y\": {y}\n}}\n")
    } else {
        format!("{x}, {y}")
    }
}

/// Qui demande sa version à Hyprland décide de la langue qu'il lui parle : on
/// donne celle qu'on comprend, et l'on dit qui l'on est à côté.
pub fn version(json: bool) -> String {
    let nous = concat!("Kinesis ", env!("CARGO_PKG_VERSION"));
    if !json {
        return format!(
            "Hyprland {VERSION} built from branch kinesis at commit none clean ({nous}).\n\
             Date: \nTag: v{VERSION}, commits: 0\n\nno flags were set\n"
        );
    }
    let mut dite = format!(
        r#"{{
    "branch": "kinesis",
    "commit": "",
    "version": "{VERSION}",
    "dirty": false,
    "commit_message": "{nous}",
    "commit_date": "",
    "tag": "v{VERSION}",
    "commits": "0","#
    );
    // Kinesis n'emploie aucune de ces bibliothèques.
    for sorte in ["build", "system"] {
        for nom in [
            "Aquamarine",
            "Hyprlang",
            "Hyprutils",
            "Hyprcursor",
            "Hyprgraphics",
        ] {
            let _ = write!(dite, "\n    \"{sorte}{nom}\": \"\",");
        }
    }
    dite + "\n    \"abiHash\": \"\",\n    \"flags\": []\n}"
}

pub fn machine() -> String {
    let lire = |fichier: &str| std::fs::read_to_string(fichier).unwrap_or_default();
    format!(
        "{}\n\nSystem Information:\nSystem name: Linux\nRelease: {}Version: {}\n\nos-release: {}",
        version(false),
        lire("/proc/sys/kernel/osrelease"),
        lire("/proc/sys/kernel/version"),
        lire("/etc/os-release"),
    )
}

pub fn statut(nature: &str, json: bool) -> String {
    if json {
        format!("\n{{\n    \"configProvider\": \"lua\",\n    \"backend\": \"{nature}\"\n}}\n")
    } else {
        format!("\nconfigProvider: lua\nbackend: {nature}\n")
    }
}

pub fn sous_mode(nom: &str, json: bool) -> String {
    let nom = if nom.is_empty() { "default" } else { nom };
    if json {
        en_json(nom) + "\n"
    } else {
        format!("{nom}\n")
    }
}

pub fn fautes(fautes: &[String], json: bool) -> String {
    if !json {
        return fautes.join("\n") + "\n";
    }
    let fautes: Vec<_> = match fautes {
        [] => vec![en_json("")],
        _ => fautes.iter().map(|faute| en_json(faute)).collect(),
    };
    format!("[\n\t{}\n]\n", fautes.join(",\n\t"))
}

/// Ce que la configuration emploie et qu'Hyprland abandonne.
pub fn perimes(regles: &[RegleEcran], json: bool) -> String {
    let ecrit = |regle: &RegleEcran| regle.dits.iter().any(|(nom, _)| nom == "on_created_empty");
    let avis = "on_created_empty workspace rule: Rather than on_created_empty, use a Lua handler \
                for the \"workspace.created\" event that checks the workspace's .is_empty field";
    match (regles.iter().any(ecrit), json) {
        (true, true) => liste([en_json(avis)]),
        (true, false) => format!("{avis}\n"),
        (false, true) => "[]".into(),
        (false, false) => "all good!".into(),
    }
}

/// Chaque clé, sa valeur d'origine et la présente. Kinesis n'a pas les phrases
/// d'Hyprland pour les expliquer.
pub fn descriptions(configuration: &Configuration) -> String {
    let dites = kinesis_config::reglages().map(|(cle, _)| {
        let seule = |valeur: Option<Valeur>| {
            let json = valeur.map(|valeur| options::dire(cle, &valeur).json);
            let json = json.unwrap_or_default();
            json.split_once(": ")
                .map_or("null".into(), |(_, v)| v.to_owned())
        };
        format!(
            "    {{\n        \"name\": {},\n        \"description\": \"\",\n        \
             \"default\": {},\n        \"current\": {}\n    }}",
            en_json(&cle.replacen('.', ":", 1)),
            seule(options::origine(cle)),
            seule(configuration.valeur_de(cle)),
        )
    });
    format!("[\n\n{}\n]\n", dites.collect::<Vec<_>>().join(",\n"))
}

pub fn evaluation(evaluation: &Evaluation) -> String {
    let fautes = evaluation.fautes.iter().map(|f| format!("error: {f}"));
    let avis = evaluation.avis.iter().map(|a| format!("warning: {a}"));
    let lignes: Vec<_> = fautes.chain(avis).collect();
    if lignes.is_empty() {
        "ok".into()
    } else {
        lignes.join("\n")
    }
}

/// Une fenêtre n'a que sa bordure, jusqu'à REN-1.
pub fn decorations(json: bool) -> String {
    if json {
        "[{\n\"decorationName\": \"Border\",\n\"priority\": 10000\n}]".into()
    } else {
        "Decoration\tPriority\nBorder\t10000\n".into()
    }
}

pub fn propriete(suivie: &Suivie, nom: &str, json: bool) -> String {
    let jugement = &suivie.jugement;
    let vaut = match nom {
        "border_size" => suivie.bord.to_string(),
        "opacity" => suivie.opacite.to_string(),
        "fullscreen" => suivie
            .place
            .map_or(0, |place| plein(place.etat))
            .to_string(),
        "rounding" => "0".into(),
        "no_focus" => jugement.sans_clavier.to_string(),
        "no_follow_mouse" => jugement.sans_survol.to_string(),
        "no_initial_focus" => jugement.sans_activation.to_string(),
        "pseudo" => suivie.pseudo.is_some().to_string(),
        "no_anim" | "no_blur" | "no_shadow" | "no_dim" => "true".into(),
        _ => return "prop not found".into(),
    };
    if json {
        format!("{{\"{nom}\": {vaut}}}")
    } else {
        vaut
    }
}
