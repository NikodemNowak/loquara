//! Loquara for the desktop: hear, recognize, insert. No browser inside.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod discard;
mod fetch;
mod map;
mod music;
#[cfg(test)]
mod pictures;
mod place;
mod platform;
mod preview;
#[cfg(feature = "rehearsal")]
mod rehearsal;
mod steps;
mod store;
mod update;
mod wave;
mod worker;

/// Made from `ui/*.slint`.
mod ui {
    #![allow(clippy::restriction)]
    slint::include_modules!();
}
use ui::*;

fn main() {
    if std::env::args().any(|argument| argument == music::GIVE_BACK) {
        return music::guard();
    }
    if std::env::args().nth(1).as_deref() == Some(update::APPLY_ARG) {
        return update::apply_from_args();
    }
    update::cleanup_from_args();
    if let Err(reason) = app::run() {
        eprintln!("Loquara: {reason}");
        std::process::exit(1);
    }
}
