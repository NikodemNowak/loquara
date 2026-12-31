use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::thread::sleep;
use std::time::{Duration, Instant};

use arboard::{Set, SetExtApple};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, Imp, ProtocolObject, Sel};
use objc2::{AnyThread, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSColor, NSEvent, NSNormalWindowLevel, NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSScreen,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSData, NSLocale, NSPoint, NSRect, NSSize, NSString, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window;

use super::home;
use crate::platform::{Area, Field, PATIENCE, Screen, Target};

const KEY_V: u16 = 9;
const COMMAND: u64 = 1 << 20;
/// Shift, Control, Option and Command.
const MODIFIERS: u64 = 0b1111 << 17;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, is_down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CFRelease(object: *const c_void);
    fn AXUIElementCreateApplication(process: i32) -> *mut AnyObject;
    fn AXUIElementSetMessagingTimeout(element: &AnyObject, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: &AnyObject, name: &NSString, value: *mut *mut AnyObject) -> i32;
}

/// Clipboard managers leave it alone.
pub fn keep_private(set: Set<'_>) -> Set<'_> {
    set.exclude_from_history()
}

/// Every item with all its kinds of content.
pub struct Saved(Vec<Vec<(String, Vec<u8>)>>);

/// None when it is not known what is there.
pub fn save() -> Option<Saved> {
    let until = Instant::now() + PATIENCE;
    autoreleasepool(|_| {
        let items = NSPasteboard::generalPasteboard().pasteboardItems()?;
        let content = |item: Retained<NSPasteboardItem>| {
            let types = item.types();
            // Better a part of it than a long wait.
            let types = types.iter().take_while(|_| Instant::now() < until);
            types.filter_map(|kind| Some((kind.to_string(), item.dataForType(&kind)?.to_vec()))).collect()
        };
        Some(Saved(items.iter().map(content).collect()))
    })
}

pub fn restore(Saved(items): Saved) -> Result<(), String> {
    autoreleasepool(|_| {
        let items: Vec<_> = items
            .into_iter()
            .map(|content| {
                let item = NSPasteboardItem::new();
                for (kind, data) in content {
                    item.setData_forType(&NSData::from_vec(data), &NSString::from_str(&kind));
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        let pasteboard = NSPasteboard::generalPasteboard();
        if items.is_empty() {
            pasteboard.clearContents();
            return Ok(());
        }
        // Whoever copied it may have kept it from their other devices, which nobody can ask.
        pasteboard.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        let is_back = pasteboard.writeObjects(&NSArray::from_retained_slice(&items));
        // It may be a password that was kept out of the history. Otherwise it is there already.
        pasteboard.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"));
        if is_back { Ok(()) } else { Err("macOS refused it".to_owned()) }
    })
}

/// The app in front, unless it is Loquara.
pub fn target() -> Option<Target> {
    let process = NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier() as u32;
    (process != std::process::id()).then_some(Target { window: 0, process })
}

/// A menu of the menu bar leaves the keys where they are.
pub use target as target_behind_menu;

/// macOS counts from the bottom of the first screen, everything else here from its top.
fn first_height(mtm: MainThreadMarker) -> Option<f64> {
    Some(NSScreen::screens(mtm).firstObject()?.frame().size.height)
}

pub fn screens(_: Option<&Window>) -> Vec<Screen> {
    let Some(mtm) = MainThreadMarker::new() else { return Vec::new() };
    let Some(height) = first_height(mtm) else { return Vec::new() };
    let front = NSScreen::mainScreen(mtm);
    let mut screens: Vec<Screen> = Vec::new();
    for screen in NSScreen::screens(mtm) {
        let area = |part: NSRect| Area {
            left: part.origin.x as i32,
            top: (height - part.origin.y - part.size.height) as i32,
            right: (part.origin.x + part.size.width) as i32,
            bottom: (height - part.origin.y) as i32,
            scale: 1.0,
        };
        let name = screen.localizedName().to_string();
        // Two of the same kind have the same name.
        let same =
            screens.iter().filter(|other| other.id == name || other.id.starts_with(&format!("{name} ("))).count();
        screens.push(Screen {
            id: if same == 0 { name } else { format!("{name} ({})", same + 1) },
            bounds: area(screen.frame()),
            area: area(screen.visibleFrame()),
            is_front: front.as_deref() == Some(&*screen),
        });
    }
    screens
}

/// Where the pointer is among all screens.
pub fn pointer() -> Option<(i32, i32)> {
    let at = NSEvent::mouseLocation();
    Some((at.x as i32, (first_height(MainThreadMarker::new()?)? - at.y) as i32))
}

/// Lets somebody use the window while the other app keeps the focus, and gives it round corners.
pub fn float(window: &impl HasWindowHandle) {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|handle| handle.as_raw()) else { return };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(window) = view.window() else { return };
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // The window class of winit says yes for all its windows.
        extern "C-unwind" fn can_be_key(window: &NSWindow, _: Sel) -> Bool {
            Bool::new(window.level() == NSNormalWindowLevel)
        }
        if let Some(method) = window.class().instance_method(sel!(canBecomeKeyWindow)) {
            unsafe {
                method.set_implementation(std::mem::transmute::<extern "C-unwind" fn(&NSWindow, Sel) -> Bool, Imp>(
                    can_be_key,
                ))
            };
        }
    });
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    let layer: Option<&AnyObject> = unsafe { msg_send![view, layer] };
    if let Some(layer) = layer {
        let () = unsafe { msg_send![layer, setCornerRadius: 10.0f64] };
        let () = unsafe { msg_send![layer, setMasksToBounds: true] };
    }
    window.invalidateShadow();
    // A click would bring Loquara to the front. Only panels can ask for this in public.
    let prevent = sel!(_setPreventsActivation:);
    if window.class().responds_to(prevent) {
        let () = unsafe { msg_send![&*window, _setPreventsActivation: true] };
    }
    // Otherwise a window hears of the pointer only while its app is in front.
    let options =
        NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
    if !view.trackingAreas().iter().any(|area| area.options() == options) {
        let nowhere = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let owner: &AnyObject = view;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                nowhere,
                options,
                Some(owner),
                None,
            )
        };
        view.addTrackingArea(&area);
    }
}

/// Waits until the keys of the shortcut are up, or Cmd+V would become something else.
pub fn keys_released() -> bool {
    let start = Instant::now();
    while unsafe { CGEventSourceFlagsState(0) } & MODIFIERS != 0 {
        if start.elapsed() > Duration::from_secs(2) {
            return false;
        }
        sleep(Duration::from_millis(5));
    }
    true
}

/// One of the attributes of a part of another app, which is nothing when that app does not tell it.
fn attribute(of: &AnyObject, name: &str) -> Option<Retained<AnyObject>> {
    let mut value = null_mut();
    unsafe {
        // An app that hangs must not hold up Loquara.
        AXUIElementSetMessagingTimeout(of, 0.1);
        let status = AXUIElementCopyAttributeValue(of, &NSString::from_str(name), &mut value);
        if status == 0 { Retained::from_raw(value) } else { None }
    }
}

/// What the app tells of the part with the focus. Not a table: those of spreadsheets take a text.
pub fn field(target: Target) -> Field {
    let Some(app) = (unsafe { Retained::from_raw(AXUIElementCreateApplication(target.process as i32)) }) else {
        return Field::Text;
    };
    let Some(focused) = attribute(&app, "AXFocusedUIElement") else { return Field::Text };
    let is = |name: &str, values: &[&str]| {
        let value = attribute(&focused, name).and_then(|value| value.downcast::<NSString>().ok());
        value.is_some_and(|value| values.contains(&&*value.to_string()))
    };
    if is("AXSubrole", &["AXSecureTextField"]) {
        Field::Password
    } else if is("AXRole", &["AXButton", "AXCheckBox", "AXRadioButton", "AXImage", "AXList", "AXOutline"]) {
        Field::None
    } else {
        Field::Text
    }
}

/// The first time macOS asks whether Loquara may do this.
pub fn press_paste(_: Target) -> bool {
    unsafe {
        if !CGPreflightPostEventAccess() && !CGRequestPostEventAccess() {
            return false;
        }
        for is_down in [true, false] {
            let event = CGEventCreateKeyboardEvent(null(), KEY_V, is_down);
            if event.is_null() {
                return false;
            }
            CGEventSetFlags(event, COMMAND);
            CGEventPost(0, event);
            CFRelease(event);
        }
    }
    true
}

/// Such as `pl-PL`.
pub fn locale() -> String {
    NSLocale::preferredLanguages().firstObject().map(|tag| tag.to_string()).unwrap_or_default()
}

/// In the language of the system.
pub fn language_name(tag: &str) -> Option<String> {
    let system = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(&locale()));
    let name = system.localizedStringForLocaleIdentifier(&NSString::from_str(tag)).to_string();
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect())
}

pub fn autostart_file() -> Option<PathBuf> {
    Some(home()?.join("Library/LaunchAgents/io.loquara.native.plist"))
}

pub fn autostart_entry(program: &str) -> String {
    let program = program.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>io.loquara.native</string>
    <key>ProgramArguments</key>
    <array>
        <string>{program}</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}
