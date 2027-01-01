//! What sözle keeps on disk: settings, words, history and recordings. Nothing is cached, so the app and the command
//! line can both change it.

use crate::{packs, wav};
use nanoserde::{DeJson, SerJson};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: u64 = 24 * 3600 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, SerJson, DeJson)]
pub enum Mode {
    /// Hold the shortcut to speak, or tap it to start and stop.
    #[default]
    Both,
    Hold,
    Tap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, SerJson, DeJson)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
#[nserde(default)]
pub struct Settings {
    /// The languages the user speaks.
    pub langs: Vec<String>,
    #[nserde(default_with = "shortcut")]
    pub shortcut: String,
    pub mode: Mode,
    /// Empty: the system's default.
    pub mic: String,
    /// Show the words while speaking.
    #[nserde(default_with = "yes")]
    pub live: bool,
    #[nserde(default_with = "yes")]
    pub sounds: bool,
    pub theme: Theme,
    /// Days to keep the history; 0: for ever.
    pub keep_days: u32,
    /// How many of the last recordings to keep.
    #[nserde(default_with = "ten")]
    pub recordings: u32,
}

/// Held with one finger, and not taken by other dictation apps, editors or the system.
fn shortcut() -> String {
    if cfg!(target_os = "macos") { "Alt+Space" } else { "F9" }.into()
}
fn yes() -> bool {
    true
}
fn ten() -> u32 {
    10
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            langs: Vec::new(),
            shortcut: shortcut(),
            mode: Mode::Both,
            mic: String::new(),
            live: yes(),
            sounds: yes(),
            theme: Theme::System,
            keep_days: 0,
            recordings: ten(),
        }
    }
}

/// A word the user wants written `text`, and what the engine makes of it.
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
#[nserde(default)]
pub struct Word {
    pub text: String,
    pub heard: Vec<String>,
}

/// One dictation. Empty text: it could not be written, but its recording may still be there.
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
#[nserde(default)]
pub struct Entry {
    /// When it was spoken (ms since 1970); also the name of its recording.
    pub id: u64,
    pub text: String,
    pub lang: String,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store, String> {
        let s = Store { dir: dir.into() };
        for d in [s.recordings(), packs::folder(&s.dir)] {
            std::fs::create_dir_all(&d).map_err(|e| format!("Cannot use {}: {e}", d.display()))?;
        }
        Ok(s)
    }

    fn recordings(&self) -> PathBuf {
        self.dir.join("recordings")
    }

    fn read<T: DeJson>(&self, file: &str) -> Option<T> {
        let path = self.dir.join(file);
        let text = std::fs::read_to_string(&path).ok()?;
        let value = T::deserialize_json(&text).ok();
        if value.is_none() {
            let _ = std::fs::rename(&path, path.with_extension("broken")); // not overwritten: it may be repairable
        }
        value
    }

    /// All or nothing, also when the power goes.
    fn save(&self, file: &str, text: &str) -> Result<(), String> {
        let (path, part) = (self.dir.join(file), self.dir.join(format!("{file}.part")));
        std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &path)).map_err(|e| format!("Could not save {file}: {e}"))
    }

    pub fn settings(&self) -> Settings {
        self.read("settings.json").unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<(), String> {
        self.save("settings.json", &s.serialize_json())
    }

    /// The last language detection was sure of: what an unclear recording falls back to.
    pub fn last_lang(&self) -> String {
        std::fs::read_to_string(self.dir.join("last-language")).unwrap_or_default()
    }

    pub fn set_last_lang(&self, lang: &str) -> Result<(), String> {
        if self.last_lang() == lang { Ok(()) } else { self.save("last-language", lang) }
    }

    /// What to listen for, as set up now.
    pub fn request(&self, s: &Settings) -> crate::Request {
        let langs = s.langs.iter().filter(|l| packs::recognizer(&self.dir, l).is_some()).cloned().collect();
        crate::Request { langs, fallback: self.last_lang(), words: self.words() }
    }

    pub fn words(&self) -> Vec<Word> {
        self.read("words.json").unwrap_or_default()
    }

    fn save_words(&self, w: &[Word]) -> Result<(), String> {
        self.save("words.json", &w.to_vec().serialize_json())
    }

    /// Adds a word, or more misheard forms to one that is there.
    pub fn add_word(&self, text: &str, heard: &[String]) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("The word is empty".into());
        }
        let mut words = self.words();
        let i = words.iter().position(|w| w.text == text).unwrap_or_else(|| {
            words.push(Word { text: text.into(), heard: Vec::new() });
            words.len() - 1
        });
        for h in heard.iter().map(|h| h.trim()).filter(|h| !h.is_empty()) {
            // one misheard form can only mean one word: the newest
            for w in &mut words {
                w.heard.retain(|x| x.to_lowercase() != h.to_lowercase());
            }
            words[i].heard.push(h.into());
        }
        self.save_words(&words)
    }

    /// False if there is no such word.
    pub fn remove_word(&self, text: &str) -> Result<bool, String> {
        let mut words = self.words();
        let n = words.len();
        words.retain(|w| w.text != text);
        self.save_words(&words)?;
        Ok(words.len() < n)
    }

    /// Oldest first.
    pub fn history(&self) -> Vec<Entry> {
        let text = std::fs::read_to_string(self.dir.join("history.jsonl")).unwrap_or_default();
        text.lines().filter_map(|l| Entry::deserialize_json(l).ok()).collect() // a line cut off by a crash is skipped
    }

    fn save_history(&self, h: &[Entry]) -> Result<(), String> {
        self.save("history.jsonl", &h.iter().map(|e| e.serialize_json() + "\n").collect::<String>())
    }

    /// Adds an entry, or replaces the one with its id.
    pub fn put(&self, e: Entry) -> Result<(), String> {
        let mut h = self.history();
        match h.iter_mut().find(|x| x.id == e.id) {
            Some(x) => *x = e,
            None => h.push(e),
        }
        self.save_history(&h)
    }

    pub fn delete(&self, id: u64) -> Result<(), String> {
        let _ = std::fs::remove_file(self.recording(id));
        let mut h = self.history();
        h.retain(|e| e.id != id);
        self.save_history(&h)
    }

    pub fn clear(&self) -> Result<(), String> {
        self.saved_recordings().iter().for_each(|id| drop(std::fs::remove_file(self.recording(*id))));
        self.save_history(&[])
    }

    pub fn recording(&self, id: u64) -> PathBuf {
        self.recordings().join(format!("{id}.wav"))
    }

    /// Oldest first.
    fn saved_recordings(&self) -> Vec<u64> {
        let files = std::fs::read_dir(self.recordings()).into_iter().flatten().flatten();
        let mut ids: Vec<u64> = files.filter_map(|f| f.file_name().to_str()?.strip_suffix(".wav")?.parse().ok()).collect();
        ids.sort_unstable();
        ids
    }

    /// Keeps what the settings say. A recording without an entry was cut off by a crash: it gets one, to try it again.
    pub fn tidy(&self, s: &Settings) -> Result<(), String> {
        let mut h = self.history();
        let ids = self.saved_recordings();
        for id in &ids {
            if !h.iter().any(|e| e.id == *id) {
                h.push(Entry { id: *id, ..Default::default() });
            }
        }
        h.sort_by_key(|e| e.id);
        if s.keep_days > 0 {
            let from = now().saturating_sub(s.keep_days as u64 * DAY);
            h.retain(|e| e.id >= from);
        }
        for id in &ids[..ids.len().saturating_sub(s.recordings as usize)] {
            let _ = std::fs::remove_file(self.recording(*id));
        }
        for id in &ids {
            if !h.iter().any(|e| e.id == *id) {
                let _ = std::fs::remove_file(self.recording(*id));
            }
        }
        h.retain(|e| !e.text.is_empty() || self.recording(e.id).exists());
        self.save_history(&h)
    }

    pub fn read_recording(&self, id: u64) -> Result<Vec<f32>, String> {
        wav::read(&self.recording(id))
    }

    pub fn has_recording(&self, id: u64) -> bool {
        Path::new(&self.recording(id)).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Store {
        let d = std::env::temp_dir().join(format!("sozle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::open(d).unwrap()
    }

    #[test]
    fn settings_survive_old_and_broken_files() {
        let s = temp("settings");
        assert_eq!(s.settings(), Settings::default());
        std::fs::write(s.dir.join("settings.json"), r#"{"langs":["tk"],"from_the_future":1}"#).unwrap();
        assert_eq!(s.settings(), Settings { langs: vec!["tk".into()], ..Default::default() });
        let mine = Settings { mode: Mode::Tap, theme: Theme::Dark, mic: "Mikrofon \"ö\" \\ 1".into(), ..Default::default() };
        s.save_settings(&mine).unwrap();
        assert_eq!(s.settings(), mine);
        std::fs::write(s.dir.join("settings.json"), "{oops").unwrap();
        assert_eq!(s.settings(), Settings::default());
        assert!(s.dir.join("settings.broken").exists());
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn words() {
        let s = temp("words");
        s.add_word(" Gemini ", &["Jemini".into()]).unwrap();
        s.add_word("Jemma", &["jemini".into(), " ".into()]).unwrap();
        s.add_word("Gemini", &["Gem in eye".into()]).unwrap();
        let w = s.words();
        assert_eq!((w.len(), &w[0].heard, &w[1].heard), (2, &vec!["Gem in eye".to_string()], &vec!["jemini".to_string()]));
        assert!(s.add_word(" ", &[]).is_err());
        assert!(s.remove_word("Gemini").unwrap() && !s.remove_word("Gemini").unwrap());
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn history_keeps_what_it_should() {
        let s = temp("history");
        let t = now();
        let entry = |id, text: &str| Entry { id, text: text.into(), lang: "en".into() };
        s.put(entry(t - 20 * DAY, "old")).unwrap();
        s.put(entry(t - 2, "line\n\"two\"")).unwrap();
        s.put(entry(t - 1, "")).unwrap();
        for id in [t - 20 * DAY, t - 2, t] {
            std::fs::write(s.recording(id), b"x").unwrap(); // t: a crash before its entry was made
        }
        let set = |keep_days, recordings| Settings { keep_days, recordings, ..Default::default() };
        s.tidy(&set(0, 10)).unwrap();
        assert_eq!(s.history().iter().map(|e| e.id).collect::<Vec<_>>(), [t - 20 * DAY, t - 2, t]); // t - 1: no text, no sound
        s.tidy(&set(7, 1)).unwrap();
        assert_eq!(s.history().iter().map(|e| e.id).collect::<Vec<_>>(), [t - 2, t]);
        assert!(!s.has_recording(t - 20 * DAY) && !s.has_recording(t - 2) && s.has_recording(t));
        s.put(entry(t, "again")).unwrap();
        assert_eq!(s.history()[1].text, "again");
        s.delete(t - 2).unwrap();
        assert_eq!(s.history().len(), 1);
        s.clear().unwrap();
        assert!(s.history().is_empty() && !s.has_recording(t));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }
}
