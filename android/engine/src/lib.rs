//! The core for Kotlin (org.sozle.Core): one call to ask for things, one to write speech.

use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray, JObjectArray, JString};
use jni::sys::{jlong, jstring};
use nanoserde::SerJson;
use sozle_core::packs::{self, LANGUAGES, Pack, recognizer, remove_unused};
use sozle_core::{Engine, Settings, Store, text, tr};
use std::error::Error;
use std::sync::{Mutex, OnceLock};

static STORE: OnceLock<Store> = OnceLock::new();
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

fn store() -> Result<&'static Store, String> {
    STORE.get().ok_or("Not opened".into())
}

/// Answers, or throws a RuntimeException with the reason.
fn answer(env: &mut JNIEnv, r: Result<String, Box<dyn Error>>) -> jstring {
    match r.and_then(|s| Ok(env.new_string(s)?)) {
        Ok(s) => s.into_raw(),
        Err(e) => {
            let _ = env.throw_new("java/lang/RuntimeException", e.to_string());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_sozle_Core_ask(mut env: JNIEnv, _: JClass, what: JString, args: JObjectArray) -> jstring {
    let r = (|| {
        let what: String = env.get_string(&what)?.into();
        let mut a = Vec::new();
        for i in 0..env.get_array_length(&args)? {
            let s = JString::from(env.get_object_array_element(&args, i)?);
            a.push(String::from(env.get_string(&s)?));
        }
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        Ok(ask(&what, &a)?)
    })();
    answer(&mut env, r)
}

/// Mono 16 kHz speech to text, which is also kept in the history. Empty: no speech.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_sozle_Core_write(mut env: JNIEnv, _: JClass, pcm: JFloatArray, id: jlong) -> jstring {
    let r = (|| {
        let mut samples = vec![0f32; env.get_array_length(&pcm)? as usize];
        env.get_float_array_region(&pcm, 0, &mut samples)?;
        Ok(write(&samples, id as u64)?)
    })();
    answer(&mut env, r)
}

/// Between "begin" and the end of this, "delete" cancels it: then nothing is kept, however far it is.
fn write(pcm: &[f32], id: u64) -> Result<String, String> {
    let s = store()?;
    let recording = s.settings().recordings > 0;
    let result = (|| {
        // kept first, so that what was said survives whatever happens next
        if recording && s.keep_recording(id, pcm) == Ok(false) {
            return Ok(String::new());
        }
        let w = s.write(&mut ENGINE.lock().unwrap(), pcm, id)?;
        if w.text.is_empty() {
            s.delete(id)?;
        } else if !w.kept? {
            return Ok(String::new());
        }
        Ok(text::spaced(&w.text))
    })();
    s.end(id);
    // also gives a recording that could not be written an entry, to try again
    let tidy = s.tidy(&s.settings());
    result.and_then(|t| tidy.map(|()| t))
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

fn ask(what: &str, a: &[&str]) -> Result<String, String> {
    if let ("open", [dir]) = (what, a) {
        if STORE.get().is_none() {
            let s = Store::open(dir)?;
            s.tidy(&s.settings())?; // recordings cut off by a crash get an entry
            let _ = STORE.set(s);
        }
        return Ok(String::new());
    }
    // the language of texts and errors, from strings.xml
    if let ("speak", [code]) = (what, a) {
        tr::set([code]);
        return Ok(String::new());
    }
    let s = store()?;
    let id = |x: &str| x.parse::<u64>().map_err(|e| e.to_string());
    let done = |()| String::new();
    match (what, a) {
        ("ready", []) => Ok(s.ready().to_string()),
        // [code, name, own name, chosen, here, bytes to download]
        ("languages", []) => {
            let langs = s.settings().langs;
            Ok(list(LANGUAGES.iter().map(|(code, english, native)| {
                let (on, here) = (langs.iter().any(|l| l == code), recognizer(&s.dir, code).is_some());
                let size: u64 = packs::missing(&s.dir, &[code.to_string()]).iter().map(|p| p.size).sum();
                format!("[{},{},{},{on},{here},{size}]", code.serialize_json(), tr::t(english).serialize_json(), native.serialize_json())
            })))
        }
        ("choose", [lang, on]) => {
            let mut settings = s.settings();
            settings.langs.retain(|l| l != lang);
            if *on == "true" {
                settings.langs.push(lang.to_string());
            }
            s.save_settings(&settings)?;
            remove_unused(&s.dir, &settings.langs);
            *ENGINE.lock().unwrap() = None;
            Ok(String::new())
        }
        // [file, address, where to, bytes]
        ("missing", []) => Ok(list(s.missing().iter().map(|p| {
            format!("[{},{},{},{}]", p.file.serialize_json(), p.url().serialize_json(), p.download(&s.dir).display().to_string().serialize_json(), p.size)
        }))),
        ("install", [file]) => s.missing().iter().find(|p: &&Pack| p.file == *file).map_or(Ok(()), |p| p.install(&s.dir)).map(done),
        // newest first: [id, text, language, recording kept]
        ("history", []) => Ok(list(s.history()?.iter().rev().map(|e| {
            let lang = LANGUAGES.iter().find(|l| l.0 == e.lang).map_or("", |l| tr::t(l.1));
            format!("[{},{},{},{}]", e.id, e.text.serialize_json(), lang.serialize_json(), s.has_recording(e.id))
        }))),
        ("begin", [x]) => {
            s.begin(id(x)?);
            Ok(String::new())
        }
        ("delete", [x]) => s.delete(id(x)?).map(done),
        ("clear", []) => s.clear().map(done),
        ("again", [x]) => s.write_again(&mut ENGINE.lock().unwrap(), id(x)?),
        ("words", []) => Ok(s.words().serialize_json()),
        // `old` may be empty
        ("set word", [old, word, heard]) => s.set_word(Some(old), word, &heard.split(',').map(String::from).collect::<Vec<_>>()).map(done),
        ("remove word", [word]) => s.remove_word(word).map(|_| String::new()),
        // days to keep texts (0: always), how many recordings
        ("keep", []) => Ok(format!("[{},{}]", s.settings().keep_days, s.settings().recordings)),
        ("keep", [days, recordings]) => {
            let bad = |_| "Not a number".to_string();
            let settings = Settings { keep_days: days.parse().map_err(bad)?, recordings: recordings.parse().map_err(bad)?, ..s.settings() };
            s.save_settings(&settings)?;
            s.tidy(&settings).map(done)
        }
        ("warm up", []) => s.load(&mut ENGINE.lock().unwrap())?.warm_up(&s.request(&s.settings())).map(done),
        ("rest", []) => {
            *ENGINE.lock().unwrap() = None;
            Ok(String::new())
        }
        _ => Err(format!("Not understood: {what}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{ask, store, write};

    #[test]
    fn answers_are_json_that_kotlin_reads() {
        let dir = std::env::temp_dir().join(format!("sozle-jni-{}", std::process::id()));
        ask("open", &[dir.to_str().unwrap()]).unwrap();
        assert_eq!(ask("ready", &[]).unwrap(), "false");
        ask("choose", &["tk", "true"]).unwrap();
        assert!(ask("languages", &[]).unwrap().contains(r#"["tk","Turkmen","Türkmençe",true,false,"#));
        ask("speak", &["ru"]).unwrap();
        assert!(ask("languages", &[]).unwrap().contains(r#"["tk","Туркменский","Türkmençe",true"#));
        assert_eq!(ask("set word", &["", " ", ""]), Err("Слово пустое".into()));
        ask("speak", &["en"]).unwrap();
        let missing = ask("missing", &[]).unwrap();
        assert!(missing.starts_with("[[\"") && missing.contains("https://") && missing.matches("],[").count() == 2, "{missing}");
        ask("set word", &["", "sözle", "sozle, \"x\""]).unwrap();
        assert_eq!(ask("words", &[]).unwrap(), r#"[{"text":"sözle","heard":["sozle","\"x\""]}]"#);
        assert!(ask("history", &[]).unwrap() == "[]" && ask("nonsense", &[]).is_err() && ask("again", &["x"]).is_err());
        assert_eq!(ask("keep", &["30", "50"]).and_then(|_| ask("keep", &[])).unwrap(), "[30,50]");

        let id = sozle_core::store::now();
        let (x, s) = (id.to_string(), store().unwrap());
        // cancelled: nothing is kept
        ask("begin", &[&x]).unwrap();
        ask("delete", &[&x]).unwrap();
        assert_eq!(write(&[0.0; 9], id).unwrap(), "");
        assert!(s.history().unwrap().is_empty() && !s.has_recording(id));
        // failed, as no language is here: kept at once, to try again
        ask("begin", &[&x]).unwrap();
        assert!(write(&[0.0; 9], id).is_err());
        assert!(ask("history", &[]).unwrap() == format!("[[{id},\"\",\"\",true]]"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
