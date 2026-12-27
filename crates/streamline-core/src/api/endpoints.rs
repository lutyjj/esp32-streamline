//! HTTP route table and OpenAPI generation.
//!
//! The `endpoint!` macro declares each route's metadata and, under the
//! `contract` feature, the utoipa operation that generates its OpenAPI path.
//! Request and response DTOs live in the sibling `requests`/`responses`
//! modules and are imported here for that generation pass.

#[cfg(feature = "contract")]
use super::{
    requests::{
        ActiveAudioProfileRequest, AdminKeySettingsRequest, AnalogPassthroughSettingsRequest,
        AudioProfilesSettingsRequest, AudioSettingsRequest, BoardSettingsRequest,
        ButtonSettingsRequest, FirmwareSettingsRequest, LedSettingsRequest, NameSettingsRequest,
        OtaUpdateRequest, StreamRequest, TargetSettingsRequest, TransportSettingsRequest,
        WifiSettingsRequest,
    },
    responses::{
        Ack, BoardCatalogResponse, BridgesResponse, CoredumpResponse, ErrorResponse,
        FactoryResetResponse, LogsResponse, SettingsResponse, StatusResponse, TransportKeyResponse,
    },
};
#[cfg(feature = "contract")]
use crate::health::HealthReport;
#[cfg(feature = "contract")]
use crate::profiles::AudioProfileCatalog;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub method: HttpMethod,
    pub path: &'static str,
    pub auth: bool,
}

/// What a restart costs before commissioning, on each operation that restarts then.
#[cfg(feature = "contract")]
const LOSES_STAGED_SETTINGS: &str = "Before Wi-Fi is set up, the restart loses every setting except the board and the saved profiles.";

/// Declares one operation for the router and for the generated contract. Every
/// `post` changes the device, so all of them need the admin key and answer the
/// complete [`crate::mutation::MutationError`] taxonomy.
macro_rules! endpoint {
    ($name:ident, $operation:ident, get, $path:literal, public, $($contract:tt)*) => {
        endpoint!(@declare $name, $operation, Get, get, $path, false, $($contract)*);
    };
    ($name:ident, $operation:ident, get, $path:literal, authenticated, $($contract:tt)*) => {
        endpoint!(
            @declare $name, $operation, Get, get, $path, true,
            security(("digest_auth" = [])),
            $($contract)*
        );
    };
    ($name:ident, $operation:ident, post, $path:literal, mutation($success:literal, $body:ty) $(, $($contract:tt)+)?) => {
        endpoint!(
            @declare $name, $operation, Post, post, $path, true,
            security(("digest_auth" = [])),
            $($($contract)+,)?
            responses(
                (status = $success, description = "Success", body = $body),
                (status = 400, description = "Bad request", body = ErrorResponse),
                (status = 401, description = "Unauthorized", body = ErrorResponse),
                (status = 409, description = "Conflict", body = ErrorResponse),
                (status = 503, description = "Service unavailable", body = ErrorResponse),
                (status = 500, description = "Internal server error", body = ErrorResponse)
            )
        );
    };
    (@declare $name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, $auth:literal, $($contract:tt)*) => {
        pub const $name: Endpoint = Endpoint {
            method: HttpMethod::$method,
            path: $path,
            auth: $auth,
        };
        #[cfg(feature = "contract")]
        #[allow(dead_code)]
        #[utoipa::path($verb, path = $path, $($contract)*)]
        fn $operation() {}
    };
}

endpoint!(
    GET_STATUS,
    get_status,
    get,
    "/api/status",
    public,
    summary = "Read device status",
    responses((status = 200, description = "Success", body = StatusResponse))
);
endpoint!(
    GET_HEALTH,
    get_health,
    get,
    "/api/health",
    public,
    summary = "Read startup health",
    responses(
        (status = 200, description = "Success", body = HealthReport),
        (
            status = 503,
            description = "Service unavailable",
            body = HealthReport
        )
    )
);
endpoint!(
    GET_METRICS,
    get_metrics,
    get,
    "/api/metrics",
    public,
    summary = "Read Prometheus metrics",
    responses((
        status = 200,
        description = "Success",
        content_type = "text/plain",
        body = String
    ))
);
endpoint!(
    GET_LOGS,
    get_logs,
    get,
    "/api/logs",
    authenticated,
    summary = "Read the device log this boot and the one before it",
    responses(
        (status = 200, description = "Success", body = LogsResponse),
        (
            status = 401,
            description = "Unauthorized",
            body = ErrorResponse
        ),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        )
    )
);
endpoint!(
    GET_COREDUMP,
    get_coredump,
    get,
    "/api/coredump",
    authenticated,
    summary = "Read whether a crash dump is stored",
    responses(
        (
            status = 200,
            description = "Success",
            body = CoredumpResponse
        ),
        (
            status = 401,
            description = "Unauthorized",
            body = ErrorResponse
        ),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        )
    )
);
endpoint!(
    DOWNLOAD_COREDUMP,
    download_coredump,
    get,
    "/api/coredump/image",
    authenticated,
    summary = "Download the stored crash dump for off-device analysis",
    responses(
        (status = 200, description = "Success", content_type = "application/octet-stream", body = Vec<u8>),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 404, description = "Not found", body = ErrorResponse),
        (status = 503, description = "Service unavailable", body = ErrorResponse)
    )
);
endpoint!(
    ERASE_COREDUMP,
    erase_coredump,
    post,
    "/api/coredump/erase",
    mutation(200, Ack),
    summary = "Erase the stored crash dump"
);
endpoint!(
    GET_SETTINGS,
    get_settings,
    get,
    "/api/settings",
    public,
    summary = "Read device settings",
    responses((
        status = 200,
        description = "Success",
        body = SettingsResponse
    ))
);
endpoint!(
    GET_AUDIO_PROFILES,
    get_audio_profiles,
    get,
    "/api/audio-profiles",
    public,
    summary = "Read saved audio profiles",
    responses((
        status = 200,
        description = "Success",
        body = AudioProfileCatalog
    ))
);
endpoint!(
    LIST_BOARDS,
    list_boards,
    get,
    "/api/boards",
    public,
    summary = "List board capabilities",
    responses((
        status = 200,
        description = "Success",
        body = BoardCatalogResponse
    ))
);
endpoint!(
    LIST_BRIDGES,
    list_bridges,
    get,
    "/api/bridges",
    public,
    summary = "Browse the network for bridges",
    description = "Browses DNS-SD for `_streamline._tcp` for up to three seconds, keeping the first eight answers; a request within two seconds of the last browse's end gets that browse's bridges. A result suggests a stream target; the device saves nothing. Unavailable on the setup network or when mDNS did not start.",
    responses(
        (
            status = 200,
            description = "Success",
            body = BridgesResponse
        ),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        )
    )
);
endpoint!(
    GET_OPENAPI,
    get_openapi,
    get,
    "/api/openapi.json",
    public,
    summary = "Read the OpenAPI contract",
    responses((status = 200, description = "Success", body = Object))
);
endpoint!(
    SET_WIFI,
    set_wifi,
    post,
    "/api/settings/wifi",
    mutation(200, Ack),
    summary = "Set Wi-Fi settings",
    request_body(
        content = WifiSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_TARGET,
    set_target,
    post,
    "/api/settings/target",
    mutation(200, Ack),
    summary = "Set stream target",
    request_body(
        content = TargetSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_TRANSPORT_MODE,
    set_transport_mode,
    post,
    "/api/settings/transport",
    mutation(200, Ack),
    summary = "Set the PCM transport mode",
    request_body(
        content = TransportSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    STAGE_TRANSPORT_KEY,
    stage_transport_key,
    post,
    "/api/transport/keys/stage",
    mutation(200, TransportKeyResponse),
    summary = "Generate and stage a per-device PCM transport key"
);
endpoint!(
    VERIFY_TRANSPORT_KEY,
    verify_transport_key,
    post,
    "/api/transport/keys/verify",
    mutation(200, Ack),
    summary = "Verify the pending PCM transport key against the bridge"
);
endpoint!(
    ACTIVATE_TRANSPORT_KEY,
    activate_transport_key,
    post,
    "/api/transport/keys/activate",
    mutation(200, Ack),
    summary = "Activate the verified PCM transport key"
);
endpoint!(
    DISCARD_TRANSPORT_KEY,
    discard_transport_key,
    post,
    "/api/transport/keys/discard",
    mutation(200, Ack),
    summary = "Discard the pending PCM transport key"
);
endpoint!(
    RECOVER_TRANSPORT,
    recover_transport,
    post,
    "/api/transport/recover",
    mutation(200, TransportKeyResponse),
    summary = "Return to cleartext and replace an unusable pending key"
);
endpoint!(
    SET_BOARD,
    set_board,
    post,
    "/api/settings/board",
    mutation(200, Ack),
    summary = "Select a board descriptor",
    description = "Clears the saved profiles. Before Wi-Fi is set up, the restart loses every other setting too.",
    request_body(
        content = BoardSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_AUDIO,
    set_audio,
    post,
    "/api/settings/audio",
    mutation(200, Ack),
    summary = "Set audio levels",
    request_body(
        content = AudioSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_ANALOG_PASSTHROUGH,
    set_analog_passthrough,
    post,
    "/api/settings/analog-passthrough",
    mutation(200, Ack),
    summary = "Set the local analog output",
    request_body(
        content = AnalogPassthroughSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_LED,
    set_led,
    post,
    "/api/settings/led",
    mutation(200, Ack),
    summary = "Assign a role to a board LED",
    request_body(
        content = LedSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_BUTTON,
    set_button,
    post,
    "/api/settings/button",
    mutation(200, Ack),
    summary = "Assign an action to a board button",
    request_body(
        content = ButtonSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_AUDIO_PROFILES,
    set_audio_profiles,
    post,
    "/api/settings/audio-profiles",
    mutation(200, Ack),
    summary = "Replace saved audio profiles",
    request_body(
        content = AudioProfilesSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    ACTIVATE_AUDIO_PROFILE,
    activate_audio_profile,
    post,
    "/api/settings/audio-profile",
    mutation(200, Ack),
    summary = "Activate an audio profile",
    request_body(
        content = ActiveAudioProfileRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_NAME,
    set_name,
    post,
    "/api/settings/name",
    mutation(200, Ack),
    summary = "Set device name",
    request_body(
        content = NameSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_ADMIN_KEY,
    set_admin_key,
    post,
    "/api/settings/admin-key",
    mutation(200, Ack),
    summary = "Replace the admin key",
    request_body(
        content = AdminKeySettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_FIRMWARE,
    set_firmware,
    post,
    "/api/settings/firmware",
    mutation(200, Ack),
    summary = "Set the automatic update schedule",
    request_body(
        content = FirmwareSettingsRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    SET_STREAM,
    set_stream,
    post,
    "/api/stream",
    mutation(200, Ack),
    summary = "Pause or resume streaming to the bridge",
    request_body(
        content = StreamRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    CHECK_FOR_UPDATE,
    check_for_update,
    post,
    "/api/ota/check",
    mutation(202, Ack),
    summary = "Check for a firmware update"
);
endpoint!(
    INSTALL_UPDATE,
    install_update,
    post,
    "/api/ota/update",
    mutation(202, Ack),
    summary = "Install firmware",
    description = LOSES_STAGED_SETTINGS,
    request_body(
        content = OtaUpdateRequest,
        content_type = "application/x-www-form-urlencoded"
    )
);
endpoint!(
    ROLL_BACK_UPDATE,
    roll_back_update,
    post,
    "/api/ota/rollback",
    mutation(200, Ack),
    summary = "Roll back firmware",
    description = LOSES_STAGED_SETTINGS
);
endpoint!(
    UNLOCK_DEVICE,
    unlock_device,
    post,
    "/api/unlock",
    mutation(200, Ack),
    summary = "Verify the admin key"
);
endpoint!(
    RESTART_DEVICE,
    restart_device,
    post,
    "/api/restart",
    mutation(200, Ack),
    summary = "Restart the device",
    description = LOSES_STAGED_SETTINGS
);
endpoint!(
    FACTORY_RESET_DEVICE,
    factory_reset_device,
    post,
    "/api/factory-reset",
    mutation(200, FactoryResetResponse),
    summary = "Factory-reset the device"
);

pub const ENDPOINTS: &[Endpoint] = &[
    GET_STATUS,
    GET_HEALTH,
    GET_METRICS,
    GET_LOGS,
    GET_COREDUMP,
    DOWNLOAD_COREDUMP,
    ERASE_COREDUMP,
    GET_SETTINGS,
    GET_AUDIO_PROFILES,
    LIST_BOARDS,
    LIST_BRIDGES,
    GET_OPENAPI,
    SET_WIFI,
    SET_TARGET,
    SET_TRANSPORT_MODE,
    STAGE_TRANSPORT_KEY,
    VERIFY_TRANSPORT_KEY,
    ACTIVATE_TRANSPORT_KEY,
    DISCARD_TRANSPORT_KEY,
    RECOVER_TRANSPORT,
    SET_BOARD,
    SET_AUDIO,
    SET_ANALOG_PASSTHROUGH,
    SET_LED,
    SET_BUTTON,
    SET_AUDIO_PROFILES,
    ACTIVATE_AUDIO_PROFILE,
    SET_NAME,
    SET_ADMIN_KEY,
    SET_FIRMWARE,
    SET_STREAM,
    CHECK_FOR_UPDATE,
    INSTALL_UPDATE,
    ROLL_BACK_UPDATE,
    UNLOCK_DEVICE,
    RESTART_DEVICE,
    FACTORY_RESET_DEVICE,
];

/// Reads that run without the control lock: they touch no device
/// configuration and can block for seconds, which would hold up buttons and
/// the main loop.
pub const OUTSIDE_CONTROL: &[Endpoint] = &[LIST_BRIDGES];

/// Operations that can restart the device or select another boot slot. The
/// route table refuses them with `409` while an update owns the boot slots.
pub const RESTARTING: &[Endpoint] = &[
    SET_WIFI,
    SET_TARGET,
    SET_TRANSPORT_MODE,
    ACTIVATE_TRANSPORT_KEY,
    SET_BOARD,
    SET_AUDIO,
    ACTIVATE_AUDIO_PROFILE,
    ROLL_BACK_UPDATE,
    RESTART_DEVICE,
    FACTORY_RESET_DEVICE,
];

#[cfg(feature = "contract")]
mod spec;

#[cfg(feature = "contract")]
pub fn openapi_json() -> String {
    spec::openapi().to_json().expect("serializable OpenAPI")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_write_declares_the_complete_runtime_taxonomy() {
        use std::collections::BTreeSet;

        use crate::mutation::MutationError;

        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../../../../docs/openapi.json"))
                .expect("docs/openapi.json parses");
        // The error statuses the runtime mapping can emit, straight from the
        // taxonomy, plus the adapter's auth failure.
        let mut expected: BTreeSet<u16> = [
            MutationError::InvalidInput(String::new()),
            MutationError::Conflict(String::new()),
            MutationError::Unavailable(String::new()),
            MutationError::Persistence(String::new()),
            MutationError::Internal(String::new()),
        ]
        .iter()
        .map(MutationError::status)
        .collect();
        expected.insert(401);

        for endpoint in ENDPOINTS {
            if endpoint.method != HttpMethod::Post {
                continue;
            }
            assert!(endpoint.auth, "{}", endpoint.path);
            let declared: BTreeSet<u16> = spec["paths"][endpoint.path]["post"]["responses"]
                .as_object()
                .unwrap_or_else(|| panic!("responses for {}", endpoint.path))
                .keys()
                .map(|code| code.parse().expect("numeric status"))
                .filter(|status| *status >= 400)
                .collect();
            assert_eq!(declared, expected, "response set for {}", endpoint.path);
        }
    }

    #[test]
    fn every_restarting_endpoint_is_a_declared_write() {
        for endpoint in RESTARTING {
            assert!(ENDPOINTS.contains(endpoint), "{}", endpoint.path);
            assert_eq!(endpoint.method, HttpMethod::Post, "{}", endpoint.path);
        }
    }

    #[test]
    fn only_public_reads_skip_the_control_lock() {
        for endpoint in OUTSIDE_CONTROL {
            assert!(ENDPOINTS.contains(endpoint), "{}", endpoint.path);
            assert_eq!(endpoint.method, HttpMethod::Get, "{}", endpoint.path);
            assert!(!endpoint.auth, "{}", endpoint.path);
        }
    }

    #[test]
    fn endpoint_method_and_path_pairs_are_unique() {
        for (index, endpoint) in ENDPOINTS.iter().enumerate() {
            assert!(endpoint.path.starts_with("/api/"));
            assert!(
                !ENDPOINTS[index + 1..]
                    .iter()
                    .any(|other| other.method == endpoint.method && other.path == endpoint.path)
            );
        }
    }
}
