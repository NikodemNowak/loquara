//! Makes music sound as if it came from the next room: without the high tones, quieter and with a little echo.
//! Allocates nothing while it works, because it runs where sound must not wait.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where the filter begins to take tones away: open, and with the door closed.
const OPEN: f32 = 18_000.0;
const CLOSED: f32 = 600.0;
/// How much quieter it is behind the door, in decibels.
const QUIETER: f32 = -8.0;
/// Seconds until the door is closed or open.
pub const GLIDE: f32 = 0.3;
/// Seconds until the music is there or gone.
pub const FADE: f32 = 0.03;
/// Two filters in a row, together a Butterworth filter with 24 dB per octave.
const SHARPNESS: [f32; 2] = [0.541_196_1, 1.306_563];
/// Samples between two steps of a moving door.
const STEP: usize = 16;
/// Milliseconds and strength of the echoes, on the left and on the right.
const ECHOES: [[(f32, f32); 3]; 2] =
    [[(7.0, 0.16), (13.0, 0.10), (23.0, 0.06)], [(9.0, 0.15), (17.0, 0.09), (27.0, 0.05)]];
const LONGEST_ECHO: f32 = 30.0;

/// What the thread with the music tells the one that makes the sound.
#[derive(Default)]
pub struct Dial {
    pub is_audible: AtomicBool,
    pub is_muffled: AtomicBool,
}

#[derive(Clone, Copy, Default)]
struct LowPass {
    b: f32,
    a1: f32,
    a2: f32,
}

impl LowPass {
    /// From the cookbook of Robert Bristow-Johnson.
    fn new(rate: f32, cutoff: f32, sharpness: f32) -> Self {
        let (sin, cos) = (2.0 * PI * cutoff / rate).sin_cos();
        let alpha = sin / (2.0 * sharpness);
        let a0 = 1.0 + alpha;
        Self { b: (1.0 - cos) / (2.0 * a0), a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0 }
    }

    fn run(&self, memory: &mut [f32; 2], x: f32) -> f32 {
        let y = self.b * x + memory[0];
        memory[0] = 2.0 * self.b * x - self.a1 * y + memory[1];
        memory[1] = self.b * x - self.a2 * y;
        // Numbers next to nothing take the processor long.
        for value in memory {
            if value.abs() < 1e-20 {
                *value = 0.0;
            }
        }
        y
    }
}

struct Channel {
    memories: [[f32; 2]; 2],
    /// What was heard last, as a ring.
    past: Vec<f32>,
    /// In samples, with their strength.
    echoes: [(usize, f32); 3],
}

pub struct Muffler {
    rate: f32,
    channels: Vec<Channel>,
    at: usize,
    /// 0 is an open door, 1 a closed one.
    door: f32,
    volume: f32,
    /// What follows from `door`.
    filters: [LowPass; 2],
    gain: f32,
}

impl Muffler {
    pub fn new(rate: u32, channels: usize) -> Self {
        let rate = rate.max(8_000) as f32;
        let samples = |milliseconds: f32| (rate * milliseconds / 1000.0) as usize;
        let channels = std::iter::repeat_n(ECHOES, channels.div_ceil(2))
            .flatten()
            .take(channels)
            .map(|echoes| Channel {
                memories: Default::default(),
                past: vec![0.0; samples(LONGEST_ECHO) + 1],
                echoes: echoes.map(|(delay, strength)| (samples(delay), strength)),
            })
            .collect();
        let mut muffler =
            Self { rate, channels, at: 0, door: 0.0, volume: 0.0, filters: Default::default(), gain: 1.0 };
        muffler.set_door(0.0);
        muffler
    }

    fn set_door(&mut self, door: f32) {
        self.door = door;
        self.gain = 10f32.powf(QUIETER * door / 20.0);
        // Every step is the same interval to the ear.
        let cutoff = (OPEN * (CLOSED / OPEN).powf(door)).min(self.rate * 0.45);
        self.filters = SHARPNESS.map(|sharpness| LowPass::new(self.rate, cutoff, sharpness));
    }

    /// `samples` has one sample of every channel after the other.
    #[expect(clippy::indexing_slicing, reason = "the place in a ring is always taken modulo its length")]
    pub fn process(&mut self, samples: &mut [f32], dial: &Dial) {
        let aim = |is_on: &AtomicBool| f32::from(u8::from(is_on.load(Ordering::Relaxed)));
        let (door, volume) = (aim(&dial.is_muffled), aim(&dial.is_audible));
        let fade = 1.0 / (FADE * self.rate);
        for part in samples.chunks_mut(STEP * self.channels.len()) {
            if self.door != door {
                let step = STEP as f32 / (GLIDE * self.rate);
                self.set_door(self.door + (door - self.door).clamp(-step, step));
            }
            for frame in part.chunks_mut(self.channels.len()) {
                self.volume += (volume - self.volume).clamp(-fade, fade);
                for (sample, channel) in frame.iter_mut().zip(&mut self.channels) {
                    // Anything else is broken, and would stay in the memory.
                    let heard = if sample.is_finite() { sample.clamp(-4.0, 4.0) } else { 0.0 };
                    let [first, second] = &mut channel.memories;
                    let filtered = self.filters[1].run(second, self.filters[0].run(first, heard));
                    let length = channel.past.len();
                    channel.past[self.at] = filtered;
                    let echo: f32 = channel
                        .echoes
                        .iter()
                        .map(|(delay, strength)| channel.past[(self.at + length - delay) % length] * strength)
                        .sum();
                    *sample = (filtered + echo * self.door) * self.gain * self.volume;
                }
                self.at = (self.at + 1) % self.channels.first().map_or(1, |channel| channel.past.len());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn dial(is_audible: bool, is_muffled: bool) -> Dial {
        Dial { is_audible: is_audible.into(), is_muffled: is_muffled.into() }
    }

    fn tone(pitch: f32, seconds: f32) -> Vec<f32> {
        let count = (RATE as f32 * seconds) as usize;
        (0..count).flat_map(|i| [(2.0 * PI * pitch * i as f32 / RATE as f32).sin() * 0.5; 2]).collect()
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// By how many decibels a tone changes, once nothing moves any more.
    fn change(pitch: f32, is_muffled: bool) -> f32 {
        let before = tone(pitch, 1.0);
        let mut after = before.clone();
        Muffler::new(RATE, 2).process(&mut after, &dial(true, is_muffled));
        let half = before.len() / 2;
        20.0 * (loudness(&after[half..]) / loudness(&before[half..])).log10()
    }

    #[test]
    fn an_open_door_changes_nothing() {
        for pitch in [100.0, 1_000.0, 5_000.0] {
            assert!(change(pitch, false).abs() < 0.5, "{pitch}: {}", change(pitch, false));
        }
    }

    #[test]
    fn a_closed_door_keeps_the_low_tones_only() {
        assert!((change(200.0, true) - QUIETER).abs() < 3.5, "{}", change(200.0, true));
        assert!(change(2_400.0, true) < -45.0, "{}", change(2_400.0, true));
        assert!(change(6_000.0, true) < -70.0, "{}", change(6_000.0, true));
    }

    #[test]
    fn nothing_clicks() {
        let mut muffler = Muffler::new(RATE, 2);
        let mut last = 0.0;
        // Comes, goes behind the door, comes back and goes away.
        for dial in [dial(true, false), dial(true, true), dial(true, false), dial(false, false)] {
            let mut samples = tone(220.0, 0.5);
            muffler.process(&mut samples, &dial);
            for frame in samples.chunks(2) {
                // The tone itself moves by 0.0145 at most.
                assert!((frame[0] - last).abs() < 0.03, "{last} and then {}", frame[0]);
                last = frame[0];
            }
        }
        assert_eq!(last, 0.0);
    }

    #[test]
    fn broken_sound_does_no_harm() {
        for (rate, channels) in [(RATE, 2), (44_100, 1), (8_000, 6)] {
            let mut muffler = Muffler::new(rate, channels);
            let mut samples = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, 1e-40, 0.0];
            muffler.process(&mut samples, &dial(true, true));
            let mut silence = vec![0.0; rate as usize * channels];
            muffler.process(&mut silence, &dial(true, true));
            assert!(samples.iter().chain(&silence).all(|s| s.is_finite()));
            assert!(silence[silence.len() / 2..].iter().all(|s| s.abs() < 1e-3));
        }
    }
}
