//! The speech engine in a child process.
//!
//! Inference runs in native code (ggml) that talks to the graphics driver.
//! When that code crashes — a driver fault, a lost device, an out-of-memory
//! abort — it takes its whole process with it. Running it in a child of the
//! app (the same executable, started with [`WORKER_FLAG`]) turns such a crash
//! into an error the app can handle: the worker is started again with the
//! graphics card kept out of it, and the window that was being decoded is
//! decoded again on the processor. The user sees a slower dictation, not a
//! closed app.
//!
//! The protocol is one JSON line per request and per reply over the child's
//! stdin and stdout; a decode request is followed by its samples as raw
//! little-endian `f32`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::engine::{Accelerator, DecodeOptions, EngineError};

/// Starts the engine worker instead of the app.
pub const WORKER_FLAG: &str = "--engine-worker";
/// Keeps the graphics card out of the worker.
pub const CPU_ONLY_FLAG: &str = "--cpu-only";
/// Prints what hardware the engine sees, as JSON, and exits.
pub const PROBE_FLAG: &str = "--probe-hardware";

/// Set in the environment, makes a worker that may use the GPU abort on its
/// first decode, as a crashing driver would. Used to test the recovery.
pub const FAULT_ENV: &str = "LOQUARA_FAULT_GPU_DECODE";

/// Longest a single request may take before the worker is presumed hung.
/// A 30 s window on a slow laptop's processor with the large model takes
/// well under a minute; a driver hang does not end at all.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);
/// Loading includes the first Vulkan shader compile (~20 s on a fast GPU).
const LOAD_TIMEOUT: Duration = Duration::from_secs(300);
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

static COMMAND: OnceLock<PathBuf> = OnceLock::new();
/// Set once the GPU has crashed a worker: every later worker in this run of
/// the app keeps to the processor.
static GPU_FAILED: AtomicBool = AtomicBool::new(false);

/// Runs the engine out of process from now on, using `executable` (the app
/// itself). Without this call the engine stays in process, which is what the
/// unit tests use.
pub fn enable(executable: PathBuf) {
    let _ = COMMAND.set(executable);
}

pub fn enabled() -> bool {
    COMMAND.get().is_some()
}

/// Handles the worker and probe modes of the executable. Returns `true` when
/// the process was one of them and has done its job.
pub fn main_if_requested() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == PROBE_FLAG) {
        if args.iter().any(|arg| arg == CPU_ONLY_FLAG) {
            crate::hardware::restrict_to_cpu();
        }
        let hardware = crate::hardware::probe_here();
        println!("{}", serde_json::to_string(&hardware).unwrap_or_default());
        return true;
    }
    if args.iter().any(|arg| arg == WORKER_FLAG) {
        if args.iter().any(|arg| arg == CPU_ONLY_FLAG) {
            crate::hardware::restrict_to_cpu();
        }
        let cpu_only = args.iter().any(|arg| arg == CPU_ONLY_FLAG);
        serve(std::io::stdin().lock(), std::io::stdout().lock(), !cpu_only && std::env::var_os(FAULT_ENV).is_some());
        return true;
    }
    false
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Load { path: PathBuf, language: Option<String>, clean: bool },
    Configure { language: Option<String>, clean: bool },
    /// Followed by `samples` little-endian f32 values.
    Decode { samples: usize },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gpu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Reply {
    fn failed(error: impl ToString) -> Self {
        Self { ok: false, error: Some(error.to_string()), ..Default::default() }
    }
}

/// The worker's loop: one request in, one reply out, until stdin closes
/// (which is also what happens when the app exits or is killed).
fn serve(input: impl BufRead, mut output: impl Write, crash_on_decode: bool) {
    let mut input = input;
    let mut recogniser = None;
    let mut line = String::new();
    let mut bytes_scratch = Vec::new();
    let mut window_scratch = Vec::new();
    loop {
        line.clear();
        if input.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let reply = match serde_json::from_str::<Request>(line.trim()) {
            Err(error) => Reply::failed(format!("bad request: {error}")),
            Ok(Request::Load { path, language, clean }) => {
                recogniser = None;
                match crate::engine::load_recogniser(&path, &DecodeOptions { language, clean }) {
                    Ok((loaded, accelerator)) => {
                        recogniser = Some(loaded);
                        Reply { ok: true, gpu: Some(accelerator == Accelerator::Gpu), ..Default::default() }
                    }
                    Err(error) => Reply::failed(error),
                }
            }
            Ok(Request::Configure { language, clean }) => {
                if let Some(recogniser) = recogniser.as_mut() {
                    recogniser.configure(&DecodeOptions { language, clean });
                }
                Reply { ok: true, ..Default::default() }
            }
            Ok(Request::Decode { samples }) => {
                let max_samples = crate::engine::TRANSCRIBE_WINDOW_SAMPLES * 2;
                let Some(byte_len) = samples.checked_mul(4).filter(|_| samples <= max_samples) else {
                    let reply = Reply::failed("decode window exceeds maximum size");
                    let Ok(json) = serde_json::to_string(&reply) else { return };
                    if writeln!(output, "{json}").and_then(|()| output.flush()).is_err() {
                        return;
                    }
                    continue;
                };
                bytes_scratch.resize(byte_len, 0);
                if input.read_exact(&mut bytes_scratch).is_err() {
                    return;
                }
                window_scratch.clear();
                window_scratch.reserve(samples);
                for chunk in bytes_scratch.chunks_exact(4) {
                    window_scratch.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                if crash_on_decode {
                    std::process::abort();
                }
                match recogniser.as_mut() {
                    None => Reply::failed("no model loaded"),
                    Some(recogniser) => match recogniser.decode(&window_scratch) {
                        Ok(text) => Reply { ok: true, text: Some(text), ..Default::default() },
                        Err(error) => Reply::failed(error),
                    },
                }
            }
        };
        let Ok(json) = serde_json::to_string(&reply) else { return };
        if writeln!(output, "{json}").and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}

fn spawn(executable: &Path, args: &[&str]) -> std::io::Result<Child> {
    let mut command = Command::new(executable);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn()
}

/// Asks a child process what hardware the engine sees. A crash or a hang
/// there is `None`; the probe is then repeated with the GPU kept out, so the
/// processor is still described.
pub fn probe_hardware() -> Option<crate::hardware::Hardware> {
    let executable = COMMAND.get()?;
    let run = |args: &[&str]| -> Option<crate::hardware::Hardware> {
        let mut child = spawn(executable, args).ok()?;
        let mut stdout = child.stdout.take()?;
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            let _ = sender.send(text);
        });
        let text = receiver.recv_timeout(PROBE_TIMEOUT).ok();
        let _ = child.kill();
        let _ = child.wait();
        serde_json::from_str(text?.trim()).ok()
    };
    run(&[PROBE_FLAG]).or_else(|| run(&[PROBE_FLAG, CPU_ONLY_FLAG]))
}

/// A running worker with one model loaded.
pub struct Worker {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<Reply>,
    stderr_tail: std::sync::Arc<std::sync::Mutex<String>>,
    path: PathBuf,
    options: DecodeOptions,
    on_gpu: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Unloading a model is ending its process: every byte it held goes
        // back to the system at once.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    /// Starts a worker and loads the model at `path` in it. A worker that
    /// crashes while loading on the GPU is replaced by one on the processor.
    pub fn start(path: &Path, options: &DecodeOptions) -> Result<(Self, Accelerator), EngineError> {
        let cpu_only = GPU_FAILED.load(Ordering::SeqCst);
        match Self::start_once(path, options, cpu_only) {
            Err(EngineError::Crashed(_)) if !cpu_only => {
                GPU_FAILED.store(true, Ordering::SeqCst);
                Self::start_once(path, options, true)
            }
            other => other,
        }
    }

    fn start_once(path: &Path, options: &DecodeOptions, cpu_only: bool) -> Result<(Self, Accelerator), EngineError> {
        let executable = COMMAND.get().ok_or_else(|| EngineError::Load("engine worker is not configured".into()))?;
        let args: &[&str] = if cpu_only { &[WORKER_FLAG, CPU_ONLY_FLAG] } else { &[WORKER_FLAG] };
        let mut child = spawn(executable, args).map_err(|error| EngineError::Load(format!("could not start the engine: {error}")))?;
        let stdin = child.stdin.take().ok_or_else(|| EngineError::Load("engine has no input".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| EngineError::Load("engine has no output".into()))?;
        let stderr_tail = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            std::thread::spawn(move || {
                const MAX_STDERR_BYTES: usize = 2048;
                let mut buffer = [0_u8; 512];
                let mut reader = stderr;
                while let Ok(read) = reader.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    let chunk = String::from_utf8_lossy(&buffer[..read]);
                    if let Ok(mut text) = tail.lock() {
                        text.push_str(&chunk);
                        if text.len() > MAX_STDERR_BYTES {
                            let drop_to = text.len() - MAX_STDERR_BYTES;
                            let mut boundary = drop_to;
                            while !text.is_char_boundary(boundary) {
                                boundary += 1;
                            }
                            text.drain(..boundary);
                        }
                    }
                }
            });
        }
        let (sender, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                let reply = serde_json::from_str(&line).unwrap_or_else(|error| Reply::failed(format!("bad reply: {error}")));
                if sender.send(reply).is_err() {
                    return;
                }
            }
        });
        let mut worker = Self { child, stdin, replies, stderr_tail, path: path.to_owned(), options: options.clone(), on_gpu: false };
        let request = Request::Load { path: path.to_owned(), language: options.language.clone(), clean: options.clean };
        let reply = worker.request(&request, &[], LOAD_TIMEOUT)?;
        if !reply.ok {
            return Err(EngineError::Load(reply.error.unwrap_or_default()));
        }
        worker.on_gpu = reply.gpu.unwrap_or(false);
        let accelerator = if worker.on_gpu { Accelerator::Gpu } else { Accelerator::Cpu };
        Ok((worker, accelerator))
    }

    /// Sends one request and waits for its reply. A worker that has died or
    /// stopped answering is reported as [`EngineError::Crashed`].
    fn request(&mut self, request: &Request, samples: &[f32], timeout: Duration) -> Result<Reply, EngineError> {
        let json = serde_json::to_string(request).map_err(|error| EngineError::Decode(error.to_string()))?;
        let mut write_result = self.stdin.write_all(json.as_bytes()).and_then(|()| self.stdin.write_all(b"\n"));
        if write_result.is_ok() && !samples.is_empty() {
            #[cfg(target_endian = "little")]
            {
                let bytes = unsafe {
                    std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), std::mem::size_of_val(samples))
                };
                write_result = self.stdin.write_all(bytes);
            }
            #[cfg(not(target_endian = "little"))]
            {
                let mut bytes = Vec::with_capacity(samples.len() * 4);
                for sample in samples {
                    bytes.extend_from_slice(&sample.to_le_bytes());
                }
                write_result = self.stdin.write_all(&bytes);
            }
        }
        if write_result.and_then(|()| self.stdin.flush()).is_err() {
            return Err(EngineError::Crashed(self.crash_message("the engine process has exited")));
        }
        match self.replies.recv_timeout(timeout) {
            Ok(reply) => Ok(reply),
            Err(RecvTimeoutError::Timeout) => {
                let _ = self.child.kill();
                Err(EngineError::Crashed(self.crash_message("the engine stopped responding")))
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err(EngineError::Crashed(self.crash_message("the engine process has exited")))
            }
        }
    }

    fn crash_message(&self, base: &str) -> String {
        let detail = self
            .stderr_tail
            .lock()
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        match detail {
            Some(detail) => format!("{base}: {detail}"),
            None => base.to_owned(),
        }
    }

    /// Decodes one window. If the worker crashed doing it on the GPU, a
    /// worker on the processor takes over and decodes the window again.
    pub fn decode(&mut self, window: &[f32]) -> Result<String, EngineError> {
        match self.decode_once(window) {
            Err(EngineError::Crashed(reason)) if self.on_gpu => {
                GPU_FAILED.store(true, Ordering::SeqCst);
                let (replacement, _) = Self::start_once(&self.path, &self.options, true)
                    .map_err(|_| EngineError::Crashed(reason))?;
                *self = replacement;
                self.decode_once(window)
            }
            other => other,
        }
    }

    fn decode_once(&mut self, window: &[f32]) -> Result<String, EngineError> {
        let reply = self.request(&Request::Decode { samples: window.len() }, window, REQUEST_TIMEOUT)?;
        if reply.ok {
            Ok(reply.text.unwrap_or_default())
        } else {
            Err(EngineError::Decode(reply.error.unwrap_or_default()))
        }
    }

    pub fn configure(&mut self, options: &DecodeOptions) {
        self.options = options.clone();
        let request = Request::Configure { language: options.language.clone(), clean: options.clean };
        let _ = self.request(&request, &[], REQUEST_TIMEOUT);
    }

    pub fn on_gpu(&self) -> bool {
        self.on_gpu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(requests: &[u8]) -> Vec<Reply> {
        let mut output = Vec::new();
        serve(std::io::Cursor::new(requests.to_vec()), &mut output, false);
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_decode_before_any_load_is_refused_and_the_samples_are_consumed() {
        let mut input = br#"{"op":"decode","samples":2}"#.to_vec();
        input.push(b'\n');
        input.extend_from_slice(&0.5_f32.to_le_bytes());
        input.extend_from_slice(&(-0.5_f32).to_le_bytes());
        input.extend_from_slice(b"{\"op\":\"configure\",\"language\":\"pl\",\"clean\":true}\n");

        let replies = run(&input);

        assert_eq!(replies.len(), 2, "the samples were not mistaken for a request");
        assert!(!replies[0].ok);
        assert!(replies[1].ok);
    }

    #[test]
    fn a_model_that_cannot_be_loaded_says_so() {
        let replies = run(b"{\"op\":\"load\",\"path\":\"nowhere/model.gguf\",\"language\":\"pl\",\"clean\":true}\n");
        assert_eq!(replies.len(), 1);
        assert!(!replies[0].ok);
        assert!(replies[0].error.is_some());
    }

    #[test]
    fn garbage_gets_an_error_not_a_crash() {
        let replies = run(b"not json\n");
        assert!(!replies[0].ok);
    }

    #[test]
    fn requests_round_trip() {
        let request = Request::Decode { samples: 3 };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(json, r#"{"op":"decode","samples":3}"#);
    }
}
