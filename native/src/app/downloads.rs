//! Brings the models of the chosen languages, one pack at a time, as they share files. Goes on by itself after
//! whatever went wrong.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use loquara_core::store as packs;
use slint::{Timer, TimerMode};

use super::{Main, later, with_main};
use crate::fetch::{self, Problem};
use crate::steps::Pace;
use crate::{Fetching, Notice};

/// Between two looks at how much came.
const LOOK: Duration = Duration::from_millis(250);
/// Until the next attempt without a connection. The last one repeats.
const PATIENCE: [u64; 6] = [2, 4, 8, 15, 30, 60];

#[derive(Default)]
pub struct Downloads {
    job: Option<Job>,
    trouble: Option<Fetching>,
    failures: usize,
    retry: Timer,
    /// Bytes since everything was there the last time.
    total: u64,
    left: u64,
    pace: Pace,
}

struct Job {
    pack: &'static str,
    is_wanted: Arc<AtomicBool>,
}

impl Downloads {
    pub fn has(&self, pack: &str) -> bool {
        self.job.as_ref().is_some_and(|job| job.pack == pack)
    }

    /// Per cent of everything that was missing, or -1 when nothing is.
    pub fn percent(&self) -> i32 {
        if self.left == 0 && self.job.is_none() {
            return -1;
        }
        // The last one is for unpacking.
        ((self.total.saturating_sub(self.left)) * 100 / self.total.max(1)).min(99) as i32
    }

    pub fn left(&self) -> u64 {
        self.left
    }

    pub fn time_left(&self) -> Option<Duration> {
        self.pace.time_left().filter(|_| self.trouble.is_none())
    }

    pub fn trouble(&self) -> Option<Fetching> {
        self.trouble
    }

    /// `all` and `left` as [`fetch::bytes`] counts them.
    fn count(&mut self, (all, left): (u64, u64)) {
        if all == 0 {
            (self.total, self.left) = (0, 0);
            return self.pace.forget();
        }
        // What is done stays done when somebody chooses another language.
        self.total = if self.total == 0 { all } else { self.total + left.saturating_sub(self.left) };
        self.left = left;
    }
}

impl Main {
    /// Code of a pack for every chosen language that has none yet.
    fn missing_packs(&self) -> Vec<&'static str> {
        let installed = packs::installed(&self.store.models());
        let mut missing = Vec::new();
        for code in &self.settings.languages {
            let is_installed = installed.iter().any(|pack| pack.languages.contains(&code.as_str()));
            if let Some((_, pack, _)) = self.languages.iter().find(|(known, ..)| known == code)
                && !is_installed
                && !missing.contains(pack)
            {
                missing.push(*pack);
            }
        }
        missing
    }

    /// The next pack follows when one is done.
    pub(super) fn fetch_missing(&mut self) {
        let missing = self.missing_packs();
        let models = self.store.models();
        self.downloads.count(fetch::bytes(&fetch::missing(&models, missing.iter().copied())));
        if let Some(job) = &self.downloads.job {
            // Its thread comes back here when it has stopped.
            job.is_wanted.store(missing.contains(&job.pack), Ordering::Relaxed);
        } else if let Some(&pack) = missing.first() {
            self.fetch(pack);
        } else {
            self.downloads.trouble = None;
            self.downloads.retry.stop();
        }
        self.show_languages();
        self.go_on_with_offer();
    }

    /// Whoever asks for it does not want to wait for the next attempt.
    pub(super) fn try_download_again(&mut self) {
        self.downloads.failures = 0;
        self.fetch_missing();
    }

    fn fetch(&mut self, pack: &'static str) {
        let is_wanted = Arc::new(AtomicBool::new(true));
        self.downloads.retry.stop();
        self.downloads.job = Some(Job { pack, is_wanted: is_wanted.clone() });
        let models = self.store.models();
        thread::spawn(move || {
            let mut looked = Instant::now();
            let result = fetch::download(&models, pack, || {
                if looked.elapsed() > LOOK {
                    looked = Instant::now();
                    later(Self::on_progress);
                }
                is_wanted.load(Ordering::Relaxed)
            });
            if matches!(result, Err(Problem::Stopped)) {
                fetch::forget(&models, pack);
            }
            later(move |main| main.on_fetched(pack, result));
        });
    }

    fn on_progress(&mut self) {
        let missing = self.missing_packs();
        let counted = fetch::bytes(&fetch::missing(&self.store.models(), missing));
        let downloads = &mut self.downloads;
        downloads.count(counted);
        downloads.pace.add(Instant::now(), downloads.left);
        // Something comes again.
        (downloads.trouble, downloads.failures) = (None, 0);
        self.show_languages();
        self.go_on_with_offer();
    }

    fn on_fetched(&mut self, pack: &str, result: Result<(), Problem>) {
        self.downloads.job = None;
        let trouble = match result {
            Ok(()) | Err(Problem::Stopped) => {
                (self.downloads.trouble, self.downloads.failures) = (None, 0);
                return self.fetch_missing();
            }
            Err(reason) => {
                eprintln!("download of {pack} failed: {reason}");
                match reason {
                    Problem::DiskFull => Fetching::DiskFull,
                    Problem::Broken => Fetching::Broken,
                    Problem::Storage(_) => Fetching::Storage,
                    Problem::Offline(_) | Problem::Stopped => Fetching::Offline,
                }
            }
        };
        let downloads = &mut self.downloads;
        let is_new = downloads.trouble.replace(trouble).is_none();
        let longest = PATIENCE.last().copied().unwrap_or(60);
        let wait = if trouble == Fetching::Offline {
            PATIENCE.get(downloads.failures).copied().unwrap_or(longest)
        } else {
            longest
        };
        downloads.failures += 1;
        downloads.pace.forget();
        downloads.retry.start(TimerMode::SingleShot, Duration::from_secs(wait), || with_main(Main::fetch_missing));
        if is_new {
            self.tell(Notice::DownloadFailed);
        }
        self.show_languages();
        self.give_up_offer();
    }

    /// A model that cannot be read may have been damaged on the disk.
    pub(super) fn check_models(&self) {
        let models = self.store.models();
        thread::spawn(move || {
            if fetch::remove_damaged(&models) {
                later(Self::fetch_missing);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::Downloads;

    #[test]
    fn counts_what_is_done() {
        let mut downloads = Downloads::default();
        assert_eq!(downloads.percent(), -1);
        downloads.count((100, 100));
        assert_eq!(downloads.percent(), 0);
        downloads.count((100, 40));
        assert_eq!(downloads.percent(), 60);
        // The first file is done and does not count as missing any more.
        downloads.count((40, 30));
        assert_eq!((downloads.percent(), downloads.left()), (70, 30));
        // Another language.
        downloads.count((130, 130));
        assert_eq!((downloads.percent(), downloads.left()), (35, 130));
        downloads.count((0, 0));
        assert_eq!(downloads.percent(), -1);
        // Goes on after another start.
        let mut downloads = Downloads::default();
        downloads.count((200, 150));
        assert_eq!(downloads.percent(), 25);
    }
}
