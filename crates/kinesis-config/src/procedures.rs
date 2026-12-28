//! The named procedures of `kinesis.db` (QUO-31): what their names may be,
//! and what a text in Lua calls, told without running it.

use std::collections::{BTreeMap, BTreeSet};

use luna_core::frontend::lexer::Lexer;
use luna_core::frontend::token::Token;
use luna_core::version::LuaVersion;

/// What the call of a procedure starts with, in Lua as in a shortcut.
pub const APPEL: &str = "proc.";
/// The name the others give to the domain of the user.
pub const MAISON: &str = "kinesis";

const RESERVES: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "global", "goto",
    "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// One of them, the way the engine takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Procedure {
    /// Whole: `open`, or `desktop.open`.
    pub nom: String,
    pub texte: String,
    /// The one it takes the place of.
    pub remplace: Option<String>,
}

/// The domain, if it is that of a client, and the name in it.
pub fn split_name(nom: &str) -> (Option<&str>, &str) {
    match nom.rsplit_once('.') {
        Some((domaine, court)) => (Some(domaine), court),
        None => (None, nom),
    }
}

/// A single way to write a name: two that differ by a capital would be taken
/// for one another. The one of the domain is not judged here.
pub fn check_name(nom: &str) -> Result<(), String> {
    let (domaine, court) = split_name(nom);
    if domaine == Some(MAISON) {
        return Err(format!("s'écrit « {court} », sans domaine"));
    }
    let permis =
        |lettre: char| lettre.is_ascii_lowercase() || lettre.is_ascii_digit() || lettre == '_';
    if !court.starts_with(|lettre: char| lettre.is_ascii_lowercase()) || !court.chars().all(permis)
    {
        return Err("un nom s'écrit avec a-z, 0-9 et « _ », et commence par une lettre".into());
    }
    if RESERVES.contains(&court) {
        return Err(format!("« {court} » est un mot de Lua"));
    }
    if court == MAISON {
        return Err(format!("« {MAISON} » est le nom d'un domaine"));
    }
    Ok(())
}

/// The words of a text, without the spaces nor the comments. A text that does
/// not read stops there: running it says why.
fn words(texte: &str) -> Vec<(Token, u32)> {
    let mut lecteur = Lexer::new(texte.as_bytes(), LuaVersion::Lua55);
    std::iter::from_fn(|| {
        let mot = lecteur.next_token().ok()?;
        (mot.tok != Token::Eof).then_some((mot.tok, mot.line))
    })
    .collect()
}

/// Do these two texts say the same thing, but for the layout and the
/// comments?
pub fn same_code(un: &str, autre: &str) -> bool {
    let mots = |texte| words(texte).into_iter().map(|(mot, _)| mot);
    mots(un).eq(mots(autre))
}

/// `proc.desktop.open`, line 3: what follows `proc`, two names at most.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    pub chemin: Vec<String>,
    pub ligne: u32,
}

/// Does this text put something else under the global name `proc`? The other
/// files it is read with then speak of that one.
pub fn takes_the_name(texte: &str) -> bool {
    let mots = words(texte);
    let mot = |rang: usize| mots.get(rang).map(|(mot, _)| mot);
    (0..mots.len()).any(|rang| {
        // After a brace or a comma, it is the field of a table.
        let avant = rang.checked_sub(1).and_then(mot);
        matches!(mot(rang), Some(Token::Name(nom)) if &**nom == "proc")
            && matches!(mot(rang + 1), Some(Token::Assign))
            && !matches!(
                avant,
                Some(Token::Local | Token::Dot | Token::LBrace | Token::Comma)
            )
    })
}

/// The procedures a text names. What it computes (`proc[name]`) is not seen,
/// and a text that has a `proc` of its own names none.
pub fn cited(texte: &str) -> Vec<Citation> {
    let mots = words(texte);
    let mot = |rang: usize| mots.get(rang).map(|(mot, _)| mot);
    let est_proc = |rang| matches!(mot(rang), Some(Token::Name(nom)) if &**nom == "proc");
    let mut citations = Vec::new();
    // The parameters of a function, once its parenthesis is open.
    let mut parametres = false;
    for (rang, (_, ligne)) in mots.iter().enumerate() {
        let avant = rang.checked_sub(1).and_then(mot);
        match mot(rang) {
            Some(Token::Function) => parametres = true,
            Some(Token::RParen) => parametres = false,
            _ => {}
        }
        if !est_proc(rang) || matches!(avant, Some(Token::Dot | Token::Colon | Token::Goto)) {
            continue;
        }
        let pose = matches!(mot(rang + 1), Some(Token::Assign));
        if pose && matches!(avant, Some(Token::LBrace)) {
            // The field of a table.
            continue;
        }
        let a_lui =
            pose || parametres || matches!(avant, Some(Token::Local | Token::Global | Token::For));
        if a_lui {
            return Vec::new();
        }
        let mut chemin = Vec::new();
        let mut ici = rang + 1;
        while chemin.len() < 2 {
            match (mot(ici), mot(ici + 1), mot(ici + 2)) {
                (Some(Token::Dot), Some(Token::Name(nom)), _) => {
                    chemin.push(nom.to_string());
                    ici += 2;
                }
                (Some(Token::LBracket), Some(Token::Str(nom)), Some(Token::RBracket)) => {
                    chemin.push(String::from_utf8_lossy(nom).into_owned());
                    ici += 3;
                }
                _ => break,
            }
        }
        if !chemin.is_empty() {
            let ligne = *ligne;
            citations.push(Citation { chemin, ligne });
        }
    }
    citations
}

/// What a name leads to, seen from a domain: the same search as the one the
/// prelude does.
#[derive(Debug, PartialEq, Eq)]
pub enum Trouvee {
    /// By its whole name.
    Procedure(String),
    /// A domain, passed along whole.
    Domaine,
    Inconnue(String),
}

pub fn find<T>(
    procedures: &BTreeMap<String, T>,
    domaine: Option<&str>,
    chemin: &[String],
) -> Trouvee {
    let domaines: BTreeSet<_> = procedures
        .keys()
        .filter_map(|nom| split_name(nom).0)
        .collect();
    let whole = |domaine: Option<&str>, court: &str| match domaine {
        Some(domaine) => format!("{domaine}.{court}"),
        None => court.to_owned(),
    };
    let inconnue = || Trouvee::Inconnue(chemin.join("."));
    let Some(premier) = chemin.first() else {
        return inconnue();
    };
    let ici = whole(domaine, premier);
    if procedures.contains_key(&ici) {
        return Trouvee::Procedure(ici);
    }
    let ailleurs = match premier.as_str() {
        MAISON => None,
        autre if domaines.contains(autre) => Some(autre),
        _ => return inconnue(),
    };
    match chemin.get(1) {
        None => Trouvee::Domaine,
        Some(second) => {
            let la_bas = whole(ailleurs, second);
            if procedures.contains_key(&la_bas) {
                Trouvee::Procedure(la_bas)
            } else {
                inconnue()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_a_single_way_to_be_written() {
        for bon in ["open", "open_app2", "desktop.open", "a.b-c.open"] {
            assert_eq!(check_name(bon), Ok(()), "{bon}");
        }
        for faux in [
            "",
            "Open",
            "open app",
            "2open",
            "_open",
            "end",
            "é",
            "kinesis",
            "kinesis.open",
            "desktop.",
            "desktop.end",
            "a-b",
        ] {
            assert!(check_name(faux).is_err(), "{faux}");
        }
    }

    #[test]
    fn the_calls_of_a_text_are_told_without_running_it() {
        let dites = |texte| {
            let citations = cited(texte).into_iter();
            let une = |c: Citation| format!("{}:{}", c.chemin.join("."), c.ligne);
            citations.map(une).collect::<Vec<_>>().join(" ")
        };
        let texte = "-- proc.comment()\nlocal s = 'proc.text'\nproc.a(proc.desktop.b)\n\
                     proc['my-app'].c()\nx.proc.no(); y:proc({ proc = 1 }); proc[s]()\nhl.bind('T', proc.d)";
        assert_eq!(dites(texte), "a:3 desktop.b:3 my-app.c:4 d:6");
        // The third name is that of a field of what `b` is.
        assert_eq!(dites("return proc.a.b.c"), "a.b:1");
        for a_lui in [
            "local proc = io.popen('ls'); proc.lines()",
            "proc = {}; proc.a()",
            "local function f(x, proc) proc.a() end",
        ] {
            assert_eq!(dites(a_lui), "", "{a_lui}");
        }
        assert!(same_code(
            "return function() end",
            "return -- rien\n  function ( ) end"
        ));
        assert!(!same_code("return 1", "return 2"));
        assert!(takes_the_name("local a = 1 proc = { run = a }"));
        for autre in ["local proc = 1", "x.proc = 1", "f({ proc = 1 }, proc.a)"] {
            assert!(!takes_the_name(autre), "{autre}");
        }
    }

    #[test]
    fn a_name_leads_where_the_prelude_goes() {
        let toutes: BTreeMap<_, _> = ["open", "desktop.open", "desktop.close"]
            .map(|nom| (nom.to_owned(), ()))
            .into();
        let mene = |domaine, chemin: &str| {
            let chemin: Vec<_> = chemin.split('.').map(str::to_owned).collect();
            find(&toutes, domaine, &chemin)
        };
        let vers = |nom: &str| Trouvee::Procedure(nom.into());
        assert_eq!(mene(None, "open"), vers("open"));
        assert_eq!(mene(None, "desktop.open"), vers("desktop.open"));
        assert_eq!(mene(Some("desktop"), "open"), vers("desktop.open"));
        assert_eq!(mene(Some("desktop"), "kinesis.open"), vers("open"));
        assert_eq!(mene(None, "desktop"), Trouvee::Domaine);
        for inconnu in ["close", "desktop.absent", "ailleurs.open", "kinesis.close"] {
            assert_eq!(mene(None, inconnu), Trouvee::Inconnue(inconnu.into()));
        }
    }
}
