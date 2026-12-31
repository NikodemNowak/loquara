//! Listens to a microphone only to show that it works. Nothing of it is recognized or kept.

use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use loquara_core::audio::{Advice, Conditioner};

use crate::audio::Downsampler;
#[cfg(not(feature = "rehearsal"))]
use crate::audio::Microphone;
#[cfg(feature = "rehearsal")]
use crate::rehearsal::Microphone;
use crate::steps::Ear;

/// Between two pieces of news.
const PACE: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum News {
    /// How loud it is, from 0 to 1.
    Level { level: f32, has_heard: bool, is_silent: bool },
    /// It does not work, or not any more.
    Broken,
}

enum Message {
    Sound(Vec<f32>),
    Lost(String),
    Stop,
}

/// Listens until it is dropped.
pub struct Preview {
    messages: Sender<Message>,
}

impl Preview {
    /// Returns at once.
    pub fn open(chosen: Option<String>, on_news: impl Fn(News) + Send + 'static) -> Self {
        let (messages, queue) = channel();
        let (sound, lost) = (messages.clone(), messages.clone());
        thread::spawn(move || {
            let opened = Microphone::open(
                chosen.as_deref(),
                move |samples| _ = sound.send(Message::Sound(samples)),
                move |reason| _ = lost.send(Message::Lost(reason)),
            )
            .and_then(|microphone| Ok((Downsampler::new(microphone.rate)?, microphone)));
            let (mut downsampler, _microphone) = match opened {
                Ok(opened) => opened,
                Err(reason) => {
                    eprintln!("the microphone cannot be tried: {reason}");
                    return on_news(News::Broken);
                }
            };
            let (mut conditioner, mut ear, mut told) = (Conditioner::default(), Ear::default(), Instant::now());
            for message in queue {
                match message {
                    Message::Sound(samples) => _ = conditioner.push(&downsampler.push(&samples)),
                    Message::Lost(reason) => {
                        eprintln!("the microphone is gone: {reason}");
                        return on_news(News::Broken);
                    }
                    Message::Stop => return,
                }
                let passed = told.elapsed();
                if passed >= PACE {
                    told = Instant::now();
                    let level = conditioner.take_level();
                    let is_silent = conditioner.advice() == Some(Advice::Silent);
                    on_news(News::Level { level, has_heard: ear.hear(level, passed), is_silent });
                }
            }
        });
        Self { messages }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        _ = self.messages.send(Message::Stop);
    }
}
