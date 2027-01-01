//! The thread that turns speech into typed text.

use crate::Event;
use crate::mic::{self, End};
use crate::os::{self, Typed};
use sozle_core::store::now;
use sozle_core::{Engine, Store, text};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// The models (about 100 MB) leave the memory after this long without work.
const IDLE: Duration = Duration::from_secs(30);

const SILENCE: &str = "No speech heard";

pub enum Job {
    Dictate(Receiver<End>),
    /// Write a kept recording again.
    Retry(u64),
}

/// How a job ended.
pub enum Done {
    Typed,
    Cancelled,
    /// Written, but not typed: why, and what to do.
    Note(String),
    Failed(String),
}

pub fn start(store: Store, send: impl Fn(Event) + Clone + Send + 'static) -> Sender<Job> {
    let (jobs, recv) = channel();
    std::thread::spawn(move || {
        let mut engine = None;
        let mut typist = os::Typist::default();
        loop {
            let job = match recv.recv_timeout(IDLE) {
                Ok(j) => j,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    engine = None;
                    os::trim_memory();
                    let Ok(j) = recv.recv() else { return };
                    j
                }
            };
            let done = match job {
                Job::Dictate(end) => dictate(&store, &mut engine, &mut typist, end, &send),
                Job::Retry(id) => store.write_again(&mut engine, id).and_then(|t| if t.is_empty() { Err(SILENCE.into()) } else { Ok(Done::Note("Written again".into())) }),
            };
            send(Event::Done(done.unwrap_or_else(Done::Failed)));
        }
    });
    jobs
}

fn dictate(store: &Store, engine: &mut Option<Engine>, typist: &mut os::Typist, end: Receiver<End>, send: &(impl Fn(Event) + Clone + Send + 'static)) -> Result<Done, String> {
    let s = store.settings();
    let req = store.request(&s);
    if req.langs.is_empty() {
        return Err("Choose a language first".into());
    }
    let id = now();
    let file = (s.recordings > 0).then(|| store.recording(id));
    // listen first: the models load while the user already speaks
    let (out, audio) = channel();
    let recorder = {
        let (send, mic) = (send.clone(), s.mic.clone());
        std::thread::spawn(move || {
            if s.sounds {
                mic::chime(true);
            }
            let whole = mic::record(&mic, &end, &out, file.as_deref(), |l| send(Event::Level(l)));
            if s.sounds && whole.is_ok() {
                mic::chime(false);
            }
            send(Event::Thinking);
            whole
        })
    };
    let heard = store.load(engine).and_then(|e| {
        e.warm_up(&req)?;
        if s.live { e.listen(&audio, &req, &mut |text| send(Event::Live(text))) } else { Ok(audio.iter().flatten().collect()) }
    });
    let forget = || drop(std::fs::remove_file(store.recording(id)));
    match recorder.join().unwrap_or(Err("The recording stopped".into())) {
        Ok(true) => {}
        Ok(false) => {
            forget();
            return Ok(Done::Cancelled);
        }
        Err(e) => {
            forget();
            return Err(e);
        }
    }
    let text = heard.and_then(|pcm| store.write(engine, &pcm, id)); // a failure keeps the recording, to try again
    store.tidy(&store.settings())?;
    let text = text?;
    if text.is_empty() {
        forget();
        store.delete(id)?;
        return Err(SILENCE.into());
    }
    Ok(match typist.type_text(&text::spaced(&text)) {
        Typed::Yes => Done::Typed,
        Typed::Copied(why) => Done::Note(why),
    })
}
