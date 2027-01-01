//! What the shortcut key means: hold it to speak, or tap it to start and stop.

use sozle_core::Mode;
use std::time::{Duration, Instant};

/// Held for shorter than this is a tap.
const TAP: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Trigger {
    /// The press that started the current dictation, until it is released.
    since: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Act {
    Start,
    Finish,
}

impl Trigger {
    pub fn press(&mut self, mode: Mode, listening: bool, now: Instant) -> Option<Act> {
        if !listening {
            self.since = (mode != Mode::Tap).then_some(now);
            return Some(Act::Start);
        }
        // a held key that repeats is still the first press
        (self.since.is_none() && mode != Mode::Hold).then_some(Act::Finish)
    }

    pub fn release(&mut self, mode: Mode, listening: bool, now: Instant) -> Option<Act> {
        let since = self.since.take()?;
        (listening && (mode == Mode::Hold || now - since >= TAP)).then_some(Act::Finish)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses (+) and releases (-) at these milliseconds, and what each did.
    fn run(mode: Mode, keys: &[i64]) -> Vec<Option<Act>> {
        let (t0, mut t, mut listening) = (Instant::now(), Trigger::default(), false);
        let mut out = Vec::new();
        for k in keys {
            let now = t0 + Duration::from_millis(k.unsigned_abs());
            let act = if *k >= 0 { t.press(mode, listening, now) } else { t.release(mode, listening, now) };
            match act {
                Some(Act::Start) => listening = true,
                Some(Act::Finish) => listening = false,
                None => {}
            }
            out.push(act);
        }
        out
    }

    #[test]
    fn hold_and_tap() {
        let (start, finish) = (|| Some(Act::Start), || Some(Act::Finish));
        // held: ends with the release; repeats change nothing
        assert_eq!(run(Mode::Both, &[0, 300, 330, 360, -2000]), [start(), None, None, None, finish()]);
        // tapped: goes on until the next press, whose release does nothing
        assert_eq!(run(Mode::Both, &[0, -100, 3000, -3100, 4000]), [start(), None, finish(), None, start()]);
        // only hold: a short press is a short dictation
        assert_eq!(run(Mode::Hold, &[0, -100, 500, -2000]), [start(), finish(), start(), finish()]);
        // only tap: holding it long changes nothing
        assert_eq!(run(Mode::Tap, &[0, -2000, 3000, -3050]), [start(), None, finish(), None]);
    }
}
