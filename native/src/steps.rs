//! The first start as plain rules, without windows: which step follows, which languages are likely, how long the
//! download still takes, and whether that was a voice.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use loquara_core::catalogue::Language;

use crate::Step;

const ALL: [Step; 7] =
    [Step::Hello, Step::Languages, Step::Microphone, Step::Typing, Step::Shortcut, Step::Start, Step::Trial];

/// `has_to_ask`: the system still wants to be asked before Loquara may type into other apps.
pub fn next(step: Step, has_to_ask: bool) -> Option<Step> {
    let mut after = ALL.into_iter().skip_while(|&other| other != step).skip(1);
    after.find(|&step| step != Step::Typing || has_to_ask)
}

pub fn back(step: Step, has_to_ask: bool) -> Option<Step> {
    let mut before = ALL.into_iter().rev().skip_while(|&other| other != step).skip(1);
    before.find(|&step| step != Step::Typing || has_to_ask)
}

/// Codes of the languages behind the tags of the system, such as `pl-PL` or `zh-Hant-TW`. English when there is none.
pub fn likely(tags: &[String], offered: &[Language]) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for tag in tags {
        let parts: Vec<&str> = tag.split(['-', '_']).collect();
        let main = match parts.first().copied().unwrap_or_default() {
            "no" => "nb",
            "ku" => "kmr",
            "iw" => "he",
            "in" => "id",
            main => main,
        };
        let script = match main {
            "zh" if parts.iter().any(|part| ["Hant", "TW", "HK", "MO"].contains(part)) => Some("Hant"),
            "zh" => Some("Hans"),
            "uz" if !parts.contains(&"Cyrl") => Some("Latn"),
            _ => parts.get(1).copied().filter(|part| part.len() == 4),
        };
        let same = |language: &&Language| language.tag.split('-').next() == Some(main);
        let exact = offered.iter().filter(same).find(|language| language.tag.split('-').nth(1) == script);
        if let Some(found) = exact.or_else(|| offered.iter().find(same))
            && !codes.iter().any(|code| code == found.code)
        {
            codes.push(found.code.to_owned());
        }
    }
    if codes.is_empty() {
        codes.push("en".to_owned());
    }
    codes
}

/// How fast something gets less.
#[derive(Default)]
pub struct Pace {
    seen: VecDeque<(Instant, u64)>,
}

impl Pace {
    /// What came in the last seconds says more than the whole time.
    const WINDOW: Duration = Duration::from_secs(12);
    /// Before that it is only a guess.
    const ENOUGH: Duration = Duration::from_secs(2);

    pub fn add(&mut self, now: Instant, left: u64) {
        self.seen.push_back((now, left));
        while self.seen.len() > 2 && self.seen.get(1).is_some_and(|&(at, _)| now - at > Self::WINDOW) {
            self.seen.pop_front();
        }
    }

    pub fn forget(&mut self) {
        self.seen.clear();
    }

    /// Until nothing is left. None as long as nobody can know.
    pub fn time_left(&self) -> Option<Duration> {
        let ((from, before), (to, left)) = (self.seen.front()?, self.seen.back()?);
        let (passed, came) = (*to - *from, before.saturating_sub(*left));
        (passed >= Self::ENOUGH && came > 0).then(|| passed.mul_f64(*left as f64 / came as f64))
    }
}

/// Notices a voice: something louder than the room, for longer than a click.
#[derive(Default)]
pub struct Ear {
    /// The quietest so far, which rises slowly again.
    room: Option<f32>,
    loud: Duration,
}

impl Ear {
    const OVER_ROOM: f32 = 0.18;
    const AT_LEAST: f32 = 0.25;
    const LONG: Duration = Duration::from_millis(350);

    /// `level` from 0 to 1. True as soon as there was a voice.
    pub fn hear(&mut self, level: f32, passed: Duration) -> bool {
        let room = self.room.map_or(level, |room| level.min(room + 0.02 * passed.as_secs_f32()));
        self.room = Some(room);
        if level > Self::AT_LEAST && level > room + Self::OVER_ROOM {
            self.loud += passed;
        }
        self.loud >= Self::LONG
    }
}

#[cfg(test)]
mod tests {
    use loquara_core::catalogue::languages;

    use super::*;

    #[test]
    fn leads_through_all_steps_and_back() {
        for has_to_ask in [false, true] {
            let mut seen = vec![Step::Hello];
            while let Some(step) = next(*seen.last().unwrap(), has_to_ask) {
                seen.push(step);
            }
            assert_eq!(seen.contains(&Step::Typing), has_to_ask);
            assert_eq!(seen.last(), Some(&Step::Trial));
            assert_eq!(seen.len(), 6 + usize::from(has_to_ask));
            for pair in seen.windows(2) {
                assert_eq!(back(pair[1], has_to_ask), Some(pair[0]));
            }
        }
        assert_eq!(back(Step::Hello, true), None);
        // Allowed while somebody looks at it: not asked again.
        assert_eq!(next(Step::Typing, false), Some(Step::Shortcut));
        assert_eq!(back(Step::Shortcut, false), Some(Step::Microphone));
    }

    #[test]
    fn guesses_the_languages_of_the_system() {
        let guess = |tags: &[&str]| {
            let tags: Vec<String> = tags.iter().map(|&tag| tag.to_owned()).collect();
            likely(&tags, &languages())
        };
        assert_eq!(guess(&["pl-PL"]), ["pl"]);
        assert_eq!(guess(&["pl-PL", "en-GB", "en-US"]), ["pl", "en"]);
        assert_eq!(guess(&["zh-TW"]), ["zh-Hant"]);
        assert_eq!(guess(&["zh-CN"]), ["zh-Hans"]);
        assert_eq!(guess(&["zh-Hant-HK"]), ["zh-Hant"]);
        assert_eq!(guess(&["nb-NO"]), ["no-Bokmål"]);
        assert_eq!(guess(&["no"]), ["no-Bokmål"]);
        assert_eq!(guess(&["sr-Latn-RS"]), ["sr_latn"]);
        assert_eq!(guess(&["sr-RS"]), ["sr"]);
        assert_eq!(guess(&["uz-UZ"]), ["uz-Latn"]);
        for unknown in [&["C"][..], &[""], &[], &["xx-YY"]] {
            assert_eq!(guess(unknown), ["en"]);
        }
    }

    #[test]
    fn tells_the_time_left_only_when_it_is_known() {
        let mut pace = Pace::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(pace.time_left(), None);
        pace.add(at(0), 100);
        pace.add(at(1), 90);
        assert_eq!(pace.time_left(), None);
        pace.add(at(4), 60);
        assert_eq!(pace.time_left(), Some(Duration::from_secs(6)));
        // Slower now: the first seconds are forgotten.
        for second in 5..=30 {
            pace.add(at(second), 60 - second);
        }
        assert_eq!(pace.time_left().unwrap().as_secs(), 30);
        pace.forget();
        assert_eq!(pace.time_left(), None);
        for second in 0..=5 {
            pace.add(at(second), 100);
        }
        assert_eq!(pace.time_left(), None, "nothing comes");
    }

    #[test]
    fn hears_a_voice_but_not_a_click_or_a_noisy_room() {
        let step = Duration::from_millis(30);
        let mut ear = Ear::default();
        assert!(!(0..300).any(|_| ear.hear(0.45, step)), "a fan");
        let mut ear = Ear::default();
        assert!(!(0..100).any(|i| ear.hear(if i == 50 { 0.9 } else { 0.1 }, step)), "a click");
        assert!((0..40).any(|_| ear.hear(0.6, step)), "a voice");
    }
}
