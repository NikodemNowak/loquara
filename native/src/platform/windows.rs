use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

use arboard::{Set, SetExtWindows};
use clipboard_win::raw;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Globalization::{GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_SLOCALIZEDLANGUAGENAME};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow,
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
    GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, SetWindowLongPtrW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use super::{Area, PATIENCE, Screen, Target};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = if cfg!(feature = "rehearsal") { "io.loquara.rehearsal" } else { "io.loquara.native" };

/// Whether Windows starts Loquara when somebody logs in.
pub fn autostarts() -> bool {
    let (key, name) = (wide(RUN), wide(RUN_NAME));
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut())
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

pub fn screens(_: Option<&Window>) -> Vec<Screen> {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> i32 {
        unsafe { &mut *(found as *mut Vec<HMONITOR>) }.push(monitor);
        1
    }
    let mut found: Vec<HMONITOR> = Vec::new();
    let front = unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(collect), &raw mut found as LPARAM);
        MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY)
    };
    let screens = found.into_iter().filter_map(|monitor| unsafe {
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&raw mut info).cast()) == 0 {
            return None;
        }
        let mut dpi = [96u32; 2];
        GetDpiForMonitor(monitor, 0, &mut dpi[0], &mut dpi[1]);
        let area = |RECT { left, top, right, bottom }| Area { left, top, right, bottom, scale: dpi[0] as f32 / 96.0 };
        let name = info.szDevice.split(|&letter| letter == 0).next().unwrap_or_default();
        Some(Screen {
            id: String::from_utf16_lossy(name),
            bounds: area(info.monitorInfo.rcMonitor),
            area: area(info.monitorInfo.rcWork),
            is_front: monitor == front,
        })
    });
    screens.collect()
}

/// Where the pointer is among all screens.
pub fn pointer() -> Option<(i32, i32)> {
    let mut at = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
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

/// Leaves no copy in the clipboard history or in the cloud.
pub fn keep_private(set: Set<'_>) -> Set<'_> {
    set.exclude_from_history().exclude_from_cloud()
}

/// Every kind of content with its number.
pub struct Saved(Vec<(u32, Vec<u8>)>);

/// None when it is not known what is there.
pub fn save() -> Option<Saved> {
    let _open = clipboard_win::Clipboard::new_attempts(10).ok()?;
    let until = Instant::now() + PATIENCE;
    let mut saved: Vec<(u32, Vec<u8>)> = Vec::new();
    // Better a part of it than a long wait.
    for kind in raw::EnumFormats::new().take_while(|_| Instant::now() < until) {
        // Windows makes the others of the same family out of the first one.
        let has_family = |family: &[u32]| family.contains(&kind) && saved.iter().any(|(kind, _)| family.contains(kind));
        if !is_memory(kind) || has_family(&PICTURES) || has_family(&TEXTS) {
            continue;
        }
        let mut content = Vec::new();
        if raw::get_vec(kind, &mut content).is_ok() {
            saved.push((kind, content));
        }
    }
    Some(Saved(saved))
}

/// CF_DIB and CF_DIBV5.
const PICTURES: [u32; 2] = [8, 17];
/// CF_UNICODETEXT, CF_TEXT and CF_OEMTEXT.
const TEXTS: [u32; 3] = [13, 1, 7];

/// Whether the content is a piece of memory. The rest are drawings, for which there is a picture as well, and
/// what belongs to the program that copied.
fn is_memory(kind: u32) -> bool {
    match kind {
        // Bitmaps, metafiles, palettes, what the owner draws, and everything private.
        2 | 3 | 9 | 14 | 0x80..=0x3ff => false,
        0xc000.. => raw::format_name_big(kind).is_none_or(|name| !{
            !matches!(
                &*name,
                "DataObject" | "Ole Private Data" | "CanIncludeInClipboardHistory" | "CanUploadToCloudClipboard"
            )
        }),
        _ => true,
    }
}

pub fn restore(Saved(content): Saved) -> Result<(), String> {
    let _open = clipboard_win::Clipboard::new_attempts(10).map_err(|e| e.to_string())?;
    raw::empty().map_err(|e| e.to_string())?;
    if content.is_empty() {
        return Ok(());
    }
    // First, as it may be a password that was kept out of the history. Otherwise it is there already.
    for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
        let kind = raw::register_format(name).ok_or("no way to keep it private")?;
        raw::set_without_clear(kind.get(), &[0; 4]).map_err(|e| e.to_string())?;
    }
    for (kind, content) in content {
        if let Err(reason) = raw::set_without_clear(kind, &content) {
            eprintln!("format {kind} of the clipboard is lost: {reason}");
        }
    }
    Ok(())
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
pub fn keys_released() -> bool {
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

pub fn press_paste() -> bool {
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
    let length =
        unsafe { GetLocaleInfoEx(tag.as_ptr(), LOCALE_SLOCALIZEDLANGUAGENAME, name.as_mut_ptr(), name.len() as i32) };
    (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
}
