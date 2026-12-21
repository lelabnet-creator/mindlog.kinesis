//! Écrit la disposition compilée : `disposition fr oss compose:ralt`.
use xkbcommon::xkb::{Context, Keymap};

fn main() {
    let mut mots = std::env::args().skip(1);
    let mut mot = || mots.next().unwrap_or_default();
    let (nom, variante, options) = (mot(), mot(), mot());
    let contexte = Context::new(0);
    match Keymap::new_from_names(&contexte, "", "", &*nom, &*variante, Some(options), 0) {
        Some(disposition) => print!("{}", disposition.get_as_string(1)),
        None => eprintln!("disposition refusée"),
    }
}
