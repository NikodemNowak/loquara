//! The first start: languages, microphone, permissions, shortcut and a trial. It has a window of its own, which is
//! gone from memory afterwards.

use std::rc::Rc;
use std::time::{Duration, Instant};

use loquara_core::catalogue;
use loquara_core::store as packs;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::Window;
use slint::{CloseRequestResponse, ComponentHandle, Global, Image, Model, ModelRc, Timer, TimerMode, VecModel};

use super::{FRAME, Main, SHORTCUTS, later, look_for_microphones, with_main};
use crate::platform::{self, Access, Permission};
use crate::preview::{News, Preview};
use crate::wave::Wave;
use crate::{Device, Fetching, Hearing, Keys, Letters, Notice, Phase, Step, Tongue, Trial, WelcomeWindow};
use crate::{fetch, steps};

/// Between two looks at what the system allows meanwhile and which microphones there are.
const LOOK: Duration = Duration::from_millis(500);

pub struct Welcome {
    window: WelcomeWindow,
    step: Step,
    /// Opened from the settings, so nothing has to be finished.
    is_again: bool,
    /// They stay on top also when they are taken out, so that no line jumps away from the pointer.
    offered: Vec<String>,
    chosen: Vec<String>,
    query: String,
    tongues: Rc<VecModel<Tongue>>,
    devices: Rc<VecModel<Device>>,
    /// None until the system told.
    has_microphone: Option<bool>,
    hearing: Hearing,
    preview: Option<Preview>,
    /// News of an older one come too late.
    preview_number: u32,
    level: f32,
    wave: Wave,
    drawn: Instant,
    frames: Timer,
    looks: Timer,
    has_asked_to_type: bool,
    keys: Keys,
    /// The shortcut that another app had already.
    lost_shortcut: String,
    autostart: bool,
    trial: Trial,
    /// What came of the trial.
    text: String,
}

impl Main {
    /// Shows it if there is something to go on with.
    pub(super) fn open_welcome(&mut self) -> bool {
        if self.welcome.is_none() {
            let Some(step) = self.settings.welcome else { return false };
            if let Err(reason) = self.make_welcome(step, false) {
                eprintln!("no window for the first start: {reason}");
                return false;
            }
        }
        if let Some(welcome) = &self.welcome {
            show(&welcome.window);
        }
        self.enter_step();
        true
    }

    /// Somebody wants to see it again.
    pub(super) fn welcome_again(&mut self) {
        if self.welcome.is_none()
            && let Err(reason) = self.make_welcome(Step::Hello, true)
        {
            eprintln!("no window for the introduction: {reason}");
            return self.tell(Notice::Failed);
        }
        _ = self.app.hide();
        self.open_welcome();
    }

    fn make_welcome(&mut self, step: Step, is_again: bool) -> Result<(), slint::PlatformError> {
        let window = WelcomeWindow::new()?;
        window.on_go_on(|| later(Main::go_on));
        window.on_go_back(|| later(Main::go_back));
        window.on_skip(|| later(Main::skip));
        window.on_try_again(|| later(Main::try_download_again));
        window.on_search(|query| {
            later(move |main| {
                if let Some(welcome) = &mut main.welcome {
                    welcome.query = query.trim().to_lowercase();
                }
                main.show_tongues();
            });
        });
        window.on_pick_first(|| later(Main::pick_first));
        window.on_choose_tongue(|code| later(move |main| main.choose_tongue(&code)));
        window.on_choose_device(|id| {
            later(move |main| {
                main.choose_microphone(&id);
                main.listen();
            });
        });
        window.on_choose_shortcut(|index| {
            later(move |main| {
                let Some(keys) = SHORTCUTS.get(index as usize) else { return };
                main.choose_shortcut(keys);
                let is_free = main.shortcut.is_some();
                if let Some(welcome) = &mut main.welcome {
                    welcome.keys = if is_free { Keys::Untried } else { Keys::Taken };
                }
                main.show_welcome();
            });
        });
        window.on_set_autostart(|is_on| {
            later(move |main| {
                if let Some(welcome) = &mut main.welcome {
                    welcome.autostart = is_on;
                }
                main.show_welcome();
            });
        });
        window.on_drag_window(|| {
            later(|main| {
                if let Some(welcome) = &main.welcome {
                    welcome.window.window().with_winit_window(Window::drag_window);
                }
            });
        });
        window.on_close_window(|| {
            later(|main| {
                if let Some(welcome) = &main.welcome {
                    _ = welcome.window.hide();
                }
                main.on_closed();
            });
        });
        window.window().on_close_requested(|| {
            later(Main::on_closed);
            CloseRequestResponse::HideWindow
        });
        window.set_has_title_bar(cfg!(windows));
        window.set_is_mac(cfg!(target_os = "macos"));
        window.set_is_again(is_again);
        window.set_is_wayland(
            cfg!(target_os = "linux") && std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland"),
        );
        Letters::get(&window).set_scale(platform::text_scale());
        window.set_shortcuts(ModelRc::new(VecModel::from_iter(SHORTCUTS.map(|keys| named(keys).into()))));
        let (tongues, devices) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        window.set_tongues(tongues.clone().into());
        window.set_devices(devices.clone().into());

        let likely = steps::likely(&platform::preferred_languages(), &catalogue::languages());
        let mut offered = self.settings.languages.clone();
        let chosen = if offered.is_empty() { likely.clone() } else { offered.clone() };
        // English is the second language of many.
        for code in likely.into_iter().chain(["en".to_owned()]) {
            if !offered.contains(&code) {
                offered.push(code);
            }
        }
        // Another app may have had the usual keys before anybody could choose.
        let (wanted, mut lost_shortcut) = (self.settings.shortcut.clone(), String::new());
        if !is_again && self.shortcut.is_none() {
            for keys in SHORTCUTS.into_iter().filter(|keys| *keys != wanted) {
                self.choose_shortcut(keys);
                if self.shortcut.is_some() {
                    lost_shortcut.clone_from(&wanted);
                    break;
                }
            }
            if self.shortcut.is_none() {
                self.choose_shortcut(&wanted);
            }
        }
        let keys = match &self.shortcut {
            None => Keys::Taken,
            Some(_) if lost_shortcut.is_empty() => Keys::Untried,
            Some(_) => Keys::Replaced,
        };
        self.welcome = Some(Welcome {
            window,
            step,
            is_again,
            offered,
            chosen,
            query: String::new(),
            tongues,
            devices,
            has_microphone: None,
            hearing: Hearing::Opening,
            preview: None,
            preview_number: 0,
            level: 0.0,
            wave: Wave::default(),
            drawn: Instant::now(),
            frames: Timer::default(),
            looks: Timer::default(),
            has_asked_to_type: false,
            keys,
            lost_shortcut,
            // Whoever dictates wants it to be there. They see it before it is done.
            autostart: !is_again || platform::autostarts(),
            trial: Trial::Idle,
            text: String::new(),
        });
        self.show_tongues();
        Ok(())
    }

    // Steps

    /// The main button.
    fn go_on(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        match welcome.step {
            Step::Languages => {
                self.settings.languages.clone_from(&welcome.chosen);
                self.save_settings();
                self.fetch_missing();
            }
            Step::Microphone => match welcome.hearing {
                Hearing::Unasked => return platform::ask_for(Permission::Microphone),
                Hearing::Refused => return platform::open_settings(Permission::Microphone),
                _ => {}
            },
            Step::Typing if !platform::may_type() => {
                // The system asks only once. Later its settings are the only way.
                if std::mem::replace(&mut welcome.has_asked_to_type, true) {
                    platform::open_settings(Permission::Typing);
                } else {
                    platform::ask_for(Permission::Typing);
                }
                return;
            }
            Step::Start => {
                let is_on = welcome.autostart;
                if is_on != platform::autostarts() {
                    self.set_autostart(is_on);
                }
            }
            Step::Trial => return self.go_on_with_trial(),
            Step::Hello | Step::Typing | Step::Shortcut => {}
        }
        self.next_step();
    }

    fn go_on_with_trial(&mut self) {
        let Some(welcome) = &self.welcome else { return };
        match (self.fetching(), welcome.trial) {
            (_, Trial::Written) => self.end_welcome(),
            (Fetching::Nothing, _) => self.go_to(Step::Languages),
            (Fetching::Ready, Trial::NoMicrophone) => self.go_to(Step::Microphone),
            (Fetching::Ready, _) => self.toggle(),
            _ => self.end_welcome(),
        }
    }

    /// The quiet button.
    fn skip(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        match welcome.step {
            // The app works all the same, with what is likely.
            Step::Hello => {
                self.settings.languages.clone_from(&welcome.chosen);
                self.fetch_missing();
                self.end_welcome();
            }
            Step::Trial if welcome.trial == Trial::Written => {
                welcome.trial = Trial::Idle;
                welcome.text.clear();
                self.toggle();
            }
            Step::Trial => self.end_welcome(),
            _ => self.next_step(),
        }
    }

    fn next_step(&mut self) {
        let step = self.welcome.as_ref().and_then(|welcome| steps::next(welcome.step, !platform::may_type()));
        match step {
            Some(step) => self.go_to(step),
            None => self.end_welcome(),
        }
    }

    fn go_back(&mut self) {
        let step = self.welcome.as_ref().and_then(|welcome| steps::back(welcome.step, !platform::may_type()));
        if let Some(step) = step.filter(|_| self.phase == Phase::Idle) {
            self.go_to(step);
        }
    }

    fn go_to(&mut self, step: Step) {
        self.leave_step();
        let Some(welcome) = &mut self.welcome else { return };
        welcome.step = step;
        if !welcome.is_again {
            // Goes on here when Loquara is closed now.
            self.settings.welcome = Some(step);
            self.save_settings();
        }
        self.enter_step();
    }

    /// Also when the window comes back.
    fn enter_step(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        if self.phase == Phase::Idle && welcome.trial != Trial::Written {
            welcome.trial = Trial::Idle;
        }
        match welcome.step {
            Step::Microphone => {
                look_for_microphones();
                self.listen();
                self.look_again_and_again();
            }
            Step::Typing => self.look_again_and_again(),
            _ => {}
        }
        self.show_welcome();
    }

    /// Nothing listens and nothing is painted for a window that nobody sees.
    fn leave_step(&mut self) {
        if let Some(welcome) = &mut self.welcome {
            welcome.stop_listening();
            welcome.looks.stop();
        }
    }

    fn on_closed(&mut self) {
        self.leave_step();
        if self.welcome.as_ref().is_some_and(|welcome| welcome.is_again) {
            self.welcome = None;
        }
    }

    fn end_welcome(&mut self) {
        self.leave_step();
        self.settings.welcome = None;
        self.save_settings();
        if let Some(welcome) = self.welcome.take() {
            _ = welcome.window.hide();
        }
        self.app.set_in_settings(false);
        self.open();
    }

    /// Notices what somebody allowed or connected meanwhile.
    fn look_again_and_again(&mut self) {
        if let Some(welcome) = &self.welcome {
            welcome.looks.start(TimerMode::Repeated, LOOK, || with_main(Main::look));
        }
    }

    fn look(&mut self) {
        let Some(welcome) = &self.welcome else { return };
        match (welcome.step, welcome.hearing) {
            (Step::Microphone, Hearing::Unasked | Hearing::Refused) => {
                if platform::microphone_access() == Access::Given {
                    look_for_microphones();
                    self.listen();
                    // They were in the system settings.
                    self.open_welcome();
                } else {
                    self.show_access();
                }
            }
            (Step::Microphone, Hearing::Missing | Hearing::Broken) => look_for_microphones(),
            (Step::Typing, _) if platform::may_type() => {
                welcome.looks.stop();
                show(&welcome.window);
                self.show_welcome();
            }
            _ => {}
        }
    }

    // Languages

    fn show_tongues(&self) {
        let Some(welcome) = &self.welcome else { return };
        let place = |code: &str| welcome.offered.iter().position(|known| known == code).unwrap_or(usize::MAX);
        let mut found: Vec<_> = self
            .languages
            .iter()
            .filter(|(code, _, name)| welcome.query.is_empty() || matches(name, code, &welcome.query))
            .collect();
        found.sort_by_key(|(code, ..)| place(code));
        let rows = found.iter().map(|(code, _, name)| Tongue {
            code: (*code).into(),
            name: name.as_str().into(),
            is_chosen: welcome.chosen.iter().any(|known| known == code),
        });
        refresh(&welcome.tongues, rows.collect());
        let mut missing: Vec<&str> = Vec::new();
        let installed = packs::installed(&self.store.models());
        for (code, pack, _) in &self.languages {
            if welcome.chosen.iter().any(|known| known == code)
                && !installed.iter().any(|ready| ready.languages.contains(code))
            {
                missing.push(pack);
            }
        }
        let (_, left) = fetch::bytes(&fetch::missing(&self.store.models(), missing));
        welcome.window.set_megabytes(megabytes(left));
        welcome.window.set_has_tongue(!welcome.chosen.is_empty());
    }

    fn choose_tongue(&mut self, code: &str) {
        let Some(welcome) = &mut self.welcome else { return };
        match welcome.chosen.iter().position(|known| known == code) {
            Some(index) => _ = welcome.chosen.remove(index),
            None => welcome.chosen.push(code.to_owned()),
        }
        self.show_tongues();
    }

    /// Enter in the search field takes what is on top of the list.
    fn pick_first(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        if let Some(first) = welcome.tongues.row_data(0).filter(|_| !welcome.query.is_empty()) {
            let code = first.code.to_string();
            if !welcome.chosen.contains(&code) {
                welcome.chosen.push(code.clone());
            }
            if !welcome.offered.contains(&code) {
                welcome.offered.insert(0, code);
            }
            welcome.query.clear();
            welcome.window.set_query("".into());
        }
        self.show_tongues();
    }

    // Microphone

    fn show_access(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        let hearing = match platform::microphone_access() {
            Access::Unasked => Hearing::Unasked,
            Access::Refused => Hearing::Refused,
            Access::Given => return,
        };
        if welcome.hearing != hearing {
            welcome.hearing = hearing;
            self.show_welcome();
        }
    }

    /// Only for the line that moves.
    fn listen(&mut self) {
        let Some(welcome) = &mut self.welcome else { return };
        welcome.stop_listening();
        if platform::microphone_access() != Access::Given {
            return self.show_access();
        }
        welcome.hearing = if welcome.has_microphone == Some(false) { Hearing::Missing } else { Hearing::Opening };
        if welcome.hearing == Hearing::Opening {
            welcome.preview_number += 1;
            let number = welcome.preview_number;
            welcome.preview = Some(Preview::open(self.settings.microphone.clone(), move |news| {
                later(move |main| main.on_preview(number, news));
            }));
            welcome.drawn = Instant::now();
            let frame = if tries("slow") { FRAME * 3 } else { FRAME };
            welcome.frames.start(TimerMode::Repeated, frame, || {
                with_main(|main| {
                    if let Some(welcome) = &mut main.welcome {
                        welcome.paint();
                    }
                });
            });
        }
        self.show_welcome();
    }

    fn on_preview(&mut self, number: u32, news: News) {
        let Some(welcome) = &mut self.welcome else { return };
        if welcome.preview.is_none() || number != welcome.preview_number {
            return;
        }
        let hearing = match news {
            News::Broken => {
                welcome.stop_listening();
                look_for_microphones();
                Hearing::Broken
            }
            News::Level { level, has_heard, is_silent } => {
                welcome.level = level;
                match (is_silent, has_heard) {
                    (true, _) => Hearing::Silent,
                    (_, true) => Hearing::Heard,
                    _ => Hearing::Quiet,
                }
            }
        };
        if welcome.hearing != hearing {
            welcome.hearing = hearing;
            self.show_welcome();
        }
    }

    /// The system told which ones there are, without the one it uses itself.
    pub(super) fn show_devices(&mut self, rows: Vec<Device>) {
        let Some(welcome) = &mut self.welcome else { return };
        let has_changed = rows.len() != welcome.devices.row_count();
        // A rehearsal plays a file, also on a computer without a microphone.
        let has_microphone = rows.len() > 1 || (cfg!(feature = "rehearsal") && std::env::var("LOQUARA_SOUND").is_ok());
        refresh(&welcome.devices, rows);
        welcome.has_microphone = Some(has_microphone);
        if welcome.step != Step::Microphone || !welcome.window.window().is_visible() {
            return;
        }
        match welcome.hearing {
            Hearing::Unasked | Hearing::Refused => {}
            Hearing::Missing if has_microphone => self.listen(),
            // Something was connected or taken away, so the same one may work now.
            Hearing::Broken if has_microphone && has_changed => self.listen(),
            Hearing::Missing => {}
            _ if !has_microphone => {
                welcome.stop_listening();
                welcome.hearing = Hearing::Missing;
                self.show_welcome();
            }
            _ => {}
        }
    }

    // Shortcut and trial

    /// True when the keys only had to show that they work.
    pub(super) fn try_shortcut(&mut self, is_pressed: bool) -> bool {
        let Some(welcome) = &mut self.welcome else { return false };
        let window = welcome.window.window();
        if !window.is_visible() || welcome.step == Step::Trial || self.phase != Phase::Idle {
            return false;
        }
        if welcome.step == Step::Shortcut {
            welcome.window.set_is_down(is_pressed);
            if is_pressed {
                welcome.keys = Keys::Tried;
                self.show_welcome();
            }
            return true;
        }
        // In another app they do what they always do.
        window.with_winit_window(Window::has_focus).unwrap_or(false)
    }

    /// Somebody tries to dictate just here.
    pub(super) fn is_trial(&self) -> bool {
        self.welcome.as_ref().is_some_and(|welcome| welcome.step == Step::Trial && welcome.window.window().is_visible())
    }

    /// Takes the text of the trial instead of another app.
    pub(super) fn land(&mut self, text: &str) -> bool {
        if !self.is_trial() || self.target.is_some() {
            return false;
        }
        if let Some(welcome) = &mut self.welcome {
            welcome.text = text.to_owned();
        }
        self.set_trial(Trial::Written);
        true
    }

    pub(super) fn set_trial(&mut self, trial: Trial) {
        if let Some(welcome) = &mut self.welcome {
            welcome.trial = trial;
            if trial != Trial::Written {
                welcome.text.clear();
            }
        }
        self.show_welcome();
    }

    /// Whether the chosen languages are there.
    fn fetching(&self) -> Fetching {
        if self.settings.languages.is_empty() {
            return Fetching::Nothing;
        }
        let installed = packs::installed(&self.store.models());
        let is_ready = |code: &String| installed.iter().any(|pack| pack.languages.contains(&code.as_str()));
        // The first one is enough to begin.
        if self.settings.languages.iter().any(is_ready) {
            return Fetching::Ready;
        }
        self.downloads.trouble().unwrap_or(Fetching::Coming)
    }

    pub(super) fn show_welcome(&self) {
        let Some(welcome) = &self.welcome else { return };
        let window = &welcome.window;
        let fetching = self.fetching();
        let percent = self.downloads.percent();
        // During the other steps all languages count.
        window.set_fetching(if welcome.step != Step::Trial && fetching == Fetching::Ready && percent >= 0 {
            self.downloads.trouble().unwrap_or(Fetching::Coming)
        } else {
            fetching
        });
        window.set_percent(percent.max(0));
        window.set_seconds_left(self.downloads.time_left().map_or(-1, |time| time.as_secs() as i32));
        window.set_megabytes_left(megabytes(self.downloads.left()).max(1));
        window.set_hearing(welcome.hearing);
        window.set_may_type(platform::may_type());
        window.set_keys(welcome.keys);
        window.set_lost_shortcut(named(&welcome.lost_shortcut).into());
        let shortcut = named(&self.settings.shortcut);
        if window.get_shortcut() != shortcut {
            window.set_caps(ModelRc::new(VecModel::from_iter(shortcut.split('+').map(Into::into))));
        }
        window.set_shortcut(shortcut.into());
        let chosen = SHORTCUTS.iter().position(|keys| *keys == self.settings.shortcut);
        window.set_chosen_shortcut(chosen.map_or(-1, |index| index as i32));
        window.set_autostart(welcome.autostart);
        window.set_trial(match self.phase {
            Phase::Listening => Trial::Listening,
            Phase::Writing => Trial::Writing,
            Phase::Idle => welcome.trial,
        });
        window.set_text(welcome.text.as_str().into());
        // Last, as the window moves its focus and begins at the top again.
        window.set_step(welcome.step);
        #[cfg(feature = "rehearsal")]
        crate::rehearsal::report(format!(
            "{:?} {:?} {:?} {:?} {:?} {} {}",
            welcome.step,
            window.get_fetching(),
            welcome.hearing,
            welcome.keys,
            window.get_trial(),
            if window.get_may_type() { "types" } else { "asks" },
            window.get_percent(),
        ));
    }
}

impl Welcome {
    fn stop_listening(&mut self) {
        self.preview = None;
        self.frames.stop();
        self.level = 0.0;
        self.wave = Wave::default();
        self.window.set_wave(Image::default());
    }

    fn paint(&mut self) {
        let passed = self.drawn.elapsed().as_secs_f32();
        self.drawn = Instant::now();
        eprintln!("paint after {passed}");
        if tries("nopaint") {
            return;
        }
        if tries("kick") {
            self.window.window().with_winit_window(Window::request_redraw);
        }
        self.wave.advance(passed, self.level, true);
        let scale = self.window.window().scale_factor();
        let (width, height) = (self.window.get_wave_width() * scale, self.window.get_wave_height() * scale);
        self.window.set_wave(self.wave.draw(width as u32, height as u32, scale, 0.0, self.window.get_is_dark()));
    }
}

fn tries(what: &str) -> bool {
    std::env::var("LOQUARA_TRY").is_ok_and(|all| all.contains(what))
}

fn show(window: &WelcomeWindow) {
    if !(tries("guard") && window.window().is_visible()) && !tries("focusonly") || !window.window().is_visible() {
        _ = window.show();
    }
    window.window().with_winit_window(|window| {
        eprintln!("show: focus {} visible {:?}", window.has_focus(), window.is_visible());
        platform::round(window);
        if tries("showonly") || tries("guard") && window.has_focus() {
            return;
        }
        window.set_minimized(false);
        window.focus_window();
    });
}

/// As the keys are called on the keyboard.
fn named(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl", "Control").replace("Alt", "Option").replace("Cmd", "Command")
    } else {
        keys.to_owned()
    }
}

fn megabytes(bytes: u64) -> i32 {
    bytes.div_ceil(1_000_000) as i32
}

/// Whether a word of the name begins like this, also without the accents that a keyboard may lack.
fn matches(name: &str, code: &str, query: &str) -> bool {
    let plain = |text: &str| -> String { text.to_lowercase().chars().map(without_accent).collect() };
    let (name, query) = (plain(name), plain(query));
    code == query || name.starts_with(&query) || name.split([' ', '(', '-']).any(|word| word.starts_with(&query))
}

fn without_accent(letter: char) -> char {
    match letter {
        'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'ć' | 'č' | 'ç' => 'c',
        'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ı' => 'i',
        'ł' => 'l',
        'ń' | 'ñ' | 'ň' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ő' => 'o',
        'ś' | 'š' | 'ş' => 's',
        'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ű' => 'u',
        'ý' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Changes only what is different, so that the keyboard stays where it is.
fn refresh<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        return model.set_vec(rows);
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_languages_without_accents() {
        assert!(matches("Łotewski", "lv", "lot"));
        assert!(matches("Chinese (Simplified)", "zh-Hans", "simp"));
        assert!(matches("Polski", "pl", "pl"));
        assert!(matches("Español", "es", "espan"));
        assert!(!matches("Polski", "pl", "ski"));
    }

    #[test]
    fn a_line_that_stays_is_not_made_anew() {
        let model = VecModel::from(vec![1, 2, 3]);
        refresh(&model, vec![1, 5, 3]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [1, 5, 3]);
        refresh(&model, vec![7]);
        assert_eq!(model.iter().collect::<Vec<_>>(), [7]);
    }
}
