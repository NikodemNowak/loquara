//! A voice as a line of light, the same as on the phone. Drawn without the GPU.
#![expect(clippy::indexing_slicing, reason = "every index comes from the size of the picture or the list")]

use std::collections::VecDeque;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

const BANDS: usize = 20;
const LEVELS: usize = 40;
/// The line never lies completely still.
const QUIETEST: f32 = 0.05;

/// Turns loudness that comes in steps into something with weight: quick to rise, slow to fall.
#[derive(Default)]
pub struct Wave {
    now: f32,
    /// From 0 (nothing) to 1 (the whole line).
    open: f32,
    value: f32,
    smooth: f32,
    /// When and how loud, oldest first.
    history: VecDeque<(f32, f32)>,
    /// Red, green and blue of one column, apart so that the processor can add up several pixels at once.
    light: [Vec<f32>; 3],
}

impl Wave {
    /// `level`: loudness from 0 to 1. False when the line has gone.
    pub fn advance(&mut self, passed: f32, level: f32, is_on: bool) -> bool {
        let passed = passed.clamp(0.0, 0.1);
        self.now += passed;
        self.open = (self.open + if is_on { passed / 0.4 } else { -passed / 0.35 }).clamp(0.0, 1.0);
        // Leaves out the noise of a quiet room.
        let target = if is_on { ((level - 0.1) * 1.6).clamp(0.0, 1.1) } else { 0.0 };
        let share = |speed: f32| 1.0 - (-speed * passed).exp();
        self.value += (target - self.value) * share(if target > self.value { 14.0 } else { 4.3 });
        self.smooth += (self.value - self.smooth) * share(24.0);
        self.history.push_back((self.now, self.smooth.max(QUIETEST)));
        while self.history.front().is_some_and(|(at, _)| *at < self.now - 1.2) {
            self.history.pop_front();
        }
        self.open > 0.0
    }

    /// `width` and `height` in pixels, `scale` pixels per point. `inset`: points at both ends that stay free.
    pub fn draw(&mut self, width: u32, height: u32, scale: f32, inset: f32, is_dark: bool) -> Image {
        let mut picture = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let (columns, rows) = (width as usize, height as usize);
        let pixels = picture.make_mut_slice();
        self.light.iter_mut().for_each(|part| part.resize(rows, 0.0));
        let levels = self.recent();
        let open = ease(self.open);
        let (points, middle) = (width as f32 / scale, height as f32 / scale / 2.0);
        let unit = (points * 0.405).min(180.0);
        let line = 1.7 * (0.4 + 0.6 * open);
        let swing = (middle - 4.0) / 1.34 * open;
        let half = points / 2.0;
        let shown = if open < 1.0 { half * (open * 1.6).min(1.0) } else { f32::INFINITY };
        let colours: [_; BANDS] = std::array::from_fn(|band| tint(share(band)));

        let [reds, greens, blues] = &mut self.light;
        let mut before = [0.0; BANDS];
        for column in 0..=columns {
            let d = (column as f32 / scale - points * 0.46) / unit;
            let split = smooth((d + 0.55) / 1.05);
            let swing = swing * (-(d.abs() / 0.95).powf(2.4)).exp() * loudness(&levels, 0.32 + d * 0.3);
            let (slow, fast) = (d * 6.6 - self.now * 5.2, d * 11.3 - self.now * 7.1 + 1.3);
            let x = (column as f32 - 0.5) / scale;
            let ends = smooth((x - inset) / 34.0) * smooth((points - x - inset) / 34.0);
            let visible = ends * smooth((shown - (x - half).abs()) / 60.0) * (open * 3.0).min(1.0);
            let (mut neighbour, mut highest, mut lowest) = (None, rows, 0);
            for (band, before) in before.iter_mut().enumerate() {
                let turn = (share(band) - 0.5) * split;
                let wave = (slow + turn * (d * 2.772 + 1.5)).sin() + 0.34 * (fast + turn * (d * 3.39 + 1.0)).sin();
                let y = middle - swing * wave;
                let steep = (y - *before) * scale;
                *before = y;
                if column == 0 || visible == 0.0 {
                    continue;
                }
                let upright = 1.0 / (1.0 + steep * steep).sqrt();
                // Wide enough to meet the neighbour, or the colours would show as separate threads.
                let apart = neighbour.replace(y).map_or(0.0, |other: f32| (y - other).abs() * upright * 1.3);
                let soft = apart.max(0.5 / scale);
                let reach = (line + soft) / upright;
                let bottom = (((y + reach) * scale).ceil() as usize).min(rows);
                // A loud voice gets a little out of the picture.
                let top = (((y - reach) * scale).max(0.0) as usize).min(bottom);
                (highest, lowest) = (highest.min(top), lowest.max(bottom));
                let [red, green, blue] = colours[band];
                let lights = reds[top..bottom].iter_mut().zip(&mut greens[top..bottom]).zip(&mut blues[top..bottom]);
                for (row, ((reds, greens), blues)) in (top as i32..).zip(lights) {
                    let away = ((row as f32 + 0.5) / scale - y).abs() * upright;
                    let body = 1.0 - smooth((away - line + soft) / (2.0 * soft));
                    *reds += red * body;
                    *greens += green * body;
                    *blues += blue * body;
                }
            }
            for row in highest..lowest {
                let [red, green, blue] =
                    [&mut *reds, &mut *greens, &mut *blues].map(|part| std::mem::take(&mut part[row]).min(1.0));
                let alpha = red.max(green).max(blue);
                // Light shines on a dark page. A light page loses the same light instead, so white turns black.
                let shine = |part: f32| if is_dark { part } else { alpha - part };
                let byte = |part: f32| (part * visible * 255.0) as u8;
                pixels[row * columns + column - 1] =
                    Rgba8Pixel::new(byte(shine(red)), byte(shine(green)), byte(shine(blue)), byte(alpha));
            }
        }
        Image::from_rgba8_premultiplied(picture)
    }

    /// The line of somebody who speaks.
    pub fn sample(width: u32, height: u32, scale: f32, is_dark: bool) -> Image {
        let mut wave = Self::default();
        for step in 0..90 {
            wave.advance(1.0 / 60.0, 0.55 + 0.25 * (step as f32 * 0.13).sin(), true);
        }
        wave.draw(width, height, scale, 0.0, is_dark)
    }

    /// The last second, newest first.
    fn recent(&self) -> [f32; LEVELS] {
        let mut index = self.history.len().saturating_sub(1);
        std::array::from_fn(|step| {
            let wanted = self.now - step as f32 / (LEVELS - 1) as f32;
            while index > 0 && self.history[index].0 > wanted {
                index -= 1;
            }
            match self.history.get(index) {
                Some((at, level)) if *at <= wanted => *level,
                _ => QUIETEST,
            }
        })
    }
}

/// Where a band lies between the warm and the cool side.
fn share(band: usize) -> f32 {
    (band as f32 + 0.5) / BANDS as f32
}

/// Colour at `part` from 0 (warm) to 1 (cool). All bands add up to twice white, which keeps the line solid
/// where they begin to part.
fn tint(part: f32) -> [f32; 3] {
    const WARM: [f32; 3] = [1.0, 0.36, 0.12];
    const MIDDLE: [f32; 3] = [1.0, 0.93, 0.88];
    const COOL: [f32; 3] = [0.16, 0.46, 1.0];
    const WHOLE: [f32; 3] = [0.79, 0.67, 0.72];
    let (from, to, share) = if part < 0.5 { (WARM, MIDDLE, part * 2.0) } else { (MIDDLE, COOL, part * 2.0 - 1.0) };
    std::array::from_fn(|i| (from[i] + (to[i] - from[i]) * share) / WHOLE[i] * 2.0 / BANDS as f32)
}

/// Loudness `position` seconds ago.
fn loudness(levels: &[f32; LEVELS], position: f32) -> f32 {
    let place = position.clamp(0.0, 1.0) * (LEVELS - 1) as f32;
    let index = place as usize;
    let (level, next) = (levels[index], levels[(index + 1).min(LEVELS - 1)]);
    level + (next - level) * (place - index as f32)
}

fn smooth(value: f32) -> f32 {
    let part = value.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

fn ease(part: f32) -> f32 {
    if part < 0.5 { 4.0 * part.powi(3) } else { 1.0 - (2.0 - 2.0 * part).powi(3) / 2.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loudest_voice_can_be_drawn() {
        let mut wave = Wave::default();
        for step in 0..600 {
            wave.advance(1.0 / 60.0, 1.0, true);
            // Of the window, of the small overlay, and of one that is only coming to be.
            let (width, height) = [(700, 170), (148, 40), (1, 1), (0, 0)][step % 4];
            wave.draw(width, height, 1.0, 0.0, true);
        }
    }
}
