//! Response DTOs the device serializes at its read and acknowledgement
//! endpoints.

use serde::Serialize;

use crate::{
    board::{AnalogPassthroughCapability, Board, CodecSpec, InputOption, PinMap},
    bridge_discovery::DiscoveredBridge,
    health::HealthReport,
    indicator::IndicatorState,
    mode::Mode,
    stream::StreamMetrics,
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
    pub firmware_version: &'static str,
    pub firmware_variant: FirmwareVariant,
    /// Friendly device name; empty when unnamed.
    pub device_name: String,
    pub mode: Mode,
    pub config_source: &'static str,
    pub web_server: bool,
    pub configuration_writable: bool,
    pub auth_required: bool,
    pub capabilities: CapabilitiesStatus<'a>,
    pub wifi: WifiStatus<'a>,
    pub target: TargetStatus,
    pub audio: AudioStatus,
    pub analog_passthrough: AnalogPassthroughStatus,
    pub stream: StreamControlStatus,
    pub metrics: StreamMetrics,
    pub diagnostics: DiagnosticsStatus,
    pub system: SystemStatus,
    pub ota: OtaStatus,
    pub indicator: IndicatorStatus,
    pub health: &'a HealthReport,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub enum FirmwareVariant {
    Standard,
    Qemu,
    TestSource,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct CapabilitiesStatus<'a> {
    pub board_id: &'a str,
    pub board: &'a str,
    pub codec: &'a CodecSpec,
    pub pins: PinMap,
    pub leds: Vec<LedCapabilityStatus<'a>>,
    pub buttons: Vec<ButtonCapabilityStatus<'a>>,
    pub analog_passthrough: Option<&'a AnalogPassthroughCapability>,
    pub input_lines: &'a [InputOption],
    pub input_gain_max: u8,
    pub adc_atten_max_db: u8,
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

impl<'a> CapabilitiesStatus<'a> {
    pub fn from_board(board: &'a Board) -> Self {
        Self {
            board_id: board.id.as_str(),
            board: board.name.as_str(),
            codec: &board.codec,
            pins: board.pins,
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
            analog_passthrough: board.analog_passthrough.as_ref(),
            input_lines: &board.input_lines,
            input_gain_max: board.input_gain_max,
            adc_atten_max_db: board.adc_atten_max_db,
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct DiagnosticsStatus {
    pub reset_reason: &'static str,
    pub last_fallback: String,
    pub last_ota: String,
}

/// Device resource headroom: RAM, NVS storage, uptime, and task count.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct SystemStatus {
    /// Identifies this run of the firmware, as `current.boot` in `/api/logs`.
    /// A restart changes it, so a client compares it to prove one.
    pub boot: u32,
    pub uptime_seconds: u64,
    /// FreeRTOS tasks currently scheduled across both cores.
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
    /// Sum of each heap region's minimum free bytes since boot. Regions may
    /// reach their minima at different times; this is not an observed total.
    pub minimum_free_bytes: u32,
    /// Largest single allocation the heap can still satisfy; a fragmentation
    /// signal that free bytes alone hides.
    pub largest_free_block_bytes: u32,
}

/// NVS configuration partition usage, in 32-byte entries.
#[derive(Default, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct NvsStatus {
    pub used_entries: u32,
    /// Entries still writable for data, excluding reserved bookkeeping.
    pub available_entries: u32,
    pub total_entries: u32,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct WifiStatus<'a> {
    pub hostname: &'a str,
    pub ssid: String,
    pub status: &'static str,
    pub sta_ip: String,
    pub ap_ip: String,
    pub rssi_dbm: i32,
    /// Why the latest attempt to join the saved network failed; null while
    /// joined or before any attempt.
    pub join_failure: Option<crate::join_failure::JoinFailure>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct TargetStatus {
    pub target_host: String,
    pub target_port: u16,
    pub transport: crate::transport::TransportMode,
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
pub struct OtaStatus {
    pub phase: crate::update::progress::OtaPhase,
    pub bytes_written: u32,
    pub bytes_total: u32,
    pub latest_version: String,
    pub message: String,
    pub busy: bool,
    /// The inactive slot holds a valid image to roll back into.
    pub rollback_available: bool,
    /// The version that a rollback would return to; empty when unavailable or
    /// unreadable.
    pub rollback_version: String,
    /// Whether this firmware rejects an over-the-air image that is not signed by
    /// the vendor key it trusts. Always true on a signed release build; false on
    /// an unsigned self-build.
    pub signed_updates: bool,
    /// SHA-256 of signature block 0's public key; empty if unreadable.
    pub signing_key_sha256: &'static str,
    /// How the last install ended.
    pub last_result: crate::update::outcome::InstallResult,
    /// The OTA slot this boot runs from, such as `ota_0`. Booting another image,
    /// after an install or a rollback, changes it; a restart keeps it.
    pub running_slot: &'static str,
}

#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct AnalogPassthroughStatus {
    pub enabled: bool,
    pub active: bool,
    pub fault: Option<String>,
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
    /// A board LED currently renders the device status, so the indicator is
    /// visible somewhere.
    pub available: bool,
    pub state: IndicatorState,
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
