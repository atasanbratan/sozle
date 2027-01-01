use super::{Caret, Typed, copied, moved, home, start_file};
use crate::raster::Canvas;
use objc2::{class, msg_send};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2_core_foundation::{CFArray, CFData, CFLocale, CFRetained, CFString};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_quartz_core::{CALayer, CATransaction};
use sozle_core::tr::t;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes};

/// See-through windows are painted by [`present`], with soft edges.
pub const PRESENTS: bool = true;

/// Puts the picture on a see-through window.
pub fn present(w: &Window, c: &Canvas) {
    let Ok(RawWindowHandle::AppKit(h)) = w.window_handle().map(|h| h.as_raw()) else { return };
    let little_endian_argb = CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);
    let bytes: Vec<u8> = c.pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
    let data = CFData::from_bytes(&bytes);
    // SAFETY: the data has width * height * 4 bytes, and the view is alive and used on the main thread
    unsafe {
        let Some(image) = CGImage::new(
            c.width,
            c.height,
            8,
            32,
            c.width * 4,
            CGColorSpace::new_device_rgb().as_deref(),
            little_endian_argb,
            CGDataProvider::with_cf_data(Some(&data)).as_deref(),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        ) else {
            return;
        };
        let view: &NSObject = h.ns_view.cast().as_ref();
        let _: () = msg_send![view, setWantsLayer: true];
        let layer: Option<Retained<CALayer>> = msg_send![view, layer];
        if let Some(layer) = layer {
            CATransaction::begin();
            CATransaction::setDisableActions(true); // or every picture would fade in
            layer.setContents(Some(image.as_ref()));
            CATransaction::commit();
        }
    }
}

pub fn attach_console() {}
pub fn trim_memory() {}

pub fn data_dir() -> PathBuf {
    home().join("Library/Application Support/sozle")
}

/// The languages the user wants to read, best first.
pub fn languages() -> Vec<String> {
    let Some(all) = CFLocale::preferred_languages() else { return vec![] };
    // SAFETY: documented to be an array of strings
    let all: CFRetained<CFArray<CFString>> = unsafe { CFRetained::cast_unchecked(all) };
    all.iter().map(|l| l.to_string()).collect()
}

/// Does the user want less motion?
pub fn still() -> bool {
    // SAFETY: a documented property, read on the main thread
    unsafe {
        let workspace: Retained<NSObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&workspace, accessibilityDisplayShouldReduceMotion]
    }
}

pub fn fonts(langs: &[String]) -> (String, String, Vec<String>) {
    // one file for every script, big: only for languages the system font lacks
    let latin = ["en", "ru", "uk", "be", "bg", "sr", "mk", "el", "tr", "tk", "de", "fr", "es", "it", "pt", "pl", "cs", "sk", "nl", "sv", "no", "da", "fi", "hu", "ro", "hr", "sl", "lt", "lv", "et", "is", "af", "sq", "az", "uz", "vi", "id", "ms", "bs", "ku"];
    let more = if langs.iter().all(|l| latin.contains(&l.as_str())) { vec![] } else { vec!["/System/Library/Fonts/Supplemental/Arial Unicode.ttf".into()] };
    ("/System/Library/Fonts/SFNS.ttf".into(), "/System/Library/Fonts/Supplemental/Arial Bold.ttf".into(), more)
}

pub fn no_window(c: &mut Command) -> &mut Command {
    c
}

pub fn pill_attributes(a: WindowAttributes) -> WindowAttributes {
    use winit::platform::macos::WindowAttributesExtMacOS;
    a.with_has_shadow(false)
}

pub fn pill_ready(w: &Window) {
    let _ = w.set_cursor_hittest(false);
}

/// The app in front. shortcut: its windows and fields are one; telling them apart needs the accessibility API.
pub type Focus = Option<i32>;

pub fn focus() -> Focus {
    // SAFETY: the types are those of NSWorkspace and NSRunningApplication
    unsafe {
        let workspace: Option<Retained<NSObject>> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<NSObject>> = msg_send![&*workspace?, frontmostApplication];
        Some(msg_send![&*app?, processIdentifier])
    }
}

/// macOS tells only programs with much more code where the text cursor is.
pub fn caret() -> Option<Caret> {
    None
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

/// Types, so the clipboard is never touched.
#[derive(Default)]
pub struct Typist;

impl Typist {
    pub fn type_text(&mut self, text: &str, into: Focus) -> Typed {
        // SAFETY: takes nothing and returns a bool
        if !unsafe { AXIsProcessTrusted() } {
            let _ = Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility").spawn();
            return copied(text, t("Allow sözle in Accessibility settings"));
        }
        let held = || CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState);
        let modifiers = CGEventFlags::MaskCommand | CGEventFlags::MaskControl | CGEventFlags::MaskAlternate | CGEventFlags::MaskShift;
        let t0 = Instant::now();
        while held().intersects(modifiers) {
            if t0.elapsed() > Duration::from_secs(5) {
                return copied(text, t("Cmd, Ctrl, Option or Shift is held down"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let (mut piece, mut pieces) = (Vec::new(), Vec::new());
        for c in text.chars() {
            // an event carries at most 20 units; a character is never cut in two
            if piece.len() + c.len_utf16() > 20 {
                pieces.push(std::mem::take(&mut piece));
            }
            piece.extend(c.encode_utf16(&mut [0; 2]).iter());
        }
        pieces.push(piece);
        for p in pieces {
            if moved(into) {
                return Typed::Moved;
            }
            for down in [true, false] {
                let Some(e) = CGEvent::new_keyboard_event(None, 0, down) else { return copied(text, t("macOS blocked typing here")) };
                CGEvent::set_flags(Some(&e), CGEventFlags(0));
                // SAFETY: the pointer and length are of a live Vec
                unsafe { CGEvent::keyboard_set_unicode_string(Some(&e), p.len() as _, p.as_ptr()) };
                CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&e));
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        Typed::Yes
    }
}

fn agent() -> PathBuf {
    home().join("Library/LaunchAgents/org.sozle.plist")
}

pub fn autostart() -> bool {
    agent().exists()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    start_file(agent(), on, |exe| {
        let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>org.sozle</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--hidden</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        )
    })
}

pub fn advice() -> Option<&'static str> {
    // SAFETY: takes nothing and returns a bool
    (!unsafe { AXIsProcessTrusted() }).then(|| t("To type into other apps, allow sözle in System Settings, Privacy & Security, Accessibility."))
}
