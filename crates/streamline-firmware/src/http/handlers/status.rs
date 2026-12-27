//! Runtime status, health, and metrics handlers.

use anyhow::Result;
use streamline_core::{
    api::{
        self, AnalogPassthroughStatus, AudioStatus, CapabilitiesStatus, DiagnosticsStatus,
        FirmwareVariant, IndicatorStatus, OtaStatus, StatusResponse, StreamControlStatus,
        TargetStatus, WifiStatus,
    },
    health::Severity,
    metrics, protocol,
    stream::StreamStatus,
};

use super::super::{
    ApiState, ContractServer,
    responses::{body_writer, json_response},
};
use crate::{system, wifi};

const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";
const FIRMWARE_VARIANT: FirmwareVariant = if cfg!(feature = "qemu") {
    FirmwareVariant::Qemu
} else if cfg!(feature = "test-source") {
    FirmwareVariant::TestSource
} else {
    FirmwareVariant::Standard
};

pub(super) fn register(server: &mut ContractServer<'_>) -> Result<()> {
    server.handler(api::STATUS, move |request, state| {
        json_response(request, 200, &status(state))
    })?;

    // A scriptable liveness probe: 200 when the startup checks found nothing
    // blocking, 503 when they did. The same verdict rides `/api/status` under
    // `health` for the console; this endpoint is the status code a monitor or
    // `curl` can read without parsing JSON.
    server.handler(api::HEALTH, move |request, state| {
        let health = &state.health;
        let code = if health.status == Severity::Blocking {
            503
        } else {
            200
        };
        json_response(request, code, health.as_ref())
    })?;

    server.handler(api::METRICS, move |request, state| {
        let mut writer = body_writer(request, 200, PROMETHEUS_CONTENT_TYPE)?;
        metrics::render_prometheus_to(&mut FmtToIo(&mut writer), &status(state))
            .map_err(|_| anyhow::anyhow!("prometheus exposition write failed"))?;
        std::io::Write::flush(&mut writer)?;
        anyhow::Ok(())
    })
}

/// Adapt a `std::io` writer to `core::fmt::Write` for the exposition renderer.
struct FmtToIo<'a, W: std::io::Write>(&'a mut W);

impl<W: std::io::Write> core::fmt::Write for FmtToIo<'_, W> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.0
            .write_all(text.as_bytes())
            .map_err(|_| core::fmt::Error)
    }
}

/// What the device is and does now. Owns what it reads from the configuration,
/// so no lock is held while a slow client takes the answer.
fn status(state: &ApiState) -> StatusResponse<'_> {
    let (last_fallback, last_ota) = match state.store.lock() {
        Ok(store) => (store.last_fallback(), store.last_ota()),
        Err(_) => (String::new(), String::new()),
    };
    let config = state.lock_config();
    let passthrough = state
        .analog_passthrough
        .lock()
        .expect("analog passthrough lock poisoned")
        .clone();
    let stream = state.stream.as_deref();
    let ota = state.ota.snapshot();
    let rollback = crate::ota::rollback_target();
    StatusResponse {
        firmware_version: env!("CARGO_PKG_VERSION"),
        firmware_variant: FIRMWARE_VARIANT,
        device_name: config.device_name.clone(),
        mode: state.mode,
        config_source: "nvs",
        web_server: true,
        configuration_writable: true,
        auth_required: !config.admin_key.is_empty(),
        capabilities: CapabilitiesStatus::from_board(&state.board),
        wifi: WifiStatus {
            hostname: &state.hostname,
            ssid: config.ssid.clone(),
            status: if state.mode.setup_network_active() {
                "ap"
            } else {
                "connected"
            },
            sta_ip: wifi::station_ip().unwrap_or_default(),
            ap_ip: wifi::access_point_ip().unwrap_or_default(),
            rssi_dbm: wifi::rssi().unwrap_or(0),
            join_failure: wifi::join_failure(),
        },
        target: TargetStatus {
            target_host: config.target_host.clone(),
            target_port: config.target_port,
            transport: config.transport.mode.as_str(),
        },
        audio: AudioStatus {
            input_line: config.audio.input_line,
            input_gain: config.audio.input_gain,
            adc_attenuation_db: config.audio.adc_attenuation_db,
            sample_rate_hz: protocol::SAMPLE_RATE_HZ,
            channels: protocol::CHANNELS,
            bits_per_sample: protocol::BITS_PER_SAMPLE,
        },
        analog_passthrough: AnalogPassthroughStatus {
            enabled: config.analog_passthrough_enabled,
            active: passthrough.active,
            fault: passthrough.fault,
        },
        stream: StreamControlStatus {
            // Without a capture task there is nothing to pause; report the
            // boot state so a setup-mode console never claims a pause.
            enabled: stream.is_none_or(StreamStatus::streaming_enabled),
        },
        metrics: stream.map_or_else(
            || StreamStatus::default().snapshot(),
            StreamStatus::snapshot,
        ),
        diagnostics: DiagnosticsStatus {
            reset_reason: reset_reason(),
            last_fallback,
            last_ota,
        },
        system: system::status(),
        ota: OtaStatus {
            phase: ota.phase,
            bytes_written: ota.bytes_written,
            bytes_total: ota.bytes_total,
            latest_version: ota.latest_version,
            message: ota.message,
            busy: ota.busy,
            rollback_available: rollback.is_some(),
            rollback_version: rollback.unwrap_or_default(),
            signed_updates: crate::ota::SIGNED_UPDATES,
            signing_key_sha256: crate::ota::signing_key_sha256(),
            last_result: ota.last_result,
            running_slot: crate::ota::running_slot(),
        },
        indicator: IndicatorStatus {
            available: config.shows_status_indicator(&state.board),
            state: state.indicator(),
        },
        health: &state.health,
    }
}

/// What kind of reset produced this boot; `panic` or a watchdog value on a
/// crash, `power-on` on a power cycle, `software` after an OTA or config reboot.
fn reset_reason() -> &'static str {
    use esp_idf_svc::sys;
    match unsafe { sys::esp_reset_reason() } {
        sys::esp_reset_reason_t_ESP_RST_POWERON => "power-on",
        sys::esp_reset_reason_t_ESP_RST_EXT => "external-pin",
        sys::esp_reset_reason_t_ESP_RST_SW => "software",
        sys::esp_reset_reason_t_ESP_RST_PANIC => "panic",
        sys::esp_reset_reason_t_ESP_RST_INT_WDT => "interrupt-watchdog",
        sys::esp_reset_reason_t_ESP_RST_TASK_WDT => "task-watchdog",
        sys::esp_reset_reason_t_ESP_RST_WDT => "watchdog",
        sys::esp_reset_reason_t_ESP_RST_DEEPSLEEP => "deep-sleep-wake",
        sys::esp_reset_reason_t_ESP_RST_BROWNOUT => "brownout",
        sys::esp_reset_reason_t_ESP_RST_SDIO => "sdio",
        _ => "unknown",
    }
}
