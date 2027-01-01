use std::cell::Cell;
use std::ffi::c_void;
use std::iter::successors;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

use arboard::{Set, SetExtWindows};
use clipboard_win::raw;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Globalization::{GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_SLOCALIZEDLANGUAGENAME};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_WINDOW_CORNER_PREFERENCE, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    TokenIntegrityLevel,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessPowerThrottling, SetEvent, SetProcessInformation, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, SendInput, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT, VK_V,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, ES_PASSWORD, GUITHREADINFO, GW_HWNDNEXT, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow,
    GetGUIThreadInfo, GetParent, GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, HHOOK, IsIconic,
    IsWindowVisible, KBDLLHOOKSTRUCT, RealGetWindowClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use super::{Area, Field, Order, PATIENCE, Screen, Target};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = if cfg!(feature = "rehearsal") { "io.loquara.rehearsal" } else { "io.loquara.native" };

/// On battery Windows gives an app without a window in front slow cores at a low speed. The text would come twice as
/// late.
pub fn prepare() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let size = size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;
    // Windows before 11 may refuse; there it changes nothing.
    unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const state).cast(), size) };
}

thread_local! {
    static ON_ESCAPE: Cell<Option<fn(bool)>> = const { Cell::new(None) };
}

/// Escape while somebody holds other keys. Windows keeps Ctrl+Escape for the start menu and gives it to nobody as a
/// hotkey, so this looks at the keys before Windows does. Needs a thread with an event loop.
pub struct HeldEscape(HHOOK);

impl HeldEscape {
    /// Tells whether the key went down or up.
    pub fn new(on_escape: fn(bool)) -> Option<Self> {
        ON_ESCAPE.set(Some(on_escape));
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), GetModuleHandleW(null()), 0) };
        (!hook.is_null()).then_some(Self(hook))
    }
}

impl Drop for HeldEscape {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, key: LPARAM) -> LRESULT {
    let is_escape = || unsafe { (*(key as *const KBDLLHOOKSTRUCT)).vkCode } == u32::from(VK_ESCAPE);
    if code >= 0
        && is_escape()
        && let Some(on_escape) = ON_ESCAPE.get()
    {
        on_escape(matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
        return 1;
    }
    unsafe { CallNextHookEx(null_mut(), code, message, key) }
}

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

/// Up to the zero at its end.
fn narrow(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|&letter| letter == 0).next().unwrap_or_default())
}

/// False when Loquara already runs; that one is asked to show itself. Otherwise calls `on_asked` whenever
/// another start asks for the same.
pub fn is_first(_: Order, on_asked: impl Fn(Order) + Send + 'static) -> bool {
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
            on_asked(Order::Show);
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
        Some(Screen {
            id: narrow(&info.szDevice),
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

/// Pointers into the program that copied, and what `restore` adds itself.
const NOT_KEPT: [&str; 4] =
    ["DataObject", "Ole Private Data", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

/// Whether the content is a piece of memory. The rest are drawings, for which there is a picture as well, and
/// what belongs to the program that copied.
fn is_memory(kind: u32) -> bool {
    match kind {
        // Bitmaps, metafiles, palettes, what the owner draws, and everything private.
        2 | 3 | 9 | 14 | 0x80..=0x3ff => false,
        0xc000.. => raw::format_name_big(kind).is_none_or(|name| !NOT_KEPT.contains(&&*name)),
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

/// The menu in the notification area took the keys from the window somebody writes in. This gives them back.
pub fn target_behind_menu() -> Option<Target> {
    let is_open = |window: HWND| unsafe {
        let mut cloaked = 0u32;
        let size = size_of_val(&cloaked) as u32;
        DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), size);
        IsWindowVisible(window) != 0 && IsIconic(window) == 0 && cloaked == 0
    };
    let style = |window| unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    let next = |window: &HWND| Some(unsafe { GetWindow(*window, GW_HWNDNEXT) }).filter(|next| !next.is_null());
    // From the front to the back.
    let windows: Vec<HWND> = successors(Some(unsafe { GetTopWindow(null_mut()) }), next)
        .filter(|window| is_open(*window) && style(*window) & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0)
        .collect();
    // Those that are always in front say nothing about where somebody writes.
    let window = windows.iter().find(|window| style(**window) & WS_EX_TOPMOST == 0).or(windows.first())?;
    unsafe { SetForegroundWindow(*window) };
    target()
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

/// How much a program may do; Windows keeps the keys of the others away from those that may do more. None when
/// that is a secret.
fn integrity(process: HANDLE) -> Option<u32> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // A label and the identifier it points to.
        let mut label = [0u64; 16];
        let mut length = 0;
        let size = size_of_val(&label) as u32;
        let is_known =
            GetTokenInformation(token, TokenIntegrityLevel, label.as_mut_ptr().cast(), size, &mut length) != 0;
        CloseHandle(token);
        let identifier = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        is_known.then(|| *GetSidSubAuthority(identifier, u32::from(*GetSidSubAuthorityCount(identifier)) - 1))
    }
}

/// What the usual controls of Windows tell of themselves. Browsers and many others draw their own.
pub fn field(target: Target) -> Field {
    let class = |window: HWND| {
        let mut name = [0; 64];
        let length = unsafe { RealGetWindowClassW(window, name.as_mut_ptr(), name.len() as u32) };
        String::from_utf16_lossy(name.get(..length as usize).unwrap_or_default()).to_lowercase()
    };
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, target.process);
        if !process.is_null() {
            let theirs = integrity(process);
            CloseHandle(process);
            if theirs.is_none_or(|theirs| integrity(GetCurrentProcess()).is_some_and(|ours| theirs > ours)) {
                return Field::None;
            }
        }
        let mut thread: GUITHREADINFO = zeroed();
        thread.cbSize = size_of::<GUITHREADINFO>() as u32;
        let window = target.window as HWND;
        if GetGUIThreadInfo(GetWindowThreadProcessId(window, null_mut()), &mut thread) == 0 {
            return Field::Text;
        }
        let name = class(thread.hwndFocus);
        let is_password = || GetWindowLongPtrW(thread.hwndFocus, GWL_STYLE) & ES_PASSWORD as isize != 0;
        match &*name {
            "edit" if is_password() => Field::Password,
            _ if name.starts_with("richedit") && is_password() => Field::Password,
            "button" | "listbox" => Field::None,
            // Some programs put these into classes of their own with longer names.
            _ if name.contains("syslistview32") || name.contains("systreeview32") => Field::None,
            // The desktop, the files in a folder and the taskbar.
            _ if class(GetParent(thread.hwndFocus)) == "shelldll_defview" => Field::None,
            _ if matches!(&*class(window), "progman" | "workerw" | "shell_traywnd") => Field::None,
            _ => Field::Text,
        }
    }
}

pub fn press_paste(_: Target) -> bool {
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
    unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
    narrow(&name)
}

/// In the language of the system.
pub fn language_name(tag: &str) -> Option<String> {
    let mut name = [0; 128];
    let tag = wide(tag);
    let length =
        unsafe { GetLocaleInfoEx(tag.as_ptr(), LOCALE_SLOCALIZEDLANGUAGENAME, name.as_mut_ptr(), name.len() as i32) };
    (length > 1).then(|| narrow(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_can_be_copied() {
        let named = |name| raw::register_format(name).unwrap().get();
        for kind in [1, 8, 13, 15, 17, named("HTML Format"), named("Rich Text Format"), named("PNG")] {
            assert!(is_memory(kind), "{kind}");
        }
        for kind in [2, 9, 14, 0x82, 0x201, 0x301, named("DataObject"), named("CanUploadToCloudClipboard")] {
            assert!(!is_memory(kind), "{kind}");
        }
    }
}
