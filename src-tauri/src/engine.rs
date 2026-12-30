//! Local transcription, running inside this process.
//!
//! Models are GGUF files run by transcribe.cpp (ggml): no interpreter, no
//! framework, no vendor toolkit. The library picks the best device it finds:
//! a graphics card through Vulkan when there is one, the processor otherwise,
//! with a CPU kernel tier chosen for the processor it actually runs on.
//!
//! The model stays resident between dictations. Loading costs several seconds
//! and decoding costs a fraction of the audio's length, so the difference
//! between keeping it and reloading it is the difference between a pause you
//! do not notice and one you do.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use transcribe_cpp::{Backend, DeviceType, Model, ModelOptions, RunOptions, Session, SessionOptions, TimestampKind, TranscriptStyle};
use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};

/// Every model Loquara ships is trained on 16 kHz mono audio.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Rubato's sinc interpolator allocates filters per input chunk. Passing the
/// whole recording as one chunk (seven minutes of 48 kHz) exhausted memory
/// and crashed retry. A few thousand frames is enough for quality.
pub(crate) const RESAMPLE_INPUT_CHUNK: usize = 4_096;

/// Long takes are decoded in windows of at most 30 s: the models are trained
/// on clips of that length, and Cohere Transcribe 2 degrades past ~50 s in a
/// single pass.
pub(crate) const TRANSCRIBE_WINDOW_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 30;
/// Windows never end before this, so a long take is not chopped into
/// needlessly short pieces that lose sentence context.
pub(crate) const TRANSCRIBE_MIN_WINDOW_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 18;
/// Energy is measured over 20 ms frames, then averaged over 200 ms, so a cut
/// lands in a real pause rather than in the gap of a single plosive.
pub(crate) const CUT_FRAME_SAMPLES: usize = TARGET_SAMPLE_RATE as usize / 50;
const CUT_SMOOTH_FRAMES: usize = 10;

/// Which processor actually ran the last model load.
///
/// Reported to the interface so the user can see where the model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Accelerator {
    Gpu,
    Cpu,
}

/// Threads for the work that runs on the processor.
///
/// Measured on 8-bit speech models, 12 threads beat 8 by ~10-12% on a
/// 16-core/24-thread desktop while staying equal on short takes, and more than
/// 12 bring diminishing returns. Half the logical processors approximates the
/// physical cores, so hyper-threads do not fight over the same core; small
/// machines still get at least four (or every processor they have).
fn decode_threads() -> usize {
    let logical = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4);
    (logical / 2).clamp(4, 12).min(logical)
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("[model_incomplete] the model files for {model} are missing or incomplete")]
    ModelIncomplete { model: String },
    #[error("{}", crate::errors::coded("model_load_failed", format_args!("could not load the model: {}", .0)))]
    Load(String),
    #[error("{}", crate::errors::coded("audio_unreadable", format_args!("could not read the recording: {}", .0)))]
    Audio(String),
    #[error("{}", crate::errors::coded("transcription_failed", format_args!("transcription failed: {}", .0)))]
    Decode(String),
    /// The engine process died or hung (see [`crate::worker`]).
    #[error("{}", crate::errors::coded("engine_stopped", format_args!("the speech engine stopped: {}", .0)))]
    Crashed(String),
}

/// The recogniser for one model, plus which model it is.
struct Loaded {
    key: String,
    recogniser: Runner,
}

/// Where a loaded model runs: in a child process in the app, in this process
/// in unit tests and inside that child.
enum Runner {
    Local(Recogniser),
    Worker(crate::worker::Worker),
}

impl Runner {
    fn decode(&mut self, window: &[f32]) -> Result<String, EngineError> {
        match self {
            Runner::Local(recogniser) => recogniser.decode(window),
            Runner::Worker(worker) => worker.decode(window),
        }
    }

    fn configure(&mut self, options: &DecodeOptions) {
        match self {
            Runner::Local(recogniser) => recogniser.configure(options),
            Runner::Worker(worker) => worker.configure(options),
        }
    }

    fn accelerator(&self) -> Accelerator {
        let gpu = match self {
            Runner::Local(recogniser) => recogniser.on_gpu,
            Runner::Worker(worker) => worker.on_gpu(),
        };
        if gpu { Accelerator::Gpu } else { Accelerator::Cpu }
    }
}

/// How the text should come out, from the user's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeOptions {
    /// ISO code of the spoken language, or `None` to let the model decide.
    pub language: Option<String>,
    /// Leave out hesitations, repetitions and false starts.
    pub clean: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self { language: Some("pl".into()), clean: true }
    }
}

/// A loaded model's session and the options it decodes with.
pub(crate) struct Recogniser {
    session: Session,
    options: RunOptions,
    /// The weights, kept to rebuild the session on the processor.
    path: PathBuf,
    on_gpu: bool,
}

impl Recogniser {
    pub(crate) fn configure(&mut self, options: &DecodeOptions) {
        self.options = run_options(options);
    }

    /// Decodes one window. A graphics driver can fail mid-run (device lost,
    /// out of memory, a bad driver update); the model is then rebuilt on the
    /// processor and the window decoded again, so a dictation is never lost
    /// to the GPU. Later windows stay on the processor until the next load.
    pub(crate) fn decode(&mut self, window: &[f32]) -> Result<String, EngineError> {
        match self.session.run(window, &self.options) {
            Ok(result) => Ok(unquote(result.text.trim()).to_owned()),
            Err(_) if self.on_gpu => {
                let session = load_session(&self.path, Placement::Cpu)?.0;
                self.session = session;
                self.on_gpu = false;
                self.session
                    .run(window, &self.options)
                    .map(|result| unquote(result.text.trim()).to_owned())
                    .map_err(|error| EngineError::Decode(error.to_string()))
            }
            Err(error) => Err(EngineError::Decode(error.to_string())),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// The machine's dedicated graphics card when it has one, else the CPU.
    Best,
    Cpu,
}

/// Holds at most one loaded model.
///
/// Guarded by a mutex because dictation runs on a background thread while the
/// interface may ask to change models from another.
pub struct Engine {
    models_dir: PathBuf,
    loaded: Mutex<Option<Loaded>>,
    /// What the engine is doing, readable without waiting for it.
    ///
    /// Loading a model takes seconds and holds `loaded` for all of them. The
    /// interface asks what is loaded far more often than it loads anything,
    /// and it asks from the thread that draws the window: if that question
    /// queued behind a load, the whole app would stop repainting until the
    /// model was ready. This lock is only ever held for a field assignment.
    status: Mutex<Status>,
    options: Mutex<DecodeOptions>,
}

#[derive(Debug, Clone, Default)]
struct Status {
    key: Option<String>,
    accelerator: Option<Accelerator>,
    loading: bool,
}

impl Engine {
    pub fn new(models_dir: impl Into<PathBuf>) -> Self {
        Self {
            models_dir: models_dir.into(),
            loaded: Mutex::new(None),
            status: Mutex::new(Status::default()),
            options: Mutex::new(DecodeOptions::default()),
        }
    }

    /// Sets the language and style of every following decode, including the
    /// model that is already loaded.
    pub fn configure(&self, options: DecodeOptions) {
        if let Ok(mut current) = self.options.lock() {
            *current = options.clone();
        }
        if let Ok(mut guard) = self.loaded.lock()
            && let Some(loaded) = guard.as_mut()
        {
            loaded.recogniser.configure(&options);
        }
    }

    /// Where a model's files live once unpacked.
    pub fn model_dir(&self, key: &str) -> PathBuf {
        self.models_dir.join(key)
    }

    /// Whether every file a model needs is present.
    pub fn is_installed(&self, key: &str) -> bool {
        is_complete(key, &self.model_dir(key))
    }

    /// The model currently held in memory, if any.
    pub fn loaded_model(&self) -> Option<String> {
        self.status.lock().ok().and_then(|status| status.key.clone())
    }

    /// What the loaded model is running on.
    pub fn accelerator(&self) -> Option<Accelerator> {
        self.status.lock().ok().and_then(|status| status.accelerator)
    }

    /// Whether a load is in flight.
    pub fn is_loading(&self) -> bool {
        self.status.lock().map(|status| status.loading).unwrap_or(false)
    }

    /// Keeps the reported device honest after a GPU fault moved the model to
    /// the processor mid-dictation.
    fn note_accelerator(&self, accelerator: Accelerator) {
        if let Ok(mut status) = self.status.lock()
            && status.accelerator.is_some()
        {
            status.accelerator = Some(accelerator);
        }
    }

    fn set_status(&self, status: Status) {
        if let Ok(mut guard) = self.status.lock() {
            *guard = status;
        }
    }

    /// Releases the model, returning its memory to the system.
    pub fn unload(&self) {
        if let Ok(mut guard) = self.loaded.lock() {
            *guard = None;
        }
        self.set_status(Status::default());
    }

    /// Loads a model, or does nothing if it is already the loaded one.
    pub fn ensure_loaded(&self, key: &str) -> Result<(), EngineError> {
        let mut guard = self
            .loaded
            .lock()
            .map_err(|_| EngineError::Load("engine lock poisoned".into()))?;
        if guard.as_ref().is_some_and(|loaded| loaded.key == key) {
            return Ok(());
        }
        let directory = self.model_dir(key);
        if !is_complete(key, &directory) {
            self.set_status(Status::default());
            return Err(EngineError::ModelIncomplete {
                model: key.to_owned(),
            });
        }
        self.set_status(Status { key: None, accelerator: None, loading: true });
        // Drop the previous model before building the next one, so two never
        // sit in memory at the same time.
        *guard = None;

        let options = self.options.lock().map(|options| options.clone()).unwrap_or_default();
        let path = model_file(&directory);
        let loaded = if crate::worker::enabled() {
            crate::worker::Worker::start(&path, &options).map(|(worker, accelerator)| (Runner::Worker(worker), accelerator))
        } else {
            load_recogniser(&path, &options).map(|(recogniser, accelerator)| (Runner::Local(recogniser), accelerator))
        };
        match loaded {
            Ok((recogniser, accelerator)) => {
                *guard = Some(Loaded { key: key.to_owned(), recogniser });
                self.set_status(Status {
                    key: Some(key.to_owned()),
                    accelerator: Some(accelerator),
                    loading: false,
                });
                Ok(())
            }
            Err(error) => {
                self.set_status(Status::default());
                Err(error)
            }
        }
    }

    /// Bounded local preview through the same resident native runtime as final
    /// WAV recognition. The model mutex permits only one inference at a time.
    pub fn transcribe_audio_samples(&self, key: &str, samples: &[f32], cancel: &AtomicBool) -> Result<String, EngineError> {
        if samples.len() > TRANSCRIBE_WINDOW_SAMPLES {
            return Err(EngineError::Decode("preview exceeds thirty seconds".into()));
        }
        if cancel.load(Ordering::SeqCst) { return Err(EngineError::Decode("preview cancelled".into())); }
        self.ensure_loaded(key)?;
        let mut guard = self.loaded.lock().map_err(|_| EngineError::Decode("engine lock poisoned".into()))?;
        let loaded = guard.as_mut().ok_or_else(|| EngineError::Decode("model unloaded".into()))?;
        let text = transcribe_samples(&mut loaded.recogniser, samples, Some(cancel));
        self.note_accelerator(loaded.recogniser.accelerator());
        let text = text?;
        if cancel.load(Ordering::SeqCst) { return Err(EngineError::Decode("preview cancelled".into())); }
        Ok(text)
    }

    /// Decodes one window of a take that is still being recorded, for
    /// [`crate::progressive`]. Returns `None`, without waiting for the model,
    /// once `stop` is set: whatever is left is decoded by the final pass.
    pub fn transcribe_window(&self, key: &str, window: &[f32], stop: &AtomicBool) -> Result<Option<String>, EngineError> {
        if window.len() > TRANSCRIBE_WINDOW_SAMPLES {
            return Err(EngineError::Decode("window exceeds thirty seconds".into()));
        }
        if !has_speech(window) {
            return Ok(Some(String::new()));
        }
        if stop.load(Ordering::SeqCst) { return Ok(None); }
        self.ensure_loaded(key)?;
        if stop.load(Ordering::SeqCst) { return Ok(None); }
        let mut guard = self.loaded.lock().map_err(|_| EngineError::Decode("engine lock poisoned".into()))?;
        let loaded = guard.as_mut().ok_or_else(|| EngineError::Decode("model unloaded".into()))?;
        let text = window_text(window, |window| decode_window(&mut loaded.recogniser, window)).map(Some);
        self.note_accelerator(loaded.recogniser.accelerator());
        text
    }

    /// The final pass over a take already converted to 16 kHz mono, reusing
    /// windows decoded while it was recorded. Identical to [`Self::transcribe`]
    /// on the same audio; the model lock is taken only if something is left
    /// to decode.
    pub fn transcribe_prepared(
        &self,
        key: &str,
        samples: &[f32],
        cache: &WindowCache,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, EngineError> {
        let mut guard = None;
        final_text(samples, cache, cancel, |window| {
            if guard.is_none() {
                self.ensure_loaded(key)?;
                guard = Some(self.loaded.lock().map_err(|_| EngineError::Decode("engine lock poisoned".into()))?);
            }
            let loaded = guard
                .as_mut()
                .and_then(|guard| guard.as_mut())
                .ok_or_else(|| EngineError::Decode("model was unloaded mid-transcription".into()))?;
            let text = decode_window(&mut loaded.recogniser, window);
            self.note_accelerator(loaded.recogniser.accelerator());
            text
        })
    }

    /// Transcribes a recording, loading the model first if necessary.
    ///
    /// Long takes are split into windows: feeding seven minutes to the encoder
    /// in one call aborts the process.
    pub fn transcribe(
        &self,
        key: &str,
        audio: &Path,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, EngineError> {
        let samples = read_as_target_rate(audio)?;
        self.ensure_loaded(key)?;
        let mut guard = self
            .loaded
            .lock()
            .map_err(|_| EngineError::Decode("engine lock poisoned".into()))?;
        let loaded = guard
            .as_mut()
            .ok_or_else(|| EngineError::Decode("model was unloaded mid-transcription".into()))?;
        let text = transcribe_samples(&mut loaded.recogniser, &samples, cancel);
        self.note_accelerator(loaded.recogniser.accelerator());
        text
    }
}

/// The weights file of a model, under the name every model is stored as.
fn model_file(directory: &Path) -> PathBuf {
    directory.join(crate::models::WEIGHTS_FILE)
}

/// Whether `directory` holds the complete weights of `key`.
///
/// Downloads land under a `.part` name and are renamed only once their hash
/// matches, so a file of the published size is the whole model.
fn is_complete(key: &str, directory: &Path) -> bool {
    let Some(spec) = crate::models::spec(key) else {
        return false;
    };
    std::fs::metadata(model_file(directory)).is_ok_and(|meta| meta.len() == spec.files[0].bytes)
}

fn run_options(options: &DecodeOptions) -> RunOptions {
    RunOptions {
        language: options.language.clone(),
        transcript_style: if options.clean { TranscriptStyle::Clean } else { TranscriptStyle::Verbatim },
        timestamps: TimestampKind::None,
        ..Default::default()
    }
}

/// Loads a model and runs it once, on a dedicated graphics card when the
/// machine has one and on the processor otherwise.
///
/// Integrated graphics are not used: on many laptops they are slower than
/// the processor beside them, and a driver fault there is the likeliest way
/// for dictation to break on a machine nobody tested. If the card refuses the
/// model, or the first decode fails on it, the model is loaded on the CPU.
///
/// The warm-up decode touches every weight page and, on a GPU, makes the
/// driver compile its shaders. Vulkan does that once per machine and caches
/// the result (about 17 s the very first time, a fraction of a second after),
/// so the first real dictation does not pay for it.
pub(crate) fn load_recogniser(path: &Path, options: &DecodeOptions) -> Result<(Recogniser, Accelerator), EngineError> {
    let options = run_options(options);
    if let Ok((session, true)) = load_session(path, Placement::Best) {
        let mut recogniser = Recogniser { session, options: options.clone(), path: path.to_owned(), on_gpu: true };
        if warm_up(&mut recogniser).is_ok() {
            return Ok((recogniser, Accelerator::Gpu));
        }
    }
    let (session, _) = load_session(path, Placement::Cpu)?;
    let mut recogniser = Recogniser { session, options, path: path.to_owned(), on_gpu: false };
    let _ = warm_up(&mut recogniser);
    Ok((recogniser, Accelerator::Cpu))
}

/// A session for the model at `path`, and whether it landed on a GPU.
fn load_session(path: &Path, placement: Placement) -> Result<(Session, bool), EngineError> {
    crate::hardware::ensure_backends().map_err(EngineError::Load)?;
    let gpu = match placement {
        Placement::Best => crate::hardware::dedicated_gpu_device(),
        Placement::Cpu => None,
    };
    let on_gpu = gpu.is_some();
    let model_options = match gpu {
        Some(device) => ModelOptions { backend: Backend::Auto, device: Some(device), ..Default::default() },
        None => ModelOptions { backend: Backend::Cpu, ..Default::default() },
    };
    let model = Model::load_with(path, &model_options).map_err(|error| EngineError::Load(error.to_string()))?;
    let on_gpu = on_gpu && model.device().is_ok_and(|device| matches!(device.device_type, DeviceType::Gpu));
    let session = model
        .session_with(&SessionOptions { n_threads: decode_threads() as i32, ..Default::default() })
        .map_err(|error| EngineError::Load(error.to_string()))?;
    Ok((session, on_gpu))
}

/// One second of a quiet tone, decoded and thrown away.
fn warm_up(recogniser: &mut Recogniser) -> Result<(), EngineError> {
    let tone: Vec<f32> = (0..TARGET_SAMPLE_RATE as usize)
        .map(|index| 0.02 * (index as f32 * 0.07).sin())
        .collect();
    recogniser
        .session
        .run(&tone, &recogniser.options)
        .map(|_| ())
        .map_err(|error| EngineError::Decode(error.to_string()))
}

/// Encodes 16 kHz mono samples as a WAV, in memory.
pub fn encode_target_rate_wav(samples: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: TARGET_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(samples.len().saturating_mul(2).saturating_add(44)));
    {
        let mut writer =
            hound::WavWriter::new(&mut cursor, spec).expect("cursor writes cannot fail");
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            writer
                .write_sample(value)
                .expect("cursor writes cannot fail");
        }
        writer.finalize().expect("cursor writes cannot fail");
    }
    cursor.into_inner()
}

/// The smallest WAV worth uploading to a provider.
///
/// A capture is routinely 48 kHz stereo — six times the bytes of the 16 kHz
/// mono every recogniser actually consumes — and those extra bytes are paid
/// for on the upload, which is where a slow take is slow.
pub fn compact_wav(path: &Path) -> Result<Vec<u8>, EngineError> {
    read_as_target_rate(path).map(|samples| encode_target_rate_wav(&samples))
}

/// Reads a WAV file as 16 kHz mono float samples.
///
/// Recordings are captured in whatever format the input device offers, which
/// is routinely 48 kHz stereo, while the models are trained on 16 kHz mono.
/// Samples are streamed in bounded chunks and downmixed inline so peak memory
/// stays proportional to the 16 kHz mono output instead of the raw recording.
pub fn read_as_target_rate(path: &Path) -> Result<Vec<f32>, EngineError> {
    let mut reader =
        hound::WavReader::open(path).map_err(|error| EngineError::Audio(error.to_string()))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let total_frames = reader.duration() as usize;
    let expected_out = ((total_frames as u64)
        .saturating_mul(u64::from(TARGET_SAMPLE_RATE))
        / u64::from(spec.sample_rate.max(1))) as usize;
    let mut mono = Vec::with_capacity(if spec.sample_rate == TARGET_SAMPLE_RATE {
        total_frames
    } else {
        total_frames.min(RESAMPLE_INPUT_CHUNK)
    });
    let inv_channels = 1.0_f32 / channels as f32;
    let scale = if spec.bits_per_sample > 0 && spec.bits_per_sample <= 32 {
        1.0_f32 / (1_u64 << (spec.bits_per_sample - 1)) as f32
    } else {
        1.0_f32
    };

    if spec.sample_rate == TARGET_SAMPLE_RATE {
        let mut frame_sum = 0.0_f32;
        let mut ch = 0usize;
        match spec.sample_format {
            hound::SampleFormat::Int => {
                for sample in reader.samples::<i32>() {
                    let value = sample.map_err(|error| EngineError::Audio(error.to_string()))?;
                    frame_sum += value as f32 * scale;
                    ch += 1;
                    if ch == channels {
                        mono.push(frame_sum * inv_channels);
                        frame_sum = 0.0;
                        ch = 0;
                    }
                }
            }
            hound::SampleFormat::Float => {
                for sample in reader.samples::<f32>() {
                    let value = sample.map_err(|error| EngineError::Audio(error.to_string()))?;
                    frame_sum += value;
                    ch += 1;
                    if ch == channels {
                        mono.push(frame_sum * inv_channels);
                        frame_sum = 0.0;
                        ch = 0;
                    }
                }
            }
        }
        return Ok(mono);
    }

    let mut resampler = target_rate_resampler(spec.sample_rate)?;
    let mut output = Vec::with_capacity(expected_out.saturating_add(RESAMPLE_INPUT_CHUNK));
    let mut chunk = Vec::with_capacity(RESAMPLE_INPUT_CHUNK);
    let mut input_frames = 0usize;
    let mut frame_sum = 0.0_f32;
    let mut ch = 0usize;

    let mut push_frame = |sample: f32, chunk: &mut Vec<f32>, output: &mut Vec<f32>, resampler: &mut SincFixedIn<f32>| -> Result<(), EngineError> {
        chunk.push(sample);
        input_frames += 1;
        if chunk.len() == RESAMPLE_INPUT_CHUNK {
            let waves = resampler
                .process(&[chunk.as_slice()], None)
                .map_err(|error| EngineError::Audio(error.to_string()))?;
            if let Some(channel) = waves.first() {
                output.extend_from_slice(channel);
            }
            chunk.clear();
        }
        Ok(())
    };

    match spec.sample_format {
        hound::SampleFormat::Int => {
            for sample in reader.samples::<i32>() {
                let value = sample.map_err(|error| EngineError::Audio(error.to_string()))?;
                frame_sum += value as f32 * scale;
                ch += 1;
                if ch == channels {
                    push_frame(frame_sum * inv_channels, &mut chunk, &mut output, &mut resampler)?;
                    frame_sum = 0.0;
                    ch = 0;
                }
            }
        }
        hound::SampleFormat::Float => {
            for sample in reader.samples::<f32>() {
                let value = sample.map_err(|error| EngineError::Audio(error.to_string()))?;
                frame_sum += value;
                ch += 1;
                if ch == channels {
                    push_frame(frame_sum * inv_channels, &mut chunk, &mut output, &mut resampler)?;
                    frame_sum = 0.0;
                    ch = 0;
                }
            }
        }
    }

    if input_frames == 0 {
        return Ok(Vec::new());
    }
    let waves = if chunk.is_empty() {
        resampler.process_partial::<&[f32]>(None, None)
    } else {
        resampler.process_partial(Some(&[chunk.as_slice()]), None)
    }
    .map_err(|error| EngineError::Audio(error.to_string()))?;
    if let Some(channel) = waves.first() {
        output.extend_from_slice(channel);
    }
    let expected = (input_frames as u64)
        .saturating_mul(u64::from(TARGET_SAMPLE_RATE))
        / u64::from(spec.sample_rate);
    output.truncate(expected as usize);
    Ok(output)
}

/// Averages active channels into one. If a multi-channel interface has an
/// unplugged/silent channel (peak < 0.001) alongside live audio (> 0.01), the
/// dead channel is excluded so speech is not attenuated by 6 dB.
pub(crate) fn downmix(interleaved: &[f32], channels: u16) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let ch_count = channels as usize;
    let mut peaks = vec![0.0_f32; ch_count];
    for frame in interleaved.chunks_exact(ch_count) {
        for (peak, &sample) in peaks.iter_mut().zip(frame.iter()) {
            let abs = sample.abs();
            if abs.is_finite() && abs > *peak {
                *peak = abs;
            }
        }
    }
    let max_peak = peaks.iter().copied().fold(0.0_f32, f32::max);
    let active_mask: Vec<bool> = if max_peak > 0.01 {
        peaks.iter().map(|&peak| peak >= 0.001).collect()
    } else {
        vec![true; ch_count]
    };
    let active_count = active_mask.iter().filter(|&&active| active).count().max(1) as f32;
    interleaved
        .chunks_exact(ch_count)
        .map(|frame| {
            frame
                .iter()
                .zip(active_mask.iter())
                .filter_map(|(&sample, &active)| active.then_some(sample))
                .sum::<f32>()
                / active_count
        })
        .collect()
}

/// Converts to 16 kHz.
///
/// Uses a windowed-sinc resampler rather than dropping samples: plain
/// decimation folds everything above 8 kHz back down into the speech band as
/// aliasing, which the acoustic model then has to hear through.
#[cfg(test)]
fn resample(samples: Vec<f32>, from_rate: u32) -> Result<Vec<f32>, EngineError> {
    if from_rate == TARGET_SAMPLE_RATE || samples.is_empty() {
        return Ok(samples);
    }
    let ratio = TARGET_SAMPLE_RATE as f64 / from_rate as f64;
    let mut resampler = target_rate_resampler(from_rate)?;
    let mut output = Vec::with_capacity(
        ((samples.len() as f64 * ratio).ceil() as usize).saturating_add(RESAMPLE_INPUT_CHUNK),
    );
    let mut pos = 0;
    while pos + RESAMPLE_INPUT_CHUNK <= samples.len() {
        let chunk = &samples[pos..pos + RESAMPLE_INPUT_CHUNK];
        let waves = resampler
            .process(&[chunk], None)
            .map_err(|error| EngineError::Audio(error.to_string()))?;
        if let Some(channel) = waves.first() {
            output.extend_from_slice(channel);
        }
        pos += RESAMPLE_INPUT_CHUNK;
    }
    let remainder = &samples[pos..];
    let waves = if remainder.is_empty() {
        resampler.process_partial::<&[f32]>(None, None)
    } else {
        resampler.process_partial(Some(&[remainder]), None)
    }
    .map_err(|error| EngineError::Audio(error.to_string()))?;
    if let Some(channel) = waves.first() {
        output.extend_from_slice(channel);
    }
    let expected = (samples.len() as u64)
        .saturating_mul(u64::from(TARGET_SAMPLE_RATE))
        / u64::from(from_rate);
    output.truncate(expected as usize);
    Ok(output)
}

/// The resampler [`resample`] uses, fed [`RESAMPLE_INPUT_CHUNK`] frames at a
/// time. Progressive decoding builds the same one, so feeding it the capture
/// as it arrives gives exactly the samples reading the finished WAV would.
pub(crate) fn target_rate_resampler(from_rate: u32) -> Result<SincFixedIn<f32>, EngineError> {
    let parameters = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = TARGET_SAMPLE_RATE as f64 / from_rate as f64;
    SincFixedIn::<f32>::new(ratio, 1.0, parameters, RESAMPLE_INPUT_CHUNK, 1)
        .map_err(|error| EngineError::Audio(error.to_string()))
}

/// Splits a take into contiguous, non-overlapping windows the encoder can
/// handle, cutting each one in the quietest stretch between 18 and 30 s.
///
/// Windows used to be fixed 30 s slices hopping by 29 s. The second window
/// then started in the middle of whatever word was being spoken at 29 s, and
/// the overlap was joined back without being removed, so every long take got
/// a duplicated, half-cut phrase at each boundary ("coś poszło nie tak. Zło
/// nie tak."). Cutting in a pause, with no overlap, means no word is ever
/// split and nothing is transcribed twice.
/// Earliest point where a genuine inter-sentence pause (≥500 ms) can commit a
/// progressive window early, so 11–29 s takes decode in the background while
/// the user is still speaking instead of waiting until 30 s.
pub(crate) const EARLY_PAUSE_MIN_WINDOW_SAMPLES: usize = TARGET_SAMPLE_RATE as usize * 10;
/// Duration of a genuine inter-sentence pause (500 ms = 25 × 20 ms frames).
pub(crate) const EARLY_PAUSE_SILENCE_FRAMES: usize = 25;
pub(crate) const EARLY_PAUSE_SILENCE_SAMPLES: usize = CUT_FRAME_SAMPLES * EARLY_PAUSE_SILENCE_FRAMES;
/// DC-free RMS threshold below which a 20 ms frame counts as pause silence.
const EARLY_PAUSE_RMS: f32 = 0.008;

/// Computes the DC-free mean-square energy of a single audio frame.
#[inline]
fn frame_ac_energy(frame: &[f32]) -> f32 {
    let mut sum = 0.0_f32;
    let mut count = 0usize;
    for &sample in frame {
        if sample.is_finite() {
            sum += sample;
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let mean = sum / count as f32;
    frame
        .iter()
        .map(|&sample| {
            if sample.is_finite() {
                let ac = sample - mean;
                ac * ac
            } else {
                0.0
            }
        })
        .sum::<f32>()
        / frame.len() as f32
}

/// Returns the end sample of the next committed window starting at `start`,
/// or `None` if `samples[start..]` is still accumulating.
///
/// Both [`transcription_windows`] (batch) and [`crate::progressive::ProgressiveFinal::commit`]
/// call this function, guaranteeing bit-identical window boundaries:
/// 1. Once at least 8 s + 400 ms have accumulated, commit at the midpoint of
///    the first genuine ≥400 ms silence pause (provided real speech preceded it).
/// 2. If the user speaks continuously for >30 s with no 400 ms pause, fall back
///    to [`quietest_cut`] between 18 s and 30 s.
pub(crate) fn next_window_end(samples: &[f32], start: usize) -> Option<usize> {
    let remaining = samples.len().saturating_sub(start);
    if remaining > EARLY_PAUSE_MIN_WINDOW_SAMPLES + EARLY_PAUSE_SILENCE_SAMPLES {
        let search_from = start + EARLY_PAUSE_MIN_WINDOW_SAMPLES;
        let search_to = (start + TRANSCRIBE_WINDOW_SAMPLES).min(samples.len());
        let pause_threshold = EARLY_PAUSE_RMS * EARLY_PAUSE_RMS;
        let mut quiet_run = 0usize;
        for (frame_idx, frame) in samples[search_from..search_to].chunks_exact(CUT_FRAME_SAMPLES).enumerate() {
            if frame_ac_energy(frame) < pause_threshold {
                quiet_run += 1;
                if quiet_run == EARLY_PAUSE_SILENCE_FRAMES {
                    let pause_end = search_from + (frame_idx + 1) * CUT_FRAME_SAMPLES;
                    let pause_start = pause_end - EARLY_PAUSE_SILENCE_SAMPLES;
                    if has_speech(&samples[start..pause_start]) {
                        return Some(pause_start + EARLY_PAUSE_SILENCE_SAMPLES / 2);
                    }
                    // No speech yet in this window (e.g. long initial silence);
                    // keep scanning rather than cutting empty silence.
                    quiet_run = 0;
                }
            } else {
                quiet_run = 0;
            }
        }
    }
    if remaining > TRANSCRIBE_WINDOW_SAMPLES {
        return Some(quietest_cut(
            samples,
            start + TRANSCRIBE_MIN_WINDOW_SAMPLES,
            start + TRANSCRIBE_WINDOW_SAMPLES,
        ));
    }
    None
}

pub(crate) fn transcription_windows(samples: &[f32]) -> Vec<(usize, usize)> {
    let sample_count = samples.len();
    if sample_count == 0 {
        return Vec::new();
    }
    let mut windows = Vec::new();
    let mut start = 0;
    while let Some(end) = next_window_end(samples, start) {
        windows.push((start, end));
        start = end;
    }
    windows.push((start, sample_count));
    windows
}

/// The centre of the quietest ~200 ms stretch within `from..to`.
///
/// Ties go to the latest candidate, so steady silence (or a synthetic take of
/// constant level) still produces windows as long as allowed.
pub(crate) fn quietest_cut(samples: &[f32], from: usize, to: usize) -> usize {
    let to = to.min(samples.len());
    let frames: Vec<f32> = samples[from..to]
        .chunks(CUT_FRAME_SAMPLES)
        .map(frame_ac_energy)
        .collect();
    if frames.len() <= CUT_SMOOTH_FRAMES {
        return to;
    }
    let mut best = (f32::INFINITY, frames.len() - CUT_SMOOTH_FRAMES);
    for (first, run) in frames.windows(CUT_SMOOTH_FRAMES).enumerate() {
        let energy: f32 = run.iter().sum();
        if energy <= best.0 {
            best = (energy, first);
        }
    }
    let centre_frame = best.1 + CUT_SMOOTH_FRAMES / 2;
    (from + centre_frame * CUT_FRAME_SAMPLES).min(to)
}

/// Frames quieter than this (about -66 dBFS) are digital silence: what a
/// noise gate or Windows voice processing leaves between phrases. A real room
/// is louder than this even when nobody speaks, so ordinary pauses are kept.
const DIGITAL_SILENCE_RMS: f32 = 0.0005;
/// Silent runs longer than 2 s are shortened...
const MAX_SILENCE_FRAMES: usize = 100;
/// ...to 0.8 s at each end, so the pause still reads as a pause.
const KEPT_SILENCE_FRAMES: usize = 40;

/// Shortens long stretches of gated, near-zero silence to 1.6 s.
///
/// Measured on real takes from a gated USB microphone: when a window started
/// with 3-5 s of digital silence, Parakeet dropped the first words after it
/// ("Nowy zrzut ekranu nagrywania" came back as "Nrywania"), and long takes
/// lost whole sentences. Such silence is unlike anything the model was trained
/// on, so recognition sees at most 1.6 s of it. The WAV on disk is not touched.
///
/// The cap used to be 0.4 s for any run over 0.6 s. That squeezed ordinary
/// thinking pauses too, and Parakeet, which reads the whole window at once,
/// then lost its sentence boundaries: a take opening "A próbowałeś…" came
/// back as "a próbowałeś…", words merged across the splice ("żeby" → "żebyśś")
/// and silent takes produced "Okay." from nothing. Over 80 of the user's takes
/// the 2 s / 1.6 s setting kept every word the 0.4 s cap recovered in long
/// takes, while short takes come out as they would from the untouched audio.
fn shorten_digital_silence(samples: &[f32]) -> Vec<f32> {
    shorten_digital_silence_tracked(samples).samples
}

/// [`shorten_digital_silence`] applied to audio that is still growing.
pub(crate) struct Shortened {
    pub samples: Vec<f32>,
    /// How many leading output samples no later audio can change: everything
    /// before a trailing silent run (which may still grow past 2 s and lose
    /// its middle) and before a trailing, still-partial frame. The first
    /// 0.8 s of that run is kept whatever its final length, so it counts.
    pub stable: usize,
    /// Where silence was dropped: (output index, input samples removed).
    pub removed: Vec<(usize, usize)>,
}

impl Shortened {
    /// The input index an output index came from.
    pub fn source_index(&self, output_index: usize) -> usize {
        output_index
            + self
                .removed
                .iter()
                .filter(|(at, _)| *at <= output_index)
                .map(|(_, removed)| removed)
                .sum::<usize>()
    }
}

pub(crate) fn shorten_digital_silence_tracked(samples: &[f32]) -> Shortened {
    let frames: Vec<&[f32]> = samples.chunks(CUT_FRAME_SAMPLES).collect();
    let silent = |frame: &[f32]| {
        frame.len() == CUT_FRAME_SAMPLES
            && frame.iter().map(|sample| if sample.is_finite() { sample * sample } else { 0.0 }).sum::<f32>()
                / (frame.len() as f32)
                < DIGITAL_SILENCE_RMS * DIGITAL_SILENCE_RMS
    };
    let mut output = Vec::with_capacity(samples.len());
    let mut removed = Vec::new();
    let mut open_run_stable = None;
    let mut index = 0;
    while index < frames.len() {
        if !silent(frames[index]) {
            output.extend_from_slice(frames[index]);
            index += 1;
            continue;
        }
        let run_start = index;
        while index < frames.len() && silent(frames[index]) {
            index += 1;
        }
        let run = &frames[run_start..index];
        // Followed by nothing, or only by a frame still being filled: more
        // audio may extend this run.
        if frames[index..].iter().all(|frame| frame.len() < CUT_FRAME_SAMPLES) {
            open_run_stable = Some(output.len() + run.len().min(KEPT_SILENCE_FRAMES) * CUT_FRAME_SAMPLES);
        }
        if run.len() > MAX_SILENCE_FRAMES {
            for frame in &run[..KEPT_SILENCE_FRAMES] {
                output.extend_from_slice(frame);
            }
            removed.push((output.len(), (run.len() - 2 * KEPT_SILENCE_FRAMES) * CUT_FRAME_SAMPLES));
            for frame in &run[run.len() - KEPT_SILENCE_FRAMES..] {
                output.extend_from_slice(frame);
            }
        } else {
            for frame in run {
                output.extend_from_slice(frame);
            }
        }
    }
    let stable = open_run_stable.unwrap_or(output.len() - samples.len() % CUT_FRAME_SAMPLES);
    Shortened { samples: output, stable, removed }
}

fn join_window_transcripts(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A 20 ms frame at or above this level (-40 dBFS) counts as possible speech.
const SPEECH_FRAME_RMS: f32 = 0.01;
/// How much possible speech a window needs before it is worth decoding.
const MIN_SPEECH_FRAMES: usize = 5;

/// Whether `samples` contain anything louder than a silent room.
///
/// Speech models invent a word for silence: the user's empty takes, whose loudest
/// 20 ms frame stays between -51 and -40 dBFS, came back as "Okay.", "Yeah."
/// or "Mm.". Across all 267 of the user's recordings, the quietest take with
/// real speech peaked at -23 dBFS and held over a second above -50 dBFS, so
/// asking for 100 ms at -40 dBFS or louder leaves a 17 dB margin on the speech
/// side while every silent take falls below it.
pub(crate) fn has_speech(samples: &[f32]) -> bool {
    samples
        .chunks(CUT_FRAME_SAMPLES)
        .filter(|frame| {
            let mut sum = 0.0_f32;
            let mut count = 0usize;
            for &sample in *frame {
                if sample.is_finite() {
                    sum += sample;
                    count += 1;
                }
            }
            if count == 0 {
                return false;
            }
            let mean = sum / count as f32;
            let energy = frame
                .iter()
                .map(|&sample| {
                    if sample.is_finite() {
                        let ac = sample - mean;
                        ac * ac
                    } else {
                        0.0
                    }
                })
                .sum::<f32>()
                / frame.len() as f32;
            energy >= SPEECH_FRAME_RMS * SPEECH_FRAME_RMS
        })
        .nth(MIN_SPEECH_FRAMES - 1)
        .is_some()
}

fn transcribe_samples(
    recogniser: &mut Runner,
    samples: &[f32],
    cancel: Option<&AtomicBool>,
) -> Result<String, EngineError> {
    final_text(samples, &WindowCache::new(), cancel, |window| decode_window(recogniser, window))
}

fn decode_window(recogniser: &mut Runner, window: &[f32]) -> Result<String, EngineError> {
    recogniser.decode(window)
}

/// Cohere Transcribe 2 sometimes wraps a whole short utterance in quotation
/// marks ("„Poza tym nie zauważyłem…”") although nothing was quoted. A pair
/// that encloses the entire text, with no other quotation mark inside, is
/// taken off; a real quotation inside a sentence is left alone.
fn unquote(text: &str) -> &str {
    const PAIRS: [(char, char); 4] = [('„', '”'), ('“', '”'), ('"', '"'), ('«', '»')];
    for (open, close) in PAIRS {
        if let Some(inner) = text.strip_prefix(open).and_then(|rest| rest.strip_suffix(close))
            && !inner.contains(['„', '“', '”', '"', '«', '»'])
        {
            return inner.trim();
        }
    }
    text
}

/// Text already decoded for a window, keyed by where the window lies in the
/// silence-shortened take and a hash of its samples.
pub type WindowCache = std::collections::HashMap<WindowKey, String>;
pub type WindowKey = (usize, usize, u64);

/// FNV-1a over the samples' bits: a window is reused only if every sample
/// matches what the final pass would decode.
pub(crate) fn window_hash(window: &[f32]) -> u64 {
    window.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, sample| {
        sample
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
    })
}

/// What one window contributes to the transcript: nothing without speech,
/// otherwise the model's trimmed text.
pub(crate) fn window_text(
    window: &[f32],
    decode: impl FnOnce(&[f32]) -> Result<String, EngineError>,
) -> Result<String, EngineError> {
    if !has_speech(window) {
        return Ok(String::new());
    }
    Ok(decode(window)?.trim().to_owned())
}

/// The final transcript of a whole take (16 kHz mono): shorten gated
/// silence, cut into windows, decode each, join.
///
/// The one definition of the final pass. A window found in `cache` under the
/// same position and sample hash is not decoded again; progressive decoding
/// fills the cache while the take is still being recorded, so at stop only the
/// windows it has not seen are decoded. An empty cache is the batch pass.
pub(crate) fn final_text(
    samples: &[f32],
    cache: &WindowCache,
    cancel: Option<&AtomicBool>,
    mut decode: impl FnMut(&[f32]) -> Result<String, EngineError>,
) -> Result<String, EngineError> {
    let samples = &shorten_digital_silence(samples);
    let mut parts = Vec::new();
    for (start, end) in transcription_windows(samples) {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err(EngineError::Decode("transcription cancelled".into()));
        }
        let window = &samples[start..end];
        let cached = if cache.is_empty() { None } else { cache.get(&(start, end, window_hash(window))) };
        let text = match cached {
            Some(text) => text.clone(),
            None => window_text(window, &mut decode)?,
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }
    Ok(join_window_transcripts(&parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface asks these questions from the thread that draws the
    /// window. Answering them used to mean waiting for the model to finish
    /// loading, which froze Loquara for as long as the load took.
    #[test]
    fn status_is_readable_while_a_model_is_being_loaded() {
        use std::sync::mpsc;
        use std::sync::Arc;

        let temp = tempfile::tempdir().unwrap();
        let engine = Arc::new(Engine::new(temp.path()));
        let held = engine.loaded.lock().unwrap();

        let asking = Arc::clone(&engine);
        let (answered, answer) = mpsc::channel();
        std::thread::spawn(move || {
            let status = (asking.loaded_model(), asking.accelerator(), asking.is_installed("cohere-nano"));
            let _ = answered.send(status);
        });

        let status = answer
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("status must not queue behind the load lock");
        assert_eq!(status, (None, None, false));
        drop(held);
    }

    #[test]
    fn stereo_is_averaged_into_one_channel() {
        let interleaved = [1.0, 0.0, 0.5, 0.5, -1.0, 1.0];

        assert_eq!(downmix(&interleaved, 2), vec![0.5, 0.5, 0.0]);
    }

    #[test]
    fn mono_audio_is_left_alone() {
        let mono = [0.1, 0.2, 0.3];

        assert_eq!(downmix(&mono, 1), mono.to_vec());
    }

    #[test]
    fn audio_already_at_the_target_rate_is_not_resampled() {
        let samples = vec![0.1, 0.2, 0.3];

        assert_eq!(resample(samples.clone(), TARGET_SAMPLE_RATE).unwrap(), samples);
    }

    #[test]
    fn resampling_produces_the_expected_number_of_samples() {
        // One second at 48 kHz has to come out as roughly one second at 16 kHz;
        // a length that drifts means the audio would be played back at the
        // wrong speed and the model would hear the wrong thing.
        let one_second = vec![0.0_f32; 48_000];

        let out = resample(one_second, 48_000).unwrap();

        let drift = (out.len() as i64 - TARGET_SAMPLE_RATE as i64).abs();
        assert!(drift < 200, "expected about 16000 samples, got {}", out.len());
    }

    #[test]
    fn resampling_a_long_take_uses_bounded_chunks() {
        const {
            assert!(
                RESAMPLE_INPUT_CHUNK <= 8_192,
                "a chunk the size of the whole file is what crashed 7-minute retries"
            );
        }
        // Ten seconds at 48 kHz is longer than one chunk, so this actually
        // walks the loop instead of treating the file as a single buffer.
        let ten_seconds = vec![0.0_f32; 48_000 * 10];

        let out = resample(ten_seconds, 48_000).unwrap();

        let expected = i64::from(TARGET_SAMPLE_RATE) * 10;
        let drift = (out.len() as i64 - expected).abs();
        assert!(
            drift < 400,
            "expected about {expected} samples, got {}",
            out.len()
        );
    }

    #[test]
    fn a_compact_wav_is_16k_mono_and_six_times_smaller_than_the_capture() {
        // A second of 48 kHz stereo, the shape most microphones produce.
        let samples: Vec<f32> = (0..48_000 * 2)
            .map(|index| ((index % 100) as f32 / 100.0) - 0.5)
            .collect();
        let path = std::env::temp_dir().join("loquara-compact-test.wav");
        {
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            for sample in &samples {
                writer.write_sample((sample * 32767.0) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        let compact = compact_wav(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        let reader = hound::WavReader::new(std::io::Cursor::new(&compact)).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.duration(), 16_000);
        // 48 kHz stereo is 192 000 bytes per second; this is 32 000.
        assert!(compact.len() < 40_000, "got {} bytes", compact.len());
    }

    #[test]
    fn an_empty_recording_resamples_to_nothing() {
        assert!(resample(Vec::new(), 48_000).unwrap().is_empty());
    }

    #[test]
    fn a_short_take_is_a_single_transcription_window() {
        assert_eq!(transcription_windows(&vec![0.1; 16_000]), vec![(0, 16_000)]);
        assert!(transcription_windows(&[]).is_empty());
        assert_eq!(
            transcription_windows(&vec![0.1; TRANSCRIBE_WINDOW_SAMPLES]),
            vec![(0, TRANSCRIBE_WINDOW_SAMPLES)]
        );
    }

    /// Steady "speech" with a 300 ms pause at `pause_at` seconds.
    fn speech_with_pause(seconds: usize, pause_at: f32) -> Vec<f32> {
        let rate = TARGET_SAMPLE_RATE as usize;
        let mut samples: Vec<f32> = (0..seconds * rate)
            .map(|index| 0.3 * ((index as f32) * 0.07).sin())
            .collect();
        let pause = (pause_at * rate as f32) as usize;
        samples[pause..pause + rate * 3 / 10].fill(0.0);
        samples
    }

    #[test]
    fn a_seven_minute_take_is_split_into_encoder_sized_windows() {
        // This is the 6:49 recording: one-shot decode aborted the process
        // (Windows 0xc0000409). Windows must cover every sample exactly once
        // and never exceed the length that already transcribes successfully.
        let samples = vec![0.2_f32; TARGET_SAMPLE_RATE as usize * 409];
        let windows = transcription_windows(&samples);

        assert!(windows.len() > 1);
        assert_eq!(windows[0].0, 0);
        assert_eq!(windows.last().map(|(_, end)| *end), Some(samples.len()));
        assert!(windows.iter().all(|(start, end)| end - start <= TRANSCRIBE_WINDOW_SAMPLES));
        assert!(windows.windows(2).all(|pair| pair[0].1 == pair[1].0), "{windows:?}");
    }

    #[test]
    fn long_takes_are_cut_in_a_pause_not_in_the_middle_of_a_word() {
        // Regression: fixed 30 s windows hopping by 29 s split the word
        // spoken at 29-30 s and transcribed that second twice, so the user's
        // 48 s take came back as "coś poszło nie tak. Zło nie tak.".
        let rate = TARGET_SAMPLE_RATE as usize;
        let samples = speech_with_pause(48, 23.5);

        let windows = transcription_windows(&samples);

        assert_eq!(windows.len(), 2, "{windows:?}");
        let cut = windows[0].1;
        let pause = (23.5 * rate as f32) as usize..(23.8 * rate as f32) as usize;
        assert!(pause.contains(&cut), "cut at {cut} missed the pause {pause:?}");
        assert_eq!(windows[1], (cut, samples.len()), "windows must not overlap");
    }

    #[test]
    fn long_gated_silence_is_shortened_but_speech_and_short_pauses_are_kept() {
        let rate = TARGET_SAMPLE_RATE as usize;
        let speech: Vec<f32> = (0..rate).map(|index| 0.2 * ((index as f32) * 0.05).sin()).collect();
        let short_pause = vec![0.0_f32; rate / 2];
        let gated = vec![0.00001_f32; rate * 5];
        let input = [gated.clone(), speech.clone(), short_pause.clone(), speech.clone(), gated, speech.clone()].concat();

        let output = shorten_digital_silence(&input);

        let kept = 2 * KEPT_SILENCE_FRAMES * CUT_FRAME_SAMPLES;
        assert_eq!(output.len(), 3 * speech.len() + short_pause.len() + 2 * kept);
        // Speech survives sample for sample.
        assert_eq!(&output[kept..kept + speech.len()], speech.as_slice());
        assert_eq!(&output[output.len() - speech.len()..], speech.as_slice());
    }

    #[test]
    fn a_gated_thinking_pause_is_left_intact() {
        // Regression: a 1.5 s pause was squeezed to 0.4 s, which made
        // Parakeet open the real take "A próbowałeś…" in lower case.
        let rate = TARGET_SAMPLE_RATE as usize;
        let speech: Vec<f32> = (0..rate).map(|index| 0.2 * ((index as f32) * 0.05).sin()).collect();
        let pause = vec![0.00001_f32; rate * 3 / 2];
        let input = [speech.clone(), pause, speech].concat();

        assert_eq!(shorten_digital_silence(&input), input);
    }

    #[test]
    fn room_noise_is_not_mistaken_for_digital_silence() {
        // -54 dBFS hiss: an ungated microphone in a quiet room.
        let hiss: Vec<f32> = (0..TARGET_SAMPLE_RATE as usize * 5)
            .map(|index| if index % 2 == 0 { 0.002 } else { -0.002 })
            .collect();

        assert_eq!(shorten_digital_silence(&hiss).len(), hiss.len());
    }

    #[test]
    fn a_pause_before_the_minimum_window_is_not_used_as_a_cut() {
        // A pause at 5 s would make a needlessly short first window.
        let samples = speech_with_pause(40, 5.0);

        let windows = transcription_windows(&samples);

        assert!(windows[0].1 >= TRANSCRIBE_MIN_WINDOW_SAMPLES, "{windows:?}");
        assert!(windows[0].1 <= TRANSCRIBE_WINDOW_SAMPLES, "{windows:?}");
    }

    #[test]
    fn window_transcripts_are_joined_without_empty_pieces() {
        assert_eq!(
            join_window_transcripts(&[
                "  pierwsza  ".into(),
                String::new(),
                "druga".into(),
            ]),
            "pierwsza druga"
        );
    }

    #[test]
    fn decode_threads_stay_in_the_measured_range() {
        let threads = decode_threads();
        let logical = std::thread::available_parallelism().map(|count| count.get()).unwrap_or(4);
        assert!((1..=12).contains(&threads), "{threads}");
        assert!(threads >= 4.min(logical), "{threads}");
    }

    #[test]
    fn only_a_complete_weights_file_counts_as_installed() {
        let temp = tempfile::tempdir().unwrap();
        let engine = Engine::new(temp.path());
        let directory = engine.model_dir("cohere-nano");
        std::fs::create_dir_all(&directory).unwrap();
        assert!(!engine.is_installed("cohere-nano"));

        let file = std::fs::File::create(directory.join(crate::models::WEIGHTS_FILE)).unwrap();
        file.set_len(1000).unwrap();
        assert!(!engine.is_installed("cohere-nano"), "a truncated file is not a model");

        file.set_len(crate::models::spec("cohere-nano").unwrap().files[0].bytes).unwrap();
        assert!(engine.is_installed("cohere-nano"));
        assert!(!engine.is_installed("cohere-2b"));
    }

    #[test]
    fn the_previous_engines_model_does_not_count_as_installed() {
        let temp = tempfile::tempdir().unwrap();
        let engine = Engine::new(temp.path());
        let directory = engine.model_dir("parakeet");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("encoder-model.onnx"), b"x").unwrap();

        assert!(!engine.is_installed("parakeet"));
    }

    #[test]
    fn quotation_marks_around_the_whole_utterance_are_removed() {
        assert_eq!(unquote("„Poza tym nie zauważyłem błędów.”"), "Poza tym nie zauważyłem błędów.");
        assert_eq!(unquote("\"Okay.\""), "Okay.");
        assert_eq!(unquote("Powiedział „tak” i wyszedł."), "Powiedział „tak” i wyszedł.");
        assert_eq!(unquote("„Tak” i „nie”"), "„Tak” i „nie”");
    }

    #[test]
    fn decode_options_map_onto_the_engine() {
        let clean = run_options(&DecodeOptions { language: Some("pl".into()), clean: true });
        assert_eq!(clean.language.as_deref(), Some("pl"));
        assert_eq!(clean.transcript_style, TranscriptStyle::Clean);
        let verbatim = run_options(&DecodeOptions { language: None, clean: false });
        assert_eq!(verbatim.language, None);
        assert_eq!(verbatim.transcript_style, TranscriptStyle::Verbatim);
    }

    /// Low-level noise shaped like the user's empty takes: a floor around
    /// -60 dBFS with a few clicks up to -41 dBFS.
    fn silent_take(seconds: usize) -> Vec<f32> {
        let rate = TARGET_SAMPLE_RATE as usize;
        let mut samples: Vec<f32> = (0..seconds * rate)
            .map(|index| if index % 2 == 0 { 0.001 } else { -0.001 })
            .collect();
        for click in [rate / 2, rate, rate * 3 / 2] {
            samples[click..click + CUT_FRAME_SAMPLES].iter_mut().enumerate().for_each(|(index, sample)| {
                *sample = if index % 2 == 0 { 0.009 } else { -0.009 };
            });
        }
        samples
    }

    #[test]
    fn a_take_without_speech_is_not_decoded() {
        assert!(!has_speech(&silent_take(4)));
        assert!(!has_speech(&[]));
        assert!(!has_speech(&vec![0.0; TARGET_SAMPLE_RATE as usize * 3]));
    }

    #[test]
    fn quiet_speech_is_still_decoded() {
        // A quarter of a second of speech at -32 dBFS (RMS), well below the
        // quietest real take (-23 dBFS peak), inside an otherwise silent take.
        let rate = TARGET_SAMPLE_RATE as usize;
        let mut samples = silent_take(3);
        for (index, sample) in samples[rate..rate + rate / 4].iter_mut().enumerate() {
            *sample = 0.035 * ((index as f32) * 0.05).sin();
        }
        assert!(has_speech(&samples));
    }

    #[test]
    fn a_single_loud_click_is_not_speech() {
        let mut samples = silent_take(2);
        samples[1000..1000 + CUT_FRAME_SAMPLES].fill(0.5);
        assert!(!has_speech(&samples));
    }

    /// End-to-end check against a real model and a real recording.
    ///
    /// Ignored by default because it needs a downloaded model, which is far
    /// too large to keep in the repository. Run it with the two paths set:
    ///
    /// ```text
    /// LOQUARA_TEST_MODELS=<dir containing cohere-nano/>     /// LOQUARA_TEST_WAV=<a .wav file>     ///   cargo test --lib engine::tests::transcribes -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs a downloaded model"]
    fn transcribes_a_real_recording() {
        let models = std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS");
        let wav = std::env::var("LOQUARA_TEST_WAV").expect("LOQUARA_TEST_WAV");
        let engine = Engine::new(models);

        let started = std::time::Instant::now();
        let text = engine.transcribe("cohere-nano", Path::new(&wav), None).unwrap();
        let first = started.elapsed();

        // Loading is the expensive part, so the second pass proves the model
        // is still resident rather than rebuilt.
        let started = std::time::Instant::now();
        let again = engine.transcribe("cohere-nano", Path::new(&wav), None).unwrap();
        let second = started.elapsed();

        println!("first: {first:?}  second: {second:?}");
        println!("accelerator: {:?}", engine.accelerator());
        println!("text: {text}");
        assert!(!text.is_empty());
        assert_eq!(text, again);
        assert!(second < first, "the model should not be reloaded");
    }

    /// Prints what the model hears with and without being told the language.
    /// Set `LOQUARA_TEST_WAVS` to a folder of recordings named `pl_1.wav`.
    #[test]
    #[ignore = "needs a downloaded model and recordings"]
    fn hears_the_language_without_being_told() {
        let models = std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS");
        let folder = std::env::var("LOQUARA_TEST_WAVS").expect("LOQUARA_TEST_WAVS");
        let engine = Engine::new(models);
        let mut recordings: Vec<PathBuf> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "wav"))
            .collect();
        recordings.sort();
        for wav in recordings {
            let name = wav.file_stem().unwrap().to_string_lossy().into_owned();
            let spoken = name.split('_').next().unwrap().to_owned();
            let heard = |language: Option<String>| {
                engine.configure(DecodeOptions { language, clean: true });
                engine.transcribe("cohere-nano", &wav, None).unwrap()
            };
            let (told, alone) = (heard(Some(spoken)), heard(None));
            println!("{name}\n  told:  {told}\n  alone: {alone}");
            assert!(!alone.is_empty());
        }
    }

    /// The whole out-of-process path against the built app: transcription
    /// through the worker, then the same with the worker crashing on its
    /// first GPU decode, which must fall back to the processor and still
    /// return the text. Needs `LOQUARA_WORKER_EXE` (a built loquara.exe)
    /// besides the variables above.
    #[test]
    #[ignore = "needs a downloaded model and a built app"]
    fn transcribes_through_the_worker_and_survives_a_gpu_crash() {
        let models = std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS");
        let wav = std::env::var("LOQUARA_TEST_WAV").expect("LOQUARA_TEST_WAV");
        let exe = std::env::var("LOQUARA_WORKER_EXE").expect("LOQUARA_WORKER_EXE");
        crate::worker::enable(PathBuf::from(exe));
        let key = std::env::var("LOQUARA_TEST_MODEL").unwrap_or_else(|_| "cohere-nano".into());

        let engine = Engine::new(&models);
        let text = engine.transcribe(&key, Path::new(&wav), None).unwrap();
        println!("worker on {:?}: {text}", engine.accelerator());
        assert!(!text.is_empty());

        // SAFETY: test-only, single-threaded at this point.
        unsafe { std::env::set_var(crate::worker::FAULT_ENV, "1") };
        let engine = Engine::new(&models);
        let recovered = engine.transcribe(&key, Path::new(&wav), None).unwrap();
        unsafe { std::env::remove_var(crate::worker::FAULT_ENV) };
        println!("after a crash on {:?}: {recovered}", engine.accelerator());
        assert!(!recovered.is_empty());
    }

    /// The backends are registered once per process: a reload after an
    /// unload (keep-alive) or from a second engine must reuse them, not fail.
    #[test]
    #[ignore = "needs a downloaded model"]
    fn the_model_reloads_after_unload_in_the_same_process() {
        let models = std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS");
        let engine = Engine::new(models.clone());
        engine.ensure_loaded("cohere-nano").unwrap();
        engine.unload();
        engine.ensure_loaded("cohere-nano").unwrap();
        Engine::new(models).ensure_loaded("cohere-nano").unwrap();
    }

    /// A real take with no speech in it must come back empty rather than as
    /// "Okay." Set `LOQUARA_TEST_SILENT_WAV` alongside `LOQUARA_TEST_MODELS`.
    #[test]
    #[ignore = "needs a downloaded model"]
    fn a_real_silent_take_transcribes_to_nothing() {
        let models = std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS");
        let wav = std::env::var("LOQUARA_TEST_SILENT_WAV").expect("LOQUARA_TEST_SILENT_WAV");
        let engine = Engine::new(models);

        assert_eq!(engine.transcribe("cohere-nano", Path::new(&wav), None).unwrap(), "");
    }

    #[test]
    #[ignore = "needs a downloaded model"]
    fn profile_transcription_pipeline() {
        let models = PathBuf::from(std::env::var("LOQUARA_TEST_MODELS").expect("LOQUARA_TEST_MODELS"));
        let wav = PathBuf::from(std::env::var("LOQUARA_TEST_WAV").expect("LOQUARA_TEST_WAV"));
        let model_dir = models.join("cohere-nano");

        let t0 = std::time::Instant::now();
        let samples = read_as_target_rate(&wav).unwrap();
        let t_read = t0.elapsed();

        let t1 = std::time::Instant::now();
        let shortened = shorten_digital_silence(&samples);
        let windows = transcription_windows(&shortened);
        let t_prep = t1.elapsed();

        let audio_sec = samples.len() as f64 / TARGET_SAMPLE_RATE as f64;
        let short_sec = shortened.len() as f64 / TARGET_SAMPLE_RATE as f64;
        let win_lens: Vec<String> = windows
            .iter()
            .map(|(s, e)| format!("{:.1}s", (e - s) as f64 / TARGET_SAMPLE_RATE as f64))
            .collect();
        println!(
            "WAV={:?} audio={:.2}s shortened={:.2}s windows={} {:?} | read+resample={:?} shorten+win={:?}",
            wav.file_name().unwrap_or_default(),
            audio_sec,
            short_sec,
            windows.len(),
            win_lens,
            t_read,
            t_prep,
        );

        let (rec, accelerator) = load_recogniser(&model_file(&model_dir), &DecodeOptions::default()).unwrap();
        let mut rec = Runner::Local(rec);
        println!("accelerator: {accelerator:?}");
        let t_all = std::time::Instant::now();
        let mut last_ms = 0u128;
        let mut parts = Vec::new();
        for &(s, e) in &windows {
            let t_w = std::time::Instant::now();
            let text = decode_window(&mut rec, &shortened[s..e]).unwrap();
            last_ms = t_w.elapsed().as_millis();
            parts.push(text);
        }
        let all_ms = t_all.elapsed().as_millis();
        println!(
            "  threads={} => total_decode={}ms  STOP_TAIL_DECODE={}ms  text={:?}",
            decode_threads(),
            all_ms,
            last_ms,
            join_window_transcripts(&parts),
        );
    }

    #[test]
    fn loading_a_model_that_is_not_there_says_so() {
        let temp = tempfile::tempdir().unwrap();
        let engine = Engine::new(temp.path());

        let error = engine.ensure_loaded("cohere-nano").unwrap_err();

        assert!(matches!(error, EngineError::ModelIncomplete { .. }), "{error:?}");
        assert_eq!(engine.loaded_model(), None);
    }
}
