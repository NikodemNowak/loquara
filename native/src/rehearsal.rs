//! Plays a recording instead of listening, to try the whole app without a voice: 16-bit mono 16 kHz WAV files
//! named in `LOQUARA_SOUND`. With `LOQUARA_QUIT` the program ends that many seconds after it began to listen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// Tells a test what the window of the first start shows, whenever that changes.
pub fn report(shown: String) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap();
    if *last != shown {
        eprintln!("welcome: {shown}");
        *last = shown;
    }
}

/// With `LOQUARA_FAIL` the recognition fails that many seconds after it began.
pub fn fail(since: Instant) -> Result<(), String> {
    let after = std::env::var("LOQUARA_FAIL").ok().and_then(|seconds| seconds.parse().ok());
    if after.is_some_and(|after| since.elapsed().as_secs() >= after) { Err("rehearsed".to_owned()) } else { Ok(()) }
}

pub struct Microphone {
    is_closed: Arc<AtomicBool>,
    pub rate: u32,
}

impl Microphone {
    pub fn open(
        _: Option<&str>,
        mut on_sound: impl FnMut(Vec<f32>) + Send + 'static,
        _: impl FnMut(String) + Send + 'static,
    ) -> Result<Self, String> {
        let path = std::env::var("LOQUARA_SOUND").map_err(|e| e.to_string())?;
        let file = std::fs::read(path).map_err(|e| e.to_string())?;
        let samples: Vec<f32> =
            file[44..].chunks_exact(2).map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0).collect();
        if let Some(seconds) = std::env::var("LOQUARA_QUIT").ok().and_then(|seconds| seconds.parse().ok()) {
            spawn(move || {
                sleep(Duration::from_secs(seconds));
                _ = slint::quit_event_loop();
            });
        }
        let is_closed = Arc::new(AtomicBool::new(false));
        let closed = is_closed.clone();
        spawn(move || {
            let begun = Instant::now();
            for (part, end) in samples.chunks(320).zip(1..) {
                if closed.load(Ordering::Relaxed) {
                    return;
                }
                on_sound(part.to_vec());
                // Some systems wake it up late, and a voice does not wait.
                sleep((begun + Duration::from_millis(20 * end)).saturating_duration_since(Instant::now()));
            }
        });
        Ok(Self { is_closed, rate: 16_000 })
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.is_closed.store(true, Ordering::Relaxed);
    }
}
