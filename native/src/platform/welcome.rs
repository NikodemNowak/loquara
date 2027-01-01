//! What the first start asks the system: what is allowed, which languages somebody reads and how large.

/// What the system says about the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", feature = "rehearsal")), allow(dead_code))]
pub enum Access {
    Given,
    Refused,
    /// The system asks as soon as somebody wants it.
    Unasked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    /// To type into other apps.
    Typing,
}

/// Whether the microphone may be used.
pub fn microphone_access() -> Access {
    rehearsed("microphone").unwrap_or_else(system::microphone_access)
}

/// Whether Loquara may type into other apps.
pub fn may_type() -> bool {
    rehearsed("typing").map_or_else(system::may_type, |access| access == Access::Given)
}

/// Lets the system ask. The answer comes later.
pub fn ask_for(permission: Permission) {
    if rehearsed("").is_none() {
        system::ask_for(permission);
    }
}

/// Shows the page of the system settings where it can be allowed.
pub fn open_settings(permission: Permission) {
    if rehearsed("").is_none() {
        system::open_settings(permission);
    }
}

pub use system::{preferred_languages, text_scale};

/// A rehearsal names a file in `LOQUARA_ACCESS` with what is allowed, such as `microphone`, or refused, such as
/// `no-microphone`. Everything else was not asked for yet.
#[cfg(feature = "rehearsal")]
fn rehearsed(what: &str) -> Option<Access> {
    let words = std::fs::read_to_string(std::env::var_os("LOQUARA_ACCESS")?).unwrap_or_default();
    let has = |wanted: &str| words.split_whitespace().any(|word| word == wanted);
    Some(if has(what) {
        Access::Given
    } else if has(&format!("no-{what}")) {
        Access::Refused
    } else {
        Access::Unasked
    })
}

#[cfg(not(feature = "rehearsal"))]
fn rehearsed(_: &str) -> Option<Access> {
    None
}

#[cfg(windows)]
mod system {
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};

    use super::{Access, Permission};

    /// How many bytes of the value were read, if there is one of this kind.
    fn read(key: &str, name: &str, kind: u32, value: &mut [u16]) -> Option<usize> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut size = size_of_val(value) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                null_mut(),
                value.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (status == ERROR_SUCCESS).then_some(size as usize)
    }

    /// Windows does not ask for programs like this one, but somebody may have switched it off for all of them.
    pub fn microphone_access() -> Access {
        const CONSENT: &str =
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
        let is_denied = |key: &str| {
            let mut value = [0; 16];
            read(key, "Value", RRF_RT_REG_SZ, &mut value).is_some() && String::from_utf16_lossy(&value[..4]) == "Deny"
        };
        if is_denied(CONSENT) || is_denied(&format!(r"{CONSENT}\NonPackaged")) {
            Access::Refused
        } else {
            Access::Given
        }
    }

    pub fn may_type() -> bool {
        true
    }

    pub fn ask_for(_: Permission) {}

    pub fn open_settings(_: Permission) {
        _ = std::process::Command::new("explorer.exe").arg("ms-settings:privacy-microphone").spawn();
    }

    pub fn preferred_languages() -> Vec<String> {
        vec![crate::platform::locale()]
    }

    /// Somebody can make text larger without everything else.
    pub fn text_scale() -> f32 {
        let mut percent = [0; 2];
        let found = read(r"Software\Microsoft\Accessibility", "TextScaleFactor", RRF_RT_REG_DWORD, &mut percent);
        found.map_or(1.0, |_| f32::from(percent[0]) / 100.0).clamp(1.0, 2.25)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSLocale, NSString};

    use super::{Access, Permission};

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn CGPreflightPostEventAccess() -> bool;
        fn CGRequestPostEventAccess() -> bool;
    }

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }

    pub fn microphone_access() -> Access {
        let status: isize =
            unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
        match status {
            0 => Access::Unasked,
            3 => Access::Given,
            _ => Access::Refused,
        }
    }

    /// The first one also notices what is allowed while Loquara runs.
    pub fn may_type() -> bool {
        unsafe { AXIsProcessTrusted() || CGPreflightPostEventAccess() }
    }

    pub fn ask_for(permission: Permission) {
        match permission {
            Permission::Microphone => {
                let done = RcBlock::new(|_: Bool| {});
                let () = unsafe {
                    msg_send![
                        class!(AVCaptureDevice),
                        requestAccessForMediaType: AVMediaTypeAudio,
                        completionHandler: &*done
                    ]
                };
            }
            Permission::Typing => _ = unsafe { CGRequestPostEventAccess() },
        }
    }

    pub fn open_settings(permission: Permission) {
        let page = match permission {
            Permission::Microphone => "Privacy_Microphone",
            Permission::Typing => "Privacy_Accessibility",
        };
        let address = format!("x-apple.systempreferences:com.apple.preference.security?{page}");
        _ = std::process::Command::new("open").arg(address).spawn();
    }

    pub fn preferred_languages() -> Vec<String> {
        NSLocale::preferredLanguages().iter().map(|tag| tag.to_string()).collect()
    }

    /// macOS has only one size for everything.
    pub fn text_scale() -> f32 {
        1.0
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Access, Permission};

    pub fn microphone_access() -> Access {
        Access::Given
    }

    pub fn may_type() -> bool {
        true
    }

    pub fn ask_for(_: Permission) {}

    pub fn open_settings(_: Permission) {}

    pub fn preferred_languages() -> Vec<String> {
        vec![crate::platform::locale()]
    }

    /// Larger text makes the whole window larger here.
    pub fn text_scale() -> f32 {
        1.0
    }
}
