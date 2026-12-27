//! QEMU: emulated Ethernet, no radio and no audio hardware to probe. The board
//! never depends on this module; deleting it and the `qemu` feature leaves the
//! hardware image untouched.

use anyhow::Result;
use esp_idf_svc::{eventloop::EspSystemEventLoop, hal::peripherals::Peripherals};
use streamline_core::{
    board::Board,
    config::RuntimeConfig,
    health::{BootFacts, HealthReport},
    mode::Mode,
    recovery,
    setup_network::SetupNetwork,
};

use super::Startup;
use crate::{audio::Audio, nvs::ConfigStore, openeth};

pub fn start(
    peripherals: Peripherals,
    event_loop: EspSystemEventLoop,
    _store: &ConfigStore,
    board: &Board,
    persisted: Option<RuntimeConfig>,
    // No radio under emulation; the credentials still exist for the API.
    _setup_network: &SetupNetwork,
) -> Result<Startup> {
    let link = openeth::start(peripherals.mac, event_loop)?;
    let mut setup_address = None;
    let (mode, config, audio, health) = if let Some(config) = persisted {
        // No I2S or codec exists under emulation, and a probe against missing
        // hardware stalls instead of failing fast, so emulated boots skip audio
        // and surface the fault through health.
        let reason = "audio capture is not emulated";
        let health = HealthReport::assess(&BootFacts {
            audio: Some(Err(reason.to_owned())),
            bridge_configured: !config.target_host.is_empty(),
            board_name: board.name.clone(),
        });
        log::info!(
            "StreamLine provisioned; startup health: {:?}",
            health.status
        );
        let audio = Audio::without_codec(&config, reason);
        (Mode::Provisioned, config, audio, health)
    } else {
        log::info!("setup console started");
        // The one emulated network stands in for the setup network too.
        setup_address = Some(link.netif().get_ip_info()?.ip);
        let config = recovery::setup_baseline(board, None);
        (
            Mode::Setup,
            config,
            Audio::default(),
            HealthReport::healthy(),
        )
    };
    Ok(Startup {
        link,
        mode,
        config,
        audio,
        health,
        setup_address,
        key_verifier: None,
        station_events: None,
    })
}
