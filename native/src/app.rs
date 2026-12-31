//! Ties the windows, the shortcut and the dictation together. All of it runs on the main thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use loquara_core::catalogue;
use loquara_core::store as packs;
use slint::winit_030::winit::window::{WindowAttributes, WindowLevel};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, Image, ModelRc, PhysicalPosition, Timer, TimerMode, VecModel};

use crate::music::Music;
use crate::store::{Note, Settings, Store};
use crate::wave::Wave;
use crate::worker::{self, Command, Event};
use crate::{App, LanguageRow, MicrophoneRow, NoteRow, Notice, Overlay, Phase, Tray, audio, platform};

#[cfg(not(target_os = "macos"))]
const SHORTCUTS: [&str; 4] = ["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+Space", "F9"];
/// macOS changes the keyboard layout with Ctrl+Space.
#[cfg(target_os = "macos")]
const SHORTCUTS: [&str; 4] = ["Alt+Space", "Ctrl+Alt+Space", "Cmd+Shift+Space", "F9"];
const PASTE: &str = if cfg!(target_os = "macos") { "Cmd+V" } else { "Ctrl+V" };
/// Whoever holds the shortcut longer than this wants the dictation to end when they let go.
const HOLD: Duration = Duration::from_millis(450);
const FRAME: Duration = Duration::from_millis(16);
const NOTICE: Duration = Duration::from_secs(5);
/// Between the overlay and the edge of the screen, in points.
const OVERLAY_RISE: f32 = 28.0;
/// Room for a dock or a panel whose height nobody tells.
const BAR: f32 = 64.0;

struct Main {
    app: App,
    overlay: Overlay,
    tray: Tray,
    store: Store,
    settings: Settings,
    notes: Vec<Note>,
    query: String,
    commands: Sender<Command>,
    hotkeys: GlobalHotKeyManager,
    /// Of other apps.
    music: Music,
    shortcut: Option<HotKey>,
    /// Belongs to Loquara only while somebody speaks.
    escape: HotKey,
    phase: Phase,
    /// Number of the newest dictation; events of older ones come too late.
    number: u32,
    started: Instant,
    /// Where the text goes: the window in front when the dictation was finished.
    target: Option<platform::Target>,
    /// The shortcut went down at this moment to start a dictation.
    held_since: Option<Instant>,
    level: f32,
    words: String,
    wave: Wave,
    drawn: Instant,
    /// Per cent for every pack that is on its way.
    downloads: HashMap<&'static str, i32>,
    /// Code, pack and name of every language on offer.
    languages: Vec<(&'static str, &'static str, String)>,
    notice_timer: Timer,
    frames: Timer,
}

thread_local! {
    static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) };
    /// While the window of the overlay is being made; it has no title yet to tell it by.
    static IS_OVERLAY: Cell<bool> = const { Cell::new(false) };
}

fn with_main(act: impl FnOnce(&mut Main)) {
    MAIN.with_borrow_mut(|main| {
        if let Some(main) = main {
            act(main);
        }
    });
}

/// Runs on the main thread as soon as it is free.
fn later(act: impl FnOnce(&mut Main) + Send + 'static) {
    _ = slint::invoke_from_event_loop(move || with_main(act));
}

pub fn run() -> Result<(), Box<dyn Error>> {
    if !platform::is_first(|| later(Main::open)) {
        return Ok(());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attributes| {
            let attributes = shadowed(attributes);
            if IS_OVERLAY.get() { floating(attributes) } else { attributes }
        })
        .select()?;
    let main = Main::new(Store::open(Store::default_folder().ok_or("no folder for the notes")?)?)?;
    MAIN.set(Some(main));
    later(Main::begin);
    slint::run_event_loop_until_quit()?;
    MAIN.take();
    Ok(())
}

/// The window somebody writes in has to keep the focus.
fn floating(attributes: WindowAttributes) -> WindowAttributes {
    let attributes = attributes.with_active(false).with_resizable(false).with_window_level(WindowLevel::AlwaysOnTop);
    #[cfg(windows)]
    let attributes = winit::platform::windows::WindowAttributesExtWindows::with_skip_taskbar(attributes, true);
    // Otherwise window managers give every new window the focus.
    #[cfg(target_os = "linux")]
    let attributes = winit::platform::x11::WindowAttributesExtX11::with_override_redirect(attributes, true);
    attributes
}

/// Without the frame of the system the shadow has to be asked for.
fn shadowed(attributes: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    let attributes = winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attributes, true);
    attributes
}

impl Main {
    fn new(store: Store) -> Result<Self, Box<dyn Error>> {
        let app = App::new()?;
        app.window();
        IS_OVERLAY.set(true);
        let overlay = Overlay::new()?;
        overlay.window();
        IS_OVERLAY.set(false);
        let tray = Tray::new()?;
        let commands = worker::spawn(store.models(), |number, event| later(move |main| main.on_event(number, event)));
        let hotkeys = GlobalHotKeyManager::new()?;
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            later(move |main| main.on_key(event));
        }));

        app.on_toggle(|| later(Main::toggle));
        app.on_discard(|| later(Main::discard));
        app.on_drag_window(|| {
            later(|main| _ = main.app.window().with_winit_window(winit::window::Window::drag_window));
        });
        app.on_close_window(|| later(|main| _ = main.app.hide()));
        app.set_has_title_bar(cfg!(windows));
        app.set_paste_keys(PASTE.into());
        overlay.set_paste_keys(PASTE.into());
        app.on_copy(|at| later(move |main| main.copy(&at)));
        app.on_delete(|at| later(move |main| main.delete(&at)));
        app.on_search(|query| {
            later(move |main| {
                main.query = query.to_lowercase();
                main.show_notes();
            });
        });
        app.on_choose_language(|code| later(move |main| main.choose_language(&code)));
        app.on_choose_shortcut(|keys| later(move |main| main.choose_shortcut(&keys)));
        app.on_choose_microphone(|id| later(move |main| main.choose_microphone(&id)));
        app.on_look_for_microphones(look_for_microphones);
        app.on_choose_music(|music| {
            later(move |main| {
                main.settings.music = music;
                main.save_settings();
                main.app.set_music(music);
            });
        });
        app.set_is_mac(cfg!(target_os = "macos"));
        app.on_set_autostart(|is_on| later(move |main| main.set_autostart(is_on)));
        app.set_version(env!("CARGO_PKG_VERSION").into());
        app.window().on_close_requested(|| CloseRequestResponse::HideWindow);
        overlay.on_clicked(|| {
            later(|main| if main.phase == Phase::Idle { main.clear_notice() } else { main.toggle() });
        });
        tray.on_open(|| later(Main::open));
        // The taskbar is in front then, not the window somebody writes in.
        tray.on_toggle(|| {
            later(|main| if main.phase == Phase::Listening { main.finish(None) } else { main.toggle() });
        });
        tray.on_discard(|| later(Main::discard));
        tray.on_copy_last(|| {
            later(|main| {
                if let Some(newest) = main.notes.first() {
                    main.copy(&newest.at.to_string());
                }
            });
        });
        tray.on_open_settings(|| {
            later(|main| {
                main.app.set_in_settings(true);
                main.open();
            });
        });
        tray.on_set_autostart(|is_on| later(move |main| main.set_autostart(is_on)));
        tray.on_quit(|| _ = slint::quit_event_loop());

        let mut languages: Vec<_> = catalogue::languages()
            .into_iter()
            .map(|l| {
                let name = platform::language_name(l.tag).unwrap_or_else(|| l.tag.to_owned());
                (l.code, l.pack, name)
            })
            .collect();
        languages.sort_by_key(|(_, _, name)| name.to_lowercase());
        Ok(Self {
            app,
            overlay,
            tray,
            settings: store.settings(),
            notes: store.notes(),
            music: Music::new(store.folder()),
            store,
            query: String::new(),
            commands,
            hotkeys,
            shortcut: None,
            escape: "Escape".parse()?,
            phase: Phase::Idle,
            number: 0,
            started: Instant::now(),
            target: None,
            held_since: None,
            level: 0.0,
            words: String::new(),
            wave: Wave::default(),
            drawn: Instant::now(),
            downloads: HashMap::new(),
            languages,
            notice_timer: Timer::default(),
            frames: Timer::default(),
        })
    }

    fn begin(&mut self) {
        let shortcuts: Vec<slint::SharedString> = SHORTCUTS.iter().map(|&keys| keys.into()).collect();
        self.app.set_shortcuts(ModelRc::new(VecModel::from(shortcuts)));
        if self.settings.languages.is_empty() {
            let locale = platform::locale();
            let own = locale.split('-').next().unwrap_or_default();
            let is_offered = |code: &&str| self.languages.iter().any(|(known, ..)| known == code);
            let mut chosen: Vec<String> = [own, "en"].into_iter().filter(is_offered).map(str::to_owned).collect();
            chosen.dedup();
            self.settings.languages = chosen;
            self.save_settings();
        }
        self.app.set_music(self.settings.music);
        self.show_notes();
        self.fetch_missing();
        self.register();
        self.show_autostart();
        if !std::env::args().any(|arg| arg == "--hidden") {
            self.open();
        }
    }

    fn open(&mut self) {
        _ = self.app.show();
        self.app.window().with_winit_window(|window| {
            platform::round(window);
            window.set_minimized(false);
            window.focus_window();
        });
    }

    // Shortcut

    fn register(&mut self) {
        if let Some(old) = self.shortcut.take() {
            _ = self.hotkeys.unregister(old);
        }
        self.app.set_shortcut(self.settings.shortcut.as_str().into());
        // Windows puts what follows a tab at the right edge of the menu.
        let gap = if cfg!(windows) { "\t" } else { "  " };
        self.tray.set_keys(format!("{gap}{}", self.settings.shortcut).into());
        self.shortcut =
            self.settings.shortcut.parse::<HotKey>().ok().filter(|keys| self.hotkeys.register(*keys).is_ok());
        if self.shortcut.is_none() {
            self.tell(Notice::ShortcutTaken);
        }
    }

    fn choose_shortcut(&mut self, keys: &str) {
        self.settings.shortcut = keys.to_owned();
        self.save_settings();
        self.app.set_notice(Notice::None);
        self.register();
    }

    fn on_key(&mut self, event: GlobalHotKeyEvent) {
        let is_pressed = event.state == HotKeyState::Pressed;
        if event.id == self.escape.id() {
            if is_pressed {
                self.discard();
            }
        } else if self.shortcut.is_some_and(|keys| keys.id() == event.id) {
            if is_pressed {
                let was_idle = self.phase == Phase::Idle;
                self.toggle();
                self.held_since = was_idle.then(Instant::now);
            } else if self.held_since.take().is_some_and(|since| since.elapsed() > HOLD)
                && self.phase == Phase::Listening
            {
                self.toggle();
            }
        }
    }

    // Dictation

    fn toggle(&mut self) {
        match self.phase {
            Phase::Idle => self.start(),
            Phase::Listening => self.finish(platform::target()),
            Phase::Writing => {}
        }
    }

    fn start(&mut self) {
        let installed = packs::installed(&self.store.models());
        let mut ready = self.settings.languages.clone();
        ready.retain(|code| installed.iter().any(|pack| pack.languages.contains(&code.as_str())));
        if ready.is_empty() {
            return self.open();
        }
        self.number += 1;
        _ = self.commands.send(Command::Start(self.number, ready, self.settings.microphone.clone()));
        self.started = Instant::now();
        self.words.clear();
        self.app.set_words("".into());
        self.app.set_tentative("".into());
        self.overlay.set_words("".into());
        self.overlay.set_notice(Notice::None);
        self.app.set_notice(Notice::None);
        self.set_phase(Phase::Listening);
        self.show_overlay();
        self.animate();
    }

    fn finish(&mut self, target: Option<platform::Target>) {
        self.target = target;
        self.set_phase(Phase::Writing);
        _ = self.commands.send(Command::Finish(self.number));
    }

    fn discard(&mut self) {
        if self.phase == Phase::Listening {
            _ = self.commands.send(Command::Discard(self.number));
            self.set_phase(Phase::Idle);
        }
    }

    fn set_phase(&mut self, phase: Phase) {
        if (phase == Phase::Listening) != (self.phase == Phase::Listening) {
            // Escape belongs to the other apps the rest of the time.
            _ = if phase == Phase::Listening {
                self.hotkeys.register(self.escape)
            } else {
                self.hotkeys.unregister(self.escape)
            };
            if phase == Phase::Listening { self.music.begin(self.settings.music) } else { self.music.end() }
        }
        self.phase = phase;
        self.level = 0.0;
        self.app.set_phase(phase);
        self.app.set_clock("0:00".into());
        self.overlay.set_is_writing(phase == Phase::Writing);
        self.tray.set_is_listening(phase == Phase::Listening);
    }

    fn on_event(&mut self, number: u32, event: Event) {
        // Also those of a discarded one.
        if number != self.number || self.phase == Phase::Idle {
            return;
        }
        match event {
            Event::Heard(update) if self.phase == Phase::Listening => {
                self.level = update.level;
                for phrase in &update.phrases {
                    if !self.words.is_empty() {
                        self.words.push(' ');
                    }
                    self.words.push_str(phrase);
                }
                self.app.set_words(self.words.as_str().into());
                self.app.set_tentative(update.tentative.as_str().into());
                let all = format!("{} {}", self.words, update.tentative);
                self.overlay.set_words(tail(all.trim(), 90).into());
            }
            // Nobody asked for the text just now, so it does not go into whatever is in front.
            Event::Lost if self.phase == Phase::Listening => self.finish(None),
            Event::Heard(_) | Event::Lost => {}
            Event::Finished(transcript, seconds) => {
                self.set_phase(Phase::Idle);
                if transcript.text.is_empty() {
                    return self.tell(Notice::NoSpeech);
                }
                insert(transcript.text.clone(), self.target.take());
                if let Err(reason) = self.store.add(&mut self.notes, transcript.text, transcript.language, seconds) {
                    eprintln!("the note was not saved: {reason}");
                }
                self.show_notes();
            }
            Event::NoMicrophone(reason) => self.fail(Notice::NoMicrophone, &reason),
            Event::Failed(reason) => self.fail(Notice::Failed, &reason),
        }
    }

    fn fail(&mut self, notice: Notice, reason: &str) {
        eprintln!("dictation failed: {reason}");
        self.set_phase(Phase::Idle);
        self.tell(notice);
        self.open();
    }

    // Light

    fn show_overlay(&mut self) {
        // The window itself shows everything already.
        let window = self.app.window();
        if window.is_visible() && window.with_winit_window(winit::window::Window::has_focus).unwrap_or(false) {
            return;
        }
        self.place_overlay();
        _ = self.overlay.show();
        // The first time the window comes to be only after this, and only then knows its screen.
        later(Self::place_overlay);
    }

    fn place_overlay(&mut self) {
        let overlay = self.overlay.window();
        if let Some(area) = platform::work_area().or_else(|| self.screen()) {
            let (width, height) = (380.0 * area.scale, 84.0 * area.scale);
            let x = area.left + ((area.right - area.left) as f32 - width) as i32 / 2;
            let y = area.bottom - (height + OVERLAY_RISE * area.scale) as i32;
            overlay.set_position(PhysicalPosition::new(x, y));
        }
        overlay.with_winit_window(platform::float);
    }

    /// Where the system does not tell the room between its bars.
    fn screen(&self) -> Option<platform::WorkArea> {
        let monitor = self.overlay.window().with_winit_window(|window| {
            window.current_monitor().or_else(|| window.primary_monitor()).or_else(|| window.available_monitors().next())
        })??;
        let (at, size, scale) = (monitor.position(), monitor.size(), monitor.scale_factor() as f32);
        Some(platform::WorkArea {
            left: at.x,
            right: at.x + size.width as i32,
            bottom: at.y + size.height as i32 - (BAR * scale) as i32,
            scale,
        })
    }

    /// Paints only while there is something to see.
    fn animate(&mut self) {
        self.drawn = Instant::now();
        self.frames.start(TimerMode::Repeated, FRAME, || with_main(Main::paint));
    }

    fn paint(&mut self) {
        let passed = self.drawn.elapsed().as_secs_f32();
        self.drawn = Instant::now();
        if !self.wave.advance(passed, self.level, self.phase != Phase::Idle) {
            self.frames.stop();
            if self.overlay.get_notice() == Notice::None {
                _ = self.overlay.hide();
            }
            self.app.set_wave(Image::default());
            return;
        }
        if self.phase == Phase::Listening {
            let seconds = self.started.elapsed().as_secs();
            self.app.set_clock(format!("{}:{:02}", seconds / 60, seconds % 60).into());
        }
        let wave = &mut self.wave;
        let mut draw = |window: &slint::Window, width: f32, height: f32, is_dark: bool| {
            let scale = window.scale_factor();
            wave.draw((width * scale) as u32, (height * scale) as u32, scale, is_dark)
        };
        let (app, overlay) = (&self.app, &self.overlay);
        if overlay.window().is_visible() {
            overlay.set_wave(draw(overlay.window(), 380.0, 54.0, overlay.get_is_dark()));
        }
        if app.window().is_visible() {
            app.set_wave(draw(app.window(), app.get_wave_width(), 170.0, app.get_is_dark()));
        }
    }

    // Notes

    fn show_notes(&self) {
        let today = Local::now().num_days_from_ce();
        let is_polish = platform::locale().starts_with("pl");
        let mut last = None;
        let rows: Vec<NoteRow> = self
            .notes
            .iter()
            .filter(|note| self.query.is_empty() || note.text.to_lowercase().contains(&self.query))
            .map(|note| {
                let at = DateTime::from_timestamp(note.at as i64, 0).unwrap_or_default().with_timezone(&Local);
                let day = at.num_days_from_ce();
                let date = at.format(if is_polish { "%-d.%m.%Y" } else { "%-d %b %Y" }).to_string();
                NoteRow {
                    at: note.at.to_string().into(),
                    text: note.text.as_str().into(),
                    time: at.format("%-H:%M").to_string().into(),
                    date: if last.replace(day) == Some(day) { "".into() } else { date.into() },
                    days: today - day,
                }
            })
            .collect();
        self.app.set_notes(ModelRc::new(VecModel::from(rows)));
        self.tray.set_has_notes(!self.notes.is_empty());
    }

    fn copy(&mut self, at: &str) {
        let Some(note) = self.notes.iter().find(|note| note.at.to_string() == at) else { return };
        let copied = platform::copy(&note.text);
        self.tell(if copied.is_ok() { Notice::Copied } else { Notice::Failed });
    }

    fn delete(&mut self, at: &str) {
        let Ok(at) = at.parse() else { return };
        if let Err(reason) = self.store.delete(&mut self.notes, at) {
            eprintln!("the note was not deleted: {reason}");
        }
        self.show_notes();
    }

    // Settings

    fn choose_microphone(&mut self, id: &str) {
        self.settings.microphone = (!id.is_empty()).then(|| id.to_owned());
        self.save_settings();
        look_for_microphones();
    }

    fn show_microphones(&self, found: Vec<(String, String)>) {
        let chosen = self.settings.microphone.as_deref().filter(|id| found.iter().any(|(known, _)| known == id));
        let system = MicrophoneRow { is_chosen: chosen.is_none(), ..Default::default() };
        let others = found.iter().map(|(id, name)| MicrophoneRow {
            id: id.into(),
            name: name.into(),
            is_chosen: chosen == Some(id),
        });
        let rows: Vec<_> = [system].into_iter().chain(others).collect();
        self.app.set_microphones(ModelRc::new(VecModel::from(rows)));
    }

    fn set_autostart(&mut self, is_on: bool) {
        if let Err(reason) = platform::set_autostart(is_on) {
            eprintln!("the start with the computer was not changed: {reason}");
            self.tell(Notice::Failed);
        }
        self.show_autostart();
    }

    fn show_autostart(&self) {
        let is_on = platform::autostarts();
        self.app.set_autostart(is_on);
        self.tray.set_autostart(is_on);
    }

    // Languages

    fn choose_language(&mut self, code: &str) {
        let is_ready = packs::installed(&self.store.models()).iter().any(|pack| pack.languages.contains(&code));
        let is_coming =
            self.languages.iter().any(|(known, pack, _)| *known == code && self.downloads.contains_key(pack));
        let chosen = &mut self.settings.languages;
        match chosen.iter().position(|known| known == code) {
            // A chosen one that is missing is tried again.
            Some(_) if !is_ready && !is_coming => {}
            Some(index) => _ = chosen.remove(index),
            None => chosen.push(code.to_owned()),
        }
        self.save_settings();
        self.fetch_missing();
    }

    /// One pack at a time, as they share files. The next one follows when it is done.
    fn fetch_missing(&mut self) {
        let models = self.store.models();
        let installed = packs::installed(&models);
        let missing = self.settings.languages.iter().find_map(|code| {
            let is_installed = installed.iter().any(|pack| pack.languages.contains(&code.as_str()));
            let (_, pack, _) = self.languages.iter().find(|(known, ..)| known == code)?;
            (!is_installed).then_some(*pack)
        });
        if let Some(pack) = missing.filter(|_| self.downloads.is_empty()) {
            self.downloads.insert(pack, 0);
            thread::spawn(move || {
                let mut last = 0;
                let result = packs::download(&models, pack, |done, total| {
                    let percent = (done * 100 / total.max(1)) as i32;
                    if percent != last {
                        last = percent;
                        later(move |main| {
                            main.downloads.insert(pack, percent);
                            main.show_languages();
                        });
                    }
                    true
                });
                later(move |main| {
                    main.downloads.remove(pack);
                    match result {
                        Ok(()) => main.fetch_missing(),
                        Err(reason) => {
                            eprintln!("download of {pack} failed: {reason}");
                            main.tell(Notice::DownloadFailed);
                            main.show_languages();
                        }
                    }
                });
            });
        }
        self.show_languages();
    }

    fn show_languages(&self) {
        let mut rows: Vec<LanguageRow> = self
            .languages
            .iter()
            .map(|(code, pack, name)| {
                let is_chosen = self.settings.languages.iter().any(|known| known == code);
                LanguageRow {
                    code: (*code).into(),
                    name: name.as_str().into(),
                    is_chosen,
                    download: self.downloads.get(pack).copied().filter(|_| is_chosen).unwrap_or(-1),
                }
            })
            .collect();
        rows.sort_by_key(|row| !row.is_chosen);
        self.app.set_languages(ModelRc::new(VecModel::from(rows)));
        self.app.set_download(self.downloads.values().copied().next().unwrap_or(-1));
        self.app.set_has_language(!self.settings.languages.is_empty());
    }

    fn save_settings(&self) {
        if let Err(reason) = self.store.save_settings(&self.settings) {
            eprintln!("the settings were not saved: {reason}");
        }
    }

    fn tell(&mut self, notice: Notice) {
        self.app.set_notice(notice);
        // What has to be repaired stays in sight.
        if notice == Notice::ShortcutTaken {
            return self.notice_timer.stop();
        }
        if matches!(notice, Notice::Clipboard | Notice::NoSpeech) {
            self.overlay.set_notice(notice);
            self.show_overlay();
        }
        self.notice_timer.start(TimerMode::SingleShot, NOTICE, || with_main(Main::clear_notice));
    }

    fn clear_notice(&mut self) {
        self.app.set_notice(Notice::None);
        self.overlay.set_notice(Notice::None);
        if self.phase == Phase::Idle {
            _ = self.overlay.hide();
        }
    }
}

/// On a thread, because the system may take its time.
fn look_for_microphones() {
    thread::spawn(|| {
        let found = audio::microphones();
        later(move |main| main.show_microphones(found));
    });
}

/// On a thread, because it waits for the keys and for the other app.
fn insert(text: String, target: Option<platform::Target>) {
    thread::spawn(move || {
        let was_inserted = platform::insert(&text, target);
        later(move |main| match was_inserted {
            Ok(true) => {}
            Ok(false) => main.tell(Notice::Clipboard),
            Err(reason) => {
                eprintln!("not inserted: {reason}");
                main.tell(Notice::Failed);
            }
        });
    });
}

/// At most the last `count` characters, from the beginning of a word.
fn tail(text: &str, count: usize) -> &str {
    match text.char_indices().rev().nth(count) {
        Some((at, _)) => text[at..].split_once(' ').map_or(&text[at..], |(_, rest)| rest),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn tail_begins_with_a_word() {
        assert_eq!(tail("zażółć gęślą jaźń", 40), "zażółć gęślą jaźń");
        assert_eq!(tail("zażółć gęślą jaźń", 10), "gęślą jaźń");
        assert_eq!(tail("zażółć gęślą jaźń", 9), "jaźń");
    }
}
