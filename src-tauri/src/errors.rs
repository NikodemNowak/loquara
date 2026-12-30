//! Errors reach the interface, and the history, as text that starts with a
//! code: `[disk_full needed="600" free="12"] not enough disk space`. The
//! interface translates the code and keeps the rest as technical details.
//!
//! The first code in a message wins, so a wrapper with nothing better to say
//! uses [`coded`] and lets the more precise code inside through.

pub fn coded(code: &str, text: impl std::fmt::Display) -> String {
    let text = text.to_string();
    if has_code(&text) { text } else { format!("[{code}] {text}") }
}

fn has_code(text: &str) -> bool {
    text.match_indices('[').any(|(start, _)| {
        let name = text[start + 1..].split([' ', ']']).next().unwrap_or_default();
        let closed = text[start..].contains(']');
        closed && name.contains('_') && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_more_precise_code_is_kept() {
        assert_eq!(coded("paste_failed", "SendInput"), "[paste_failed] SendInput");
        assert_eq!(
            coded("paste_failed", "paste injection failed: [delivery_cancelled] stopped"),
            "paste injection failed: [delivery_cancelled] stopped"
        );
        assert_eq!(coded("file_failed", "cannot open [draft] a_b.txt"), "[file_failed] cannot open [draft] a_b.txt");
    }

    #[test]
    fn errors_name_their_code_once() {
        use crate::dictation::AppError;
        use crate::platform::PlatformError;
        use crate::storage::StorageError;
        for error in [
            PlatformError::PasteFailed("SendInput".into()).to_string(),
            PlatformError::PasteFailed("[delivery_modifiers_held] keys".into()).to_string(),
            AppError::from(StorageError::Poisoned).to_string(),
            AppError::NotRetryable { message: "[audio_missing] gone".into() }.to_string(),
            crate::audio::AudioError::NoInputDevice.to_string(),
            crate::engine::EngineError::Load("out of memory".into()).to_string(),
        ] {
            assert_eq!(error.matches('[').count(), 1, "{error}");
        }
    }
}
