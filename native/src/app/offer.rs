//! Somebody spoke a language that they never chose. Loquara asks whether to add it, and then reads the same sound
//! once more. The sound stays in memory, and only until this is over.

use std::time::Duration;

use loquara_core::recognizer::Transcript;
use loquara_core::store as packs;
use slint::{Timer, TimerMode};

use super::{Main, insert, with_main};
use crate::fetch;
use crate::platform::{self, Field};
use crate::store::Note;
use crate::worker::Command;
use crate::{Notice, OfferStep, Phase};

/// Whoever does not answer so long does not care.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Offers {
    now: Option<Offer>,
    /// The note of the newest dictation.
    pub note: Option<u64>,
    /// Not again until Loquara starts the next time.
    declined: Vec<&'static str>,
    timer: Timer,
}

struct Offer {
    code: &'static str,
    /// Of the dictation.
    number: u32,
    note: Option<u64>,
    seconds: u32,
    step: OfferStep,
    text: String,
}

impl Main {
    pub(super) fn on_foreign(&mut self, number: u32, code: &'static str, seconds: u32) {
        if self.offers.now.is_some() {
            // One after the other.
            _ = self.commands.send(Command::ForgetSound);
            return;
        }
        let is_late = number != self.number || self.phase != Phase::Idle || self.is_quitting;
        let is_known =
            self.offers.declined.contains(&code) || self.settings.languages.iter().any(|known| known == code);
        if is_late || is_known || self.discarded.is_some() || self.settings.welcome.is_some() {
            return self.end_offer();
        }
        let Some((_, pack, name)) = self.languages.iter().find(|(known, ..)| *known == code) else {
            return self.end_offer();
        };
        let (_, left) = fetch::bytes(&fetch::missing(&self.store.models(), [*pack]));
        // Polish writes it with a small letter inside a sentence.
        let name = if platform::locale().starts_with("pl") { name.to_lowercase() } else { name.clone() };
        self.overlay.set_offer_language(name.into());
        self.overlay.set_offer_size(left.div_ceil(1_000_000) as i32);
        if self.overlay.get_notice() == Notice::NoSpeech {
            self.clear_notice();
        }
        let note = self.offers.note.take();
        self.offers.now = Some(Offer { code, number, note, seconds, step: OfferStep::Asks, text: String::new() });
        self.show_offer();
        self.wait_for_answer();
    }

    fn wait_for_answer(&self) {
        self.offers.timer.start(TimerMode::SingleShot, PATIENCE, || with_main(Main::end_offer));
    }

    fn show_offer(&mut self) {
        self.overlay.set_offer(self.offers.now.as_ref().map_or(OfferStep::None, |offer| offer.step));
        if self.overlay.get_shows_offer() {
            self.show_overlay_anywhere();
        }
    }

    pub(super) fn end_offer(&mut self) {
        self.offers.timer.stop();
        self.offers.now = None;
        _ = self.commands.send(Command::ForgetSound);
        self.show_offer();
        self.hide_overlay();
    }

    /// A question or an answer makes room for the next dictation, a download goes on behind it.
    pub(super) fn make_room(&mut self) {
        if self.offers.now.as_ref().is_some_and(|offer| matches!(offer.step, OfferStep::Asks | OfferStep::Done)) {
            self.end_offer();
        }
    }

    pub(super) fn accept_offer(&mut self) {
        let Some(offer) = self.offers.now.as_mut().filter(|offer| offer.step == OfferStep::Asks) else { return };
        offer.step = OfferStep::Fetching;
        self.settings.languages.push(offer.code.to_owned());
        self.offers.timer.stop();
        self.save_settings();
        self.show_offer();
        self.try_download_again();
    }

    /// Not now, or no longer.
    pub(super) fn decline_offer(&mut self) {
        let Some(offer) = &self.offers.now else { return };
        let (code, step) = (offer.code, offer.step);
        self.offers.declined.push(code);
        self.end_offer();
        if step == OfferStep::Fetching {
            self.settings.languages.retain(|known| known != code);
            self.save_settings();
            self.fetch_missing();
        }
    }

    /// Reads the sound again as soon as the language is there and nobody speaks.
    pub(super) fn go_on_with_offer(&mut self) {
        let Some(offer) = self.offers.now.as_mut().filter(|offer| offer.step == OfferStep::Fetching) else { return };
        if !self.settings.languages.iter().any(|known| known == offer.code) {
            // Taken back in the settings.
            return self.end_offer();
        }
        self.overlay.set_offer_percent(self.downloads.percent().max(0));
        let installed = packs::installed(&self.store.models());
        let is_ready = |code: &str| installed.iter().any(|pack| pack.languages.contains(&code));
        if self.phase != Phase::Idle || !is_ready(offer.code) {
            return;
        }
        offer.step = OfferStep::Reading;
        let others = self.settings.languages.iter().filter(|code| *code != offer.code && is_ready(code)).cloned();
        let languages = std::iter::once(offer.code.to_owned()).chain(others).collect();
        _ = self.commands.send(Command::ReadAgain(offer.number, languages));
        self.show_offer();
    }

    /// The download goes on later by itself, but nobody wants to wait for that.
    pub(super) fn give_up_offer(&mut self) {
        if self.offers.now.as_ref().is_some_and(|offer| offer.step == OfferStep::Fetching) {
            self.end_offer();
            if self.phase == Phase::Idle {
                self.overlay.set_notice(Notice::DownloadFailed);
                self.show_overlay_anywhere();
            }
        }
    }

    pub(super) fn on_read_again(&mut self, number: u32, result: Result<Transcript, String>) {
        let Some(offer) = self.offers.now.as_mut().filter(|offer| offer.number == number) else { return };
        let transcript = match result {
            Ok(transcript) if !transcript.text.is_empty() => transcript,
            other => {
                if let Err(reason) = other {
                    eprintln!("not read again: {reason}");
                }
                self.end_offer();
                return self.tell(Notice::Failed);
            }
        };
        offer.step = OfferStep::Done;
        offer.text.clone_from(&transcript.text);
        let (note, seconds) = (offer.note, offer.seconds);
        let corrected = match note {
            Some(at) => self.store.correct(&mut self.notes, at, transcript.text, transcript.language),
            None => self.store.add(&mut self.notes, Note::new(transcript.text, transcript.language, seconds)),
        };
        if let Err(reason) = corrected {
            eprintln!("the note was not corrected: {reason}");
        }
        self.show_notes();
        if self.phase == Phase::Idle {
            self.show_offer();
            self.wait_for_answer();
        } else {
            self.end_offer();
        }
    }

    /// At the cursor. What was written before stays, as somebody may have changed it meanwhile.
    pub(super) fn paste_offer(&mut self, target: Option<platform::Target>) {
        let Some(offer) = self.offers.now.take() else { return };
        self.end_offer();
        if target.is_some_and(|target| platform::field(target) == Field::Password) {
            return self.tell(Notice::Password);
        }
        insert(offer.text, target, true);
    }

    pub(super) fn copy_offer(&mut self) {
        let Some(offer) = self.offers.now.take() else { return };
        self.end_offer();
        if platform::copy(&offer.text).is_err() {
            self.tell(Notice::Failed);
        }
    }
}
