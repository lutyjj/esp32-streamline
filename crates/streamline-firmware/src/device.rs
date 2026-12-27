//! The device after its boot. The main task runs everything here that repeats,
//! because each task of its own would hold a stack for good.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use esp_idf_svc::{
    eventloop::{EspSubscription, System},
    hal::reset,
};

use crate::{
    buttons::Buttons, captive_portal::DnsResponder, http::ApiState, status_light::StatusLight,
    supervisor::Supervisor,
};

pub struct Device {
    pub state: Arc<ApiState>,
    pub buttons: Buttons,
    pub status_light: StatusLight,
    pub supervisor: Supervisor,
    pub _station_events: Option<EspSubscription<'static, System>>,
    pub _dns_responder: Option<DnsResponder>,
}

impl Device {
    /// The cadence that [`Buttons`] debounces at.
    const TICK: Duration = Duration::from_millis(20);
    const SUPERVISION_INTERVAL: Duration = Duration::from_secs(1);
    /// How long a client has to receive the answer that announces a restart.
    const RESTART_DELAY: Duration = Duration::from_millis(500);

    pub fn run(mut self) -> ! {
        let started = Instant::now();
        let mut supervise_at = Self::SUPERVISION_INTERVAL;
        while !self.state.restart.is_pending() {
            std::thread::sleep(Self::TICK);
            let now = started.elapsed();
            self.buttons.poll(&self.state);
            self.status_light.render(&self.state, now);
            if now >= supervise_at {
                supervise_at = now + Self::SUPERVISION_INTERVAL;
                self.supervisor.tick(&self.state, now);
            }
        }
        std::thread::sleep(Self::RESTART_DELAY);
        reset::restart()
    }
}
