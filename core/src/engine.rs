//! Speech to text with TinyASR: picks the language, writes along while the user speaks.

use crate::store::Word;
use crate::tr::{fill, t};
use crate::{packs, text};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use tinyasr::{DEFAULT_BEAM, Event, Models, Options, Session, Transcription, lid};

pub const RATE: u32 = tinyasr::SAMPLE_RATE;

/// TinyASR's guide: sure even with just 1 s of speech.
const SURE: f32 = 0.85;
/// Audio needed before the first guess at the language, and between guesses.
const GUESS_AFTER: usize = RATE as usize * 3 / 2;
/// How many of the user's words the engine takes as hints.
const HINTS: usize = 64;

/// The loaded models. Loading takes a moment, and they take about 100 MB: keep it while it is used.
pub struct Engine {
    dir: PathBuf,
    lid: lid::Model,
    models: HashMap<&'static str, Models>,
    threads: usize,
}

/// What to listen for.
#[derive(Clone, Default)]
pub struct Request {
    /// The languages the user speaks.
    pub langs: Vec<String>,
    /// The language when the speech does not tell.
    pub fallback: String,
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub lang: String,
    /// Good enough to be the fallback for the next unclear recording.
    pub sure: bool,
}

/// The one of `langs` that is likelier than all the others together, and whether that is sure. Only those are compared:
/// unclear Turkmen also sounds like Tatar, which says nothing against Turkmen if the user does not speak Tatar.
fn detect(lid: &lid::Model, pcm: &[f32], langs: &[String]) -> Option<(String, bool)> {
    let speech = lid.speech(pcm).filter(|s| !s.is_empty())?;
    let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
    let probs = lid.restrict(&lid.predict_parallel(&speech, lid::Mode::Fast), &codes);
    // "ku" counts "ku-Sorani" and "ku-Kurmanji"
    let of = |lang: &str| -> f32 { lid.languages().iter().zip(&probs).filter(|(l, _)| l.split('-').next() == Some(lang)).map(|(_, p)| p).sum() };
    let all: f32 = codes.iter().map(|l| of(l)).sum();
    langs.iter().find(|l| of(l) > all / 2.0).map(|l| (l.clone(), of(l) >= SURE))
}

impl Engine {
    /// `dir`: the folder of [`crate::Store`].
    pub fn open(dir: &Path) -> Result<Engine, String> {
        // phones: only about half of the 8 cores are fast, and the slow ones hold the others back
        let most = if cfg!(target_os = "android") { 4 } else { 8 };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(most);
        let read = |f: &str| std::fs::read(packs::folder(dir).join(f)).map_err(|_| t("Choose a language first").to_string());
        let mut lid = lid::Model::from_bytes(&read(packs::LID)?)?;
        lid.set_vad(&read(packs::VAD)?)?;
        lid.set_threads(threads);
        Ok(Engine { dir: dir.into(), lid, models: HashMap::new(), threads })
    }

    fn load<'m>(models: &'m mut HashMap<&'static str, Models>, dir: &Path, threads: usize, lang: &str) -> Result<&'m Models, String> {
        let pack = packs::recognizer(dir, lang).ok_or_else(|| fill(t("The language “{}” is not downloaded"), &[&lang]))?;
        if !models.contains_key(pack.file) {
            let folder = packs::folder(dir);
            let mut m = Models::load_file(folder.join(pack.file), folder.join(packs::VAD))?;
            m.set_threads(threads);
            models.insert(pack.file, m);
        }
        Ok(&models[pack.file])
    }

    /// Loads what `req` will most likely need.
    pub fn warm_up(&mut self, req: &Request) -> Result<(), String> {
        let lang = if req.langs.contains(&req.fallback) { &req.fallback } else { req.langs.first().ok_or(t("Choose a language first"))? };
        Self::load(&mut self.models, &self.dir, self.threads, lang).map(|_| ())
    }

    fn language(&self, pcm: &[f32], req: &Request) -> Result<(String, bool), String> {
        match &req.langs[..] {
            [] => Err(t("Choose a language first").into()),
            [one] => Ok((one.clone(), true)),
            [first, ..] => Ok(detect(&self.lid, pcm, &req.langs).unwrap_or_else(|| (if req.langs.contains(&req.fallback) { &req.fallback } else { first }.clone(), false))),
        }
    }

    /// A whole recording, mono 16 kHz.
    pub fn transcribe(&mut self, pcm: &[f32], req: &Request) -> Result<Transcript, String> {
        let (lang, sure) = self.language(pcm, req)?;
        let models = Self::load(&mut self.models, &self.dir, self.threads, &lang)?;
        let mut t = Transcription::new(models, &lang, DEFAULT_BEAM)?;
        t.set_context_phrases(&hints(req), 0.0);
        t.push(pcm);
        t.finish();
        let text = text::fix(&text::join(t.flatten()), &req.words);
        Ok(Transcript { text, lang, sure })
    }

    /// Collects speech while it is spoken, until the sender is gone; `live` gets the text so far. Only a preview: the
    /// returned audio is for [`Self::transcribe`], which hears every word with all that follows it and makes fewer errors.
    pub fn listen(&mut self, audio: &Receiver<Vec<f32>>, req: &Request, live: &mut dyn FnMut(String)) -> Result<Vec<f32>, String> {
        let mut pcm: Vec<f32> = Vec::new();
        let (mut lang, mut sure) = if let [one] = &req.langs[..] { (Some(one.clone()), true) } else { (None, false) };
        let mut guess_at = GUESS_AFTER;
        // once per language: a wrong first guess starts again with the right one
        'again: loop {
            let t0 = std::time::Instant::now();
            let mut session = match &lang {
                Some(l) => {
                    let models = Self::load(&mut self.models, &self.dir, self.threads, l)?;
                    // greedy and sparing, to keep up with the speaker
                    let options = Options { clock: Some(Box::new(move || t0.elapsed().as_secs_f64())), beam: 1, low_cpu: true, ..Default::default() };
                    let mut s = Session::new(models, l, options)?;
                    s.set_context_phrases(&hints(req), 0.0);
                    Some(s)
                }
                None => None,
            };
            let (mut done, mut shown) = (Vec::new(), String::new());
            let mut heard = 0;
            loop {
                if !sure && pcm.len() >= guess_at {
                    guess_at = pcm.len() + GUESS_AFTER / if lang.is_some() { 1 } else { 3 };
                    if let Some((l, s)) = detect(&self.lid, &pcm, &req.langs) {
                        sure = s;
                        if lang.as_ref() != Some(&l) {
                            lang = Some(l);
                            continue 'again;
                        }
                    }
                }
                // small pieces: each shows its words at once, and the end is noticed soon
                let to = pcm.len().min(heard + RATE as usize / 5);
                for e in session.as_mut().map_or(vec![], |s| s.push(&pcm[heard..to])) {
                    let open = match e {
                        Event::Commit(w) => {
                            done.extend(w);
                            continue;
                        }
                        Event::Partial { open, tail } => open.into_iter().chain(tail),
                        _ => continue,
                    };
                    let text = text::fix(&text::join(done.iter().cloned().chain(open)), &req.words);
                    if text != shown {
                        shown.clone_from(&text);
                        live(text);
                    }
                }
                heard = to;
                if heard == pcm.len() {
                    let Ok(x) = audio.recv() else { return Ok(pcm) };
                    pcm.extend(x);
                }
                loop {
                    match audio.try_recv() {
                        Ok(x) => pcm.extend(x),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return Ok(pcm), // the preview is no longer needed
                    }
                }
            }
        }
    }
}

/// The newest ones, if there are too many.
fn hints(req: &Request) -> Vec<&str> {
    req.words[req.words.len().saturating_sub(HINTS)..].iter().map(|w| w.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.to_lowercase().replace('ё', "е").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    }

    fn errors(a: &[String], b: &[String]) -> usize {
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let mut diag = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let sub = diag + (x != y) as usize;
                diag = row[j + 1];
                row[j + 1] = sub.min(diag + 1).min(row[j] + 1);
            }
        }
        row[b.len()]
    }

    /// The folder with `models/`.
    fn open() -> Engine {
        Engine::open(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))).unwrap()
    }

    fn request(langs: &[&str]) -> Request {
        Request { langs: langs.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }

    /// Every clip (`<lang>NN.wav` + `.txt`) must be detected as its language and come out mostly right.
    /// `CLIPS=<folder>` runs a bigger set.
    #[test]
    fn clips() {
        const AT_ONCE: usize = 4;
        let dir = std::env::var("CLIPS").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clips").into());
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
        files.sort();
        assert!(!files.is_empty());
        let req = request(&["en", "ru", "tk"]);
        // per clip: language, was it detected, words wrong, words
        let check = |e: &mut Engine, f: &Path| {
            let (pcm, want) = (crate::wav::read(&f.with_extension("wav")).unwrap(), words(&std::fs::read_to_string(f).unwrap()));
            let lang = req.langs.iter().position(|l| f.file_name().unwrap().to_str().unwrap().starts_with(l)).unwrap();
            let whole = e.transcribe(&pcm, &req).unwrap();
            println!("{} {:.1}s {} sure={}\n  {}", req.langs[lang], pcm.len() as f32 / RATE as f32, whole.lang, whole.sure, whole.text);
            (lang, whole.lang == req.langs[lang], errors(&want, &words(&whole.text)), want.len())
        };
        let results: Vec<_> = std::thread::scope(|s| {
            let parts: Vec<_> = (0..AT_ONCE.min(files.len()))
                .map(|n| {
                    let (files, check) = (&files, &check);
                    s.spawn(move || {
                        let mut e = open();
                        files.iter().skip(n).step_by(AT_ONCE).map(|f| check(&mut e, f)).collect::<Vec<_>>()
                    })
                })
                .collect();
            parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
        });
        for (i, l) in req.langs.iter().enumerate() {
            let sum = |f: fn(&(usize, bool, usize, usize)) -> usize| results.iter().filter(|r| r.0 == i).map(f).sum::<usize>();
            let (bad, all) = (sum(|r| r.2), sum(|r| r.3));
            println!("{l}: {bad}/{all} words wrong");
            assert!(bad * 4 <= all, "{l} too many errors");
        }
        assert!(results.iter().all(|r| r.1), "wrong language");
    }

    #[test]
    fn words_appear_while_speaking() {
        let mut e = open();
        let req = request(&["en", "ru", "tk"]);
        let pcm = crate::wav::read(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clips/ru09.wav"))).unwrap();
        let (send, recv) = std::sync::mpsc::channel();
        let (said, spoken) = (pcm.clone(), std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|s| {
            s.spawn(|| {
                for x in said.chunks(RATE as usize / 20) {
                    send.send(x.to_vec()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                spoken.store(true, std::sync::atomic::Ordering::Release);
                drop(send);
            });
            let mut live = String::new();
            let heard = e.listen(&recv, &req, &mut |t| live = t).unwrap();
            assert!(spoken.load(std::sync::atomic::Ordering::Acquire) && heard == pcm);
            assert!(live.starts_with("Не оскверняйте это место"), "{live}");
        });
    }

    #[test]
    fn silence_is_empty() {
        let mut e = open();
        for langs in [&["en", "ru", "tk"][..], &["en"], &["tk"]] {
            assert_eq!(e.transcribe(&vec![0.0; 32000], &request(langs)).unwrap().text, "");
            assert_eq!(e.transcribe(&[], &request(langs)).unwrap().text, "");
        }
        assert!(e.transcribe(&[], &request(&[])).is_err());
        assert!(e.transcribe(&[], &request(&["fr"])).unwrap_err().contains("fr"));
    }

    #[test]
    fn can_detect_every_language() {
        let e = open();
        for (c, ..) in packs::LANGUAGES {
            assert!(e.lid.languages().iter().any(|l| l.split('-').next() == Some(c)), "{c} is unknown to tinylid");
        }
    }
}
