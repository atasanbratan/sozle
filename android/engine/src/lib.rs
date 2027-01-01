//! The core for Kotlin (org.sozle.Core): one call to ask for things, one to write speech.

use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray, JObjectArray, JString};
use jni::sys::{jlong, jstring};
use nanoserde::SerJson;
use sozle_core::packs::{LANGUAGES, Pack, recognizer, remove_unused};
use sozle_core::{Engine, Store, text, wav};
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

fn write(pcm: &[f32], id: u64) -> Result<String, String> {
    let s = store()?;
    let settings = s.settings();
    if settings.recordings > 0 {
        // kept first, so that what was said survives whatever happens next
        let _ = wav::Writer::new(&s.recording(id)).and_then(|mut w| w.push(pcm).and_then(|()| w.finish()));
    }
    let said = s.write(&mut ENGINE.lock().unwrap(), pcm, id)?;
    if said.is_empty() {
        s.delete(id)?;
        return Ok(said);
    }
    s.tidy(&settings)?;
    Ok(text::spaced(&said))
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
    let s = store()?;
    let id = |x: &str| x.parse::<u64>().map_err(|e| e.to_string());
    let done = |()| String::new();
    match (what, a) {
        ("ready", []) => Ok(s.ready().to_string()),
        // [code, English name, own name, chosen, here]
        ("languages", []) => {
            let langs = s.settings().langs;
            Ok(list(LANGUAGES.iter().map(|(code, english, native)| {
                let (on, here) = (langs.iter().any(|l| l == code), recognizer(&s.dir, code).is_some());
                format!("[{},{},{},{on},{here}]", code.serialize_json(), english.serialize_json(), native.serialize_json())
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
        ("history", []) => Ok(list(s.history().iter().rev().map(|e| {
            let lang = LANGUAGES.iter().find(|l| l.0 == e.lang).map_or("", |l| l.1);
            format!("[{},{},{},{}]", e.id, e.text.serialize_json(), lang.serialize_json(), s.has_recording(e.id))
        }))),
        ("delete", [x]) => s.delete(id(x)?).map(done),
        ("clear", []) => s.clear().map(done),
        ("again", [x]) => s.write_again(&mut ENGINE.lock().unwrap(), id(x)?),
        ("words", []) => Ok(s.words().serialize_json()),
        ("add word", [word, heard]) => s.add_word(word, &heard.split(',').map(String::from).collect::<Vec<_>>()).map(done),
        ("remove word", [word]) => s.remove_word(word).map(|_| String::new()),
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
    use super::ask;

    #[test]
    fn answers_are_json_that_kotlin_reads() {
        let dir = std::env::temp_dir().join(format!("sozle-jni-{}", std::process::id()));
        ask("open", &[dir.to_str().unwrap()]).unwrap();
        assert_eq!(ask("ready", &[]).unwrap(), "false");
        ask("choose", &["tk", "true"]).unwrap();
        assert!(ask("languages", &[]).unwrap().contains(r#"["tk","Turkmen","Türkmençe",true,false]"#));
        let missing = ask("missing", &[]).unwrap();
        assert!(missing.starts_with("[[\"") && missing.contains("https://") && missing.matches("],[").count() == 2, "{missing}");
        ask("add word", &["Sözle", "sozle, \"x\""]).unwrap();
        assert_eq!(ask("words", &[]).unwrap(), r#"[{"text":"Sözle","heard":["sozle","\"x\""]}]"#);
        assert!(ask("history", &[]).unwrap() == "[]" && ask("nonsense", &[]).is_err() && ask("again", &["x"]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
