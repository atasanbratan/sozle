//! Gets the languages the user chose, with the downloader every system brings: curl, or wget on some Linuxes.

use crate::{Event, os};
use sozle_core::Store;
use sozle_core::packs::Pack;
use sozle_core::tr::t;
use std::process::{Child, Command, Stdio};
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
            result = fetch(&store, *p, done, &send);
            done += p.size;
        }
        RUNNING.store(false, Ordering::Release);
        send(Event::Downloaded(result));
    });
}

fn fetch(store: &Store, p: Pack, done: u64, send: &impl Fn(Event)) -> Result<(), String> {
    let to = p.download(&store.dir);
    let here = || std::fs::metadata(&to).map_or(0, |m| m.len());
    // continues an interrupted download, for as long as something arrives
    loop {
        let before = here();
        if run(store, p, done, &here, send)? {
            return p.install(&store.dir);
        }
        if !store.missing().contains(&p) {
            let _ = std::fs::remove_file(&to);
            return Ok(());
        }
        if here() <= before {
            return Err(t("The download stopped. Is the internet connected?").into());
        }
    }
}

/// One connection: is the file complete?
fn run(store: &Store, p: Pack, done: u64, here: &impl Fn() -> u64, send: &impl Fn(Event)) -> Result<bool, String> {
    let to = p.download(&store.dir);
    let quiet = |c: &mut Command| os::no_window(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())).spawn();
    let mut child: Child = quiet(Command::new("curl").args(["-fsSL", "-C", "-", "--connect-timeout", "20", "--speed-time", "30", "--proto", "=https", "--proto-redir", "=https", "-o"]).arg(&to).arg(p.url()))
        .or_else(|_| quiet(Command::new("wget").args(["-qc", "-t1", "-T30", "-O"]).arg(&to).arg(p.url())))
        .map_err(|_| t("Could not download: please install curl"))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.success());
        }
        // not wanted any more
        let left = store.missing();
        if !left.contains(&p) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        send(Event::Downloading { done: done + here(), of: done + left.iter().map(|p| p.size).sum::<u64>() });
        std::thread::sleep(Duration::from_millis(200));
    }
}
