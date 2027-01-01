//! Windows that know nothing of X11. Every compositor has its own way to tell of them, and only some take keys.

use std::env;
use std::io::{ErrorKind, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread::spawn;

use serde_json::Value;
use wl_clipboard_rs::copy::{MimeSource, MimeType as Offered, Options, Source};
use wl_clipboard_rs::paste::{ClipboardType, Error, MimeType, Seat, get_contents, get_mime_types_ordered};

use super::hyprland;
use crate::platform::PATIENCE;

pub struct Window {
    pub number: usize,
    pub process: u32,
    pub app: String,
}

pub fn is_here() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty())
}

fn run(program: &str, arguments: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new(program).args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn json(program: &str, arguments: &[&str]) -> Option<Value> {
    serde_json::from_slice(&run(program, arguments)?).ok()
}

fn focused(node: &Value) -> Option<&Value> {
    if node["focused"] == true {
        return Some(node);
    }
    ["nodes", "floating_nodes"].iter().filter_map(|kind| node[kind].as_array()).flatten().find_map(focused)
}

/// The window in front, where the compositor tells.
pub fn window() -> Option<Window> {
    if hyprland::is_here() {
        let window = hyprland::window()?;
        let process = u32::try_from(window.pid).unwrap_or(0);
        return Some(Window { number: window.number(), process, app: window.class });
    }
    let (window, class) = if env::var_os("SWAYSOCK").is_some() {
        let tree = json("swaymsg", &["-t", "get_tree", "-r"])?;
        let window = focused(&tree)?.clone();
        // An empty workspace has the focus as well.
        window["pid"].as_u64()?;
        let class = window["window_properties"]["class"].as_str().map(str::to_owned);
        (window, class)
    } else if env::var_os("NIRI_SOCKET").is_some() {
        (json("niri", &["msg", "--json", "focused-window"])?, None)
    } else {
        return None;
    };
    Some(Window {
        number: window["id"].as_u64()? as usize,
        process: window["pid"].as_u64().and_then(|process| process.try_into().ok()).unwrap_or(0),
        app: window["app_id"].as_str().map(str::to_owned).or(class).unwrap_or_default(),
    })
}

/// Whether the compositor tells of its windows.
pub fn is_talkative() -> bool {
    is_here() && (hyprland::is_here() || ["SWAYSOCK", "NIRI_SOCKET"].iter().any(|name| env::var_os(name).is_some()))
}

/// The name of the screen with the focus.
pub fn screen() -> Option<String> {
    if hyprland::is_here() {
        return hyprland::screen();
    }
    if env::var_os("SWAYSOCK").is_some() {
        let outputs = json("swaymsg", &["-t", "get_outputs", "-r"])?;
        let output = outputs.as_array()?.iter().find(|output| output["focused"] == true)?;
        return output["name"].as_str().map(str::to_owned);
    }
    if env::var_os("NIRI_SOCKET").is_some() {
        return json("niri", &["msg", "--json", "focused-output"])?["name"].as_str().map(str::to_owned);
    }
    None
}

/// Presses the keys that paste in the window in front.
pub fn press_paste(is_terminal: bool) -> bool {
    if hyprland::is_here() {
        let pressed = hyprland::press(if is_terminal { "CTRL SHIFT" } else { "CTRL" }, "V");
        return pressed.inspect_err(|e| eprintln!("Hyprland did not press the keys: {e}")).is_ok();
    }
    let keys: &[&str] = if is_terminal {
        &["-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl"]
    } else {
        &["-M", "ctrl", "-k", "v", "-m", "ctrl"]
    };
    run("wtype", keys).is_some()
}

/// All kinds of what is in the clipboard.
pub type Content = Vec<(String, Vec<u8>)>;

/// Keeps the content out of clipboard managers.
const PRIVATE: &str = "x-kde-passwordManagerHint";
/// Kinds of X11, which mean nothing here.
const NO_CONTENT: [&str; 5] = [PRIVATE, "TARGETS", "TIMESTAMP", "MULTIPLE", "SAVE_TARGETS"];

fn read(kind: &str) -> Option<Vec<u8>> {
    let (mut pipe, _) = get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(kind)).ok()?;
    let (done, content) = channel();
    // The other program may never answer.
    spawn(move || {
        let mut bytes = Vec::new();
        let read = loop {
            match pipe.read_to_end(&mut bytes) {
                Err(reason) if reason.kind() == ErrorKind::Interrupted => {}
                read => break read,
            }
        };
        _ = done.send(read.is_ok().then_some(bytes));
    });
    content.recv_timeout(PATIENCE).ok().flatten()
}

/// Err when this compositor gives the clipboard only to the window in front, or none at all.
pub fn save() -> Result<Content, String> {
    let kinds = match get_mime_types_ordered(ClipboardType::Regular, Seat::Unspecified) {
        Ok(kinds) => kinds,
        Err(Error::ClipboardEmpty | Error::NoMimeType) => return Ok(Vec::new()),
        Err(reason) => return Err(reason.to_string()),
    };
    // Many programs turn a picture into every other kind on request, which takes them long.
    let picture = kinds.iter().find(|kind| *kind == "image/png");
    let picture = picture.or_else(|| kinds.iter().find(|kind| kind.starts_with("image/"))).cloned();
    let is_wanted = |kind: &String| {
        !NO_CONTENT.contains(&kind.as_str()) && (!kind.starts_with("image/") || Some(kind) == picture.as_ref())
    };
    Ok(kinds.into_iter().filter(is_wanted).filter_map(|kind| read(&kind).map(|bytes| (kind, bytes))).collect())
}

pub fn restore(content: Content) -> Result<(), String> {
    use wl_clipboard_rs::copy;
    if content.is_empty() {
        return copy::clear(copy::ClipboardType::Regular, copy::Seat::All).map_err(|e| e.to_string());
    }
    // It may be a password that was kept out of the history. Otherwise it is there already.
    let private = (PRIVATE.to_owned(), b"secret".to_vec());
    let sources = content
        .into_iter()
        .chain([private])
        .map(|(kind, bytes)| MimeSource { source: Source::Bytes(bytes.into()), mime_type: Offered::Specific(kind) });
    let mut options = Options::new();
    options.omit_additional_text_mime_types(true);
    options.copy_multi(sources.collect()).map_err(|e| e.to_string())
}
