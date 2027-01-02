#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
//! sözle: speak instead of typing, in any app. This file is the main thread: it decides, the other modules do.

mod cli;
mod dictation;
mod download;
mod gui;
mod instance;
mod logo;
mod look;
mod mic;
mod os;
mod pages;
mod pill;
mod raster;
mod trigger;
mod update;

use dictation::{Done, Job};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use gui::Gui;
use instance::Command;
use pages::{Action, Page, Pages, Status};
use pill::{Pill, Says};
use sozle_core::tr::{self, fill, t};
use sozle_core::{Mode, Settings, Store, Theme, packs};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use trigger::{Act, Trigger};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{WindowAttributes, WindowId};

pub enum Event {
    Key(GlobalHotKeyEvent),
    Command(Command),
    Level(f32),
    Live(String),
    Thinking,
    Done(Done),
    Downloading { done: u64, of: u64 },
    Downloaded(Result<(), String>),
    /// Is there a new version?
    Looked(Result<Option<update::Release>, String>),
    Update,
    Updating(u64, u64),
    /// The new version is in place: start it from here.
    Updated(Result<PathBuf, String>),
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Event {
    fn from(e: accesskit_winit::Event) -> Self {
        Event::Access(e)
    }
}

enum State {
    Idle,
    Listening(Sender<mic::End>),
    Thinking,
}

struct App {
    store: Store,
    settings: Settings,
    proxy: EventLoopProxy<Event>,
    jobs: Sender<Job>,
    state: State,
    trigger: Trigger,
    keys: Option<GlobalHotKeyManager>,
    shortcut: Option<HotKey>,
    tray: Option<TrayIcon>,
    window: Option<(Gui, Pages)>,
    pill: Option<(Gui, Pill)>,
    status: Status,
    /// To do once everything is up.
    first: Option<Command>,
    /// The new version to start when no dictation runs.
    restart: Option<PathBuf>,
}

const ESC: HotKey = HotKey { mods: global_hotkey::hotkey::Modifiers::empty(), key: global_hotkey::hotkey::Code::Escape, id: 0, repeat: false };

impl App {
    fn sender(&self) -> impl Fn(Event) + Clone + Send + 'static {
        let p = self.proxy.clone();
        move |e| drop(p.send_event(e))
    }

    /// Takes the shortcut, or says why not.
    fn bind(&mut self) {
        self.unbind();
        let name = &self.settings.shortcut;
        self.status.shortcut = match (&self.keys, name.parse::<HotKey>()) {
            (None, _) => Some(t("This desktop does not allow shortcuts").into()),
            (_, Err(_)) => Some(fill(t("{} cannot be a shortcut"), &[name])),
            (Some(k), Ok(key)) => match k.register(key) {
                Ok(()) => {
                    self.shortcut = Some(key);
                    None
                }
                Err(_) => Some(fill(t("{} is used by another app. Choose another shortcut in Settings"), &[name])),
            },
        };
    }

    fn unbind(&mut self) {
        if let (Some(k), Some(key)) = (&self.keys, self.shortcut.take()) {
            let _ = k.unregister(key);
        }
    }

    fn save(&mut self, s: Settings) {
        let old = std::mem::replace(&mut self.settings, s);
        self.status.trouble = self.store.save_settings(&self.settings).err();
        let other = old.app_lang != self.settings.app_lang;
        if other {
            speak(&self.settings);
            self.tray_menu();
        }
        if other || old.shortcut != self.settings.shortcut {
            self.bind(); // says what is wrong in the new language
        }
        if old.keep_days != self.settings.keep_days || old.recordings != self.settings.recordings {
            self.status.trouble = self.store.tidy(&self.settings).err();
        }
        if (other || old.langs != self.settings.langs)
            && let Some((g, _)) = &self.window
        {
            g.set_fonts(&self.settings.langs);
        }
        packs::remove_unused(&self.store.dir, &self.settings.langs);
        if !self.store.missing().is_empty() {
            self.status.trouble = None;
            download::start(&self.store, self.sender());
        }
    }

    fn show(&mut self, event_loop: &ActiveEventLoop, page: Option<Page>) {
        if let Some((g, p)) = &mut self.window {
            p.page = page.unwrap_or(p.page);
            p.refresh();
            g.window.set_minimized(false);
            g.window.focus_window();
            g.repaint = Some(Instant::now());
            return;
        }
        let a = WindowAttributes::default().with_title("sözle").with_inner_size(LogicalSize::new(900.0, 640.0)).with_min_inner_size(LogicalSize::new(680.0, 440.0));
        match Gui::new(event_loop, a, self.proxy.clone(), &self.settings.langs) {
            Ok(g) => {
                look::apply(&g.ctx);
                self.window = Some((g, Pages::new(self.store.clone(), page)));
            }
            Err(e) => eprintln!("Could not open the window: {e}"),
        }
    }

    fn open_pill(&mut self, event_loop: &ActiveEventLoop) {
        let g = match Gui::new(event_loop, pill::attributes(), self.proxy.clone(), &self.settings.langs) {
            Ok(g) => g,
            Err(e) => return eprintln!("Could not show what is heard: {e}"), // dictation works without it
        };
        look::apply(&g.ctx);
        os::pill_ready(&g.window);
        pill::place(&g, event_loop);
        g.window.set_visible(true);
        let s = &self.settings;
        let how = match s.mode {
            Mode::Both => t("Release or tap {} to finish. Esc cancels"),
            Mode::Hold => t("Release {} to finish. Esc cancels"),
            Mode::Tap => t("Tap {} to finish. Esc cancels"),
        };
        let hint = if self.shortcut.is_some() { fill(how, &[&s.shortcut]) } else { String::new() };
        self.pill = Some((g, Pill::new(hint, s.live)));
    }

    fn begin(&mut self, event_loop: &ActiveEventLoop) {
        if !matches!(self.state, State::Idle) {
            return;
        }
        self.settings = self.store.settings();
        if !self.store.ready() {
            if !self.store.missing().is_empty() {
                download::start(&self.store, self.sender());
            }
            return self.show(event_loop, Some(Page::Languages));
        }
        let (end, recv) = channel();
        if self.jobs.send(Job::Dictate(recv)).is_err() {
            return;
        }
        self.set(State::Listening(end));
        if let Some(k) = &self.keys {
            let _ = k.register(ESC);
        }
        self.pill = None;
        self.open_pill(event_loop);
    }

    fn end(&mut self, how: mic::End) {
        if let State::Listening(end) = &self.state {
            let cancelled = matches!(how, mic::End::Cancel);
            let _ = end.send(how);
            self.thinking();
            if cancelled {
                self.pill = None;
            }
        }
    }

    fn thinking(&mut self) {
        if let Some(k) = self.keys.as_ref().filter(|_| matches!(self.state, State::Listening(_))) {
            let _ = k.unregister(ESC);
        }
        self.set(State::Thinking);
        if let Some((g, p)) = &mut self.pill {
            p.says = Says::Thinking;
            g.repaint = Some(Instant::now());
        }
    }

    fn set(&mut self, s: State) {
        let listening = matches!(s, State::Listening(_));
        self.status.busy = !matches!(s, State::Idle);
        self.state = s;
        if let Some(t) = &self.tray {
            let _ = t.set_icon(tray_icon(listening));
        }
    }

    fn done(&mut self, event_loop: &ActiveEventLoop, d: Done) {
        self.thinking(); // a broken microphone ends it without us asking
        self.set(State::Idle);
        self.status.writing = None;
        let says = match d {
            Done::Typed | Done::Cancelled => None,
            Done::Note(t) => Some(Says::Note(t)),
            Done::Failed(t) => Some(Says::Trouble(t)),
        };
        match says {
            None => self.pill = None,
            Some(says) => {
                if self.pill.is_none() {
                    self.open_pill(event_loop);
                }
                if let Some((g, p)) = &mut self.pill {
                    p.say(says);
                    g.repaint = Some(Instant::now());
                }
            }
        }
    }

    fn command(&mut self, event_loop: &ActiveEventLoop, c: Command) {
        match c {
            Command::Show => self.show(event_loop, None),
            Command::Start => self.begin(event_loop),
            Command::Stop => self.end(mic::End::Finish),
            Command::Cancel => self.end(mic::End::Cancel),
            Command::Quit => event_loop.exit(),
            Command::Toggle if matches!(self.state, State::Listening(_)) => self.end(mic::End::Finish),
            Command::Toggle => self.begin(event_loop),
        }
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, e: GlobalHotKeyEvent) {
        let down = e.state() == HotKeyState::Pressed;
        if e.id() == ESC.id() {
            return if down { self.end(mic::End::Cancel) };
        }
        let (listening, now) = (matches!(self.state, State::Listening(_)), Instant::now());
        if matches!(self.state, State::Thinking) {
            return;
        }
        let act = if down { self.trigger.press(self.settings.mode, listening, now) } else { self.trigger.release(self.settings.mode, listening, now) };
        match act {
            Some(Act::Start) => self.begin(event_loop),
            Some(Act::Finish) => self.end(mic::End::Finish),
            None => {}
        }
    }

    fn update(&mut self) {
        let send = self.sender();
        let u = &mut self.status.update;
        if let (Some(r), None) = (&u.new, u.getting) {
            self.status.trouble = None;
            u.getting = r.installs().then_some((0, 0));
            update::start(r, send);
        }
    }

    fn tray_menu(&self) {
        if let Some(t) = &self.tray {
            t.set_menu(Some(tray_menu(self.status.update.new.as_ref())));
        }
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Save(s) => self.save(s),
            Action::Capture(true) => self.unbind(),
            Action::Capture(false) => self.bind(),
            Action::Look => {
                (self.status.update.looking, self.status.update.says) = (true, None);
                update::ask(self.sender());
            }
            Action::Update => self.update(),
            Action::Retry(id) => {
                if matches!(self.state, State::Idle) && self.jobs.send(Job::Retry(id)).is_ok() {
                    self.status.writing = Some(id);
                    self.set(State::Thinking);
                }
            }
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.keys.is_some() || self.tray.is_some() {
            return;
        }
        self.keys = GlobalHotKeyManager::new().ok();
        self.bind();
        // some Linux desktops have no tray: the window and the shortcut still work
        self.tray = TrayIconBuilder::new().with_menu(tray_menu(None)).with_menu_on_left_click(false).with_tooltip("sözle").with_icon(Icon::from_rgba(logo::icon(32, false), 32, 32).unwrap()).build().ok();
        if !self.store.missing().is_empty() {
            download::start(&self.store, self.sender());
        }
        if let Some(c) = self.first.take() {
            self.command(event_loop, c);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, e: Event) {
        match e {
            Event::Key(k) => self.key(event_loop, k),
            Event::Command(c) => self.command(event_loop, c),
            Event::Level(level) => {
                if let Some((g, p)) = &mut self.pill {
                    p.hear(level);
                    g.repaint = Some(Instant::now());
                }
                return;
            }
            Event::Live(text) => {
                if let Some((_, Pill { says: Says::Listening(t), .. })) = &mut self.pill {
                    *t = text;
                }
                return;
            }
            Event::Thinking => self.thinking(),
            Event::Done(d) => {
                self.done(event_loop, d);
                if let Some((_, p)) = &mut self.window {
                    p.refresh();
                }
            }
            Event::Downloading { done, of } => self.status.download = Some((done, of)),
            Event::Downloaded(r) => {
                self.status.download = None;
                self.status.trouble = r.err();
                if let Some((_, p)) = &mut self.window {
                    p.refresh();
                }
            }
            Event::Looked(r) => {
                let u = &mut self.status.update;
                u.looking = false;
                match r {
                    Ok(new) => {
                        u.says = new.is_none().then(|| t("This is the newest version").into());
                        if u.getting.is_none() && u.new != new {
                            u.new = new;
                            self.tray_menu();
                        }
                    }
                    Err(e) => u.says = Some(e),
                }
            }
            Event::Update => self.update(),
            Event::Updating(done, of) => self.status.update.getting = Some((done, of)),
            Event::Updated(Ok(exe)) => self.restart = Some(exe),
            Event::Updated(Err(e)) => (self.status.update.getting, self.status.trouble) = (None, Some(e)),
            Event::Access(a) => {
                if let Some((g, _)) = self.window.as_mut().filter(|(g, _)| g.window.id() == a.window_id) {
                    g.accessibility(a.window_event);
                }
            }
        }
        if let Some((g, _)) = &mut self.window {
            g.repaint = Some(Instant::now());
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, e: WindowEvent) {
        if let Some((g, _)) = self.pill.as_mut().filter(|(g, _)| g.window.id() == id) {
            return g.event(&e);
        }
        let Some((g, p)) = self.window.as_mut().filter(|(g, _)| g.window.id() == id) else { return };
        match e {
            // nothing of the window stays in the memory; the tray and the shortcut go on
            WindowEvent::CloseRequested => {
                self.window = None;
                if self.shortcut.is_none() {
                    self.bind(); // closed while waiting for a new shortcut
                }
                os::trim_memory();
                return;
            }
            WindowEvent::Focused(true) => p.refresh(),
            _ => {}
        }
        g.event(&e);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if matches!(self.state, State::Idle)
            && let Some(exe) = self.restart.take()
        {
            match std::process::Command::new(exe).arg(UPDATED).spawn() {
                Ok(_) => return event_loop.exit(),
                Err(e) => self.status.trouble = Some(e.to_string()),
            }
        }
        let now = Instant::now();
        let theme = match self.settings.theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        };
        let mut acts = Vec::new();
        if let Some((g, p)) = &mut self.window
            && g.due(now)
        {
            if g.ctx.options(|o| o.theme_preference) != theme {
                g.ctx.set_theme(theme);
                g.window.set_theme(match theme {
                    egui::ThemePreference::System => None,
                    egui::ThemePreference::Light => Some(winit::window::Theme::Light),
                    egui::ThemePreference::Dark => Some(winit::window::Theme::Dark),
                });
            }
            let back = look::look(g.ctx.theme()).back;
            g.paint(back, |ui| acts.extend(p.ui(ui, &self.status)));
        }
        if self.pill.as_ref().is_some_and(|(_, p)| p.until.is_some_and(|t| t <= now)) {
            self.pill = None;
        }
        if let Some((g, p)) = &mut self.pill
            && g.due(now)
        {
            g.ctx.set_theme(theme);
            g.paint(egui::Color32::TRANSPARENT, |ui| p.ui(ui));
        }
        if !acts.is_empty() {
            acts.into_iter().for_each(|a| self.act(a));
            if let Some((g, _)) = &mut self.window {
                g.repaint = Some(now);
            }
        }
        let next = [self.window.as_ref().and_then(|(g, _)| g.next()), self.pill.as_ref().and_then(|(g, p)| p.until.into_iter().chain(g.next()).min())];
        event_loop.set_control_flow(next.into_iter().flatten().min().map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

/// The app in the language chosen for it, or the system's.
fn speak(s: &Settings) {
    if s.app_lang.is_empty() { tr::set(os::languages()) } else { tr::set([&s.app_lang]) }
}

fn tray_menu(new: Option<&update::Release>) -> Box<Menu> {
    let menu = Menu::new();
    if let Some(r) = new {
        let _ = menu.append(&MenuItem::with_id("update", fill(t("Update to {}"), &[&r.version]), true, None));
    }
    let _ = menu.append_items(&[&MenuItem::with_id("show", t("Open sözle"), true, None), &MenuItem::with_id("quit", t("Quit"), true, None)]);
    Box::new(menu)
}

fn tray_icon(listening: bool) -> Option<Icon> {
    Icon::from_rgba(logo::icon(32, listening), 32, 32).ok()
}

fn run(store: Store, first: Option<Command>) -> Result<(), String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let mut event_loop = EventLoop::<Event>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        event_loop.with_activation_policy(ActivationPolicy::Accessory); // lives in the menu bar
    }
    let event_loop = event_loop.build().map_err(|e| text(&e))?;
    let proxy = event_loop.create_proxy();
    let send = {
        let p = proxy.clone();
        move |e| drop(p.send_event(e))
    };
    GlobalHotKeyEvent::set_event_handler(Some({
        let send = send.clone();
        move |e| send(Event::Key(e))
    }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new({
        let send = send.clone();
        move |e: MenuEvent| {
            send(match e.id.as_ref() {
                "quit" => Event::Command(Command::Quit),
                "update" => Event::Update,
                _ => Event::Command(Command::Show),
            })
        }
    })));
    TrayIconEvent::set_event_handler(Some({
        let send = send.clone();
        move |e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                send(Event::Command(Command::Show));
            }
        }
    }));
    update::watch(store.clone(), send.clone());
    if let Err(e) = instance::listen(&store.dir, send.clone()) {
        eprintln!("The command line will not reach this app: {e}");
    }
    let settings = store.settings();
    speak(&settings);
    let status = Status { trouble: store.tidy(&settings).err(), ..Default::default() };
    let mut app = App {
        jobs: dictation::start(store.clone(), send),
        store,
        settings,
        proxy,
        state: State::Idle,
        trigger: Trigger::default(),
        keys: None,
        shortcut: None,
        tray: None,
        window: None,
        pill: None,
        status,
        first,
        restart: None,
    };
    event_loop.run_app(&mut app).map_err(|e| text(&e))
}

/// How an update starts the new version: the old one may need a moment to end.
const UPDATED: &str = "--updated";

fn start() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::env::var_os("SOZLE_DIR").map_or_else(os::data_dir, Into::into);
    let store = Store::open(dir)?;
    let (hidden, updated) = (args == ["--hidden"], args == [UPDATED]);
    let named = args.first().filter(|_| args.len() == 1).and_then(|a| instance::COMMANDS.iter().find(|(n, _)| n == a));
    let (name, command) = named.copied().unwrap_or(("show", Command::Show));
    if named.is_none() && !hidden && !updated {
        os::attach_console();
        if let Some(r) = cli::run(&store, &args) {
            print!("{}", r?);
            return Ok(());
        }
    }
    // hidden is how the system starts it: then nothing should open
    let mut alone = instance::claim(&store.dir)?;
    for _ in 0..if updated { 100 } else { 0 } {
        if alone.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        alone = instance::claim(&store.dir)?;
    }
    let Some(_alone) = alone else {
        return if hidden || instance::tell(&store.dir, name) { Ok(()) } else { Err("sözle runs, but does not answer".into()) };
    };
    match command {
        Command::Stop | Command::Cancel | Command::Quit => Err("sözle is not running".into()),
        _ => run(store, (!hidden).then_some(command)),
    }
}

fn main() {
    if let Err(e) = start() {
        os::attach_console();
        eprintln!("{e}");
        std::process::exit(1);
    }
}
