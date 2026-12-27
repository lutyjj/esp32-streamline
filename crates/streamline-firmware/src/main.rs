//! The device program: brings up the hardware, the network and the HTTP API, and
//! gives each of them its dependencies. `streamline-core` holds the rules they
//! follow; the other modules here only bind it to ESP-IDF.

#![cfg_attr(
    feature = "qemu",
    allow(dead_code, reason = "the emulator has no radio, codec or I2S")
)]

mod audio;
mod buttons;
mod captive_portal;
mod codec;
mod coredump;
mod device;
mod download;
mod http;
mod i2s;
mod logs;
mod mdns;
mod nvs;
#[cfg(feature = "qemu")]
mod openeth;
mod ota;
mod pins;
mod random;
mod runtime;
mod startup;
mod status_light;
mod supervisor;
mod system;
mod task;
mod tcp;
mod time;
mod wifi;

use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};

use anyhow::{Result, anyhow};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{peripherals::Peripherals, reset},
    nvs::EspDefaultNvsPartition,
};
use streamline_core::{
    auth::DigestAuthenticator, board, boot_health, identity, mode::Mode, restart::Restart,
    setup_network::SetupNetwork, update::progress::OtaProgress,
};

use crate::{
    buttons::Buttons, captive_portal::DnsResponder, device::Device, http::ApiState, mdns::Mdns,
    nvs::ConfigStore, random::EspRandom, status_light::StatusLight, supervisor::Supervisor,
};

fn main() {
    // The HTTP listener outlives `boot`, so a fatal error restarts the device
    // with the server still running instead of tearing it down.
    let mut listener = None;
    match boot(&mut listener) {
        Ok(device) => device.run(),
        Err(error) => {
            log::error!("firmware startup failed: {error:#}");
            reset::restart()
        }
    }
}

/// Never inlined: its variables take most of the main task's stack, which the
/// actions of the buttons need after the boot.
#[inline(never)]
fn boot(listener: &mut Option<http::Listener>) -> Result<Device> {
    // Required by esp-idf-sys to link runtime patches on an ESP-IDF target.
    esp_idf_svc::sys::link_patches();
    // Before anything else logs: this both starts the capture and rescues the
    // previous boot's lines, which a reset leaves in place only until they are
    // written over.
    logs::install();
    // Cache image metadata before HTTP requests can trigger flash verification.
    ota::signing_key_sha256();

    let peripherals = Peripherals::take()?;
    let event_loop = EspSystemEventLoop::take()?;
    let store = ConfigStore::open(EspDefaultNvsPartition::take()?)?;
    let board_catalog = board::builtin_catalog()
        .map_err(|error| anyhow!("invalid built-in board catalog: {error}"))?;
    let board_selection = store.load_board_selection(&board_catalog)?;
    let board = board_selection.board().clone();
    log::info!("using board descriptor '{}'", board.id);
    let persisted = if board_selection.is_resolved() {
        store.load(&board)?
    } else {
        None
    };
    let mut audio_profiles = store.load_audio_profiles(&board)?;
    let mdns_hostname = wifi::mdns_hostname()?;
    // The setup network's credentials exist in every mode: the AP serves them
    // when it runs, and the factory-reset response shows them. Minted once at
    // first boot and kept in NVS for the device's life, so a pre-flashed
    // unit's label stays true; only a full flash erase mints a fresh one.
    let setup_network = SetupNetwork {
        ssid: identity::setup_ssid(&wifi::device_suffix()?),
        password: store.ensure_setup_network_password(&mut EspRandom)?,
    };

    // Finish the HTTP callback registry and route table before any interface
    // accepts connections.
    let listener =
        &*listener.insert(http::bind().map_err(|error| management_startup_error(&store, error))?);
    log::info!("management listener initialized");

    let started = startup::start(
        peripherals,
        event_loop,
        &store,
        &board,
        persisted,
        &setup_network,
    )?;
    let mode = started.mode;
    // A restart before commissioning drops the levels an activation staged but
    // keeps the catalog, whose active profile then names levels not in use.
    audio_profiles.reconcile_active_audio(started.config.audio);
    if mode == Mode::Setup {
        logs::discard_previous();
    }
    let mdns = if mode == Mode::Provisioned {
        start_network_services(&mdns_hostname, &started.config.device_name)
    } else {
        None
    };
    let status_light = StatusLight::new(&board).unwrap_or_else(|error| {
        log::warn!("status light unavailable: {error:#}");
        StatusLight::default()
    });
    let buttons = Buttons::new(&board).unwrap_or_else(|error| {
        log::warn!("buttons unavailable: {error:#}");
        Buttons::default()
    });

    let state = Arc::new(ApiState {
        control: Mutex::new(()),
        restart: Restart::default(),
        mode,
        hostname: identity::local_hostname(&mdns_hostname),
        config: Arc::new(Mutex::new(started.config)),
        audio_profiles: Arc::new(Mutex::new(audio_profiles)),
        board_catalog: Arc::new(board_catalog),
        board: Arc::new(board),
        ota: Arc::new(OtaProgress::new(ota::last_install_result(&store))),
        store: Arc::new(Mutex::new(store)),
        stream: started.audio.stream,
        key_verifier: started.key_verifier,
        codec: started.audio.codec,
        analog_passthrough: Arc::new(Mutex::new(started.audio.analog_passthrough)),
        mdns,
        health: started.health,
        setup_network,
        auth: Mutex::new(DigestAuthenticator::default()),
    });
    boot_health::start(
        mode,
        || http::start(listener, Arc::clone(&state), started.setup_address),
        http::probe,
        ota::mark_current_valid,
    )
    .map_err(|error| management_startup_error(&state.lock_store(), error))?;
    log::info!(
        "main task stack minimum free: {} bytes",
        task::lowest_free_stack()
    );
    log::info!("console ready");
    Ok(Device {
        state,
        buttons,
        status_light,
        supervisor: Supervisor::new(started.link),
        _station_events: started.station_events,
        _dns_responder: started.setup_address.and_then(start_captive_portal),
    })
}

/// What only a device on its home network needs: the time, and its name there.
fn start_network_services(hostname: &str, device_name: &str) -> Option<Arc<Mutex<Mdns>>> {
    if let Err(error) = time::start() {
        log::warn!("SNTP initialization failed: {error:#}");
    }
    Mdns::start(hostname, device_name)
        .inspect_err(|error| log::warn!("mDNS start failed: {error:#}"))
        .ok()
        .map(|mdns| Arc::new(Mutex::new(mdns)))
}

fn start_captive_portal(address: Ipv4Addr) -> Option<DnsResponder> {
    let responder = DnsResponder::start(address)
        .inspect_err(|error| log::warn!("setup DNS responder unavailable: {error:#}"))
        .ok()?;
    log::info!("setup captive portal ready at http://{address}/");
    Some(responder)
}

fn management_startup_error(store: &ConfigStore, error: anyhow::Error) -> anyhow::Error {
    let _ = store.save_last_ota(&format!(
        "v{}: management startup failed: {error:#}",
        env!("CARGO_PKG_VERSION")
    ));
    error
}
