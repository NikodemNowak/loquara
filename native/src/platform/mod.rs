//! What the operating system has to do for us.

use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use arboard::Clipboard;

#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(unix)]
#[path = "unix.rs"]
mod system;
mod welcome;

#[cfg(windows)]
pub use system::HeldEscape;
pub use system::{autostarts, float, is_first, language_name, locale, pointer, round, screens, set_autostart, target};
pub use welcome::{
    Access, Permission, ask_for, may_type, microphone_access, open_settings, preferred_languages, text_scale,
};

/// A window that can get text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    window: usize,
    process: u32,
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

/// Puts the text into the window, if it is still in front, and gives them their clipboard back. False when the
/// text only waits in the clipboard.
pub fn insert(text: &str, target: Option<Target>) -> Result<bool, String> {
    let before = with_clipboard(|clipboard| {
        let before = clipboard.get_text().ok();
        system::keep_private(clipboard.set()).text(text)?;
        Ok(before)
    })?;
    let reason = if target.is_none() {
        "nothing had the focus at the start"
    } else if !system::keys_released() {
        "keys are still pressed"
    } else if self::target() != target {
        "the focus went elsewhere"
    } else if !system::press_paste() {
        "the system refused the keys"
    } else {
        ""
    };
    if !reason.is_empty() {
        eprintln!("the text waits in the clipboard: {reason}");
        return Ok(false);
    }
    if let Some(before) = before {
        // The other program reads the clipboard only when it gets to it.
        sleep(Duration::from_millis(400));
        with_clipboard(|clipboard| {
            // Somebody may have copied something else meanwhile.
            if clipboard.get_text().is_ok_and(|now| now == text) {
                // It may be a password that was kept out of the history. Otherwise it is there already.
                _ = system::keep_private(clipboard.set()).text(before);
            }
            Ok(())
        })?;
    }
    Ok(true)
}
