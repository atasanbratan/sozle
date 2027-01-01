//! `sozle history`, `sozle words` and `sozle transcribe`: for scripts and AI agents.

use nanoserde::SerJson;
use sozle_core::store::now;
use sozle_core::{Engine, Store, wav};

pub const HELP: &str = "sözle: speak instead of typing, in any app.

  sozle                      open the window
  sozle toggle               start or stop listening (also: start, stop, cancel, quit)
  sozle history              what was dictated, newest first
      --since 24h|7d|DATE    only newer (DATE: 2026-12-31, UTC)
      --limit N              only the newest N
      --json                 one JSON object per line
  sozle words                the words to be written your way
  sozle words add WORD [--heard WRONG]...
  sozle words remove WORD
  sozle transcribe FILE.wav  write a recording
";

/// None: not one of these commands.
pub fn run(store: &Store, args: &[String]) -> Option<Result<String, String>> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match a[..] {
        ["help" | "--help" | "-h"] => Ok(HELP.into()),
        ["version" | "--version" | "-V"] => Ok(format!("{}\n", env!("CARGO_PKG_VERSION"))),
        ["history", ref o @ ..] => history(store, o),
        ["words"] | ["words", "list"] => {
            let heard = |w: &sozle_core::Word| if w.heard.is_empty() { String::new() } else { format!("  (heard as: {})", w.heard.join(", ")) };
            Ok(store.words().iter().map(|w| format!("{}{}\n", w.text, heard(w))).collect())
        }
        ["words", "add", word, ref o @ ..] if o.chunks(2).all(|c| c.len() == 2 && c[0] == "--heard") => {
            let heard: Vec<String> = o.chunks(2).map(|c| c[1].into()).collect();
            store.add_word(word, &heard).map(|()| String::new())
        }
        ["words", "remove", word] => store.remove_word(word).and_then(|there| if there { Ok(String::new()) } else { Err(format!("There is no word {word:?}")) }),
        ["transcribe", file] => transcribe(store, file),
        [] => return None,
        _ => Err(format!("Not understood: {}\n\n{HELP}", a.join(" "))),
    })
}

fn history(store: &Store, mut o: &[&str]) -> Result<String, String> {
    let (mut since, mut limit, mut json) = (0, usize::MAX, false);
    while let [first, rest @ ..] = o {
        o = match (*first, rest) {
            ("--json", _) => {
                json = true;
                rest
            }
            ("--since", [v, rest @ ..]) => {
                since = time(v, now()).ok_or(format!("Not a time: {v}. Examples: 24h, 7d, 2026-12-31"))?;
                rest
            }
            ("--limit", [v, rest @ ..]) => {
                limit = v.parse().map_err(|_| format!("Not a number: {v}"))?;
                rest
            }
            _ => return Err(format!("Not understood: {first}")),
        };
    }
    let entries = store.history()?.into_iter().rev().filter(|e| e.id >= since && !e.text.is_empty()).take(limit);
    Ok(entries.map(|e| if json { e.serialize_json() + "\n" } else { format!("{}\n  {}\n", crate::pages::ago(now().saturating_sub(e.id)), e.text) }).collect())
}

fn time(s: &str, now: u64) -> Option<u64> {
    const HOUR: u64 = 3_600_000;
    for (unit, ms) in [("h", HOUR), ("d", 24 * HOUR)] {
        if let Some(n) = s.strip_suffix(unit) {
            return Some(now.saturating_sub(n.parse::<u64>().ok()?.checked_mul(ms)?));
        }
    }
    let d: Vec<i64> = s.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [y, m @ 1..=12, d @ 1..=31] = d[..] else { return None };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let longest = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if d > longest[m as usize - 1] {
        return None;
    }
    // days since 1970, counting years from March so that a leap day is the last day of its year
    let y = if m <= 2 { y - 1 } else { y };
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + day - 719_468;
    u64::try_from(days).ok()?.checked_mul(24 * HOUR)
}

fn transcribe(store: &Store, file: &str) -> Result<String, String> {
    let req = store.request(&store.settings());
    if req.langs.is_empty() {
        return Err("Choose a language in the app first".into());
    }
    let t = Engine::open(&store.dir)?.transcribe(&wav::read(file.as_ref())?, &req)?;
    Ok(t.text + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_times() {
        let now = 1_800_000_000_000;
        assert_eq!(time("24h", now), time("1d", now));
        assert_eq!(time("2d", now), Some(now - 172_800_000));
        assert_eq!(time("1970-01-02", now), Some(86_400_000));
        assert_eq!(time("2024-02-29", now), Some(1_709_164_800_000));
        assert_eq!(time("2026-12-31", now), Some(1_798_675_200_000));
        for bad in ["", "d", "x", "2026-13-01", "2026-02-31", "2026-02-29", "2100-02-29", "2026-04-31", "-5d", "1-2", "1960-01-01", "99999999999999999d"] {
            assert_eq!(time(bad, now), None, "{bad}");
        }
    }

    #[test]
    fn history_and_words() {
        let dir = std::env::temp_dir().join(format!("sozle-cli-{}", std::process::id()));
        let store = Store::open(&dir).unwrap();
        for (id, text) in [(1000, "old"), (now(), "new \"x\"")] {
            store.put(sozle_core::Entry { id, text: text.into(), lang: "en".into() }).unwrap();
        }
        let ask = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            run(&store, &args).unwrap()
        };
        assert!(ask("history --since 1h --json").unwrap().ends_with("\"text\":\"new \\\"x\\\"\",\"lang\":\"en\"}\n"));
        assert_eq!(ask("history").unwrap().lines().count(), 4);
        assert_eq!(ask("history --limit 1").unwrap().lines().count(), 2);
        ask("words add sözle --heard sozle --heard sersle").unwrap();
        assert_eq!(ask("words").unwrap(), "sözle  (heard as: sozle, sersle)\n");
        assert!(ask("words add X --heard").is_err() && ask("words remove Y").is_err() && ask("nonsense").is_err());
        ask("words remove sözle").unwrap();
        assert_eq!(ask("words list").unwrap(), "");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
