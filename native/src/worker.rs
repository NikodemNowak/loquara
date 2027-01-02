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
/// The sound of a longer dictation is not kept to be read again: 5 minutes, 19 MB.
const WORTH_KEEPING: usize = 5 * 60 * 16_000;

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
    /// Gives the text of the sound after `Event::Foreign` in other languages.
    ReadAgain(u32, Vec<String>),
    ForgetSound,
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
    /// After `Finished`: somebody spoke this language, which was none of theirs, for so many seconds. The sound is kept
    /// until `Command::ReadAgain` or `Command::ForgetSound`.
    Foreign(&'static str, u32),
    ReadAgain(Result<Transcript, String>),
    NoMicrophone(String),
    /// The reason, what had been said until then and for how many seconds.
    Failed(String, String, u32),
}

struct Session {
    /// None when the dictation was held.
    microphone: Option<Microphone>,
    downsampler: Downsampler,
    stream: Stream,
    languages: Vec<String>,
    /// None when it became too long.
    sound: Option<Vec<f32>>,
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
        keep(&mut self.sound, &samples);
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

fn keep(sound: &mut Option<Vec<f32>>, samples: &[f32]) {
    if let Some(kept) = sound {
        kept.extend_from_slice(samples);
        if kept.len() > WORTH_KEEPING {
            *sound = None;
        }
    }
}

pub fn join(words: &str, more: &str) -> String {
    [words, more].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

struct Worker {
    recognizer: Arc<Mutex<Recognizer>>,
    commands: Sender<Command>,
    on_event: Arc<dyn Fn(u32, Event) + Send + Sync>,
    session: Option<Session>,
    held: Option<Session>,
    /// Waits for an answer whether to read it in another language.
    foreign: Option<Vec<f32>>,
    store: Store,
    /// Of the newest dictation. Whatever belongs to an older one is ignored.
    number: u32,
}

/// Starts the thread. It ends with the program.
pub fn spawn(store: Store, on_event: impl Fn(u32, Event) + Send + Sync + 'static) -> io::Result<Sender<Command>> {
    let (commands, queue) = channel();
    let mut worker = Worker {
        recognizer: Arc::new(Mutex::new(Recognizer::new(store.models(), 0))),
        commands: commands.clone(),
        on_event: Arc::new(on_event),
        session: None,
        held: None,
        foreign: None,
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
                Command::ReadAgain(number, languages) => {
                    is_loaded = true;
                    self.read_again(number, languages);
                }
                Command::ForgetSound => self.foreign = None,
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
        let codes: Vec<&str> = languages.iter().map(String::as_str).collect();
        Ok(Session {
            downsampler: Downsampler::new(microphone.rate).map_err(Event::NoMicrophone)?,
            microphone: Some(microphone),
            stream: Stream::start(self.recognizer.clone(), &codes, &[])
                .map_err(|reason| Event::Failed(reason, String::new(), 0))?,
            languages: languages.to_vec(),
            sound: Some(Vec::new()),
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
        let Session { microphone, mut downsampler, mut stream, languages, mut sound, .. } = session;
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
        keep(&mut sound, &rest);
        let result = heard.and_then(|()| stream.push(&rest)).and_then(|_| stream.finish());
        match result {
            Ok(transcript) => self.tell(Event::Finished(transcript, seconds)),
            Err(reason) => return self.tell(Event::Failed(reason, said, seconds)),
        }
        // Nobody waits for this.
        if self.foreign.is_none()
            && let Some(sound) = sound
            && let Some(language) = self.foreign_language(&sound, &languages)
        {
            self.foreign = Some(sound);
            self.tell(Event::Foreign(language, seconds));
        }
    }

    fn foreign_language(&self, sound: &[f32], languages: &[String]) -> Option<&'static str> {
        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
        let mut recognizer = self.recognizer.lock().unwrap_or_else(PoisonError::into_inner);
        let found = recognizer.foreign_language(sound, &languages);
        found.unwrap_or_else(|reason| {
            eprintln!("the language was not checked: {reason}");
            None
        })
    }

    /// On a thread, so that the next dictation can begin meanwhile.
    fn read_again(&mut self, number: u32, languages: Vec<String>) {
        let Some(sound) = self.foreign.take() else {
            return (self.on_event)(number, Event::ReadAgain(Err("the sound is gone".to_owned())));
        };
        let (recognizer, on_event) = (self.recognizer.clone(), self.on_event.clone());
        thread::spawn(move || {
            let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
            let text = Stream::start(recognizer, &languages, &[]).and_then(|mut stream| {
                stream.push(&sound)?;
                stream.finish()
            });
            on_event(number, Event::ReadAgain(text));
        });
    }
}

#[cfg(all(test, feature = "rehearsal"))]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    use loquara_core::catalogue::packs_for;
    use loquara_core::store as packs;

    use super::{Command, Event, Store, join, spawn};
    use crate::rehearsal;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(name: &str) -> Result<TempDir, String> {
        let dir = std::env::temp_dir().join(format!("loquara-native-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(TempDir(dir))
    }

    fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
        fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let target = dst.join(entry.file_name());
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                copy_tree(&entry.path(), &target)?;
            } else {
                fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn write_joined_wav(out: &Path, pause_secs: f32, inputs: &[PathBuf]) -> Result<Duration, String> {
        let rate = 16_000usize;
        let pause_bytes = ((pause_secs * rate as f32).round() as usize) * 2;
        let mut pcm = Vec::new();
        for (index, path) in inputs.iter().enumerate() {
            if index > 0 {
                pcm.resize(pcm.len() + pause_bytes, 0);
            }
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            pcm.extend_from_slice(bytes.get(44..).ok_or_else(|| format!("short wav: {}", path.display()))?);
        }
        let data_len = u32::try_from(pcm.len()).map_err(|_| "wav too large".to_owned())?;
        let mut wav = Vec::with_capacity(44 + pcm.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&(rate as u32).to_le_bytes());
        wav.extend_from_slice(&(rate as u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&pcm);
        fs::write(out, wav).map_err(|e| e.to_string())?;
        Ok(Duration::from_secs_f64(pcm.len() as f64 / (rate as f64 * 2.0)))
    }

    fn run_clip(
        commands: &std::sync::mpsc::Sender<Command>,
        events: &std::sync::mpsc::Receiver<(u32, Event)>,
        number: u32,
        languages: &[&str],
        wav: &Path,
        duration: Duration,
    ) -> Result<(loquara_core::recognizer::Transcript, String), String> {
        rehearsal::set_sound(Some(wav.to_owned()));
        let langs = languages.iter().map(|&code| code.to_owned()).collect();
        commands.send(Command::Start(number, langs, None)).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + duration + Duration::from_millis(600);
        let mut live_words = String::new();
        while Instant::now() < deadline {
            let wait = deadline.saturating_duration_since(Instant::now());
            if let Ok((n, event)) = events.recv_timeout(wait)
                && n == number
            {
                match event {
                    Event::Heard(update) => {
                        for phrase in &update.phrases {
                            live_words = join(&live_words, phrase);
                        }
                    }
                    Event::NoMicrophone(reason) => return Err(format!("no microphone: {reason}")),
                    Event::Failed(reason, _, _) => return Err(format!("failed: {reason}")),
                    Event::Finished(transcript, _) => return Ok((transcript, live_words)),
                    Event::Foreign(..) | Event::ReadAgain(_) => {}
                    Event::Lost => return Err("microphone lost".to_owned()),
                }
            }
        }
        commands.send(Command::Finish(number)).map_err(|e| e.to_string())?;
        let finish_deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let wait = finish_deadline.saturating_duration_since(Instant::now());
            let (n, event) = events.recv_timeout(wait).map_err(|e| format!("timed out waiting for finish: {e}"))?;
            if n != number {
                continue;
            }
            match event {
                Event::Heard(update) => {
                    for phrase in &update.phrases {
                        live_words = join(&live_words, phrase);
                    }
                }
                Event::Finished(transcript, _) => {
                    rehearsal::set_sound(None);
                    return Ok((transcript, live_words));
                }
                Event::Failed(reason, _, _) => return Err(format!("failed: {reason}")),
                Event::NoMicrophone(reason) => return Err(format!("no microphone: {reason}")),
                Event::Foreign(..) | Event::ReadAgain(_) => {}
                Event::Lost => return Err("microphone lost".to_owned()),
            }
        }
    }

    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    #[ignore = "uses downloaded models and real-time audio playback"]
    fn switches_languages_through_worker() -> Result<(), String> {
        let dir = temp_dir("switch")?;
        let store = Store::open(dir.0.join("store")).map_err(|e| e.to_string())?;
        let models_dir = store.models();
        if let Some(existing) = std::env::var_os("LOQUARA_MODELS").map(PathBuf::from)
            && existing.is_dir()
        {
            for pack in ["shared", "pl-cs-sk", "en-es-it-pt", "ar"] {
                let src = existing.join(pack);
                if src.is_dir() {
                    copy_tree(&src, &models_dir.join(pack))?;
                }
            }
        }
        for pack in ["pl-cs-sk", "en-es-it-pt", "ar"] {
            packs::download(&models_dir, pack, |_, _| true).map_err(|e| e.to_string())?;
        }
        let pl = PathBuf::from(std::env::var("LOQUARA_AUDIO_PL").map_err(|e| e.to_string())?);
        let en = PathBuf::from(std::env::var("LOQUARA_AUDIO_EN").map_err(|e| e.to_string())?);
        let ar = PathBuf::from(std::env::var("LOQUARA_AUDIO_AR").map_err(|e| e.to_string())?);

        let (tx, rx) = channel();
        let commands = spawn(store, move |n, event| {
            _ = tx.send((n, event));
        })
        .map_err(|e| e.to_string())?;

        // pl -> en -> pl
        let wav_pl_en_pl = dir.0.join("pl-en-pl.wav");
        let dur1 = write_joined_wav(&wav_pl_en_pl, 1.0, &[pl.clone(), en.clone(), pl])?;
        let (tr1, live1) = run_clip(&commands, &rx, 1, &["pl", "en"], &wav_pl_en_pl, dur1)?;
        println!("pl->en->pl ({}): {:?}", tr1.language, tr1.text);
        assert_eq!(tr1.language, "pl");
        assert!(!tr1.text.contains("\n\n"), "unexpected blank line: {:?}", tr1.text);
        let pl_hits: Vec<usize> = tr1.text.match_indices("biura podróży").map(|(i, _)| i).collect();
        let en_hits: Vec<usize> = tr1.text.match_indices("satellite").map(|(i, _)| i).collect();
        assert_eq!(pl_hits.len(), 2, "expected two Polish sentences: {:?}", tr1.text);
        assert_eq!(en_hits.len(), 1, "expected one English sentence: {:?}", tr1.text);
        let (first_pl, second_pl) = (pl_hits.first(), pl_hits.get(1));
        let only_en = en_hits.first();
        assert!(first_pl < only_en && only_en < second_pl, "out of order: {:?}", tr1.text);
        assert!(flat(&tr1.text).starts_with(&flat(&live1)), "live={live1:?} final={:?}", tr1.text);

        // en -> ar
        let wav_en_ar = dir.0.join("en-ar.wav");
        let dur2 = write_joined_wav(&wav_en_ar, 1.0, &[en, ar])?;
        let (tr2, live2) = run_clip(&commands, &rx, 2, &["en", "ar"], &wav_en_ar, dur2)?;
        println!("en->ar ({}): {:?}", tr2.language, tr2.text);
        assert_eq!(tr2.language, "ar");
        assert!(!tr2.text.contains("\n\n"), "unexpected blank line: {:?}", tr2.text);
        let en2: Vec<usize> = tr2.text.match_indices("satellite").map(|(i, _)| i).collect();
        let ar2: Vec<usize> = tr2.text.match_indices("القطار").map(|(i, _)| i).collect();
        assert_eq!(en2.len(), 1, "expected one English sentence: {:?}", tr2.text);
        assert_eq!(ar2.len(), 1, "expected one Arabic sentence: {:?}", tr2.text);
        assert!(en2.first() < ar2.first(), "out of order: {:?}", tr2.text);
        assert!(flat(&tr2.text).starts_with(&flat(&live2)), "live={live2:?} final={:?}", tr2.text);

        Ok(())
    }

    #[test]
    #[ignore = "uses downloaded models and real-time audio playback"]
    fn reads_a_language_that_nobody_chose_again() -> Result<(), String> {
        let dir = temp_dir("foreign")?;
        let store = Store::open(dir.0.join("store")).map_err(|e| e.to_string())?;
        let models = store.models();
        let pack = |code| packs_for(code).first().map(|pack| pack.key).ok_or("no pack");
        packs::download(&models, pack("pl")?, |_, _| true).map_err(|e| e.to_string())?;
        let de = PathBuf::from(std::env::var("LOQUARA_AUDIO_DE").map_err(|e| e.to_string())?);
        let wav = dir.0.join("de.wav");
        let duration = write_joined_wav(&wav, 0.0, &[de])?;
        let (tx, rx) = channel();
        let commands = spawn(store, move |n, event| _ = tx.send((n, event))).map_err(|e| e.to_string())?;
        let (before, _) = run_clip(&commands, &rx, 1, &["pl"], &wav, duration)?;
        let asked = rx.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?;
        assert!(matches!(asked, (1, Event::Foreign("de", _))), "it does not ask");
        packs::download(&models, pack("de")?, |_, _| true).map_err(|e| e.to_string())?;
        commands.send(Command::ReadAgain(1, vec!["de".to_owned(), "pl".to_owned()])).map_err(|e| e.to_string())?;
        let Ok((1, Event::ReadAgain(after))) = rx.recv_timeout(Duration::from_secs(60)) else {
            return Err("nothing was read again".to_owned());
        };
        let after = after?;
        println!("{:?} -> {:?}", before.text, after.text);
        assert_eq!(after.language, "de");
        assert_ne!(after.text, before.text);
        // The sound is gone now.
        commands.send(Command::ReadAgain(1, vec!["de".to_owned()])).map_err(|e| e.to_string())?;
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)), Ok((1, Event::ReadAgain(Err(_))))));
        Ok(())
    }
}
