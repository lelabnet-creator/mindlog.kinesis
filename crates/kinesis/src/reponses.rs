//! The answers of `hyprctl`, as text and as JSON, written the way Hyprland
//! writes them.

use std::fmt::Write;

use kinesis_config::{Valeur, options};

use crate::configuration::{Configuration, Evaluation};
use crate::fenetres::{Suivie, fullscreen_level};
use crate::fiches::{FicheClavier, FicheDisposition, FicheEcran, FicheFenetre, FicheMoniteur};
use crate::raccourcis::{Declencheur, Raccourci};
use crate::regles::RegleEcran;

/// The Hyprland whose language Kinesis speaks.
const VERSION: &str = "0.57.2";

/// A text between quotes, ready for JSON.
pub fn json_string(texte: &str) -> String {
    serde_json::Value::from(texte).to_string()
}

fn json_list(objets: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", objets.into_iter().collect::<Vec<_>>().join(","))
}

/// What is asked of Kinesis and it cannot do yet.
pub fn not_yet(quoi: &str, ou: &str) -> String {
    format!("Kinesis ne sait pas encore {quoi} ({ou})")
}

/// A screen, where a window or a monitor talks about one.
fn workspace_ref(ecran: &FicheEcran) -> String {
    let numero = ecran
        .numero
        .map_or(String::new(), |n| format!("\n        \"id\": {n},"));
    format!(
        r#"{{
        "address": {},{numero}
        "type": "normal",
        "name": {}
    }}"#,
        json_string(&ecran.address()),
        json_string(&ecran.nom),
    )
}

fn window_text(f: &FicheFenetre, json: bool) -> String {
    let (x, y) = f.place;
    let (l, h) = f.taille;
    let moniteur = i64::try_from(f.moniteur).unwrap_or(0);
    if json {
        let etiquettes = f.etiquettes.iter().map(|mot| json_string(mot));
        let etiquettes = etiquettes.collect::<Vec<_>>().join(", ");
        let groupe = f.groupe.iter().map(|adresse| json_string(adresse));
        let groupe = groupe.collect::<Vec<_>>().join(", ");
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
    "monitor": {moniteur},
    "class": {},
    "title": {},
    "initialClass": {},
    "initialTitle": {},
    "pid": {},
    "xwayland": {},
    "pinned": {},
    "pinFullscreened": false,
    "fullscreen": {},
    "fullscreenClient": {},
    "fullscreenHandler": "default",
    "allowedOverFullscreen": {},
    "grouped": [{groupe}],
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
            workspace_ref(&f.ecran),
            f.flotte,
            json_string(&f.classe),
            json_string(&f.titre),
            json_string(&f.initiale.0),
            json_string(&f.initiale.1),
            f.pid,
            f.x11,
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
         at: {x},{y}\n\tsize: {l},{h}\n\tworkspace: {} ({})\n\tfloating: {}\n\tmonitor: {moniteur}\n\t\
         class: {}\n\ttitle: {}\n\tinitialClass: {}\n\tinitialTitle: {}\n\tpid: {}\n\t\
         xwayland: {}\n\tpinned: {}\n\tpinFullscreened: 0\n\tfullscreen: {}\n\t\
         fullscreenClient: {}\n\tfullscreenHandler: default\n\tallowedOverFullscreen: {}\n\t\
         grouped: 0\n\ttags: {}\n\tswallowing: 0\n\tfocusHistoryID: {}\n\tinhibitingIdle: 0\n\t\
         xdgTag: \n\txdgDescription: \n\tcontentType: none\n\ttearingHint: 0\n\tstableID: {}\n\n",
        f.adresse.trim_start_matches("0x"),
        f.titre,
        un(f.visible),
        un(f.accepte),
        f.ecran.address(),
        f.ecran.nom,
        un(f.flotte),
        f.classe,
        f.titre,
        f.initiale.0,
        f.initiale.1,
        f.pid,
        un(f.x11),
        un(f.epinglee),
        f.plein,
        f.dit,
        un(f.dessus),
        f.etiquettes.join(","),
        f.rang,
        f.identite,
    )
}

pub fn windows_text(fiches: &[FicheFenetre], json: bool) -> String {
    let dites = fiches.iter().map(|f| window_text(f, json));
    match (json, fiches) {
        (true, _) => json_list(dites),
        (false, []) => "no open windows".into(),
        (false, _) => dites.collect(),
    }
}

pub fn active_text(fiche: Option<&FicheFenetre>, json: bool) -> String {
    match (fiche, json) {
        (Some(fiche), _) => window_text(fiche, json),
        (None, true) => "{}".into(),
        (None, false) => "Invalid".into(),
    }
}

pub fn screen_text(e: &FicheEcran, json: bool) -> String {
    let (adresse, titre) = e.derniere.clone().unwrap_or(("0x0".into(), String::new()));
    if json {
        let numero = e
            .numero
            .map_or(String::new(), |n| format!("\n    \"id\": {n},"));
        let genre = if e.special { "special" } else { "normal" };
        // Ours alone, and only where a monitor counts its own screens.
        let local = e
            .local
            .map_or(String::new(), |rang| format!(",\n    \"localId\": {rang}"));
        return format!(
            r#"{{
    "address": {},{numero}
    "type": "{genre}",
    "name": {},
    "monitor": {},
    "monitorID": 0,
    "windows": {},
    "hasfullscreen": {},
    "lastwindow": "{adresse}",
    "lastwindowtitle": {},
    "ispersistent": {},
    "tiledLayout": "{}"{local}
}}"#,
            json_string(&e.address()),
            json_string(&e.nom),
            json_string(&e.moniteur),
            e.fenetres,
            e.plein != 0,
            json_string(&titre),
            e.permanent,
            e.rangement,
        );
    }
    format!(
        "workspace {} ({}) on monitor {}:\n\tmonitorID: 0\n\twindows: {}\n\t\
         hasfullscreen: {}\n\tlastwindow: {adresse}\n\tlastwindowtitle: {titre}\n\t\
         ispersistent: {}\n\ttiledLayout: {}\n\n",
        e.address(),
        e.nom,
        e.moniteur,
        e.fenetres,
        i32::from(e.plein != 0),
        i32::from(e.permanent),
        e.rangement,
    )
}

pub fn screens_text(fiches: &[FicheEcran], json: bool) -> String {
    let dits = fiches.iter().map(|e| screen_text(e, json));
    if json {
        json_list(dits)
    } else {
        dits.collect()
    }
}

/// The screen rules: the title as text, the key in JSON, and the value.
pub fn screen_rules_text(regles: &[RegleEcran], json: bool) -> String {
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
            let texte = dit(nom).and_then(Valeur::as_text);
            texte.map(|texte| {
                if json {
                    json_string(texte)
                } else {
                    texte.to_owned()
                }
            })
        };
        let marges = |nom: &str| {
            dit(nom).map(|valeur| {
                // The gaps of a rule are written like those of `hl.config`.
                let rendue = options::returned_value("general.gaps_in", valeur);
                let cotes = ["top", "right", "bottom", "left"].map(|cote| {
                    let cote = rendue.field(cote);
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
                format!("    \"workspaceString\": {}", json_string(&regle.ecrit)),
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
        (true, _) => json_list(regles.iter().map(une)),
        (false, []) => "no workspace rules".into(),
        (false, _) => regles.iter().map(une).collect(),
    }
}

pub fn monitors_text(fiches: &[FicheMoniteur], json: bool) -> String {
    let dits = fiches.iter().map(|m| monitor_text(m, json));
    if json {
        json_list(dits)
    } else {
        dits.collect()
    }
}

pub fn monitor_text(m: &FicheMoniteur, json: bool) -> String {
    let (l, h) = m.taille;
    let (large, haut) = m.physique;
    let (x, y) = m.place;
    let id = i64::try_from(m.id).unwrap_or(0);
    let oui = |vrai: bool| if vrai { "yes" } else { "no" };
    if json {
        let modes = m.modes.iter().map(|mode| json_string(mode));
        let univers = m.univers.map_or(String::new(), |u| {
            format!(
                ",\n    \"universe\": {{ \"shape\": \"{}\", \"workspaces\": {}, \"columns\": {} }}",
                u.forme.name(),
                u.places(),
                u.columns()
            )
        });
        let special = match &m.special {
            Some(nom) => format!(
                r#"{{ "address": {}, "type": "special", "name": {} }}"#,
                json_string(nom),
                json_string(nom)
            ),
            None => r#"{ "address": "", "type": "", "name": "" }"#.to_owned(),
        };
        return format!(
            r#"{{
    "id": {id},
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
    "x": {x},
    "y": {y},
    "activeWorkspace": {},
    "specialWorkspace": {special},
    "reserved": [0, 0, 0, 0],
    "scale": {},
    "transform": {},
    "focused": {},
    "dpmsStatus": {},
    "vrr": false,
    "solitary": "0",
    "solitaryBlockedBy": null,
    "activelyTearing": false,
    "tearingBlockedBy": ["NOT_TORN","USER","SUPPORT","CANDIDATE"],
    "directScanoutTo": "0",
    "directScanoutBlockedBy": ["USER","CANDIDATE"],
    "disabled": {},
    "currentFormat": "XRGB8888",
    "mirrorOf": {},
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
    }}{univers}
}}"#,
            json_string(&m.nom),
            json_string(&m.description),
            json_string(&m.fabricant),
            json_string(&m.modele),
            json_string(&m.serie),
            m.cadence,
            workspace_ref(&m.actif),
            m.echelle,
            m.transform,
            m.focused,
            !m.eteint,
            m.desactive,
            json_string(&m.miroir),
            json_list(modes),
            m.nature,
        );
    }
    let modes = m.modes.iter().map(|mode| format!("{mode} "));
    format!(
        "Monitor {} (ID {id}):\n\t{l}x{h}@{:.5} at {x}x{y}\n\tdescription: {}\n\tmake: {}\n\t\
         model: {}\n\tphysical size (mm): {large}x{haut}\n\tserial: {}\n\t\
         active workspace: {} ({})\n\tspecial workspace: {} ({})\n\treserved: 0 0 0 0\n\t\
         scale: {}\n\ttransform: {}\n\tfocused: {}\n\tdpmsStatus: {}\n\tvrr: false\n\t\
         solitary: 0\n\tsolitaryBlockedBy: null\n\tactivelyTearing: false\n\t\
         tearingBlockedBy: next frame is not torn,user settings,not supported by monitor,\
         missing candidate\n\tdirectScanoutTo: 0\n\t\
         directScanoutBlockedBy: user settings,missing candidate\n\tdisabled: {}\n\t\
         currentFormat: XRGB8888\n\tmirrorOf: {}\n\tavailableModes: {}\n\t\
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
        m.actif.address(),
        m.actif.nom,
        m.special.clone().unwrap_or_default(),
        m.special.clone().unwrap_or_default(),
        m.echelle,
        m.transform,
        oui(m.focused),
        u8::from(!m.eteint),
        m.desactive,
        m.miroir,
        modes.collect::<String>(),
        m.nature,
    )
}

/// The bars and the backgrounds: none, until PRO-1.
pub fn layers_text(json: bool, moniteurs: &[(String, Vec<crate::couches::FicheCouche>)]) -> String {
    let mut dits = moniteurs
        .iter()
        .map(|(nom, couches)| monitor_layers_text(nom, json, couches));
    if json {
        return format!("{{\n{}\n}}\n", dits.collect::<Vec<_>>().join(",\n"));
    }
    dits.by_ref().collect::<String>() + "\n"
}

fn monitor_layers_text(
    moniteur: &str,
    json: bool,
    couches: &[crate::couches::FicheCouche],
) -> String {
    // By level, from the lowest to the highest: namespace, place and size.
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
                json_string(&couche.namespace),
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
            "{}: {{\n    \"levels\": {{\n\n{}\n    }}\n}}",
            json_string(moniteur),
            json_niveaux.join(",\n")
        );
    }
    dites + "\n"
}

pub fn devices_text(
    [souris, tactiles]: &[Vec<String>; 2],
    claviers: &[FicheClavier],
    [regles, modele, disposition, variante, choix]: &[String; 5],
    etat: &FicheDisposition,
    json: bool,
) -> String {
    let adresse = |rang: usize| crate::hl::Cible::address(0x1000 + rang as u64);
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
                json_string(nom)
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
                json_string(&clavier.nom),
                json_string(regles),
                json_string(modele),
                json_string(disposition),
                json_string(variante),
                json_string(choix),
                etat.rang,
                json_string(&etat.nom),
                etat.majuscules,
                etat.chiffres,
                clavier.principal,
            )
        });
        let tactiles = tactiles.iter().enumerate().map(|(rang, nom)| {
            format!(
                "    {{\n        \"address\": \"{}\",\n        \"name\": {}\n    }}",
                adresse(0x200 + rang),
                json_string(nom)
            )
        });
        let tactiles: Vec<_> = tactiles.collect();
        let (souris, claviers): (Vec<_>, Vec<_>) = (souris.collect(), claviers.collect());
        return format!(
            "{{\n\"mice\": [\n{}\n],\n\"keyboards\": [\n{}\n],\n\"tablets\": [\n\n],\n\
             \"touch\": [\n{}\n],\n\"switches\": [\n\n]\n}}\n",
            souris.join(",\n"),
            claviers.join(",\n"),
            tactiles.join(",\n")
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
    dits += "\n\nTablets:\n\n\nTouch:\n";
    for (rang, nom) in tactiles.iter().enumerate() {
        let _ = write!(
            dits,
            "\tTouch Device at {}:\n\t\t{nom}\n",
            adresse(0x200 + rang).trim_start_matches("0x"),
        );
    }
    dits + "\n\nSwitches:\n"
}

pub fn shortcuts_text(raccourcis: &[Raccourci], json: bool) -> String {
    let un = |r: &Raccourci| {
        let (toutes, code) = match r.trigger_key() {
            Declencheur::Toutes => (true, 0),
            Declencheur::Code(code) => (false, code),
            _ => (false, 0),
        };
        let modificateurs = r.modificateurs.value();
        let description = r.description.as_deref().unwrap_or_default();
        if json {
            let mise = |marque: &str| r.marques.contains(&marque);
            // A code has no name, nor "all".
            let touche = if toutes || code != 0 {
                ""
            } else {
                r.last_key()
            };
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
                json_string(&r.sous_mode),
                mise("submap_universal"),
                json_string(touche),
                json_string(description),
                mise("allow_input_capture"),
                json_string(&r.geste),
                r.numero,
            );
        }
        format!(
            "bind\n\tflags: {}\n\tmodmask: {modificateurs}\n\tsubmap: {}\n\tkey: {}\n\t\
             keycode: {code}\n\tcatchall: {toutes}\n\tdescription: {description}\n\t\
             dispatcher: {}\n\targ: {}\n\n",
            r.marques.join(", "),
            r.sous_mode,
            r.last_key(),
            r.geste,
            r.numero,
        )
    };
    let dits = raccourcis.iter().map(un);
    if json {
        json_list(dits)
    } else {
        dits.collect()
    }
}

pub fn mouse_text(x: i32, y: i32, json: bool) -> String {
    if json {
        format!("\n{{\n    \"x\": {x},\n    \"y\": {y}\n}}\n")
    } else {
        format!("{x}, {y}")
    }
}

/// Whoever asks Hyprland its version decides the language it speaks to it: we
/// give the one we understand, and we say who we are next to it.
pub fn version_text(json: bool) -> String {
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
    // Kinesis uses none of these libraries.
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

pub fn machine_text() -> String {
    let lire = |fichier: &str| std::fs::read_to_string(fichier).unwrap_or_default();
    format!(
        "{}\n\nSystem Information:\nSystem name: Linux\nRelease: {}Version: {}\n\nos-release: {}",
        version_text(false),
        lire("/proc/sys/kernel/osrelease"),
        lire("/proc/sys/kernel/version"),
        lire("/etc/os-release"),
    )
}

pub fn status_text(nature: &str, json: bool) -> String {
    if json {
        format!("\n{{\n    \"configProvider\": \"lua\",\n    \"backend\": \"{nature}\"\n}}\n")
    } else {
        format!("\nconfigProvider: lua\nbackend: {nature}\n")
    }
}

pub fn submode_text(nom: &str, json: bool) -> String {
    let nom = if nom.is_empty() { "default" } else { nom };
    if json {
        json_string(nom) + "\n"
    } else {
        format!("{nom}\n")
    }
}

pub fn faults_text(fautes: &[String], json: bool) -> String {
    if !json {
        return fautes.join("\n") + "\n";
    }
    let fautes: Vec<_> = match fautes {
        [] => vec![json_string("")],
        _ => fautes.iter().map(|faute| json_string(faute)).collect(),
    };
    format!("[\n\t{}\n]\n", fautes.join(",\n\t"))
}

/// What the configuration uses and Hyprland abandons.
pub fn deprecated_text(regles: &[RegleEcran], json: bool) -> String {
    let ecrit = |regle: &RegleEcran| regle.dits.iter().any(|(nom, _)| nom == "on_created_empty");
    let avis = "on_created_empty workspace rule: Rather than on_created_empty, use a Lua handler \
                for the \"workspace.created\" event that checks the workspace's .is_empty field";
    match (regles.iter().any(ecrit), json) {
        (true, true) => json_list([json_string(avis)]),
        (true, false) => format!("{avis}\n"),
        (false, true) => "[]".into(),
        (false, false) => "all good!".into(),
    }
}

/// Each key, its original value and the present one. Kinesis does not have
/// the sentences of Hyprland to explain them.
pub fn settings_descriptions(configuration: &Configuration) -> String {
    let dites = kinesis_config::settings().map(|(cle, _)| {
        let seule = |valeur: Option<Valeur>| {
            let json = valeur.map(|valeur| options::as_getoption(cle, &valeur).json);
            let json = json.unwrap_or_default();
            json.split_once(": ")
                .map_or("null".into(), |(_, v)| v.to_owned())
        };
        format!(
            "    {{\n        \"name\": {},\n        \"description\": \"\",\n        \
             \"default\": {},\n        \"current\": {}\n    }}",
            json_string(&cle.replacen('.', ":", 1)),
            seule(options::default_value(cle)),
            seule(configuration.value_of(cle)),
        )
    });
    format!("[\n\n{}\n]\n", dites.collect::<Vec<_>>().join(",\n"))
}

pub fn evaluation_text(evaluation: &Evaluation) -> String {
    let fautes = evaluation.fautes.iter().map(|f| format!("error: {f}"));
    let avis = evaluation.avis.iter().map(|a| format!("warning: {a}"));
    let lignes: Vec<_> = fautes.chain(avis).collect();
    if lignes.is_empty() {
        "ok".into()
    } else {
        lignes.join("\n")
    }
}

/// A window only has its border, until REN-1.
pub fn decorations_text(json: bool) -> String {
    if json {
        "[{\n\"decorationName\": \"Border\",\n\"priority\": 10000\n}]".into()
    } else {
        "Decoration\tPriority\nBorder\t10000\n".into()
    }
}

pub fn property_text(suivie: &Suivie, nom: &str, json: bool) -> String {
    let jugement = &suivie.jugement;
    let vaut = match nom {
        "border_size" => suivie.bord.to_string(),
        "opacity" => suivie.opacite.to_string(),
        "fullscreen" => suivie
            .place
            .map_or(0, |place| fullscreen_level(place.etat))
            .to_string(),
        "rounding" => "0".into(),
        "no_focus" => jugement.sans_clavier.to_string(),
        "no_follow_mouse" => jugement.sans_survol.to_string(),
        "no_initial_focus" => jugement.sans_activation.to_string(),
        "no_title_bar" => jugement.sans_barre.to_string(),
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
