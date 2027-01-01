//! What every platform does in the same way.

use crate::packs::{self, LID, Pack, VAD};
use crate::{Engine, Entry, Store};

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

    /// Recognizes, and keeps the text in the history. Empty: no speech.
    pub fn write(&self, engine: &mut Option<Engine>, pcm: &[f32], id: u64) -> Result<String, String> {
        let t = self.load(engine)?.transcribe(pcm, &self.request(&self.settings()))?;
        if !t.text.is_empty() {
            if t.sure {
                self.set_last_lang(&t.lang)?;
            }
            self.put(Entry { id, text: t.text.clone(), lang: t.lang })?;
        }
        Ok(t.text)
    }

    /// Writes a kept recording again.
    pub fn write_again(&self, engine: &mut Option<Engine>, id: u64) -> Result<String, String> {
        self.write(engine, &self.read_recording(id)?, id)
    }
}
