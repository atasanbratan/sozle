//! Gets the languages the user chose and new versions, with the downloader every system brings: curl, or wget on some Linuxes.

use crate::{Event, os};
use sozle_core::Store;
use sozle_core::packs::Pack;
use sozle_core::tr::t;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Downloads what is missing, in the background. Choosing or dropping a language meanwhile changes what is fetched.
pub fn start(store: &Store, send: impl Fn(Event) + Send + 'static) {
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let store = store.clone();
    std::thread::spawn(move || {
        let (mut result, mut done) = (Ok(()), 0);
        while let (Some(p), Ok(())) = (store.missing().first(), &result) {
            result = get(&store, *p, done, &send);
            done += p.size;
        }
        RUNNING.store(false, Ordering::Release);
        send(Event::Downloaded(result));
    });
}

fn get(store: &Store, p: Pack, done: u64, send: &impl Fn(Event)) -> Result<(), String> {
    let wanted = || store.missing().contains(&p);
    let tell = |here| send(Event::Downloading { done: done + here, of: done + store.missing().iter().map(|p| p.size).sum::<u64>() });
    if fetch(&p.url(), &p.download(&store.dir), wanted, tell)? { p.install(&store.dir) } else { Ok(()) }
}

fn quiet(c: &mut Command) -> &mut Command {
    os::no_window(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))
}

/// Tests may use a server of their own.
const SAFE: &str = if cfg!(debug_assertions) { "=https,http" } else { "=https" };

/// Downloads a file, continuing an interrupted one, for as long as something arrives. False: not wanted any more.
pub fn fetch(url: &str, to: &Path, wanted: impl Fn() -> bool, tell: impl Fn(u64)) -> Result<bool, String> {
    let here = || std::fs::metadata(to).map_or(0, |m| m.len());
    loop {
        let before = here();
        let mut child = quiet(Command::new("curl").args(["-fsSL", "-C", "-", "--connect-timeout", "20", "--speed-time", "30", "--proto", SAFE, "--proto-redir", SAFE, "-o"]).arg(to).arg(url))
            .spawn()
            .or_else(|_| quiet(Command::new("wget").args(["-qc", "-t1", "-T30", "-O"]).arg(to).arg(url)).spawn())
            .map_err(|_| t("Could not download: please install curl"))?;
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                if status.success() {
                    return Ok(true);
                }
                break;
            }
            if !wanted() {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            tell(here());
            std::thread::sleep(Duration::from_millis(200));
        }
        if !wanted() {
            let _ = std::fs::remove_file(to);
            return Ok(false);
        }
        if here() <= before {
            return Err(t("The download stopped. Is the internet connected?").into());
        }
    }
}

/// A short text from the internet.
pub fn text(url: &str) -> Option<String> {
    let out = os::no_window(Command::new("curl").args(["-fsSL", "--max-time", "20", "--proto", SAFE, "--proto-redir", SAFE, url]).stdin(Stdio::null()))
        .output()
        .or_else(|_| Command::new("wget").args(["-q", "-t1", "-T20", "-O-", url]).output())
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok())?
}
