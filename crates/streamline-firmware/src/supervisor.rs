//! What the running device checks once per second: its network link, its audio
//! memory and its automatic updates.

use std::{convert::Infallible, sync::Arc, time::Duration};

use streamline_core::{
    boot_health,
    mode::Mode,
    reconnect::{self, LinkAction, LinkSupervisor, RecoveryAction, RecoverySupervisor},
    update::AutoUpdateTimer,
};

#[cfg(feature = "qemu")]
use crate::openeth as network;
#[cfg(not(feature = "qemu"))]
use crate::wifi as network;
use crate::{
    http::{self, ApiState},
    ota,
};

pub struct Supervisor {
    link: network::Link,
    provisioned: LinkSupervisor,
    recovery: RecoverySupervisor,
    updates: AutoUpdateTimer,
}

impl Supervisor {
    pub fn new(link: network::Link) -> Self {
        Self {
            link,
            provisioned: LinkSupervisor::default(),
            recovery: RecoverySupervisor::default(),
            updates: AutoUpdateTimer::default(),
        }
    }

    pub fn tick(&mut self, state: &ApiState, now: Duration) {
        match state.mode {
            Mode::Setup => {}
            Mode::Provisioned => self.supervise_provisioned(state, now),
            Mode::Recovery => self.supervise_recovery(state, now),
        }
    }

    fn supervise_provisioned(&mut self, state: &ApiState, now: Duration) {
        let connected = network::is_connected(&self.link);
        match self.provisioned.tick(now, connected) {
            LinkAction::Wait => {}
            LinkAction::Retry => network::reconnect(&mut self.link),
            // Boot retries the saved network and falls back to recovery
            // while it stays absent. Startup already confirmed the image.
            LinkAction::Restart => {
                if restart_when_idle(state) {
                    log::warn!(
                        "Wi-Fi lost for {} s; restarting to fall back to the setup network",
                        reconnect::RECOVERY_AFTER.as_secs()
                    );
                }
                return;
            }
        }
        if state
            .stream
            .as_ref()
            .is_some_and(|stream| stream.restart_needed())
        {
            if restart_when_idle(state) {
                log::warn!("audio queue memory stayed unavailable; restarting");
            }
            return;
        }
        self.update_when_due(state, now);
    }

    fn update_when_due(&mut self, state: &ApiState, now: Duration) {
        let Some(_control) = state.try_lock_control() else {
            return;
        };
        let schedule = state.lock_config().auto_update_schedule;
        let audio_idle = !state.stream.as_ref().is_some_and(|stream| stream.playing());
        if state.restart.is_pending() || !self.updates.take_due(now, schedule, audio_idle) {
            return;
        }
        log::info!("automatic firmware update check started");
        if let Err(error) = ota::spawn_update(
            Arc::clone(&state.ota),
            Arc::clone(&state.store),
            ota::Source::LatestRelease,
            state.stream.clone(),
        ) {
            log::warn!("automatic firmware update check could not start: {error:#}");
            self.updates.start_failed(now);
        }
    }

    /// A device that fell back to recovery keeps its setup AP up while it
    /// retries the saved Wi-Fi. Once the home network answers, confirm the
    /// running slot (reaching it proves the image boots) and reboot into the
    /// normal provisioned path, which brings up audio, mDNS, and the stream.
    /// Confirming before the reboot keeps a transient outage right after an OTA
    /// from tripping the pending-verify rollback.
    fn supervise_recovery(&mut self, state: &ApiState, now: Duration) {
        let connected = network::is_connected(&self.link);
        match self.recovery.tick(now, connected) {
            RecoveryAction::Wait => return,
            RecoveryAction::Retry => {
                log::info!("recovery: retrying the saved Wi-Fi");
                network::reconnect(&mut self.link);
                return;
            }
            // The probes would only take memory from a running update.
            RecoveryAction::Rejoin if state.ota.require_idle().is_err() => return,
            RecoveryAction::Rejoin => {}
        }
        if let Err(error) = boot_health::PROBES.into_iter().try_for_each(http::probe) {
            log::warn!("recovery: management probe failed: {error:#}");
            return;
        }
        match state
            .restart
            .request_when_idle(&state.control, &state.ota, ota::mark_current_valid)
        {
            Ok(true) => log::info!("recovery: rejoining the saved network"),
            Ok(false) => {}
            Err(error) => log::warn!("recovery: slot confirmation failed: {error:#}"),
        }
    }
}

/// Request a restart unless a request, an update or another restart owns the
/// device.
fn restart_when_idle(state: &ApiState) -> bool {
    let admitted = state
        .restart
        .request_when_idle(&state.control, &state.ota, || Ok::<_, Infallible>(()));
    matches!(admitted, Ok(true))
}
