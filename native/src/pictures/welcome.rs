//! Every step of the first start, and that the keyboard alone is enough for it.

use slint::platform::Key;

use super::*;
use crate::{Device, Fetching, Hearing, Keys, Letters, Step, Tongue, Trial, WelcomeWindow};

fn list<T: Clone + 'static>(rows: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from_iter(rows))
}

fn key(window: &MinimalSoftwareWindow, key: Key) {
    let text: slint::SharedString = key.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    settle();
}

/// Its pictures in one look, before the one is changed for the next.
struct Stage<'a> {
    window: &'a WelcomeWindow,
    surface: &'a MinimalSoftwareWindow,
    folder: &'a Path,
    look: String,
}

impl Stage<'_> {
    fn take(&self, name: &str) {
        settle();
        save(self.surface, self.folder, &format!("welcome-{}-{name}", self.look));
    }

    fn steps(&self, is_polish: bool, scale: f32) {
        let window = self.window;
        let said = |english: &'static str, polish: &'static str| if is_polish { polish } else { english };
        window.set_fetching(Fetching::Nothing);
        window.set_step(Step::Hello);
        self.take("1-hello");

        let names = if is_polish {
            ["Polski", "Angielski", "Afrikaans", "Albański", "Amharski", "Arabski", "Asamski", "Azerbejdżański"]
        } else {
            ["English", "Polish", "Afrikaans", "Albanian", "Amharic", "Arabic", "Assamese", "Azerbaijani"]
        };
        let tongues = names.iter().enumerate().map(|(index, name)| Tongue {
            code: index.to_string().into(),
            name: (*name).into(),
            is_chosen: index == 0,
        });
        window.set_tongues(list(tongues));
        window.set_has_tongue(true);
        window.set_megabytes(43);
        window.set_step(Step::Languages);
        self.take("2-languages");

        window.set_fetching(Fetching::Coming);
        window.set_percent(18);
        window.set_seconds_left(75);
        window.set_megabytes_left(35);
        let devices = [("", ""), ("a", "Yeti Classic"), ("b", said("Headset", "Zestaw słuchawkowy"))];
        let devices = devices.map(|(id, name)| Device { id: id.into(), name: name.into(), is_chosen: id.is_empty() });
        window.set_devices(list(devices));
        window.set_step(Step::Microphone);
        for (name, hearing) in [
            ("3-microphone-unasked", Hearing::Unasked),
            ("3-microphone-refused", Hearing::Refused),
            ("3-microphone-missing", Hearing::Missing),
            ("3-microphone-broken", Hearing::Broken),
            ("3-microphone-silent", Hearing::Silent),
            ("3-microphone-quiet", Hearing::Quiet),
            ("3-microphone-heard", Hearing::Heard),
        ] {
            window.set_hearing(hearing);
            let mut wave = Wave::default();
            for step in 0..100 {
                let level = 0.55 + 0.3 * (step as f32 * 0.1).sin();
                wave.advance(0.016, if hearing == Hearing::Heard { level } else { 0.0 }, true);
            }
            let (width, height) = (window.get_wave_width() * scale, window.get_wave_height() * scale);
            window.set_wave(wave.draw(width as u32, height as u32, scale, 0.0, window.get_is_dark()));
            self.take(name);
        }

        window.set_percent(47);
        window.set_seconds_left(40);
        window.set_step(Step::Typing);
        window.set_may_type(false);
        self.take("4-typing");
        window.set_may_type(true);
        self.take("4-typing-given");

        window.set_shortcuts(list(["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+Space", "F9"].map(Into::into)));
        window.set_shortcut("Ctrl+Space".into());
        window.set_caps(list(["Ctrl", "Space"].map(Into::into)));
        window.set_chosen_shortcut(0);
        window.set_step(Step::Shortcut);
        window.set_keys(Keys::Untried);
        window.set_fetching(Fetching::Offline);
        self.take("5-shortcut-offline");
        window.set_fetching(Fetching::Coming);
        window.set_keys(Keys::Taken);
        self.take("5-shortcut-taken");
        window.set_keys(Keys::Tried);
        window.set_is_down(true);
        self.take("5-shortcut-pressed");
        window.set_is_down(false);
        window.set_keys(Keys::Replaced);
        window.set_lost_shortcut("Ctrl+Space".into());
        window.set_shortcut("Ctrl+Shift+Space".into());
        window.set_caps(list(["Ctrl", "Shift", "Space"].map(Into::into)));
        window.set_chosen_shortcut(1);
        self.take("5-shortcut-replaced");
        window.set_shortcut("Ctrl+Space".into());

        window.set_autostart(true);
        window.set_step(Step::Start);
        self.take("6-start");

        window.set_step(Step::Trial);
        window.set_percent(64);
        for (name, fetching) in [
            ("7-trial-coming", Fetching::Coming),
            ("7-trial-offline", Fetching::Offline),
            ("7-trial-disk-full", Fetching::DiskFull),
            ("7-trial-broken", Fetching::Broken),
            ("7-trial-storage", Fetching::Storage),
            ("7-trial-no-language", Fetching::Nothing),
            ("7-trial-ready", Fetching::Ready),
        ] {
            window.set_fetching(fetching);
            self.take(name);
        }
        for (name, trial) in [
            ("7-trial-listening", Trial::Listening),
            ("7-trial-writing", Trial::Writing),
            ("7-trial-nothing-heard", Trial::NothingHeard),
            ("7-trial-no-microphone", Trial::NoMicrophone),
            ("7-trial-failed", Trial::Failed),
        ] {
            window.set_trial(trial);
            self.take(name);
        }
        window.set_trial(Trial::Written);
        let text = said(
            "Move the meeting to Tuesday and ask Martha about the samples.",
            "Przełóż spotkanie na wtorek i zapytaj Martę o próbki.",
        );
        window.set_text(text.into());
        // In the middle of its light.
        slint::platform::update_timers_and_animations();
        self.surface.draw_if_needed(|_| ());
        for part in 1..=3 {
            NOW.set(NOW.get() + Duration::from_millis(130));
            slint::platform::update_timers_and_animations();
            save(self.surface, self.folder, &format!("welcome-{}-8-written-{part}", self.look));
        }
        self.take("8-written");
        window.set_text("".into());
        window.set_trial(Trial::Idle);
    }
}

#[test]
#[ignore = "makes pictures to look at"]
fn welcome() {
    let folder = std::env::var("LOQUARA_PICTURES").expect("LOQUARA_PICTURES names the folder");
    let folder = Path::new(&folder);
    slint::platform::set_platform(Box::new(Nowhere)).unwrap();
    let window = WelcomeWindow::new().unwrap();
    window.show().unwrap();
    let [surface] = &WINDOWS.with_borrow(Clone::clone)[..] else { panic!("one window") };
    window.set_has_title_bar(true);
    surface.dispatch_event(WindowEvent::WindowActiveChanged(true));

    let clicks = Rc::new(Cell::new([0; 3]));
    let count = |index: usize| {
        let clicks = clicks.clone();
        move || {
            let mut all = clicks.get();
            all[index] += 1;
            clicks.set(all);
        }
    };
    window.on_go_on(count(0));
    window.on_go_back(count(1));
    window.on_skip(count(2));

    for (language, is_dark, scale, letters, width, height) in [
        ("en", true, 1.0, 1.0, 720.0, 640.0),
        ("en", false, 1.0, 1.0, 720.0, 640.0),
        ("pl", true, 1.0, 1.0, 720.0, 640.0),
        ("pl", false, 1.0, 1.0, 720.0, 640.0),
        // The smallest window, the largest text, and a screen with small pixels.
        ("pl", true, 1.0, 1.0, 520.0, 440.0),
        ("pl", false, 1.0, 1.6, 720.0, 640.0),
        ("en", true, 2.0, 1.0, 720.0, 640.0),
    ] {
        slint::select_bundled_translation(if language == "en" { "" } else { language }).unwrap();
        let scheme = if is_dark { slint::language::ColorScheme::Dark } else { slint::language::ColorScheme::Light };
        Palette::get(&window).set_color_scheme(scheme);
        Letters::get(&window).set_scale(letters);
        surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        surface.set_size(PhysicalSize::new((width * scale) as u32, (height * scale) as u32));
        let theme = if is_dark { "dark" } else { "light" };
        let look = format!("{language}-{theme}-{width}-{}-{}", (scale * 100.0) as u32, (letters * 100.0) as u32);
        Stage { window: &window, surface, folder, look }.steps(language == "pl", scale);
    }

    // Enter goes on in every step, whatever had the keyboard before.
    clicks.set([0; 3]);
    window.set_trial(Trial::Idle);
    let steps =
        [Step::Hello, Step::Languages, Step::Microphone, Step::Typing, Step::Shortcut, Step::Start, Step::Trial];
    for (index, step) in steps.into_iter().enumerate() {
        window.set_step(step);
        settle();
        key(surface, Key::Return);
        assert_eq!(clicks.get(), [index + 1, 0, 0], "{step:?}");
        key(surface, Key::Tab);
    }
    // Every line, button and switch can be reached. A whole round comes back to the main button.
    window.set_step(Step::Shortcut);
    settle();
    let before = clicks.get();
    for _ in 0..4 {
        key(surface, Key::Tab);
    }
    window.on_choose_shortcut({
        let count = count(2);
        move |_| count()
    });
    key(surface, Key::Return);
    assert_eq!(clicks.get()[2], before[2] + 1, "the fourth shortcut");
    key(surface, Key::Tab);
    key(surface, Key::Return);
    assert_eq!(clicks.get()[1], before[1] + 1, "back");
    save(surface, folder, "welcome-keyboard");
    key(surface, Key::Tab);
    key(surface, Key::Return);
    assert_eq!(clicks.get()[0], before[0] + 1, "continue");
}
