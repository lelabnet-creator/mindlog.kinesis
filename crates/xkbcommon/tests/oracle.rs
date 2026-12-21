//! Notre clavier face au vrai `libxkbcommon`, touche par touche.
//!
//! La bibliothèque C est chargée à l'exécution. Absente, les essais le disent
//! et s'arrêtent là : elle n'est pas nécessaire pour compiler Kinesis.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::ptr::null;

use xkbcommon::xkb::{self, KeyDirection, Keycode};
use xkbcommon_dl as c;

/// Disposition, variante, options.
const CLAVIERS: [(&str, &str, &str); 12] = [
    ("us", "", ""),
    ("fr", "", ""),
    ("fr", "oss", "compose:ralt"),
    ("fr", "bepo", ""),
    ("de", "neo", ""),
    ("us,fr", "", "grp:alt_shift_toggle"),
    ("us,ru,il", ",phonetic,", "grp:win_space_toggle,caps:escape"),
    ("us,de", "", "grp:switch,grp_led:scroll"),
    (
        "fr,us",
        "oss,intl",
        "ctrl:nocaps,lv3:ralt_switch,shift:breaks_caps",
    ),
    (
        "us",
        "altgr-intl",
        "caps:ctrl_modifier,shift:both_capslock_cancel",
    ),
    ("ca", "multix", "lv5:rctrl_switch"),
    ("jp", "", "caps:shiftlock"),
];

/// Les codes X11 d'un clavier : codes evdev décalés de 8.
const CODES: std::ops::RangeInclusive<u32> = 9..=255;

/// Les touches qui agissent sur l'état, en plus de quelques lettres.
const VIVES: [u32; 22] = [
    50, 62, 37, 105, 64, 108, 133, 134, 66, 77, 78, 135, 65, 9, 24, 38, 52, 10, 20, 34, 94, 87,
];

struct Original {
    lib: &'static c::XkbCommon,
    disposition: *mut c::xkb_keymap,
    etat: *mut c::xkb_state,
}

impl Original {
    fn nomme(lib: &'static c::XkbCommon, (nom, variante, options): (&str, &str, &str)) -> Self {
        let textes = [nom, variante, options].map(|t| CString::new(t).unwrap());
        let noms = c::xkb_rule_names {
            rules: null(),
            model: null(),
            layout: textes[0].as_ptr(),
            variant: textes[1].as_ptr(),
            options: textes[2].as_ptr(),
        };
        // SAFETY: les textes vivent jusqu'à la fin de l'appel.
        Self::avec(lib, |contexte| unsafe {
            (lib.xkb_keymap_new_from_names)(
                contexte,
                &raw const noms,
                c::xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            )
        })
    }

    fn relu(lib: &'static c::XkbCommon, texte: &str) -> Self {
        let texte = CString::new(texte).unwrap();
        // SAFETY: le texte vit jusqu'à la fin de l'appel.
        Self::avec(lib, |contexte| unsafe {
            (lib.xkb_keymap_new_from_string)(
                contexte,
                texte.as_ptr(),
                c::xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                c::xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            )
        })
    }

    fn avec(
        lib: &'static c::XkbCommon,
        compiler: impl FnOnce(*mut c::xkb_context) -> *mut c::xkb_keymap,
    ) -> Self {
        // SAFETY: chaque pointeur est vérifié avant de servir au suivant ; ils
        // ne sont pas libérés, un essai est court.
        unsafe {
            let contexte = (lib.xkb_context_new)(c::xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
            assert!(!contexte.is_null());
            let disposition = compiler(contexte);
            assert!(
                !disposition.is_null(),
                "la bibliothèque C refuse la disposition"
            );
            let etat = (lib.xkb_state_new)(disposition);
            assert!(!etat.is_null());
            Self {
                lib,
                disposition,
                etat,
            }
        }
    }

    fn symboles(&self, code: u32) -> Vec<u32> {
        let mut debut = std::ptr::null_mut();
        // SAFETY: la bibliothèque rend un tableau de cette longueur, qui vit
        // autant que la disposition.
        unsafe {
            let combien = (self.lib.xkb_state_key_get_syms)(self.etat, code, &raw mut debut);
            tranche(debut, combien)
        }
    }

    fn symboles_du_niveau(&self, code: u32, groupe: u32, niveau: u32) -> Vec<u32> {
        let mut debut = null();
        // SAFETY: comme `symboles`.
        unsafe {
            let combien = (self.lib.xkb_keymap_key_get_syms_by_level)(
                self.disposition,
                code,
                groupe,
                niveau,
                &raw mut debut,
            );
            tranche(debut, combien)
        }
    }

    fn mods(&self, lesquels: u32) -> u32 {
        // SAFETY: l'état est valide.
        unsafe { (self.lib.xkb_state_serialize_mods)(self.etat, composante(lesquels)) }
    }

    fn groupe(&self, lesquels: u32) -> u32 {
        // SAFETY: l'état est valide.
        unsafe { (self.lib.xkb_state_serialize_layout)(self.etat, composante(lesquels)) }
    }

    fn touche(&self, code: u32, sens: KeyDirection) -> u32 {
        let sens = match sens {
            KeyDirection::Down => c::xkb_key_direction::XKB_KEY_DOWN,
            KeyDirection::Up => c::xkb_key_direction::XKB_KEY_UP,
        };
        // SAFETY: l'état est valide.
        unsafe { (self.lib.xkb_state_update_key)(self.etat, code, sens) }.bits()
    }
}

fn composante(bits: u32) -> c::xkb_state_component {
    c::xkb_state_component::from_bits_truncate(bits)
}

/// # Safety
///
/// `debut` désigne `combien` valeurs, ou rien si `combien` est nul.
unsafe fn tranche(debut: *const u32, combien: i32) -> Vec<u32> {
    match usize::try_from(combien) {
        Ok(combien) if combien > 0 && !debut.is_null() => {
            // SAFETY: condition de la fonction.
            unsafe { std::slice::from_raw_parts(debut, combien) }.to_vec()
        }
        _ => Vec::new(),
    }
}

fn bruts(symboles: &[xkb::Keysym]) -> Vec<u32> {
    symboles.iter().map(|s| s.raw()).collect()
}

fn notre((nom, variante, options): (&str, &str, &str)) -> xkb::Keymap {
    let contexte = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    xkb::Keymap::new_from_names(&contexte, "", "", nom, variante, Some(options.into()), 0)
        .unwrap_or_else(|| panic!("{nom} {variante} {options} refusée"))
}

fn original() -> Option<&'static c::XkbCommon> {
    let lib = c::xkbcommon_option();
    if lib.is_none() {
        eprintln!("libxkbcommon absente : rien à comparer");
    }
    lib
}

/// Un hasard rejouable (xorshift).
struct Hasard(u64);

impl Hasard {
    fn sous(&mut self, borne: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % borne
    }
}

fn comparer_les_symboles(clavier: &impl std::fmt::Debug, nous: &xkb::Keymap, eux: &Original) {
    for code in CODES {
        let touche = Keycode::new(code);
        // Une touche sans symbole ne sert à personne : la répétition de l'une
        // ou de l'autre importe peu.
        if !nous.key_get_syms_by_level(touche, 0, 0).is_empty() {
            // SAFETY: la disposition est valide.
            let repete = unsafe { (eux.lib.xkb_keymap_key_repeats)(eux.disposition, code) } != 0;
            assert_eq!(
                nous.key_repeats(touche),
                repete,
                "{clavier:?} : répétition de {code}"
            );
        }
        for groupe in 0..nous.num_layouts() {
            // SAFETY: la disposition est valide.
            let niveaux =
                unsafe { (eux.lib.xkb_keymap_num_levels_for_key)(eux.disposition, code, groupe) };
            assert_eq!(
                nous.num_levels_for_key(touche, groupe),
                niveaux,
                "{clavier:?} : niveaux de {code}, groupe {groupe}"
            );
            for niveau in 0..8 {
                assert_eq!(
                    bruts(nous.key_get_syms_by_level(Keycode::new(code), groupe, niveau)),
                    eux.symboles_du_niveau(code, groupe, niveau),
                    "{clavier:?} : touche {code}, groupe {groupe}, niveau {niveau}"
                );
            }
        }
    }
}

#[test]
fn les_symboles_sont_les_memes() {
    let Some(lib) = original() else { return };
    for clavier in CLAVIERS {
        comparer_les_symboles(&clavier, &notre(clavier), &Original::nomme(lib, clavier));
    }
}

#[test]
fn un_client_relit_notre_disposition() {
    let Some(lib) = original() else { return };
    for clavier in CLAVIERS {
        let nous = notre(clavier);
        let texte = nous.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        comparer_les_symboles(&clavier, &nous, &Original::relu(lib, &texte));
    }
}

#[test]
fn les_frappes_ont_le_meme_effet() {
    let Some(lib) = original() else { return };
    for (rang, clavier) in CLAVIERS.into_iter().enumerate() {
        for graine in 1..=40 {
            let nous = notre_etat(clavier);
            jouer(
                clavier,
                nous,
                &Original::nomme(lib, clavier),
                graine * 7919 + rang as u64,
            );
        }
    }
}

/// Aucune disposition livrée n'a de loquets : on en met sur Ctrl, Maj, Super et
/// Alt, avec et sans passage au verrou.
#[test]
fn les_loquets_ont_le_meme_effet() {
    let Some(lib) = original() else { return };
    let contexte = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let base = notre(("us,fr", "", "")).get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
    let variantes = [
        [
            "LatchMods(modifiers = Control)",
            "LatchMods(modifiers = Shift, clearLocks)",
            "LatchGroup(group = +1)",
        ],
        [
            "LatchMods(modifiers = Control, latchToLock)",
            "LatchMods(modifiers = Shift, clearLocks, latchToLock)",
            "LatchGroup(group = +1, latchToLock)",
        ],
        [
            "LatchMods(modifiers = Control + Shift)",
            "SetGroup(group = +1, clearLocks)",
            "LatchGroup(group = 2, clearLocks)",
        ],
        [
            "LockGroup(group = +1)",
            "LatchMods(modifiers = Shift, latchToLock)",
            "LatchGroup(group = +1, clearLocks, latchToLock)",
        ],
    ];
    for (rang, actions) in variantes.into_iter().enumerate() {
        let mut texte = base.clone();
        for (avant, apres) in ["Control", "Shift", "Mod4"].into_iter().zip(actions) {
            let avant = format!("SetMods(modifiers = {avant}, clearLocks)");
            assert!(texte.contains(&avant), "{avant} absent");
            texte = texte.replace(&avant, apres);
        }
        let nous = xkb::Keymap::new_from_string(&contexte, texte.clone(), 1, 0).unwrap();
        for graine in 1..=150 {
            let nom = ("loquets", actions[0], actions[2]);
            jouer(
                nom,
                xkb::State::new(&nous),
                &Original::relu(lib, &texte),
                graine * 104_729 + rang as u64,
            );
        }
    }
}

fn notre_etat(clavier: (&str, &str, &str)) -> xkb::State {
    xkb::State::new(&notre(clavier))
}

fn jouer(clavier: (&str, &str, &str), mut nous: xkb::State, eux: &Original, graine: u64) {
    let mut hasard = Hasard(graine);
    let mut enfoncees: Vec<u32> = Vec::new();
    let mut histoire = Vec::new();
    for _ in 0..120 {
        // Relâcher une touche enfoncée, ou en enfoncer une autre.
        let (code, sens) = if !enfoncees.is_empty() && hasard.sous(5) > 1 || enfoncees.len() > 4 {
            (
                enfoncees.swap_remove(hasard.sous(enfoncees.len())),
                KeyDirection::Up,
            )
        } else {
            let code = VIVES[hasard.sous(VIVES.len())];
            if enfoncees.contains(&code) {
                continue;
            }
            enfoncees.push(code);
            (code, KeyDirection::Down)
        };
        histoire.push((code, sens));
        let ou = || format!("{clavier:?}, graine {graine}, après {histoire:?}");
        let change = nous.update_key(Keycode::new(code), sens);
        assert_eq!(change, eux.touche(code, sens), "changements : {}", ou());
        for lesquels in [1, 2, 4, 8] {
            assert_eq!(
                nous.serialize_mods(lesquels) & 0xff,
                eux.mods(lesquels) & 0xff,
                "mods {lesquels} : {}",
                ou()
            );
        }
        for lesquels in [16, 32, 64, 128] {
            assert_eq!(
                nous.serialize_layout(lesquels),
                eux.groupe(lesquels),
                "groupe {lesquels} : {}",
                ou()
            );
        }
        for code in [24, 38, 11, 20, 34, 87, 94] {
            assert_eq!(
                bruts(nous.key_get_syms(Keycode::new(code))),
                eux.symboles(code),
                "touche {code} : {}",
                ou()
            );
        }
    }
}

#[test]
fn changer_de_groupe_garde_la_bascule() {
    // Smithay impose un groupe par `update_mask`, puis suit les touches.
    let mut etat = notre_etat(("us,fr", "", "grp:alt_shift_toggle"));
    etat.update_mask(0, 0, 0, 0, 0, 1);
    let a = |etat: &xkb::State| etat.key_get_one_sym(Keycode::new(24));
    assert_eq!(a(&etat), xkb::Keysym::a);
    for (code, sens) in [
        (64, KeyDirection::Down),
        (50, KeyDirection::Down),
        (50, KeyDirection::Up),
        (64, KeyDirection::Up),
    ] {
        etat.update_key(Keycode::new(code), sens);
    }
    assert_eq!(a(&etat), xkb::Keysym::q);
}

#[test]
fn les_voyants_suivent_les_verrous() {
    let mut etat = notre_etat(("fr", "", ""));
    let disposition = etat.get_keymap();
    let majuscules = disposition.led_get_index(xkb::LED_NAME_CAPS);
    assert_ne!(majuscules, xkb::LED_INVALID);
    assert!(!etat.led_index_is_active(majuscules));
    etat.update_key(Keycode::new(66), KeyDirection::Down);
    assert!(etat.led_index_is_active(majuscules));
    assert_eq!(disposition.led_get_index("Inconnu"), xkb::LED_INVALID);
}

#[test]
fn les_groupes_ont_un_nom() {
    let disposition = notre(("us,fr", "", ""));
    assert_eq!(
        disposition.layouts().collect::<Vec<_>>(),
        ["English (US)", "French"]
    );
}

#[test]
fn une_disposition_fausse_est_refusee() {
    let contexte = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let nommee = |nom| xkb::Keymap::new_from_names(&contexte, "", "", nom, "", None, 0);
    assert!(nommee("n-existe-pas").is_none());
    assert!(nommee("fr").is_some());
    let texte = |t: &str| xkb::Keymap::new_from_string(&contexte, t.into(), 1, 0);
    assert!(texte("xkb_keymap {").is_none());
}
