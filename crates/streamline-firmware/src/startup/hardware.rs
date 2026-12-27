//! The board: joins the home network with the audio running, or opens the setup
//! network.

use std::sync::Arc;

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
use crate::{
    audio::{self, Audio},
    buttons,
    nvs::ConfigStore,
    tcp::{TargetAddress, TlsKeyVerifier},
    wifi,
};

pub fn start(
    peripherals: Peripherals,
    event_loop: EspSystemEventLoop,
    store: &ConfigStore,
    board: &Board,
    persisted: Option<RuntimeConfig>,
    setup_network: &SetupNetwork,
) -> Result<Startup> {
    let station_events = Some(wifi::observe_station_events(&event_loop)?);
    let mut link = wifi::create(peripherals.modem, event_loop)?;
    let joined = persisted.map(|config| (wifi::connect_station(&mut link, &config), config));
    let (mode, config, audio, health) = match joined {
        // A reachable management plane keeps this boot provisioned.
        // Audio faults surface through health; bridge DNS belongs to the
        // reconnecting sender and cannot disable its task at boot.
        Some((Ok(()), config)) => {
            let target = configured_target(&config).unwrap_or_else(|error| {
                log::warn!(
                    "TCP target configuration failed: {error:#}; \
                         staying provisioned without a stream"
                );
                None
            });
            let (audio, result) =
                audio::start(peripherals.i2c0, peripherals.i2s0, board, &config, target);
            if let Err(reason) = &result {
                log::warn!("{reason}; staying provisioned so the fault is reachable");
            }
            let health = HealthReport::assess(&BootFacts {
                audio: Some(result),
                bridge_configured: !config.target_host.is_empty(),
                board_name: board.name.clone(),
            });
            log::info!(
                "StreamLine provisioned; startup health: {:?}",
                health.status
            );
            (Mode::Provisioned, config, audio, health)
        }
        Some((Err(error), config)) => {
            let failure = wifi::join_failure().map_or("unclassified", |f| f.as_str());
            let reason = format!("Wi-Fi station connection failed ({failure}): {error:#}");
            log::warn!("{reason}; opening setup AP");
            note_fallback(store, &reason);
            let audio = audio::start_local_output(peripherals.i2c0, board, &config);
            open_setup_network(&mut link, setup_network, board, Some(&config))?;
            let config = recovery::setup_baseline(board, Some(config));
            (Mode::Recovery, config, audio, HealthReport::healthy())
        }
        None => {
            open_setup_network(&mut link, setup_network, board, None)?;
            let config = recovery::setup_baseline(board, None);
            // Nothing to check until the device reaches the home network.
            (
                Mode::Setup,
                config,
                Audio::default(),
                HealthReport::healthy(),
            )
        }
    };
    let setup_address = if mode == Mode::Provisioned {
        None
    } else {
        let address = wifi::access_point_address();
        if address.is_none() {
            log::warn!("setup AP address unavailable; captive portal disabled");
        }
        address
    };
    Ok(Startup {
        link,
        mode,
        config,
        audio,
        health: Arc::new(health),
        setup_address,
        key_verifier: Some(Arc::new(TlsKeyVerifier)),
        station_events,
    })
}

/// Persist why this boot fell back to the setup AP, tagged with the running
/// version so a post-rollback reading still tells which image failed.
/// Best-effort: diagnostics must never take the boot down.
fn note_fallback(store: &ConfigStore, reason: &str) {
    let note = format!("v{}: {reason}", env!("CARGO_PKG_VERSION"));
    if let Err(error) = store.save_last_fallback(&note) {
        log::warn!("could not persist fallback reason: {error:#}");
    }
}

/// The stream target for a provisioned boot: `None` when no bridge is
/// configured yet, so capture runs without a network task.
fn configured_target(config: &RuntimeConfig) -> Result<Option<TargetAddress>> {
    if config.target_host.is_empty() {
        return Ok(None);
    }
    TargetAddress::from_config(config).map(Some)
}

fn open_setup_network(
    wifi: &mut wifi::Link,
    setup_network: &SetupNetwork,
    board: &Board,
    persisted: Option<&RuntimeConfig>,
) -> Result<()> {
    // The physical-presence escape hatch: the board's first button, held
    // while power is applied, starts this boot's AP open — for the owner
    // whose label wore off or note went missing. Sampled before the AP
    // starts, and only for this boot.
    let protection = if buttons::setup_override_held(board) {
        wifi::ApProtection::OpenThisBoot
    } else {
        wifi::ApProtection::Wpa2
    };
    // A provisioned device that fell back runs the station beside the AP so it
    // can rejoin its home network on its own; a first-run device is AP-only.
    match persisted {
        Some(config) => wifi::start_recovery_ap(wifi, setup_network, protection, config)?,
        None => wifi::start_setup_ap(wifi, setup_network, protection)?,
    }
    log::info!(
        "setup network ready: SSID \"{}\"; join it and open http://192.168.71.1/",
        setup_network.ssid
    );
    // The one place a DIY build reads its setup password: `espflash monitor`
    // and the WebFlasher's log view show it, and the API-served log does not.
    log::info!(
        target: streamline_core::logs::SERIAL_ONLY,
        "setup network password: \"{}\"",
        setup_network.password
    );
    if protection == wifi::ApProtection::OpenThisBoot {
        log::warn!(
            "setup network is OPEN for this boot: a button was held at power-on; \
             the next restart protects it again"
        );
    }
    Ok(())
}
