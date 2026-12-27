//! Response DTOs the device serializes at its read and acknowledgement
//! endpoints.

use serde::Serialize;

use crate::{
    board::Board,
    bridge_discovery::DiscoveredBridge,
    health::{HealthReport, Severity},
    indicator,
    telemetry::TelemetrySnapshot,
};

use super::requests::AutoUpdateScheduleRequest;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct Ack {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebooting: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
}

impl Ack {
    pub const fn ok() -> Self {
        Self {
            ok: Some(true),
            rebooting: None,
            started: None,
        }
    }

    pub const fn rebooting() -> Self {
        Self {
            ok: Some(true),
            rebooting: Some(true),
            started: None,
        }
    }

    pub const fn started() -> Self {
        Self {
            ok: Some(true),
            rebooting: None,
            started: Some(true),
        }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct ErrorResponse<'a> {
    /// Why the device refused the request.
    pub error: &'a str,
    /// The request field the device refuses, named as the request names it;
    /// null when the device names none, as for a body it cannot decode.
    pub field: Option<&'a str>,
}

/// Bridges one network browse found, in the order the console lists them.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "contract",
    schema(example = json!({"bridges": [
        {"name": "StreamLine Bridge", "host": "192.0.2.20", "port": 39000, "http_port": 8088},
        {"name": "StreamLine Bridge-2", "host": "192.0.2.21", "port": 39000, "http_port": 8088}
    ]}))
)]
pub struct BridgesResponse {
    pub bridges: Vec<DiscoveredBridge>,
}

/// The setup network's join credentials. The password is a secret with no
/// read endpoint; it appears only inside the factory-reset response, the
/// one moment the owner is deliberately heading back to commissioning.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[cfg_attr(
    feature = "contract",
    schema(example = json!({"ssid": "esp32-streamline-1AA8B2", "password": "abcd-efgh-ijkm-npqr"}))
)]
pub struct SetupNetworkResponse<'a> {
    pub ssid: &'a str,
    pub password: &'a str,
}

/// Factory-reset acknowledgment carrying the commissioning credentials. The
/// setup password is device identity — stable across resets, matching a
/// pre-flashed unit's label — and this response shows it before the device
/// leaves the network.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct FactoryResetResponse<'a> {
    pub rebooting: bool,
    pub setup_network: SetupNetworkResponse<'a>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "contract", schema(example = json!(crate::api::examples::settings())))]
pub struct SettingsResponse<'a> {
    pub device_name: &'a str,
    pub ssid: &'a str,
    /// The saved network is open: the device joins it without a password.
    pub open_network: bool,
    pub target_host: &'a str,
    pub target_port: u16,
    pub transport: TransportStatus<'a>,
    pub input_line: u8,
    pub input_gain: u8,
    pub adc_attenuation_db: u8,
    pub analog_passthrough_enabled: bool,
    /// The effective role of every board LED, in descriptor order.
    pub led_roles: Vec<LedRoleStatus<'a>>,
    /// The effective action of every board button, in descriptor order.
    pub button_actions: Vec<ButtonActionStatus<'a>>,
    pub auto_update_schedule: AutoUpdateScheduleRequest,
    pub config_source: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct LedRoleStatus<'a> {
    pub id: &'a str,
    pub role: crate::led::LedRole,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct ButtonActionStatus<'a> {
    pub id: &'a str,
    pub action: crate::button::ButtonAction,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct TransportStatus<'a> {
    pub contract_version: u8,
    pub mode: crate::transport::TransportMode,
    pub active_key_id: Option<&'a str>,
    pub pending_key_id: Option<&'a str>,
    pub pending_verified: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct TransportKeyResponse {
    pub contract_version: u8,
    pub key_id: String,
    /// Shown once. The device never returns this PSK through a read endpoint.
    #[cfg_attr(feature = "contract", schema(pattern = r"^[0-9a-f]{64}$"))]
    pub psk: String,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct BoardCatalogResponse<'a> {
    pub selected_board_id: &'a str,
    pub selected_board: CapabilitiesStatus<'a>,
    pub boards: Vec<CapabilitiesStatus<'a>>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "contract", schema(example = json!(crate::api::examples::status())))]
pub struct StatusResponse<'a> {
    pub firmware_version: &'a str,
    pub firmware_variant: crate::telemetry::FirmwareVariant,
    pub device_name: &'a str,
    pub mode: crate::mode::Mode,
    pub config_source: &'a str,
    pub web_server: bool,
    pub configuration_writable: bool,
    pub auth_required: bool,
    pub capabilities: CapabilitiesStatus<'a>,
    pub wifi: WifiStatus<'a>,
    pub target: TargetStatus<'a>,
    pub audio: AudioStatus,
    pub analog_passthrough: AnalogPassthroughStatus<'a>,
    pub stream: StreamControlStatus,
    pub metrics: MetricsStatus,
    pub diagnostics: DiagnosticsStatus<'a>,
    pub system: SystemStatus,
    pub ota: OtaStatus<'a>,
    pub indicator: IndicatorStatus,
    pub health: &'a HealthReport,
}

impl<'a> StatusResponse<'a> {
    #[expect(clippy::too_many_lines, reason = "one field after another")]
    pub fn from_snapshot(
        snapshot: &'a TelemetrySnapshot,
        board: &'a Board,
        health: &'a HealthReport,
    ) -> Self {
        let indicator_state = indicator::select(
            snapshot.mode.setup_network_active(),
            health.status == Severity::Blocking,
            snapshot.audio.playing,
        );
        Self {
            firmware_version: snapshot.firmware_version,
            firmware_variant: snapshot.firmware_variant,
            device_name: &snapshot.device_name,
            mode: snapshot.mode,
            config_source: snapshot.config_source,
            web_server: snapshot.web_server,
            configuration_writable: snapshot.configuration_writable,
            auth_required: snapshot.auth_required,
            capabilities: CapabilitiesStatus::from_board(board),
            wifi: WifiStatus {
                hostname: &snapshot.wifi.hostname,
                ssid: &snapshot.wifi.ssid,
                status: snapshot.wifi.status,
                sta_ip: &snapshot.wifi.sta_ip,
                ap_ip: &snapshot.wifi.ap_ip,
                rssi_dbm: snapshot.wifi.rssi_dbm,
                join_failure: snapshot.wifi.join_failure,
            },
            target: TargetStatus {
                target_host: &snapshot.target.host,
                target_port: snapshot.target.port,
                transport: snapshot.target.transport,
            },
            audio: AudioStatus {
                input_line: snapshot.audio.input_line,
                input_gain: snapshot.audio.input_gain,
                adc_attenuation_db: snapshot.audio.adc_attenuation_db,
                sample_rate_hz: snapshot.audio.sample_rate_hz,
                channels: snapshot.audio.channels,
                bits_per_sample: snapshot.audio.bits_per_sample,
            },
            analog_passthrough: AnalogPassthroughStatus {
                enabled: snapshot.analog_passthrough.enabled,
                active: snapshot.analog_passthrough.active,
                fault: snapshot.analog_passthrough.fault.as_deref(),
            },
            stream: StreamControlStatus {
                enabled: snapshot.stream.enabled,
            },
            metrics: MetricsStatus {
                sequence: snapshot.stream.sequence,
                packets_total: snapshot.stream.packets_total,
                bytes_total: snapshot.stream.bytes_total,
                read_errors_total: snapshot.stream.read_errors_total,
                short_reads_total: snapshot.stream.short_reads_total,
                queue_depth: snapshot.stream.queue_depth,
                queue_drops_total: snapshot.stream.queue_drops_total,
                capture_lost_packets_total: snapshot.stream.capture_lost_packets_total,
                silence_packets_total: snapshot.stream.silence_packets_total,
                send_failed_packets_total: snapshot.stream.send_failed_packets_total,
                network_errors_total: snapshot.stream.network_errors_total,
                tls_handshake_failures_total: snapshot.stream.tls_handshake_failures_total,
                reconnects_total: snapshot.stream.reconnects_total,
                send_stalls_total: snapshot.stream.send_stalls_total,
                longest_send_stall_ms: snapshot.stream.longest_send_stall_ms,
                clip_threshold_abs: snapshot.audio.clip_threshold_abs,
                peak_abs_left: snapshot.audio.peak_abs_left,
                peak_abs_right: snapshot.audio.peak_abs_right,
                rms_left: snapshot.audio.rms_left,
                rms_right: snapshot.audio.rms_right,
                noise_floor: snapshot.audio.noise_floor,
                clipped_samples_total: snapshot.audio.clipped_samples_total,
                playing: snapshot.audio.playing,
            },
            diagnostics: DiagnosticsStatus {
                reset_reason: snapshot.diagnostics.reset_reason,
                last_fallback: &snapshot.diagnostics.last_fallback,
                last_ota: &snapshot.diagnostics.last_ota,
            },
            system: SystemStatus {
                boot: snapshot.system.boot,
                uptime_seconds: snapshot.system.uptime_seconds,
                task_count: snapshot.system.task_count,
                heap: HeapStatus {
                    free_bytes: snapshot.system.heap.free_bytes,
                    total_bytes: snapshot.system.heap.total_bytes,
                    minimum_free_bytes: snapshot.system.heap.minimum_free_bytes,
                    largest_free_block_bytes: snapshot.system.heap.largest_free_block_bytes,
                },
                nvs: NvsStatus {
                    used_entries: snapshot.system.nvs.used_entries,
                    available_entries: snapshot.system.nvs.available_entries,
                    total_entries: snapshot.system.nvs.total_entries,
                },
            },
            ota: OtaStatus {
                phase: snapshot.ota.phase,
                bytes_written: snapshot.ota.bytes_written,
                bytes_total: snapshot.ota.bytes_total,
                latest_version: &snapshot.ota.latest_version,
                message: &snapshot.ota.message,
                busy: snapshot.ota.busy,
                rollback_available: snapshot.ota.rollback_available,
                rollback_version: &snapshot.ota.rollback_version,
                signed_updates: snapshot.ota.signed_updates,
                signing_key_sha256: &snapshot.ota.signing_key_sha256,
                last_result: snapshot.ota.last_result,
                running_slot: &snapshot.ota.running_slot,
            },
            indicator: IndicatorStatus {
                available: snapshot.status_indicator_visible,
                state: indicator_state.as_str(),
            },
            health,
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct CapabilitiesStatus<'a> {
    pub board_id: &'a str,
    pub board: &'a str,
    pub codec: CodecStatus<'a>,
    pub pins: PinMapStatus,
    pub leds: Vec<LedCapabilityStatus<'a>>,
    pub buttons: Vec<ButtonCapabilityStatus<'a>>,
    pub analog_passthrough: Option<AnalogPassthroughCapabilityStatus<'a>>,
    pub input_lines: Vec<InputLineStatus<'a>>,
    pub input_gain_max: u8,
    pub adc_atten_max_db: u8,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct CodecStatus<'a> {
    pub driver: &'a str,
    pub i2c_address: u8,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct PinMapStatus {
    pub i2c: I2cPinsStatus,
    pub i2s: I2sPinsStatus,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct I2cPinsStatus {
    pub sda: u8,
    pub scl: u8,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct I2sPinsStatus {
    pub mclk: u8,
    pub bclk: u8,
    pub ws: u8,
    pub din: u8,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct LedCapabilityStatus<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub gpio: u8,
    pub active_low: bool,
    pub default_role: crate::led::LedRole,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct ButtonCapabilityStatus<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub gpio: u8,
    pub active_low: bool,
    pub default_action: crate::button::ButtonAction,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct InputLineStatus<'a> {
    pub line: u8,
    pub label: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct AnalogPassthroughCapabilityStatus<'a> {
    pub output_line: u8,
    pub label: &'a str,
}

impl<'a> CapabilitiesStatus<'a> {
    pub fn from_board(board: &'a Board) -> Self {
        Self {
            board_id: board.id.as_str(),
            board: board.name.as_str(),
            codec: CodecStatus {
                driver: board.codec.driver.as_str(),
                i2c_address: board.codec.i2c_address,
            },
            pins: PinMapStatus {
                i2c: I2cPinsStatus {
                    sda: board.pins.i2c.sda,
                    scl: board.pins.i2c.scl,
                },
                i2s: I2sPinsStatus {
                    mclk: board.pins.i2s.mclk,
                    bclk: board.pins.i2s.bclk,
                    ws: board.pins.i2s.ws,
                    din: board.pins.i2s.din,
                },
            },
            leds: board
                .leds
                .iter()
                .map(|led| LedCapabilityStatus {
                    id: led.id.as_str(),
                    label: led.label.as_str(),
                    gpio: led.gpio,
                    active_low: led.active_low,
                    default_role: led.default_role,
                })
                .collect(),
            buttons: board
                .buttons
                .iter()
                .map(|button| ButtonCapabilityStatus {
                    id: button.id.as_str(),
                    label: button.label.as_str(),
                    gpio: button.gpio,
                    active_low: button.active_low,
                    default_action: button.default_action,
                })
                .collect(),
            analog_passthrough: board.analog_passthrough.as_ref().map(|capability| {
                AnalogPassthroughCapabilityStatus {
                    output_line: capability.output_line,
                    label: capability.label.as_str(),
                }
            }),
            input_lines: board
                .input_lines
                .iter()
                .map(|option| InputLineStatus {
                    line: option.line,
                    label: option.label.as_str(),
                })
                .collect(),
            input_gain_max: board.input_gain_max,
            adc_atten_max_db: board.adc_atten_max_db,
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct DiagnosticsStatus<'a> {
    pub reset_reason: &'a str,
    pub last_fallback: &'a str,
    pub last_ota: &'a str,
}

/// Device resource headroom: RAM, NVS storage, uptime, and task count.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct SystemStatus {
    /// Identifies this run of the firmware, as `current.boot` in `/api/logs`.
    /// A restart changes it, so a client compares it to prove one.
    pub boot: u32,
    pub uptime_seconds: u64,
    pub task_count: u32,
    pub heap: HeapStatus,
    pub nvs: NvsStatus,
}

/// Byte-addressable internal RAM heap, in bytes.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct HeapStatus {
    pub free_bytes: u32,
    pub total_bytes: u32,
    pub minimum_free_bytes: u32,
    pub largest_free_block_bytes: u32,
}

/// NVS configuration partition usage, in 32-byte entries.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct NvsStatus {
    pub used_entries: u32,
    pub available_entries: u32,
    pub total_entries: u32,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct WifiStatus<'a> {
    pub hostname: &'a str,
    pub ssid: &'a str,
    pub status: &'a str,
    pub sta_ip: &'a str,
    pub ap_ip: &'a str,
    pub rssi_dbm: i32,
    /// Why the latest attempt to join the saved network failed; null while
    /// joined or before any attempt.
    pub join_failure: Option<crate::join_failure::JoinFailure>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct TargetStatus<'a> {
    pub target_host: &'a str,
    pub target_port: u16,
    pub transport: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct AudioStatus {
    pub input_line: u8,
    pub input_gain: u8,
    pub adc_attenuation_db: u8,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct MetricsStatus {
    pub sequence: u32,
    pub packets_total: u64,
    pub bytes_total: u64,
    pub read_errors_total: u64,
    pub short_reads_total: u64,
    pub queue_depth: u32,
    pub queue_drops_total: u64,
    pub capture_lost_packets_total: u64,
    pub silence_packets_total: u64,
    pub send_failed_packets_total: u64,
    pub network_errors_total: u64,
    pub tls_handshake_failures_total: u64,
    pub reconnects_total: u64,
    pub send_stalls_total: u64,
    pub longest_send_stall_ms: u64,
    pub clip_threshold_abs: u16,
    pub peak_abs_left: u32,
    pub peak_abs_right: u32,
    pub rms_left: u32,
    pub rms_right: u32,
    pub noise_floor: u32,
    pub clipped_samples_total: u64,
    pub playing: bool,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct OtaStatus<'a> {
    pub phase: &'a str,
    pub bytes_written: u32,
    pub bytes_total: u32,
    pub latest_version: &'a str,
    pub message: &'a str,
    pub busy: bool,
    pub rollback_available: bool,
    pub rollback_version: &'a str,
    /// Whether this firmware rejects an over-the-air image that is not signed by
    /// the vendor key it trusts. Always true on a signed release build; false on
    /// an unsigned self-build.
    pub signed_updates: bool,
    /// SHA-256 of signature block 0's public key; empty if unreadable.
    pub signing_key_sha256: &'a str,
    /// How the last install ended.
    pub last_result: crate::update::outcome::InstallResult,
    /// The OTA slot this boot runs from, such as `ota_0`. Booting another image,
    /// after an install or a rollback, changes it; a restart keeps it.
    pub running_slot: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct AnalogPassthroughStatus<'a> {
    pub enabled: bool,
    pub active: bool,
    pub fault: Option<&'a str>,
}

/// Runtime streaming control, flipped by `POST /api/stream` and the
/// `toggle_stream` button action. Not persisted: a reboot resumes streaming.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct StreamControlStatus {
    pub enabled: bool,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct IndicatorStatus {
    pub available: bool,
    pub state: &'static str,
}

/// The stored crash dump's status, as `GET /api/coredump` returns it.
///
/// A panic writes an ELF core dump to its flash partition, where it survives
/// the reboot and any rollback. `GET /api/coredump/image` downloads the bytes
/// for `espcoredump.py`; `POST /api/coredump/erase` clears them.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct CoredumpResponse {
    /// Whether the partition holds a valid dump from an earlier panic.
    pub present: bool,
    /// Size of the stored ELF image in bytes; `0` when none is stored.
    pub size_bytes: u32,
}

/// The device's captured log, as `GET /api/logs` returns it.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct LogsResponse {
    pub current: BootLog,
    /// The boot before this one. `null` after a power cycle, which clears the
    /// memory the lines were held in, on a device that has not restarted
    /// since it started capturing, and in setup mode, which erases them.
    pub previous: Option<BootLog>,
}

/// The lines one boot produced, as much of them as the buffer holds.
///
/// The lines arrive as one block rather than an object each. A log is text,
/// the device keeps it as text, and a structure per line costs flash the image
/// does not have to spare; `first_sequence` still names every line for a
/// reader that wants to track them individually.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct BootLog {
    /// Identifies the run of the firmware these lines came from. A poller
    /// compares it to tell more lines from a restart that began counting
    /// again, which sequence numbers alone cannot express.
    pub boot: u32,
    /// Position of the first line within the boot, counted from zero. Each
    /// following line is one higher.
    pub first_sequence: u64,
    /// Lines this boot produced that the buffer has already discarded. A
    /// non-zero count means `text` starts later than the boot did.
    pub dropped: u64,
    /// The held lines, oldest first, separated by newlines.
    pub text: String,
}

impl LogsResponse {
    /// Copy both buffers into a response.
    ///
    /// Owned rather than borrowed because the caller holds the capture lock
    /// while this runs and every task that logs waits behind it: one copy of
    /// the stored block per boot, then the lock is free before the response
    /// reaches the socket.
    pub fn from_buffers<const CURRENT: usize, const PREVIOUS: usize>(
        current: &crate::logs::LogBuffer<CURRENT>,
        previous: Option<&crate::logs::LogBuffer<PREVIOUS>>,
    ) -> Self {
        Self {
            current: BootLog::from_buffer(current),
            previous: previous.map(BootLog::from_buffer),
        }
    }
}

impl BootLog {
    fn from_buffer<const N: usize>(buffer: &crate::logs::LogBuffer<N>) -> Self {
        Self {
            boot: buffer.boot(),
            first_sequence: buffer.first_sequence(),
            dropped: buffer.dropped(),
            text: buffer.text().into_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_report_a_resolved_board_descriptor() {
        let catalog = crate::board::builtin_catalog().expect("valid catalog");
        let board = crate::board::resolve(&catalog, None).expect("default board");
        let json = serde_json::to_string(&CapabilitiesStatus::from_board(board))
            .expect("serializable capabilities");
        assert!(json.contains(r#""board_id":"ai-thinker-esp32-audio-kit-v2-2-es8388""#));
        assert!(json.contains(r#""codec":{"driver":"es8388","i2c_address":16}"#));
        assert!(json.contains(
            r#""pins":{"i2c":{"sda":33,"scl":32},"i2s":{"mclk":0,"bclk":27,"ws":25,"din":35}}"#
        ));
        assert!(json.contains(
            r#""leds":[{"id":"status","label":"Status light (D4)","gpio":22,"active_low":true,"default_role":"status"}]"#
        ));
        assert!(json.contains(
            r#""buttons":[{"id":"key1","label":"Key 1","gpio":36,"active_low":true,"default_action":"toggle_stream"}"#
        ));
        assert!(json.contains(
            r#"{"id":"key6","label":"Key 6","gpio":5,"active_low":true,"default_action":"restart"}]"#
        ));
        assert!(json.contains(r#""analog_passthrough":{"output_line":2,"label":"3.5 mm output"}"#));
    }

    #[test]
    fn board_catalog_reports_the_active_preset_and_built_ins() {
        let catalog = crate::board::builtin_catalog().expect("valid catalog");
        let selected_board = crate::board::resolve(&catalog, None).expect("default board");
        let boards = catalog.iter().map(CapabilitiesStatus::from_board).collect();
        let json = serde_json::to_string(&BoardCatalogResponse {
            selected_board_id: selected_board.id.as_str(),
            selected_board: CapabilitiesStatus::from_board(selected_board),
            boards,
        })
        .expect("serializable board catalog");

        assert!(json.contains(r#""selected_board_id":"ai-thinker-esp32-audio-kit-v2-2-es8388""#));
        assert!(
            json.contains(
                r#""selected_board":{"board_id":"ai-thinker-esp32-audio-kit-v2-2-es8388""#
            )
        );
        assert!(json.contains(r#""boards":[{"board_id":"ai-thinker-esp32-audio-kit-v2-2-es8388""#));
    }

    #[test]
    fn acknowledgement_variants_serialize_through_one_dto() {
        assert_eq!(
            serde_json::to_string(&Ack::rebooting()).expect("serializable"),
            r#"{"ok":true,"rebooting":true}"#
        );
        assert_eq!(
            serde_json::to_string(&Ack::started()).expect("serializable"),
            r#"{"ok":true,"started":true}"#
        );
    }
}
