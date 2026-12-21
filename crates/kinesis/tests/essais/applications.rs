//! De vraies applications, enfermées, s'affichent et reçoivent la frappe.
//!
//! Chacune recopie dans son titre ce qu'on y tape.

use std::fs::{self, File};
use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};

use kinesis_banc::{SESSION, enfermer};
use kinesis_ipc::{Demande, Fenetre};

use crate::banc::{Banc, VUE};

/// Les codes evdev de « bonjour » : les lettres sont au même endroit en
/// QWERTY et en AZERTY.
const BONJOUR: [u32; 7] = [48, 24, 49, 36, 24, 22, 19];

struct Application(Child);

impl Drop for Application {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn essayer(nom: &str, programme: &[&str]) {
    let premier = Path::new("/usr/bin").join(programme[0]);
    if !Path::new("/usr/bin/bwrap").exists() || !premier.exists() {
        eprintln!("{nom} non essayé : {} ou bwrap absent", premier.display());
        return;
    }
    let banc = Banc::new();
    let dossier = banc.dossier.join(nom);
    fs::create_dir(&dossier).unwrap();
    let clients = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/essais/clients");
    for client in fs::read_dir(clients).unwrap() {
        let client = client.unwrap();
        fs::copy(client.path(), dossier.join(client.file_name())).unwrap();
    }
    let journal = File::create(dossier.join("journal")).unwrap();
    let depart = Instant::now();
    let _application = Application(
        enfermer(&banc.dossier.join("wayland-1"), &dossier)
            .args(programme)
            .stdout(journal.try_clone().unwrap())
            .stderr(journal)
            .spawn()
            .unwrap(),
    );
    let dit = || fs::read_to_string(dossier.join("journal")).unwrap_or_default();
    let fenetre = |quoi: &str, condition: &dyn Fn(&Fenetre) -> bool| {
        let limite = Instant::now() + Duration::from_secs(20);
        loop {
            let fenetres = banc.etat().fenetres;
            if let Some(fenetre) = fenetres.iter().find(|f| condition(f)) {
                return fenetre.clone();
            }
            assert!(
                Instant::now() < limite,
                "{nom} : {quoi}\n{fenetres:#?}\n{}",
                dit()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    let ouverte = fenetre("rien ne s'ouvre", &|f| {
        f.active && f.taille.0 > 1 && f.titre.contains(nom)
    });
    println!("{nom} : {:?} en {:?}", ouverte.taille, depart.elapsed());
    let (x, y) = ouverte.position;
    let (largeur, hauteur) = ouverte.taille;
    assert!(
        x >= 0 && y >= 0 && x + largeur <= VUE.0 && y + hauteur <= VUE.1,
        "{nom} dépasse : {ouverte:?}"
    );

    // Elle peut n'être prête à lire qu'un peu après sa première image : une
    // lettre perdue se retape.
    let limite = Instant::now() + Duration::from_secs(10);
    let mut titre = ouverte.titre;
    for lettre in BONJOUR {
        let avant = titre.clone();
        while titre == avant {
            assert!(Instant::now() < limite, "{nom} n'a reçu que « {titre} »");
            banc.demander(&Demande::Touches(vec![lettre]));
            let essai = Instant::now() + Duration::from_millis(500);
            while titre == avant && Instant::now() < essai {
                std::thread::sleep(Duration::from_millis(5));
                titre = banc.etat().fenetres[0].titre.clone();
            }
        }
    }
    assert!(titre.contains("bonjour"), "{nom} : « {titre} »");

    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        // Le temps que l'application dessine ce qu'elle a reçu.
        std::thread::sleep(Duration::from_millis(300));
        banc.capture();
        let image = Path::new(&ou).join(format!("{nom}.png"));
        fs::copy(banc.dossier.join("capture.png"), image).unwrap();
    }
}

#[test]
fn kitty() {
    let recopier = r#"stty -icanon -echo; t=; printf '\033]2;kitty\007'
        while l=$(dd bs=1 count=1 2>/dev/null); do
            t="$t$l"; printf '\033]2;kitty %s\007%s' "$t" "$l"
        done"#;
    essayer(
        "kitty",
        &["kitty", "--config", "NONE", "sh", "-c", recopier],
    );
}

#[test]
fn gtk4() {
    essayer("gtk4", &["python3", &format!("{SESSION}/gtk4.py")]);
}

#[test]
fn qt6() {
    essayer("qt6", &["qml6", &format!("{SESSION}/qt6.qml")]);
}

#[test]
fn firefox() {
    essayer(
        "firefox",
        &[
            "sh",
            "-c",
            &format!(
                r#"mkdir /tmp/profil && cat > /tmp/profil/user.js <<'FIN'
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.preonboarding.enabled", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("termsofuse.bypassNotification", true);
FIN
exec firefox --no-remote --profile /tmp/profil file://{SESSION}/firefox.html"#
            ),
        ],
    );
}
