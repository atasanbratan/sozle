//! The main window: history, words, languages and settings.

use crate::look::{Look, bold, choice, dim, heading, logo, look, primary, switch};
use crate::{mic, os};
use egui::{Align, Button, Color32, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use sozle_core::packs::{self, LANGUAGES};
use sozle_core::store::now;
use sozle_core::{Entry, Mode, Settings, Store, Theme, Word};

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    History,
    Words,
    Languages,
    Settings,
}

/// What a page wants from the app.
pub enum Action {
    Save(Settings),
    /// The next key pressed is the new shortcut: let go of the old one meanwhile.
    Capture(bool),
    Retry(u64),
}

/// What the app tells the pages.
#[derive(Default)]
pub struct Status {
    pub busy: bool,
    pub download: Option<(u64, u64)>,
    pub trouble: Option<String>,
    /// The shortcut does not work: why.
    pub shortcut: Option<String>,
}

/// Entries on the page at first, and with every "Show more".
const SHOWN: usize = 100;

pub struct Pages {
    store: Store,
    pub page: Page,
    settings: Settings,
    /// The languages shown on top: those in use when the page opened, so that none jumps away from under the mouse.
    first: Vec<String>,
    history: Vec<Entry>,
    words: Vec<Word>,
    mics: Vec<String>,
    autostart: bool,
    find: String,
    word: String,
    heard: String,
    shown: usize,
    clearing: bool,
    capturing: bool,
    copied: u64,
    trouble: Option<String>,
}

impl Pages {
    pub fn new(store: Store, page: Option<Page>) -> Pages {
        let page = page.unwrap_or(if store.settings().langs.is_empty() { Page::Languages } else { Page::History });
        let mut p = Pages {
            page,
            settings: Settings::default(),
            first: store.settings().langs,
            history: vec![],
            words: vec![],
            mics: vec![],
            autostart: false,
            find: String::new(),
            word: String::new(),
            heard: String::new(),
            shown: SHOWN,
            clearing: false,
            capturing: false,
            copied: 0,
            trouble: None,
            store,
        };
        p.refresh();
        p
    }

    /// Reads everything again: the command line or a dictation may have changed it.
    pub fn refresh(&mut self) {
        self.settings = self.store.settings();
        self.words = self.store.words();
        self.history = self.store.history();
        self.history.reverse();
        if self.page == Page::Settings {
            self.mics = mic::names();
            self.autostart = os::autostart();
        }
    }

    fn open(&mut self, page: Page) -> Option<Action> {
        self.page = page;
        self.find.clear();
        (self.trouble, self.clearing, self.shown) = (None, false, SHOWN);
        self.refresh();
        self.first = self.settings.langs.clone();
        std::mem::take(&mut self.capturing).then_some(Action::Capture(false))
    }

    pub fn ui(&mut self, ui: &mut Ui, status: &Status) -> Vec<Action> {
        let (l, all, mut act) = (look(ui.theme()), ui.max_rect(), Vec::new());
        let side = Rect::from_min_size(all.min, vec2(190.0, all.height()));
        ui.painter().rect_filled(side, 0.0, l.side);
        ui.scope_builder(UiBuilder::new().max_rect(side.shrink(14.0)), |ui| act.extend(self.side(ui, &l, status)));
        let main = Rect::from_min_max(pos2(side.right(), all.top()), all.max).shrink2(vec2(28.0, 22.0));
        ui.scope_builder(UiBuilder::new().max_rect(main), |ui| {
            // long lines are hard to read
            ui.set_max_width(main.width().min(760.0));
            let trouble = self.trouble.as_ref().or(status.trouble.as_ref());
            if let Some(t) = trouble {
                ui.label(RichText::new(t).color(l.red));
            }
            match self.page {
                Page::History => self.history(ui, &l, status, &mut act),
                Page::Words => self.words(ui, &l),
                Page::Languages => self.languages(ui, &l, status, &mut act),
                Page::Settings => self.settings(ui, &l, status, &mut act),
            }
        });
        act
    }

    fn side(&mut self, ui: &mut Ui, l: &Look, status: &Status) -> Option<Action> {
        let mut act = None;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            logo(ui.painter(), r);
            heading(ui, "sözle", 21.0);
        });
        ui.add_space(14.0);
        for (page, name) in [(Page::History, "History"), (Page::Words, "Words"), (Page::Languages, "Languages"), (Page::Settings, "Settings")] {
            let on = self.page == page;
            let text = if on { RichText::new(name).font(bold(14.5)).color(l.accent) } else { RichText::new(name) };
            let b = Button::new(text).fill(if on { l.card } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).min_size(vec2(ui.available_width(), 34.0)).selected(on).right_text("");
            let b = ui.add(b);
            b.widget_info(|| WidgetInfo::selected(egui::accesskit::Role::Tab, true, on, name));
            if b.clicked() && !on {
                act = self.open(page);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if let Some((done, of)) = status.download {
                ui.add(egui::ProgressBar::new(done as f32 / of.max(1) as f32).desired_height(6.0).fill(l.accent));
                dim(ui, format!("Downloading, {} of {}", mb(done), mb(of)));
            }
        });
        act
    }

    fn title(&mut self, ui: &mut Ui, name: &str, find: &str) {
        ui.horizontal(|ui| {
            heading(ui, name, 24.0);
            if !find.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(TextEdit::singleline(&mut self.find).hint_text(find).desired_width(190.0).margin(Margin::symmetric(10, 7)));
                });
            }
        });
    }

    fn history(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, "History", if self.history.is_empty() { "" } else { "Search" });
        let how = match self.settings.mode {
            Mode::Both => "Hold {} and speak, or tap it to start and stop. Esc cancels.",
            Mode::Hold => "Hold {} and speak. Esc cancels.",
            Mode::Tap => "Tap {} to start, and again to stop. Esc cancels.",
        };
        if let Some(why) = &status.shortcut {
            ui.label(RichText::new(why).color(l.red));
        } else {
            dim(ui, how.replace("{}", &self.settings.shortcut));
        }
        if let Some(a) = os::advice() {
            dim(ui, a);
        }
        ui.add_space(4.0);
        if self.history.is_empty() {
            ui.add_space(ui.available_height() * 0.25);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                logo(ui.painter(), r);
                ui.add_space(6.0);
                heading(ui, "Click into any text field and speak", 18.0);
                dim(ui, "What you say is typed there, and kept here. It never leaves this computer.");
            });
            return;
        }
        let find = self.find.to_lowercase();
        let found: Vec<usize> = (0..self.history.len()).filter(|i| find.is_empty() || self.history[*i].text.to_lowercase().contains(&find)).collect();
        let (mut delete, now) = (None, now());
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for i in found.iter().take(self.shown) {
                let e = &self.history[*i];
                card(ui, l, |ui| {
                    if e.text.is_empty() {
                        ui.label(RichText::new("Not written. The recording is kept: write it again.").color(l.dim).italics());
                    } else {
                        ui.add(egui::Label::new(&e.text).wrap().selectable(true));
                    }
                    ui.horizontal(|ui| {
                        let lang = LANGUAGES.iter().find(|x| x.0 == e.lang).map_or(String::new(), |x| format!(", {}", x.1));
                        dim(ui, ago(now.saturating_sub(e.id)) + &lang);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small(ui, "Delete") {
                                delete = Some(e.id);
                            }
                            if self.store.has_recording(e.id) && ui.add_enabled(!status.busy, Button::new(RichText::new("Write again").size(13.0)).frame_when_inactive(false)).clicked() {
                                act.push(Action::Retry(e.id));
                            }
                            if !e.text.is_empty() && small(ui, if self.copied == e.id { "Copied" } else { "Copy" }) {
                                ui.ctx().copy_text(e.text.clone());
                                self.copied = e.id;
                            }
                        });
                    });
                });
            }
            ui.horizontal(|ui| {
                if found.len() > self.shown && ui.button("Show more").clicked() {
                    self.shown += SHOWN;
                }
                if found.is_empty() {
                    dim(ui, "Nothing found");
                } else if self.clearing {
                    ui.label("Delete all texts and recordings?");
                    if ui.button(RichText::new("Delete all").color(l.red)).clicked() {
                        self.trouble = self.store.clear().err();
                        self.clearing = false;
                        self.history.clear();
                    }
                    if ui.button("Keep").clicked() {
                        self.clearing = false;
                    }
                } else if find.is_empty() && small(ui, "Delete all…") {
                    self.clearing = true;
                }
            });
        });
        if let Some(id) = delete {
            self.trouble = self.store.delete(id).err();
            self.refresh();
        }
    }

    fn words(&mut self, ui: &mut Ui, l: &Look) {
        self.title(ui, "Words", "");
        dim(ui, "Names and words that should be written your way. If one is always heard wrongly, add what is written instead, separated by commas.");
        ui.add_space(4.0);
        let mut add = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 66.0) / 2.0;
            let a = ui.add(TextEdit::singleline(&mut self.word).hint_text("Word or name").desired_width(width).margin(Margin::symmetric(10, 7)));
            let b = ui.add(TextEdit::singleline(&mut self.heard).hint_text("Heard as (optional)").desired_width(width).margin(Margin::symmetric(10, 7)));
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            add = primary(ui, "Add") || (enter && (a.lost_focus() || b.lost_focus()));
            if add {
                a.request_focus();
            }
        });
        if add {
            let heard: Vec<String> = self.heard.split(',').map(String::from).collect();
            self.trouble = self.store.add_word(&self.word, &heard).err();
            if self.trouble.is_none() {
                (self.word, self.heard) = Default::default();
            }
            self.refresh();
        }
        let mut remove = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for w in self.words.iter().rev() {
                card(ui, l, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(&w.text);
                        if !w.heard.is_empty() {
                            dim(ui, format!("instead of {}", w.heard.join(", ")));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small(ui, "Remove") {
                                remove = Some(w.text.clone());
                            }
                        });
                    });
                });
            }
        });
        if let Some(w) = remove {
            self.trouble = self.store.remove_word(&w).err();
            self.refresh();
        }
    }

    fn languages(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, "Languages", "Search");
        let left: u64 = self.store.missing().iter().map(|p| p.size).sum();
        if self.settings.langs.is_empty() {
            ui.label("Which languages do you speak? They are downloaded once, then everything works without internet.");
        } else if left == 0 {
            dim(ui, "Ready: sözle hears by itself which of these you speak.");
        } else if status.download.is_none() {
            ui.horizontal(|ui| {
                ui.label(format!("{} still to download.", mb(left)));
                if primary(ui, "Try again") {
                    act.push(Action::Save(self.settings.clone()));
                }
            });
        } else {
            dim(ui, "Downloading. You can close this window.");
        }
        ui.add_space(4.0);
        let find = self.find.to_lowercase();
        let chosen = |s: &Settings, code: &str| s.langs.iter().any(|x| x == code);
        let mut all: Vec<_> = LANGUAGES.iter().filter(|(c, e, n)| *c == find || e.to_lowercase().contains(&find) || n.to_lowercase().contains(&find)).collect();
        all.sort_by_key(|x| !self.first.iter().any(|f| f == x.0));
        let mut changed = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (code, english, native) in all {
                card(ui, l, |ui| {
                    ui.horizontal(|ui| {
                        // fonts for other alphabets are only loaded for languages in use
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let readable = ui.fonts_mut(|f| f.has_glyphs(&font, native));
                        ui.label(if readable { *native } else { *english });
                        if readable && native != english {
                            dim(ui, *english);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut on = chosen(&self.settings, code);
                            if switch(ui, &mut on, english) {
                                self.settings.langs.retain(|x| x != code);
                                if on {
                                    self.settings.langs.push(code.to_string());
                                }
                                changed = true;
                            }
                            if on && packs::recognizer(&self.store.dir, code).is_none() {
                                dim(ui, "not here yet");
                            }
                        });
                    });
                });
            }
        });
        if changed {
            act.push(Action::Save(self.settings.clone()));
        }
    }

    fn settings(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, "Settings", "");
        let mut s = self.settings.clone();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            row(ui, l, "Shortcut", status.shortcut.as_deref().unwrap_or("Works in every app"), |ui| {
                let text = if self.capturing { "Press the new keys…" } else { &s.shortcut };
                if ui.button(text).clicked() {
                    self.capturing = !self.capturing;
                    act.push(Action::Capture(self.capturing));
                }
            });
            row(ui, l, "How it listens", "", |ui| {
                choice(ui, &mut s.mode, &[(Mode::Both, "Hold or tap"), (Mode::Hold, "Hold"), (Mode::Tap, "Tap")]);
            });
            row(ui, l, "Microphone", "", |ui| {
                let name = if s.mic.is_empty() { "System default" } else { &s.mic }.to_string();
                egui::ComboBox::from_id_salt("mic").selected_text(name).width(260.0).truncate().show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.mic, String::new(), "System default");
                    for m in &self.mics {
                        ui.selectable_value(&mut s.mic, m.clone(), m);
                    }
                });
            });
            row(ui, l, "Show words while I speak", "Off: a little less work for the computer", |ui| {
                switch(ui, &mut s.live, "Show words while I speak");
            });
            row(ui, l, "Sounds", "Two soft notes when it starts and stops", |ui| {
                switch(ui, &mut s.sounds, "Sounds");
            });
            row(ui, l, "Start with the computer", "", |ui| {
                if switch(ui, &mut self.autostart, "Start with the computer") {
                    self.trouble = os::set_autostart(self.autostart).err();
                    self.autostart = os::autostart();
                }
            });
            row(ui, l, "Look", "", |ui| {
                choice(ui, &mut s.theme, &[(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")]);
            });
            row(ui, l, "Keep the history", "", |ui| {
                choice(ui, &mut s.keep_days, &[(0, "Always"), (30, "30 days"), (7, "7 days")]);
            });
            row(ui, l, "Keep recordings", "To write one again if it went wrong", |ui| {
                choice(ui, &mut s.recordings, &[(10, "Last 10"), (50, "Last 50"), (0, "None")]);
            });
            ui.add_space(4.0);
            dim(ui, format!("sözle {}. Speech recognition by TinyASR (Telegram), on this computer only.", env!("CARGO_PKG_VERSION")));
        });
        if self.capturing
            && let Some(keys) = ui.input(pressed)
        {
            self.capturing = false;
            s.shortcut = keys.unwrap_or(s.shortcut);
            act.push(Action::Capture(false));
        }
        if s != self.settings {
            self.settings = s.clone();
            act.push(Action::Save(s));
        }
    }
}

/// The keys pressed now, written like "Ctrl+Space". Some(None): Esc, or nothing that could be a shortcut.
fn pressed(i: &egui::InputState) -> Option<Option<String>> {
    i.events.iter().find_map(|e| match e {
        egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
            if *key == egui::Key::Escape {
                return Some(None);
            }
            let mut keys = String::new();
            for (on, name) in [(m.ctrl, "Ctrl+"), (m.mac_cmd, "Cmd+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
                keys += if on { name } else { "" };
            }
            keys += key.name();
            // a letter alone could never be typed again
            let alone = !(m.ctrl || m.mac_cmd || m.alt) && !(key.name().len() > 1 && key.name().starts_with('F'));
            (!alone && keys.parse::<global_hotkey::hotkey::HotKey>().is_ok()).then_some(Some(keys))
        }
        _ => None,
    })
}

fn card<R>(ui: &mut Ui, l: &Look, add: impl FnOnce(&mut Ui) -> R) {
    egui::Frame::NONE.fill(l.card).stroke(Stroke::new(1.0, l.line)).corner_radius(10).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
}

fn row(ui: &mut Ui, l: &Look, name: &str, more: &str, control: impl FnOnce(&mut Ui)) {
    card(ui, l, |ui| {
        ui.horizontal(|ui| {
            if more.is_empty() {
                ui.label(name);
            } else {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(name);
                    dim(ui, more);
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), control);
        });
    });
}

fn small(ui: &mut Ui, text: &str) -> bool {
    ui.add(Button::new(RichText::new(text).size(13.0)).frame_when_inactive(false)).clicked()
}

fn mb(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

pub fn ago(ms: u64) -> String {
    let m = ms / 60_000;
    let (n, unit) = match m {
        0 => return "Now".into(),
        1..60 => (m, "minute"),
        60..1440 => (m / 60, "hour"),
        _ => (m / 1440, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}
