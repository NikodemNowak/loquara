//! Pictures of the interface without a window, for whoever changes it:
//! `LOQUARA_PICTURES=folder cargo test pictures -- --ignored`

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, ModelRc, PhysicalSize, VecModel};

use crate::wave::Wave;
use crate::{App, LanguageRow, MicrophoneRow, Notice, Overlay, Palette, ScreenRow};

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(Vec::new()) };
    static NOW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

struct Nowhere;

impl Platform for Nowhere {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        WINDOWS.with_borrow_mut(|all| all.push(window.clone()));
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        NOW.get()
    }
}

/// Lets every animation come to its end.
fn settle() {
    for _ in 0..5 {
        NOW.set(NOW.get() + Duration::from_millis(200));
        slint::platform::update_timers_and_animations();
    }
}

fn save(window: &MinimalSoftwareWindow, folder: &Path, name: &str) {
    let size = window.size();
    let mut buffer = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| _ = renderer.render(&mut buffer, size.width as usize));
    let file = File::create(folder.join(format!("{name}.png"))).unwrap();
    let mut picture = png::Encoder::new(file, size.width, size.height);
    picture.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = buffer.iter().flat_map(|pixel| [pixel.red, pixel.green, pixel.blue]).collect();
    picture.write_header().unwrap().write_image_data(&bytes).unwrap();
}

fn point(window: &MinimalSoftwareWindow, at: Option<(f32, f32)>) {
    window.dispatch_event(match at {
        Some((x, y)) => WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) },
        None => WindowEvent::PointerExited,
    });
    settle();
}

fn press(window: &MinimalSoftwareWindow, (x, y): (f32, f32)) {
    let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
    point(window, Some((x, y)));
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

fn fit(overlay: &Overlay, window: &MinimalSoftwareWindow, scale: f32) {
    let (width, height) = (overlay.get_box_width().ceil(), overlay.get_box_height());
    window.set_size(PhysicalSize::new((width * scale).round() as u32, (height * scale).round() as u32));
    let mut wave = Wave::default();
    for step in 0..100 {
        wave.advance(0.016, 0.55 + 0.3 * (step as f32 * 0.1).sin(), true);
    }
    let (width, height) = ((width * scale) as u32, (overlay.get_wave_height() * scale) as u32);
    overlay.set_wave(wave.draw(width, height, scale, overlay.get_wave_inset(), overlay.get_is_dark()));
}

#[test]
#[ignore = "makes pictures to look at"]
fn pictures() {
    let folder = std::env::var("LOQUARA_PICTURES").expect("LOQUARA_PICTURES names the folder");
    let folder = Path::new(&folder);
    slint::platform::set_platform(Box::new(Nowhere)).unwrap();
    let (app, overlay) = (App::new().unwrap(), Overlay::new().unwrap());
    app.show().unwrap();
    overlay.show().unwrap();
    let [for_app, for_overlay] = &WINDOWS.with_borrow(Clone::clone)[..] else { panic!("two windows") };

    let clicks = Rc::new(Cell::new([0; 4]));
    let count = |index: usize| {
        let clicks = clicks.clone();
        move || {
            let mut all = clicks.get();
            all[index] += 1;
            clicks.set(all);
        }
    };
    overlay.on_discarded_it(count(0));
    overlay.on_finished(count(1));
    overlay.on_restored(count(2));
    overlay.on_dropped(count(3));

    for (language, scale, is_dark) in [
        ("pl", 1.0, true),
        ("pl", 1.0, false),
        ("pl", 1.5, true),
        ("pl", 1.5, false),
        ("pl", 2.0, true),
        ("pl", 2.0, false),
        ("en", 1.5, true),
    ] {
        // The language of the source has no translation to choose.
        slint::select_bundled_translation(if language == "en" { "" } else { language }).unwrap();
        let theme = if is_dark { "dark" } else { "light" };
        let name = |what: &str| format!("{what}-{language}-{theme}-{}", (scale * 100.0) as u32);
        let scheme = if is_dark { slint::language::ColorScheme::Dark } else { slint::language::ColorScheme::Light };
        Palette::get(&app).set_color_scheme(scheme);
        Palette::get(&overlay).set_color_scheme(scheme);
        for window in [for_app, for_overlay] {
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        }

        overlay.set_clock("0:42".into());
        overlay.set_paste_keys("Ctrl+V".into());
        overlay.set_words("Jakiekolwiek korekty lub żądania powinny trafiać najpierw do biura".into());
        for is_small in [false, true] {
            overlay.set_is_small(is_small);
            let size = if is_small { "small" } else { "large" };
            let (width, height) = if is_small { (148.0, 40.0) } else { (300.0, 60.0) };
            let (left, right) = ((22.0, height / 2.0), (width - 22.0, height / 2.0));
            let take = |what: &str| {
                settle();
                fit(&overlay, for_overlay, scale);
                save(for_overlay, folder, &name(&format!("overlay-{size}-{what}")));
            };
            overlay.set_is_listening(true);
            take("listening");
            for (what, at) in [("hover", (width / 2.0, 12.0)), ("hover-discard", left), ("hover-finish", right)] {
                point(for_overlay, Some(at));
                take(what);
            }
            clicks.set([0; 4]);
            press(for_overlay, left);
            press(for_overlay, right);
            // The body does nothing by itself.
            press(for_overlay, (width / 2.0, 12.0));
            assert_eq!(clicks.get(), [1, 1, 0, 1]);
            // Somebody who holds it lets go of another button first.
            let position = LogicalPosition::new(width / 2.0, 12.0);
            for_overlay.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            for_overlay.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Right });
            for_overlay.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Right });
            assert_eq!(clicks.get(), [1, 1, 0, 1]);
            for_overlay.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            assert_eq!(clicks.get(), [1, 1, 0, 2]);
            point(for_overlay, None);
            overlay.set_is_listening(false);
            overlay.set_is_writing(true);
            take("writing");
            overlay.set_is_writing(false);
            overlay.set_can_restore(true);
            take("discarded");
            press(for_overlay, (overlay.get_box_width() - if is_small { 30.0 } else { 80.0 }, height / 2.0));
            press(for_overlay, left);
            assert_eq!(clicks.get()[..3], [1, 1, 1]);
            point(for_overlay, None);
            overlay.set_can_restore(false);
            for (what, notice) in [("clipboard", Notice::Clipboard), ("nothing", Notice::NoSpeech)] {
                overlay.set_notice(notice);
                take(what);
            }
            overlay.set_notice(Notice::None);
        }

        for_app.set_size(PhysicalSize::new((720.0 * scale) as u32, (640.0 * scale) as u32));
        app.set_version(env!("CARGO_PKG_VERSION").into());
        app.set_has_language(true);
        app.set_has_title_bar(true);
        app.set_shortcut("Ctrl+Space".into());
        let shortcuts = ["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+Space", "F9"].map(Into::into);
        app.set_shortcuts(ModelRc::new(VecModel::from(shortcuts.to_vec())));
        app.set_can_restore(true);
        settle();
        save(for_app, folder, &name("window-discarded"));
        app.set_can_restore(false);
        app.set_in_settings(true);
        app.set_overlay_was_moved(true);
        let sample = |width: f32, height: f32| {
            let scale = scale * 0.7;
            Wave::sample((width * scale) as u32, (height * scale) as u32, scale, is_dark)
        };
        app.set_small_sample(sample(148.0, 40.0));
        app.set_large_sample(sample(300.0, 38.0));
        let screen = |id: &str, number, is_chosen| ScreenRow { id: id.into(), name: "".into(), number, is_chosen };
        let screens = vec![screen("", 0, true), screen("1", 1, false), screen("2", 2, false)];
        app.set_screens(ModelRc::new(VecModel::from(screens)));
        let system = MicrophoneRow { is_chosen: true, ..Default::default() };
        app.set_microphones(ModelRc::new(VecModel::from(vec![system])));
        let polish = LanguageRow { code: "pl".into(), name: "Polski".into(), is_chosen: true, download: -1 };
        app.set_languages(ModelRc::new(VecModel::from(vec![polish])));
        settle();
        save(for_app, folder, &name("settings"));
        app.set_overlay_is_small(true);
        for_app.set_size(PhysicalSize::new((520.0 * scale) as u32, (640.0 * scale) as u32));
        settle();
        save(for_app, folder, &name("settings-narrow"));
        app.set_overlay_is_small(false);
        app.set_in_settings(false);
    }
}
