//! X11, also under Wayland for the apps that use XWayland. Elsewhere the text waits in the clipboard.

use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use arboard::{Set, SetExtLinux};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

use super::home;
use crate::platform::Target;

const CONTROL: u32 = 0xffe3;

/// Clipboard managers leave it alone.
pub fn keep_private(set: Set<'_>) -> Set<'_> {
    set.exclude_from_history()
}

/// The window in front, unless it is one of ours.
pub fn target() -> Option<Target> {
    let find = || -> Result<Option<Target>, Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let number = |window, name: &[u8], kind| -> Result<u32, Box<dyn Error>> {
            let name = x.intern_atom(false, name)?.reply()?.atom;
            let property = x.get_property(false, window, name, kind, 0, 1)?.reply()?;
            Ok(property.value32().and_then(|mut values| values.next()).unwrap_or(0))
        };
        // While a grabbed key is down the focus may belong to nobody, so the window manager is asked first.
        let mut window = number(x.setup().roots[screen].root, b"_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?;
        if window == 0 {
            window = x.get_input_focus()?.reply()?.focus;
        }
        // Nothing, or whatever is under the pointer.
        if window <= 1 {
            return Ok(None);
        }
        let process = number(window, b"_NET_WM_PID", AtomEnum::CARDINAL)?;
        Ok((process != std::process::id()).then_some(Target { window: window as usize, process }))
    };
    find().unwrap_or_else(|reason| {
        eprintln!("the window in front is not known: {reason}");
        None
    })
}

/// Waits until the keys of the shortcut are up, or Ctrl+V would become something else.
pub fn keys_released() -> bool {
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

pub fn press_paste() -> bool {
    let press = || -> Result<(), Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let root = x.setup().roots[screen].root;
        let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
        let map = x.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        let key = |symbol: u32| {
            let at = map.keysyms.chunks(map.keysyms_per_keycode.into()).position(|key| key.contains(&symbol));
            at.map(|at| first + at as u8).ok_or("no such key on this keyboard")
        };
        let (control, v) = (key(CONTROL)?, key('v'.into())?);
        for (kind, key) in
            [(KEY_PRESS_EVENT, control), (KEY_PRESS_EVENT, v), (KEY_RELEASE_EVENT, v), (KEY_RELEASE_EVENT, control)]
        {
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

/// Linux has no such list, so these are the names of the languages in English.
pub fn language_name(tag: &str) -> Option<String> {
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
        }
    }
}
