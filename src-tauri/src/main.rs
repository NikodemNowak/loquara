#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if loquara_lib::worker::main_if_requested() {
        return;
    }
    loquara_lib::run();
}
