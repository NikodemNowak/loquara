//! The microphone, as 16 kHz mono.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use rubato::{FftFixedInOut, Resampler};

const RATE: u32 = 16_000;
/// How many samples the resampler takes at a time; about 10 ms.
const CHUNK: usize = 480;

/// Records until it is dropped.
pub struct Microphone {
    _stream: cpal::Stream,
    pub rate: u32,
}

impl Microphone {
    /// `on_sound` gets mono samples at `rate`, `on_lost` is called when the microphone goes away.
    /// Without the `chosen` one the microphone of the system does the job.
    pub fn open(
        chosen: Option<&str>,
        on_sound: impl FnMut(Vec<f32>) + Send + 'static,
        on_lost: impl FnMut(String) + Send + 'static,
    ) -> Result<Self, String> {
        let host = cpal::default_host();
        let chosen = chosen.and_then(|id| host.device_by_id(&id.parse().ok()?));
        let device = chosen.or_else(|| host.default_input_device()).ok_or("no microphone")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        let rate = config.sample_rate;
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, config, on_sound, on_lost),
            SampleFormat::I16 => build::<i16>(&device, config, on_sound, on_lost),
            SampleFormat::U16 => build::<u16>(&device, config, on_sound, on_lost),
            SampleFormat::I24 => build::<cpal::I24>(&device, config, on_sound, on_lost),
            SampleFormat::I32 => build::<i32>(&device, config, on_sound, on_lost),
            other => return Err(format!("unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, rate })
    }
}

/// Identifiers and names of all of them.
pub fn microphones() -> Vec<(String, String)> {
    let devices = cpal::default_host().input_devices().into_iter().flatten();
    let mut found: Vec<_> = devices
        .filter_map(|device| Some((device.id().ok()?.to_string(), device.description().ok()?.name().to_owned())))
        .collect();
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut on_sound: impl FnMut(Vec<f32>) + Send + 'static,
    mut on_lost: impl FnMut(String) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                on_sound(
                    data.chunks(channels)
                        .map(|frame| frame.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / channels as f32)
                        .collect(),
                );
            },
            move |error: cpal::Error| match error.kind() {
                cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied => {}
                _ => on_lost(error.to_string()),
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Brings any rate down to 16 kHz.
pub struct Downsampler {
    /// None when there is nothing to do.
    resampler: Option<FftFixedInOut<f32>>,
    waiting: Vec<f32>,
}

impl Downsampler {
    pub fn new(rate: u32) -> Result<Self, String> {
        let resampler = (rate != RATE)
            .then(|| FftFixedInOut::new(rate as usize, RATE as usize, CHUNK, 1))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(Self { resampler, waiting: Vec::new() })
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        let Some(resampler) = &mut self.resampler else {
            return samples.to_vec();
        };
        self.waiting.extend_from_slice(samples);
        let mut out = Vec::new();
        loop {
            let needed = resampler.input_frames_next();
            let Some(part) = self.waiting.get(..needed) else { return out };
            if let Ok(done) = resampler.process(&[part], None) {
                out.extend(done.iter().flatten());
            }
            self.waiting.drain(..needed);
        }
    }

    /// What the resampler still holds back.
    pub fn finish(mut self) -> Vec<f32> {
        if self.resampler.is_none() {
            return Vec::new();
        }
        // It takes almost two chunks at some rates, and gives everything half a chunk later.
        let silence = vec![0.0; 3 * CHUNK];
        self.push(&silence)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use proptest::prelude::*;

    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

        /// Whatever the microphone, and in whatever pieces the sound comes.
        #[test]
        fn no_end_of_a_word_is_lost(
            rate in prop::sample::select(vec![8_000u32, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 192_000]),
            length in 0usize..40_000,
            piece in 1usize..5_000,
        ) {
            let mut down = Downsampler::new(rate).unwrap();
            let sound = vec![0.5; length];
            let mut out: Vec<f32> = sound.chunks(piece).flat_map(|part| down.push(part)).collect();
            out.extend(down.finish());
            prop_assert!(out.iter().all(|sample| sample.is_finite()));
            let loud = out.iter().rposition(|&sample| sample > 0.25).map_or(0, |last| last + 1);
            let wanted = length as u64 * u64::from(RATE) / u64::from(rate);
            prop_assert!(loud as u64 + 16 >= wanted, "{loud} of {wanted}");
        }
    }

    #[test]
    fn microphones_are_found_again() {
        let host = cpal::default_host();
        for (id, name) in microphones() {
            assert!(host.device_by_id(&id.parse().unwrap()).is_some(), "{name}");
        }
    }

    #[test]
    fn nothing_is_lost_at_the_end() {
        for rate in [8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 88_200, 96_000, 192_000] {
            for count in (0..2_000).step_by(50) {
                let mut down = Downsampler::new(rate).unwrap();
                let mut out = down.push(&vec![0.0; count]);
                out.extend(down.push(&[1.0; 64]));
                out.extend(down.finish());
                // What goes in comes out, apart from the ripples of the filter.
                let sum = out.iter().sum::<f32>() * rate as f32 / RATE as f32;
                assert!((sum - 64.0).abs() < 1.0, "{rate}, {count}: {sum}");
            }
        }
    }

    #[test]
    fn keeps_length_and_pitch() {
        for rate in [44_100u32, 48_000, 16_000] {
            let tone: Vec<f32> =
                (0..rate).map(|i| (f64::from(i) * 440.0 * TAU / f64::from(rate)).sin() as f32).collect();
            let mut down = Downsampler::new(rate).unwrap();
            let mut out: Vec<f32> = tone.chunks(441).flat_map(|part| down.push(part)).collect();
            out.extend(down.finish());
            assert!((16_000..17_000).contains(&out.len()), "{rate}: {}", out.len());
            // The silence around it is never quite silent.
            let rises = out[2000..14_000].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((329..=331).contains(&rises), "{rate}: {rises}");
        }
    }
}
