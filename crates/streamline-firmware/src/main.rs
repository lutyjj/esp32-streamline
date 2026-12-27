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
mod main_loop;
mod mdns;
mod nvs;
#[cfg(feature = "qemu")]
mod openeth;
mod ota;
mod pins;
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
    board::{self, Board},
    boot_health, identity,
    mode::Mode,
    restart::Restart,
    setup_network::SetupNetwork,
    state::ResolvedState,
    update::progress::OtaProgress,
};

use crate::{
    buttons::Buttons, device::Device, main_loop::MainLoop, mdns::Mdns, nvs::ConfigStore,
    status_light::StatusLight, supervisor::Supervisor,
};

fn main() {
    // The HTTP listener outlives `boot`, so a fatal error restarts the device
    // with the server still running instead of tearing it down.
    let mut listener = None;
    match boot(&mut listener) {
        Ok(main_loop) => main_loop.run(),
        Err(error) => {
            log::error!("firmware startup failed: {error:#}");
            reset::restart()
        }
    }
}

/// Never inlined: its variables would stay on the main task's stack, which the
/// button actions need after the boot.
#[inline(never)]
fn boot(listener: &mut Option<http::Listener>) -> Result<MainLoop> {
    // Required by esp-idf-sys to link runtime patches on an ESP-IDF target.
    esp_idf_svc::sys::link_patches();
    // Before anything else logs: this both starts the capture and rescues the
    // previous boot's lines, which a reset leaves in place only until they are
    // written over.
    logs::install();
    // Cache image metadata before HTTP requests can trigger flash verification.
    ota::signing_key_sha256();

    let store = ConfigStore::open(EspDefaultNvsPartition::take()?)?;
    let board_catalog = board::builtin_catalog()
        .map_err(|error| anyhow!("invalid built-in board catalog: {error}"))?;
    let stored = store.load(&board_catalog)?;
    // Finish the HTTP callback registry and route table before any interface
    // accepts connections.
    let listener =
        &*listener.insert(http::bind().map_err(|error| management_startup_error(&store, error))?);
    log::info!("management listener initialized");

    let main_loop = start_device(store, board_catalog, stored)?;
    let device = &main_loop.device;
    boot_health::start(
        device.mode,
        || http::start(listener, Arc::clone(device)),
        http::probe,
        ota::mark_current_valid,
    )
    .map_err(|error| management_startup_error(&device.lock_store(), error))?;
    log::info!(
        "main task stack minimum free: {} bytes",
        task::lowest_free_stack()
    );
    log::info!("console ready");
    Ok(main_loop)
}

/// Never inlined: its variables take a third of the main task's stack, which
/// reading the stored state and confirming the image need for themselves.
#[inline(never)]
fn start_device(
    store: ConfigStore,
    board_catalog: Vec<Board>,
    stored: ResolvedState,
) -> Result<MainLoop> {
    let ResolvedState {
        board,
        config,
        profiles: mut audio_profiles,
    } = stored;
    log::info!("using board descriptor '{}'", board.id);
    let mdns_hostname = wifi::mdns_hostname()?;
    // The setup network's credentials exist in every mode: the AP serves them
    // when it runs, and the factory-reset response shows them. Minted once at
    // first boot and kept in NVS for the device's life, so a pre-flashed
    // unit's label stays true; only a full flash erase mints a fresh one. The
    // radio is still off, so the entropy is what the bootloader gathered.
    let setup_network = SetupNetwork {
        ssid: identity::setup_ssid(&wifi::device_suffix()?),
        password: store.ensure_setup_network_password()?,
    };

    let started = startup::start(
        Peripherals::take()?,
        EspSystemEventLoop::take()?,
        &store,
        &board,
        config,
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

    let device = Arc::new(Device {
        control: Mutex::new(()),
        restart: Restart::default(),
        mode,
        hostname: identity::local_hostname(&mdns_hostname),
        config: Mutex::new(started.config),
        audio_profiles: Mutex::new(audio_profiles),
        board_catalog,
        board,
        ota: Arc::new(OtaProgress::new(ota::last_install_result(&store))),
        store: Arc::new(Mutex::new(store)),
        stream: started.audio.stream,
        key_verifier: started.key_verifier,
        codec: started.audio.codec,
        analog_passthrough: Mutex::new(started.audio.analog_passthrough),
        mdns,
        health: started.health,
        setup_network,
        setup_address: started.setup_address,
    });
    if let Some(address) = started.setup_address {
        start_captive_portal(address);
    }
    Ok(MainLoop {
        device,
        buttons,
        status_light,
        supervisor: Supervisor::new(started.link),
        _station_events: started.station_events,
    })
}

/// What only a device on its home network needs: the time, and its name there.
fn start_network_services(hostname: &str, device_name: &str) -> Option<Mutex<Mdns>> {
    if let Err(error) = time::start() {
        log::warn!("SNTP initialization failed: {error:#}");
    }
    Mdns::start(hostname, device_name)
        .inspect_err(|error| log::warn!("mDNS start failed: {error:#}"))
        .ok()
        .map(Mutex::new)
}

fn start_captive_portal(address: Ipv4Addr) {
    match captive_portal::start(address) {
        Ok(()) => log::info!(
            "setup captive portal ready at {}",
            captive_portal::console_url(address)
        ),
        Err(error) => log::warn!("setup DNS responder unavailable: {error:#}"),
    }
}

fn management_startup_error(store: &ConfigStore, error: anyhow::Error) -> anyhow::Error {
    let _ = store.save_last_ota(&format!(
        "v{}: management startup failed: {error:#}",
        env!("CARGO_PKG_VERSION")
    ));
    error
}
