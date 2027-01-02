//! Checks for updates once a day and installs them only when the user asks and no dictation is running.

use std::thread;
use std::time::Duration;

use slint::{Timer, TimerMode};

use super::{Main, later, with_main};
use crate::update::{self, Action, Available, Prepared, Source, UpdateError, Version};
use crate::{Notice, Phase};

pub struct Updates {
    timer: Timer,
    source: Source,
    action: Action,
    available: Option<Available>,
    /// Downloaded and verified while the user started dictating; installed once idle.
    ready: Option<Prepared>,
    checking: bool,
    busy: bool,
}

impl Default for Updates {
    fn default() -> Self {
        let source = Source::from_env();
        Self {
            timer: Timer::default(),
            action: update::detect_action(&source),
            source,
            available: None,
            ready: None,
            checking: false,
            busy: false,
        }
    }
}

impl Main {
    pub(super) fn begin_updates(&mut self) {
        self.app.set_check_updates(self.settings.check_updates);
        self.show_update();
        if self.settings.check_updates {
            self.schedule_update_check();
        }
    }

    pub(super) fn set_check_updates(&mut self, is_on: bool) {
        self.settings.check_updates = is_on;
        self.save_settings();
        self.app.set_check_updates(is_on);
        if is_on {
            self.schedule_update_check();
        } else {
            self.updates.timer.stop();
            self.updates.available = None;
            if let Some(prepared) = self.updates.ready.take() {
                prepared.cleanup();
                self.updates.busy = false;
            }
        }
        self.show_update();
    }

    fn schedule_update_check(&mut self) {
        let delay = if self.updates.source.is_rehearsal() {
            Duration::from_secs(1)
        } else {
            update::next_check_delay(update::last_checked(self.store.folder()), update::now_secs())
        };
        self.updates.timer.start(TimerMode::SingleShot, delay, || with_main(Main::check_for_updates));
    }

    fn check_for_updates(&mut self) {
        if !self.settings.check_updates || self.updates.checking || self.updates.busy {
            return;
        }
        self.updates.checking = true;
        if !self.updates.source.is_rehearsal() {
            update::mark_checked(self.store.folder(), update::now_secs());
            self.updates.timer.start(TimerMode::SingleShot, update::CHECK_EVERY, || with_main(Main::check_for_updates));
        }
        let source = self.updates.source.clone();
        let current = Version::current();
        thread::spawn(move || {
            let result = update::check(&source, current);
            later(move |main| main.on_update_checked(result));
        });
    }

    fn on_update_checked(&mut self, result: Result<Option<Available>, UpdateError>) {
        self.updates.checking = false;
        let Ok(Some(available)) = result else { return };
        if !self.settings.check_updates {
            return;
        }
        self.updates.available = Some(available);
        self.show_update();
        #[cfg(feature = "rehearsal")]
        if self.updates.source.is_rehearsal() && std::env::var_os("LOQUARA_UPDATE_ACCEPT").is_some() {
            self.start_update();
        }
    }

    pub(super) fn start_update(&mut self) {
        if self.phase != Phase::Idle || self.updates.busy {
            return;
        }
        let Some(available) = self.updates.available.clone() else { return };
        if self.updates.action.opens_page() {
            return update::open_page(&available.page_url);
        }
        self.updates.busy = true;
        self.show_update();
        let source = self.updates.source.clone();
        let action = self.updates.action.clone();
        thread::spawn(move || {
            let result = update::prepare_update(&source, &available, &action);
            later(move |main| main.on_update_prepared(result));
        });
    }

    fn on_update_prepared(&mut self, result: Result<Prepared, UpdateError>) {
        match result {
            Ok(prepared) => {
                self.updates.ready = Some(prepared);
                self.install_ready_update();
            }
            Err(err) => self.on_update_failed(err),
        }
    }

    pub(super) fn install_ready_update(&mut self) {
        if self.phase != Phase::Idle {
            return;
        }
        let Some(prepared) = self.updates.ready.take() else { return };
        let action = self.updates.action.clone();
        thread::spawn(move || {
            let result = update::start_install(prepared, &action);
            later(move |main| main.on_update_started(result));
        });
    }

    fn on_update_started(&mut self, result: Result<(), UpdateError>) {
        match result {
            Ok(()) if self.phase == Phase::Idle => {
                self.is_quitting = true;
                _ = slint::quit_event_loop();
            }
            Ok(()) => {
                // Dictation started just before the helper launched; keep going quietly.
                self.updates.busy = false;
                self.show_update();
            }
            Err(err) => self.on_update_failed(err),
        }
    }

    fn on_update_failed(&mut self, err: UpdateError) {
        eprintln!("update failed: {err}");
        self.updates.busy = false;
        self.show_update();
        let page = self.updates.available.as_ref().map_or(update::RELEASE_PAGE, |a| a.page_url.as_str());
        update::open_page(page);
        self.tell(Notice::UpdateFailed);
    }

    pub(super) fn show_update(&self) {
        let version: slint::SharedString = if self.settings.check_updates {
            self.updates.available.as_ref().map_or_else(Default::default, |a| a.version.to_string().into())
        } else {
            Default::default()
        };
        self.app.set_update_version(version.clone());
        self.app.set_update_busy(self.updates.busy);
        self.app.set_update_opens_page(self.updates.action.opens_page());
        self.tray.set_update_version(version);
        self.tray.set_update_busy(self.updates.busy || self.phase != Phase::Idle);
    }
}
