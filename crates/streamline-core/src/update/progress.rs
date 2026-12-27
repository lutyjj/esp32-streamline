//! OTA worker reservation and observable progress.

use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use super::outcome::InstallResult;
use crate::mutation::MutationError;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum OtaPhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// A check found a newer release; the user can choose to install it.
    UpdateAvailable,
    Downloading,
    Verifying,
    /// Image flashed and verified; the device is about to reboot into it.
    Installed,
    Failed,
}

serde_plain::derive_display_from_serialize!(OtaPhase);

impl OtaPhase {
    pub const fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading | Self::Verifying | Self::Installed
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct OtaSnapshot {
    pub phase: OtaPhase,
    pub bytes_written: u32,
    pub bytes_total: u32,
    pub latest_version: String,
    pub message: String,
    pub last_result: InstallResult,
}

/// Shared progress the HTTP status endpoint reads while an update runs on its
/// own worker thread.
#[derive(Default)]
pub struct OtaProgress(Mutex<OtaSnapshot>);

impl OtaProgress {
    /// Progress for a boot that found `last_result` from the install before it.
    pub fn new(last_result: InstallResult) -> Self {
        Self(Mutex::new(OtaSnapshot {
            last_result,
            ..OtaSnapshot::default()
        }))
    }

    fn lock(&self) -> MutexGuard<'_, OtaSnapshot> {
        self.0.lock().expect("OTA progress lock poisoned")
    }

    /// Reserve the worker and start it, unless an update or a check runs.
    pub fn start(
        &self,
        start: impl FnOnce() -> Result<(), MutationError>,
    ) -> Result<(), MutationError> {
        {
            let mut progress = self.lock();
            if progress.phase.is_busy() {
                return Err(MutationError::Conflict(
                    "an update is already in progress".into(),
                ));
            }
            *progress = OtaSnapshot {
                phase: OtaPhase::Checking,
                last_result: progress.last_result,
                ..OtaSnapshot::default()
            };
        }
        start().inspect_err(|error| self.fail(&error.to_string()))
    }

    pub fn snapshot(&self) -> OtaSnapshot {
        self.lock().clone()
    }

    /// Refuse a restart or boot-slot change while an update owns the slots.
    /// Callers hold the control lock that OTA admission also takes.
    pub fn require_idle(&self) -> Result<(), MutationError> {
        if self.lock().phase.is_busy() {
            return Err(MutationError::Conflict(
                "a firmware update or check is in progress; retry after it finishes".into(),
            ));
        }
        Ok(())
    }

    pub fn set_phase(&self, phase: OtaPhase) {
        self.lock().phase = phase;
    }

    pub fn set_progress(&self, written: u32, total: u32) {
        let mut progress = self.lock();
        progress.bytes_written = written;
        progress.bytes_total = total;
    }

    pub fn set_latest(&self, version: &str) {
        version.clone_into(&mut self.lock().latest_version);
    }

    pub fn set_message(&self, message: &str) {
        message.clone_into(&mut self.lock().message);
    }

    /// Report how an install in this boot ended; one that succeeds restarts
    /// first, and the next boot reads its record instead.
    pub fn set_last_result(&self, result: InstallResult) {
        self.lock().last_result = result;
    }

    pub fn fail(&self, message: &str) {
        log::warn!("OTA update failed: {message}");
        let mut progress = self.lock();
        message.clone_into(&mut progress.message);
        progress.phase = OtaPhase::Failed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_start_is_visible_and_can_be_retried() {
        let progress = OtaProgress::default();
        progress.set_latest("9.0.0");
        let error = MutationError::Unavailable("cannot reserve task".into());
        assert_eq!(progress.start(|| Err(error.clone())), Err(error));
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.phase, OtaPhase::Failed);
        assert_eq!(snapshot.message, "cannot reserve task");
        assert!(snapshot.latest_version.is_empty());
        progress.start(|| Ok(())).unwrap();
        assert!(progress.snapshot().phase.is_busy());
    }

    #[test]
    fn concurrent_start_is_a_conflict_and_preserves_the_owner() {
        let progress = OtaProgress::default();
        progress.start(|| Ok(())).unwrap();
        assert!(matches!(
            progress.start(|| panic!("second worker")),
            Err(MutationError::Conflict(_))
        ));
        assert_eq!(progress.snapshot().phase, OtaPhase::Checking);
    }

    #[test]
    fn installed_image_keeps_the_worker_reserved_until_reboot() {
        let progress = OtaProgress::default();
        progress.start(|| Ok(())).unwrap();
        progress.set_progress(1024, 1024);
        progress.set_latest("9.0.0");
        progress.set_message("Rebooting into the installed image");
        progress.set_phase(OtaPhase::Installed);

        assert!(matches!(
            progress.start(|| panic!("another worker started before reboot")),
            Err(MutationError::Conflict(_))
        ));
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.phase, OtaPhase::Installed);
        assert_eq!((snapshot.bytes_written, snapshot.bytes_total), (1024, 1024));
        assert_eq!(snapshot.latest_version, "9.0.0");
        assert_eq!(snapshot.message, "Rebooting into the installed image");
    }

    #[test]
    fn restarts_wait_for_every_phase_that_owns_the_boot_slots() {
        let progress = OtaProgress::default();
        for phase in [
            OtaPhase::Checking,
            OtaPhase::Downloading,
            OtaPhase::Verifying,
            OtaPhase::Installed,
        ] {
            progress.set_phase(phase);
            let refusal = progress.require_idle().expect_err("busy update");
            assert_eq!(refusal.status(), 409, "{phase:?}");
        }
        for phase in [
            OtaPhase::Idle,
            OtaPhase::UpToDate,
            OtaPhase::Failed,
            OtaPhase::UpdateAvailable,
        ] {
            progress.set_phase(phase);
            assert_eq!(progress.require_idle(), Ok(()), "{phase:?}");
        }
    }

    #[test]
    fn completed_checks_release_the_worker_for_another_request() {
        let progress = OtaProgress::default();
        for phase in [OtaPhase::UpToDate, OtaPhase::UpdateAvailable] {
            progress.start(|| Ok(())).unwrap();
            progress.set_phase(phase);
            assert!(!progress.snapshot().phase.is_busy());
        }
        progress.start(|| Ok(())).unwrap();
    }
}
