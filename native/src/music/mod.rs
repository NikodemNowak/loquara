//! What other apps play while somebody dictates: muffled as if it came from the next room, lowered, paused or left
//! alone, and afterwards as it was before.
//!
//! A thread for each dictation does all of it, so the recording never waits and nothing of it stays in memory.
//! - Calls are never touched, and nothing is while an app for calls listens to the microphone.
//! - Only what still is as Loquara left it is given back. Whatever somebody changed meanwhile is theirs.
//! - Changes are written down before they are made, and a second Loquara waits until the first one is done. When that
//!   one ends too early, the second one gives the sound back.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::Music as Choice;
use crate::store::Store;
use apps::Rules;
use volumes::Volumes;

mod apps;
mod filter;
mod volumes;

#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(unix)]
mod tool;

/// Starts the second Loquara.
pub const GIVE_BACK: &str = "--give-sound-back";
/// How much of the volume is left when it is lowered. Most systems count volumes the way the ear does.
const LOWERED: f32 = if cfg!(windows) { 0.22 } else { 0.6 };
/// Between two looks at what plays.
const LOOK: Duration = Duration::from_millis(500);
/// A program that ends does not wait longer than this for the sound.
const LAST_WAIT: Duration = Duration::from_secs(3);

pub struct Music {
    file: PathBuf,
    /// One at a time, or a volume that is still lowered would pass for the original.
    turn: Arc<Mutex<()>>,
    /// Gone as soon as nobody dictates.
    dictation: Option<Sender<()>>,
}

/// Comes when the dictation is over.
struct Stop(Receiver<()>);

impl Stop {
    fn came(&self) -> bool {
        self.0.try_recv() == Err(TryRecvError::Disconnected)
    }

    fn comes_within(&self, time: Duration) -> bool {
        self.0.recv_timeout(time) == Err(RecvTimeoutError::Disconnected)
    }
}

impl Music {
    /// Gives back what a Loquara before this one could not.
    pub fn new(folder: &Path) -> Self {
        let music = Self { file: journal(folder), turn: Arc::default(), dictation: None };
        if music.file.exists() {
            music.spawn(|file| give_back(file, false));
        }
        music
    }

    /// Returns at once.
    pub fn begin(&mut self, choice: Choice) {
        let (dictation, stop) = channel();
        self.dictation = Some(dictation);
        if choice != Choice::Leave {
            self.spawn(move |file| attend(choice, file, &Stop(stop)));
        }
    }

    /// Returns at once as well; the sound comes back a moment later.
    pub fn end(&mut self) {
        self.dictation = None;
    }

    fn spawn(&self, act: impl FnOnce(&Path) + Send + 'static) {
        let (file, turn) = (self.file.clone(), self.turn.clone());
        let thread = thread::Builder::new().name("music".to_owned()).spawn(move || {
            let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
            act(&file);
        });
        if let Err(reason) = thread {
            eprintln!("no thread for the music: {reason}");
        }
    }
}

/// Nothing would be left to give the sound back afterwards.
impl Drop for Music {
    fn drop(&mut self) {
        self.end();
        let start = Instant::now();
        while self.turn.try_lock().is_err() && start.elapsed() < LAST_WAIT {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn journal(folder: &Path) -> PathBuf {
    folder.join("music.json")
}

/// The second Loquara: waits until the first one is gone, however that happens. One that ends well ends this one, too.
pub fn guard() {
    _ = std::io::stdin().read(&mut [0]);
    if let Some(file) = Store::default_folder().map(|folder| journal(&folder)).filter(|file| file.exists()) {
        give_back(&file, true);
    }
}

/// `was_just_now` is false when it may be days ago. Then nobody expects paused music to go on.
fn give_back(file: &Path, was_just_now: bool) {
    let Some(_ready) = system::prepare() else { return };
    let mut volumes = Volumes::open(file);
    let paused = std::mem::take(&mut volumes.paused);
    if was_just_now {
        system::resume(paused);
    }
    volumes.recover(system::everything());
}

fn attend(choice: Choice, file: &Path, stop: &Stop) {
    eprintln!("TRACE attend {choice:?}");
    // It may be over before the one before it was done.
    if stop.came() {
        return;
    }
    let Some(_ready) = system::prepare() else { return };
    let mut volumes = Volumes::open(file);
    if file.exists() {
        volumes.recover(system::everything());
    }
    let who = system::listeners();
    eprintln!("TRACE listeners {who:?}");
    let Some(mut rules) = Rules::new(who) else { return };
    if choice == Choice::Pause {
        volumes.paused = system::pause(&rules);
        if !volumes.paused.is_empty() {
            volumes.write_down();
            while !stop.comes_within(LOOK) {}
            system::resume(std::mem::take(&mut volumes.paused));
            return volumes.restore();
        }
        // What cannot be paused is lowered.
    }
    let mut muffled = if choice == Choice::Muffle { system::muffle(&rules, &mut volumes, stop) } else { None };
    eprintln!("TRACE muffled {}, knobs {}", muffled.is_some(), system::knobs(&rules, muffled.as_ref()).len());
    volumes.lower(system::        let now = system::knobs(&rules, None);
        // On a Mac there is none as long as somebody listens, which may be over.
        let may_change = cfg!(target_os = "macos") && now.is_empty();
        if !may_change && now.iter().all(|knob| volumes.has(&**knob)) {
s(&rules, muffled.as_ref()), LOWERED, volumes::PACE, stop);
    while !stop.comes_within(LOOK) {
        if let Some(room) = &mut muffled {
            // The headphones may have been pulled out.
            if !room.look(&rules, &mut volumes, stop) {
                eprintln!("TRACE output gone");
                muffled = None;
                volumes.restore();
                volumes.lower(system::knobs(&rules, None), LOWERED, volumes::PACE, stop);
            }
            continue;
        }
        // Somebody may start the music only now, or an app its next song.
        if system::knobs(&rules, None).iter().all(|knob| volumes.has(&**knob)) {
            continue;
        }
        // By now it may also be a call.
        let Some(newest) = Rules::new(system::listeners()) else { continue };
        rules = newest;
        eprintln!("TRACE once more");
        if choice == Choice::Muffle && volumes.is_untouched() {
            muffled = system::muffle(&rules, &mut volumes, stop);
        }
        let mut new = system::knobs(&rules, muffled.as_ref());
        new.retain(|knob| !volumes.has(&**knob));
        volumes.lower(new, LOWERED, volumes::PACE, stop);
    }
    if let Some(muffled) = &mut muffled {
        muffled.open();
    }
    volumes.restore();
    drop(muffled);
    // An app that started again meanwhile may have come back with the lowered volume.
    if volumes.is_waiting() {
        volumes.recover(system::everything());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictation_that_is_over_stops_the_music() {
        let (dictation, stop) = channel();
        let stop = Stop(stop);
        assert!(!stop.came() && !stop.comes_within(Duration::ZERO));
        drop(dictation);
        assert!(stop.came() && stop.came() && stop.comes_within(Duration::from_secs(60)));
    }

    #[test]
    fn the_end_of_the_program_waits_for_the_sound() {
        let mut music = Music::new(&std::env::temp_dir().join("loquara-no-such-folder"));
        let (dictation, stop) = channel();
        let (ready, is_ready) = channel();
        let done = Arc::new(Mutex::new(false));
        let is_done = done.clone();
        let stop = Stop(stop);
        music.dictation = Some(dictation);
        music.spawn(move |_| {
            ready.send(()).unwrap();
            while !stop.comes_within(LOOK) {}
            thread::sleep(Duration::from_millis(200));
            *is_done.lock().unwrap() = true;
        });
        is_ready.recv().unwrap();
        drop(music);
        assert!(*done.lock().unwrap());
    }
}
