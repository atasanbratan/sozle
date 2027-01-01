//! The thread that turns speech into typed text.

use crate::Event;
use crate::mic::{self, End};
use crate::os::{self, Typed};
use sozle_core::store::now;
use sozle_core::tr::{fill, t};
use sozle_core::{Engine, Store, text};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// The models (about 100 MB) leave the memory after this long without work.
const IDLE: Duration = Duration::from_secs(30);

/// How often an app without work removes what has become too old to keep.
const TIDY: Duration = Duration::from_secs(3600);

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
        let mut typist = os::Typist;
        let mut wait = IDLE;
        loop {
            let job = match recv.recv_timeout(wait) {
                Ok(j) => j,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    engine = None;
                    let _ = store.tidy(&store.settings()); // what cannot be deleted now is tried again
                    os::trim_memory();
                    wait = TIDY;
                    continue;
                }
            };
            wait = IDLE;
            let done = match job {
                Job::Dictate(end) => {
                    let id = now();
                    store.begin(id);
                    let done = dictate(&store, &mut engine, &mut typist, id, end, &send);
                    store.end(id);
                    // also gives a recording that could not be written an entry, to try again
                    let tidy = store.tidy(&store.settings());
                    done.and_then(|d| tidy.map(|()| d))
                }
                Job::Retry(id) => store.write_again(&mut engine, id).and_then(|text| if text.is_empty() { Err(t("No speech heard").into()) } else { Ok(Done::Note(t("Written again").into())) }),
            };
            send(Event::Done(done.unwrap_or_else(Done::Failed)));
        }
    });
    jobs
}

fn dictate(store: &Store, engine: &mut Option<Engine>, typist: &mut os::Typist, id: u64, end: Receiver<End>, send: &(impl Fn(Event) + Clone + Send + 'static)) -> Result<Done, String> {
    let s = store.settings();
    let req = store.request(&s);
    if req.langs.is_empty() {
        return Err(t("Choose a language first").into());
    }
    let file = (s.recordings > 0).then(|| store.recording(id));
    // listen first: the models load while the user already speaks
    let (out, audio) = channel();
    let recorder = {
        let (send, mic) = (send.clone(), s.mic.clone());
        std::thread::spawn(move || {
            // the sounds mean that the microphone is on, and off again: a slow or broken one must not say so
            let mut on = false;
            let whole = mic::record(&mic, &end, &out, file.as_deref(), |l| {
                if s.sounds && !on {
                    mic::chime(true);
                }
                on = true;
                send(Event::Level(l))
            });
            if s.sounds && on {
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
    let focus = match recorder.join().unwrap_or(Err(t("The recording stopped").into())) {
        Ok(Some(focus)) => focus,
        Ok(None) => return store.delete(id).map(|()| Done::Cancelled),
        Err(e) => return store.delete(id).and(Err(e)),
    };
    let w = heard.and_then(|pcm| store.write(engine, &pcm, id)).map_err(|e| if store.has_recording(id) { fill(t("{}. The recording is in the history, to try again"), &[&e]) } else { e })?;
    if w.text.is_empty() {
        return store.delete(id).and(Err(t("No speech heard").into()));
    }
    let text = text::spaced(&w.text);
    let typed = match typist.type_text(&text, focus) {
        Typed::Moved if w.kept != Ok(true) => os::copied(&text, t("You went to another window")),
        typed => typed,
    };
    Ok(match typed {
        Typed::Yes => w.kept.map(|_| Done::Typed)?,
        Typed::Moved => Done::Note(t("You went to another window. The text is in the history").into()),
        Typed::Copied(why) => Done::Note(why),
    })
}
