use super::{Caret, Typed, copied, moved, home, start_file, with_clipboard};
use crate::raster::Canvas;
use arboard::{GetExtLinux, LinuxClipboardKind, SetExtLinux};
use sozle_core::tr::{fill, t};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use winit::window::{Window, WindowAttributes};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyButMask};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::wrapper::ConnectionExt as _;

pub const PRESENTS: bool = false;

pub fn present(_: &Window, _: &Canvas) {}
pub fn attach_console() {}
pub fn trim_memory() {}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from).join("sozle")
}

/// The languages the user wants to read, best first.
pub fn languages() -> Vec<String> {
    let set = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let first = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set);
    set("LANGUAGE").iter().flat_map(|l| l.split(':')).map(String::from).chain(first).collect()
}

/// fontconfig knows the font of every desktop, and for every language.
// shortcut: every desktop keeps its "less motion" elsewhere; ask the settings portal if somebody needs it
pub fn still() -> bool {
    false
}

pub fn fonts(langs: &[String]) -> (String, String, Vec<String>) {
    let find = |what: &str| -> Option<String> {
        let out = Command::new("fc-match").args(["-f", "%{file}", what]).output().ok()?;
        let path = String::from_utf8(out.stdout).ok()?;
        (!path.is_empty()).then_some(path)
    };
    let regular = find("sans").unwrap_or("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into());
    let bold = find("sans:bold").unwrap_or_else(|| regular.clone());
    let mut more: Vec<String> = langs.iter().filter_map(|l| find(&format!("sans:lang={l}"))).filter(|f| *f != regular).collect();
    more.dedup();
    (regular, bold, more)
}

pub fn no_window(c: &mut Command) -> &mut Command {
    c
}

pub fn pill_attributes(a: WindowAttributes) -> WindowAttributes {
    use winit::platform::x11::{WindowAttributesExtX11, WindowType};
    // not managed by the window manager: it never gets the focus and stays where it is put
    a.with_override_redirect(true).with_x11_window_type(vec![WindowType::Notification])
}

pub fn pill_ready(w: &Window) {
    let _ = w.set_cursor_hittest(false);
}

/// shortcut: Wayland does not tell.
pub type Focus = Option<u32>;

pub fn focus() -> Focus {
    if wayland() {
        return None;
    }
    Some(x11rb::connect(None).ok()?.0.get_input_focus().ok()?.reply().ok()?.focus)
}

/// X11 has no common way to ask.
pub fn caret() -> Option<Caret> {
    None
}

/// Pastes: X11 can only type letters the keyboard layout has. Shift+Insert works in terminals too, which take the
/// selection instead of the clipboard, so the text goes into both, and what was there comes back afterwards.
#[derive(Default)]
pub struct Typist;

const BOTH: [LinuxClipboardKind; 2] = [LinuxClipboardKind::Clipboard, LinuxClipboardKind::Primary];

impl Typist {
    pub fn type_text(&mut self, text: &str, into: Focus) -> Typed {
        if wayland() {
            // Wayland has no typing for everyone; where the desktop allows it, wtype does it
            let typed = Command::new("wtype").arg("--").arg(text).stderr(Stdio::null()).status();
            return if typed.is_ok_and(|s| s.success()) { Typed::Yes } else { copied(text, t("Wayland does not let apps type")) };
        }
        match self.paste(text, into) {
            Ok(true) => Typed::Yes,
            Ok(false) => Typed::Moved,
            Err(e) => copied(text, &e),
        }
    }

    /// False: the user went elsewhere.
    fn paste(&self, text: &str, into: Focus) -> Result<bool, String> {
        let bad = |e: &dyn std::fmt::Display| fill(t("Could not type: {}"), &[e]);
        let (x, screen) = x11rb::connect(None).map_err(|e| bad(&e))?;
        let root = x.setup().roots[screen].root;
        let modifiers = u16::from(KeyButMask::SHIFT | KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4);
        let t0 = Instant::now();
        while u16::from(x.query_pointer(root).map_err(|e| bad(&e))?.reply().map_err(|e| bad(&e))?.mask) & modifiers != 0 {
            if t0.elapsed() > Duration::from_secs(5) {
                return Err(t("Ctrl, Shift, Alt or Super is held down").into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // where Shift and Insert are on this keyboard
        let (first, count) = (x.setup().min_keycode, x.setup().max_keycode - x.setup().min_keycode + 1);
        let map = x.get_keyboard_mapping(first, count).map_err(|e| bad(&e))?.reply().map_err(|e| bad(&e))?;
        let key = |symbol: u32| map.keysyms.chunks(map.keysyms_per_keycode as usize).position(|k| k.contains(&symbol)).map(|i| first + i as u8);
        let (shift, insert) = (key(0xFFE1).ok_or(t("No Shift key"))?, key(0xFF63).ok_or(t("No Insert key"))?);

        if moved(into) {
            return Ok(false);
        }
        let before = BOTH.map(|k| with_clipboard(|c| c.get().clipboard(k).text()).ok());
        for k in BOTH {
            with_clipboard(|c| c.set().clipboard(k).text(text))?;
        }
        for (event, k) in [(KEY_PRESS_EVENT, shift), (KEY_PRESS_EVENT, insert), (KEY_RELEASE_EVENT, insert), (KEY_RELEASE_EVENT, shift)] {
            x.xtest_fake_input(event, k, 0, root, 0, 0, 0).map_err(|e| bad(&e))?;
        }
        x.sync().map_err(|e| bad(&e))?;
        std::thread::sleep(Duration::from_millis(400)); // the app fetches the text in its own time
        for (k, text) in BOTH.into_iter().zip(before) {
            if let Some(text) = text {
                let _ = with_clipboard(|c| c.set().clipboard(k).text(text));
            }
        }
        Ok(true)
    }
}

fn desktop_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from).join("autostart/sozle.desktop")
}

pub fn autostart() -> bool {
    desktop_file().exists()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    start_file(desktop_file(), on, |exe| format!("[Desktop Entry]\nType=Application\nName=sözle\nExec=\"{}\" --hidden\n", exe.replace(['"', '`', '$', '\\'], "")))
}

pub fn advice() -> Option<&'static str> {
    wayland().then(|| t("Wayland gives shortcuts only to the desktop itself: in its keyboard settings, add a shortcut that runs “sozle toggle”. To let sözle type by itself, install wtype."))
}
