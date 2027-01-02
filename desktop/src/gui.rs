//! A window with egui in it, painted by [`crate::raster`].

use crate::raster::Canvas;
use crate::{Event, logo, os};
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, Ui, ViewportId};
use sozle_core::tr::{self, fill, t};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes};

/// Faster than this nobody sees, and a mouse reports up to 1000 moves a second.
const FRAME: Duration = Duration::from_millis(12);

type Surface = softbuffer::Surface<Arc<Window>, Arc<Window>>;

pub struct Gui {
    pub window: Arc<Window>,
    pub ctx: Context,
    state: egui_winit::State,
    /// For screen readers.
    reader: Option<accesskit_winit::Adapter>,
    canvas: Canvas,
    /// None: the window is see-through and the system puts the picture on it ([`os::present`]).
    surface: Option<Surface>,
    /// When the picture changes by itself.
    pub repaint: Option<Instant>,
    painted: Instant,
    shown: bool,
}

impl Gui {
    pub fn new(event_loop: &ActiveEventLoop, attributes: WindowAttributes, proxy: EventLoopProxy<Event>, langs: &[String]) -> Result<Gui, String> {
        let see_through = attributes.transparent;
        let icon = winit::window::Icon::from_rgba(logo::icon(64, false), 64, 64).ok();
        let window = Arc::new(event_loop.create_window(attributes.with_visible(false).with_window_icon(icon)).map_err(|e| e.to_string())?);
        let ctx = Context::default();
        ctx.set_fonts(fonts(langs)?);
        let state = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), window.theme(), None);
        let reader = (!see_through).then(|| accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, proxy));
        let surface = if see_through && os::PRESENTS {
            None
        } else {
            let c = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
            Some(Surface::new(&c, window.clone()).map_err(|e| e.to_string())?)
        };
        Ok(Gui { window, ctx, state, reader, canvas: Canvas::default(), surface, repaint: Some(Instant::now()), painted: Instant::now() - FRAME, shown: see_through })
    }

    pub fn set_fonts(&self, langs: &[String]) {
        if let Ok(f) = fonts(langs) {
            self.ctx.set_fonts(f);
        }
    }

    /// When to paint next.
    pub fn next(&self) -> Option<Instant> {
        self.repaint.map(|t| t.max(self.painted + FRAME))
    }

    pub fn due(&self, now: Instant) -> bool {
        self.next().is_some_and(|t| t <= now)
    }

    pub fn event(&mut self, e: &WindowEvent) {
        if let Some(r) = &mut self.reader {
            r.process_event(&self.window, e);
        }
        // paste: hand egui what other programs copied
        if let WindowEvent::KeyboardInput { event, .. } = e
            && event.state.is_pressed()
            && let Some(text) = os::clipboard(&event.physical_key, self.ctx.input(|i| i.modifiers))
        {
            self.state.set_clipboard_text(text);
        }
        if self.state.on_window_event(&self.window, e).repaint || matches!(e, WindowEvent::RedrawRequested) {
            self.repaint = Some(Instant::now());
        }
    }

    pub fn accessibility(&mut self, e: accesskit_winit::WindowEvent) {
        use accesskit_winit::WindowEvent::*;
        match e {
            InitialTreeRequested => self.ctx.enable_accesskit(),
            ActionRequested(r) => self.state.egui_input_mut().events.push(egui::Event::AccessKitActionRequest(r)),
            AccessibilityDeactivated => self.ctx.disable_accesskit(),
        }
        self.repaint = Some(Instant::now());
    }

    pub fn paint(&mut self, back: Color32, ui: impl FnMut(&mut Ui)) {
        self.painted = Instant::now();
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height)) else {
            self.repaint = None; // minimized
            return;
        };
        let input = self.state.take_egui_input(&self.window);
        let mut out = self.ctx.run_ui(input, ui);
        self.repaint = out.viewport_output.get(&ViewportId::ROOT).and_then(|v| Instant::now().checked_add(v.repaint_delay));
        if let (Some(r), Some(update)) = (&mut self.reader, out.platform_output.accesskit_update.take()) {
            r.update_if_active(|| update);
        }
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = c {
                let _ = os::copy(text);
            }
        }
        self.state.handle_platform_output(&self.window, out.platform_output);
        self.canvas.update_textures(out.textures_delta);
        self.canvas.resize(size.width as usize, size.height as usize);
        self.canvas.paint(back, out.pixels_per_point, &self.ctx.tessellate(out.shapes, out.pixels_per_point));
        match &mut self.surface {
            None => os::present(&self.window, &self.canvas),
            Some(s) => {
                // a frame that cannot be shown is not worth an error: the next one may be
                if s.resize(w, h).is_ok() && let Ok(mut b) = s.buffer_mut() {
                    b.copy_from_slice(&self.canvas.pixels);
                    let _ = b.present();
                }
            }
        }
        // only now, or an empty window would flash up first
        if !std::mem::replace(&mut self.shown, true) {
            self.window.set_visible(true);
            self.window.focus_window();
        }
    }
}

/// The system's own fonts: they look at home, and the program does not have to bring any.
pub fn fonts(langs: &[String]) -> Result<FontDefinitions, String> {
    let mut f = FontDefinitions::empty();
    let (regular, bold) = (FontFamily::Proportional, FontFamily::Name("bold".into()));
    let (text, strong, more) = os::fonts(&[langs, &[tr::code().into()]].concat());
    let mut add = |path: &str, families: &[&FontFamily]| {
        let Ok(bytes) = std::fs::read(path) else { return false };
        f.font_data.insert(path.into(), Arc::new(FontData::from_owned(bytes)));
        for family in families {
            f.families.entry((*family).clone()).or_default().push(path.into());
        }
        true
    };
    let has_bold = add(&strong, &[&bold]);
    let families = [&regular, &FontFamily::Monospace, &bold];
    if !add(&text, &families[..if has_bold { 2 } else { 3 }]) {
        return Err(fill(t("No font found: {}"), &[&text]));
    }
    for path in more {
        add(&path, &[&regular, &bold]);
    }
    Ok(f)
}
