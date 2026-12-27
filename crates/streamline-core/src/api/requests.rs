//! The JSON bodies that the write operations take. The route table that
//! references them and the response types live beside this module in `super`.
//!
//! JSON Schema counts characters, and the device counts some lengths in UTF-8
//! bytes. There the schema states the character bound the byte rule implies
//! and a pattern exact for ASCII, so no keyword refuses a value the device
//! accepts, and the device's refusal names the field for the rest.

use serde::{Deserialize, Serialize};

use crate::board::Board;

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct WifiSettingsRequest {
    /// Wi-Fi network name: 1 to 32 UTF-8 bytes, without NUL.
    #[cfg_attr(
        feature = "contract",
        schema(min_length = 1, max_length = 32, pattern = r"^[^\u0000]*$")
    )]
    pub ssid: String,
    /// WPA2 password: 8 to 63 bytes or a 64-digit hexadecimal PSK, without NUL.
    /// Without one, a protected network keeps the stored password and needs one
    /// to be stored. An open network takes none.
    #[cfg_attr(
        feature = "contract",
        schema(
            max_length = 64,
            pattern = r"^(?:[\u0001-\u007F]{8,63}|[0-9A-Fa-f]{64}|[^\u0000]*[^\u0000-\u007F][^\u0000]*)$"
        )
    )]
    pub password: Option<String>,
    /// Join `ssid` as an open network, without a password. The device then
    /// joins only an open network by that name.
    #[serde(default)]
    #[cfg_attr(feature = "contract", schema(default = false))]
    pub open_network: bool,
    /// Optional bridge host set during first commissioning.
    #[cfg_attr(feature = "contract", schema(pattern = r"^\s*[^:/\s]*\s*$"))]
    pub target_host: Option<String>,
    #[cfg_attr(feature = "contract", schema(minimum = 1, maximum = 65535))]
    pub target_port: Option<u16>,
    /// Generated 48-character lowercase-hex admin key. Without one, the device
    /// keeps the stored key.
    #[cfg_attr(feature = "contract", schema(pattern = "^[0-9a-f]{48}$"))]
    pub admin_key: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TargetSettingsRequest {
    /// Hostname or IP without a scheme, port, path, or spaces. Empty clears
    /// the target.
    #[cfg_attr(feature = "contract", schema(pattern = r"^\s*[^:/\s]*\s*$"))]
    pub target_host: String,
    #[cfg_attr(feature = "contract", schema(minimum = 1, maximum = 65535))]
    pub target_port: Option<u16>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TransportModeRequest {
    pub mode: crate::transport::TransportMode,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Name one built-in board or describe a custom one.
pub struct BoardSettingsRequest {
    pub board_id: Option<String>,
    pub descriptor: Option<Board>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Audio values are validated against `/api/status.capabilities`.
pub struct AudioSettingsRequest {
    pub input_line: u8,
    pub input_gain: u8,
    pub adc_attenuation_db: u8,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AnalogPassthroughSettingsRequest {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Assign one board LED, named by its capabilities id, a new role.
pub struct LedSettingsRequest {
    pub id: String,
    pub role: crate::led::LedRole,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Assign one board button, named by its capabilities id, a new action.
pub struct ButtonSettingsRequest {
    pub id: String,
    pub action: crate::button::ButtonAction,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Runtime streaming control; the choice is not persisted and a reboot
/// resumes streaming.
pub struct StreamRequest {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ActiveAudioProfileRequest {
    /// Null returns to custom audio settings.
    pub profile_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct NameSettingsRequest {
    /// The name in mDNS too, which expects Unicode normalization form C there
    /// (RFC 6763). The device keeps the text as sent. Empty clears the name.
    #[cfg_attr(feature = "contract", schema(max_length = 32))]
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AdminKeySettingsRequest {
    /// Generated 48-character lowercase-hex admin key.
    #[cfg_attr(
        feature = "contract",
        schema(min_length = 48, max_length = 48, pattern = "^[0-9a-f]{48}$")
    )]
    pub admin_key: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct FirmwareSettingsRequest {
    pub auto_update_schedule: AutoUpdateScheduleRequest,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum AutoUpdateScheduleRequest {
    Disabled,
    Daily,
    Weekly,
}

impl From<crate::config::AutoUpdateSchedule> for AutoUpdateScheduleRequest {
    fn from(value: crate::config::AutoUpdateSchedule) -> Self {
        match value {
            crate::config::AutoUpdateSchedule::Disabled => Self::Disabled,
            crate::config::AutoUpdateSchedule::Daily => Self::Daily,
            crate::config::AutoUpdateSchedule::Weekly => Self::Weekly,
        }
    }
}

#[derive(Default, Deserialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
/// Without an address, the device installs the latest release if it is newer.
pub struct InstallUpdateRequest {
    /// Address of a custom image to install instead, whatever its version. It
    /// needs a signature of the key that the device trusts. Query parameters
    /// are preserved; userinfo and fragments are rejected.
    #[cfg_attr(
        feature = "contract",
        schema(pattern = r"^https?://[^/?#@\s]+(?:[/?][^#\s]*)?$")
    )]
    pub url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_dtos_reject_fields_outside_the_contract() {
        let result = serde_json::from_str::<AudioSettingsRequest>(
            r#"{"input_line":2,"input_gain":0,"adc_attenuation_db":0,"unexpected":true}"#,
        );
        assert!(result.is_err());
    }

    #[test]
    fn a_wifi_request_needs_only_a_name() {
        let request: WifiSettingsRequest =
            serde_json::from_str(r#"{"ssid":"Studio WiFi"}"#).expect("valid request");
        assert_eq!(request.ssid, "Studio WiFi");
        assert!(!request.open_network);
        assert!(request.password.is_none() && request.admin_key.is_none());
    }
}
