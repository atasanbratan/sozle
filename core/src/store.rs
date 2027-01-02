//! What sözle keeps on disk: settings, words, history and recordings. Nothing is cached, so the app and the command
//! line can both change it.

use crate::tr::{fill, t};
use crate::{packs, wav};
use nanoserde::{DeJson, SerJson};
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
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
    /// The language of the app itself, one of [`crate::tr::LANGUAGES`]; empty: the system's.
    pub app_lang: String,
    /// Days to keep the history; 0: for ever.
    pub keep_days: u32,
    /// How many of the last recordings to keep.
    #[nserde(default_with = "ten")]
    pub recordings: u32,
    /// Look for new versions of the app.
    #[nserde(default_with = "yes")]
    pub updates: bool,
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
            app_lang: String::new(),
            keep_days: 0,
            recordings: ten(),
            updates: yes(),
        }
    }
}

impl Settings {
    /// Nothing from before this is kept (ms since 1970).
    fn oldest(&self) -> u64 {
        if self.keep_days == 0 { 0 } else { now().saturating_sub(self.keep_days as u64 * DAY) }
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

/// Creates or empties a file that only this user can read: it may hold what was said.
pub fn create_private(path: &Path) -> std::io::Result<File> {
    let mut o = File::options();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}

/// For files of older versions, which others on the computer could read.
fn make_private(_path: &Path, _mode: u32) {
    #[cfg(unix)]
    let _ = std::fs::set_permissions(_path, std::os::unix::fs::PermissionsExt::from_mode(_mode));
}

/// Gone is good, whoever did it.
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(fill(t("Could not delete {}: {}"), &[&path.display(), &e])),
        _ => Ok(()),
    }
}

/// None: there is no such file. A file that is there but cannot be read is an error, or the next save would replace it.
fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(fill(t("Could not read {}: {}"), &[&path.display(), &e])),
    }
}

#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
    /// Recordings being made or written now. Deleting one takes it out, and then nothing of it is kept.
    working: Arc<Mutex<Vec<u64>>>,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store, String> {
        let s = Store { dir: dir.into(), working: Arc::default() };
        for d in [s.recordings(), packs::folder(&s.dir)] {
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b.create(&d).map_err(|e| fill(t("Cannot use {}: {}"), &[&d.display(), &e]))?;
        }
        make_private(&s.recordings(), 0o700);
        for f in ["history.jsonl", "history.broken", "words.json", "settings.json", "last-language", "port"] {
            make_private(&s.dir.join(f), 0o600);
        }
        Ok(s)
    }

    fn recordings(&self) -> PathBuf {
        self.dir.join("recordings")
    }

    /// One at a time reads, changes and saves: the threads of the app, and the command line beside it. Does not nest.
    fn locked<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        static TURN: Mutex<()> = Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let file = create_private(&self.dir.join("store.lock")).map_err(|e| fill(t("Cannot use {}: {}"), &[&self.dir.display(), &e]))?;
        match file.lock() {
            Err(e) if e.kind() != ErrorKind::Unsupported => Err(e.to_string()), // Android: one process, the mutex is enough
            _ => f(),
        }
    }

    fn json<T: DeJson>(&self, file: &str) -> Result<Option<T>, String> {
        let path = self.dir.join(file);
        let Some(bytes) = read(&path)? else { return Ok(None) };
        let value = std::str::from_utf8(&bytes).ok().and_then(|t| T::deserialize_json(t).ok());
        if value.is_none() {
            // not overwritten: it may be repairable
            std::fs::rename(&path, path.with_extension("broken")).map_err(|e| fill(t("{} is damaged: {}"), &[&file, &e]))?;
        }
        Ok(value)
    }

    /// All or nothing, also when the power goes.
    fn save(&self, file: &str, text: &str) -> Result<(), String> {
        let (path, part) = (self.dir.join(file), self.dir.join(format!("{file}.part")));
        let write = || {
            let mut f = create_private(&part)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&part, &path)
        };
        write().map_err(|e| fill(t("Could not save {}: {}"), &[&file, &e]))
    }

    pub fn settings(&self) -> Settings {
        self.locked(|| self.json("settings.json")).ok().flatten().unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> Result<(), String> {
        self.locked(|| {
            read(&self.dir.join("settings.json"))?; // what cannot be read is not replaced
            self.save("settings.json", &s.serialize_json())
        })
    }

    /// The last language detection was sure of: what an unclear recording falls back to.
    pub fn last_lang(&self) -> String {
        std::fs::read_to_string(self.dir.join("last-language")).unwrap_or_default()
    }

    pub fn set_last_lang(&self, lang: &str) -> Result<(), String> {
        if self.last_lang() == lang { Ok(()) } else { self.locked(|| self.save("last-language", lang)) }
    }

    /// What to listen for, as set up now.
    pub fn request(&self, s: &Settings) -> crate::Request {
        let langs = s.langs.iter().filter(|l| packs::recognizer(&self.dir, l).is_some()).cloned().collect();
        crate::Request { langs, fallback: self.last_lang(), words: self.words() }
    }

    pub fn words(&self) -> Vec<Word> {
        self.locked(|| self.json("words.json")).ok().flatten().unwrap_or_default()
    }

    fn edit_words<T>(&self, change: impl FnOnce(&mut Vec<Word>) -> T) -> Result<T, String> {
        self.locked(|| {
            let mut words: Vec<Word> = self.json("words.json")?.unwrap_or_default();
            let t = change(&mut words);
            self.save("words.json", &words.serialize_json())?;
            Ok(t)
        })
    }

    /// Adds a word, or more misheard forms to one that is there.
    pub fn add_word(&self, text: &str, heard: &[String]) -> Result<(), String> {
        self.set_word(None, text, heard)
    }

    /// Like [`Self::add_word`], but what `old` was is forgotten.
    pub fn set_word(&self, old: Option<&str>, text: &str, heard: &[String]) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(t("The word is empty").into());
        }
        self.edit_words(|words| {
            if let Some(old) = old {
                words.retain(|w| w.text != old);
            }
            let i = words.iter().position(|w| w.text == text).unwrap_or_else(|| {
                words.push(Word { text: text.into(), heard: Vec::new() });
                words.len() - 1
            });
            for h in heard.iter().map(|h| h.trim()).filter(|h| !h.is_empty()) {
                // one misheard form can only mean one word: the newest
                for w in words.iter_mut() {
                    w.heard.retain(|x| x.to_lowercase() != h.to_lowercase());
                }
                words[i].heard.push(h.into());
            }
        })
    }

    /// False if there is no such word.
    pub fn remove_word(&self, text: &str) -> Result<bool, String> {
        self.edit_words(|words| {
            let n = words.len();
            words.retain(|w| w.text != text);
            words.len() < n
        })
    }

    /// Entries, oldest first, and the lines that are damaged.
    fn load_history(&self) -> Result<(Vec<Entry>, Vec<u8>), String> {
        let (mut good, mut damaged) = (Vec::new(), Vec::new());
        for line in read(&self.dir.join("history.jsonl"))?.unwrap_or_default().split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            match std::str::from_utf8(line).ok().and_then(|l| Entry::deserialize_json(l).ok()) {
                Some(e) => good.push(e),
                None => damaged.extend([line, b"\n"].concat()),
            }
        }
        Ok((good, damaged))
    }

    fn save_history(&self, h: &[Entry]) -> Result<(), String> {
        self.save("history.jsonl", &h.iter().map(|e| e.serialize_json() + "\n").collect::<String>())
    }

    /// Loads the history to change it. Damaged lines are set aside first, as saving would lose them.
    fn open_history(&self) -> Result<Vec<Entry>, String> {
        let (h, damaged) = self.load_history()?;
        if !damaged.is_empty() {
            let path = self.dir.join("history.broken");
            let all = [read(&path)?.unwrap_or_default(), damaged].concat();
            create_private(&path).and_then(|mut f| f.write_all(&all)).map_err(|e| fill(t("The history is damaged: {}"), &[&e]))?;
        }
        Ok(h)
    }

    /// Oldest first, without what is older than the settings allow.
    pub fn history(&self) -> Result<Vec<Entry>, String> {
        self.locked(|| {
            let from = self.json::<Settings>("settings.json")?.unwrap_or_default().oldest();
            let mut h = self.load_history()?.0;
            h.retain(|e| e.id >= from);
            Ok(h)
        })
    }

    /// Adds an entry, or replaces the one with its id.
    pub fn put(&self, e: Entry) -> Result<(), String> {
        self.locked(|| self.put_locked(e))
    }

    fn put_locked(&self, e: Entry) -> Result<(), String> {
        let mut h = self.open_history()?;
        match h.iter_mut().find(|x| x.id == e.id) {
            Some(x) => *x = e,
            None => h.push(e),
        }
        self.save_history(&h)
    }

    fn working(&self) -> std::sync::MutexGuard<'_, Vec<u64>> {
        self.working.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Before recording or writing `id`; [`Self::end`] when it is over, whatever happened.
    pub fn begin(&self, id: u64) {
        let mut w = self.working();
        if !w.contains(&id) {
            w.push(id);
        }
    }

    pub fn end(&self, id: u64) {
        self.working().retain(|x| *x != id);
    }

    /// Like [`Self::put`], but false and nothing kept if it was deleted or cancelled since [`Self::begin`].
    pub fn keep(&self, e: Entry) -> Result<bool, String> {
        self.locked(|| if self.working().contains(&e.id) { self.put_locked(e).map(|()| true) } else { Ok(false) })
    }

    /// The same for its sound.
    pub fn keep_recording(&self, id: u64, pcm: &[f32]) -> Result<bool, String> {
        self.locked(|| {
            if !self.working().contains(&id) {
                return Ok(false);
            }
            let path = self.recording(id);
            wav::Writer::new(&path).and_then(|mut w| w.push(pcm).and_then(|()| w.finish())).map(|()| true).map_err(|e| {
                let _ = remove(&path); // half of it is no use
                fill(t("Could not save the recording: {}"), &[&e])
            })
        })
    }

    /// Text and sound, or neither: then it says why.
    pub fn delete(&self, id: u64) -> Result<(), String> {
        self.locked(|| {
            self.end(id);
            remove(&self.recording(id))?;
            let mut h = self.open_history()?;
            h.retain(|e| e.id != id);
            self.save_history(&h)
        })
    }

    /// All texts and recordings. What could not be deleted is still listed.
    pub fn clear(&self) -> Result<(), String> {
        self.locked(|| {
            self.working().clear();
            let mut result = remove(&self.dir.join("history.broken"));
            let mut left = Vec::new();
            for id in self.saved_recordings()? {
                if let Err(e) = remove(&self.recording(id)) {
                    left.push(Entry { id, ..Default::default() });
                    result = Err(e);
                }
            }
            self.save_history(&left)?;
            result
        })
    }

    pub fn recording(&self, id: u64) -> PathBuf {
        self.recordings().join(format!("{id}.wav"))
    }

    /// Oldest first.
    fn saved_recordings(&self) -> Result<Vec<u64>, String> {
        let files = std::fs::read_dir(self.recordings()).map_err(|e| fill(t("Could not read the recordings: {}"), &[&e]))?;
        let mut ids: Vec<u64> = files.flatten().filter_map(|f| f.file_name().to_str()?.strip_suffix(".wav")?.parse().ok()).collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// Keeps what the settings say. A recording without an entry was cut off by a crash: it gets one, to try it again.
    pub fn tidy(&self, s: &Settings) -> Result<(), String> {
        self.locked(|| {
            let mut h = self.open_history()?;
            let mut ids = self.saved_recordings()?;
            {
                let working = self.working();
                ids.retain(|id| !working.contains(id));
            }
            for id in &ids {
                if !h.iter().any(|e| e.id == *id) {
                    h.push(Entry { id: *id, ..Default::default() });
                }
            }
            h.sort_by_key(|e| e.id);
            h.retain(|e| e.id >= s.oldest());
            let too_many = ids.len().saturating_sub(s.recordings as usize);
            let mut result = Ok(());
            for (i, id) in ids.iter().enumerate() {
                if i < too_many || !h.iter().any(|e| e.id == *id) {
                    result = remove(&self.recording(*id)).and(result); // one that stays is tried again next time
                }
            }
            h.retain(|e| !e.text.is_empty() || self.has_recording(e.id));
            let broken = self.dir.join("history.broken");
            let written = std::fs::metadata(&broken).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            if written.is_some_and(|t| (t.as_millis() as u64) < s.oldest()) {
                result = remove(&broken).and(result);
            }
            self.save_history(&h)?;
            result
        })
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
        s.set_word(Some("Jemma"), "Gemma", &["jemma".into()]).unwrap();
        assert_eq!(s.words()[1], Word { text: "Gemma".into(), heard: vec!["jemma".into()] });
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
        assert_eq!(s.history().unwrap().iter().map(|e| e.id).collect::<Vec<_>>(), [t - 20 * DAY, t - 2, t]); // t - 1: no text, no sound
        s.tidy(&set(7, 1)).unwrap();
        assert_eq!(s.history().unwrap().iter().map(|e| e.id).collect::<Vec<_>>(), [t - 2, t]);
        assert!(!s.has_recording(t - 20 * DAY) && !s.has_recording(t - 2) && s.has_recording(t));
        s.put(entry(t, "again")).unwrap();
        assert_eq!(s.history().unwrap()[1].text, "again");
        s.delete(t - 2).unwrap();
        assert_eq!(s.history().unwrap().len(), 1);
        s.clear().unwrap();
        assert!(s.history().unwrap().is_empty() && !s.has_recording(t));
        // what is too old is not shown either, before anything tidies up
        s.put(entry(t - 8 * DAY, "old")).unwrap();
        s.save_settings(&set(7, 10)).unwrap();
        assert!(s.history().unwrap().is_empty());
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn what_is_deleted_stays_deleted() {
        let s = temp("deleted");
        let entry = |id| Entry { id, text: "said".into(), lang: "en".into() };
        for erase in [&|| s.delete(1), &|| s.clear()] as [&dyn Fn() -> Result<(), String>; 2] {
            s.begin(1);
            assert!(s.keep_recording(1, &[0.0; 9]).unwrap() && s.keep(entry(1)).unwrap());
            s.tidy(&Settings { recordings: 0, ..Default::default() }).unwrap();
            assert!(s.has_recording(1), "still needed");
            erase().unwrap(); // while it is being written again
            assert!(!s.keep(entry(1)).unwrap() && !s.keep_recording(1, &[0.0; 9]).unwrap());
            assert!(s.history().unwrap().is_empty() && !s.has_recording(1));
        }
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn says_what_could_not_be_deleted() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = temp("in-use");
        s.begin(5);
        s.keep_recording(5, &[0.0; 9]).unwrap();
        s.keep(Entry { id: 5, text: "secret".into(), lang: "en".into() }).unwrap();
        s.end(5);
        let in_use = File::options().read(true).share_mode(1).open(s.recording(5)).unwrap();
        assert!(s.delete(5).is_err() && s.history().unwrap()[0].text == "secret");
        assert!(s.clear().is_err() && s.history().unwrap() == [Entry { id: 5, ..Default::default() }]);
        drop(in_use);
        s.clear().unwrap();
        s.tidy(&Settings::default()).unwrap();
        assert!(s.history().unwrap().is_empty() && !s.has_recording(5));
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn a_damaged_line_costs_no_other() {
        let s = temp("damaged");
        let good = Entry { id: 1, text: "ö".into(), lang: "en".into() };
        s.put(good.clone()).unwrap();
        let path = s.dir.join("history.jsonl");
        std::fs::write(&path, [&std::fs::read(&path).unwrap()[..], b"{\"text\":\"\xc3"].concat()).unwrap();
        s.tidy(&s.settings()).unwrap();
        assert_eq!(s.history().unwrap(), [good]);
        assert_eq!(std::fs::read(s.dir.join("history.broken")).unwrap(), b"{\"text\":\"\xc3\n");
        // there, but not readable: nothing may replace it
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(s.history().is_err() && s.put(Entry::default()).is_err() && s.tidy(&s.settings()).is_err());
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[test]
    fn no_edit_is_lost() {
        let s = temp("edits");
        std::thread::scope(|t| {
            for name in ["a", "b", "c"] {
                let s = Store::open(&s.dir).unwrap();
                t.spawn(move || (0..30).for_each(|i| s.add_word(&format!("{name}{i}"), &[]).unwrap()));
            }
        });
        assert_eq!(s.words().len(), 90);
        std::fs::remove_dir_all(&s.dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read() {
        use std::os::unix::fs::PermissionsExt;
        let s = temp("private");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        s.put(Entry { id: 1, text: "said".into(), lang: "en".into() }).unwrap();
        s.begin(1);
        s.keep_recording(1, &[0.0; 9]).unwrap();
        for d in [&s.dir, &s.recordings()] {
            assert_eq!(mode(d), 0o700);
        }
        for f in [&s.dir.join("history.jsonl"), &s.recording(1)] {
            assert_eq!(mode(f), 0o600);
        }
        std::fs::set_permissions(s.dir.join("history.jsonl"), PermissionsExt::from_mode(0o644)).unwrap();
        Store::open(&s.dir).unwrap();
        assert_eq!(mode(&s.dir.join("history.jsonl")), 0o600);
        std::fs::remove_dir_all(&s.dir).unwrap();
    }
}
