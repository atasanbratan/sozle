//! Recognized words to the text that is typed.

use crate::store::Word;

pub fn join(words: impl IntoIterator<Item = tinyasr::Word>) -> String {
    let mut text = String::new();
    for w in words {
        if !text.is_empty() && !w.join {
            text.push(' ');
        }
        text.push_str(&w.text);
    }
    text
}

/// Writes the user's words the way they want, wherever one of their misheard forms stands as whole words, in any case.
pub fn fix(text: &str, words: &[Word]) -> String {
    let mut fixes: Vec<(Vec<char>, &str)> =
        words.iter().flat_map(|w| w.heard.iter().map(|h| (h.trim().to_lowercase().chars().collect(), w.text.as_str()))).filter(|(h, _): &(Vec<char>, _)| !h.is_empty()).collect();
    fixes.sort_by_key(|(h, _)| std::cmp::Reverse(h.len())); // "three jays" before "three"
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut inside_word) = (text, false);
    while let Some(c) = rest.chars().next() {
        let hit = fixes.iter().find_map(|(heard, right)| if inside_word { None } else { Some((after(rest, heard)?, right)) });
        if let Some((n, right)) = hit {
            out.push_str(right);
            rest = &rest[n..];
            inside_word = true;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            inside_word = c.is_alphanumeric();
        }
    }
    out
}

/// The length of `heard` at the start of `s`, if it stands there as whole words.
fn after(s: &str, heard: &[char]) -> Option<usize> {
    let mut want = heard.iter();
    for (i, c) in s.char_indices() {
        if want.len() == 0 {
            return (!c.is_alphanumeric()).then_some(i);
        }
        if !c.to_lowercase().all(|l| want.next() == Some(&l)) {
            return None;
        }
    }
    (want.len() == 0).then_some(s.len())
}

/// Ready for the next sentence, unless the language does not put spaces between words.
pub fn spaced(text: &str) -> String {
    let no_space = |c: char| matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3000}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}');
    if text.chars().last().is_none_or(no_space) { text.into() } else { format!("{text} ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_whole_words_only() {
        let word = |text: &str, heard: &[&str]| Word { text: text.into(), heard: heard.iter().map(|h| h.to_string()).collect() };
        let w = [word("Gemini", &["jemini", "gem in I"]), word("sözle", &["сёзле"]), word("Three.js", &["three jays"]), word("3", &["three"]), word("empty", &[" "])];
        assert_eq!(fix("Ask Jemini, not jeminis.", &w), "Ask Gemini, not jeminis.");
        assert_eq!(fix("gem in i", &w), "Gemini");
        assert_eq!(fix("Это СЁЗЛЕ!", &w), "Это sözle!");
        assert_eq!(fix("three jays three", &w), "Three.js 3");
        assert_eq!(fix("", &w), "");
        assert_eq!(fix("İstanbul şäher", &w), "İstanbul şäher");
    }

    #[test]
    fn a_space_follows_unless_the_language_has_none() {
        assert_eq!(spaced("Salam."), "Salam. ");
        assert_eq!(spaced("你好。"), "你好。");
        assert_eq!(spaced(""), ""); // silence types nothing
    }
}
