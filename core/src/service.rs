//! What every platform does in the same way.

use crate::packs::{self, LID, Pack, VAD};
use crate::tr::t;
use crate::{Engine, Entry, Store};

pub struct Written {
    /// Empty: no speech.
    pub text: String,
    /// Is it in the history? Not if it was deleted meanwhile.
    pub kept: Result<bool, String>,
}

impl Store {
    /// What is still to be downloaded for the chosen languages.
    pub fn missing(&self) -> Vec<Pack> {
        let langs = self.settings().langs;
        if langs.is_empty() { Vec::new() } else { packs::missing(&self.dir, &langs) }
    }

    /// Whether there is enough to dictate; another language may still be on its way.
    pub fn ready(&self) -> bool {
        !self.missing().iter().any(|p| p.file == VAD || p.file == LID) && !self.request(&self.settings()).langs.is_empty()
    }

    /// The engine, loaded if it is not.
    pub fn load<'e>(&self, engine: &'e mut Option<Engine>) -> Result<&'e mut Engine, String> {
        if engine.is_none() {
            *engine = Some(Engine::open(&self.dir)?);
        }
        Ok(engine.as_mut().unwrap())
    }

    /// Recognizes, and keeps the text in the history. Call [`Self::begin`] before, so that it can be deleted meanwhile.
    pub fn write(&self, engine: &mut Option<Engine>, pcm: &[f32], id: u64) -> Result<Written, String> {
        let t = self.load(engine)?.transcribe(pcm, &self.request(&self.settings()))?;
        if t.text.is_empty() {
            return Ok(Written { text: t.text, kept: Ok(false) });
        }
        let kept = self.keep(Entry { id, text: t.text.clone(), lang: t.lang.clone() });
        if t.sure && kept == Ok(true) {
            let _ = self.set_last_lang(&t.lang); // only a hint for the next time
        }
        Ok(Written { text: t.text, kept })
    }

    /// Writes a kept recording again.
    pub fn write_again(&self, engine: &mut Option<Engine>, id: u64) -> Result<String, String> {
        self.begin(id);
        let w = self.read_recording(id).and_then(|pcm| self.write(engine, &pcm, id));
        self.end(id);
        let w = w?;
        if w.text.is_empty() || w.kept? { Ok(w.text) } else { Err(t("It was deleted meanwhile").into()) }
    }
}
