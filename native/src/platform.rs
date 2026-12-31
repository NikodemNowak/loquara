//! What the operating system has to do for us. Windows is complete; elsewhere the text goes to the clipboard.

#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
pub use other::*;

/// A window that can get text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Target {
    window: usize,
    process: u32,
}

/// Where on the screen somebody works, in pixels, and its scale.
#[derive(Debug, Clone, Copy)]
pub struct WorkArea {
    pub left: i32,
    pub right: i32,
    pub bottom: i32,
    pub scale: f32,
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use arboard::{Clipboard, SetExtWindows};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HWND};
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_SLOCALIZEDLANGUAGENAME};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentProcessId, INFINITE, SetEvent, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
        VK_SHIFT, VK_V,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, SetWindowLongPtrW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    use super::{Target, WorkArea};

    pub const CAN_AUTOSTART: bool = true;
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_NAME: &str = if cfg!(feature = "rehearsal") { "io.loquara.rehearsal" } else { "io.loquara.native" };

    /// Whether Windows starts Loquara when somebody logs in.
    pub fn autostarts() -> bool {
        let (key, name) = (wide(RUN), wide(RUN_NAME));
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        status == ERROR_SUCCESS
    }

    pub fn set_autostart(is_on: bool) -> Result<(), String> {
        let (key, name) = (wide(RUN), wide(RUN_NAME));
        let status = if is_on {
            let program = std::env::current_exe().map_err(|e| e.to_string())?;
            let command = wide(&format!("\"{}\" --hidden", program.display()));
            let size = size_of_val(command.as_slice()) as u32;
            unsafe {
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, command.as_ptr().cast(), size)
            }
        } else {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
        };
        if status == ERROR_SUCCESS { Ok(()) } else { Err(format!("error {status}")) }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// False when Loquara already runs; that one is asked to show itself. Otherwise calls `on_asked` whenever
    /// another start asks for the same.
    pub fn is_first(on_asked: impl Fn() + Send + 'static) -> bool {
        // A rehearsal does not get in the way of the real one.
        let kind = if cfg!(feature = "rehearsal") { "rehearsal" } else { "show" };
        let name = wide(&format!("Local\\io.loquara.native.{kind}"));
        // Never closed: it has to last as long as the program.
        let event = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
        if event.is_null() {
            return true;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { SetEvent(event) };
            return false;
        }
        let event = event as usize;
        std::thread::spawn(move || {
            while unsafe { WaitForSingleObject(event as *mut c_void, INFINITE) } == 0 {
                on_asked();
            }
        });
        true
    }

    /// Of the monitor with the window that will get the text.
    pub fn work_area() -> Option<WorkArea> {
        unsafe {
            let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let mut dpi = [96u32; 2];
            GetDpiForMonitor(monitor, 0, &mut dpi[0], &mut dpi[1]);
            Some(WorkArea {
                left: info.rcWork.left,
                right: info.rcWork.right,
                bottom: info.rcWork.bottom,
                scale: dpi[0] as f32 / 96.0,
            })
        }
    }

    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetDpiForMonitor(monitor: *mut c_void, kind: i32, x: *mut u32, y: *mut u32) -> i32;
    }

    fn handle(window: &impl HasWindowHandle) -> Option<HWND> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// Gives a window without a frame the corners that Windows gives the others.
    pub fn round(window: &impl HasWindowHandle) {
        let Some(window) = handle(window) else { return };
        let round = 2i32;
        unsafe {
            DwmSetWindowAttribute(
                window,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const round).cast(),
                size_of::<i32>() as u32,
            );
        }
    }

    /// Keeps the window from taking the focus, and rounds its corners.
    pub fn float(window: &impl HasWindowHandle) {
        round(window);
        let Some(window) = handle(window) else { return };
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
        }
    }

    /// Puts the text into the window, if it is still in front, and gives them their clipboard back. False when the text only
    /// waits in the clipboard.
    pub fn insert(text: &str, target: Option<Target>) -> Result<bool, String> {
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        let before = clipboard.get_text().ok();
        clipboard.set().exclude_from_history().exclude_from_cloud().text(text).map_err(|e| e.to_string())?;
        if target.is_none() || !keys_released() || self::target() != target || !press_paste() {
            return Ok(false);
        }
        if let Some(before) = before {
            // The other program reads the clipboard only when it gets to it.
            sleep(Duration::from_millis(400));
            // Somebody may have copied something else meanwhile.
            if clipboard.get_text().is_ok_and(|now| now == text) {
                // It may be a password that was kept out of the history. Otherwise it is there already.
                _ = clipboard.set().exclude_from_history().exclude_from_cloud().text(before);
            }
        }
        Ok(true)
    }

    /// The window in front, unless it is one of ours.
    pub fn target() -> Option<Target> {
        let mut process = 0;
        unsafe {
            let window = GetForegroundWindow();
            if window.is_null() || GetWindowThreadProcessId(window, &mut process) == 0 {
                return None;
            }
            (process != GetCurrentProcessId()).then_some(Target { window: window as usize, process })
        }
    }

    /// Waits until the keys of the shortcut are up, or Ctrl+V would become something else.
    fn keys_released() -> bool {
        let start = Instant::now();
        let is_down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
        while [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_down) {
            if start.elapsed() > Duration::from_secs(2) {
                return false;
            }
            sleep(Duration::from_millis(5));
        }
        true
    }

    fn press_paste() -> bool {
        let key = |key, flags| {
            let mut input: INPUT = unsafe { zeroed() };
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = key;
            input.Anonymous.ki.dwFlags = flags;
            input
        };
        let keys = [key(VK_CONTROL, 0), key(VK_V, 0), key(VK_V, KEYEVENTF_KEYUP), key(VK_CONTROL, KEYEVENTF_KEYUP)];
        unsafe { SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32) == keys.len() as u32 }
    }

    /// Such as `pl-PL`.
    pub fn locale() -> String {
        let mut name = [0; 85];
        let length = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
    }

    /// In the language of the system.
    pub fn language_name(tag: &str) -> Option<String> {
        let mut name = [0; 128];
        let tag = wide(tag);
        let length = unsafe {
            GetLocaleInfoEx(tag.as_ptr(), LOCALE_SLOCALIZEDLANGUAGENAME, name.as_mut_ptr(), name.len() as i32)
        };
        (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
    }
}

#[cfg(not(windows))]
mod other {
    use arboard::Clipboard;
    use raw_window_handle::HasWindowHandle;

    use super::{Target, WorkArea};

    pub const CAN_AUTOSTART: bool = false;

    pub fn autostarts() -> bool {
        false
    }

    pub fn set_autostart(_: bool) -> Result<(), String> {
        Err("not here yet".to_owned())
    }

    pub fn is_first(_: impl Fn() + Send + 'static) -> bool {
        true
    }

    pub fn work_area() -> Option<WorkArea> {
        None
    }

    pub fn target() -> Option<Target> {
        None
    }

    pub fn round(_: &impl HasWindowHandle) {}

    pub fn float(_: &impl HasWindowHandle) {}

    pub fn insert(text: &str, _: Option<Target>) -> Result<bool, String> {
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        clipboard.set_text(text).map_err(|e| e.to_string())?;
        Ok(false)
    }

    pub fn locale() -> String {
        std::env::var("LANG").unwrap_or_default().replace('_', "-")
    }

    pub fn language_name(_: &str) -> Option<String> {
        None
    }
}
