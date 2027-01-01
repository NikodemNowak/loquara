//! Records what other processes play, muffles it and plays it on the usual device.
//!
//! Windows records an app after its volume was applied, so the original cannot just be muted. It keeps [`REST`] of its
//! volume instead, which nobody hears next to the muffled sound, and the recording is made louder by as much. That
//! would be terrible for the ears if the original was not lowered after all. So whatever is louder than it could be
//! is thrown away.

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle, sleep};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_FAILED};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eConsole,
    eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, CoCreateInstance, IAgileObject, IAgileObject_Impl};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL, WaitForMultipleObjects,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, HRESULT, IUnknown, Interface, Ref, Result, implement};

use crate::music::filter::{Dial, Muffler};

/// What the original keeps of its volume.
pub const REST: f32 = 0.01;
/// The loudest that can come from a lowered app, with some room for those that are too loud.
const LOUDEST: f32 = REST * 1.6;
/// How long an app is not trusted that was louder.
const DISTRUST: Duration = Duration::from_millis(300);
const RATE: u32 = 48_000;
const CHANNELS: usize = 2;
/// Asked from Windows, in units of 100 ns.
const BUFFER: i64 = 200_000;
/// Samples that wait before an app is heard, as they come unevenly.
const CUSHION: usize = RATE as usize * CHANNELS * 15 / 1000;
/// More than this is late, and most of it is dropped.
const LATE: usize = RATE as usize * CHANNELS * 80 / 1000;
/// Windows waits for 64 things at most, and one of them is the output.
const MOST: usize = 63;

const FORMAT: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: 3, // Floating point.
    nChannels: CHANNELS as u16,
    nSamplesPerSec: RATE,
    nAvgBytesPerSec: RATE * CHANNELS as u32 * 4,
    nBlockAlign: CHANNELS as u16 * 4,
    wBitsPerSample: 32,
    cbSize: 0,
};

pub struct Tap {
    pub dial: Arc<Dial>,
    is_over: Arc<AtomicBool>,
    has_sound: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Tap {
    /// Makes no sound before the dial says so.
    pub fn start(processes: &[u32]) -> std::result::Result<Self, String> {
        let (dial, is_over, has_sound): (Arc<Dial>, Arc<AtomicBool>, Arc<AtomicBool>) = Default::default();
        let (ready, is_ready) = channel();
        let shared = (processes.to_vec(), dial.clone(), is_over.clone(), has_sound.clone());
        let thread = thread::Builder::new()
            .name("muffled".to_owned())
            .spawn(move || {
                let (processes, dial, is_over, has_sound) = shared;
                let Some(_ready) = super::prepare() else { return };
                if let Err(reason) = Room::new(&processes).and_then(|mut room| {
                    _ = ready.send(Ok(()));
                    room.play(&dial, &is_over, &has_sound)
                }) {
                    _ = ready.send(Err(reason.to_string()));
                }
            })
            .map_err(|e| e.to_string())?;
        // Ends the thread if it is dropped too early.
        let tap = Self { dial, is_over, has_sound, thread: Some(thread) };
        is_ready.recv_timeout(Duration::from_secs(4)).map_err(|e| e.to_string())??;
        Ok(tap)
    }

    /// Until the first sound came in, but not longer than this.
    pub fn wait(&self, patience: Duration) {
        let start = Instant::now();
        while !self.has_sound.load(Relaxed) && start.elapsed() < patience {
            sleep(Duration::from_millis(2));
        }
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.is_over.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

/// Windows sets it when there is sound to take or room for more.
struct Signal(HANDLE);

impl Signal {
    fn new(client: &IAudioClient) -> Result<Self> {
        let signal = Self(unsafe { CreateEventW(None, false, false, None) }?);
        unsafe { client.SetEventHandle(signal.0) }?;
        Ok(signal)
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        _ = unsafe { CloseHandle(self.0) };
    }
}

struct Input {
    client: IAudioClient,
    sound: IAudioCaptureClient,
    signal: Signal,
    waiting: VecDeque<f32>,
    is_ready: bool,
    distrusted_until: Option<Instant>,
}

impl Input {
    fn new(process: u32) -> Result<Self> {
        let client = activate(process)?;
        let flags =
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &FORMAT, None) }?;
        Ok(Self {
            signal: Signal::new(&client)?,
            sound: unsafe { client.GetService() }?,
            client,
            waiting: VecDeque::with_capacity(2 * LATE),
            is_ready: false,
            distrusted_until: None,
        })
    }

    fn forget(&mut self) {
        self.waiting.clear();
        self.is_ready = false;
    }

    fn take(&mut self, must_be_low: bool) -> Result<()> {
        self.distrusted_until = self.distrusted_until.filter(|&until| Instant::now() < until);
        while unsafe { self.sound.GetNextPacketSize() }? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            unsafe { self.sound.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }?;
            let count = frames as usize * CHANNELS;
            if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                self.waiting.extend(std::iter::repeat_n(0.0, count));
            } else {
                let samples = unsafe { std::slice::from_raw_parts(data.cast::<f32>(), count) };
                // Also when it is not a number.
                if must_be_low && !samples.iter().all(|sample| sample.abs() <= LOUDEST) {
                    self.distrusted_until = Some(Instant::now() + DISTRUST);
                }
                if self.distrusted_until.is_some() {
                    self.forget();
                } else {
                    self.waiting.extend(samples);
                }
            }
            unsafe { self.sound.ReleaseBuffer(frames) }?;
        }
        if self.waiting.len() > LATE {
            self.waiting.drain(..self.waiting.len() - CUSHION);
        }
        self.is_ready |= self.waiting.len() >= CUSHION;
        Ok(())
    }
}

/// Hears only one process and those it started.
fn activate(process: u32) -> Result<IAudioClient> {
    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    struct Done(Sender<()>);
    impl IAgileObject_Impl for Done_Impl {}
    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
            _ = self.0.send(());
            Ok(())
        }
    }

    let mut wanted = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let blob = BLOB { cbSize: size_of_val(&wanted) as u32, pBlobData: (&raw mut wanted).cast() };
    // Dropping it would free `wanted`, which is not on the heap.
    let parameters = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob },
                ..Default::default()
            }),
        },
    });
    let (done, is_done) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Done(done).into();
    let mut status = HRESULT(0);
    let mut client: Option<IUnknown> = None;
    unsafe {
        let device = VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK;
        let operation =
            ActivateAudioInterfaceAsync(device, &IAudioClient::IID, Some(&raw const *parameters), &handler)?;
        is_done.recv_timeout(Duration::from_secs(2)).map_err(|_| Error::from(E_FAIL))?;
        operation.GetActivateResult(&mut status, &mut client)?;
    }
    status.ok()?;
    client.ok_or(Error::from(E_FAIL))?.cast()
}

/// Everything between the apps and the ears.
struct Room {
    inputs: Vec<Input>,
    client: IAudioClient,
    sound: IAudioRenderClient,
    signal: Signal,
    /// How many frames fit into the output.
    size: u32,
}

impl Room {
    fn new(processes: &[u32]) -> Result<Self> {
        let inputs = processes.iter().take(MOST).map(|&process| Input::new(process)).collect::<Result<Vec<_>>>()?;
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &FORMAT, None)?;
            let signal = Signal::new(&client)?;
            Ok(Self { inputs, sound: client.GetService()?, signal, size: client.GetBufferSize()?, client })
        }
    }

    /// Until it is over, or the device is gone.
    fn play(&mut self, dial: &Dial, is_over: &AtomicBool, has_sound: &AtomicBool) -> Result<()> {
        unsafe {
            _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            self.client.Start()?;
            self.inputs.iter().try_for_each(|input| input.client.Start())?;
        }
        let signals: Vec<HANDLE> =
            [self.signal.0].into_iter().chain(self.inputs.iter().map(|input| input.signal.0)).collect();
        let mut muffler = Muffler::new(RATE, CHANNELS);
        let mut mix = vec![0.0; self.size as usize * CHANNELS];
        let mut was_audible = false;
        while !is_over.load(Relaxed) {
            if unsafe { WaitForMultipleObjects(&signals, false, 20) } == WAIT_FAILED {
                return Err(Error::from_thread());
            }
            let is_audible = dial.is_audible.load(Relaxed);
            for input in &mut self.inputs {
                if is_audible && !was_audible {
                    // From before the originals were lowered.
                    input.forget();
                }
                input.take(is_audible)?;
            }
            was_audible = is_audible;

            let free = self.size - unsafe { self.client.GetCurrentPadding() }?;
            if free == 0 {
                continue;
            }
            let Some(mix) = mix.get_mut(..free as usize * CHANNELS) else { continue };
            mix.fill(0.0);
            for input in self.inputs.iter_mut().filter(|input| input.is_ready) {
                has_sound.store(true, Relaxed);
                let count = mix.len().min(input.waiting.len());
                mix.iter_mut().zip(input.waiting.drain(..count)).for_each(|(mix, sample)| *mix += sample / REST);
                input.is_ready = !input.waiting.is_empty();
            }
            muffler.process(mix, dial);
            unsafe {
                let buffer = self.sound.GetBuffer(free)?;
                buffer.cast::<f32>().copy_from_nonoverlapping(mix.as_ptr(), mix.len());
                self.sound.ReleaseBuffer(free, 0)?;
            }
        }
        Ok(())
    }
}
