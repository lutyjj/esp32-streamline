//! Response DTOs the device serializes at its read and acknowledgement
//! endpoints.

use serde::Serialize;

use crate::{
    board::Board, bridge_discovery::DiscoveredBridge, config::AudioSettings, health::HealthReport,
    indicator::IndicatorState, mode::Mode, stream::StreamMetrics,
};

use super::requests::AutoUpdateScheduleRequest;

/// A success flag is always true. A refusal has its own HTTP status and body.
#[cfg(feature = "contract")]
fn success_flag() -> utoipa::openapi::Object {
    use utoipa::openapi::schema::{ObjectBuilder, Type};
    ObjectBuilder::new()
        .schema_type(Type::Boolean)
        .enum_values(Some([true]))
        .build()
}

macro_rules! acknowledgement {
    ($name:ident, $($field:ident),+) => {
        #[derive(Debug, Serialize)]
        #[serde(deny_unknown_fields)]
        #[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
        pub struct $name {
            $(#[cfg_attr(feature = "contract", schema(schema_with = success_flag))]
            $field: bool),+
        }

        impl $name {
            pub const RESPONSE: Self = Self { $($field: true),+ };
        }
    };
}

acknowledgement!(Applied, ok);
acknowledgement!(Rebooting, ok, rebooting);
acknowledgement!(Started, ok, started);

/// The device can apply these settings immediately or restart to apply them.
#[cfg(feature = "contract")]
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub enum Ack {
    Applied(Applied),
    Rebooting(Rebooting),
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
#[serde(deny_unknown_fields)]
pub struct FactoryResetResponse<'a> {
    #[cfg_attr(feature = "contract", schema(schema_with = success_flag))]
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
    pub audio: AudioSettings,
    pub analog_passthrough_enabled: bool,
    /// The effective role of every board LED, in descriptor order.
    pub led_roles: Vec<LedRoleStatus<'a>>,
    /// The effective action of every board button, in descriptor order.
    pub button_actions: Vec<ButtonActionStatus<'a>>,
    pub auto_update_schedule: AutoUpdateScheduleRequest,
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
    pub mode: crate::transport::TransportMode,
    pub active_key_id: Option<&'a str>,
    pub pending_key_id: Option<&'a str>,
    pub pending_verified: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct TransportKeyResponse {
    pub key_id: String,
    /// Shown once. The device never returns this PSK through a read endpoint.
    #[cfg_attr(feature = "contract", schema(pattern = r"^[0-9a-f]{64}$"))]
    pub psk: String,
}

/// The boards built into the firmware. `/api/status` reports the one in use.
#[derive(Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
pub struct BoardCatalogResponse<'a> {
    pub boards: &'a [Board],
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
    pub auth_required: bool,
    /// The board that this boot runs on.
    pub board: &'a Board,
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

/// Runtime streaming control, flipped by `PUT /api/stream` and the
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
/// for `espcoredump.py`; `DELETE /api/coredump` clears them.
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
    fn acknowledgements_send_only_the_confirmed_flags() {
        assert_eq!(
            serde_json::to_string(&Applied::RESPONSE).expect("serializable"),
            r#"{"ok":true}"#
        );
        assert_eq!(
            serde_json::to_string(&Rebooting::RESPONSE).expect("serializable"),
            r#"{"ok":true,"rebooting":true}"#
        );
        assert_eq!(
            serde_json::to_string(&Started::RESPONSE).expect("serializable"),
            r#"{"ok":true,"started":true}"#
        );
    }
}
