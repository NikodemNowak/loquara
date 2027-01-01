//! Takes over the sound of other apps, muffles it and plays it on the usual output.
//!
//! macOS asks once whether Loquara may hear other apps. Until somebody says yes it gives silence and no error. So the
//! apps go on playing by themselves until their sound really arrives here, and only then they are muted. When Loquara
//! ends in whatever way, macOS removes the tap, and they are heard again.

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_void};
use std::ptr::NonNull;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::thread::sleep;
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart, AudioDeviceStop,
    AudioHardwareCreateAggregateDevice, AudioHardwareDestroyAggregateDevice, AudioObjectID, CATapDescription,
    CATapMuteBehavior, kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceMainSubDeviceKey,
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceSubDeviceListKey, kAudioAggregateDeviceTapAutoStartKey,
    kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey, kAudioDevicePropertyNominalSampleRate,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioProcessPropertyIsRunningOutput, kAudioSubDeviceInputChannelsKey,
    kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey, kAudioTapPropertyDescription,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, AudioTimeStamp};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_foundation::{NSArray, NSNumber, NSString};

use super::{SYSTEM, device_name, get, processes, set};
use crate::music::Stop;
use crate::music::apps::Rules;
use crate::music::filter::{Dial, FADE, GLIDE, Muffler};
use crate::music::volumes::Volumes;

const NAME: &str = "Loquara";
/// No device takes more frames at a time.
const MOST: usize = 16_384;
/// The sound arrives within this time, or not at all.
const ARRIVAL: Duration = Duration::from_millis(600);

type Create = unsafe extern "C-unwind" fn(*const CATapDescription, *mut AudioObjectID) -> i32;
type Destroy = unsafe extern "C-unwind" fn(AudioObjectID) -> i32;

/// Looked up, because Loquara has to start where they do not exist yet: before macOS 14.2.
fn functions() -> Option<(Create, Destroy)> {
    unsafe extern "C" {
        fn dlsym(library: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }
    const ANYWHERE: *mut c_void = -2isize as *mut c_void;
    let find = |name: &CStr| NonNull::new(unsafe { dlsym(ANYWHERE, name.as_ptr()) });
    let (create, destroy) = (find(c"AudioHardwareCreateProcessTap")?, find(c"AudioHardwareDestroyProcessTap")?);
    type Found = (NonNull<c_void>, NonNull<c_void>);
    Some(unsafe { std::mem::transmute::<Found, (Create, Destroy)>((create, destroy)) })
}

/// Between this thread and the one of macOS that makes the sound.
#[derive(Default)]
struct Shared {
    dial: Dial,
    has_sound: AtomicBool,
    /// Goes on as long as the output lives.
    beats: AtomicU32,
}

struct Carrier {
    muffler: Muffler,
    samples: Vec<f32>,
    shared: Arc<Shared>,
}

/// Everything that has to be taken down again.
pub struct Muffled {
    description: Retained<CATapDescription>,
    destroy: Destroy,
    tap: AudioObjectID,
    output: AudioObjectID,
    /// The output together with the tap.
    device: AudioObjectID,
    callback: AudioDeviceIOProcID,
    /// Belongs to the thread of macOS as long as there is a callback.
    carrier: Box<UnsafeCell<Carrier>>,
    shared: Arc<Shared>,
    last_beat: u32,
}

fn dictionary(entries: &[(&CStr, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
    let keys: Vec<_> = entries.iter().map(|(key, _)| CFString::from_str(&key.to_string_lossy())).collect();
    let values: Vec<&CFType> = entries.iter().map(|(_, value)| *value).collect();
    CFDictionary::from_slices(&keys.iter().map(|key| &**key).collect::<Vec<_>>(), &values)
}

/// A device that nobody else sees.
fn combine(output: &CFString, tap: &CFString) -> Option<AudioObjectID> {
    let yes = CFBoolean::new(true);
    // Its microphone is none of our business.
    let output_part =
        dictionary(&[(kAudioSubDeviceUIDKey, output), (kAudioSubDeviceInputChannelsKey, &CFNumber::new_i32(0))]);
    let tap_part = dictionary(&[(kAudioSubTapUIDKey, tap), (kAudioSubTapDriftCompensationKey, yes)]);
    let description = dictionary(&[
        (kAudioAggregateDeviceNameKey, &CFString::from_str(NAME)),
        (kAudioAggregateDeviceUIDKey, &CFString::from_str(&format!("io.loquara.native.{}", std::process::id()))),
        (kAudioAggregateDeviceMainSubDeviceKey, output),
        (kAudioAggregateDeviceSubDeviceListKey, CFArray::from_objects(&[&*output_part]).as_ref()),
        (kAudioAggregateDeviceTapListKey, CFArray::from_objects(&[&*tap_part]).as_ref()),
        (kAudioAggregateDeviceTapAutoStartKey, yes),
        (kAudioAggregateDeviceIsPrivateKey, yes),
    ]);
    let mut device = 0;
    let status = unsafe { AudioHardwareCreateAggregateDevice((*description).as_ref(), NonNull::from(&mut device)) };
    (status == 0).then_some(device)
}

pub fn muffle(rules: &Rules, _: &mut Volumes, stop: &Stop) -> Option<Muffled> {
    let (create, destroy) = functions()?;
    let mut playing = processes(kAudioProcessPropertyIsRunningOutput)?;
    eprintln!("TRACE playing {:?}", playing.iter().map(|process| (process.object, &process.path)).collect::<Vec<_>>());
    playing.retain(|process| rules.allow(&process.path));
    if playing.is_empty() {
        return None;
    }
    let output = get::<AudioObjectID>(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice)?;
    let output_name = device_name(output)?;
    let numbers: Vec<_> = playing.iter().map(|process| NSNumber::new_u32(process.object)).collect();
    let description = unsafe {
        let processes = NSArray::from_retained_slice(&numbers);
        let description = CATapDescription::initStereoMixdownOfProcesses(CATapDescription::alloc(), &processes);
        description.setMuteBehavior(CATapMuteBehavior::Unmuted);
        description.setPrivate(true);
        description.setName(&NSString::from_str(NAME));
        description
    };
    let mut tap = 0;
    let status = unsafe { create(&*description, &mut tap) };
    eprintln!("TRACE tap {status}");
    if status != 0 {
        return None;
    }
    let shared = Arc::new(Shared::default());
    let carrier = Carrier { muffler: Muffler::new(48_000, 2), samples: vec![0.0; MOST * 2], shared: shared.clone() };
    // From here on whatever exists already is taken down when something fails.
    let mut muffled = Muffled {
        description,
        destroy,
        tap,
        output,
        device: 0,
        callback: None,
        carrier: Box::new(UnsafeCell::new(carrier)),
        shared,
        last_beat: 0,
    };
    let tap_name = unsafe { muffled.description.UUID() }.UUIDString().to_string();
    muffled.device = combine(&output_name, &CFString::from_str(&tap_name))?;
    eprintln!("TRACE device");
    let rate = get::<f64>(muffled.device, kAudioDevicePropertyNominalSampleRate);
    eprintln!("TRACE rate {rate:?}");
    let rate = rate?;
    muffled.carrier.get_mut().muffler = Muffler::new(rate as u32, 2);
    unsafe {
        let carrier = muffled.carrier.get().cast();
        let callback = NonNull::from(&mut muffled.callback);
        let made = AudioDeviceCreateIOProcID(muffled.device, Some(carry), carrier, callback);
        eprintln!("TRACE callback {made}");
        let began = AudioDeviceStart(muffled.device, muffled.callback);
        eprintln!("TRACE start {began}");
        if made != 0 || began != 0 {
            return None;
        }
    }
    eprintln!("TRACE started");
    let start = Instant::now();
    while !muffled.shared.has_sound.load(Relaxed) {
        if start.elapsed() > ARRIVAL {
            eprintln!("no sound of other apps arrives; macOS may not allow it");
            return None;
        }
        if stop.comes_within(Duration::from_millis(10)) {
            return None;
        }
    }
    eprintln!("TRACE sound after {:?}", start.elapsed());
    let is_mute = muffled.mute(true);
    eprintln!("TRACE mute {is_mute}");
    if !is_mute {
        return None;
    }
    muffled.shared.dial.is_audible.store(true, Relaxed);
    muffled.shared.dial.is_muffled.store(true, Relaxed);
    Some(muffled)
}

impl Muffled {
    /// Whether the apps themselves are still heard.
    fn mute(&self, is_muted: bool) -> bool {
        let how = if is_muted { CATapMuteBehavior::MutedWhenTapped } else { CATapMuteBehavior::Unmuted };
        unsafe { self.description.setMuteBehavior(how) };
        set(self.tap, kAudioTapPropertyDescription, &Retained::as_ptr(&self.description))
    }

    /// False when the output is gone or another one is used now.
    pub fn look(&mut self, _: &Rules, _: &mut Volumes, _: &Stop) -> bool {
        let beat = self.shared.beats.load(Relaxed);
        let goes_on = std::mem::replace(&mut self.last_beat, beat) != beat;
        goes_on && get(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice) == Some(self.output)
    }

    /// Opens the door and hands over to the apps.
    pub fn open(&mut self) {
        self.shared.dial.is_muffled.store(false, Relaxed);
        sleep(Duration::from_secs_f32(GLIDE + 0.03));
        self.mute(false);
        self.shared.dial.is_audible.store(false, Relaxed);
        sleep(Duration::from_secs_f32(FADE + 0.02));
    }
}

impl Drop for Muffled {
    fn drop(&mut self) {
        unsafe {
            if self.callback.is_some() {
                AudioDeviceStop(self.device, self.callback);
                AudioDeviceDestroyIOProcID(self.device, self.callback);
            }
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            (self.destroy)(self.tap);
        }
    }
}

unsafe fn buffers<'a>(list: NonNull<AudioBufferList>) -> &'a [AudioBuffer] {
    unsafe {
        // Not a reference to the list, which only claims to have one.
        let first = (&raw const (*list.as_ptr()).mBuffers).cast();
        slice::from_raw_parts(first, (*list.as_ptr()).mNumberBuffers as usize)
    }
}

unsafe fn samples<'a>(buffer: &AudioBuffer) -> &'a mut [f32] {
    if buffer.mData.is_null() {
        return &mut [];
    }
    unsafe { slice::from_raw_parts_mut(buffer.mData.cast(), buffer.mDataByteSize as usize / size_of::<f32>()) }
}

/// Called by macOS whenever the output needs more sound.
unsafe extern "C-unwind" fn carry(
    _: AudioObjectID,
    _: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    output: NonNull<AudioBufferList>,
    _: NonNull<AudioTimeStamp>,
    carrier: *mut c_void,
) -> i32 {
    let carrier = unsafe { &mut *carrier.cast::<Carrier>() };
    let shared = &carrier.shared;
    shared.beats.fetch_add(1, Relaxed);
    let outputs = unsafe { buffers(output) };
    let channels = |buffer: &AudioBuffer| buffer.mNumberChannels.max(1) as usize;
    let frames = |buffer: &AudioBuffer| buffer.mDataByteSize as usize / size_of::<f32>() / channels(buffer);
    let length = outputs.iter().map(frames).min().unwrap_or(0).min(MOST) * 2;
    let Some(sound) = carrier.samples.get_mut(..length) else { return 0 };
    sound.fill(0.0);
    // The tap comes last, behind whatever the output itself hears.
    if let Some(tap) = unsafe { buffers(input) }.last().filter(|tap| channels(tap) == 2) {
        sound.iter_mut().zip(unsafe { samples(tap) }).for_each(|(sound, tap)| *sound = *tap);
    }
    if sound.iter().any(|sample| sample.abs() > 1e-6) {
        shared.has_sound.store(true, Relaxed);
    }
    carrier.muffler.process(sound, &shared.dial);
    let mut first = 0;
    for buffer in outputs {
        let channels = channels(buffer);
        for (index, sample) in unsafe { samples(buffer) }.iter_mut().enumerate() {
            let channel = first + index % channels;
            *sample = if channel < 2 { sound.get(index / channels * 2 + channel).copied().unwrap_or(0.0) } else { 0.0 };
        }
        first += channels;
    }
    0
}
