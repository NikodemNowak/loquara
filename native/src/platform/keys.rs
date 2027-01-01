//! Shortcuts that work in every app.

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};

#[cfg(target_os = "linux")]
use super::system::hyprland;

pub enum Shortcuts {
    System(GlobalHotKeyManager),
    #[cfg(target_os = "linux")]
    Hyprland(hyprland::Shortcuts),
}

impl Shortcuts {
    /// `on_key` may be called from another thread.
    pub fn new(on_key: impl Fn(GlobalHotKeyEvent) + Send + Sync + 'static) -> global_hotkey::Result<Self> {
        #[cfg(target_os = "linux")]
        if hyprland::is_here() {
            let shortcuts = hyprland::Shortcuts::new();
            shortcuts.listen(on_key);
            return Ok(Self::Hyprland(shortcuts));
        }
        GlobalHotKeyEvent::set_event_handler(Some(on_key));
        GlobalHotKeyManager::new().map(Self::System)
    }

    /// Otherwise Wayland passes them on only from some windows.
    pub fn reach_everywhere(&self) -> bool {
        !matches!(self, Self::System(_)) || std::env::var_os("WAYLAND_DISPLAY").is_none()
    }

    /// False when another app has them.
    pub fn register(&self, keys: HotKey) -> bool {
        let result = match self {
            Self::System(system) => system.register(keys).map_err(|e| e.to_string()),
            #[cfg(target_os = "linux")]
            Self::Hyprland(shortcuts) => shortcuts.register(keys).map_err(|e| e.to_string()),
        };
        result.inspect_err(|e| eprintln!("no shortcut {keys}: {e}")).is_ok()
    }

    pub fn unregister(&self, keys: HotKey) {
        match self {
            Self::System(system) => _ = system.unregister(keys),
            #[cfg(target_os = "linux")]
            Self::Hyprland(shortcuts) => _ = shortcuts.unregister(keys),
        }
    }
}
