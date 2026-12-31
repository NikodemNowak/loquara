//! Records and recognizes on a thread of its own, so that the windows never wait.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use loquara_core::recognizer::{Recognizer, Transcript};
use loquara_core::stream::{Stream, Update};

use crate::audio::Downsampler;
#[cfg(not(feature = "rehearsal"))]
use crate::audio::Microphone;
#[cfg(feature = "rehearsal")]
use crate::rehearsal::Microphone;

/// Loading the model again takes a moment that nobody notices, as it happens while they speak.
const UNLOAD_AFTER: Duration = Duration::from_secs(120);

pub enum Command {
    /// Every dictation has a number, which also comes with its events.
    Start(u32, Vec<String>, Option<String>),
    Finish(u32),
    /// Stops listening. `Finish` still gives the text, `Discard` or the next `Start` drops the sound.
    Hold(u32),
    Discard(u32),
    /// Sound from the microphone with this number.
    Sound(u32, Vec<f32>),
    Lost(u32, String),
}

pub enum Event {
    Heard(Update),
    /// The microphone is gone. What was said until then waits for `Command::Finish`.
    Lost,
    /// The text and the seconds it took to say.
    Finished(Transcript, u32),
    NoMicrophone(String),
    Failed(String),
}

struct Session {
    /// None when the dictation is held.
    microphone: Option<Microphone>,
    downsampler: Downsampler,
    stream: Stream,
    since: Instant,
    /// How long a held one took.
    seconds: Option<u32>,
}

struct Worker {
    recognizer: Arc<Mutex<Recognizer>>,
    commands: Sender<Command>,
    on_event: Box<dyn Fn(u32, Event) + Send>,
    session: Option<Session>,
    /// Of the newest dictation. Whatever belongs to an older one is ignored.
    number: u32,
}

/// Starts the thread. It ends with the program.
pub fn spawn(models: PathBuf, on_event: impl Fn(u32, Event) + Send + 'static) -> Sender<Command> {
    let (commands, queue) = channel();
    let mut worker = Worker {
        recognizer: Arc::new(Mutex::new(Recognizer::new(models, 0))),
        commands: commands.clone(),
        on_event: Box::new(on_event),
        session: None,
        number: 0,
    };
    thread::Builder::new()
        .name("dictation".to_owned())
        .spawn(move || worker.run(&queue))
        .expect("no thread for dictation");
    commands
}

impl Worker {
    fn run(&mut self, queue: &Receiver<Command>) {
        let mut is_loaded = false;
        loop {
            let command = if is_loaded && self.session.is_none() {
                match queue.recv_timeout(UNLOAD_AFTER) {
                    Err(RecvTimeoutError::Timeout) => {
                        self.recognizer.lock().unwrap_or_else(PoisonError::into_inner).unload();
                        is_loaded = false;
                        continue;
                    }
                    other => other.ok(),
                }
            } else {
                queue.recv().ok()
            };
            let Some(command) = command else { return };
            match command {
                Command::Start(number, languages, microphone) => {
                    is_loaded = true;
                    self.session = None;
                    self.number = number;
                    match self.start(&languages, microphone.as_deref()) {
                        Ok(session) => self.session = Some(session),
                        Err(event) => self.tell(event),
                    }
                }
                Command::Sound(number, samples) if number == self.number => self.push(&samples),
                Command::Finish(number) if number == self.number => self.finish(queue),
                Command::Hold(number) if number == self.number => {
                    if let Some(session) = &mut self.session {
                        session.microphone = None;
                        session.seconds = Some(session.since.elapsed().as_secs() as u32);
                    }
                }
                Command::Discard(number) if number == self.number => self.session = None,
                Command::Lost(number, reason) if number == self.number => {
                    eprintln!("microphone lost: {reason}");
                    self.tell(Event::Lost);
                }
                Command::Sound(..)
                | Command::Finish(_)
                | Command::Hold(_)
                | Command::Discard(_)
                | Command::Lost(..) => {}
            }
        }
    }

    fn tell(&self, event: Event) {
        (self.on_event)(self.number, event);
    }

    fn start(&mut self, languages: &[String], microphone: Option<&str>) -> Result<Session, Event> {
        let number = self.number;
        let (sound, lost) = (self.commands.clone(), self.commands.clone());
        // First, so that no word is missed. The sound waits in the queue.
        let microphone = Microphone::open(
            microphone,
            move |samples| _ = sound.send(Command::Sound(number, samples)),
            move |reason| _ = lost.send(Command::Lost(number, reason)),
        )
        .map_err(Event::NoMicrophone)?;
        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
        Ok(Session {
            downsampler: Downsampler::new(microphone.rate).map_err(Event::NoMicrophone)?,
            microphone: Some(microphone),
            stream: Stream::start(self.recognizer.clone(), &languages, &[]).map_err(Event::Failed)?,
            since: Instant::now(),
            seconds: None,
        })
    }

    fn push(&mut self, samples: &[f32]) {
        let Some(session) = &mut self.session else { return };
        let samples = session.downsampler.push(samples);
        match session.stream.push(&samples) {
            Ok(update) => self.tell(Event::Heard(update)),
            Err(reason) => {
                self.session = None;
                self.tell(Event::Failed(reason));
            }
        }
    }

    fn finish(&mut self, queue: &Receiver<Command>) {
        let Some(session) = self.session.take() else {
            // It failed while nobody waited for it. Otherwise this comes too late to be noticed.
            return self.tell(Event::Failed("nothing is left of the dictation".to_owned()));
        };
        let Session { microphone, mut downsampler, mut stream, since, seconds } = session;
        drop(microphone);
        let mut rest = Vec::new();
        for command in queue.try_iter() {
            if let Command::Sound(number, samples) = command
                && number == self.number
            {
                rest.extend(downsampler.push(&samples));
            }
        }
        rest.extend(downsampler.finish());
        let seconds = seconds.unwrap_or_else(|| since.elapsed().as_secs() as u32);
        let result = stream.push(&rest).and_then(|_| stream.finish());
        self.tell(match result {
            Ok(transcript) => Event::Finished(transcript, seconds),
            Err(reason) => Event::Failed(reason),
        });
    }
}
