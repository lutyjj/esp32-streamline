//! Brings up the network and the audio, and settles the mode of this boot. The
//! hardware and the emulator differ here and nowhere after it.

#[cfg(feature = "qemu")]
mod emulator;
#[cfg(not(feature = "qemu"))]
mod hardware;

use std::{net::Ipv4Addr, sync::Arc};

use esp_idf_svc::eventloop::{EspSubscription, System};
use streamline_core::{
    config::RuntimeConfig, health::HealthReport, mode::Mode, transport::KeyVerifier,
};

use crate::audio::Audio;

#[cfg(feature = "qemu")]
pub(crate) use crate::openeth as network;
#[cfg(not(feature = "qemu"))]
pub(crate) use crate::wifi as network;
#[cfg(feature = "qemu")]
pub use emulator::start;
#[cfg(not(feature = "qemu"))]
pub use hardware::start;

pub struct Startup {
    pub link: network::Link,
    pub mode: Mode,
    pub config: RuntimeConfig,
    pub audio: Audio,
    pub health: Arc<HealthReport>,
    /// The device's address on its own setup network, while that runs.
    pub setup_address: Option<Ipv4Addr>,
    pub key_verifier: Option<Arc<dyn KeyVerifier>>,
    /// Logs why the station loses its network, for as long as it lives.
    pub station_events: Option<EspSubscription<'static, System>>,
}
