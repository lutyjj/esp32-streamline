//! One-way request for a restart, which the device's main loop carries out.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Restart {
    pending: AtomicBool,
}

impl Restart {
    /// Admit an automatic restart only while no request, OTA worker or restart
    /// owns the device; the caller tries again later. OTA admission must use the
    /// same control mutex. `prepare` runs under that mutex, so it must not call
    /// the management HTTP server.
    pub fn request_when_idle<E>(
        &self,
        control: &Mutex<()>,
        ota: &crate::update::progress::OtaProgress,
        prepare: impl FnOnce() -> Result<(), E>,
    ) -> Result<bool, E> {
        let Ok(_control) = control.try_lock() else {
            return Ok(false);
        };
        if self.is_pending() || ota.require_idle().is_err() {
            return Ok(false);
        }
        prepare()?;
        self.request();
        Ok(true)
    }

    pub fn request(&self) {
        self.pending.store(true, Ordering::Release);
    }

    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::progress::{OtaPhase, OtaProgress};

    #[test]
    fn automatic_restart_defers_to_every_active_ota_phase() {
        for phase in [
            OtaPhase::Checking,
            OtaPhase::Downloading,
            OtaPhase::Verifying,
            OtaPhase::Installed,
        ] {
            let restart = Restart::default();
            let ota = OtaProgress::default();
            ota.set_phase(phase);
            assert_eq!(
                restart.request_when_idle(&Mutex::new(()), &ota, || -> Result<(), ()> {
                    panic!("active OTA must prevent slot confirmation");
                }),
                Ok(false)
            );
            assert!(!restart.is_pending());
        }
    }

    #[test]
    fn automatic_restart_defers_to_a_running_request() {
        let control = Mutex::new(());
        let restart = Restart::default();
        let request = control.lock().unwrap();
        assert_eq!(
            restart.request_when_idle(&control, &OtaProgress::default(), || -> Result<(), ()> {
                panic!("a running request must prevent slot confirmation");
            }),
            Ok(false)
        );
        drop(request);
        assert!(!restart.is_pending());
    }

    #[test]
    fn confirmation_and_restart_reservation_hold_the_control_lock() {
        let control = Mutex::new(());
        let restart = Restart::default();
        let ota = OtaProgress::default();
        assert_eq!(
            restart.request_when_idle(&control, &ota, || {
                assert!(control.try_lock().is_err());
                assert!(!restart.is_pending());
                Ok::<(), ()>(())
            }),
            Ok(true)
        );
        assert!(restart.is_pending());
        assert!(control.try_lock().is_ok());
        assert_eq!(
            restart.request_when_idle(&control, &ota, || Err("must not run")),
            Ok(false)
        );
    }

    #[test]
    fn failed_confirmation_leaves_restart_available_for_retry() {
        let control = Mutex::new(());
        let restart = Restart::default();
        let ota = OtaProgress::default();
        assert_eq!(
            restart.request_when_idle(&control, &ota, || Err("flash failure")),
            Err("flash failure")
        );
        assert!(!restart.is_pending());
        assert_eq!(
            restart.request_when_idle(&control, &ota, || Ok::<(), ()>(())),
            Ok(true)
        );
    }
}
