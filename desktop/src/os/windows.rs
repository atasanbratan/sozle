use super::{Caret, Typed, copied, moved};
use crate::raster::Canvas;
use sozle_core::tr::{fill, t};
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCWSTR, PWSTR, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes};

/// See-through windows are painted by [`present`], with soft edges.
pub const PRESENTS: bool = true;

pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(super::home, PathBuf::from).join("sozle")
}

/// The languages the user wants to read, best first.
pub fn languages() -> Vec<String> {
    let (mut count, mut size, mut names) = (0, 512, [0u16; 512]);
    // SAFETY: the buffer is as long as it says
    let _ = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(names.as_mut_ptr())), &mut size) };
    names.split(|c| *c == 0).filter(|n| !n.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Regular, bold, and more for scripts the first two lack.
/// Does the user want less motion?
pub fn still() -> bool {
    let mut moves = BOOL(1);
    // SAFETY: the out-pointer is a BOOL, as documented for this question
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut moves).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    !moves.as_bool()
}

pub fn fonts(langs: &[String]) -> (String, String, Vec<String>) {
    let dir = std::env::var("WINDIR").unwrap_or("C:\\Windows".into()) + "\\Fonts\\";
    let mut more: Vec<String> = langs
        .iter()
        .filter_map(|l| match l.as_str() {
            "zh" | "yue" => Some("msyh.ttc"),
            "ja" => Some("YuGothR.ttc"),
            "ko" => Some("malgun.ttf"),
            "th" | "lo" | "km" => Some("LeelawUI.ttf"),
            "my" => Some("mmrtext.ttf"),
            "am" => Some("ebrima.ttf"),
            "hi" | "mr" | "bn" | "as" | "gu" | "pa" | "or" | "ta" | "te" | "kn" | "ml" | "si" => Some("Nirmala.ttc"),
            _ => None,
        })
        .map(|f| dir.clone() + f)
        .collect();
    more.dedup();
    (dir.clone() + "segoeui.ttf", dir + "seguisb.ttf", more)
}

pub fn no_window(c: &mut Command) -> &mut Command {
    c.creation_flags(CREATE_NO_WINDOW.0)
}

/// A program without its own console still answers in the one it was called from.
pub fn attach_console() {
    // SAFETY: no pointers; without a parent console it fails and nothing changes
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Gives freed memory back to the system at once.
pub fn trim_memory() {
    // SAFETY: the handle of this process is always valid
    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

fn hwnd(w: &Window) -> Option<HWND> {
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

pub fn pill_attributes(a: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    a.with_skip_taskbar(true).with_undecorated_shadow(false)
}

/// Never takes the focus from the text field, and clicks go through.
pub fn pill_ready(w: &Window) {
    let _ = w.set_cursor_hittest(false);
    if let Some(h) = hwnd(w) {
        // SAFETY: our own window
        unsafe {
            let style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 | (WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW).0;
            SetWindowLongPtrW(h, GWL_EXSTYLE, style as isize);
        }
    }
}

/// Puts the picture on a see-through window.
pub fn present(w: &Window, c: &Canvas) {
    let Some(h) = hwnd(w) else { return };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: c.width as i32,
            biHeight: -(c.height as i32), // from the top down
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the bitmap has exactly the size of the canvas, and everything made here is freed here
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            std::ptr::copy_nonoverlapping(c.pixels.as_ptr(), bits.cast(), c.width * c.height);
            let old = SelectObject(dc, bitmap.into());
            let size = SIZE { cx: c.width as i32, cy: c.height as i32 };
            let alpha = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let _ = UpdateLayeredWindow(h, None, None, Some(&size), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&alpha), ULW_ALPHA);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
    }
}

/// The window in front and the field in it. shortcut: all fields of a web page are one.
pub type Focus = Option<(isize, isize)>;

pub fn focus() -> Focus {
    // SAFETY: the out-pointer lives long enough
    unsafe {
        let front = GetForegroundWindow();
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let _ = GetGUIThreadInfo(GetWindowThreadProcessId(front, None), &mut info);
        (!front.is_invalid()).then_some((front.0 as isize, info.hwndFocus.0 as isize))
    }
}

pub fn caret() -> Option<Caret> {
    // SAFETY: plain calls with out-pointers that live long enough
    unsafe {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(GetWindowThreadProcessId(GetForegroundWindow(), None), &mut info).ok()?;
        if !info.hwndCaret.is_invalid() {
            let mut at = POINT { x: info.rcCaret.left, y: info.rcCaret.top };
            if ClientToScreen(info.hwndCaret, &mut at).as_bool() {
                return Some(Caret { x: at.x, y: at.y, height: info.rcCaret.bottom - info.rcCaret.top });
            }
        }
        // browsers and apps built like them say it here
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut object = std::ptr::null_mut();
        AccessibleObjectFromWindow(info.hwndFocus, OBJID_CARET.0 as u32, &IAccessible::IID, &mut object).ok()?;
        let caret = IAccessible::from_raw(object);
        let (mut x, mut y, mut width, mut height) = (0, 0, 0, 0);
        caret.accLocation(&mut x, &mut y, &mut width, &mut height, &VARIANT::from(0)).ok()?;
        (height > 0).then_some(Caret { x, y, height })
    }
}

/// Windows lets a normal program not type into one that runs as administrator, and does not say so.
fn above_us() -> bool {
    // SAFETY: handles are closed, out-pointers live long enough
    unsafe {
        let elevated = |process: HANDLE| -> windows::core::Result<bool> {
            let (mut token, mut e, mut n) = (HANDLE::default(), TOKEN_ELEVATION::default(), 0);
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let r = GetTokenInformation(token, TokenElevation, Some((&raw mut e).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
            let _ = CloseHandle(token);
            r.map(|()| e.TokenIsElevated != 0)
        };
        if elevated(GetCurrentProcess()).unwrap_or(false) {
            return false;
        }
        let mut id = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut id));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return id != 0 };
        let r = elevated(process);
        let _ = CloseHandle(process);
        r.unwrap_or(true) // not even allowed to ask
    }
}

/// Keys that would turn typed letters into shortcuts while the user still holds the shortcut.
const MODIFIERS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];

fn key(unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wScan: unit, dwFlags: KEYEVENTF_UNICODE | flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

/// Types, so the clipboard is never touched.
#[derive(Default)]
pub struct Typist;

impl Typist {
    pub fn type_text(&mut self, text: &str, into: Focus) -> Typed {
        if moved(into) {
            return Typed::Moved;
        }
        if above_us() {
            return copied(text, t("This app runs as administrator"));
        }
        let t0 = Instant::now();
        // SAFETY: no pointers
        while MODIFIERS.iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0) {
            if t0.elapsed() > Duration::from_secs(5) {
                return copied(text, t("Ctrl, Shift, Alt or Win is held down"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let keys: Vec<INPUT> = text.encode_utf16().flat_map(|u| [key(u, KEYBD_EVENT_FLAGS(0)), key(u, KEYEVENTF_KEYUP)]).collect();
        // small batches with a pause: some apps drop keys from one big burst
        for batch in keys.chunks(32) {
            if moved(into) {
                return Typed::Moved;
            }
            // SAFETY: the slice is valid INPUT structs of the size given
            if unsafe { SendInput(batch, size_of::<INPUT>() as i32) } as usize != batch.len() {
                return copied(text, t("Windows blocked typing here"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Typed::Yes
    }
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn autostart() -> bool {
    // SAFETY: only asks whether the value is there
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("sozle"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let line: Vec<u16> = format!("\"{}\" --hidden\0", exe.display()).encode_utf16().collect();
    // SAFETY: the value is a zero-terminated string and its length in bytes
    let r = unsafe {
        if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("sozle"), REG_SZ.0, Some(line.as_ptr().cast()), (line.len() * 2) as u32)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("sozle"))
        }
    };
    if r.is_ok() || (!on && r == ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(fill(t("Could not change the start of Windows: {}"), &[&r.to_hresult().message()])) }
}

/// Something only this system needs the user to do before dictation works.
pub fn advice() -> Option<&'static str> {
    None
}

#[cfg(test)]
mod tests {
    /// No window has this number, so the focus is always elsewhere.
    #[test]
    fn types_nothing_after_the_focus_moved() {
        assert!(matches!(super::Typist.type_text("x", Some((1, 1))), super::Typed::Moved));
    }

    /// Types into whatever has the focus: run by hand with a text box in front.
    #[test]
    #[ignore]
    fn types_all_alphabets() {
        assert!(matches!(super::Typist.type_text(&std::env::var("TYPE").unwrap(), super::focus()), super::Typed::Yes));
    }
}
