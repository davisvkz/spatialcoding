//! Writing down what the user would lose on a restart: the panel settings
//! and the pins with the session, each at most about once a second.

use std::path::PathBuf;

use crate::settings_store::{self, PersistedSettings};
use crate::state::AppState;
use crate::workspace;

/// Seconds between two checks of what changed.
const CHECK_EVERY_SECONDS: f64 = 1.0;

/// What is needed to write the settings and the pins only when they change.
#[derive(Default)]
pub(super) struct Autosave {
    /// Where the panel settings are kept, when persistence is on (binary only).
    settings_path: Option<PathBuf>,
    /// The JSON last written to `settings_path`, to skip unchanged writes.
    saved_settings: String,
    /// When the settings were last compared with `saved_settings`.
    settings_checked_at: f64,
    /// When the pins were last written.
    pins_checked_at: f64,
}

impl Autosave {
    /// Loads the panel settings from `path` into `state`, when the file
    /// exists, and keeps them there from now on.
    pub(super) fn enable(&mut self, path: PathBuf, state: &mut AppState) {
        if let Some(saved) = settings_store::load(&path) {
            saved.apply(state);
        }
        self.saved_settings = settings_store::to_json(&PersistedSettings::capture(state));
        self.settings_path = Some(path);
    }

    /// The directory the pins files go in, next to the settings; `None` when
    /// the settings are not kept.
    pub(super) fn layouts_dir(&self) -> Option<PathBuf> {
        Some(self.settings_path.as_ref()?.parent()?.join("layouts"))
    }

    /// Writes the settings, then the pins, those that changed and whose last
    /// check is a second old. The pins are followed whether or not the
    /// settings are kept.
    pub(super) fn save_if_changed(&mut self, state: &mut AppState, now: f64) {
        self.save_settings_if_changed(state, now);
        if due(&mut self.pins_checked_at, now) {
            save_pins(state);
        }
    }

    fn save_settings_if_changed(&mut self, state: &AppState, now: f64) {
        let Some(path) = &self.settings_path else {
            return;
        };
        if !due(&mut self.settings_checked_at, now) {
            return;
        }
        let json = settings_store::to_json(&PersistedSettings::capture(state));
        if json != self.saved_settings {
            if let Err(e) = settings_store::save(path, &json) {
                tracing::warn!(path = %path.display(), error = %e, "could not save settings");
            }
            self.saved_settings = json;
        }
    }
}

/// Whether a second has passed since `last`; when it has, `last` is now.
fn due(last: &mut f64, now: f64) -> bool {
    if now - *last < CHECK_EVERY_SECONDS {
        return false;
    }
    *last = now;
    true
}

/// Writes the pins when they changed, with what is on the canvas as the
/// session of their project.
fn save_pins(state: &mut AppState) {
    if state.settings.restore_session && state.pins.root() == state.loaded_dir.as_deref() {
        let session = workspace::capture_session(state);
        state.pins.set_session(session);
    }
    state.pins.save_if_changed();
}
