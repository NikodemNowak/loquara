//! Windows keeps a volume for each session, which is about the same as an app, and knows what its players do.

use std::collections::HashMap;
use std::mem::size_of;
use std::ptr::null;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::sleep;
use std::time::Duration;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Player,
    GlobalSystemMediaTransportControlsSessionManager as PlayerManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::CoUninitialize;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR, Result};

use super::Stop;
use super::apps::Rules;
use super::filter::{FADE, GLIDE};
use super::volumes::{Knob, Volumes};
use tap::Tap;

#[path = "windows_tap.rs"]
mod tap;

/// Less than this nobody hears.
const SILENT: f32 = 0.01;
/// Windows changes a volume gradually, and what it plays is on its way for a while.
const SETTLED: Duration = Duration::from_millis(50);

/// As long as it lives, this thread may ask Windows about sound.
pub struct Ready;

impl Drop for Ready {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub fn prepare() -> Option<Ready> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok().then_some(Ready)
}

/// What an app plays on one device, or hears from one microphone.
struct Session {
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    process: u32,
    is_on_default: bool,
}

impl Session {
    fn is_active(&self) -> bool {
        unsafe { self.control.GetState() }.is_ok_and(|state| state == AudioSessionStateActive)
    }

    /// Different for every session, even of the same app.
    fn id(&self) -> String {
        text(unsafe { self.control.GetSessionInstanceIdentifier() })
    }

    /// Whether somebody hears it who might want it to be quieter. Some sessions belong to Windows itself.
    fn is_heard(&self) -> bool {
        self.is_active()
            && self.process != 0
            && unsafe { self.control.IsSystemSoundsSession() } != S_OK
            && unsafe { self.volume.GetMute() }.is_ok_and(|is_muted| !is_muted.as_bool())
            && unsafe { self.volume.GetMasterVolume() }.is_ok_and(|volume| volume > SILENT)
    }
}

impl Knob for Session {
    /// Without the process, so that it is the same after the app was started again.
    fn key(&self) -> String {
        text(unsafe { self.control.GetSessionIdentifier() })
    }

    fn read(&self) -> Option<Vec<f32>> {
        let is_gone = unsafe { self.control.GetState() }.map_or(true, |state| state == AudioSessionStateExpired);
        (!is_gone).then(|| unsafe { self.volume.GetMasterVolume() }.ok().map(|volume| vec![volume]))?
    }

    fn turn(&self, volume: &[f32]) {
        if let Some(volume) = volume.first() {
            _ = unsafe { self.volume.SetMasterVolume(volume.clamp(0.0, 1.0), null()) };
        }
    }
}

fn text(from: Result<PWSTR>) -> String {
    let Ok(from) = from else { return String::new() };
    unsafe {
        let text = from.to_string().unwrap_or_default();
        CoTaskMemFree(Some(from.0.cast_const().cast()));
        text
    }
}

fn sessions(flow: EDataFlow) -> Result<Vec<Session>> {
    let mut found = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let id = |device: &IMMDevice| text(device.GetId());
        let default = devices.GetDefaultAudioEndpoint(flow, eConsole).map(|device| id(&device)).unwrap_or_default();
        let devices = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for device in (0..devices.GetCount()?).filter_map(|index| devices.Item(index).ok()) {
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let list = manager.GetSessionEnumerator()?;
            let is_on_default = id(&device) == default;
            for control in (0..list.GetCount()?).filter_map(|index| list.GetSession(index).ok()) {
                let (Ok(volume), Ok(control)) = (control.cast(), control.cast::<IAudioSessionControl2>()) else {
                    continue;
                };
                // Zero stands for several processes at once; that is an error which is none.
                let process = control.GetProcessId().unwrap_or(0);
                found.push(Session { control, volume, process, is_on_default });
            }
        }
    }
    Ok(found)
}

/// The device that everything plays on, unless somebody chose another. None when there is none.
fn default_output() -> Option<String> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        Some(text(devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.GetId()))
    }
}

/// Where its program is. Empty when it is protected or gone.
fn path(process: u32) -> String {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { return String::new() };
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        _ = CloseHandle(process);
        found.ok().and_then(|()| path.get(..length as usize)).map(String::from_utf16_lossy).unwrap_or_default()
    }
}

/// Every process with the one that started it.
fn parents() -> HashMap<u32, u32> {
    let mut found = HashMap::new();
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut next = Process32FirstW(all, &mut entry);
        while next.is_ok() {
            found.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            next = Process32NextW(all, &mut entry);
        }
        _ = CloseHandle(all);
    }
    found
}

/// Names of the other apps that use a microphone. None when Windows does not tell.
pub fn listeners() -> Option<Vec<String>> {
    let sessions = sessions(eCapture).ok()?;
    let is_other = |session: &&Session| session.is_active() && ![0, std::process::id()].contains(&session.process);
    Some(sessions.iter().filter(is_other).map(|session| path(session.process)).collect())
}

fn is_allowed(session: &Session, rules: &Rules) -> bool {
    session.is_heard() && session.process != std::process::id() && rules.allow(&path(session.process))
}

pub fn knobs(rules: &Rules, muffled: Option<&Muffled>) -> Vec<Box<dyn Knob>> {
    let mut sessions = sessions(eRender).unwrap_or_default();
    sessions.retain(|session| {
        is_allowed(session, rules) && muffled.is_none_or(|muffled| !muffled.sessions.contains(&session.id()))
    });
    boxed(sessions)
}

pub fn everything() -> Vec<Box<dyn Knob>> {
    boxed(sessions(eRender).unwrap_or_default())
}

fn boxed(sessions: Vec<Session>) -> Vec<Box<dyn Knob>> {
    sessions.into_iter().map(|session| Box::new(session) as Box<dyn Knob>).collect()
}

// Players

fn players() -> Result<Vec<Player>> {
    let players = PlayerManager::RequestAsync()?.join()?.GetSessions()?;
    Ok((0..players.Size()?).filter_map(|index| players.GetAt(index).ok()).collect())
}

fn is(player: &Player, status: Status) -> bool {
    player.GetPlaybackInfo().and_then(|info| info.PlaybackStatus()).is_ok_and(|now| now == status)
}

fn app(player: &Player) -> String {
    player.SourceAppUserModelId().map(|id| id.to_string()).unwrap_or_default()
}

/// The apps whose players it stopped.
pub fn pause(rules: &Rules) -> Vec<String> {
    let mut players = players().unwrap_or_default();
    players.retain(|player| {
        rules.allow(&app(player))
            && is(player, Status::Playing)
            && player.TryPauseAsync().and_then(|paused| paused.join()).unwrap_or(false)
    });
    players.iter().map(app).collect()
}

pub fn resume(mut paused: Vec<String>) {
    if paused.is_empty() {
        return;
    }
    for player in players().unwrap_or_default() {
        // Playing or stopped is what somebody wanted meanwhile.
        if let Some(index) = paused.iter().position(|id| *id == app(&player))
            && is(&player, Status::Paused)
        {
            paused.swap_remove(index);
            _ = player.TryPlayAsync().and_then(|played| played.join());
        }
    }
}

// The next room

pub struct Muffled {
    tap: Tap,
    /// Where it plays.
    output: Option<String>,
    processes: Vec<u32>,
    /// Their sessions, as far as they are lowered.
    sessions: Vec<String>,
}

/// A process, the one that started it, and so on.
fn line(process: u32, parents: &HashMap<u32, u32>) -> Vec<u32> {
    // A number may be given again, so that the way up could be a circle.
    let parent = |below: &u32| parents.get(below).copied().filter(|parent| ![0, process].contains(parent));
    std::iter::successors(Some(process), parent).take(32).collect()
}

/// The processes whose sound can be taken over, from those with allowed `sounds`. Windows gives the sound of a
/// process together with that of all it started, so none of the `others` may be among them.
fn tappable(sounds: &[u32], others: &[u32], parents: &HashMap<u32, u32>) -> Vec<u32> {
    let is_mixed = |process: &u32| others.iter().any(|&other| line(other, parents).contains(process));
    let mut found: Vec<u32> = sounds.iter().copied().filter(|process| !is_mixed(process)).collect();
    found.sort_unstable();
    found.dedup();
    let all = found.clone();
    // Otherwise they would be heard twice.
    found.retain(|&process| !line(process, parents).iter().skip(1).any(|parent| all.contains(parent)));
    found
}

pub fn muffle(rules: &Rules, volumes: &mut Volumes, stop: &Stop) -> Option<Muffled> {
    let output = default_output();
    let sessions = sessions(eRender).ok()?;
    let is_ours = |session: &Session| session.is_on_default && is_allowed(session, rules);
    let (ours, others): (Vec<_>, Vec<_>) = sessions.into_iter().filter(Session::is_active).partition(is_ours);
    let process = |session: &Session| session.process;
    let mut others: Vec<u32> = others.iter().map(process).filter(|&process| process != 0).collect();
    // The muffled sound itself must not come back.
    others.push(std::process::id());
    let parents = parents();
    let sounds: Vec<u32> = ours.iter().map(process).collect();
    let processes = tappable(&sounds, &others, &parents);
    if processes.is_empty() {
        return None;
    }
    let tap = Tap::start(&processes).inspect_err(|reason| eprintln!("the music cannot be muffled: {reason}")).ok()?;
    tap.wait(Duration::from_millis(300));
    if stop.came() {
        return None;
    }
    let mut muffled = Muffled { tap, output, processes, sessions: Vec::new() };
    if !muffled.take_over(ours, volumes, stop) {
        return None;
    }
    sleep(SETTLED);
    muffled.tap.dial.is_audible.store(true, Relaxed);
    muffled.tap.dial.is_muffled.store(true, Relaxed);
    Some(muffled)
}

impl Muffled {
    /// Lowers what is heard through the tap from now on. False when the dictation ended on the way: what is not
    /// lowered to the end would come out of the tap far too loud.
    fn take_over(&mut self, mut sessions: Vec<Session>, volumes: &mut Volumes, stop: &Stop) -> bool {
        let parents = parents();
        sessions.retain(|session| line(session.process, &parents).iter().any(|above| self.processes.contains(above)));
        self.sessions.extend(sessions.iter().map(Session::id));
        volumes.lower(boxed(sessions), tap::REST, Duration::ZERO, stop);
        !stop.came()
    }

    /// An app may open another session, such as for another tab. False when nothing is played any more, or the apps
    /// went to another output: the muffled sound stays on the one where it began.
    pub fn look(&mut self, rules: &Rules, volumes: &mut Volumes, stop: &Stop) -> bool {
        if default_output() != self.output {
            return false;
        }
        let mut new = sessions(eRender).unwrap_or_default();
        new.retain(|session| {
            session.is_on_default && !self.sessions.contains(&session.id()) && is_allowed(session, rules)
        });
        if !new.is_empty() {
            let ids: Vec<String> = new.iter().map(Session::id).collect();
            if !self.take_over(new, volumes, stop) {
                return false;
            }
            // Also those of other apps, so that nobody asks for them again.
            self.sessions.extend(ids);
        }
        self.tap.is_running()
    }

    /// Opens the door and hands over to the apps.
    pub fn open(&mut self) {
        self.tap.dial.is_muffled.store(false, Relaxed);
        sleep(Duration::from_secs_f32(GLIDE + 0.02));
        self.tap.dial.is_audible.store(false, Relaxed);
        sleep(Duration::from_secs_f32(FADE + 0.02));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_families_of_processes_are_taken_over() {
        // 1 started 2, which started 3; 10 started 11; 20 and 21 started each other.
        let parents = HashMap::from([(2, 1), (3, 2), (11, 10), (20, 21), (21, 20)]);
        assert_eq!(tappable(&[1, 3, 11], &[], &parents), [1, 11]);
        assert_eq!(tappable(&[3, 3], &[], &parents), [3]);
        // Something that has to stay as it is belongs to 1.
        assert_eq!(tappable(&[1, 3], &[2], &parents), [3]);
        assert_eq!(tappable(&[10], &[10], &parents), [0u32; 0]);
        assert_eq!(tappable(&[20], &[], &parents), [20]);
    }

    /// Changes nothing.
    #[test]
    fn windows_tells_what_plays() {
        let _ready = prepare().unwrap();
        if let Some(rules) = Rules::new(listeners()) {
            assert!(knobs(&rules, None).len() <= everything().len());
        }
        assert!(default_output().is_none_or(|output| !output.is_empty()));
        assert!(path(std::process::id()).ends_with(".exe"));
        assert!(parents().contains_key(&std::process::id()));
    }
}
