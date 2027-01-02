//! X11, and Wayland where the compositor lets somebody else press keys. Elsewhere the text waits in the clipboard.

use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use arboard::{Set, SetExtLinux};
use raw_window_handle::HasWindowHandle;
use slint::winit_030::winit::window::Window;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

pub mod hyprland;
mod polish;
mod wayland;

use super::clipboard;
use super::home;
use crate::platform::{Area, Field, Screen, Target};

const CONTROL: u32 = 0xffe3;
const SHIFT: u32 = 0xffe1;
/// Room for a panel, in points, where nobody tells what is free.
const BAR: f32 = 48.0;

/// What was in the clipboard. Under Wayland the one of X11 belongs to whoever uses XWayland.
pub enum Saved {
    X11(clipboard::Saved),
    Wayland(wayland::Content),
}

pub fn save() -> Option<Saved> {
    if wayland::is_here() {
        match wayland::save() {
            Ok(content) => return content.map(Saved::Wayland),
            Err(reason) => eprintln!("the clipboard of X11 instead: {reason}"),
        }
    }
    clipboard::save().map(Saved::X11)
}

pub fn restore(saved: Saved) -> Result<(), String> {
    match saved {
        Saved::X11(saved) => clipboard::restore(saved),
        Saved::Wayland(content) => wayland::restore(content),
    }
}

/// Whether the windows of Loquara have to use XWayland: under Wayland itself no window knows its place, and the
/// overlay would take the focus.
pub fn keep_to_x11() -> bool {
    wayland::is_here() && env::var_os("DISPLAY").is_some_and(|display| !display.is_empty())
}

/// Omarchy leaves the size of X11 windows to themselves, and nothing tells them what it should be. For the beginning,
/// before there are threads.
pub fn prepare() {
    const NAME: &str = "WINIT_X11_SCALE_FACTOR";
    if env::var_os(NAME).is_none()
        && keep_to_x11()
        && let Some(scale) = hyprland::scale()
    {
        // SAFETY: nothing else runs yet.
        unsafe { env::set_var(NAME, scale.to_string()) };
    }
}

/// Clipboard managers leave it alone.
pub fn keep_private(set: Set<'_>) -> Set<'_> {
    set.exclude_from_history()
}

/// The window in front, unless it is one of ours.
pub fn target() -> Option<Target> {
    if wayland::is_talkative() {
        let window = wayland::window().filter(|window| window.process != std::process::id())?;
        return Some(Target { window: window.number, process: window.process });
    }
    let find = || -> Result<Option<Target>, Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let Some(window) = in_front(&x, root(&x, screen)?)? else { return Ok(None) };
        let process = numbers(&x, window, b"_NET_WM_PID", AtomEnum::CARDINAL)?.first().copied().unwrap_or(0);
        Ok((process != std::process::id()).then_some(Target { window: window as usize, process }))
    };
    find().unwrap_or_else(|reason| {
        eprintln!("the window in front is not known: {reason}");
        None
    })
}

/// The shortcut grabs the keyboard, and X11 then tells our window that it lost the focus. The window manager knows better.
pub fn is_ours_in_front() -> bool {
    if wayland::is_talkative() {
        return false;
    }
    let ask = || -> Result<bool, Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let Some(window) = in_front(&x, root(&x, screen)?)? else { return Ok(false) };
        let process = numbers(&x, window, b"_NET_WM_PID", AtomEnum::CARDINAL)?;
        Ok(process.first() == Some(&std::process::id()))
    };
    ask().unwrap_or(false)
}

fn root(x: &RustConnection, screen: usize) -> Result<u32, &'static str> {
    x.setup().roots.get(screen).map(|screen| screen.root).ok_or("no such screen")
}

/// A menu of the notification area leaves the keys where they are.
pub use target as target_behind_menu;

fn numbers(x: &RustConnection, window: u32, name: &[u8], kind: AtomEnum) -> Result<Vec<u32>, Box<dyn Error>> {
    let name = x.intern_atom(false, name)?.reply()?.atom;
    let property = x.get_property(false, window, name, kind, 0, 256)?.reply()?;
    Ok(property.value32().map(Iterator::collect).unwrap_or_default())
}

fn in_front(x: &RustConnection, root: u32) -> Result<Option<u32>, Box<dyn Error>> {
    // The focus itself may be on a part of the window.
    let mut window = numbers(x, root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?.first().copied().unwrap_or(0);
    if window == 0 {
        window = x.get_input_focus()?.reply()?.focus;
    }
    // Nothing, or whatever is under the pointer.
    Ok((window > 1).then_some(window))
}

/// Asks the server every time, as winit may not notice that a screen is gone.
pub fn screens(window: Option<&Window>) -> Vec<Screen> {
    let scale = window.map_or(1.0, |window| window.scale_factor() as f32);
    let ask = || -> Result<_, Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let root = root(&x, screen)?;
        // What the bars leave free of all screens together.
        let desktop = numbers(&x, root, b"_NET_CURRENT_DESKTOP", AtomEnum::CARDINAL)?.first().copied().unwrap_or(0);
        let free = numbers(&x, root, b"_NET_WORKAREA", AtomEnum::CARDINAL)?;
        let free = free.as_chunks().0.get(desktop as usize).map(|free| free.map(|part| part as i32));
        let mut screens = Vec::new();
        let mut primary = 0;
        for monitor in x.randr_get_monitors(root, true)?.reply()?.monitors {
            let (left, top) = (i32::from(monitor.x), i32::from(monitor.y));
            let (right, bottom) = (left + i32::from(monitor.width), top + i32::from(monitor.height));
            let whole = Area { left, top, right, bottom, scale };
            let mut area = whole;
            if let Some([left, top, width, height]) = free {
                area.left = area.left.max(left);
                area.top = area.top.max(top);
                area.right = area.right.min(left + width);
                area.bottom = area.bottom.min(top + height);
            }
            if free.is_none() || area.left >= area.right || area.top >= area.bottom {
                area = Area { bottom: bottom - (BAR * scale) as i32, ..whole };
            }
            if monitor.primary {
                primary = screens.len();
            }
            let id = String::from_utf8_lossy(&x.get_atom_name(monitor.name)?.reply()?.name).into_owned();
            screens.push(Screen { id, bounds: whole, area, is_front: false });
        }
        // The one with the middle of the window in front. It may be gone by now.
        let middle = || -> Result<Option<(i32, i32)>, Box<dyn Error>> {
            let Some(front) = in_front(&x, root)? else { return Ok(None) };
            let size = x.get_geometry(front)?.reply()?;
            let half = |length: u16| (length / 2) as i16;
            let at = x.translate_coordinates(front, root, half(size.width), half(size.height))?.reply()?;
            Ok(Some((at.dst_x.into(), at.dst_y.into())))
        };
        // XWayland has the same names for the screens.
        let named = wayland::screen().and_then(|name| screens.iter().position(|screen| screen.id == name));
        let middle = middle().ok().flatten();
        let nearest = |at| screens.iter().enumerate().min_by_key(|(_, screen)| screen.area.distance(at));
        let front = named.or_else(|| middle.and_then(nearest).map(|(index, _)| index));
        if let Some(screen) = screens.get_mut(front.unwrap_or(primary)) {
            screen.is_front = true;
        }
        Ok(screens)
    };
    ask().unwrap_or_else(|reason| {
        eprintln!("the screens are not known: {reason}");
        Vec::new()
    })
}

/// Where the pointer is among all screens.
pub fn pointer() -> Option<(i32, i32)> {
    let (x, screen) = RustConnection::connect(None).ok()?;
    let at = x.query_pointer(root(&x, screen).ok()?).ok()?.reply().ok()?;
    Some((at.root_x.into(), at.root_y.into()))
}

/// The window manager knows nothing of the overlay, so it never gets the focus.
pub fn float(_: &impl HasWindowHandle) {}

/// Waits until the keys of the shortcut are up, or Ctrl+V would become something else.
pub fn keys_released() -> bool {
    // XWayland knows only of the keys in its own windows.
    if wayland::is_talkative() {
        return true;
    }
    let wait = || -> Result<bool, Box<dyn Error>> {
        let (x, _) = RustConnection::connect(None)?;
        let start = Instant::now();
        while x.query_keymap()?.reply()?.keys.iter().any(|&keys| keys != 0) {
            if start.elapsed() > Duration::from_secs(2) {
                return Ok(false);
            }
            sleep(Duration::from_millis(5));
        }
        Ok(true)
    };
    wait().unwrap_or(false)
}

/// The desktop and its panels take no text. X11 knows nothing of the parts of a window.
pub fn field(target: Target) -> Field {
    if wayland::is_talkative() {
        return Field::Text;
    }
    let is_desktop = || -> Result<bool, Box<dyn Error>> {
        let (x, _) = RustConnection::connect(None)?;
        let kinds = numbers(&x, target.window as u32, b"_NET_WM_WINDOW_TYPE", AtomEnum::ATOM)?;
        for name in ["_NET_WM_WINDOW_TYPE_DESKTOP", "_NET_WM_WINDOW_TYPE_DOCK"] {
            if kinds.contains(&x.intern_atom(false, name.as_bytes())?.reply()?.atom) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if is_desktop().unwrap_or(false) { Field::None } else { Field::Text }
}

/// In a terminal Ctrl+V means something else, so they paste with Shift as well.
fn is_terminal(app: &str) -> bool {
    let app = app.to_lowercase();
    let names =
        ["term", "konsole", "kitty", "alacritty", "tilix", "ghostty", "ptyxis", "kgx", "org.gnome.console", "foot"];
    names.iter().any(|name| app.contains(name))
}

fn is_x11_terminal(x: &RustConnection, window: u32) -> Result<bool, Box<dyn Error>> {
    let class = x.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)?.reply()?.value;
    Ok(is_terminal(&String::from_utf8_lossy(&class)))
}

pub fn press_paste(target: Target) -> bool {
    if wayland::is_talkative() {
        return wayland::window().is_some_and(|window| wayland::press_paste(is_terminal(&window.app)));
    }
    let press = || -> Result<(), Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let root = root(&x, screen)?;
        let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
        let map = x.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        let key = |symbol: u32| {
            let at = map.keysyms.chunks(map.keysyms_per_keycode.into()).position(|key| key.contains(&symbol));
            at.map(|at| first + at as u8).ok_or("no such key on this keyboard")
        };
        let mut keys = vec![key(CONTROL)?, key('v'.into())?];
        if is_x11_terminal(&x, target.window as u32)? {
            keys.insert(1, key(SHIFT)?);
        }
        let presses = keys.iter().map(|key| (KEY_PRESS_EVENT, *key));
        for (kind, key) in presses.chain(keys.iter().rev().map(|key| (KEY_RELEASE_EVENT, *key))) {
            x.xtest_fake_input(kind, key, 0, root, 0, 0, 0)?.check()?;
        }
        Ok(())
    };
    press().is_ok()
}

/// Such as `pl-PL`.
pub fn locale() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| env::var(name).ok().filter(|v| !v.is_empty()));
    set.unwrap_or_default().split('.').next().unwrap_or_default().replace('_', "-")
}

/// Linux has no such list, so these are the names of the languages in the languages of Loquara.
pub fn language_name(tag: &str) -> Option<String> {
    if locale().starts_with("pl") {
        return polish::language_name(tag).map(Into::into);
    }
    let name = match tag {
        "af" => "Afrikaans",
        "am" => "Amharic",
        "ar" => "Arabic",
        "as" => "Assamese",
        "az" => "Azerbaijani",
        "ba" => "Bashkir",
        "be" => "Belarusian",
        "bg" => "Bulgarian",
        "bn" => "Bengali",
        "bs" => "Bosnian",
        "ckb" => "Kurdish (Sorani)",
        "cs" => "Czech",
        "da" => "Danish",
        "de" => "German",
        "el" => "Greek",
        "en" => "English",
        "es" => "Spanish",
        "et" => "Estonian",
        "fa" => "Persian",
        "fi" => "Finnish",
        "fr" => "French",
        "gu" => "Gujarati",
        "he" => "Hebrew",
        "hi" => "Hindi",
        "hr" => "Croatian",
        "hu" => "Hungarian",
        "hy" => "Armenian",
        "id" => "Indonesian",
        "is" => "Icelandic",
        "it" => "Italian",
        "ja" => "Japanese",
        "ka" => "Georgian",
        "kk" => "Kazakh",
        "km" => "Khmer",
        "kmr" => "Kurdish (Kurmanji)",
        "kn" => "Kannada",
        "ko" => "Korean",
        "ky" => "Kyrgyz",
        "lo" => "Lao",
        "lt" => "Lithuanian",
        "lv" => "Latvian",
        "mk" => "Macedonian",
        "ml" => "Malayalam",
        "mn" => "Mongolian",
        "mr" => "Marathi",
        "ms" => "Malay",
        "my" => "Burmese",
        "nb" => "Norwegian (Bokmål)",
        "nl" => "Dutch",
        "nn" => "Norwegian (Nynorsk)",
        "or" => "Odia",
        "pa" => "Punjabi",
        "pl" => "Polish",
        "pt" => "Portuguese",
        "ro" => "Romanian",
        "ru" => "Russian",
        "si" => "Sinhala",
        "sk" => "Slovak",
        "sl" => "Slovenian",
        "sq" => "Albanian",
        "sr" => "Serbian (Cyrillic)",
        "sr-Latn" => "Serbian (Latin)",
        "sv" => "Swedish",
        "ta" => "Tamil",
        "te" => "Telugu",
        "tg" => "Tajik",
        "th" => "Thai",
        "tk" => "Turkmen",
        "tr" => "Turkish",
        "tt" => "Tatar",
        "uk" => "Ukrainian",
        "ur" => "Urdu",
        "uz-Cyrl" => "Uzbek (Cyrillic)",
        "uz-Latn" => "Uzbek (Latin)",
        "vi" => "Vietnamese",
        "yue" => "Cantonese",
        "zh-Hans" => "Chinese (Simplified)",
        "zh-Hant" => "Chinese (Traditional)",
        _ => return None,
    };
    Some(name.to_owned())
}

pub fn autostart_file() -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(home()?.join(".config")))?;
    Some(config.join("autostart/io.loquara.native.desktop"))
}

pub fn autostart_entry(program: &str) -> String {
    let program = program.replace('\\', r"\\").replace('"', r#"\""#).replace('%', "%%");
    format!("[Desktop Entry]\nType=Application\nName=Loquara\nExec=\"{program}\" --hidden\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_language_has_a_name() {
        for language in loquara_core::catalogue::languages() {
            assert!(super::language_name(language.tag).is_some(), "{}", language.tag);
            assert!(super::polish::language_name(language.tag).is_some(), "{}", language.tag);
        }
    }
}
