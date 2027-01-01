//! Hyprland keeps the keys and the windows of Wayland to itself, but it can be asked. Since 0.55 in Lua, before that in
//! the words of its old settings; what one of them does not understand, the other does.

use std::env;
use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{sleep, spawn};
use std::time::Duration;

use global_hotkey::hotkey::{HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use serde::Deserialize;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// A shortcut is known to Hyprland under this name and its number.
const NAME: &str = "loquara";
const PATIENCE: Duration = Duration::from_secs(1);

#[derive(Deserialize)]
pub struct Window {
    address: String,
    pub pid: i64,
    pub class: String,
}

impl Window {
    /// Stays the same as long as the window is there.
    pub fn number(&self) -> usize {
        usize::from_str_radix(self.address.trim_start_matches("0x"), 16).unwrap_or(0)
    }
}

#[derive(Deserialize)]
struct Monitor {
    name: String,
    focused: bool,
    scale: f32,
}

#[derive(Deserialize)]
struct Setting {
    #[serde(default)]
    bool: bool,
    #[serde(default)]
    int: i64,
}

#[derive(Deserialize)]
struct Bind {
    modmask: u32,
    key: String,
    #[serde(default)]
    submap: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    arg: String,
}

fn socket(name: &str) -> Option<PathBuf> {
    let instance = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("hypr").join(instance).join(name))
}

pub fn is_here() -> bool {
    socket(".socket.sock").is_some_and(|socket| socket.exists())
}

fn ask(request: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket(".socket.sock").ok_or("no Hyprland")?)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(request.as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

fn tell(request: &str) -> Result<()> {
    let answer = ask(request)?;
    if answer.trim() == "ok" { Ok(()) } else { Err(answer.trim().into()) }
}

/// The window in front. None when there is none.
pub fn window() -> Option<Window> {
    serde_json::from_str(&ask("j/activewindow").ok()?).ok()
}

fn monitor() -> Option<Monitor> {
    let monitors: Vec<Monitor> = serde_json::from_str(&ask("j/monitors").ok()?).ok()?;
    monitors.into_iter().find(|monitor| monitor.focused)
}

/// The name of the screen with the focus.
pub fn screen() -> Option<String> {
    monitor().map(|monitor| monitor.name)
}

/// How much larger windows of X11 have to draw themselves. None when Hyprland enlarges them.
pub fn scale() -> Option<f32> {
    let setting: Setting = serde_json::from_str(&ask("j/getoption xwayland:force_zero_scaling").ok()?).ok()?;
    (setting.bool || setting.int != 0).then(monitor)?.map(|monitor| monitor.scale)
}

/// Presses keys in the window in front, whatever somebody holds down meanwhile.
pub fn press(mods: &str, key: &str) -> Result<()> {
    let state = |state| {
        tell(&format!("dispatch hl.dsp.send_key_state({{ mods = '{mods}', key = '{key}', state = '{state}' }})"))
    };
    if state("down").is_err() {
        return tell(&format!("dispatch sendshortcut {mods}, {key}, activewindow"));
    }
    // Both at once may leave the key pressed.
    sleep(Duration::from_millis(30));
    state("up")
}

/// As Hyprland writes them, and the same as a number.
fn mods(keys: HotKey) -> (String, u32) {
    let all = [
        (Modifiers::SHIFT, "SHIFT", 1),
        (Modifiers::CONTROL, "CTRL", 4),
        (Modifiers::ALT, "ALT", 8),
        (Modifiers::SUPER, "SUPER", 64),
    ];
    let held = all.into_iter().filter(|(modifier, ..)| keys.mods.contains(*modifier));
    held.fold((String::new(), 0), |(names, mask), (_, name, bit)| (format!("{names}{name} "), mask | bit))
}

/// The name of the key for xkb.
fn key(keys: HotKey) -> String {
    let name = keys.key.to_string();
    let letter = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit"));
    letter.map_or_else(|| if name == "Space" { "space".to_owned() } else { name.clone() }, str::to_lowercase)
}

/// The shortcuts of Loquara among those of Hyprland.
pub struct Shortcuts(Arc<Mutex<Vec<HotKey>>>);

fn lock(keys: &Mutex<Vec<HotKey>>) -> MutexGuard<'_, Vec<HotKey>> {
    keys.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shortcuts {
    pub fn new() -> Self {
        Self(Arc::default())
    }

    /// Calls `on_key` from a thread of its own.
    pub fn listen(&self, on_key: impl Fn(GlobalHotKeyEvent) + Send + 'static) {
        let keys = Arc::clone(&self.0);
        spawn(move || {
            let Some(socket) = socket(".socket2.sock") else { return };
            let stream = match UnixStream::connect(socket) {
                Ok(stream) => stream,
                Err(reason) => return eprintln!("Hyprland does not tell of the keys: {reason}"),
            };
            for line in BufReader::new(stream).split(b'\n').map_while(std::result::Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if line.starts_with("configreloaded>>") {
                    // It forgets what was not in its settings.
                    for keys in lock(&keys).iter() {
                        _ = bind(*keys).inspect_err(|e| eprintln!("the shortcut is lost: {e}"));
                    }
                } else if let Some(event) = event(&line) {
                    on_key(event);
                }
            }
        });
    }

    pub fn register(&self, hotkey: HotKey) -> Result<()> {
        let mut keys = lock(&self.0);
        if keys.contains(&hotkey) {
            return Ok(());
        }
        let (_, mask) = mods(hotkey);
        let name = key(hotkey);
        let binds: Vec<Bind> = serde_json::from_str(&ask("j/binds")?)?;
        let is_taken = binds.iter().any(|bind| {
            let is_ours = bind.description == NAME || bind.arg.starts_with(NAME);
            !is_ours && bind.submap.is_empty() && bind.modmask == mask && bind.key.eq_ignore_ascii_case(&name)
        });
        if is_taken {
            return Err("these keys do something else in Hyprland".into());
        }
        bind(hotkey)?;
        keys.push(hotkey);
        Ok(())
    }

    pub fn unregister(&self, hotkey: HotKey) -> Result<()> {
        let mut keys = lock(&self.0);
        let Some(at) = keys.iter().position(|keys| *keys == hotkey) else { return Ok(()) };
        keys.swap_remove(at);
        unbind(hotkey)
    }
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        for keys in lock(&self.0).drain(..) {
            _ = unbind(keys);
        }
    }
}

/// Such as `custom>>loquara 123 down`.
fn event(line: &str) -> Option<GlobalHotKeyEvent> {
    let mut words = line.strip_prefix("custom>>")?.strip_prefix(NAME)?.split_whitespace();
    let id = words.next()?.parse().ok()?;
    let state = match words.next()? {
        "down" => HotKeyState::Pressed,
        "up" => HotKeyState::Released,
        _ => return None,
    };
    Some(GlobalHotKeyEvent { id, state })
}

/// Our part of the Lua of Hyprland, in which it keeps them to take them away again.
fn forget(id: u32) -> String {
    format!("{NAME} = {NAME} or {{}}; for _, k in ipairs({NAME}[{id}] or {{}}) do k:remove() end; {NAME}[{id}] = nil; ")
}

fn bind(keys: HotKey) -> Result<()> {
    let (id, (mods, _), key) = (keys.id(), mods(keys), key(keys));
    let chord = mods.split_whitespace().chain([key.as_str()]).collect::<Vec<_>>().join(" + ");
    let one = |state, more| {
        format!("hl.bind('{chord}', hl.dsp.event('{NAME} {id} {state}'), {{ description = '{NAME}'{more} }})")
    };
    let lua = format!("{}{NAME}[{id}] = {{ {}, {} }}", forget(id), one("down", ""), one("up", ", release = true"));
    if tell(&format!("eval {lua}")).is_ok() {
        return Ok(());
    }
    _ = tell(&format!("keyword unbind {mods}, {key}"));
    tell(&format!("keyword bind {mods}, {key}, event, {NAME} {id} down"))?;
    tell(&format!("keyword bindr {mods}, {key}, event, {NAME} {id} up"))
}

fn unbind(keys: HotKey) -> Result<()> {
    tell(&format!("eval {}", forget(keys.id())))
        .or_else(|_| tell(&format!("keyword unbind {}, {}", mods(keys).0, key(keys))))
}

#[cfg(test)]
mod tests {
    use global_hotkey::HotKeyState;
    use global_hotkey::hotkey::HotKey;

    #[test]
    fn keys_as_hyprland_writes_them() {
        let keys: HotKey = "Ctrl+Shift+Space".parse().unwrap();
        assert_eq!((super::mods(keys), super::key(keys)), (("SHIFT CTRL ".to_owned(), 5), "space".to_owned()));
        let keys: HotKey = "Escape".parse().unwrap();
        assert_eq!((super::mods(keys), super::key(keys)), ((String::new(), 0), "Escape".to_owned()));
        assert_eq!(super::key("Super+KeyD".parse().unwrap()), "d");
    }

    #[test]
    fn only_our_events() {
        let event = super::event("custom>>loquara 7 up").unwrap();
        assert_eq!((event.id, event.state), (7, HotKeyState::Released));
        for other in ["custom>>loquara", "custom>>loquara x up", "custom>>other 7 up", "workspace>>7"] {
            assert!(super::event(other).is_none(), "{other}");
        }
    }
}
