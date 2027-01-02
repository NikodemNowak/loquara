//! Pictures of the interface without a window, for whoever changes it:
//! `LOQUARA_PICTURES=folder cargo test pictures -- --ignored`

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, ModelRc, PhysicalSize, VecModel};

use crate::map::Map;
use crate::platform::{Area, Screen};
use crate::wave::Wave;
use crate::{App, LanguageRow, MicrophoneRow, Notice, OfferStep, Overlay, Palette, Phase};

mod welcome;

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
    let (width, height) = ((overlay.get_wave_width() * scale) as u32, (overlay.get_wave_height() * scale) as u32);
    overlay.set_wave(wave.draw(width, height, scale, overlay.get_wave_inset(), overlay.get_is_dark()));
}

/// Left, top, width and height of the screens, with the first one in front.
const ARRANGEMENTS: [&[(i32, i32, i32, i32)]; 5] = [
    &[(0, 0, 1920, 1080)],
    &[(0, 0, 1920, 1080), (1920, 0, 1920, 1080)],
    // One upright.
    &[(0, 0, 2560, 1440), (2560, 300, 1920, 1080), (-1080, -240, 1080, 1920)],
    &[(0, 0, 3440, 1440), (760, 1440, 1920, 1080)],
    // Very wide.
    &[(0, 0, 5120, 1440)],
];

fn show_screens(app: &App, count: usize) -> Vec<Screen> {
    let screens = ARRANGEMENTS[count - 1].iter().enumerate().map(|(index, &(left, top, width, height))| {
        let bounds = Area { left, top, right: left + width, bottom: top + height, scale: 1.0 };
        let area = Area { bottom: bounds.bottom - 48, ..bounds };
        Screen { id: format!(r"\\.\DISPLAY{}", index + 1), bounds, area, is_front: index == 0 }
    });
    let screens: Vec<Screen> = screens.collect();
    Map::of(&screens).show(&screens, app);
    screens
}

/// Click, drag, double click and keys on the map of three screens. In points of a window of 720 by 640.
fn use_the_map(app: &App, window: &MinimalSoftwareWindow, folder: &Path, name: &str) {
    let screens = show_screens(app, 3);
    app.set_overlay_follows(true);
    app.set_light_on(0);
    app.set_place_x(0.5);
    app.set_place_y(1.0);
    settle();
    let done = Rc::new(RefCell::new(Vec::new()));
    let say = |what: &'static str| {
        let done = done.clone();
        move || done.borrow_mut().push(what.to_string())
    };
    app.on_choose_screen({
        let done = done.clone();
        move |index| done.borrow_mut().push(format!("screen {index}"))
    });
    app.on_step_light({
        let done = done.clone();
        move |across, down| done.borrow_mut().push(format!("step {across} {down}"))
    });
    app.on_drop_light(say("drop"));
    app.on_put_back(say("back"));
    app.on_next_screen(say("next"));
    app.on_move_light({
        let app = app.as_weak();
        move |to| {
            let (index, place) = Map::of(&screens).follow(to.into()).unwrap();
            let app = app.unwrap();
            app.set_light_on(index as i32);
            app.set_place_x(place.x);
            app.set_place_y(place.y);
        }
    });

    let (light, right_screen) = ((333.0, 404.0), (480.0, 365.0));
    press(window, right_screen);
    settle();
    assert_eq!(done.take(), ["screen 1"]);

    let button = PointerEventButton::Left;
    let at = |(x, y): (f32, f32)| LogicalPosition::new(x, y);
    point(window, Some(light));
    for _ in 0..2 {
        window.dispatch_event(WindowEvent::PointerPressed { position: at(light), button });
        window.dispatch_event(WindowEvent::PointerReleased { position: at(light), button });
    }
    settle();
    assert_eq!(done.take(), ["back"]);

    window.dispatch_event(WindowEvent::PointerPressed { position: at(light), button });
    for to in [(360.0, 395.0), (430.0, 380.0), right_screen] {
        window.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(app.get_light_on(), 1);
    assert!((app.get_place_x() - 0.5).abs() < 0.1 && app.get_place_y() < 0.6, "{}", app.get_place_y());
    save(window, folder, &format!("{name}-dragged"));
    window.dispatch_event(WindowEvent::PointerReleased { position: at(right_screen), button });
    settle();
    assert_eq!(done.take(), ["drop"]);
    point(window, None);

    for key in [Key::Tab, Key::LeftArrow, Key::DownArrow, Key::Space, Key::Home] {
        window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
    settle();
    assert_eq!(done.take(), ["step -1 0", "step 0 1", "next", "back"]);
    save(window, folder, &format!("{name}-keys"));
    // Takes the focus away.
    app.set_in_settings(false);
    save(window, folder, "window");
    app.set_in_settings(true);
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
            overlay.set_is_long(true);
            take("long");
            point(for_overlay, Some((width / 2.0, 12.0)));
            take("long-hover");
            point(for_overlay, None);
            overlay.set_is_long(false);
            overlay.set_is_silent(true);
            take("silent");
            overlay.set_is_silent(false);
            for (what, at) in [("hover", (width / 2.0, 12.0)), ("hover-discard", left), ("hover-finish", right)] {
                point(for_overlay, Some(at));
                take(what);
            }
            point(for_overlay, None);
            overlay.set_asks(true);
            take("asks");
            point(for_overlay, Some((width / 2.0, 12.0)));
            take("asks-hover");
            overlay.set_asks(false);
            fit(&overlay, for_overlay, scale);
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
            overlay.set_notice(Notice::Password);
            take("discarded-password");
            overlay.set_can_restore(false);
            for (what, notice) in [
                ("clipboard", Notice::Clipboard),
                ("nothing", Notice::NoSpeech),
                ("failed", Notice::Failed),
                ("interrupted", Notice::Interrupted),
                ("not-saved", Notice::NotSaved),
                ("password", Notice::Password),
            ] {
                overlay.set_notice(notice);
                take(what);
            }
            overlay.set_notice(Notice::None);
            overlay.set_offer_language(if language == "pl" { "niemiecki" } else { "German" }.into());
            overlay.set_offer_size(35);
            overlay.set_offer_percent(62);
            for (what, step) in [
                ("asks", OfferStep::Asks),
                ("fetching", OfferStep::Fetching),
                ("reading", OfferStep::Reading),
                ("done", OfferStep::Done),
            ] {
                overlay.set_offer(step);
                take(&format!("offer-{what}"));
                assert!(overlay.get_box_width() < 480.0, "{what} is too wide");
            }
            overlay.set_offer(OfferStep::None);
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
        app.set_update_version("0.16.0".into());
        app.set_is_mac(false);
        app.set_update_busy(false);
        settle();
        save(for_app, folder, &name("window-update"));
        app.set_is_mac(true);
        settle();
        save(for_app, folder, &name("window-update-mac"));
        app.set_is_mac(false);
        app.set_update_busy(true);
        settle();
        save(for_app, folder, &name("window-update-busy"));
        app.set_update_busy(false);
        app.set_update_version("".into());
        app.set_notice(Notice::UpdateFailed);
        settle();
        save(for_app, folder, &name("window-update-failed"));
        app.set_notice(Notice::None);
        app.set_phase(Phase::Listening);
        app.set_words("Jakiekolwiek korekty powinny trafiać najpierw do biura".into());
        app.set_clock("0:42".into());
        app.set_asks(true);
        settle();
        save(for_app, folder, &name("window-asks"));
        app.set_asks(false);
        app.set_is_silent(true);
        settle();
        save(for_app, folder, &name("window-silent"));
        app.set_is_silent(false);
        app.set_phase(Phase::Idle);
        app.set_notice(Notice::NotSaved);
        settle();
        save(for_app, folder, &name("window-not-saved"));
        app.set_notice(Notice::None);
        app.set_in_settings(true);
        app.set_overlay_was_moved(true);
        let sample = |width: f32, height: f32| {
            let scale = scale * 0.7;
            Wave::sample((width * scale) as u32, (height * scale) as u32, scale, is_dark)
        };
        app.set_small_sample(sample(148.0, 40.0));
        app.set_large_sample(sample(300.0, 38.0));
        app.set_mark(Wave::sample((44.0 * scale) as u32, (14.0 * scale) as u32, scale * 0.3, is_dark));
        app.on_draw_light({
            let app = app.as_weak();
            move |width, height| {
                let light = Wave::sample((width * scale) as u32, (height * scale) as u32, scale * 0.45, is_dark);
                app.unwrap().set_light(light);
            }
        });
        // Another picture of the same size does not tell the map that the light is an old one.
        app.invoke_draw_light(68.0, 18.0);
        show_screens(&app, 2);
        app.set_overlay_follows(true);
        app.set_light_on(0);
        app.set_overlay_was_moved(false);
        app.set_place_x(0.5);
        app.set_place_y(1.0);
        let system = MicrophoneRow { is_chosen: true, ..Default::default() };
        app.set_microphones(ModelRc::new(VecModel::from(vec![system])));
        let polish = LanguageRow { code: "pl".into(), name: "Polski".into(), is_chosen: true, download: -1 };
        app.set_languages(ModelRc::new(VecModel::from(vec![polish])));
        settle();
        save(for_app, folder, &name("settings"));
        app.set_check_updates(true);
        app.set_update_version("0.16.0".into());
        for_app.set_size(PhysicalSize::new((720.0 * scale) as u32, (1120.0 * scale) as u32));
        settle();
        save(for_app, folder, &name("settings-update"));
        app.set_update_version("".into());
        for_app.set_size(PhysicalSize::new((720.0 * scale) as u32, (640.0 * scale) as u32));
        for count in 1..=ARRANGEMENTS.len() {
            show_screens(&app, count);
            app.set_overlay_follows(true);
            settle();
            save(for_app, folder, &name(&format!("map-{count}")));
        }
        use_the_map(&app, for_app, folder, &name("map"));
        show_screens(&app, 3);
        app.set_overlay_follows(false);
        app.set_light_on(2);
        app.set_overlay_was_moved(true);
        app.set_place_x(1.0);
        app.set_place_y(0.0);
        settle();
        save(for_app, folder, &name("map-chosen"));
        show_screens(&app, 2);
        app.set_overlay_follows(true);
        app.set_light_on(0);
        app.set_overlay_was_moved(false);
        app.set_place_x(0.5);
        app.set_place_y(1.0);
        app.set_overlay_is_small(true);
        for_app.set_size(PhysicalSize::new((520.0 * scale) as u32, (640.0 * scale) as u32));
        settle();
        save(for_app, folder, &name("settings-narrow"));
        app.set_overlay_is_small(false);
        app.set_in_settings(false);
    }
}
