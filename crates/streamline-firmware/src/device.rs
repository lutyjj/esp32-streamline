//! The running device as everything that controls it shares it: the API, the
//! buttons, the status light and the supervisor.

mod audio;
mod settings;

use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex, MutexGuard},
};

use streamline_core::{
    analog_passthrough::AnalogPassthroughState,
    board::Board,
    config::RuntimeConfig,
    health::HealthReport,
    indicator::{self, IndicatorState},
    mode::Mode,
    profiles::AudioProfileCatalog,
    restart::Restart,
    setup_network::SetupNetwork,
    stream::StreamStatus,
    transport::KeyVerifier,
    update::progress::OtaProgress,
};

use crate::{codec::DeviceCodec, mdns::Mdns, nvs::ConfigStore};

pub struct Device {
    /// Serializes complete control operations across HTTP and physical buttons.
    pub control: Mutex<()>,
    pub restart: Restart,
    pub mode: Mode,
    pub hostname: String,
    pub board_catalog: Vec<Board>,
    pub board: Board,
    pub config: Mutex<RuntimeConfig>,
    pub audio_profiles: Mutex<AudioProfileCatalog>,
    pub store: Arc<Mutex<ConfigStore>>,
    pub stream: Option<Arc<StreamStatus>>,
    pub key_verifier: Option<Box<dyn KeyVerifier>>,
    /// Live codec control for immediate audio and local-output changes. It also
    /// stays available in network recovery when persisted local output is on.
    pub codec: Option<Mutex<DeviceCodec<'static>>>,
    pub analog_passthrough: Mutex<AnalogPassthroughState>,
    pub mdns: Option<Mutex<Mdns>>,
    pub ota: Arc<OtaProgress>,
    /// The startup health verdict, assembled once at boot (see [`streamline_core::health`]).
    pub health: HealthReport,
    /// The setup network's credentials, loaded at boot (see
    /// [`streamline_core::setup_network`]). Stable for the device's life; the API shows
    /// them only in the factory-reset response.
    pub setup_network: SetupNetwork,
    /// The device's address on its own setup network, while that runs.
    pub setup_address: Option<Ipv4Addr>,
}

/// The espidf target's panic strategy is `abort`, so a panic resets the device
/// instead of unwinding and no lock is ever observed poisoned. These accessors
/// therefore unwrap, and no path answers a 500 that only unwinding could
/// produce.
impl Device {
    pub fn lock_control(&self) -> MutexGuard<'_, ()> {
        self.control.lock().expect("control lock poisoned")
    }

    /// The control lock when no request holds it. The main loop never waits for
    /// a request, which can take seconds to answer a slow client.
    pub fn try_lock_control(&self) -> Option<MutexGuard<'_, ()>> {
        self.control.try_lock().ok()
    }

    pub fn lock_config(&self) -> MutexGuard<'_, RuntimeConfig> {
        self.config.lock().expect("configuration lock poisoned")
    }

    pub fn lock_audio_profiles(&self) -> MutexGuard<'_, AudioProfileCatalog> {
        self.audio_profiles
            .lock()
            .expect("audio profile lock poisoned")
    }

    pub fn lock_store(&self) -> MutexGuard<'_, ConfigStore> {
        self.store
            .lock()
            .expect("configuration store lock poisoned")
    }

    pub fn lock_analog_passthrough(&self) -> MutexGuard<'_, AnalogPassthroughState> {
        self.analog_passthrough
            .lock()
            .expect("analog passthrough lock poisoned")
    }

    /// What the status light shows, and the status answer names.
    pub fn indicator(&self) -> IndicatorState {
        indicator::select(
            self.mode,
            self.health.status,
            self.stream.as_ref().is_some_and(|stream| stream.playing()),
        )
    }
}
