//! The texts of the apps in the user's language. What the code says in English is the key in strings.txt: below it
//! stand the Russian and the Turkmen text, with a `{}` in the same order for everything that is filled in.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Code and own name.
pub const LANGUAGES: [(&str, &str); 3] = [("en", "English"), ("ru", "Русский"), ("tk", "Türkmençe")];

/// English until [`set`] says otherwise, as for scripts and agents on the command line.
static NOW: AtomicUsize = AtomicUsize::new(0);

/// Takes the first of these that the apps speak ("ru-RU" and "tk_TM.UTF-8" count too), or English.
pub fn set<S: AsRef<str>>(wanted: impl IntoIterator<Item = S>) {
    let known = |w: S| LANGUAGES.iter().position(|(code, _)| w.as_ref().split(['-', '_', '.']).next() == Some(code));
    NOW.store(wanted.into_iter().find_map(known).unwrap_or(0), Ordering::Relaxed);
}

pub fn code() -> &'static str {
    LANGUAGES[NOW.load(Ordering::Relaxed)].0
}

/// The text in the language now set; as it is, if it has no translation.
pub fn t(english: &'static str) -> &'static str {
    match NOW.load(Ordering::Relaxed) {
        0 => english,
        n => table().get(english).map_or(english, |x| x[n - 1]),
    }
}

/// Puts the parts where the text says `{}`.
pub fn fill(text: &str, parts: &[&dyn Display]) -> String {
    let mut pieces = text.split("{}");
    let mut out = pieces.next().unwrap_or_default().to_string();
    for (part, piece) in parts.iter().zip(pieces) {
        out += &format!("{part}{piece}");
    }
    out
}

fn table() -> &'static HashMap<&'static str, [&'static str; 2]> {
    static TABLE: OnceLock<HashMap<&str, [&str; 2]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let lines: Vec<&str> = include_str!("strings.txt").lines().collect();
        lines.chunks(4).filter_map(|c| Some((*c.first()?, [*c.get(1)?, *c.get(2)?]))).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_text_is_translated() {
        let lines: Vec<&str> = include_str!("strings.txt").lines().collect();
        for c in lines.chunks(4) {
            assert!(c.len() >= 3 && c[..3].iter().all(|l| !l.is_empty()) && c.get(3).is_none_or(|l| l.is_empty()), "{c:?}");
            assert!(c[..3].iter().all(|l| l.matches("{}").count() == c[0].matches("{}").count()), "{c:?}");
        }
        assert_eq!(table().len(), lines.len().div_ceil(4), "a text stands twice");
        let mut code = String::new();
        let mut dirs = ["src", "../desktop/src", "../android/engine/src"].map(|d| Path::new(env!("CARGO_MANIFEST_DIR")).join(d)).to_vec();
        while let Some(d) = dirs.pop() {
            for f in std::fs::read_dir(d).unwrap().map(|f| f.unwrap().path()) {
                if f.is_dir() {
                    dirs.push(f);
                } else if f.extension().is_some_and(|e| e == "rs") && !f.ends_with("tr.rs") {
                    code += &std::fs::read_to_string(f).unwrap();
                }
            }
        }
        let used: Vec<&str> = code.match_indices("t(\"").filter(|(i, _)| !code[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')).map(|(i, _)| code[i + 3..].split('"').next().unwrap()).collect();
        assert!(used.len() > 150, "{}", used.len());
        let missing: Vec<_> = used.iter().filter(|u| !table().contains_key(*u)).collect();
        assert!(missing.is_empty(), "not in strings.txt: {missing:#?}");
        let names = crate::packs::LANGUAGES.iter().map(|l| l.1).collect::<Vec<_>>();
        assert!(names.iter().all(|n| table().contains_key(n)));
        let unused: Vec<_> = table().keys().filter(|k| !used.contains(k) && !names.contains(*k)).collect();
        assert!(unused.is_empty(), "no longer used: {unused:#?}");
    }

    #[test]
    fn fills_in() {
        assert_eq!(fill("{} of {} MB", &[&1, &"x{}"]), "1 of x{} MB");
        assert_eq!(fill("nothing", &[]), "nothing");
    }
}
