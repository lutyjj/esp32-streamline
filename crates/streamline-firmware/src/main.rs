//! The device program: brings up the hardware, the network and the HTTP API, and
//! gives each of them its dependencies. `streamline-core` holds the rules they
//! follow; the other modules here only bind it to ESP-IDF.

#![cfg_attr(
    feature = "qemu",
    allow(dead_code, reason = "the emulator has no radio, codec or I2S")
)]

mod buttons;
mod captive_portal;
mod codec;
mod coredump;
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
mod status_light;
mod supervisor;
mod system;
mod task;
mod tcp;
mod time;
mod wifi;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::Result;
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{peripherals::Peripherals, reset},
    nvs::EspDefaultNvsPartition,
};
#[cfg(not(feature = "qemu"))]
use esp_idf_svc::{
    eventloop::{EspSubscription, System},
    hal::{i2c::I2C0, i2s::I2S0},
};
#[cfg(not(feature = "qemu"))]
use streamline_core::analog_passthrough::AnalogPassthroughRoute;
use streamline_core::{
    analog_passthrough::AnalogPassthroughState,
    board::{self, Board},
    config::RuntimeConfig,
    health::{BootFacts, HealthReport},
    identity,
    mode::Mode,
    recovery,
    restart::Restart,
    setup_network::SetupNetwork,
    stream,
    transport::KeyVerifier,
    update,
};

use crate::{
    buttons::Buttons, http::ApiState, mdns::Mdns, nvs::ConfigStore, random::EspRandom,
    status_light::StatusLight, supervisor::Supervisor,
};
#[cfg(not(feature = "qemu"))]
use crate::{
    captive_portal::DnsResponder,
    i2s::Capture,
    pins::{AudioPins, I2cBusPins},
    tcp::{TargetAddress, TlsKeyVerifier},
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
    #[cfg(not(feature = "qemu"))]
    let wifi_events = wifi::observe_station_events(&event_loop)?;
    let store = Arc::new(Mutex::new(ConfigStore::open(
        EspDefaultNvsPartition::take()?,
    )?));
    let board_catalog = Arc::new(
        board::builtin_catalog()
            .map_err(|error| anyhow::anyhow!("invalid built-in board catalog: {error}"))?,
    );
    let board_selection = store
        .lock()
        .map_err(|_| anyhow::anyhow!("configuration lock poisoned"))?
        .load_board_selection(&board_catalog)?;
    let board = Arc::new(board_selection.board().clone());
    log::info!("using board descriptor '{}'", board.id);
    let persisted = if board_selection.is_resolved() {
        store
            .lock()
            .map_err(|_| anyhow::anyhow!("configuration lock poisoned"))?
            .load(board.as_ref())?
    } else {
        None
    };
    let mut audio_profiles = store
        .lock()
        .map_err(|_| anyhow::anyhow!("configuration lock poisoned"))?
        .load_audio_profiles(board.as_ref())?;
    let mdns_hostname = wifi::mdns_hostname()?;
    let local_hostname = identity::local_hostname(&mdns_hostname);
    // The setup network's credentials exist in every mode: the AP serves them
    // when it runs, and the factory-reset response shows them. Minted once at
    // first boot and kept in NVS for the device's life, so a pre-flashed
    // unit's label stays true; only a full flash erase mints a fresh one.
    let setup_network = SetupNetwork {
        ssid: identity::setup_ssid(&wifi::device_suffix()?),
        password: store
            .lock()
            .map_err(|_| anyhow::anyhow!("configuration lock poisoned"))?
            .ensure_setup_network_password(&mut EspRandom)?,
    };

    // Finish the HTTP callback registry and route table before any interface
    // accepts connections.
    let listener =
        &*listener.insert(http::bind().map_err(|error| management_startup_error(&store, error))?);
    log::info!("management listener initialized");

    // The network is the one seam between the hardware image and the QEMU
    // image; exactly one `network_boot` variant below compiles into each,
    // and nothing after this call knows which network the device is on.
    let (network, (mode, config, stream, codec, analog_passthrough, health)) = network_boot(
        peripherals,
        event_loop,
        &store,
        &board,
        persisted,
        &setup_network,
    )?;
    // A restart before commissioning drops the levels an activation staged but
    // keeps the catalog, whose active profile then names levels not in use.
    audio_profiles.reconcile_active_audio(config.audio);

    if mode == Mode::Setup {
        logs::discard_previous();
    }
    if mode == Mode::Provisioned
        && let Err(error) = time::start()
    {
        log::warn!("SNTP initialization failed: {error:#}");
    }

    let mdns = if mode == Mode::Provisioned {
        match Mdns::start(&mdns_hostname, &config.device_name) {
            Ok(mdns) => Some(Arc::new(Mutex::new(mdns))),
            Err(error) => {
                log::warn!("mDNS start failed: {error:#}");
                None
            }
        }
    } else {
        None
    };

    #[cfg(not(feature = "qemu"))]
    let key_verifier = Some(Arc::new(TlsKeyVerifier) as Arc<dyn KeyVerifier>);
    #[cfg(feature = "qemu")]
    let key_verifier: Option<Arc<dyn KeyVerifier>> = None;
    let last_install = ota::last_install_result(&store);
    let state = Arc::new(ApiState {
        control: Mutex::new(()),
        restart: Restart::default(),
        mode,
        hostname: local_hostname,
        config: Arc::new(Mutex::new(config)),
        audio_profiles: Arc::new(Mutex::new(audio_profiles)),
        board_catalog,
        board,
        store,
        stream,
        key_verifier,
        codec,
        analog_passthrough: Arc::new(Mutex::new(analog_passthrough)),
        mdns,
        ota: Arc::new(update::progress::OtaProgress::new(last_install)),
        health,
        setup_network,
        auth: Mutex::new(streamline_core::auth::DigestAuthenticator::default()),
    });
    #[cfg(not(feature = "qemu"))]
    let captive_portal_address = match mode {
        Mode::Setup | Mode::Recovery => {
            if let Some(address) = wifi::access_point_address() {
                Some(address)
            } else {
                log::warn!("setup AP address unavailable; captive portal disabled");
                None
            }
        }
        Mode::Provisioned => None,
    };
    #[cfg(feature = "qemu")]
    let captive_portal_address = None;
    let status_light = StatusLight::new(&state.board).unwrap_or_else(|error| {
        log::warn!("status light unavailable: {error:#}");
        StatusLight::default()
    });
    let buttons = Buttons::new(&state.board).unwrap_or_else(|error| {
        log::warn!("buttons unavailable: {error:#}");
        Buttons::default()
    });
    streamline_core::boot_health::start(
        mode,
        || http::start(listener, Arc::clone(&state), captive_portal_address),
        http::probe,
        ota::mark_current_valid,
    )
    .map_err(|error| management_startup_error(&state.store, error))?;
    log::info!("console ready");
    #[cfg(not(feature = "qemu"))]
    let dns_responder = match captive_portal_address {
        Some(address) => match DnsResponder::start(address) {
            Ok(responder) => {
                log::info!("setup captive portal ready at http://{address}/");
                Some(responder)
            }
            Err(error) => {
                log::warn!("setup DNS responder unavailable: {error:#}");
                None
            }
        },
        None => None,
    };
    Ok(Device {
        state,
        buttons,
        status_light,
        supervisor: Supervisor::new(network),
        #[cfg(not(feature = "qemu"))]
        _wifi_events: wifi_events,
        #[cfg(not(feature = "qemu"))]
        _dns_responder: dns_responder,
    })
}

/// The device after its boot. The main task runs everything here that repeats,
/// because each task of its own would hold a stack for good.
struct Device {
    state: Arc<ApiState>,
    buttons: Buttons,
    status_light: StatusLight,
    supervisor: Supervisor,
    #[cfg(not(feature = "qemu"))]
    _wifi_events: EspSubscription<'static, System>,
    #[cfg(not(feature = "qemu"))]
    _dns_responder: Option<DnsResponder>,
}

impl Device {
    /// The cadence that [`Buttons`] debounces at.
    const TICK: Duration = Duration::from_millis(20);
    const SUPERVISION_INTERVAL: Duration = Duration::from_secs(1);
    /// How long a client has to receive the answer that announces a restart.
    const RESTART_DELAY: Duration = Duration::from_millis(500);

    fn run(mut self) -> ! {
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

fn management_startup_error(store: &Mutex<ConfigStore>, error: anyhow::Error) -> anyhow::Error {
    if let Ok(store) = store.lock() {
        let _ = store.save_last_ota(&format!(
            "v{}: management startup failed: {error:#}",
            env!("CARGO_PKG_VERSION")
        ));
    }
    error
}

/// What every `network_boot` variant delivers: the live network link, which
/// the composition root holds for the life of the process, and the resolved
/// boot state everything downstream consumes.
#[cfg(not(feature = "qemu"))]
type NetworkBoot = (wifi::Link, SetupState);
#[cfg(feature = "qemu")]
type NetworkBoot = (openeth::Link, SetupState);

// ---------------------------------------------------------------------------
// Hardware image: Wi-Fi station with the setup-AP fallback, audio bring-up.
// ---------------------------------------------------------------------------

#[cfg(not(feature = "qemu"))]
fn network_boot(
    peripherals: Peripherals,
    event_loop: EspSystemEventLoop,
    store: &Arc<Mutex<ConfigStore>>,
    board: &Arc<Board>,
    persisted: Option<RuntimeConfig>,
    setup_network: &SetupNetwork,
) -> Result<NetworkBoot> {
    let mut wifi = wifi::create(peripherals.modem, event_loop)?;
    let state = match persisted {
        Some(config) => match wifi::connect_station(&mut wifi, &config) {
            // A reachable management plane keeps this boot provisioned.
            // Audio faults surface through health; bridge DNS belongs to the
            // reconnecting sender and cannot disable its task at boot.
            Ok(()) => {
                let target = match configured_target(&config) {
                    Ok(target) => target,
                    Err(error) => {
                        log::warn!(
                            "TCP target configuration failed: {error:#}; \
                             staying provisioned without a stream"
                        );
                        None
                    }
                };
                let audio = start_audio(
                    peripherals.i2c0,
                    peripherals.i2s0,
                    board.as_ref(),
                    &config,
                    target,
                );
                if let Err(reason) = &audio.result {
                    log::warn!("{reason}; staying provisioned so the fault is reachable");
                }
                let health = Arc::new(HealthReport::assess(&BootFacts {
                    audio: Some(audio.result),
                    bridge_configured: !config.target_host.is_empty(),
                    board_name: board.name.clone(),
                }));
                log::info!(
                    "StreamLine provisioned; startup health: {:?}",
                    health.status
                );
                (
                    Mode::Provisioned,
                    config,
                    audio.stream,
                    audio.codec,
                    audio.analog_passthrough,
                    health,
                )
            }
            Err(error) => {
                let failure = wifi::join_failure().map_or("unclassified", |f| f.as_str());
                let reason = format!("Wi-Fi station connection failed ({failure}): {error:#}");
                log::warn!("{reason}; opening setup AP");
                note_fallback(store, &reason);
                let (codec, analog_passthrough) =
                    start_recovery_local_output(peripherals.i2c0, board.as_ref(), &config);
                let (mode, config, stream, _, _, health) =
                    start_setup(&mut wifi, setup_network, board.as_ref(), Some(config))?;
                (mode, config, stream, codec, analog_passthrough, health)
            }
        },
        None => start_setup(&mut wifi, setup_network, board.as_ref(), None)?,
    };
    Ok((wifi, state))
}

// ---------------------------------------------------------------------------
// QEMU image: emulated Ethernet, no radio and no audio hardware to probe.
// The firmware never depends on this variant; deleting it and the `qemu`
// feature leaves the hardware image untouched.
// ---------------------------------------------------------------------------

#[cfg(feature = "qemu")]
fn network_boot(
    peripherals: Peripherals,
    event_loop: EspSystemEventLoop,
    _store: &Arc<Mutex<ConfigStore>>,
    board: &Arc<Board>,
    persisted: Option<RuntimeConfig>,
    // No radio under emulation; the credentials still exist for the API.
    _setup_network: &SetupNetwork,
) -> Result<NetworkBoot> {
    let ethernet = openeth::start(peripherals.mac, event_loop)?;
    let state = match persisted {
        Some(config) => {
            // No I2S or codec exists under emulation, and a probe against
            // missing hardware stalls instead of failing fast, so emulated
            // boots skip audio and surface the fault through health.
            let health = Arc::new(HealthReport::assess(&BootFacts {
                audio: Some(Err("audio capture is not emulated".to_string())),
                bridge_configured: !config.target_host.is_empty(),
                board_name: board.name.clone(),
            }));
            log::info!(
                "StreamLine provisioned; startup health: {:?}",
                health.status
            );
            let mut analog_passthrough = AnalogPassthroughState::default();
            if config.analog_passthrough_enabled {
                analog_passthrough.record_fault("audio capture is not emulated");
            }
            (
                Mode::Provisioned,
                config,
                None,
                None,
                analog_passthrough,
                health,
            )
        }
        None => {
            log::info!("setup console started");
            (
                Mode::Setup,
                recovery::setup_baseline(board.as_ref(), None),
                None,
                None,
                AnalogPassthroughState::default(),
                Arc::new(HealthReport::healthy()),
            )
        }
    };
    Ok((ethernet, state))
}

/// Persist why this boot fell back to the setup AP, tagged with the running
/// version so a post-rollback reading still tells which image failed.
/// Best-effort: diagnostics must never take the boot down.
#[cfg(not(feature = "qemu"))]
fn note_fallback(store: &Arc<Mutex<ConfigStore>>, reason: &str) {
    let note = format!("v{}: {reason}", env!("CARGO_PKG_VERSION"));
    match store.lock() {
        Ok(guard) => {
            if let Err(error) = guard.save_last_fallback(&note) {
                log::warn!("could not persist fallback reason: {error:#}");
            }
        }
        Err(_) => log::warn!("could not persist fallback reason: store lock poisoned"),
    }
}

/// The stream target for a provisioned boot: `None` when no bridge is
/// configured yet, so capture runs without a network task.
#[cfg(not(feature = "qemu"))]
fn configured_target(config: &RuntimeConfig) -> Result<Option<TargetAddress>> {
    if config.target_host.is_empty() {
        return Ok(None);
    }
    TargetAddress::from_config(config).map(Some)
}

/// Audio bring-up outcome: every live handle that came up, plus the single fact
/// the health check reads. A capture fault can retain codec control so an
/// enabled local analog route stays available while the device remains
/// reachable for diagnosis.
#[cfg(not(feature = "qemu"))]
struct AudioOutcome {
    stream: Option<Arc<stream::StreamStatus>>,
    codec: Option<Arc<Mutex<codec::DeviceCodec<'static>>>>,
    analog_passthrough: AnalogPassthroughState,
    /// `Ok` when the codec answered and the capture task started; `Err(reason)`
    /// otherwise, phrased for a person reading the health check.
    result: Result<(), String>,
}

#[cfg(not(feature = "qemu"))]
fn start_audio(
    i2c0: I2C0<'static>,
    i2s0: I2S0<'static>,
    board: &Board,
    config: &RuntimeConfig,
    target: Option<TargetAddress>,
) -> AudioOutcome {
    let audio_pins = AudioPins::new(board.pins);
    let capture = Capture::new(i2s0, audio_pins.i2s);
    let (codec, analog_passthrough) = match start_codec(i2c0, audio_pins.i2c, board, config) {
        Ok(outcome) => outcome,
        Err(error) => {
            let reason = match capture.as_ref() {
                Ok(_) => format!("codec setup failed: {error:#}"),
                Err(capture_error) => format!(
                    "I2S capture setup failed: {capture_error:#}; codec setup failed: {error:#}"
                ),
            };
            return AudioOutcome::failed(reason, config.analog_passthrough_enabled);
        }
    };
    let capture = match capture {
        Ok(capture) => capture,
        Err(error) => {
            return AudioOutcome::degraded(
                codec,
                analog_passthrough,
                format!("I2S capture setup failed: {error:#}"),
            );
        }
    };
    let stream = match runtime::start(capture, codec.input(), target) {
        Ok(stream) => stream,
        Err(error) => {
            return AudioOutcome::degraded(
                codec,
                analog_passthrough,
                format!("capture task setup failed: {error:#}"),
            );
        }
    };
    AudioOutcome {
        stream: Some(stream),
        codec: Some(Arc::new(Mutex::new(codec))),
        analog_passthrough,
        result: Ok(()),
    }
}

#[cfg(not(feature = "qemu"))]
fn start_codec(
    i2c0: I2C0<'static>,
    i2c_pins: I2cBusPins<'static>,
    board: &Board,
    config: &RuntimeConfig,
) -> Result<(codec::DeviceCodec<'static>, AnalogPassthroughState)> {
    let mut codec = codec::configure(i2c0, i2c_pins, &board.codec, config.audio)?;
    let route = board
        .analog_passthrough
        .as_ref()
        .map(|capability| AnalogPassthroughRoute {
            input_line: config.audio.input_line,
            output_line: capability.output_line,
        });
    let mut analog_passthrough = AnalogPassthroughState::default();
    if config.analog_passthrough_enabled
        && let Err(error) = analog_passthrough.reconcile(true, route, &mut codec)
    {
        log::warn!("local analog output unavailable: {error}");
    }
    Ok((codec, analog_passthrough))
}

#[cfg(not(feature = "qemu"))]
fn start_recovery_local_output(
    i2c0: I2C0<'static>,
    board: &Board,
    config: &RuntimeConfig,
) -> (
    Option<Arc<Mutex<codec::DeviceCodec<'static>>>>,
    AnalogPassthroughState,
) {
    if !config.analog_passthrough_enabled {
        return (None, AnalogPassthroughState::default());
    }
    let i2c_pins = AudioPins::new(board.pins).i2c;
    match start_codec(i2c0, i2c_pins, board, config) {
        Ok((codec, state)) => (Some(Arc::new(Mutex::new(codec))), state),
        Err(error) => {
            let reason = format!("codec setup failed: {error:#}");
            log::warn!("local analog output unavailable during network recovery: {reason}");
            let mut state = AnalogPassthroughState::default();
            state.record_fault(reason);
            (None, state)
        }
    }
}

#[cfg(not(feature = "qemu"))]
impl AudioOutcome {
    fn failed(reason: String, passthrough_enabled: bool) -> Self {
        let mut analog_passthrough = AnalogPassthroughState::default();
        if passthrough_enabled {
            analog_passthrough.record_fault(reason.clone());
        }
        Self {
            stream: None,
            codec: None,
            analog_passthrough,
            result: Err(reason),
        }
    }

    fn degraded(
        codec: codec::DeviceCodec<'static>,
        analog_passthrough: AnalogPassthroughState,
        reason: String,
    ) -> Self {
        Self {
            stream: None,
            codec: Some(Arc::new(Mutex::new(codec))),
            analog_passthrough,
            result: Err(reason),
        }
    }
}

type SetupState = (
    Mode,
    RuntimeConfig,
    Option<Arc<stream::StreamStatus>>,
    Option<Arc<Mutex<codec::DeviceCodec<'static>>>>,
    AnalogPassthroughState,
    Arc<HealthReport>,
);

#[cfg(not(feature = "qemu"))]
fn start_setup(
    wifi: &mut wifi::WifiController<'_>,
    setup_network: &SetupNetwork,
    board: &Board,
    persisted: Option<RuntimeConfig>,
) -> Result<SetupState> {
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
    match persisted.as_ref() {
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
    Ok((
        if persisted.is_some() {
            Mode::Recovery
        } else {
            Mode::Setup
        },
        recovery::setup_baseline(board, persisted),
        None,
        None,
        AnalogPassthroughState::default(),
        // Nothing to check until the device reaches the home network.
        Arc::new(HealthReport::healthy()),
    ))
}
