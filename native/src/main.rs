//! Loquara for the desktop: hear, recognize, insert. No browser inside.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod platform;
#[cfg(feature = "rehearsal")]
mod rehearsal;
mod store;
mod wave;
mod worker;

slint::include_modules!();

fn main() {
    if let Err(reason) = app::run() {
        eprintln!("Loquara: {reason}");
        std::process::exit(1);
    }
}
