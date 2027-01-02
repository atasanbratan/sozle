//! Languages and the model files that recognize them: what exists, what is installed, installing a download.

use crate::tr::{fill, t};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Every file of this TinyASR release: name, size of its .gz, SHA-256 of its .gz. A recognizer is named after its languages.
const FILES: &str = include_str!("packs.txt");
const URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/688bb321efd4609a4ff1378647faba0a6ce4e48e/models/";
pub const VAD: &str = "silero_vad.onnx";
pub const LID: &str = "tinylid.bin";

/// Code, English name, own name.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("af", "Afrikaans", "Afrikaans"),
    ("sq", "Albanian", "Shqip"),
    ("am", "Amharic", "አማርኛ"),
    ("ar", "Arabic", "العربية"),
    ("hy", "Armenian", "Հայերեն"),
    ("as", "Assamese", "অসমীয়া"),
    ("az", "Azerbaijani", "Azərbaycanca"),
    ("ba", "Bashkir", "Башҡортса"),
    ("be", "Belarusian", "Беларуская"),
    ("bn", "Bengali", "বাংলা"),
    ("bs", "Bosnian", "Bosanski"),
    ("bg", "Bulgarian", "Български"),
    ("my", "Burmese", "မြန်မာ"),
    ("yue", "Cantonese", "粵語"),
    ("zh", "Chinese", "中文"),
    ("hr", "Croatian", "Hrvatski"),
    ("cs", "Czech", "Čeština"),
    ("da", "Danish", "Dansk"),
    ("nl", "Dutch", "Nederlands"),
    ("en", "English", "English"),
    ("et", "Estonian", "Eesti"),
    ("fi", "Finnish", "Suomi"),
    ("fr", "French", "Français"),
    ("ka", "Georgian", "ქართული"),
    ("de", "German", "Deutsch"),
    ("el", "Greek", "Ελληνικά"),
    ("gu", "Gujarati", "ગુજરાતી"),
    ("he", "Hebrew", "עברית"),
    ("hi", "Hindi", "हिन्दी"),
    ("hu", "Hungarian", "Magyar"),
    ("is", "Icelandic", "Íslenska"),
    ("id", "Indonesian", "Bahasa Indonesia"),
    ("it", "Italian", "Italiano"),
    ("ja", "Japanese", "日本語"),
    ("kn", "Kannada", "ಕನ್ನಡ"),
    ("kk", "Kazakh", "Қазақша"),
    ("km", "Khmer", "ខ្មែរ"),
    ("ko", "Korean", "한국어"),
    ("ku", "Kurdish", "Kurdî"),
    ("ky", "Kyrgyz", "Кыргызча"),
    ("lo", "Lao", "ລາວ"),
    ("lv", "Latvian", "Latviešu"),
    ("lt", "Lithuanian", "Lietuvių"),
    ("mk", "Macedonian", "Македонски"),
    ("ms", "Malay", "Bahasa Melayu"),
    ("ml", "Malayalam", "മലയാളം"),
    ("mr", "Marathi", "मराठी"),
    ("mn", "Mongolian", "Монгол"),
    ("no", "Norwegian", "Norsk"),
    ("or", "Odia", "ଓଡ଼ିଆ"),
    ("fa", "Persian", "فارسی"),
    ("pl", "Polish", "Polski"),
    ("pt", "Portuguese", "Português"),
    ("pa", "Punjabi", "ਪੰਜਾਬੀ"),
    ("ro", "Romanian", "Română"),
    ("ru", "Russian", "Русский"),
    ("sr", "Serbian", "Српски"),
    ("si", "Sinhala", "සිංහල"),
    ("sk", "Slovak", "Slovenčina"),
    ("sl", "Slovenian", "Slovenščina"),
    ("es", "Spanish", "Español"),
    ("sv", "Swedish", "Svenska"),
    ("tg", "Tajik", "Тоҷикӣ"),
    ("ta", "Tamil", "தமிழ்"),
    ("tt", "Tatar", "Татарча"),
    ("te", "Telugu", "తెలుగు"),
    ("th", "Thai", "ไทย"),
    ("tr", "Turkish", "Türkçe"),
    ("tk", "Turkmen", "Türkmençe"),
    ("uk", "Ukrainian", "Українська"),
    ("ur", "Urdu", "اردو"),
    ("uz", "Uzbek", "Oʻzbekcha"),
    ("vi", "Vietnamese", "Tiếng Việt"),
];

/// A downloadable file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pack {
    pub file: &'static str,
    /// Bytes to download.
    pub size: u64,
    sha256: &'static str,
}

fn all() -> impl Iterator<Item = Pack> {
    FILES.lines().filter_map(|l| {
        let mut w = l.split(' ');
        Some(Pack { file: w.next()?, size: w.next()?.parse().ok()?, sha256: w.next()? })
    })
}

/// Where the model files are kept.
pub fn folder(dir: &Path) -> PathBuf {
    dir.join("models")
}

impl Pack {
    /// None for the files every language needs.
    fn langs(&self) -> Option<impl Iterator<Item = &'static str> + use<>> {
        Some(self.file.strip_suffix(".tzf")?.split('-'))
    }

    pub fn has(&self, lang: &str) -> bool {
        self.langs().is_some_and(|mut l| l.any(|x| x == lang))
    }

    pub fn url(&self) -> String {
        format!("{URL}{}.gz", self.file)
    }

    pub fn installed(&self, dir: &Path) -> bool {
        folder(dir).join(self.file).is_file()
    }

    /// Where a download of it goes.
    pub fn download(&self, dir: &Path) -> PathBuf {
        folder(dir).join(format!("{}.gz", self.file))
    }

    /// Checks and unpacks the finished [`Self::download`], and removes it.
    pub fn install(&self, dir: &Path) -> Result<(), String> {
        let (gz, file) = (self.download(dir), folder(dir).join(self.file));
        let bytes = std::fs::read(&gz).map_err(|e| fill(t("Download not found: {}"), &[&e]))?;
        let _ = std::fs::remove_file(&gz);
        if sha256(&bytes) != self.sha256 {
            return Err(t("The download is damaged. Please try again").into());
        }
        let out = gunzip(&bytes).ok_or(t("The download cannot be unpacked"))?;
        let part = file.with_extension("part");
        let write = || {
            let mut f = std::fs::File::create(&part)?;
            std::io::Write::write_all(&mut f, &out)?;
            f.sync_all()?; // or a power cut could leave half a file under the final name
            drop(f);
            std::fs::rename(&part, &file)
        };
        write().map_err(|e| fill(t("Could not save the language: {}"), &[&e]))
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A gzip file with no optional fields except a name, which is what the hash-checked files are.
fn gunzip(b: &[u8]) -> Option<Vec<u8>> {
    let mut body = b.get(10..b.len().checked_sub(8)?)?;
    if b[3] & 8 != 0 {
        body = &body[body.iter().position(|c| *c == 0)? + 1..];
    }
    miniz_oxide::inflate::decompress_to_vec(body).ok()
}

/// The installed recognizer for a language.
pub fn recognizer(dir: &Path, lang: &str) -> Option<Pack> {
    all().find(|p| p.has(lang) && p.installed(dir))
}

/// What has to be downloaded to recognize `langs`: as few files as possible.
pub fn missing(dir: &Path, langs: &[String]) -> Vec<Pack> {
    let mut need: Vec<Pack> = all().filter(|p| p.langs().is_none() && !p.installed(dir)).collect();
    let mut left: Vec<&String> = langs.iter().filter(|l| recognizer(dir, l).is_none()).collect();
    while !left.is_empty() {
        let covers = |p: &Pack| left.iter().filter(|l| p.has(l)).count();
        // the first of the best, so the answer does not depend on luck
        let Some(best) = all().rev_max_by_key(covers).filter(|p| covers(p) > 0) else { break };
        left.retain(|l| !best.has(l));
        need.push(best);
    }
    need
}

trait FirstMax: Iterator {
    fn rev_max_by_key(self, key: impl Fn(&Self::Item) -> usize) -> Option<Self::Item>;
}
impl<I: Iterator> FirstMax for I {
    fn rev_max_by_key(self, key: impl Fn(&I::Item) -> usize) -> Option<I::Item> {
        self.fold(None, |best, x| if best.as_ref().is_none_or(|b| key(&x) > key(b)) { Some(x) } else { best })
    }
}

/// Deletes the recognizers none of `langs` uses; bytes freed.
pub fn remove_unused(dir: &Path, langs: &[String]) -> u64 {
    let used: Vec<Pack> = langs.iter().filter_map(|l| recognizer(dir, l)).collect();
    let unused = all().filter(|p| p.langs().is_some() && p.installed(dir) && !used.contains(p));
    unused
        .map(|p| {
            let f = folder(dir).join(p.file);
            let size = std::fs::metadata(&f).map_or(0, |m| m.len());
            if std::fs::remove_file(f).is_ok() { size } else { 0 }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_a_name_and_a_file() {
        assert_eq!(all().count(), 40);
        for p in all() {
            assert_eq!(p.sha256.len(), 64);
            for l in p.langs().into_iter().flatten() {
                assert!(LANGUAGES.iter().any(|(c, ..)| *c == l), "{l} has no name");
            }
        }
        for (c, ..) in LANGUAGES {
            assert!(all().any(|p| p.has(c)), "{c} has no file");
        }
        assert!(LANGUAGES.is_sorted_by_key(|(_, name, _)| name));
    }

    #[test]
    fn downloads_as_little_as_possible() {
        let nowhere = Path::new("nowhere");
        let files = |l: &[&str]| -> Vec<&str> { missing(nowhere, &l.iter().map(|l| l.to_string()).collect::<Vec<_>>()).iter().map(|p| p.file).collect() };
        assert_eq!(files(&["en", "ru", "tk"]), [VAD, LID, "en-ru-uk.tzf", "tk.tzf"]);
        assert_eq!(files(&["en", "es"]), [VAD, LID, "en-es-it-pt.tzf"]);
        assert_eq!(files(&["nonsense"]), [VAD, LID]);
    }

    #[test]
    fn a_damaged_download_is_refused() {
        let dir = std::env::temp_dir().join(format!("sozle-packs-{}", std::process::id()));
        std::fs::create_dir_all(folder(&dir)).unwrap();
        let p = missing(&dir, &[])[0];
        std::fs::write(p.download(&dir), b"not it").unwrap();
        assert!(p.install(&dir).is_err());
        assert!(!p.installed(&dir) && !p.download(&dir).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
