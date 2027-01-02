//! Looks for a newer sözle on GitHub. On Windows it takes the place of this one; elsewhere its page is opened.

use crate::{Event, download, os};
use nanoserde::DeJson;
use sozle_core::tr::{fill, t};
use sozle_core::{Store, packs};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const PAGE: &str = "https://github.com/atasanbratan/sozle/releases";
const LATEST: &str = "https://api.github.com/repos/atasanbratan/sozle/releases/latest";

/// The program among the files of a release, where it can replace itself.
const FILE: Option<&str> = match (cfg!(windows), cfg!(target_arch = "aarch64")) {
    (true, false) => Some("sozle.exe"),
    (true, true) => Some("sozle-windows-arm64.exe"),
    _ => None,
};

/// A version newer than this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    file: Option<File>,
}

#[derive(Clone, Debug, PartialEq)]
struct File {
    name: &'static str,
    size: u64,
    sha256: String,
}

impl Release {
    /// Can [`start`] install it, or is there only its page?
    pub fn installs(&self) -> bool {
        self.file.is_some()
    }
}

/// What the pages show about it.
#[derive(Default)]
pub struct State {
    pub new: Option<Release>,
    /// Bytes downloaded, and of how many.
    pub getting: Option<(u64, u64)>,
    pub looking: bool,
    /// How the last look ended.
    pub says: Option<String>,
}

#[derive(DeJson)]
struct Latest {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(DeJson)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

/// Some(None): `now` is the newest. None: this cannot be understood.
fn newer(json: &str, now: &str) -> Option<Option<Release>> {
    let latest = Latest::deserialize_json(json).ok()?;
    let version = latest.tag_name.strip_prefix('v')?;
    let numbers = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    if numbers(version)? <= numbers(now)? {
        return Some(None);
    }
    let file = FILE.and_then(|name| {
        let a = latest.assets.iter().find(|a| a.name == name)?;
        Some(File { name, size: a.size, sha256: a.digest.as_ref()?.strip_prefix("sha256:")?.into() })
    });
    Some(Some(Release { version: version.into(), file }))
}

/// Tests put their own server here; the program people get knows only GitHub.
fn server() -> Option<String> {
    std::env::var("SOZLE_UPDATES").ok().filter(|_| cfg!(debug_assertions))
}

fn look() -> Result<Option<Release>, String> {
    let url = server().map_or(LATEST.into(), |s| s + "/latest");
    download::text(&url).and_then(|json| newer(&json, env!("CARGO_PKG_VERSION"))).ok_or(t("Could not reach GitHub. Is the internet connected?").into())
}

/// The user asks now.
pub fn ask(send: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || send(Event::Looked(look())));
}

/// Asks once a day, as long as the user wants that.
pub fn watch(store: Store, send: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        // when the computer has just started, the internet is not there yet
        std::thread::sleep(Duration::from_secs(10));
        if let (Some(_), Ok(exe)) = (FILE, std::env::current_exe()) {
            let _ = std::fs::remove_file(exe.with_extension("old")); // left by an update, and has ended by now
        }
        loop {
            let mut hours = 24;
            if store.settings().updates {
                match look() {
                    Ok(r) => send(Event::Looked(Ok(r))),
                    Err(_) => hours = 1, // nobody asked, so nobody is told
                }
            }
            std::thread::sleep(Duration::from_secs(hours * 3600));
        }
    });
}

/// Installs the release in the background, or opens its page.
pub fn start(r: &Release, send: impl Fn(Event) + Send + 'static) {
    let Some(file) = r.file.clone() else {
        let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = Command::new(program).arg(format!("{PAGE}/latest")).spawn();
        return;
    };
    let version = r.version.clone();
    std::thread::spawn(move || {
        let result = install(&file, &version, &send).map_err(|e| fill(t("Could not update: {}"), &[&e]));
        send(Event::Updated(result));
    });
}

/// The path to start the new version from.
fn install(file: &File, version: &str, send: &impl Fn(Event)) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    let _ = std::fs::remove_file(&new);
    std::fs::File::create(&new).map_err(|e| e.to_string())?; // may this folder be changed at all?
    let url = format!("{}/download/v{version}/{}", server().unwrap_or(PAGE.into()), file.name);
    let result = download::fetch(&url, &new, || true, |done| send(Event::Updating(done, file.size))).and_then(|_| {
        let bytes = std::fs::read(&new).map_err(|e| e.to_string())?;
        if packs::sha256(&bytes) != file.sha256 {
            return Err(t("The download is damaged. Please try again").into());
        }
        // a program that does not start here must not replace one that does
        let said = os::no_window(Command::new(&new).arg("version")).output().map_err(|e| e.to_string())?;
        if String::from_utf8_lossy(&said.stdout).trim() != version {
            return Err(t("The new version does not start").into());
        }
        // Windows lets a running program be renamed, but not replaced
        std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
        std::fs::rename(&new, &exe).map_err(|e| {
            let _ = std::fs::rename(&old, &exe);
            e.to_string()
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result.map(|()| exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_newer_versions() {
        let json = |tag: &str| {
            let files = ["sozle.exe", "sozle-windows-arm64.exe"].map(|n| format!(r#"{{"id":1,"name":"{n}","uploader":{{"login":"x"}},"size":4,"digest":"sha256:ab"}}"#)).join(",");
            format!(r#"{{"url":"x","author":{{"id":2}},"tag_name":"{tag}","draft":false,"assets":[{files}],"body":null}}"#)
        };
        let version = |tag: &str| newer(&json(tag), "0.2.9").map(|r| r.map(|r| r.version));
        assert_eq!(version("v0.2.10"), Some(Some("0.2.10".into())));
        assert_eq!(version("v1.0.0"), Some(Some("1.0.0".into())));
        for old in ["v0.2.9", "v0.2.8", "v0.1.10"] {
            assert_eq!(version(old), Some(None), "{old}");
        }
        for strange in ["0.3.0", "v0.3.0-beta", "nonsense"] {
            assert_eq!(version(strange), None, "{strange}");
        }
        assert_eq!(newer("<html>", "0.2.9"), None);
        assert_eq!(newer(&json("v0.3.0"), "0.2.9").unwrap().unwrap().installs(), cfg!(windows));
        let without = r#"{"tag_name":"v0.3.0","assets":[{"name":"sozle.exe","size":4,"digest":null}]}"#;
        assert!(!newer(without, "0.2.9").unwrap().unwrap().installs(), "nothing to check it with");
    }
}
