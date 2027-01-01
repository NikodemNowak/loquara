//! Records and recognizes on a thread of its own, so that the windows never wait.

use std::io;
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
use crate::store::{Draft, Store};

/// For the end of the last word, at most.
const LAST_WORD: Duration = Duration::from_millis(300);
/// Loading the model again takes a moment that nobody notices, as it happens while they speak.
const UNLOAD_AFTER: Duration = Duration::from_secs(120);

pub enum Command {
    /// Every dictation has a number, which also comes with its events.
    Start(u32, Vec<String>, Option<String>),
    Finish(u32),
    Discard(u32),
    /// Stops listening, but keeps the sound until `Restore`, `Forget` or the next `Hold`.
    Hold(u32),
    /// Gives the text of the one that is held, which has this number from now on.
    Restore(u32),
    Forget,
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
    /// The reason, what had been said until then and for how many seconds.
    Failed(String, String, u32),
}

struct Session {
    /// None when the dictation was held.
    microphone: Option<Microphone>,
    downsampler: Downsampler,
    stream: Stream,
    since: Instant,
    /// How long a held one took.
    seconds: Option<u32>,
    words: String,
    /// Those that may still change.
    tentative: String,
    draft: Draft,
    pause: Pause,
}

/// How long nobody has said anything.
struct Pause {
    /// The quietest it got, as a level from 0 to 1. It rises again slowly.
    floor: f32,
    samples: usize,
}

impl Pause {
    /// So much louder than the quietest is a voice; 8 dB.
    const VOICE: f32 = 0.16;
    /// How much the floor rises with every sample; 5 dB in a second.
    const RISE: f32 = 0.1 / 16_000.0;
    /// Longer than between the sounds of a word.
    const ENOUGH: usize = 16_000 / 10;

    fn hear(&mut self, level: f32, samples: usize) {
        self.floor = level.min(self.floor + Self::RISE * samples as f32);
        self.samples = if level < self.floor + Self::VOICE { self.samples + samples } else { 0 };
    }

    fn is_long(&self) -> bool {
        self.samples >= Self::ENOUGH
    }
}

impl Session {
    fn push(&mut self, samples: &[f32]) -> Result<Update, String> {
        #[cfg(feature = "rehearsal")]
        crate::rehearsal::fail(self.since)?;
        let samples = self.downsampler.push(samples);
        let update = self.stream.push(&samples)?;
        self.pause.hear(update.level, samples.len());
        for phrase in &update.phrases {
            self.words = join(&self.words, phrase);
        }
        self.tentative.clone_from(&update.tentative);
        Ok(update)
    }

    fn said(&self) -> String {
        join(&self.words, &self.tentative)
    }

    fn seconds(&self) -> u32 {
        self.seconds.unwrap_or_else(|| self.since.elapsed().as_secs() as u32)
    }
}

pub fn join(words: &str, more: &str) -> String {
    [words, more].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

struct Worker {
    recognizer: Arc<Mutex<Recognizer>>,
    commands: Sender<Command>,
    on_event: Box<dyn Fn(u32, Event) + Send>,
    session: Option<Session>,
    held: Option<Session>,
    store: Store,
    /// Of the newest dictation. Whatever belongs to an older one is ignored.
    number: u32,
}

/// Starts the thread. It ends with the program.
pub fn spawn(store: Store, on_event: impl Fn(u32, Event) + Send + 'static) -> io::Result<Sender<Command>> {
    let (commands, queue) = channel();
    let mut worker = Worker {
        recognizer: Arc::new(Mutex::new(Recognizer::new(store.models(), 0))),
        commands: commands.clone(),
        on_event: Box::new(on_event),
        session: None,
        held: None,
        store,
        number: 0,
    };
    thread::Builder::new().name("dictation".to_owned()).spawn(move || {
        #[cfg(target_os = "macos")]
        choose_kernel(&worker.store);
        worker.run(&queue);
    })?;
    Ok(commands)
}

/// New Macs have a unit that multiplies matrices. A check of a few milliseconds finds out whether it is right and faster.
#[cfg(target_os = "macos")]
fn choose_kernel(store: &Store) {
    if let Some(folder) = store.models().parent() {
        eprintln!("{}", loquara_core::kernel::choose(folder, env!("CARGO_PKG_VERSION")));
    }
}

impl Worker {
    fn run(&mut self, queue: &Receiver<Command>) {
        let mut is_loaded = false;
        loop {
            let command = if is_loaded && self.session.is_none() && self.held.is_none() {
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
                Command::Discard(number) if number == self.number => _ = self.stop(),
                Command::Hold(number) if number == self.number => {
                    self.held = self.stop().map(|session| Session {
                        microphone: None,
                        seconds: Some(session.seconds()),
                        ..session
                    });
                }
                Command::Restore(number) => {
                    self.number = number;
                    self.session = self.held.take();
                    self.finish(queue);
                }
                Command::Forget => self.held = None,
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

    /// Whoever discards something does not want to find it on the disk, also when it had just failed.
    fn stop(&mut self) -> Option<Session> {
        self.store.draft().remove();
        self.session.take()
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
            stream: Stream::start(self.recognizer.clone(), &languages, &[])
                .map_err(|reason| Event::Failed(reason, String::new(), 0))?,
            since: Instant::now(),
            seconds: None,
            words: String::new(),
            tentative: String::new(),
            draft: self.store.draft(),
            pause: Pause { floor: 1.0, samples: 0 },
        })
    }

    fn push(&mut self, samples: &[f32]) {
        let Some(session) = &mut self.session else { return };
        match session.push(samples) {
            Ok(update) => {
                let (said, seconds) = (session.said(), session.seconds());
                session.draft.update(said, seconds);
                self.tell(Event::Heard(update));
            }
            Err(reason) => {
                let event = Event::Failed(reason, session.said(), session.seconds());
                self.session = None;
                self.tell(event);
            }
        }
    }

    /// Whoever finishes may still be saying the last word. Costs nothing when they are not.
    fn hear_the_end(&self, session: &mut Session, queue: &Receiver<Command>) -> Result<(), String> {
        let until = Instant::now() + LAST_WORD;
        while !session.pause.is_long() {
            match queue.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Command::Sound(number, samples)) if number == self.number => _ = session.push(&samples)?,
                Ok(Command::Lost(..)) | Err(_) => break,
                Ok(_) => {}
            }
        }
        Ok(())
    }

    fn finish(&mut self, queue: &Receiver<Command>) {
        let Some(mut session) = self.session.take() else {
            // It failed while nobody waited for it. Otherwise this comes too late to be noticed.
            return self.tell(Event::Failed("nothing is left of the dictation".to_owned(), String::new(), 0));
        };
        let heard = if session.microphone.is_some() { self.hear_the_end(&mut session, queue) } else { Ok(()) };
        let (said, seconds) = (session.said(), session.seconds());
        let Session { microphone, mut downsampler, mut stream, .. } = session;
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
        let result = heard.and_then(|()| stream.push(&rest)).and_then(|_| stream.finish());
        self.tell(match result {
            Ok(transcript) => Event::Finished(transcript, seconds),
            Err(reason) => Event::Failed(reason, said, seconds),
        });
    }
}
