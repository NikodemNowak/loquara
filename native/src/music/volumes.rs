//! Lowers volumes and gives them back, also after a crash.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{GIVE_BACK, Stop};
use crate::store;

/// From one volume to the other in this many steps.
const STEPS: usize = 5;
pub const PACE: Duration = Duration::from_millis(30);
/// Macs round a volume to what the device can do.
const ROUNDED: f32 = if cfg!(target_os = "macos") { 0.02 } else { 0.0 };
/// Of apps that are gone and may never come back.
const KEPT: usize = 64;

/// A volume of another app, or of a whole device: a number for every channel, 1 for full.
pub trait Knob {
    /// The same after the other app or Loquara was started again.
    fn key(&self) -> String;
    /// None when the app is gone.
    fn read(&self) -> Option<Vec<f32>>;
    fn turn(&self, volume: &[f32]);
}

/// What Loquara did to a volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Change {
    key: String,
    original: Vec<f32>,
    /// How much of the original is left in the end.
    gain: f32,
}

impl Change {
    /// The volume after some of the steps down.
    fn after(&self, step: usize) -> Vec<f32> {
        let way = step as f32 / STEPS as f32;
        let gain = 1.0 + (self.gain - 1.0) * way * way * (3.0 - 2.0 * way);
        self.original.iter().map(|volume| volume * gain).collect()
    }

    /// How many steps down the volume is. None when somebody else changed it.
    fn step(&self, now: &[f32]) -> Option<usize> {
        // Volumes come back rounded, but the lowest ones are still not zero.
        let is_same = |(now, ours): (&f32, f32)| (now - ours).abs() <= (ours * 0.05).clamp(0.0015, 0.011) + ROUNDED;
        let is_at = |step: &usize| now.len() == self.original.len() && now.iter().zip(self.after(*step)).all(is_same);
        (0..=STEPS).rev().find(is_at)
    }
}

/// For whoever gives the sound back if this Loquara cannot do it.
#[derive(Default, Serialize, Deserialize)]
struct Journal {
    changes: Vec<Change>,
    /// Players that were paused.
    paused: Vec<String>,
}

pub struct Volumes {
    file: PathBuf,
    lowered: Vec<(Box<dyn Knob>, Change)>,
    /// Changed volumes of apps that are gone. Some systems give an app its last volume when it comes back.
    waiting: Vec<Change>,
    pub paused: Vec<String>,
    /// Another Loquara, which gives the sound back when this one is gone.
    guard: Option<Child>,
}

impl Volumes {
    /// With what is left of the time before, if anything is.
    pub fn open(file: &Path) -> Self {
        let left: Journal = fs::read(file).ok().and_then(|file| serde_json::from_slice(&file).ok()).unwrap_or_default();
        Self { file: file.to_owned(), lowered: Vec::new(), waiting: left.changes, paused: left.paused, guard: None }
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Whether nothing is lowered now.
    pub fn is_untouched(&self) -> bool {
        self.lowered.is_empty()
    }

    /// Whether this one is lowered already. Some systems give the next sound of an app the volume of the last one.
    pub fn has(&self, knob: &dyn Knob) -> bool {
        let key = knob.key();
        self.lowered.iter().any(|(_, change)| change.key == key)
    }

    /// Has to come before every change.
    pub fn write_down(&mut self) {
        if self.guard.is_none() && !cfg!(test) {
            self.guard = guard().inspect_err(|reason| eprintln!("nobody guards the music: {reason}")).ok();
        }
        self.save();
    }

    fn save(&mut self) {
        let surplus = self.waiting.len().saturating_sub(KEPT);
        self.waiting.drain(..surplus);
        let changes = self.lowered.iter().map(|(_, change)| change).chain(&self.waiting).cloned().collect();
        let journal = Journal { changes, paused: self.paused.clone() };
        let saved = serde_json::to_vec(&journal).map_err(Into::into).and_then(|file| store::replace(&self.file, &file));
        if let Err(reason) = saved {
            eprintln!("the volumes were not written down: {reason}");
        }
    }

    pub fn lower(&mut self, knobs: Vec<Box<dyn Knob>>, gain: f32, pace: Duration, stop: &Stop) {
        let first = self.lowered.len();
        self.lowered.extend(knobs.into_iter().filter_map(|knob| {
            let change = Change { key: knob.key(), original: knob.read()?, gain };
            Some((knob, change))
        }));
        if self.lowered.len() == first {
            return;
        }
        self.write_down();
        for step in 1..=STEPS {
            for (knob, change) in self.lowered.iter().skip(first) {
                knob.turn(&change.after(step));
            }
            if step < STEPS && stop.comes_within(pace) {
                return;
            }
        }
    }

    /// Gives back whatever still is as Loquara left it.
    pub fn restore(&mut self) {
        let mut ours = Vec::new();
        for (knob, change) in self.lowered.drain(..) {
            match knob.read() {
                Some(now) => ours.extend(change.step(&now).map(|step| (knob, change, step))),
                None => self.waiting.push(change),
            }
        }
        for step in (0..STEPS).rev() {
            let mut lower = ours.iter().filter(|(_, _, from)| *from > step).peekable();
            if lower.peek().is_none() {
                continue;
            }
            lower.for_each(|(knob, change, _)| knob.turn(&change.after(step)));
            if step > 0 {
                sleep(PACE);
            }
        }
        // Whatever ended meanwhile.
        self.waiting.extend(ours.into_iter().filter(|(knob, ..)| knob.read().is_none()).map(|(_, change, _)| change));
        self.paused.clear();
        if self.waiting.is_empty() {
            _ = fs::remove_file(&self.file);
        } else {
            self.save();
        }
        if let Some(mut guard) = self.guard.take() {
            _ = guard.kill();
            _ = guard.wait();
        }
    }

    /// Gives back what is left of the time before, to those of all `knobs` that need it.
    pub fn recover(&mut self, knobs: Vec<Box<dyn Knob>>) {
        let mut seen = Vec::new();
        for knob in knobs {
            let Some(now) = knob.read() else { continue };
            let key = knob.key();
            // An app may have several, and some systems give each new one the last volume. One that is not lowered
            // must not use up what another one needs.
            let is_its = |change: &&Change| change.key == key && change.step(&now).is_some_and(|step| step > 0);
            if let Some(change) = self.waiting.iter().find(is_its) {
                self.lowered.push((knob, change.clone()));
            }
            seen.push(key);
        }
        // The others were changed by somebody else since then.
        self.waiting.retain(|change| !seen.contains(&change.key));
        self.restore();
    }
}

fn guard() -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    // Whoever ends this one from the terminal does not end the other one.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.arg(GIVE_BACK).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{Sender, channel};

    use super::*;

    type Shared = Rc<RefCell<Option<Vec<f32>>>>;

    struct Fake(&'static str, Shared);

    impl Knob for Fake {
        fn key(&self) -> String {
            self.0.to_owned()
        }
        fn read(&self) -> Option<Vec<f32>> {
            self.1.borrow().clone()
        }
        fn turn(&self, volume: &[f32]) {
            if let Some(now) = &mut *self.1.borrow_mut() {
                *now = volume.to_vec();
            }
        }
    }

    fn app(volume: &[f32]) -> Shared {
        Rc::new(RefCell::new(Some(volume.to_vec())))
    }

    fn knobs(apps: &[(&'static str, &Shared)]) -> Vec<Box<dyn Knob>> {
        apps.iter().map(|(key, volume)| Box::new(Fake(key, (*volume).clone())) as Box<dyn Knob>).collect()
    }

    fn file(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("loquara-{name}-{}.json", std::process::id()));
        _ = fs::remove_file(&file);
        file
    }

    fn stop() -> (Sender<()>, Stop) {
        let (sender, receiver) = channel();
        (sender, Stop(receiver))
    }

    fn is_near(volume: &Shared, expected: &[f32]) -> bool {
        volume.borrow().as_ref().unwrap().iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.001)
    }

    #[test]
    fn volumes_come_back_exactly() {
        let (file, player, (_dictation, stop)) = (file("exact"), app(&[0.8, 0.6]), stop());
        let mut volumes = Volumes::open(&file);
        volumes.lower(knobs(&[("a", &player)]), 0.25, Duration::ZERO, &stop);
        assert!(is_near(&player, &[0.2, 0.15]));
        assert!(file.exists());
        volumes.restore();
        assert_eq!(*player.borrow(), Some(vec![0.8, 0.6]));
        assert!(!file.exists());
    }

    #[test]
    fn knows_what_is_lowered() {
        let (file, player, (_dictation, stop)) = (file("known"), app(&[0.8]), stop());
        let mut volumes = Volumes::open(&file);
        assert!(volumes.is_untouched() && !volumes.has(&Fake("a", player.clone())));
        volumes.lower(knobs(&[("a", &player)]), 0.25, Duration::ZERO, &stop);
        assert!(!volumes.is_untouched() && volumes.has(&Fake("a", app(&[0.2]))));
        assert!(!volumes.has(&Fake("b", player)));
        volumes.restore();
        assert!(volumes.is_untouched());
    }

    #[test]
    fn what_somebody_else_changed_is_theirs() {
        let (file, (_dictation, stop)) = (file("theirs"), stop());
        let (quieter, louder, muted, ours) = (app(&[1.0]), app(&[1.0]), app(&[0.9]), app(&[0.5]));
        let mut volumes = Volumes::open(&file);
        volumes.lower(knobs(&[("a", &quieter), ("b", &louder), ("d", &ours)]), 0.22, Duration::ZERO, &stop);
        // Only Windows needs so little, and only there are volumes that exact.
        let gain = if cfg!(windows) { 0.01 } else { 0.22 };
        volumes.lower(knobs(&[("c", &muted)]), gain, Duration::ZERO, &stop);
        *quieter.borrow_mut() = Some(vec![0.05]);
        *louder.borrow_mut() = Some(vec![0.6]);
        *muted.borrow_mut() = Some(vec![0.0]);
        volumes.restore();
        assert_eq!(*quieter.borrow(), Some(vec![0.05]));
        assert_eq!(*louder.borrow(), Some(vec![0.6]));
        assert_eq!(*muted.borrow(), Some(vec![0.0]));
        assert_eq!(*ours.borrow(), Some(vec![0.5]));
    }

    #[test]
    fn a_short_dictation_stops_on_the_way() {
        let (file, player, (dictation, stop)) = (file("short"), app(&[1.0]), stop());
        drop(dictation);
        let mut volumes = Volumes::open(&file);
        volumes.lower(knobs(&[("a", &player)]), 0.2, Duration::from_secs(60), &stop);
        assert!(player.borrow().as_ref().unwrap()[0] > 0.8);
        volumes.restore();
        assert_eq!(*player.borrow(), Some(vec![1.0]));
    }

    #[test]
    fn the_next_one_gives_back_after_a_crash() {
        let (file, (dictation, stop)) = (file("crash"), stop());
        let (whole, halfway, changed) = (app(&[0.9]), app(&[0.7]), app(&[0.9]));
        let mut crashed = Volumes::open(&file);
        crashed.lower(knobs(&[("whole", &whole), ("changed", &changed)]), 0.01, Duration::ZERO, &stop);
        drop(dictation);
        // Only the first step.
        crashed.lower(knobs(&[("halfway", &halfway)]), 0.22, Duration::ZERO, &stop);
        drop(crashed);
        *changed.borrow_mut() = Some(vec![0.4]);
        let mut volumes = Volumes::open(&file);
        volumes.recover(knobs(&[
            ("other", &app(&[0.5])),
            ("changed", &changed),
            ("halfway", &halfway),
            ("whole", &whole),
        ]));
        assert_eq!(*whole.borrow(), Some(vec![0.9]));
        assert_eq!(*halfway.borrow(), Some(vec![0.7]));
        assert_eq!(*changed.borrow(), Some(vec![0.4]));
        assert!(!volumes.is_waiting() && !file.exists());
    }

    #[test]
    fn an_app_that_ended_gets_its_volume_when_it_comes_back() {
        let (file, player, (_dictation, stop)) = (file("ended"), app(&[0.8]), stop());
        let mut volumes = Volumes::open(&file);
        volumes.lower(knobs(&[("a", &player)]), 0.22, Duration::ZERO, &stop);
        let last = player.borrow_mut().take();
        volumes.restore();
        assert!(volumes.is_waiting() && file.exists());
        let again = Rc::new(RefCell::new(last));
        Volumes::open(&file).recover(knobs(&[("a", &again)]));
        assert_eq!(*again.borrow(), Some(vec![0.8]));
        assert!(!file.exists());
    }

    #[test]
    fn every_lowered_sound_of_an_app_comes_back() {
        let (file, player, (_dictation, stop)) = (file("several"), app(&[1.0]), stop());
        let mut crashed = Volumes::open(&file);
        crashed.lower(knobs(&[("browser", &player)]), 0.22, Duration::ZERO, &stop);
        drop(crashed);
        let (untouched, new, changed) = (app(&[1.0]), app(&[0.22]), app(&[0.6]));
        let all = [("browser", &untouched), ("browser", &player), ("browser", &new), ("browser", &changed)];
        Volumes::open(&file).recover(knobs(&all));
        for (volume, expected) in [(&untouched, 1.0), (&player, 1.0), (&new, 1.0), (&changed, 0.6)] {
            assert_eq!(*volume.borrow(), Some(vec![expected]));
        }
        assert!(!file.exists());
    }

    #[test]
    fn a_broken_journal_does_no_harm() {
        let file = file("broken");
        fs::write(&file, "{").unwrap();
        assert!(!Volumes::open(&file).is_waiting());
        _ = fs::remove_file(&file);
    }
}
