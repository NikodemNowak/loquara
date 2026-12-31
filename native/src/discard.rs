//! What happens to a discarded recording, and when Escape discards one. Short ones go at once. In a longer one the
//! first Escape only asks, as whoever speaks may have hit it by accident; and it can be taken back for a moment.

use std::time::{Duration, Instant};

/// Whoever stops sooner started by accident.
const WORTH_KEEPING: Duration = Duration::from_secs(5);
/// How long a longer one can be taken back. It stays in memory only.
pub const UNDO: Duration = Duration::from_secs(8);
/// How long a second Escape discards.
pub const ASK: Duration = Duration::from_secs(3);
/// Keys that bounce or repeat are faster than fingers: from one press to the next, and from letting go to a press.
const PRESS: Duration = Duration::from_millis(150);
const GAP: Duration = Duration::from_millis(30);

pub fn can_be_restored(recorded: Duration) -> bool {
    recorded >= WORTH_KEEPING
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    /// Still the same press.
    Nothing,
    Ask,
    Discard,
}

/// The key during one dictation.
#[derive(Debug, Default)]
pub struct Escape {
    is_down: bool,
    pressed: Option<Instant>,
    released: Option<Instant>,
    asked: Option<Instant>,
}

impl Escape {
    pub fn press(&mut self, now: Instant, recorded: Duration) -> Answer {
        let is_within = |since: Option<Instant>, time| since.is_some_and(|at| now.saturating_duration_since(at) < time);
        let is_same = self.is_down || is_within(self.pressed, PRESS) || is_within(self.released, GAP);
        self.is_down = true;
        self.pressed = Some(now);
        if is_same {
            Answer::Nothing
        } else if !can_be_restored(recorded) || is_within(self.asked, ASK) {
            Answer::Discard
        } else {
            self.asked = Some(now);
            Answer::Ask
        }
    }

    pub fn release(&mut self, now: Instant) {
        self.is_down = false;
        self.released = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    /// Presses for 80 ms at these moments, in milliseconds.
    fn tap(moments: &[u64], recorded: Duration) -> Vec<Answer> {
        let (start, mut escape) = (Instant::now(), Escape::default());
        let tap = |&moment: &u64| {
            let at = start + Duration::from_millis(moment);
            let answer = escape.press(at, recorded);
            escape.release(at + Duration::from_millis(80));
            answer
        };
        moments.iter().map(tap).collect()
    }

    #[test]
    fn only_longer_recordings_can_be_restored() {
        assert!(!can_be_restored(Duration::ZERO));
        assert!(!can_be_restored(Duration::from_millis(4999)));
        assert!(can_be_restored(Duration::from_secs(5)));
        assert!(can_be_restored(Duration::from_secs(600)));
    }

    #[test]
    fn a_short_one_goes_at_once() {
        assert_eq!(tap(&[0], Duration::from_millis(4999)), [Answer::Discard]);
        assert_eq!(tap(&[0], Duration::from_secs(5)), [Answer::Ask]);
    }

    #[test]
    fn a_longer_one_needs_a_second_press_in_time() {
        assert_eq!(tap(&[0, 200], LONG), [Answer::Ask, Answer::Discard]);
        assert_eq!(tap(&[0, 2900], LONG), [Answer::Ask, Answer::Discard]);
        assert_eq!(tap(&[0, 3000, 4000], LONG), [Answer::Ask, Answer::Ask, Answer::Discard]);
    }

    #[test]
    fn a_key_that_bounces_is_pressed_once() {
        assert_eq!(tap(&[0, 100, 200, 340], LONG), [Answer::Ask, Answer::Nothing, Answer::Nothing, Answer::Nothing]);
        assert_eq!(tap(&[0, 100, 400], LONG), [Answer::Ask, Answer::Nothing, Answer::Discard]);
    }

    #[test]
    fn a_key_held_down_is_pressed_once() {
        let (start, at) = (Instant::now(), Duration::from_millis);
        let mut escape = Escape::default();
        assert_eq!(escape.press(start, LONG), Answer::Ask);
        // Some systems tell of every repetition, some with a release before each.
        for moment in (500..1000).step_by(30) {
            assert_eq!(escape.press(start + at(moment), LONG), Answer::Nothing);
        }
        for moment in (1000..2000).step_by(200) {
            escape.release(start + at(moment));
            assert_eq!(escape.press(start + at(moment), LONG), Answer::Nothing);
        }
        escape.release(start + at(2000));
        assert_eq!(escape.press(start + at(2500), LONG), Answer::Discard);
    }
}
