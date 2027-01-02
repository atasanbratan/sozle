//! Colours, type and the few widgets of our own.

use crate::os;
use crate::logo::{CORNER, CREAM, EYES, MOUTH, STROKE, TURQUOISE};
use egui::{Color32, CornerRadius, FontFamily, FontId, Painter, Rect, Response, RichText, Sense, Stroke, Theme, Ui, WidgetInfo, pos2, vec2};

#[derive(Clone, Copy)]
pub struct Look {
    pub back: Color32,
    pub side: Color32,
    pub card: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub red: Color32,
}

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const LIGHT: Look = Look {
    back: rgb(0xFCFBF7),
    side: rgb(0xEFF2EB),
    card: rgb(0xFFFFFF),
    text: rgb(0x183330),
    dim: rgb(0x526763),
    line: rgb(0xDCE2DA),
    accent: rgb(0x076F69),
    on_accent: rgb(0xFFFFFF),
    red: rgb(0xB83A20),
};
const DARK: Look = Look {
    back: rgb(0x122120),
    side: rgb(0x0D1918),
    card: rgb(0x1A2D2B),
    text: rgb(0xF1F4EA),
    dim: rgb(0xABC0BA),
    line: rgb(0x314945),
    accent: rgb(0x79DAC6),
    on_accent: rgb(0x0D1918),
    red: rgb(0xFF8A6E),
};

pub fn look(theme: Theme) -> Look {
    if theme == Theme::Dark { DARK } else { LIGHT }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Dresses egui's own widgets.
pub fn apply(ctx: &egui::Context) {
    ctx.tessellation_options_mut(|t| t.prerasterized_discs = false); // drawn from a picture they would have rough edges
    let still = os::still();
    for theme in [Theme::Light, Theme::Dark] {
        let l = look(theme);
        ctx.style_mut_of(theme, |s| {
            s.animation_time = if still { 0.0 } else { 0.125 };
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.scroll = egui::style::ScrollStyle::thin();
            for (style, font) in &mut s.text_styles {
                font.size = if *style == egui::TextStyle::Small { 12.5 } else { 15.0 };
            }
            let v = &mut s.visuals;
            v.override_text_color = Some(l.text);
            v.panel_fill = l.back;
            v.window_fill = l.card;
            v.window_stroke = Stroke::new(1.0, l.line);
            v.extreme_bg_color = l.card;
            v.weak_text_color = Some(l.dim);
            v.hyperlink_color = l.accent;
            v.selection.bg_fill = l.accent.gamma_multiply(0.35);
            v.selection.stroke = Stroke::new(1.5, l.accent);
            let w = &mut v.widgets;
            for (w, fill, edge) in [(&mut w.noninteractive, l.card, l.line), (&mut w.inactive, l.card, l.line), (&mut w.hovered, l.side, l.accent), (&mut w.active, l.side, l.accent), (&mut w.open, l.side, l.accent)] {
                (w.bg_fill, w.weak_bg_fill) = (fill, fill);
                w.bg_stroke = Stroke::new(1.0, edge);
                w.fg_stroke = Stroke::new(1.0, l.text);
                w.corner_radius = CornerRadius::same(8);
                w.expansion = 0.0;
            }
        });
    }
}

pub fn heading(ui: &mut Ui, text: &str, size: f32) {
    ui.label(RichText::new(text).font(bold(size)));
}

pub fn dim(ui: &mut Ui, text: impl Into<String>) -> Response {
    let c = look(ui.theme()).dim;
    ui.label(RichText::new(text).color(c).size(13.0))
}

pub fn primary(ui: &mut Ui, text: &str) -> bool {
    let l = look(ui.theme());
    let b = ui.add(egui::Button::new(RichText::new(text).color(l.on_accent)).fill(l.accent).stroke(Stroke::NONE));
    ring(ui, &b, 8);
    b.clicked()
}

/// Shows the keyboard's place on what is filled with the accent, where the usual edge cannot be seen.
pub fn ring(ui: &Ui, b: &Response, corner: u8) {
    if b.has_focus() {
        ui.painter().rect_stroke(b.rect.expand(3.0), corner + 3, Stroke::new(1.5, look(ui.theme()).accent), egui::StrokeKind::Inside);
    }
}

/// An on/off switch. `name` is for screen readers.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> bool {
    let l = look(ui.theme());
    let (r, mut response) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(egui::accesskit::Role::Switch, true, *on, name));
    let t = ui.ctx().animate_bool(response.id, *on);
    let (off, p) = (rgb(0x788684), ui.painter()); // 3 to 1 on both cards
    p.rect_filled(r, 12.0, off.lerp_to_gamma(l.accent, t));
    p.circle_filled(pos2(r.left() + 12.0 + 18.0 * t, r.center().y), 8.5, Color32::WHITE.lerp_to_gamma(l.on_accent, t));
    ring(ui, &response, 12);
    response.changed()
}

/// One of a few choices, side by side.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, of: &[(T, &str)]) -> bool {
    let (l, mut changed) = (look(ui.theme()), false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // in a row that fills from the right, the last one comes first
        let back = ui.layout().prefer_right_to_left();
        for i in 0..of.len() {
            let (v, name) = &of[if back { of.len() - 1 - i } else { i }];
            let on = *value == *v;
            let text = RichText::new(*name).color(if on { l.on_accent } else { l.text });
            let b = ui.add(egui::Button::new(text).fill(if on { l.accent } else { l.card }));
            b.widget_info(|| WidgetInfo::selected(egui::accesskit::Role::RadioButton, true, on, name));
            ring(ui, &b, 8);
            if b.clicked() && !on {
                (*value, changed) = (*v, true);
            }
        }
    });
    changed
}

/// The ö. `open` (0 to 1) is how wide the mouth is.
pub fn face(p: &Painter, r: Rect, open: f32, ink: Color32) {
    let (u, at) = (r.width() / 100.0, |c: [f32; 2]| r.min + vec2(c[0], c[1]) * r.width() / 100.0);
    let size = MOUTH.1 * (0.65 + 0.46 * open);
    // it opens downwards, like a jaw: the gap to the dots stays
    let middle = [MOUTH.0[0], MOUTH.0[1] + size - MOUTH.1];
    p.circle_stroke(at(middle), size * u, Stroke::new(STROKE * u, ink));
    for e in EYES.0 {
        p.circle_filled(at(e), EYES.1 * u, ink);
    }
}

pub fn logo(p: &Painter, r: Rect) {
    let c = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    p.rect_filled(r, r.width() * CORNER / 100.0, c(TURQUOISE));
    face(p, r, 0.76, c(CREAM)); // as wide as in logo.rs
}
