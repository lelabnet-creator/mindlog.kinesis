//! Real, confined applications show up and receive typing.
//!
//! Each one copies into its title what is typed there.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use kinesis_banc::SESSION;
use kinesis_ipc::{Demande, Fenetre};

use crate::banc::{Application, Banc, VUE};

/// The evdev codes of "bonjour": the letters are in the same place in
/// QWERTY and in AZERTY.
const BONJOUR: [u32; 7] = [48, 24, 49, 36, 24, 22, 19];

fn try_app(nom: &str, programme: &[&str]) {
    let banc = Banc::new();
    let depart = Instant::now();
    let Some(application) = Application::launch(&banc, nom, programme) else {
        return;
    };
    let fenetre =
        |quoi: &str, condition: &dyn Fn(&Fenetre) -> bool| application.window(quoi, condition);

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

    // It may only be ready to read a bit after its first frame: a lost
    // letter is typed again — long after, for one that is only late would
    // come twice.
    let limite = Instant::now() + Duration::from_secs(10);
    let mut titre = ouverte.titre;
    for (rang, lettre) in BONJOUR.into_iter().enumerate() {
        // The title may also change by itself, when the application starts.
        let attendu = &"bonjour"[..=rang];
        while !titre.contains(attendu) {
            assert!(Instant::now() < limite, "{nom} n'a reçu que « {titre} »");
            banc.request(&Demande::Touches(vec![lettre]));
            let essai = Instant::now() + Duration::from_secs(2);
            while !titre.contains(attendu) && Instant::now() < essai {
                std::thread::sleep(Duration::from_millis(5));
                titre = banc.state().fenetres[0].titre.clone();
            }
        }
    }
    assert!(titre.contains("bonjour"), "{nom} : « {titre} »");

    if let Some(ou) = std::env::var_os("KINESIS_CAPTURES") {
        // Time for the application to draw what it received.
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
    try_app(
        "kitty",
        &["kitty", "--config", "NONE", "sh", "-c", recopier],
    );
}

#[test]
fn gtk4() {
    try_app("gtk4", &["python3", &format!("{SESSION}/gtk4.py")]);
}

#[test]
fn qt6() {
    try_app("qt6", &["qml6", &format!("{SESSION}/qt6.qml")]);
}

#[test]
fn firefox() {
    try_app(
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
