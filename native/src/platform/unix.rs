//! What macOS and Linux have in common.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

use raw_window_handle::HasWindowHandle;

use crate::platform::Order;
use crate::store::Store;

#[cfg(not(target_os = "macos"))]
#[path = "linux_clipboard.rs"]
mod clipboard;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod desktop;
#[cfg(not(target_os = "macos"))]
#[path = "linux.rs"]
mod desktop;

pub use desktop::{
    Saved, field, float, keep_private, keys_released, language_name, locale, pointer, press_paste, restore, save,
    screens, target, target_behind_menu,
};
#[cfg(target_os = "linux")]
pub use desktop::{hyprland, is_ours_in_front, keep_to_x11, prepare};

/// False when Loquara already runs; that one gets the order. Otherwise calls `on_asked` whenever another start
/// brings one.
pub fn is_first(order: Order, on_asked: impl Fn(Order) + Send + 'static) -> bool {
    let Some(folder) = Store::default_folder() else { return true };
    // A rehearsal does not get in the way of the real one.
    let socket = folder.join(if cfg!(feature = "rehearsal") { "rehearsal.socket" } else { "show.socket" });
    if let Ok(mut stream) = UnixStream::connect(&socket) {
        _ = stream.write_all(&[order as u8]);
        return false;
    }
    // Left behind by one that did not end well.
    _ = fs::remove_file(&socket);
    _ = fs::create_dir_all(&folder);
    if let Ok(listener) = UnixListener::bind(&socket) {
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                // One that says nothing is an older version.
                let mut order = [Order::Show as u8];
                if let Ok(mut stream) = stream {
                    _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    _ = stream.read_exact(&mut order);
                }
                on_asked(Order::ALL.into_iter().find(|known| [*known as u8] == order).unwrap_or(Order::Show));
            }
        });
    }
    true
}

pub fn round(_: &impl HasWindowHandle) {}

pub fn autostarts() -> bool {
    desktop::autostart_file().is_some_and(|file| file.exists())
}

pub fn set_autostart(is_on: bool) -> Result<(), String> {
    let write = |file: &Path| -> io::Result<()> {
        if !is_on {
            return fs::remove_file(file);
        }
        fs::create_dir_all(file.parent().unwrap_or(file))?;
        fs::write(file, desktop::autostart_entry(&env::current_exe()?.display().to_string()))
    };
    let file = desktop::autostart_file().ok_or("no home folder")?;
    write(&file).map_err(|e| e.to_string())
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}
