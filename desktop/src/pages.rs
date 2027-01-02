//! The main window: history, words, languages and settings.

use crate::look::{Look, bold, choice, dim, heading, logo, look, primary, ring, switch};
use crate::{mic, os, update};
use egui::{Align, Align2, Button, Color32, FontId, Layout, Margin, Painter, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use sozle_core::packs::{self, LANGUAGES};
use sozle_core::store::now;
use sozle_core::tr::{self, fill, t};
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
    /// Look for a new version.
    Look,
    Update,
    Retry(u64),
}

/// What the app tells the pages.
#[derive(Default)]
pub struct Status {
    pub busy: bool,
    /// The entry being written again.
    pub writing: Option<u64>,
    pub download: Option<(u64, u64)>,
    pub trouble: Option<String>,
    /// The shortcut does not work: why.
    pub shortcut: Option<String>,
    pub update: update::State,
}

/// Entries on the page at first, and with every "Show more".
const SHOWN: usize = 100;

pub struct Pages {
    store: Store,
    pub page: Page,
    settings: Settings,
    /// The languages shown on top: those in use, also when just turned off, so that none jumps away from under the mouse. At first, the system's.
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
    /// The entry asked about: delete it?
    deleting: Option<u64>,
    capturing: bool,
    /// The entry just copied, and until when to say so.
    copied: (u64, f64),
    /// Somewhere safe to speak into for the first time: there while the history was empty when the page opened.
    practice: Option<String>,
    /// Is there a language to dictate in?
    ready: bool,
    /// What choosing a language would download, in the order of [`LANGUAGES`].
    sizes: Vec<u64>,
    /// The word being changed.
    editing: Option<String>,
    word_missing: bool,
    trouble: Option<String>,
}

impl Pages {
    pub fn new(store: Store, page: Option<Page>) -> Pages {
        let page = page.unwrap_or(if store.settings().langs.is_empty() { Page::Languages } else { Page::History });
        let mut p = Pages {
            page,
            settings: Settings::default(),
            first: first(&store.settings()),
            history: vec![],
            words: vec![],
            mics: vec![],
            autostart: false,
            find: String::new(),
            word: String::new(),
            heard: String::new(),
            shown: SHOWN,
            clearing: false,
            deleting: None,
            capturing: false,
            copied: (0, 0.0),
            practice: None,
            ready: false,
            sizes: vec![],
            editing: None,
            word_missing: false,
            trouble: None,
            store,
        };
        p.refresh();
        p.practice = p.history.is_empty().then(String::new);
        p
    }

    /// Reads everything again: the command line or a dictation may have changed it.
    pub fn refresh(&mut self) {
        self.settings = self.store.settings();
        self.words = self.store.words();
        self.ready = self.store.ready();
        match self.store.history() {
            Ok(mut h) => {
                h.reverse();
                self.history = h;
            }
            Err(e) => self.trouble = Some(e),
        }
        if self.page == Page::Languages {
            let size = |code: &str| packs::missing(&self.store.dir, &[code.into()]).iter().map(|p| p.size).sum();
            self.sizes = LANGUAGES.iter().map(|(code, ..)| size(code)).collect();
        }
        if self.page == Page::Settings {
            self.mics = mic::names();
            self.autostart = os::autostart();
        }
    }

    fn open(&mut self, page: Page) -> Option<Action> {
        self.page = page;
        self.find.clear();
        (self.trouble, self.clearing, self.deleting, self.editing, self.shown) = (None, false, None, None, SHOWN);
        (self.word, self.heard, self.word_missing) = Default::default();
        self.refresh();
        self.practice = self.history.is_empty().then(String::new);
        self.first = first(&self.settings);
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
            if let Some(why) = trouble {
                ui.label(RichText::new(why).color(l.red));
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
        ui.add_space(20.0);
        for (page, name) in [(Page::History, t("History")), (Page::Words, t("Words")), (Page::Languages, t("Languages")), (Page::Settings, t("Settings"))] {
            let on = self.page == page;
            let ink = if on { l.on_accent } else { l.text };
            let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 41.0), Sense::click());
            ui.painter().rect_filled(r, 10.0, if on { l.accent } else if b.hovered() { l.card } else { Color32::TRANSPARENT });
            ring(ui, &b, 10);
            icon(ui.painter(), r.left_center() + vec2(21.0, 0.0), page, Stroke::new(1.6, ink));
            let font = if on { bold(15.0) } else { FontId::proportional(15.0) };
            ui.painter().text(r.left_center() + vec2(40.0, 0.0), Align2::LEFT_CENTER, name, font, ink);
            b.widget_info(|| WidgetInfo::selected(egui::accesskit::Role::Tab, true, on, name));
            if b.clicked() && !on {
                act = self.open(page);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if self.ready && status.shortcut.is_none() {
                // drawn like a key, so that nobody takes it for "the microphone is on"
                egui::Frame::NONE.stroke(Stroke::new(1.0, l.dim)).corner_radius(5).inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                    ui.label(RichText::new(&self.settings.shortcut).font(bold(13.0)));
                });
                dim(ui, t("Shortcut"));
            }
            if let (Some(r), None) = (&status.update.new, status.update.getting)
                && primary(ui, &fill(t("Update to {}"), &[&r.version]))
            {
                act = Some(Action::Update);
            }
            if let Some((done, of)) = status.download.or(status.update.getting) {
                ui.add(egui::ProgressBar::new(done as f32 / of.max(1) as f32).desired_height(6.0).fill(l.accent));
                dim(ui, fill(t("Downloading, {} of {}"), &[&mb(done), &mb(of)]));
            }
        });
        act
    }

    fn title(&mut self, ui: &mut Ui, name: &str, find: &str) {
        ui.horizontal(|ui| {
            heading(ui, name, 27.0);
            if !find.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(TextEdit::singleline(&mut self.find).hint_text(find).desired_width(190.0).margin(Margin::symmetric(10, 7)));
                });
            }
        });
    }

    /// What to press, or why that does not work.
    fn how(&self, ui: &mut Ui, l: &Look, status: &Status) {
        let how = match self.settings.mode {
            Mode::Both => t("Click into any text field, hold {} and speak. Or tap it to start and stop. Esc cancels."),
            Mode::Hold => t("Click into any text field, hold {} and speak. Esc cancels."),
            Mode::Tap => t("Click into any text field, tap {} to start, and again to stop. Esc cancels."),
        };
        if let Some(why) = &status.shortcut {
            ui.label(RichText::new(why).color(l.red));
        } else {
            dim(ui, fill(how, &[&self.settings.shortcut]));
        }
        if let Some(a) = os::advice() {
            dim(ui, a);
        }
    }

    /// Says that a search has no result.
    fn nothing(&mut self, ui: &mut Ui, what: &str) {
        ui.horizontal(|ui| {
            dim(ui, what);
            if small(ui, t("Clear search")) {
                self.find.clear();
            }
        });
    }

    fn history(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, t("History"), if self.history.is_empty() { "" } else { t("Search") });
        if !self.ready {
            ui.horizontal_wrapped(|ui| {
                ui.label(if status.download.is_some() { t("Your language is being downloaded.") } else { t("Choose a language first, then you can speak.") });
                if primary(ui, if status.download.is_some() { t("Show") } else { t("Choose a language") }) {
                    act.extend(self.open(Page::Languages));
                }
            });
        } else {
            // later the key at the side is enough
            if self.practice.is_some() || status.shortcut.is_some() || os::advice().is_some() {
                self.how(ui, l, status);
            }
            if let Some(text) = &mut self.practice {
                ui.add(TextEdit::multiline(text).hint_text(t("Try it here: click, and speak a sentence")).desired_rows(2).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)));
            }
        }
        ui.add_space(4.0);
        if !self.history.is_empty() {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if small(ui, t("Change")) {
                        act.extend(self.open(Page::Settings));
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add_space(6.0); // level with the button's text
                        dim(ui, kept(&self.settings));
                    });
                });
            });
        }
        if self.history.is_empty() {
            ui.add_space(ui.available_height() * 0.2);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                logo(ui.painter(), r);
                ui.add_space(6.0);
                heading(ui, t("What you say is typed where you write"), 18.0);
                dim(ui, kept(&self.settings));
                if small(ui, t("Change")) {
                    act.extend(self.open(Page::Settings));
                }
            });
            return;
        }
        let find = self.find.trim().to_lowercase();
        let found: Vec<usize> = (0..self.history.len()).filter(|i| find.is_empty() || self.history[*i].text.to_lowercase().contains(&find)).collect();
        let (mut delete, now, time) = (None, now(), ui.input(|i| i.time));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for i in found.iter().take(self.shown) {
                let e = &self.history[*i];
                let row = |ui: &mut Ui| {
                    if e.text.is_empty() {
                        ui.label(RichText::new(t("Not written yet. The recording is kept.")).font(bold(15.0)).color(l.accent));
                    } else {
                        ui.add(egui::Label::new(RichText::new(&e.text).size(16.0)).wrap().selectable(true));
                    }
                    ui.horizontal(|ui| {
                        let lang = LANGUAGES.iter().find(|x| x.0 == e.lang).map_or(String::new(), |x| format!(", {}", t(x.1)));
                        // the question needs the room
                        if self.deleting != Some(e.id) {
                            dim(ui, ago(now.saturating_sub(e.id)) + &lang);
                        }
                        let sound = self.store.has_recording(e.id);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if status.writing == Some(e.id) {
                                dim(ui, t("Writing…"));
                                return;
                            }
                            if self.deleting == Some(e.id) {
                                if ui.button(t("Keep")).clicked() {
                                    self.deleting = None;
                                }
                                if ui.button(RichText::new(t("Delete")).color(l.red)).clicked() {
                                    delete = Some(e.id);
                                }
                                ui.label(if sound { t("Delete the text and its recording?") } else { t("Delete this text?") });
                                return;
                            }
                            let menu = ui.menu_button(RichText::new("•••").color(l.dim), |ui| {
                                if sound && !e.text.is_empty() && ui.add_enabled(!status.busy, Button::new(t("Write again"))).clicked() {
                                    act.push(Action::Retry(e.id));
                                }
                                if ui.button(t("Delete…")).clicked() {
                                    self.deleting = Some(e.id);
                                }
                            });
                            menu.response.widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Button, true, t("More")));
                            menu.response.on_hover_text(t("More"));
                            if e.text.is_empty() {
                                if sound && ui.add_enabled_ui(!status.busy, |ui| primary(ui, t("Try again"))).inner {
                                    act.push(Action::Retry(e.id));
                                }
                                return;
                            }
                            let copied = self.copied.0 == e.id && time < self.copied.1;
                            let name = RichText::new(if copied { t("Copied") } else { t("Copy") }).font(bold(14.0)).color(l.accent);
                            if ui.add(Button::new(name).frame_when_inactive(false)).clicked() {
                                self.trouble = os::copy(&e.text).err();
                                if self.trouble.is_none() {
                                    self.copied = (e.id, time + 2.0);
                                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
                                }
                            }
                        });
                    });
                };
                // only what needs the user stands out
                if e.text.is_empty() {
                    framed(ui, l.back.lerp_to_gamma(l.accent, 0.085), row);
                } else {
                    card(ui, l, row);
                }
            }
            ui.horizontal_wrapped(|ui| {
                if found.len() > self.shown && ui.button(t("Show more")).clicked() {
                    self.shown += SHOWN;
                }
                if found.is_empty() {
                    self.nothing(ui, t("Nothing found"));
                } else if self.clearing {
                    ui.label(t("Delete all texts and recordings?"));
                    if ui.button(RichText::new(t("Delete all")).color(l.red)).clicked() {
                        self.trouble = self.store.clear().err();
                        self.clearing = false;
                        self.refresh(); // shows what could not be deleted
                    }
                    if ui.button(t("Keep")).clicked() {
                        self.clearing = false;
                    }
                } else if find.is_empty() && small(ui, t("Delete all…")) {
                    self.clearing = true;
                }
            });
        });
        if let Some(id) = delete {
            self.trouble = self.store.delete(id).err();
            self.deleting = None;
            self.refresh();
        }
    }

    fn words(&mut self, ui: &mut Ui, l: &Look) {
        self.title(ui, t("Words"), "");
        dim(ui, t("Names and words that should be written your way. A word alone is a hint how to spell it; with what is heard, it replaces that."));
        ui.add_space(4.0);
        let mut add = false;
        card(ui, l, |ui| {
            let width = (ui.available_width() - 8.0) / 2.0;
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut first = None;
            ui.horizontal(|ui| {
                for (name, hint, text) in [(t("Write this"), "sözle", &mut self.word), (t("When you hear (optional)"), "sozle, sersle", &mut self.heard)] {
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let label = ui.label(name);
                        let b = ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(Margin::symmetric(10, 7))).labelled_by(label.id);
                        add |= enter && b.lost_focus();
                        first.get_or_insert(b);
                    });
                }
            });
            ui.horizontal_wrapped(|ui| {
                add |= primary(ui, if self.editing.is_some() { t("Save") } else { t("Add") });
                if self.editing.is_some() && ui.button(t("Cancel")).clicked() {
                    self.editing = None;
                    (self.word, self.heard) = Default::default();
                }
                let (word, heard) = (self.word.trim(), parts(&self.heard));
                // a heard form means one word only, so it would move
                let moves = heard.iter().find_map(|h| Some((h, self.words.iter().find(|w| Some(&w.text) != self.editing.as_ref() && w.text != word && w.heard.iter().any(|x| x.to_lowercase() == h.to_lowercase()))?)));
                if let Some((h, w)) = moves {
                    dim(ui, fill(t("“{}” is written “{}” now. This changes it."), &[h, &w.text]));
                } else if !word.is_empty() && !heard.is_empty() {
                    dim(ui, format!("{} → {word}", heard.join(" / ")));
                }
                if self.word_missing {
                    ui.label(RichText::new(t("Write the word as it should look")).color(l.red));
                }
            });
            if add && let Some(b) = first {
                b.request_focus();
            }
        });
        if add {
            self.word_missing = self.word.trim().is_empty();
        }
        if add && !self.word_missing {
            self.trouble = self.store.set_word(self.editing.as_deref(), &self.word, &parts(&self.heard)).err();
            if self.trouble.is_none() {
                self.editing = None;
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
                            dim(ui, fill(t("when you hear {}"), &[&w.heard.join(", ")]));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small(ui, t("Remove")) {
                                remove = Some(w.text.clone());
                            }
                            if small(ui, t("Edit")) {
                                (self.word, self.heard, self.word_missing) = (w.text.clone(), w.heard.join(", "), false);
                                self.editing = Some(w.text.clone());
                            }
                        });
                    });
                });
            }
        });
        if let Some(w) = remove {
            self.trouble = self.store.remove_word(&w).err();
            self.editing = self.editing.take().filter(|e| *e != w);
            self.refresh();
        }
    }

    fn languages(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, t("Languages"), t("Search"));
        let left: u64 = self.store.missing().iter().map(|p| p.size).sum();
        if self.settings.langs.is_empty() {
            ui.label(t("Which languages do you speak? They are downloaded once, then everything works without internet."));
        } else if left == 0 {
            dim(ui, t("Ready: sözle hears by itself which of these you speak. Turning one off also removes its files."));
            self.how(ui, l, status);
            if self.history.is_empty() && primary(ui, t("Try it")) {
                act.extend(self.open(Page::History));
                return;
            }
        } else if status.download.is_none() {
            ui.horizontal(|ui| {
                ui.label(fill(t("{} still to download."), &[&mb(left)]));
                if primary(ui, t("Try again")) {
                    act.push(Action::Save(self.settings.clone()));
                }
            });
        }
        if let Some((done, of)) = status.download {
            dim(ui, fill(t("Downloading, {} of {}. You can close this window."), &[&mb(done), &mb(of)]));
        }
        ui.add_space(4.0);
        let find = self.find.trim().to_lowercase();
        let chosen = |s: &Settings, code: &str| s.langs.iter().any(|x| x == code);
        let all: Vec<_> = LANGUAGES.iter().zip(&self.sizes).filter(|((c, e, n), _)| *c == find || e.to_lowercase().contains(&find) || t(e).to_lowercase().contains(&find) || n.to_lowercase().contains(&find)).collect();
        let mut changed = false;
        if all.is_empty() {
            return self.nothing(ui, t("No language found"));
        }
        let (top, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|(x, _)| self.first.iter().any(|f| f == x.0));
        // those in use stay in sight however far the others are scrolled
        let above = ScrollArea::vertical().id_salt("top").auto_shrink([false, true]).max_height(ui.available_height() / 2.0);
        let wide = ui.available_width() - ui.spacing().scroll.allocated_width(); // the switches stand in one line
        for (area, part) in [(above, top), (ScrollArea::vertical().auto_shrink(false), rest)] {
            area.show(ui, |ui| {
                ui.set_max_width(wide);
                for ((code, english, native), size) in part {
                    card(ui, l, |ui| {
                        ui.horizontal(|ui| {
                            // fonts for other alphabets are only loaded for languages in use
                            let font = egui::TextStyle::Body.resolve(ui.style());
                            let readable = ui.fonts_mut(|f| f.has_glyphs(&font, native));
                            let name = t(english);
                            ui.label(if readable { native } else { name });
                            if readable && *native != name {
                                dim(ui, name);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut on = chosen(&self.settings, code);
                                if switch(ui, &mut on, name) {
                                    self.settings.langs.retain(|x| x != code);
                                    if on {
                                        self.settings.langs.push(code.to_string());
                                        if !self.first.iter().any(|x| x == code) {
                                            self.first.push(code.to_string());
                                        }
                                    }
                                    changed = true;
                                }
                                if !on && *size > 0 {
                                    dim(ui, mb(*size));
                                } else if on && packs::recognizer(&self.store.dir, code).is_none() {
                                    dim(ui, if status.download.is_some() { t("downloading") } else { t("not downloaded") });
                                }
                            });
                        });
                    });
                }
            });
        }
        if changed {
            act.push(Action::Save(self.settings.clone()));
        }
    }

    fn settings(&mut self, ui: &mut Ui, l: &Look, status: &Status, act: &mut Vec<Action>) {
        self.title(ui, t("Settings"), "");
        let mut s = self.settings.clone();
        if self.capturing {
            let keys = ui.input_mut(|i| {
                let keys = pressed(&i.events);
                // or Space would press the button that waits for the keys
                i.events.retain(|e| !matches!(e, egui::Event::Key { .. }));
                keys
            });
            if let Some(keys) = keys {
                self.capturing = false;
                s.shortcut = keys.unwrap_or(s.shortcut);
                act.push(Action::Capture(false));
            }
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            group(ui, t("Dictation"));
            row(ui, l, t("Shortcut"), status.shortcut.as_deref().unwrap_or(t("Works in every app")), |ui| {
                let text = if self.capturing { t("Press the new keys…") } else { &s.shortcut };
                if ui.button(text).clicked() {
                    self.capturing = !self.capturing;
                    act.push(Action::Capture(self.capturing));
                }
            });
            row(ui, l, t("How it listens"), "", |ui| {
                choice(ui, &mut s.mode, &[(Mode::Both, t("Hold or tap")), (Mode::Hold, t("Hold")), (Mode::Tap, t("Tap"))]);
            });
            row(ui, l, t("Microphone"), "", |ui| {
                let name = if s.mic.is_empty() { t("System default") } else { &s.mic }.to_string();
                egui::ComboBox::from_id_salt("mic").selected_text(name).width(260.0).truncate().show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.mic, String::new(), t("System default"));
                    for m in &self.mics {
                        ui.selectable_value(&mut s.mic, m.clone(), m);
                    }
                });
            });
            row(ui, l, t("Show words while I speak"), t("Off: a little less work for the computer"), |ui| {
                switch(ui, &mut s.live, t("Show words while I speak"));
            });
            row(ui, l, t("Sounds"), t("Two soft notes when it starts and stops"), |ui| {
                switch(ui, &mut s.sounds, t("Sounds"));
            });
            row(ui, l, t("Start with the computer"), "", |ui| {
                if switch(ui, &mut self.autostart, t("Start with the computer")) {
                    self.trouble = os::set_autostart(self.autostart).err();
                    self.autostart = os::autostart();
                }
            });
            group(ui, t("Privacy"));
            dim(ui, kept(&s));
            row(ui, l, t("Keep the history"), t("Older texts and their recordings are deleted"), |ui| {
                choice(ui, &mut s.keep_days, &[(0, t("Always")), (30, t("30 days")), (7, t("7 days"))]);
            });
            row(ui, l, t("Keep recordings"), t("To write one again if it went wrong"), |ui| {
                choice(ui, &mut s.recordings, &[(10, t("Last 10")), (50, t("Last 50")), (0, t("None"))]);
            });
            group(ui, t("Appearance"));
            row(ui, l, t("App language"), "", |ui| {
                let mut lang = tr::LANGUAGES.iter().map(|x| x.0).find(|x| *x == s.app_lang).unwrap_or("");
                let names = [[("", t("System"))].as_slice(), &tr::LANGUAGES].concat();
                let now = names.iter().find(|x| x.0 == lang).map_or("", |x| x.1);
                egui::ComboBox::from_id_salt("lang").selected_text(now).width(160.0).show_ui(ui, |ui| {
                    for (code, name) in names {
                        ui.selectable_value(&mut lang, code, name);
                    }
                });
                s.app_lang = lang.into();
            });
            row(ui, l, t("Look"), "", |ui| {
                choice(ui, &mut s.theme, &[(Theme::System, t("System")), (Theme::Light, t("Light")), (Theme::Dark, t("Dark"))]);
            });
            group(ui, t("Updates"));
            row(ui, l, t("Look for new versions"), t("Asks GitHub once a day"), |ui| {
                switch(ui, &mut s.updates, t("Look for new versions"));
            });
            let u = &status.update;
            let says = match (&u.says, u.getting, &u.new) {
                _ if u.looking => t("Looking…").into(),
                (Some(why), ..) => why.clone(),
                (_, Some((done, of)), _) => fill(t("Downloading, {} of {}"), &[&mb(done), &mb(of)]),
                (_, _, Some(r)) if r.installs() => t("sözle starts again by itself afterwards").into(),
                (_, _, Some(_)) => t("Opens the download page").into(),
                _ => String::new(),
            };
            row(ui, l, &fill(t("Version {}"), &[&env!("CARGO_PKG_VERSION")]), &says, |ui| {
                if let Some(r) = &u.new {
                    if u.getting.is_none() && primary(ui, &fill(t("Update to {}"), &[&r.version])) {
                        act.push(Action::Update);
                    }
                } else if !u.looking && ui.button(t("Look now")).clicked() {
                    act.push(Action::Look);
                }
            });
            ui.add_space(4.0);
            dim(ui, t("Speech recognition by TinyASR (Telegram), on this computer only."));
        });
        if s != self.settings {
            self.settings = s.clone();
            act.push(Action::Save(s));
        }
    }
}

/// The keys pressed now, written like "Ctrl+Space". Some(None): Esc, or nothing that could be a shortcut.
fn pressed(events: &[egui::Event]) -> Option<Option<String>> {
    events.iter().find_map(|e| match e {
        egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
            if *key == egui::Key::Escape {
                return Some(None);
            }
            // Ctrl itself also comes as a key, and would be taken before the next one
            use egui::Key::*;
            if matches!(key, ControlLeft | ControlRight | AltLeft | AltRight | ShiftLeft | ShiftRight | SuperLeft | SuperRight) {
                return None;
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

/// The languages to show on top.
fn first(s: &Settings) -> Vec<String> {
    if !s.langs.is_empty() {
        return s.langs.clone();
    }
    os::languages().iter().filter_map(|l| l.split(['-', '_', '.']).next()).map(Into::into).collect()
}

fn icon(p: &Painter, c: Pos2, page: Page, pen: Stroke) {
    let line = |from: [f32; 2], to: [f32; 2]| _ = p.line_segment([c + from.into(), c + to.into()], pen);
    match page {
        Page::History => {
            p.circle_stroke(c, 7.5, pen);
            line([0.0, -4.5], [0.0, 0.0]);
            line([0.0, 0.0], [3.8, 2.3]);
        }
        Page::Words => {
            for x in [-8.0, 0.0] {
                p.rect_stroke(Rect::from_min_size(c + vec2(x, -6.5), vec2(8.0, 13.0)), 1.0, pen, StrokeKind::Middle);
            }
        }
        Page::Languages => {
            p.circle_stroke(c, 8.0, pen);
            line([-8.0, 0.0], [8.0, 0.0]);
            p.add(egui::epaint::EllipseShape::stroke(c, vec2(3.4, 8.0), pen));
        }
        Page::Settings => {
            for (x, y) in [(-3.0, -5.0), (3.0, 0.0), (-2.0, 5.0)] {
                line([-8.0, y], [x - 2.0, y]);
                line([x + 2.0, y], [8.0, y]);
                p.circle_stroke(c + vec2(x, y), 1.85, pen);
            }
        }
    }
}

fn framed(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) -> Rect {
    let frame = egui::Frame::NONE.fill(fill).corner_radius(11).inner_margin(Margin::symmetric(12, 10));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).response.rect
}

/// One thing in a list, with a line below.
fn card(ui: &mut Ui, l: &Look, add: impl FnOnce(&mut Ui)) {
    let r = framed(ui, Color32::TRANSPARENT, add);
    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, l.line));
}

fn row(ui: &mut Ui, l: &Look, name: &str, more: &str, control: impl FnOnce(&mut Ui)) {
    card(ui, l, |ui| {
        let narrow = ui.available_width() < 590.0; // then the longest explanation has no room beside its control
        ui.horizontal(|ui| {
            if more.is_empty() || narrow {
                ui.label(name);
            } else {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(name);
                    dim(ui, more);
                });
            }
            if narrow {
                ui.spacing_mut().button_padding.x = 8.0;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), control);
        });
        if narrow && !more.is_empty() {
            dim(ui, more);
        }
    });
}

fn group(ui: &mut Ui, name: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(name).font(bold(16.0)).color(look(ui.theme()).accent));
}

/// What stays on the computer, in words.
fn kept(s: &Settings) -> String {
    let texts = if s.keep_days == 0 { t("Texts stay until you delete them.").into() } else { fill(t("Texts stay for {} days."), &[&s.keep_days]) };
    let sound = if s.recordings == 0 { t("Recordings are not kept.").into() } else { fill(t("The last {} recordings are kept too."), &[&s.recordings]) };
    format!("{} {texts} {sound}", t("Only on this computer."))
}

fn parts(heard: &str) -> Vec<String> {
    heard.split(',').map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).collect()
}

fn small(ui: &mut Ui, text: &str) -> bool {
    ui.add(Button::new(RichText::new(text).size(13.0)).frame_when_inactive(false)).clicked()
}

fn mb(bytes: u64) -> String {
    fill(t("{} MB"), &[&bytes.div_ceil(1_000_000)])
}

pub fn ago(ms: u64) -> String {
    let m = ms / 60_000;
    let (n, one, more) = match m {
        0 => return t("Now").into(),
        1..60 => (m, t("1 minute ago"), t("{} minutes ago")),
        60..1440 => (m / 60, t("1 hour ago"), t("{} hours ago")),
        _ => (m / 1440, t("1 day ago"), t("{} days ago")),
    };
    if n == 1 { one.into() } else { fill(more, &[&n]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }
    }

    fn keys(events: Vec<Event>) -> Option<Option<String>> {
        pressed(&events)
    }

    #[test]
    fn a_shortcut_waits_for_the_key_after_ctrl() {
        for (key, m) in [(Key::ControlLeft, Modifiers::CTRL), (Key::ControlRight, Modifiers::CTRL), (Key::AltLeft, Modifiers::ALT), (Key::ShiftLeft, Modifiers::SHIFT), (Key::ShiftLeft, Modifiers::CTRL | Modifiers::SHIFT)] {
            assert_eq!(keys(vec![press(key, m)]), None, "{key:?}");
        }
        assert_eq!(keys(vec![press(Key::ControlLeft, Modifiers::CTRL), press(Key::Space, Modifiers::CTRL)]), Some(Some("Ctrl+Space".into())));
        assert_eq!(keys(vec![press(Key::F9, Modifiers::NONE)]), Some(Some("F9".into())));
        assert_eq!(keys(vec![press(Key::A, Modifiers::NONE)]), None);
        assert_eq!(keys(vec![press(Key::Escape, Modifiers::NONE)]), Some(None));
    }

    #[test]
    fn space_does_not_press_the_button_that_waits_for_the_keys() {
        // a computer without fonts cannot draw the page
        let Ok(fonts) = crate::gui::fonts(&[]) else { return };
        let dir = std::env::temp_dir().join(format!("sozle-pages-{}", std::process::id()));
        let mut p = Pages::new(Store::open(&dir).unwrap(), Some(Page::Settings));
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let frame = |p: &mut Pages, events| {
            let input = egui::RawInput { focused: true, events, ..Default::default() };
            ctx.run_ui(input, |ui| _ = p.ui(ui, &Status::default())).textures_delta.clear();
        };
        // the first button after the pages at the left
        for _ in 0..20 {
            frame(&mut p, vec![press(Key::Tab, Modifiers::NONE)]);
            frame(&mut p, vec![press(Key::Enter, Modifiers::NONE)]);
            if p.capturing {
                break;
            }
            p.open(Page::Settings);
        }
        assert!(p.capturing);
        frame(&mut p, vec![press(Key::ControlLeft, Modifiers::CTRL)]);
        assert!(p.capturing);
        frame(&mut p, vec![press(Key::Space, Modifiers::CTRL)]);
        assert!(!p.capturing);
        assert_eq!(p.settings.shortcut, "Ctrl+Space");
        let _ = std::fs::remove_dir_all(dir);
    }
}
