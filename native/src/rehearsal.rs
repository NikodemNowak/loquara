//! Plays a recording instead of listening, to try the whole app without a voice: 16-bit mono 16 kHz WAV files
//! named in `LOQUARA_SOUND`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{sleep, spawn};
use std::time::Duration;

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
        let is_closed = Arc::new(AtomicBool::new(false));
        let closed = is_closed.clone();
        spawn(move || {
            for part in samples.chunks(320) {
                if closed.load(Ordering::Relaxed) {
                    return;
                }
                on_sound(part.to_vec());
                sleep(Duration::from_millis(20));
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
