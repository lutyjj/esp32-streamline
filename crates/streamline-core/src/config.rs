//! Validated provisioning settings. Audio bounds come from the resolved
//! board descriptor (`crate::board`), so validation stays host-testable
//! and cannot diverge from what the device advertises.

use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    board::{Board, Button, Led},
    button::ButtonAction,
    led::LedRole,
    transport::{TransportError, TransportSettings},
};

pub const MIN_PORT: u16 = 1;
/// Longest Wi-Fi network name, in bytes, as 802.11 limits an SSID.
pub const MAX_SSID_BYTES: usize = 32;
/// Longest friendly device name, in characters. Fits a browser tab title.
pub const MAX_DEVICE_NAME_CHARS: usize = 32;
/// Admin keys are generated, never composed by hand: exactly 24 random bytes
/// rendered as lowercase hexadecimal. One exact shape keeps runtime
/// validation, the OpenAPI schema, and every client in agreement.
pub const ADMIN_KEY_HEX_CHARS: usize = 48;
/// The canonical admin-key shape as the OpenAPI schema declares it.
pub const ADMIN_KEY_PATTERN: &str = "^[0-9a-f]{48}$";
/// A valid admin key for tests across modules, in the canonical form.
#[cfg(test)]
pub(crate) const TEST_ADMIN_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

/// Whether an admin key is in the canonical generated form.
pub fn is_canonical_admin_key(secret: &str) -> bool {
    secret.len() == ADMIN_KEY_HEX_CHARS
        && secret
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The bridge host pattern the contract states: a name or address without a
/// scheme, port, path, or inner spaces. The device trims the edges.
pub const TARGET_HOST_PATTERN: &str = r"^\s*[^:/\s]*\s*$";
/// A Wi-Fi network name without NUL; its byte limit rides `maxLength` as the
/// character limit it implies.
pub const WIFI_SSID_PATTERN: &str = r"^[^\u0000]*$";
/// A WPA2 password as the contract states it: empty, 8 to 63 ASCII characters
/// other than NUL, 64 hexadecimal digits, or any value with a character beyond
/// ASCII, which the device measures in bytes.
pub const WIFI_PASSWORD_PATTERN: &str =
    r"^(?:[\u0001-\u007F]{8,63}|[0-9A-Fa-f]{64}|[^\u0000]*[^\u0000-\u007F][^\u0000]*)?$";

/// Whether a host character is a space: Unicode white space plus the
/// byte-order mark, which JSON Schema's `\s` also matches. U+0085 is the one
/// character only the device treats as a space, which leaves the schema the
/// looser of the two.
fn is_host_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{FEFF}'
}

/// Whether a WPA2 password is one the station can use: an 8 to 63 byte
/// passphrase or the 64-digit hexadecimal key itself, without NUL.
pub fn is_valid_wifi_password(password: &str) -> bool {
    let bytes = password.as_bytes();
    !password.contains('\0')
        && ((8..=63).contains(&bytes.len())
            || (bytes.len() == 64 && bytes.iter().all(u8::is_ascii_hexdigit)))
}
/// Version stamped into persisted configuration. An incompatible stored version is
/// treated as unconfigured so the device re-commissions rather than booting without
/// an admin key.
pub const CONFIG_SCHEMA_VERSION: u8 = 2;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[repr(u8)]
pub enum AutoUpdateSchedule {
    Disabled = 0,
    Daily = 1,
    Weekly = 2,
}

impl AutoUpdateSchedule {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "disabled" => Some(Self::Disabled),
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Daily => "daily",
            Self::Weekly => "weekly",
        }
    }

    pub const fn interval(self) -> Option<Duration> {
        match self {
            Self::Disabled => None,
            Self::Daily => Some(Duration::from_hours(24)),
            Self::Weekly => Some(Duration::from_hours(168)),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct AudioSettings {
    /// Selected input, one of the resolved board's advertised lines.
    pub input_line: u8,
    pub input_gain: u8,
    pub adc_attenuation_db: u8,
}

impl AudioSettings {
    pub fn validate(self, board: &Board) -> Result<Self, ConfigError> {
        if !board.accepts_line(self.input_line) {
            return Err(ConfigError::InvalidInputLine);
        }
        if self.input_gain > board.input_gain_max {
            return Err(ConfigError::InvalidInputGain);
        }
        if self.adc_attenuation_db > board.adc_atten_max_db {
            return Err(ConfigError::InvalidAdcAttenuation);
        }
        Ok(self)
    }

    #[must_use]
    pub fn compatible_with(self, board: &Board) -> Self {
        Self {
            input_line: if board.accepts_line(self.input_line) {
                self.input_line
            } else {
                board.default_line()
            },
            input_gain: self.input_gain.min(board.input_gain_max),
            adc_attenuation_db: self.adc_attenuation_db.min(board.adc_atten_max_db),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NetworkSettings<'a> {
    pub ssid: &'a str,
    pub target_host: &'a str,
    pub target_port: u16,
}

impl NetworkSettings<'_> {
    pub fn validate(self) -> Result<Self, ConfigError> {
        if self.ssid.is_empty() {
            return Err(ConfigError::MissingSsid);
        }
        if self.ssid.len() > MAX_SSID_BYTES || self.ssid.contains('\0') {
            return Err(ConfigError::MalformedSsid);
        }
        self.validate_target()
    }

    /// The stream target's own rules, which hold before an SSID exists.
    pub fn validate_target(self) -> Result<Self, ConfigError> {
        if self
            .target_host
            .contains(|character: char| matches!(character, ':' | '/') || is_host_space(character))
        {
            return Err(ConfigError::MalformedTargetHost);
        }
        if self.target_port < MIN_PORT {
            return Err(ConfigError::InvalidTargetPort);
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    MissingSsid,
    MalformedSsid,
    MalformedWifiPassword,
    /// A protected network needs a password and none is stored to keep.
    MissingWifiPassword,
    /// An open network takes no password.
    PasswordForOpenNetwork,
    MalformedTargetHost,
    InvalidTargetPort,
    InvalidInputLine,
    InvalidInputGain,
    InvalidAdcAttenuation,
    UnsupportedAnalogPassthrough,
    UnknownLed,
    UnknownButton,
    MalformedAdminKey,
    DeviceNameTooLong,
    InvalidTransport(TransportError),
}

/// The reason a person reads beside the refused field.
impl std::fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSsid => formatter.write_str("A network name is required."),
            Self::MalformedSsid => write!(
                formatter,
                "A network name is at most {MAX_SSID_BYTES} bytes, without NUL."
            ),
            Self::MalformedWifiPassword => formatter.write_str(
                "A Wi-Fi password is 8 to 63 bytes, or the 64-digit hexadecimal key, without NUL.",
            ),
            Self::MissingWifiPassword => formatter
                .write_str("A protected network needs its password; the device stores none."),
            Self::PasswordForOpenNetwork => formatter.write_str("An open network has no password."),
            Self::MalformedTargetHost => formatter.write_str(
                "A bridge host is a name or address, without a scheme, port, path, or spaces.",
            ),
            Self::InvalidTargetPort => {
                write!(formatter, "A port is a number from {MIN_PORT} to 65535.")
            }
            Self::InvalidInputLine => formatter.write_str("This board has no such input line."),
            Self::InvalidInputGain => {
                formatter.write_str("The input gain is above this board's maximum.")
            }
            Self::InvalidAdcAttenuation => {
                formatter.write_str("The attenuation is above this board's maximum.")
            }
            Self::UnsupportedAnalogPassthrough => {
                formatter.write_str("This board has no local output.")
            }
            Self::UnknownLed => formatter.write_str("This board has no such LED."),
            Self::UnknownButton => formatter.write_str("This board has no such button."),
            Self::MalformedAdminKey => write!(
                formatter,
                "An admin key is {ADMIN_KEY_HEX_CHARS} lowercase hexadecimal digits."
            ),
            Self::DeviceNameTooLong => write!(
                formatter,
                "A device name is at most {MAX_DEVICE_NAME_CHARS} characters."
            ),
            Self::InvalidTransport(error) => write!(formatter, "{error}"),
        }
    }
}

/// The application-owned configuration loaded from persistent storage.
///
/// The configuration is intentionally independent of ESP-IDF types. Hardware
/// adapters translate it only at their boundary, so validation can be tested
/// on the host and used by both the setup HTTP service and boot path.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeConfig {
    pub ssid: String,
    /// Empty for an open network; see [`RuntimeConfig::open_network`].
    pub password: String,
    /// Bridge host the PCM stream is sent to. Empty means no bridge is
    /// configured yet: the device joins Wi-Fi and serves the console but does
    /// not stream.
    pub target_host: String,
    pub target_port: u16,
    /// PCM transport policy and write-only per-device keys.
    pub transport: TransportSettings,
    /// Admin key required on the mutating HTTP API. Set during commissioning
    /// and write-only: it is persisted but never returned through the API.
    pub admin_key: String,
    /// Friendly name that tells devices apart in the console and browser tab.
    /// Empty means unnamed; clients fall back to the device's address.
    pub device_name: String,
    /// How often to install newer published releases while provisioned.
    pub auto_update_schedule: AutoUpdateSchedule,
    pub audio: AudioSettings,
    /// Whether the selected board's local analog output should be active.
    pub analog_passthrough_enabled: bool,
    /// Per-LED role assignments keyed by board LED id. A LED absent here uses
    /// its descriptor default role.
    pub led_roles: BTreeMap<String, LedRole>,
    /// Per-button action assignments keyed by board button id. A button absent
    /// here fires its descriptor default action.
    pub button_actions: BTreeMap<String, ButtonAction>,
}

impl RuntimeConfig {
    /// Apply a bridge endpoint edit and invalidate verification tied to another endpoint.
    pub fn update_target(&mut self, host: Option<String>, port: Option<u16>) {
        let host = host.map(|value| value.trim_matches(is_host_space).to_owned());
        if host
            .as_ref()
            .is_some_and(|value| value != &self.target_host)
            || port.is_some_and(|value| value != self.target_port)
        {
            self.transport.keys.reset_pending_verification();
        }
        if let Some(host) = host {
            self.target_host = host;
        }
        if let Some(port) = port {
            self.target_port = port;
        }
    }

    /// Every rule a durable configuration satisfies.
    pub fn validate(&self, board: &Board) -> Result<(), ConfigError> {
        self.network().validate()?;
        if !self.open_network() && !is_valid_wifi_password(&self.password) {
            return Err(ConfigError::MalformedWifiPassword);
        }
        if !is_canonical_admin_key(&self.admin_key) {
            return Err(ConfigError::MalformedAdminKey);
        }
        self.validate_device_settings(board)
    }

    /// Whether the saved network is open: it has a name and no password, which
    /// is how ESP-IDF's station reads an open network.
    pub fn open_network(&self) -> bool {
        !self.ssid.is_empty() && self.password.is_empty()
    }

    /// The rules that hold before commissioning. The SSID and the admin key
    /// stay blank until the commissioning write supplies them, so a setup-mode
    /// write is checked against everything else (see
    /// [`crate::mode::ConfigWrite::Stage`]).
    pub fn validate_staged(&self, board: &Board) -> Result<(), ConfigError> {
        self.network().validate_target()?;
        self.validate_device_settings(board)
    }

    fn network(&self) -> NetworkSettings<'_> {
        NetworkSettings {
            ssid: &self.ssid,
            target_host: &self.target_host,
            target_port: self.target_port,
        }
    }

    fn validate_device_settings(&self, board: &Board) -> Result<(), ConfigError> {
        if self.device_name.chars().count() > MAX_DEVICE_NAME_CHARS {
            return Err(ConfigError::DeviceNameTooLong);
        }
        self.transport
            .validate()
            .map_err(ConfigError::InvalidTransport)?;
        self.audio.validate(board)?;
        if self.analog_passthrough_enabled && board.analog_passthrough.is_none() {
            return Err(ConfigError::UnsupportedAnalogPassthrough);
        }
        if self.led_roles.keys().any(|id| !board.has_led(id)) {
            return Err(ConfigError::UnknownLed);
        }
        if self.button_actions.keys().any(|id| !board.has_button(id)) {
            return Err(ConfigError::UnknownButton);
        }
        Ok(())
    }

    #[must_use]
    pub fn with_board_compatible_with(mut self, board: &Board) -> Self {
        self.audio = self.audio.compatible_with(board);
        if board.analog_passthrough.is_none() {
            self.analog_passthrough_enabled = false;
        }
        self.led_roles.retain(|id, _| board.has_led(id));
        self.button_actions.retain(|id, _| board.has_button(id));
        self
    }

    /// The role a board LED renders: the user's assignment if set, otherwise the
    /// descriptor default.
    pub fn led_role(&self, led: &Led) -> LedRole {
        self.led_roles
            .get(&led.id)
            .copied()
            .unwrap_or(led.default_role)
    }

    /// The action a board button fires: the user's assignment if set, otherwise
    /// the descriptor default.
    pub fn button_action(&self, button: &Button) -> ButtonAction {
        self.button_actions
            .get(&button.id)
            .copied()
            .unwrap_or(button.default_action)
    }

    /// Whether any board LED currently renders the device status, so status has
    /// a visible indicator.
    pub fn shows_status_indicator(&self, board: &Board) -> bool {
        board
            .leds
            .iter()
            .any(|led| self.led_role(led) == LedRole::Status)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{AudioSettings, AutoUpdateSchedule, ConfigError, NetworkSettings, RuntimeConfig};
    use crate::board::{
        self, Board, Button, CodecSpec, I2cPins, I2sPins, InputOption, Led, PinMap,
    };
    use crate::button::ButtonAction;
    use crate::led::LedRole;
    use crate::transport::TransportSettings;

    #[test]
    fn accepts_the_deployed_network_shape() {
        let settings = NetworkSettings {
            ssid: "studio",
            target_host: "192.0.2.10",
            target_port: 39_000,
        };

        assert_eq!(settings.validate(), Ok(settings));
    }

    #[test]
    fn accepts_an_unset_target_host() {
        let settings = NetworkSettings {
            ssid: "studio",
            target_host: "",
            target_port: 39_000,
        };

        assert_eq!(settings.validate(), Ok(settings));
    }

    #[test]
    fn rejects_target_urls_and_ports() {
        for target_host in ["tcp://192.0.2.10", "192.0.2.10:39000"] {
            let settings = NetworkSettings {
                ssid: "studio",
                target_host,
                target_port: 39_000,
            };
            assert!(settings.validate().is_err());
        }

        let invalid_port = NetworkSettings {
            ssid: "studio",
            target_host: "192.0.2.10",
            target_port: 0,
        };
        assert_eq!(invalid_port.validate(), Err(ConfigError::InvalidTargetPort));
    }

    #[test]
    fn validates_audio_against_the_board() {
        let board = default_board();
        assert_eq!(
            AudioSettings {
                input_line: 3,
                input_gain: 0,
                adc_attenuation_db: 0,
            }
            .validate(&board),
            Err(ConfigError::InvalidInputLine)
        );
        assert_eq!(
            AudioSettings {
                input_line: 2,
                input_gain: board.input_gain_max + 1,
                adc_attenuation_db: 0,
            }
            .validate(&board),
            Err(ConfigError::InvalidInputGain)
        );
        assert_eq!(
            AudioSettings {
                input_line: 2,
                input_gain: 0,
                adc_attenuation_db: board.adc_atten_max_db + 1,
            }
            .validate(&board),
            Err(ConfigError::InvalidAdcAttenuation)
        );
    }

    #[test]
    fn adapts_audio_to_a_board_contract() {
        let board = Board {
            id: "test-board".to_owned(),
            name: "test board".to_owned(),
            codec: CodecSpec {
                driver: "es8388".to_owned(),
                i2c_address: 0x10,
            },
            pins: PinMap {
                i2c: I2cPins { sda: 4, scl: 5 },
                i2s: I2sPins {
                    mclk: 12,
                    bclk: 13,
                    ws: 14,
                    din: 35,
                },
            },
            leds: Vec::new(),
            buttons: Vec::new(),
            analog_passthrough: None,
            input_lines: vec![InputOption {
                line: 7,
                label: "test input".to_owned(),
            }],
            input_gain_max: 20,
            adc_atten_max_db: 6,
        };

        assert_eq!(
            AudioSettings {
                input_line: 2,
                input_gain: 80,
                adc_attenuation_db: 48,
            }
            .compatible_with(&board),
            AudioSettings {
                input_line: 7,
                input_gain: 20,
                adc_attenuation_db: 6,
            }
        );
    }

    fn sample_runtime_config() -> super::RuntimeConfig {
        super::RuntimeConfig {
            ssid: "studio".to_owned(),
            password: "test-password".to_owned(),
            target_host: "bridge.local".to_owned(),
            target_port: 39_000,
            transport: TransportSettings::default(),
            admin_key: super::TEST_ADMIN_KEY.to_owned(),
            device_name: String::new(),
            auto_update_schedule: AutoUpdateSchedule::Daily,
            audio: AudioSettings {
                input_line: 2,
                input_gain: 0,
                adc_attenuation_db: 0,
            },
            analog_passthrough_enabled: false,
            led_roles: BTreeMap::new(),
            button_actions: BTreeMap::new(),
        }
    }

    /// The contract's Wi-Fi and host patterns admit every value the device
    /// accepts, and agree with it on every ASCII value. Hosts go through the
    /// edit a write applies, which trims their edges.
    #[test]
    fn contract_patterns_never_refuse_what_the_device_accepts() {
        use super::{
            MAX_SSID_BYTES, TARGET_HOST_PATTERN, WIFI_PASSWORD_PATTERN, WIFI_SSID_PATTERN,
            is_valid_wifi_password,
        };

        let pattern = |source| regex::Regex::new(source).expect("valid pattern");
        let password = pattern(WIFI_PASSWORD_PATTERN);
        let long = "x".repeat(63);
        let too_long = "x".repeat(64);
        let hex = "aB3".repeat(21) + "f";
        let wide = "é".repeat(31);
        let too_wide = "é".repeat(32);
        for candidate in [
            "seven77",
            "eight888",
            &long,
            &too_long,
            &hex,
            "pässwö",
            &wide,
            &too_wide,
            "nul\0inside",
        ] {
            let accepted = is_valid_wifi_password(candidate);
            let matched = password.is_match(candidate);
            if candidate.is_ascii() {
                assert_eq!(matched, accepted, "{candidate:?}");
            } else {
                assert!(matched || !accepted, "{candidate:?}");
            }
        }
        assert!(
            password.is_match(""),
            "an empty password keeps the stored one"
        );

        let ssid = pattern(WIFI_SSID_PATTERN);
        for candidate in ["home", "café 5G", &"s".repeat(MAX_SSID_BYTES), "a\0b"] {
            let settings = NetworkSettings {
                ssid: candidate,
                target_host: "",
                target_port: 1,
            };
            let fits = ssid.is_match(candidate) && candidate.chars().count() <= MAX_SSID_BYTES;
            assert!(fits || settings.validate().is_err(), "{candidate:?}");
        }

        // The Rust engine reads `\s` as Unicode white space, which leaves out
        // the byte-order mark that JSON Schema's `\s` includes, so the probe
        // adds it.
        let host = pattern(&TARGET_HOST_PATTERN.replace(r"\s", r"[\s\u{FEFF}]"));
        for candidate in [
            "bridge.local",
            "192.0.2.20",
            "",
            "  bridge.local  ",
            "my bridge",
            "a\u{FEFF}b",
            "\u{FEFF}bridge.local",
            "host:39000",
            "http://x",
        ] {
            let mut config = sample_runtime_config();
            config.update_target(Some(candidate.to_owned()), None);
            let accepted = config.network().validate_target().is_ok();
            assert_eq!(host.is_match(candidate), accepted, "{candidate:?}");
        }
    }

    #[test]
    fn validates_an_owned_runtime_configuration() {
        assert_eq!(sample_runtime_config().validate(&default_board()), Ok(()));
    }

    #[test]
    fn a_staged_configuration_waives_only_what_commissioning_supplies() {
        let mut config = sample_runtime_config();
        config.ssid = String::new();
        config.admin_key = String::new();

        assert_eq!(
            config.validate(&default_board()),
            Err(ConfigError::MissingSsid)
        );
        assert_eq!(config.validate_staged(&default_board()), Ok(()));
    }

    #[test]
    fn a_staged_configuration_still_rejects_every_other_bad_value() {
        let staged = || {
            let mut config = sample_runtime_config();
            config.ssid = String::new();
            config.admin_key = String::new();
            config
        };

        let mut malformed_target = staged();
        malformed_target.target_host = "bridge.local:39000".to_owned();
        let mut long_name = staged();
        long_name.device_name = "x".repeat(super::MAX_DEVICE_NAME_CHARS + 1);
        let mut unknown_led = staged();
        unknown_led
            .led_roles
            .insert("no-such-led".to_owned(), LedRole::On);
        let mut unknown_button = staged();
        unknown_button
            .button_actions
            .insert("no-such-button".to_owned(), ButtonAction::Restart);
        let mut bad_audio = staged();
        bad_audio.audio.input_line = 99;

        for (config, expected) in [
            (malformed_target, ConfigError::MalformedTargetHost),
            (long_name, ConfigError::DeviceNameTooLong),
            (unknown_led, ConfigError::UnknownLed),
            (unknown_button, ConfigError::UnknownButton),
            (bad_audio, ConfigError::InvalidInputLine),
        ] {
            assert_eq!(
                config.validate_staged(&default_board()),
                Err(expected),
                "{expected:?}"
            );
        }
    }

    #[test]
    fn board_compatibility_disables_an_unsupported_local_output() {
        let mut config = sample_runtime_config();
        config.analog_passthrough_enabled = true;
        let mut board = default_board();
        board.analog_passthrough = None;

        assert_eq!(
            config.validate(&board),
            Err(ConfigError::UnsupportedAnalogPassthrough)
        );
        assert!(
            !config
                .with_board_compatible_with(&board)
                .analog_passthrough_enabled
        );
    }

    #[test]
    fn bounds_the_device_name_by_characters_not_bytes() {
        let mut config = sample_runtime_config();
        config.device_name = "ü".repeat(super::MAX_DEVICE_NAME_CHARS);
        assert_eq!(config.validate(&default_board()), Ok(()));

        config.device_name.push('x');
        assert_eq!(
            config.validate(&default_board()),
            Err(ConfigError::DeviceNameTooLong)
        );
    }

    #[test]
    fn accepts_only_the_canonical_admin_key_shape() {
        let mut config = sample_runtime_config();
        assert_eq!(config.validate(&default_board()), Ok(()));

        for invalid in [
            String::new(),
            "short".to_owned(),
            super::TEST_ADMIN_KEY.to_uppercase(),
            super::TEST_ADMIN_KEY[..47].to_owned(),
            format!("{}0", super::TEST_ADMIN_KEY),
            format!("{}g", &super::TEST_ADMIN_KEY[..47]),
            format!("{}é", &super::TEST_ADMIN_KEY[..47]),
        ] {
            config.admin_key = invalid.clone();
            assert_eq!(
                config.validate(&default_board()),
                Err(ConfigError::MalformedAdminKey),
                "must reject {invalid:?}",
            );
        }
    }

    #[test]
    fn persisted_configuration_requires_the_current_fields() {
        let value = serde_json::to_value(sample_runtime_config()).unwrap();
        for field in [
            "transport",
            "analog_passthrough_enabled",
            "led_roles",
            "button_actions",
        ] {
            let mut incomplete = value.clone();
            incomplete.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<RuntimeConfig>(incomplete).is_err(),
                "{field}"
            );
        }
        for field in ["contract_version", "mode", "keys"] {
            let mut incomplete = value.clone();
            incomplete["transport"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(
                serde_json::from_value::<RuntimeConfig>(incomplete).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn automatic_update_schedules_have_stable_api_and_storage_names() {
        for (name, stored, schedule) in [
            ("disabled", 0, AutoUpdateSchedule::Disabled),
            ("daily", 1, AutoUpdateSchedule::Daily),
            ("weekly", 2, AutoUpdateSchedule::Weekly),
        ] {
            assert_eq!(AutoUpdateSchedule::parse(name), Some(schedule));
            assert_eq!(schedule.as_str(), name);
            assert_eq!(schedule as u8, stored);
        }
        assert_eq!(AutoUpdateSchedule::parse("0 3 * * *"), None);
    }

    #[test]
    fn rejects_a_role_for_an_led_the_board_does_not_have() {
        let mut config = sample_runtime_config();
        config
            .led_roles
            .insert("nonexistent".to_owned(), LedRole::On);
        assert_eq!(
            config.validate(&default_board()),
            Err(ConfigError::UnknownLed)
        );
    }

    #[test]
    fn board_compatibility_drops_roles_for_absent_leds() {
        let mut config = sample_runtime_config();
        config.led_roles.insert("status".to_owned(), LedRole::On);
        config.led_roles.insert("ghost".to_owned(), LedRole::On);

        let compatible = config.with_board_compatible_with(&default_board());

        assert_eq!(compatible.led_roles.get("status"), Some(&LedRole::On));
        assert!(!compatible.led_roles.contains_key("ghost"));
    }

    #[test]
    fn effective_role_prefers_the_assignment_then_the_descriptor_default() {
        let led = Led {
            id: "status".to_owned(),
            label: "Status light".to_owned(),
            gpio: 22,
            active_low: false,
            default_role: LedRole::Status,
        };
        let mut config = sample_runtime_config();
        assert_eq!(config.led_role(&led), LedRole::Status);
        config.led_roles.insert("status".to_owned(), LedRole::Off);
        assert_eq!(config.led_role(&led), LedRole::Off);
    }

    #[test]
    fn status_indicator_visible_only_while_a_led_renders_it() {
        let board = default_board();
        let mut config = sample_runtime_config();
        assert!(config.shows_status_indicator(&board));
        config.led_roles.insert("status".to_owned(), LedRole::Off);
        assert!(!config.shows_status_indicator(&board));
    }

    #[test]
    fn rejects_an_action_for_a_button_the_board_does_not_have() {
        let mut config = sample_runtime_config();
        config
            .button_actions
            .insert("nonexistent".to_owned(), ButtonAction::Restart);
        assert_eq!(
            config.validate(&default_board()),
            Err(ConfigError::UnknownButton)
        );
    }

    #[test]
    fn board_compatibility_drops_actions_for_absent_buttons() {
        let mut config = sample_runtime_config();
        config
            .button_actions
            .insert("key1".to_owned(), ButtonAction::Restart);
        config
            .button_actions
            .insert("ghost".to_owned(), ButtonAction::Restart);

        let compatible = config.with_board_compatible_with(&default_board());

        assert_eq!(
            compatible.button_actions.get("key1"),
            Some(&ButtonAction::Restart)
        );
        assert!(!compatible.button_actions.contains_key("ghost"));
    }

    #[test]
    fn effective_action_prefers_the_assignment_then_the_descriptor_default() {
        let button = Button {
            id: "key1".to_owned(),
            label: "Key 1".to_owned(),
            gpio: 36,
            active_low: true,
            default_action: ButtonAction::ToggleStream,
        };
        let mut config = sample_runtime_config();
        assert_eq!(config.button_action(&button), ButtonAction::ToggleStream);
        config
            .button_actions
            .insert("key1".to_owned(), ButtonAction::None);
        assert_eq!(config.button_action(&button), ButtonAction::None);
    }

    fn default_board() -> Board {
        let catalog = board::builtin_catalog().expect("valid catalog");
        board::resolve(&catalog, None)
            .expect("default board")
            .clone()
    }
    #[test]
    fn an_empty_password_saves_an_open_network() {
        let board = default_board();
        let mut config = sample_runtime_config();
        assert!(!config.open_network());
        config.password.clear();
        assert!(config.open_network());
        assert_eq!(config.validate(&board), Ok(()));
    }

    #[test]
    fn wifi_credentials_match_the_driver_byte_bounds() {
        let board = default_board();
        let mut config = sample_runtime_config();
        for ssid in ["x".repeat(32), "é".repeat(16)] {
            config.ssid = ssid;
            assert_eq!(config.validate(&board), Ok(()));
        }
        for ssid in ["x".repeat(33), "é".repeat(17), "a\0b".into()] {
            config.ssid = ssid;
            assert_eq!(config.validate(&board), Err(ConfigError::MalformedSsid));
        }
        config.ssid = "studio".into();
        for password in ["x".repeat(8), "x".repeat(63), "a".repeat(64)] {
            config.password = password;
            assert_eq!(config.validate(&board), Ok(()));
        }
        for password in [
            "x".repeat(7),
            "x".repeat(64),
            "a".repeat(65),
            "abc\0defgh".into(),
        ] {
            config.password = password;
            assert_eq!(
                config.validate(&board),
                Err(ConfigError::MalformedWifiPassword)
            );
        }
    }
}
