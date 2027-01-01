//! Everything that differs between systems. Each file below offers the same functions.

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use system::*;

use sozle_core::tr::{fill, t};
use std::sync::Mutex;

/// What became of a text.
pub enum Typed {
    Yes,
    /// The user went elsewhere meanwhile: nothing, or only its beginning, was typed.
    Moved,
    /// It could not be typed and is on the clipboard instead: what to tell the user.
    Copied(String),
}

/// Has the focus left where it was? Not if the system does not tell.
fn moved(from: Focus) -> bool {
    from.is_some() && focus() != from
}

/// Where the user types, in screen pixels: the top left of the text cursor, and its height.
#[derive(Clone, Copy)]
pub struct Caret {
    pub x: i32,
    pub y: i32,
    pub height: i32,
}

/// The text other programs copied, if these keys paste.
pub fn clipboard(key: &winit::keyboard::PhysicalKey, m: egui::Modifiers) -> Option<String> {
    use winit::keyboard::{KeyCode::*, PhysicalKey::Code};
    let paste = (m.command && matches!(key, Code(KeyV))) || (m.shift && matches!(key, Code(Insert))) || matches!(key, Code(Paste));
    paste.then(|| with_clipboard(|c| c.get_text()).ok()).flatten()
}

pub fn copy(text: &str) -> Result<(), String> {
    with_clipboard(|c| c.set_text(text))
}

/// One for as long as the app runs: on Linux the one who copied has to hand the text out.
fn with_clipboard<R>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<R, arboard::Error>) -> Result<R, String> {
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let mut c = CLIPBOARD.lock().unwrap();
    let bad = |e| fill(t("Clipboard: {}"), &[&e]);
    if c.is_none() {
        *c = Some(arboard::Clipboard::new().map_err(bad)?);
    }
    f(c.as_mut().unwrap()).map_err(bad)
}

/// The text is never lost: what cannot be typed is copied, and it is in the history.
pub fn copied(text: &str, why: &str) -> Typed {
    Typed::Copied(match copy(text) {
        Ok(()) => fill(t("{}. Text copied, press {} to paste"), &[&why, &if cfg!(target_os = "macos") { "Cmd+V" } else { "Ctrl+V" }]),
        Err(_) => fill(t("{}. The text is in the history"), &[&why]),
    })
}

fn home() -> std::path::PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// Writes or removes the small file that makes macOS and Linux start a program at login.
#[cfg(not(windows))]
fn start_file(path: std::path::PathBuf, on: bool, content: impl FnOnce(&str) -> String) -> Result<(), String> {
    let result = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        // an AppImage runs from a temporary folder: start the file itself
        let exe = std::env::var("APPIMAGE").unwrap_or(exe.display().to_string());
        std::fs::create_dir_all(path.parent().unwrap()).and_then(|()| std::fs::write(&path, content(&exe)))
    } else if path.exists() {
        std::fs::remove_file(&path)
    } else {
        Ok(())
    };
    result.map_err(|e| fill(t("Could not change {}: {}"), &[&path.display(), &e]))
}
