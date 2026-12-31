//! What happens to a discarded recording. No question before it goes; a longer one can be taken back for a moment.

use std::time::Duration;

/// Whoever stops sooner started by accident.
const WORTH_KEEPING: Duration = Duration::from_secs(5);
/// How long a longer one can be taken back. It stays in memory only.
pub const UNDO: Duration = Duration::from_secs(8);

pub fn can_be_restored(recorded: Duration) -> bool {
    recorded >= WORTH_KEEPING
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_longer_recordings_can_be_restored() {
        assert!(!can_be_restored(Duration::ZERO));
        assert!(!can_be_restored(Duration::from_millis(4999)));
        assert!(can_be_restored(Duration::from_secs(5)));
        assert!(can_be_restored(Duration::from_secs(600)));
    }
}
