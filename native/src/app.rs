//! Ties the windows, the shortcut and the dictation together. All of it runs on the main thread.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use loquara_core::audio::Advice;
use loquara_core::catalogue;
use loquara_core::store as packs;
use slint::platform::WindowEvent;
use slint::winit_030::winit::window::{WindowAttributes, WindowLevel};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{CloseRequestResponse, ComponentHandle, Image, LogicalSize, ModelRc, Timer, TimerMode, VecModel};

use self::downloads::Downloads;
use self::offer::Offers;
use self::updates::Updates;
use self::welcome::Welcome;
use crate::discard::{Answer, Escape};
use crate::map::Map;
use crate::music::Music;
use crate::place::Place;
use crate::platform::{Field, Order, Screen, Shortcuts};
use crate::store::{Note, Settings, Store};
use crate::wave::Wave;
use crate::worker::{self, Command, Event};
use crate::{
    App, Device, LanguageRow, LightMove, MicrophoneRow, NoteRow, Notice, Overlay, Phase, Step, Tray, Trial, audio,
    discard, platform, steps,
};

mod downloads;
mod offer;
mod updates;
mod welcome;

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
/// A pointer that moves less than this, in points, only clicks.
const STILL: f32 = 5.0;
/// The overlay in the settings is this much smaller than the real one.
const SAMPLE: f32 = 0.7;
/// The same for the light on the map of the screens and for the one at the chosen microphone.
const LIGHT: f32 = 0.45;
const MARK: f32 = 0.3;

#[cfg(windows)]
use platform::HeldEscape;
#[cfg(not(windows))]
type HeldEscape = HotKey;

/// Somebody holds the overlay with the pointer.
struct Drag {
    from: (i32, i32),
    /// Which part of the overlay they hold, from 0 to 1. It may change its size on another screen.
    grip: (f32, f32),
    is_moving: bool,
    at: Instant,
}

struct Main {
    app: App,
    overlay: Overlay,
    tray: Tray,
    store: Store,
    settings: Settings,
    notes: Vec<Note>,
    query: String,
    commands: Sender<Command>,
    hotkeys: Shortcuts,
    /// Of other apps.
    music: Music,
    shortcut: Option<HotKey>,
    /// Belongs to Loquara only while somebody speaks.
    escape: HotKey,
    /// The same with the keys of the shortcut, as long as somebody holds them.
    held_escape: Option<HeldEscape>,
    presses: Escape,
    /// The first Escape only asks, for as long as this runs.
    ask_timer: Timer,
    phase: Phase,
    /// Number of the newest dictation; events of older ones come too late.
    number: u32,
    started: Instant,
    /// Where the text goes: the window in front when the dictation was finished.
    target: Option<platform::Target>,
    /// It ends as soon as the dictation is saved.
    is_quitting: bool,
    /// A discarded dictation that can still be taken back, with the window in front at that moment.
    discarded: Option<Option<platform::Target>>,
    undo_timer: Timer,
    /// The shortcut went down at this moment to start a dictation.
    held_since: Option<Instant>,
    level: f32,
    words: String,
    wave: Wave,
    drawn: Instant,
    downloads: Downloads,
    offers: Offers,
    updates: Updates,
    /// Only during the first start.
    welcome: Option<Welcome>,
    /// Nobody chose anything yet.
    is_new: bool,
    /// Code, pack and name of every language on offer.
    languages: Vec<(&'static str, &'static str, String)>,
    notice_timer: Timer,
    frames: Timer,
    /// The screen with the overlay, as long as it is shown.
    screen: Option<String>,
    /// Its left upper corner and its size in points.
    corner: (i32, i32),
    size: (f32, f32),
    drag: Option<Drag>,
    /// Those on the map in the settings, and which of them has the light.
    screens_shown: Vec<Screen>,
    light_on: usize,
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
    #[cfg(any(windows, target_os = "linux"))]
    platform::prepare();
    let order = Order::from_arguments();
    if !platform::is_first(order, |order| later(move |main| main.obey(order))) || order == Order::Discard {
        return Ok(());
    }
    let selector = slint::BackendSelector::new();
    #[cfg(target_os = "linux")]
    let selector = if platform::keep_to_x11() {
        let mut builder = winit::event_loop::EventLoop::with_user_event();
        winit::platform::x11::EventLoopBuilderExtX11::with_x11(&mut builder);
        selector.with_winit_event_loop_builder(builder)
    } else {
        selector
    };
    selector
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
    platform::give_back();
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
    let attributes = {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        // Hyprland gives the focus to the others.
        attributes.with_override_redirect(true).with_x11_window_type(vec![WindowType::Notification])
    };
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
        let commands = worker::spawn(store.clone(), |number, event| later(move |main| main.on_event(number, event)))?;
        let hotkeys = Shortcuts::new(|event| {
            let now = Instant::now();
            later(move |main| main.on_key(event, now));
        })?;

        app.on_toggle(|| later(Main::toggle));
        app.on_discard(|| later(|main| main.discard(platform::target())));
        app.on_restore(|| later(Main::restore));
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
        app.on_set_check_updates(|is_on| later(move |main| main.set_check_updates(is_on)));
        app.on_update(|| later(Main::start_update));
        app.set_version(env!("CARGO_PKG_VERSION").into());
        app.window().on_close_requested(|| CloseRequestResponse::HideWindow);
        app.on_show_overlay_settings(|| later(|main| main.show_overlay_settings()));
        app.on_choose_size(|is_small| later(move |main| main.choose_size(is_small)));
        app.on_choose_screen(|index| later(move |main| main.choose_screen(usize::try_from(index).ok())));
        app.on_next_screen(|| later(Main::next_screen));
        app.on_move_light(|to| later(move |main| main.move_light(to)));
        app.on_drop_light(|| later(Main::changed_overlay));
        app.on_step_light(|across, down| later(move |main| main.step_light(across, down)));
        app.on_draw_light(|width, height| later(move |main| main.draw_light(width, height)));
        app.on_put_back(|| later(Main::put_back));
        app.on_show_welcome(|| later(Main::welcome_again));
        overlay.on_finished(|| {
            later(|main| {
                if main.phase == Phase::Listening {
                    main.finish(platform::target());
                }
            });
        });
        overlay.on_discarded_it(|| later(|main| main.discard(platform::target())));
        overlay.on_restored(|| later(Main::restore));
        overlay.on_accepted(|| later(Main::accept_offer));
        overlay.on_declined(|| later(Main::decline_offer));
        overlay.on_pasted(|| later(|main| main.paste_offer(platform::target())));
        overlay.on_copied(|| later(Main::copy_offer));
        overlay.on_grabbed(|x, y| later(move |main| main.grab(x, y)));
        overlay.on_dragged(|| later(|main| main.drag(false)));
        overlay.on_dropped(|| later(Main::drop));
        tray.on_open(|| later(Main::open));
        // The taskbar is in front then, not the window somebody writes in.
        tray.on_toggle(|| {
            later(|main| if main.phase == Phase::Listening { main.finish(None) } else { main.toggle() });
        });
        tray.on_discard(|| later(|main| main.discard(None)));
        tray.on_restore(|| later(Main::restore));
        tray.on_copy_last(|| {
            later(|main| {
                if let Some(newest) = main.notes.first() {
                    main.copy(&newest.at.to_string());
                }
            });
        });
        tray.on_paste_last(|| {
            later(|main| {
                if let Some(newest) = main.notes.first() {
                    insert(newest.text.clone(), platform::target_behind_menu(), true);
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
        tray.on_update(|| later(Main::start_update));
        // The menu may say so at any moment, also in the middle of a sentence.
        tray.on_quit(|| later(Main::quit));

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
            is_new: store.is_new(),
            settings: store.settings(),
            notes: store.notes(),
            music: Music::new(store.folder()),
            store,
            query: String::new(),
            commands,
            hotkeys,
            shortcut: None,
            escape: "Escape".parse()?,
            held_escape: None,
            presses: Escape::default(),
            ask_timer: Timer::default(),
            phase: Phase::Idle,
            number: 0,
            started: Instant::now(),
            target: None,
            is_quitting: false,
            discarded: None,
            undo_timer: Timer::default(),
            held_since: None,
            level: 0.0,
            words: String::new(),
            wave: Wave::default(),
            drawn: Instant::now(),
            downloads: Downloads::default(),
            offers: Offers::default(),
            updates: Updates::default(),
            welcome: None,
            languages,
            notice_timer: Timer::default(),
            frames: Timer::default(),
            screen: None,
            corner: (0, 0),
            size: (0.0, 0.0),
            drag: None,
            screens_shown: Vec::new(),
            light_on: 0,
        })
    }

    fn begin(&mut self) {
        let shortcuts: Vec<slint::SharedString> = SHORTCUTS.iter().map(|&keys| keys.into()).collect();
        self.app.set_shortcuts(ModelRc::new(VecModel::from(shortcuts)));
        if self.is_new {
            self.settings.welcome = Some(Step::Hello);
            self.save_settings();
        } else if self.settings.languages.is_empty() && self.settings.welcome.is_none() {
            self.settings.languages = steps::likely(&platform::preferred_languages(), &catalogue::languages());
            self.save_settings();
        }
        self.overlay.set_is_small(self.settings.overlay_is_small);
        self.app.set_music(self.settings.music);
        match self.store.recover(&mut self.notes) {
            Ok(false) => {}
            Ok(true) => self.tell(Notice::Interrupted),
            Err(reason) => eprintln!("the words of the last time were not saved: {reason}"),
        }
        self.show_notes();
        self.fetch_missing();
        self.register();
        self.show_autostart();
        self.begin_updates();
        match Order::from_arguments() {
            Order::Show if std::env::args().any(|arg| arg == "--hidden") => {}
            order => self.obey(order),
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Show => self.open(),
            // The first start comes before anything else.
            Order::Toggle if self.settings.welcome.is_some() => self.open(),
            Order::Toggle => self.toggle(),
            Order::Discard if self.phase == Phase::Listening => self.discard(platform::target()),
            Order::Discard => {}
        }
    }

    /// Whoever asks twice does not want to wait for the words.
    fn quit(&mut self) {
        if self.phase == Phase::Idle || self.is_quitting {
            _ = slint::quit_event_loop();
        }
        self.is_quitting = true;
        if self.phase == Phase::Listening {
            self.finish(None);
        }
    }

    fn open(&mut self) {
        if self.open_welcome() {
            return;
        }
        // On macOS a window that is shown twice is never painted again.
        if !self.app.window().is_visible() {
            _ = self.app.show();
        }
        self.app.window().with_winit_window(|window| {
            platform::round(window);
            window.set_minimized(false);
            window.focus_window();
        });
    }

    // Shortcut

    fn register(&mut self) {
        if let Some(old) = self.shortcut.take() {
            self.hotkeys.unregister(old);
        }
        self.app.set_shortcut(self.settings.shortcut.as_str().into());
        // Windows puts what follows a tab at the right edge of the menu.
        let gap = if cfg!(windows) { "\t" } else { "  " };
        self.tray.set_keys(format!("{gap}{}", self.settings.shortcut).into());
        self.shortcut = self.settings.shortcut.parse::<HotKey>().ok().filter(|keys| self.hotkeys.register(*keys));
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

    fn on_key(&mut self, event: GlobalHotKeyEvent, now: Instant) {
        let is_pressed = event.state == HotKeyState::Pressed;
        #[cfg(windows)]
        let is_escape = event.id == self.escape.id();
        #[cfg(not(windows))]
        let is_escape = event.id == self.escape.id() || self.held_escape.is_some_and(|keys| keys.id() == event.id);
        if is_escape {
            self.on_escape(is_pressed, now);
        } else if self.shortcut.is_some_and(|keys| keys.id() == event.id) {
            if self.try_shortcut(is_pressed) {
                self.held_since = None;
            } else if is_pressed {
                let was_idle = self.phase == Phase::Idle;
                self.toggle();
                self.held_since = was_idle.then(Instant::now);
                if was_idle && self.phase == Phase::Listening {
                    self.hold_escape();
                }
            } else {
                self.release_escape();
                if self.held_since.take().is_some_and(|since| since.elapsed() > HOLD) && self.phase == Phase::Listening
                {
                    self.toggle();
                }
            }
        }
    }

    fn on_escape(&mut self, is_pressed: bool, now: Instant) {
        if !is_pressed {
            self.presses.release(now);
        } else if self.phase == Phase::Listening {
            match self.presses.press(now, now.saturating_duration_since(self.started)) {
                Answer::Nothing => {}
                Answer::Ask => self.ask(),
                Answer::Discard => self.discard(platform::target()),
            }
        }
    }

    /// Where somebody holds Ctrl+Space to speak, Escape arrives as Ctrl+Escape.
    fn hold_escape(&mut self) {
        let Some(shortcut) = self.shortcut.filter(|keys| !keys.mods.is_empty()) else { return };
        #[cfg(windows)]
        let _ = shortcut;
        #[cfg(windows)]
        let held = HeldEscape::new(|is_pressed| {
            let now = Instant::now();
            later(move |main| main.on_escape(is_pressed, now));
        });
        #[cfg(not(windows))]
        let held = Some(HotKey::new(Some(shortcut.mods), self.escape.key)).filter(|keys| self.hotkeys.register(*keys));
        self.held_escape = held;
    }

    fn release_escape(&mut self) {
        let _held = self.held_escape.take();
        #[cfg(not(windows))]
        if let Some(keys) = _held {
            self.hotkeys.unregister(keys);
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
        self.make_room();
        // The one before comes back when this one only began by accident.
        self.undo_timer.stop();
        self.number += 1;
        _ = self.commands.send(Command::Start(self.number, ready, self.settings.microphone.clone()));
        self.started = Instant::now();
        self.words.clear();
        self.app.set_words("".into());
        self.app.set_tentative("".into());
        self.overlay.set_words("".into());
        self.overlay.set_notice(Notice::None);
        self.app.set_notice(Notice::None);
        self.set_trial(Trial::Idle);
        self.show_silence(false);
        self.set_phase(Phase::Listening);
        self.show_discarded();
        // It may be another screen than for the one before.
        self.screen = None;
        self.show_overlay();
        self.animate();
    }

    fn finish(&mut self, target: Option<platform::Target>) {
        if target.is_some_and(|target| platform::field(target) == Field::Password) {
            // Neither there nor among the notes.
            self.discard(None);
            return self.tell(Notice::Password);
        }
        self.target = target;
        self.set_phase(Phase::Writing);
        _ = self.commands.send(Command::Finish(self.number));
    }

    /// The dictation goes on, whatever comes next.
    fn ask(&mut self) {
        self.ask_timer.start(TimerMode::SingleShot, discard::ASK, || with_main(Main::stop_asking));
        self.show_question(true);
    }

    fn stop_asking(&mut self) {
        self.ask_timer.stop();
        if self.overlay.get_asks() {
            self.show_question(false);
        }
    }

    fn show_question(&mut self, asks: bool) {
        self.app.set_asks(asks);
        self.overlay.set_asks(asks);
        if self.overlay.window().is_visible() {
            self.place_overlay();
        }
    }

    fn show_silence(&mut self, is_silent: bool) {
        if is_silent == self.overlay.get_is_silent() {
            return;
        }
        self.app.set_is_silent(is_silent);
        self.overlay.set_is_silent(is_silent);
        if self.overlay.window().is_visible() {
            self.place_overlay();
        }
    }

    fn discard(&mut self, target: Option<platform::Target>) {
        if self.phase != Phase::Listening {
            return;
        }
        self.set_phase(Phase::Idle);
        if !discard::can_be_restored(self.started.elapsed()) {
            _ = self.commands.send(Command::Discard(self.number));
        } else {
            _ = self.commands.send(Command::Hold(self.number));
            self.discarded = Some(target);
        }
        self.offer_discarded();
    }

    fn offer_discarded(&mut self) {
        if self.discarded.is_some() {
            self.show_discarded();
            self.show_overlay();
            self.undo_timer.start(TimerMode::SingleShot, discard::UNDO, || with_main(Main::forget));
        }
    }

    /// Goes on as if the dictation had been finished instead of discarded.
    fn restore(&mut self) {
        if self.phase != Phase::Idle {
            return;
        }
        let Some(target) = self.discarded.take() else { return };
        self.undo_timer.stop();
        self.show_discarded();
        self.number += 1;
        _ = self.commands.send(Command::Restore(self.number));
        self.target = target;
        self.set_phase(Phase::Writing);
        if self.overlay.window().is_visible() {
            self.place_overlay();
        }
        self.animate();
    }

    fn forget(&mut self) {
        self.discarded = None;
        self.undo_timer.stop();
        _ = self.commands.send(Command::Forget);
        self.show_discarded();
        self.hide_overlay();
    }

    fn show_discarded(&self) {
        let can_restore = self.discarded.is_some() && self.phase == Phase::Idle;
        self.app.set_can_restore(can_restore);
        self.overlay.set_can_restore(can_restore);
        self.tray.set_can_restore(can_restore);
    }

    fn set_phase(&mut self, phase: Phase) {
        if (phase == Phase::Listening) != (self.phase == Phase::Listening) {
            // Escape belongs to the other apps the rest of the time.
            if phase == Phase::Listening {
                self.hotkeys.register(self.escape);
            } else {
                self.hotkeys.unregister(self.escape);
            }
            self.release_escape();
            self.presses = Escape::default();
            self.stop_asking();
            if phase != Phase::Listening {
                self.music.end();
            } else if !(cfg!(target_os = "macos") && self.is_trial()) {
                // There macOS would ask for one more permission just now.
                self.music.begin(self.settings.music);
            }
        }
        self.phase = phase;
        self.level = 0.0;
        self.app.set_phase(phase);
        self.app.set_clock("0:00".into());
        self.overlay.set_clock("0:00".into());
        self.overlay.set_is_long(false);
        self.overlay.set_is_listening(phase == Phase::Listening);
        self.overlay.set_is_writing(phase == Phase::Writing);
        self.tray.set_is_listening(phase == Phase::Listening);
        self.show_update();
        if phase == Phase::Idle {
            self.install_ready_update();
            self.go_on_with_offer();
        }
        self.show_welcome();
    }

    fn on_event(&mut self, number: u32, event: Event) {
        match event {
            Event::Foreign(code, seconds) => return self.on_foreign(number, code, seconds),
            Event::ReadAgain(result) => return self.on_read_again(number, result),
            _ => {}
        }
        // Also those of a discarded one.
        if number != self.number || self.phase == Phase::Idle {
            return;
        }
        match event {
            Event::Heard(update) if self.phase == Phase::Listening => {
                self.level = update.level;
                for phrase in &update.phrases {
                    self.words = worker::join(&self.words, phrase);
                }
                self.show_silence(update.advice == Some(Advice::Silent));
                self.app.set_words(self.words.as_str().into());
                self.app.set_tentative(update.tentative.as_str().into());
                self.overlay.set_words(tail(&worker::join(&self.words, &update.tentative), 90).into());
            }
            // Nobody asked for the text just now, so it does not go into whatever is in front.
            Event::Lost if self.phase == Phase::Listening => self.finish(None),
            Event::Heard(_) | Event::Lost | Event::Foreign(..) | Event::ReadAgain(_) => {}
            Event::Finished(transcript, seconds) => {
                self.set_phase(Phase::Idle);
                self.offers.note = None;
                if transcript.text.is_empty() {
                    self.store.draft().remove();
                    self.set_trial(Trial::NothingHeard);
                    self.offer_discarded();
                    self.tell(Notice::NoSpeech);
                } else {
                    if self.discarded.is_some() {
                        self.forget();
                    }
                    let is_saved = self.save(Note::new(transcript.text.clone(), transcript.language, seconds));
                    self.offers.note = self.notes.first().map(|note| note.at);
                    if !self.land(&transcript.text) && !self.is_quitting {
                        insert(transcript.text, self.target.take(), is_saved);
                    }
                }
            }
            Event::NoMicrophone(reason) => {
                eprintln!("no microphone: {reason}");
                self.set_phase(Phase::Idle);
                self.offer_discarded();
                self.tell(Notice::NoMicrophone);
                self.open();
                self.set_trial(Trial::NoMicrophone);
            }
            Event::Failed(reason, words, seconds) => {
                eprintln!("dictation failed: {reason}");
                self.set_phase(Phase::Idle);
                self.offer_discarded();
                if words.is_empty() {
                    self.tell(Notice::Failed);
                } else if self.save(Note::new(words.clone(), String::new(), seconds)) {
                    self.tell(Notice::Interrupted);
                } else {
                    insert(words, None, false);
                }
                self.set_trial(Trial::Failed);
                self.check_models();
            }
        }
        if self.is_quitting && self.phase == Phase::Idle {
            self.quit();
        }
    }

    fn save(&mut self, note: Note) -> bool {
        let saved = self.store.add(&mut self.notes, note);
        self.show_notes();
        saved.inspect_err(|reason| eprintln!("the note was not saved: {reason}")).is_ok()
    }

    // Light

    fn show_overlay(&mut self) {
        // The window itself shows everything already. An overlay that is there anyway may need another size.
        let window = self.app.window();
        let is_in_front = || {
            let has_focus = window.with_winit_window(winit::window::Window::has_focus).unwrap_or(false);
            #[cfg(target_os = "linux")]
            let has_focus = has_focus || platform::is_ours_in_front();
            has_focus
        };
        if !self.overlay.window().is_visible() && window.is_visible() && is_in_front() {
            return;
        }
        self.show_overlay_anywhere();
    }

    fn show_overlay_anywhere(&mut self) {
        self.place_overlay();
        if !self.overlay.window().is_visible() {
            _ = self.overlay.show();
        }
        // The first time the window comes to be only after this, and only then knows its screen.
        later(Self::place_overlay);
    }

    /// Unless it is still needed.
    fn hide_overlay(&mut self) {
        if self.phase != Phase::Idle || self.discarded.is_some() {
            return;
        }
        if self.overlay.get_notice() != Notice::None || self.overlay.get_shows_offer() {
            return self.place_overlay();
        }
        _ = self.overlay.hide();
        // Nobody else tells it that the pointer is gone.
        self.overlay.window().dispatch_event(WindowEvent::PointerExited);
        self.screen = None;
        self.drag = None;
    }

    fn screens(&self) -> Vec<Screen> {
        let ask = |window: &slint::Window| window.with_winit_window(|window| platform::screens(Some(window)));
        ask(self.overlay.window()).or_else(|| ask(self.app.window())).unwrap_or_else(|| platform::screens(None))
    }

    fn place_overlay(&mut self) {
        let screens = self.screens();
        let with = |id: &Option<String>| screens.iter().find(|screen| Some(&screen.id) == id.as_ref());
        // It stays where it is, unless that screen is gone.
        let screen = with(&self.screen)
            .or_else(|| with(&self.settings.overlay_screen))
            .or_else(|| screens.iter().find(|screen| screen.is_front))
            .or_else(|| screens.first());
        let size = (self.overlay.get_box_width().ceil(), self.overlay.get_box_height());
        let window = self.overlay.window();
        if let Some(Screen { id, area, .. }) = screen {
            self.corner = self.settings.overlay_place.corner(size, area);
            self.screen = Some(id.clone());
            let (x, y) = self.corner;
            #[cfg(target_os = "macos")]
            window.set_position(slint::LogicalPosition::new(x as f32, y as f32));
            #[cfg(not(target_os = "macos"))]
            window.set_position(slint::PhysicalPosition::new(x, y));
        }
        self.size = size;
        window.set_size(LogicalSize::new(size.0, size.1));
        window.with_winit_window(platform::float);
    }

    /// At a point of the overlay. The pointer may be elsewhere already.
    fn grab(&mut self, x: f32, y: f32) {
        let scale = self.scale();
        let from = (self.corner.0 + (x * scale) as i32, self.corner.1 + (y * scale) as i32);
        let grip = (x / self.size.0, y / self.size.1);
        self.drag = Some(Drag { from, grip, is_moving: false, at: Instant::now() });
    }

    /// Follows the pointer, also to another screen.
    fn drag(&mut self, is_last: bool) {
        let scale = self.scale();
        let Some(drag) = &mut self.drag else { return };
        // Some mice tell their place more often than anybody can see.
        if !is_last && drag.at.elapsed() < FRAME / 2 {
            return;
        }
        drag.at = Instant::now();
        let Some(pointer) = platform::pointer() else { return };
        let (across, down) = ((pointer.0 - drag.from.0) as f32, (pointer.1 - drag.from.1) as f32);
        if !drag.is_moving && across.hypot(down) < STILL * scale {
            return;
        }
        drag.is_moving = true;
        let grip = drag.grip;
        let screens = self.screens();
        let Some(screen) = screens.iter().min_by_key(|screen| screen.area.distance(pointer)) else { return };
        let at = |pointer: i32, grip: f32, size: f32| pointer as f32 - grip * size * screen.area.scale;
        let corner = (at(pointer.0, grip.0, self.size.0), at(pointer.1, grip.1, self.size.1));
        self.settings.overlay_place = Place::near(corner, self.size, &screen.area);
        self.screen = Some(screen.id.clone());
        self.place_overlay();
    }

    fn drop(&mut self) {
        self.drag(true);
        if self.drag.take().is_some_and(|drag| drag.is_moving) {
            // Whoever chose a screen and drags the overlay to another one now means that one.
            if self.settings.overlay_screen.is_some() {
                self.settings.overlay_screen.clone_from(&self.screen);
            }
            self.save_settings();
            self.show_overlay_settings();
        }
    }

    /// Of the screen with the overlay.
    fn scale(&self) -> f32 {
        if cfg!(target_os = "macos") { 1.0 } else { self.overlay.window().scale_factor() }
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
            self.hide_overlay();
            self.app.set_wave(Image::default());
            return;
        }
        if self.phase == Phase::Listening {
            let seconds = self.started.elapsed().as_secs();
            let clock: slint::SharedString = format!("{}:{:02}", seconds / 60, seconds % 60).into();
            if clock != self.overlay.get_clock() {
                self.app.set_clock(clock.clone());
                self.overlay.set_clock(clock);
                self.overlay.set_is_long(seconds >= 60);
                if self.discarded.is_some() && discard::can_be_restored(self.started.elapsed()) {
                    self.forget();
                }
                if !self.overlay.window().is_visible() {
                    // It began in the window of Loquara, which may no longer be in front.
                    self.show_overlay();
                } else if self.drag.is_none() {
                    // The screen may have gone or changed meanwhile.
                    self.place_overlay();
                }
            }
        }
        let wave = &mut self.wave;
        let mut draw = |window: &slint::Window, width: f32, height: f32, inset: f32, is_dark: bool| {
            let scale = window.scale_factor();
            wave.draw((width * scale) as u32, (height * scale) as u32, scale, inset, is_dark)
        };
        let (app, overlay) = (&self.app, &self.overlay);
        if overlay.window().is_visible() {
            let (width, height) = (overlay.get_wave_width(), overlay.get_wave_height());
            overlay.set_wave(draw(overlay.window(), width, height, overlay.get_wave_inset(), overlay.get_is_dark()));
        }
        let is_minimized = |window: &winit::window::Window| window.is_minimized() == Some(true);
        if app.window().is_visible() && app.window().with_winit_window(is_minimized) != Some(true) {
            app.set_wave(draw(app.window(), app.get_wave_width(), 170.0, 0.0, app.get_is_dark()));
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

    fn show_microphones(&mut self, found: Vec<(String, String)>) {
        let chosen = self.settings.microphone.as_deref().filter(|id| found.iter().any(|(known, _)| known == id));
        let system = MicrophoneRow { is_chosen: chosen.is_none(), ..Default::default() };
        let others = found.iter().map(|(id, name)| MicrophoneRow {
            id: id.into(),
            name: name.into(),
            is_chosen: chosen == Some(id),
        });
        let rows: Vec<_> = [system].into_iter().chain(others).collect();
        let device =
            |row: &MicrophoneRow| Device { id: row.id.clone(), name: row.name.clone(), is_chosen: row.is_chosen };
        let devices = rows.iter().map(device).collect();
        self.app.set_microphones(ModelRc::new(VecModel::from(rows)));
        self.show_devices(devices);
    }

    fn choose_size(&mut self, is_small: bool) {
        self.settings.overlay_is_small = is_small;
        self.overlay.set_is_small(is_small);
        self.changed_overlay();
    }

    fn choose_screen(&mut self, screen: Option<usize>) {
        let screen = screen.and_then(|index| self.screens_shown.get(index));
        self.settings.overlay_screen = screen.map(|screen| screen.id.clone());
        self.screen = None;
        self.changed_overlay();
    }

    /// Where somebody writes, then one screen after the other.
    fn next_screen(&mut self) {
        let count = self.screens_shown.len();
        let next = self.chosen_screen().map_or(0, |index| index + 1);
        self.choose_screen((next < count && count > 1).then_some(next));
    }

    /// Among those in the settings.
    fn chosen_screen(&self) -> Option<usize> {
        let chosen = self.settings.overlay_screen.as_ref()?;
        self.screens_shown.iter().position(|screen| screen.id == *chosen)
    }

    fn move_light(&mut self, to: LightMove) {
        let Some((index, place)) = Map::of(&self.screens_shown).follow(to.into()) else { return };
        let Some(screen) = self.screens_shown.get(index) else { return };
        self.settings.overlay_place = place;
        // The same as when somebody drags the overlay itself.
        if self.chosen_screen().is_some() {
            self.settings.overlay_screen = Some(screen.id.clone());
        }
        self.light_on = index;
        self.show_light();
    }

    fn step_light(&mut self, across: i32, down: i32) {
        self.settings.overlay_place = self.settings.overlay_place.step(across, down);
        self.changed_overlay();
    }

    fn put_back(&mut self) {
        self.settings.overlay_place = Place::default();
        self.changed_overlay();
    }

    fn changed_overlay(&mut self) {
        self.save_settings();
        self.show_light();
        if self.overlay.window().is_visible() {
            self.place_overlay();
        }
    }

    /// Where the overlay appears, on the map in the settings.
    fn show_light(&mut self) {
        let chosen = self.chosen_screen();
        self.light_on = chosen.unwrap_or(self.light_on);
        let (app, place) = (&self.app, self.settings.overlay_place);
        app.set_overlay_is_small(self.settings.overlay_is_small);
        app.set_overlay_was_moved(place != Place::default());
        app.set_overlay_follows(chosen.is_none());
        app.set_light_on(self.light_on as i32);
        app.set_place_x(place.x.clamp(0.0, 1.0));
        app.set_place_y(place.y.clamp(0.0, 1.0));
    }

    fn show_overlay_settings(&mut self) {
        // Only as long as somebody looks at them.
        let is_open = self.app.get_in_settings();
        self.screens_shown = if is_open { self.screens() } else { Vec::new() };
        self.light_on = self.screens_shown.iter().position(|screen| screen.is_front).unwrap_or(0);
        self.show_light();
        let app = &self.app;
        let sample = |width: f32, height: f32, size: f32| {
            if !is_open {
                return Image::default();
            }
            let scale = app.window().scale_factor() * size;
            Wave::sample((width * scale) as u32, (height * scale) as u32, scale, app.get_is_dark())
        };
        app.set_small_sample(sample(148.0, 40.0, SAMPLE));
        app.set_large_sample(sample(300.0, 38.0, SAMPLE));
        app.set_mark(sample(148.0, 48.0, MARK));
        Map::of(&self.screens_shown).show(&self.screens_shown, app);
    }

    /// As wide as the map has room for.
    fn draw_light(&self, width: f32, height: f32) {
        let scale = self.app.window().scale_factor() * LIGHT;
        let (width, height) = ((width / LIGHT * scale).round() as u32, (height / LIGHT * scale).round() as u32);
        if width > 0 && height > 0 {
            self.app.set_light(Wave::sample(width, height, scale, self.app.get_is_dark()));
        }
    }

    fn set_autostart(&mut self, is_on: bool) {
        // Somebody may have done the same in the system meanwhile.
        if is_on != platform::autostarts()
            && let Err(reason) = platform::set_autostart(is_on)
        {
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
        let is_coming = self.languages.iter().any(|(known, pack, _)| *known == code && self.downloads.has(pack));
        let chosen = &mut self.settings.languages;
        match chosen.iter().position(|known| known == code) {
            // A chosen one that is missing is tried again.
            Some(_) if !is_ready && !is_coming => {}
            Some(index) => _ = chosen.remove(index),
            None => chosen.push(code.to_owned()),
        }
        self.save_settings();
        self.try_download_again();
    }

    fn show_languages(&self) {
        let percent = self.downloads.percent();
        let installed = packs::installed(&self.store.models());
        let mut rows: Vec<LanguageRow> = self
            .languages
            .iter()
            .map(|(code, _, name)| {
                let is_ready = installed.iter().any(|pack| pack.languages.contains(code));
                let is_chosen = self.settings.languages.iter().any(|known| known == code);
                LanguageRow {
                    code: (*code).into(),
                    name: name.as_str().into(),
                    is_chosen,
                    download: if is_chosen && !is_ready { percent } else { -1 },
                }
            })
            .collect();
        rows.sort_by_key(|row| !row.is_chosen);
        self.app.set_languages(ModelRc::new(VecModel::from(rows)));
        self.app.set_download(percent);
        self.app.set_has_language(!self.settings.languages.is_empty());
        self.show_welcome();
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
        if !matches!(notice, Notice::Copied | Notice::NoMicrophone | Notice::DownloadFailed | Notice::UpdateFailed) {
            self.overlay.set_notice(notice);
            self.show_overlay();
        }
        // It tells why the dictation was discarded.
        let time = if notice == Notice::Password { discard::UNDO } else { NOTICE };
        self.notice_timer.start(TimerMode::SingleShot, time, || with_main(Main::clear_notice));
    }

    fn clear_notice(&mut self) {
        self.app.set_notice(Notice::None);
        self.overlay.set_notice(Notice::None);
        self.hide_overlay();
    }
}

/// On a thread, because the system may take its time.
fn look_for_microphones() {
    thread::spawn(|| {
        let found = audio::microphones();
        later(move |main| main.show_microphones(found));
    });
}

/// On a thread, because it waits for the keys and for the other app. What is not among the notes stays in the
/// clipboard.
fn insert(text: String, target: Option<platform::Target>, is_saved: bool) {
    thread::spawn(move || {
        let was_inserted = platform::insert(&text, target, !is_saved);
        later(move |main| match was_inserted {
            Ok(_) if !is_saved => main.tell(Notice::NotSaved),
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
    let end = text.char_indices().rev().nth(count).and_then(|(at, _)| text.get(at..));
    end.map_or(text, |end| end.split_once(' ').map_or(end, |(_, rest)| rest))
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
