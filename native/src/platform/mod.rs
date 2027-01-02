//! What the operating system has to do for us.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::Duration;

use arboard::Clipboard;

mod keys;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(unix)]
#[path = "unix.rs"]
mod system;
mod welcome;

pub use keys::Shortcuts;
#[cfg(windows)]
pub use system::HeldEscape;
#[cfg(any(windows, target_os = "linux"))]
pub use system::prepare;
pub use system::{
    autostarts, field, float, is_first, language_name, locale, pointer, round, screens, set_autostart, target,
    target_behind_menu,
};
#[cfg(target_os = "linux")]
pub use system::{is_ours_in_front, keep_to_x11};
pub use welcome::{
    Access, Permission, ask_for, may_type, microphone_access, open_settings, preferred_languages, text_scale,
};

/// What another start of Loquara wants from the one that runs: `loquara --toggle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Show,
    Toggle,
    Discard,
}

impl Order {
    #[cfg(unix)]
    const ALL: [Self; 3] = [Self::Show, Self::Toggle, Self::Discard];

    pub fn from_arguments() -> Self {
        let has = |order| std::env::args().skip(1).any(|argument| argument == order);
        if has("--toggle") {
            Self::Toggle
        } else if has("--discard") {
            Self::Discard
        } else {
            Self::Show
        }
    }
}

/// A window that can get text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    window: usize,
    process: u32,
}

/// What the system tells of the place where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// A text, or something the system does not know.
    Text,
    Password,
    /// Nothing there takes a text, or not from Loquara.
    None,
}

/// A screen or a part of it. In pixels, on macOS in points, as both systems count
/// across all screens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// How many of these units a point has.
    pub scale: f32,
}

#[derive(Debug, Clone)]
pub struct Screen {
    /// Stays the same as long as the screen is connected.
    pub id: String,
    /// All of it.
    pub bounds: Area,
    /// Between the bars of the system.
    pub area: Area,
    /// With the window that has the focus.
    pub is_front: bool,
}

impl Area {
    /// How far a point is from it, squared.
    pub fn distance(&self, (x, y): (i32, i32)) -> i64 {
        let past = |at: i32, from: i32, to: i32| i64::from((from - at).max(at - to + 1).max(0));
        past(x, self.left, self.right).pow(2) + past(y, self.top, self.bottom).pow(2)
    }
}

/// Kept open: on Linux the text is gone from the clipboard as soon as the program lets go of it.
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

fn with_clipboard<T>(act: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>) -> Result<T, String> {
    let mut held = CLIPBOARD.lock().map_err(|e| e.to_string())?;
    let clipboard = match &mut *held {
        Some(clipboard) => clipboard,
        none => none.insert(Clipboard::new().map_err(|e| e.to_string())?),
    };
    act(clipboard).map_err(|e| e.to_string())
}

pub fn copy(text: &str) -> Result<(), String> {
    with_clipboard(|clipboard| clipboard.set_text(text))
}

/// How long to wait for a program that turns its content into many kinds when somebody asks for them.
const PATIENCE: Duration = Duration::from_millis(300);
/// The other program reads the clipboard only when it gets to it.
const PASTING: Duration = Duration::from_secs(1);

/// What was in the clipboard before Loquara put this text there, until it is given back.
static BEFORE: Mutex<Option<(String, system::Saved)>> = Mutex::new(None);

fn before() -> MutexGuard<'static, Option<(String, system::Saved)>> {
    BEFORE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn has(text: &str) -> bool {
    with_clipboard(|clipboard| clipboard.get_text()).is_ok_and(|now| now == text)
}

/// Puts the text into the window, if it is still in front, and gives them their clipboard back. False when the
/// text only waits in the clipboard.
///
/// With `stays` the text is left there as well.
pub fn insert(text: &str, target: Option<Target>, stays: bool) -> Result<bool, String> {
    {
        let mut before = before();
        // Unless the text of the dictation before is still there.
        let saved = match before.take() {
            Some((ours, saved)) if has(&ours) => Some(saved),
            _ => system::save(),
        };
        with_clipboard(|clipboard| system::keep_private(clipboard.set()).text(text))?;
        *before = saved.map(|saved| (text.to_owned(), saved));
    }
    let field = target.map_or(Field::None, system::field);
    let reason = if field != Field::Text {
        "nothing there takes a text"
    } else if !system::keys_released() {
        "keys are still pressed"
    } else if self::target() != target {
        "the focus went elsewhere"
    } else if !target.is_some_and(system::press_paste) {
        "the system refused the keys"
    } else {
        ""
    };
    if !reason.is_empty() {
        eprintln!("the text waits in the clipboard: {reason}");
        *before() = None;
        return Ok(false);
    }
    if stays {
        *before() = None;
        return Ok(true);
    }
    sleep(PASTING);
    // The next dictation may be there already.
    if before().as_ref().is_some_and(|(ours, _)| ours == text) {
        give_back();
    }
    Ok(true)
}

/// The clipboard, unless somebody copied something else meanwhile.
pub fn give_back() {
    let Some((text, saved)) = before().take() else { return };
    if has(&text)
        && let Err(reason) = system::restore(saved)
    {
        eprintln!("the clipboard was not given back: {reason}");
    }
}
