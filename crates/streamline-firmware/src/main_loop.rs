//! What the main task does after the boot. It runs everything here that repeats,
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
    buttons::Buttons, captive_portal::DnsResponder, device::Device, status_light::StatusLight,
    supervisor::Supervisor,
};

pub struct MainLoop {
    pub device: Arc<Device>,
    pub buttons: Buttons,
    pub status_light: StatusLight,
    pub supervisor: Supervisor,
    pub _station_events: Option<EspSubscription<'static, System>>,
    pub _dns_responder: Option<DnsResponder>,
}

impl MainLoop {
    /// The cadence that [`Buttons`] debounces at.
    const TICK: Duration = Duration::from_millis(20);
    const SUPERVISION_INTERVAL: Duration = Duration::from_secs(1);
    /// How long a client has to receive the answer that announces a restart.
    const RESTART_DELAY: Duration = Duration::from_millis(500);

    pub fn run(mut self) -> ! {
        let started = Instant::now();
        let mut supervise_at = Self::SUPERVISION_INTERVAL;
        while !self.device.restart.is_pending() {
            std::thread::sleep(Self::TICK);
            let now = started.elapsed();
            self.buttons.poll(&self.device);
            self.status_light.render(&self.device, now);
            if now >= supervise_at {
                supervise_at = now + Self::SUPERVISION_INTERVAL;
                self.supervisor.tick(&self.device, now);
            }
        }
        std::thread::sleep(Self::RESTART_DELAY);
        reset::restart()
    }
}
