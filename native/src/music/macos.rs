//! Since 14.2 macOS lets one app take over the sound of others, if somebody allows it. It has no volume for a single
//! app, so everything becomes quieter when music is lowered, and only Spotify and Music can be paused.

use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::time::Duration;

use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectSetPropertyData, kAudioDevicePropertyDeviceUID, kAudioDevicePropertyMute,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices, kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeOutput,
    kAudioObjectSystemObject, kAudioProcessPropertyIsRunningInput, kAudioProcessPropertyIsRunningOutput,
    kAudioProcessPropertyPID,
};
use objc2_core_foundation::{CFRetained, CFString};

use super::apps::{Rules, is_for_calls};
use super::tool::ask;
use super::volumes::Knob;
pub use tap::{Muffled, muffle};

#[path = "macos_tap.rs"]
mod tap;

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
/// The one that the volume keys change. From `AudioHardwareService.h`.
const VOLUME: u32 = u32::from_be_bytes(*b"vmvc");
const PATIENCE: Duration = Duration::from_secs(2);
/// The first time macOS asks somebody whether Loquara may do that.
const ANSWER: Duration = Duration::from_secs(30);
/// They always listen, but it is no call.
const SYSTEM_LISTENERS: [&str; 6] =
    ["corespeechd", "coreaudiod", "assistantd", "siriactionsd", "heard", "systemsoundserverd"];
const PLAYERS: [&str; 2] = ["Spotify", "Music"];

pub struct Ready;

pub fn prepare() -> Option<Ready> {
    Some(Ready)
}

fn address(property: u32) -> AudioObjectPropertyAddress {
    let is_output = [VOLUME, kAudioDevicePropertyMute].contains(&property);
    AudioObjectPropertyAddress {
        mSelector: property,
        mScope: if is_output { kAudioObjectPropertyScopeOutput } else { kAudioObjectPropertyScopeGlobal },
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn get<T: Copy + Default>(object: AudioObjectID, property: u32) -> Option<T> {
    // Kept until the end, as only its address is passed on.
    let address = address(property);
    let (mut value, mut size) = (T::default(), size_of::<T>() as u32);
    let (at, value_at) = (NonNull::from(&address), NonNull::from(&mut value).cast());
    let status = unsafe { AudioObjectGetPropertyData(object, at, 0, null(), NonNull::from(&mut size), value_at) };
    (status == 0 && size as usize == size_of::<T>()).then_some(value)
}

fn set<T>(object: AudioObjectID, property: u32, value: &T) -> bool {
    let address = address(property);
    let (at, value) = (NonNull::from(&address), NonNull::from(value).cast());
    unsafe { AudioObjectSetPropertyData(object, at, 0, null(), size_of::<T>() as u32, value) == 0 }
}

fn list(property: u32) -> Option<Vec<AudioObjectID>> {
    let (at, mut size) = (address(property), 0);
    let at = NonNull::from(&at);
    if unsafe { AudioObjectGetPropertyDataSize(SYSTEM, at, 0, null(), NonNull::from(&mut size)) } != 0 {
        return None;
    }
    let mut objects = vec![0; size as usize / size_of::<AudioObjectID>()];
    let first = NonNull::new(objects.as_mut_ptr())?.cast();
    if unsafe { AudioObjectGetPropertyData(SYSTEM, at, 0, null(), NonNull::from(&mut size), first) } != 0 {
        return None;
    }
    objects.truncate(size as usize / size_of::<AudioObjectID>());
    Some(objects)
}

/// The name that stays the same.
fn device_name(device: AudioObjectID) -> Option<CFRetained<CFString>> {
    let name = get::<usize>(device, kAudioDevicePropertyDeviceUID)?;
    // It is ours to release.
    Some(unsafe { CFRetained::from_raw(NonNull::new(name as *mut CFString)?) })
}

/// Another process that plays or listens.
struct Process {
    object: AudioObjectID,
    /// Where its program is. Empty when nobody knows.
    path: String,
}

/// `property` tells whether it does what is asked for. None before macOS 14.
fn processes(property: u32) -> Option<Vec<Process>> {
    unsafe extern "C" {
        fn proc_pidpath(process: i32, buffer: *mut c_void, size: u32) -> i32;
    }
    let path = |process: i32| {
        let mut path = vec![0u8; 4096];
        let length = unsafe { proc_pidpath(process, path.as_mut_ptr().cast(), path.len() as u32) };
        path.truncate(length.max(0) as usize);
        String::from_utf8_lossy(&path).into_owned()
    };
    let own = std::process::id() as i32;
    for object in list(kAudioHardwarePropertyProcessObjectList)? {
        let pid = get::<i32>(object, kAudioProcessPropertyPID);
        let is = |name: &[u8; 4]| get::<u32>(object, u32::from_be_bytes(*name));
        eprintln!(
            "TRACE {object} {pid:?} {} any {:?} in {:?} out {:?}",
            path(pid.unwrap_or(0)),
            is(b"pir?"),
            is(b"piri"),
            is(b"piro")
        );
    }
    let active = list(kAudioHardwarePropertyProcessObjectList)?.into_iter().filter_map(|object| {
        let process = get::<i32>(object, kAudioProcessPropertyPID)?;
        let is_active = get::<u32>(object, property).unwrap_or(0) != 0;
        (is_active && process != own).then(|| Process { object, path: path(process) })
    });
    Some(active.collect())
}

pub fn listeners() -> Option<Vec<String>> {
    let Some(listening) = processes(kAudioProcessPropertyIsRunningInput) else {
        // Nobody tells who listens, so any app for calls may.
        let running = ask("ps", &["-axo", "comm="], PATIENCE)?;
        return Some(running.lines().filter(|app| is_for_calls(app)).map(str::to_owned).collect());
    };
    let is_system = |path: &str| SYSTEM_LISTENERS.contains(&path.rsplit('/').next().unwrap_or_default());
    Some(listening.into_iter().map(|process| process.path).filter(|path| !is_system(path)).collect())
}

/// The volume of an output, for everybody at once.
struct Output(AudioObjectID);

impl Knob for Output {
    fn key(&self) -> String {
        device_name(self.0).map(|name| name.to_string()).unwrap_or_default()
    }

    fn read(&self) -> Option<Vec<f32>> {
        get::<f32>(self.0, VOLUME).map(|volume| vec![volume])
    }

    fn turn(&self, volume: &[f32]) {
        if let Some(volume) = volume.first() {
            set(self.0, VOLUME, &volume.clamp(0.0, 1.0));
        }
    }
}

pub fn knobs(rules: &Rules, muffled: Option<&Muffled>) -> Vec<Box<dyn Knob>> {
    // It would lower a call and the muffled music as well.
    let is_free = match processes(kAudioProcessPropertyIsRunningOutput) {
        Some(playing) => !playing.is_empty() && playing.iter().all(|process| rules.allow(&process.path)),
        None => true,
    };
    if muffled.is_some() || rules.somebody_listens() || !is_free {
        return Vec::new();
    }
    let output = get::<AudioObjectID>(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice);
    let is_heard = |output: &AudioObjectID| get::<u32>(*output, kAudioDevicePropertyMute).unwrap_or(0) == 0;
    output.filter(is_heard).map(|output| Box::new(Output(output)) as Box<dyn Knob>).into_iter().collect()
}

pub fn everything() -> Vec<Box<dyn Knob>> {
    let devices = list(kAudioHardwarePropertyDevices).unwrap_or_default();
    devices.into_iter().map(|device| Box::new(Output(device)) as Box<dyn Knob>).collect()
}

// Players

/// Only of a player that runs already, because asking would start it.
fn tell(player: &str, state: &str, what: &str) -> bool {
    let script = format!(
        "tell application \"{player}\"\nif player state is {state} then\n{what}\nreturn \"done\"\nend if\nend tell"
    );
    ask("pgrep", &["-x", player], PATIENCE).is_some()
        && ask("osascript", &["-e", &script], ANSWER).is_some_and(|answer| answer.trim() == "done")
}

/// The players it stopped.
pub fn pause(rules: &Rules) -> Vec<String> {
    let players = PLAYERS.iter().filter(|player| rules.allow(player) && tell(player, "playing", "pause"));
    players.map(|&player| player.to_owned()).collect()
}

pub fn resume(paused: Vec<String>) {
    // Playing or stopped is what somebody wanted meanwhile.
    paused.iter().for_each(|player| _ = tell(player, "paused", "play"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changes nothing.
    #[test]
    fn macos_tells_what_plays() {
        let listeners = listeners();
        assert!(listeners.is_some());
        if let Some(rules) = Rules::new(listeners) {
            assert!(knobs(&rules, None).len() <= 1);
        }
        for knob in everything() {
            assert!(!knob.key().is_empty());
        }
    }
}
