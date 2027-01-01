//! The small window near the text cursor while listening: a face that moves its mouth, and the words so far.

use crate::gui::Gui;
use crate::look::{face, look};
use crate::os;
use egui::{Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{WindowAttributes, WindowLevel};

const SIZE: egui::Vec2 = vec2(400.0, 72.0);
const SHADOW: f32 = 8.0;

pub enum Says {
    Listening(String),
    Thinking,
    Note(String),
    Trouble(String),
}

pub struct Pill {
    pub says: Says,
    /// Loudness as last heard, and as drawn: it follows softly.
    pub level: f32,
    drawn: f32,
    pub until: Option<Instant>,
}

pub fn attributes() -> WindowAttributes {
    let a = WindowAttributes::default()
        .with_title("Sözle")
        .with_inner_size(LogicalSize::new(SIZE.x, SIZE.y))
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(true)
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop);
    os::pill_attributes(a)
}

impl Pill {
    pub fn new() -> Pill {
        Pill { says: Says::Listening(String::new()), level: 0.0, drawn: 0.0, until: None }
    }

    /// Ends with a message, and goes by itself.
    pub fn say(&mut self, says: Says) {
        let n = match &says {
            Says::Note(t) | Says::Trouble(t) => t.chars().count() as u64,
            _ => 0,
        };
        (self.says, self.until) = (says, Some(Instant::now() + Duration::from_millis(1500 + 50 * n)));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let l = look(ui.theme());
        self.drawn += (self.level - self.drawn) * 0.45;
        let text = match &self.says {
            Says::Listening(t) => t.clone(),
            Says::Thinking => String::new(),
            Says::Note(t) | Says::Trouble(t) => t.clone(),
        };
        let area = ui.max_rect().shrink(SHADOW);
        let font = FontId::proportional(15.0);
        let galley = ui.painter().layout(text, font, l.text, area.width() - 72.0);
        // as wide as its words, and centred
        let width = if galley.size().x > 0.0 { galley.size().x + 72.0 } else { 56.0 };
        let r = Rect::from_center_size(area.center(), vec2(width.min(area.width()), area.height()));
        let p = ui.painter();
        for i in 1..=5 {
            p.rect_filled(r.expand(i as f32 * 1.4).translate(vec2(0.0, 1.5)), 28.0 + i as f32 * 1.4, Color32::from_black_alpha(9));
        }
        p.rect(r, 28.0, l.card, Stroke::new(1.0, l.line), egui::StrokeKind::Inside);
        let spot = Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(40.0, 40.0));
        let (back, open) = match &self.says {
            Says::Listening(_) => (l.accent, self.drawn),
            Says::Thinking => (l.accent, 0.3 + 0.3 * (ui.input(|i| i.time) * 9.0).sin() as f32),
            Says::Note(_) => (l.accent, 0.5),
            Says::Trouble(_) => (l.red, 0.0),
        };
        p.circle_filled(spot.center(), 20.0, back);
        face(p, spot, open, l.on_accent);
        // two lines fit: the newest
        let words = Rect::from_min_max(pos2(spot.right() + 8.0, r.top() + 7.0), pos2(r.right() - 12.0, r.bottom() - 7.0));
        let at = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), words).min;
        let at = pos2(words.left(), at.y.min(words.bottom() - galley.size().y));
        // only whole lines
        let lines = galley.rows.len().min(2) as f32 * galley.size().y / galley.rows.len().max(1) as f32;
        let bottom = at.y + galley.size().y;
        p.with_clip_rect(Rect::from_min_max(pos2(words.left(), bottom - lines), pos2(words.right() + 4.0, bottom))).galley(at, galley, l.text);
        if matches!(self.says, Says::Thinking) || (self.level - self.drawn).abs() > 0.01 {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }
}

/// Below the text cursor, or above it if there is no room; at the bottom of the screen if nobody knows where it is.
pub fn place(gui: &Gui, event_loop: &ActiveEventLoop) {
    let caret = os::caret();
    let inside = |m: &winit::monitor::MonitorHandle, x: i32, y: i32| {
        let (p, s) = (m.position(), m.size());
        (p.x..p.x + s.width as i32).contains(&x) && (p.y..p.y + s.height as i32).contains(&y)
    };
    let caret = caret.and_then(|c| Some((c, event_loop.available_monitors().find(|m| inside(m, c.x, c.y))?)));
    let Some(m) = caret.as_ref().map(|(_, m)| m.clone()).or_else(|| event_loop.primary_monitor()).or_else(|| event_loop.available_monitors().next()) else { return };
    let (p, s, k) = (m.position(), m.size(), m.scale_factor());
    let (w, h) = ((SIZE.x as f64 * k) as i32, (SIZE.y as f64 * k) as i32);
    let (right, bottom) = (p.x + s.width as i32 - w, p.y + s.height as i32 - h);
    let gap = (6.0 * k) as i32;
    let (x, y) = match caret {
        Some((c, _)) => {
            let below = c.y + c.height + gap;
            (c.x - w / 2, if below + h < p.y + s.height as i32 { below } else { c.y - h - gap })
        }
        None => (p.x + (s.width as i32 - w) / 2, bottom - (70.0 * k) as i32),
    };
    gui.window.set_outer_position(PhysicalPosition::new(x.clamp(p.x, right.max(p.x)), y.clamp(p.y, bottom.max(p.y))));
}
