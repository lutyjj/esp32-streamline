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
    pub contract: ResponseContract,
}

/// How an endpoint declares its response set in the generated spec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseContract {
    /// Endpoint-specific responses, written out in the declaration.
    Custom,
    /// A device-configuration mutation: one success status plus the complete
    /// [`crate::mutation::MutationError`] taxonomy and the auth failure. The
    /// `mutation` macro arm declares the set once; a test pins the generated
    /// artifact to the runtime taxonomy.
    Mutation { success: u16 },
}

/// What a restart costs before commissioning, on each operation that restarts then.
#[cfg(feature = "contract")]
const LOSES_STAGED_SETTINGS: &str = "Before Wi-Fi is set up, the restart loses every setting except the board and the saved profiles.";

macro_rules! endpoint {
    ($name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, public, $($contract:tt)*) => {
        pub const $name: Endpoint = Endpoint {
            method: HttpMethod::$method,
            path: $path,
            auth: false,
            contract: ResponseContract::Custom,
        };
        #[cfg(feature = "contract")]
        #[allow(dead_code)]
        #[utoipa::path($verb, path = $path, $($contract)*)]
        fn $operation() {}
    };
    ($name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, authenticated, $($contract:tt)*) => {
        pub const $name: Endpoint = Endpoint {
            method: HttpMethod::$method,
            path: $path,
            auth: true,
            contract: ResponseContract::Custom,
        };
        #[cfg(feature = "contract")]
        #[allow(dead_code)]
        #[utoipa::path(
            $verb,
            path = $path,
            security(("digest_auth" = [])),
            $($contract)*
        )]
        fn $operation() {}
    };
    ($name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, mutation($success:literal, $body:ty) $(,)?) => {
        endpoint!(@mutation $name, $operation, $method, $verb, $path, ($success, $body),);
    };
    ($name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, mutation($success:literal, $body:ty), $($contract:tt)+) => {
        endpoint!(@mutation $name, $operation, $method, $verb, $path, ($success, $body), $($contract)+,);
    };
    (@mutation $name:ident, $operation:ident, $method:ident, $verb:ident, $path:literal, ($success:literal, $body:ty), $($contract:tt)*) => {
        pub const $name: Endpoint = Endpoint {
            method: HttpMethod::$method,
            path: $path,
            auth: true,
            contract: ResponseContract::Mutation { success: $success },
        };
        #[cfg(feature = "contract")]
        #[allow(dead_code)]
        #[utoipa::path(
            $verb,
            path = $path,
            security(("digest_auth" = [])),
            $($contract)*
            responses(
                (status = $success, description = "Success", body = $body),
                (status = 400, description = "Bad request", body = ErrorResponse),
                (status = 401, description = "Unauthorized", body = ErrorResponse),
                (status = 409, description = "Conflict", body = ErrorResponse),
                (status = 503, description = "Service unavailable", body = ErrorResponse),
                (status = 500, description = "Internal server error", body = ErrorResponse)
            )
        )]
        fn $operation() {}
    };
}

endpoint!(
    STATUS,
    get_status,
    Get,
    get,
    "/api/status",
    public,
    summary = "Read device status",
    responses((status = 200, description = "Success", body = StatusResponse))
);
endpoint!(
    HEALTH,
    get_health,
    Get,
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
    METRICS,
    get_metrics,
    Get,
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
    LOGS,
    get_logs,
    Get,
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
    COREDUMP,
    get_coredump,
    Get,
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
    COREDUMP_IMAGE,
    get_coredump_image,
    Get,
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
    COREDUMP_ERASE,
    post_coredump_erase,
    Post,
    post,
    "/api/coredump/erase",
    authenticated,
    summary = "Erase the stored crash dump",
    responses(
        (status = 200, description = "Success", body = Ack),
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
    SETTINGS,
    get_settings,
    Get,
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
    AUDIO_PROFILES,
    get_audio_profiles,
    Get,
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
    BOARDS,
    get_boards,
    Get,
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
    BRIDGES,
    get_bridges,
    Get,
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
    OPENAPI,
    get_openapi,
    Get,
    get,
    "/api/openapi.json",
    public,
    summary = "Read the OpenAPI contract",
    responses((status = 200, description = "Success", body = Object))
);
endpoint!(
    SET_WIFI,
    set_wifi,
    Post,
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
    Post,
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
    SET_TRANSPORT,
    set_transport_mode,
    Post,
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
    TRANSPORT_KEY_STAGE,
    stage_transport_key,
    Post,
    post,
    "/api/transport/keys/stage",
    mutation(200, TransportKeyResponse),
    summary = "Generate and stage a per-device PCM transport key"
);
endpoint!(
    TRANSPORT_KEY_VERIFY,
    verify_transport_key,
    Post,
    post,
    "/api/transport/keys/verify",
    mutation(200, Ack),
    summary = "Verify the pending PCM transport key against the bridge"
);
endpoint!(
    TRANSPORT_KEY_ACTIVATE,
    activate_transport_key,
    Post,
    post,
    "/api/transport/keys/activate",
    mutation(200, Ack),
    summary = "Activate the verified PCM transport key"
);
endpoint!(
    TRANSPORT_KEY_DISCARD,
    discard_transport_key,
    Post,
    post,
    "/api/transport/keys/discard",
    mutation(200, Ack),
    summary = "Discard the pending PCM transport key"
);
endpoint!(
    TRANSPORT_RECOVER,
    recover_transport,
    Post,
    post,
    "/api/transport/recover",
    mutation(200, TransportKeyResponse),
    summary = "Return to cleartext and replace an unusable pending key"
);
endpoint!(
    SET_BOARD,
    set_board,
    Post,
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
    Post,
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
    Post,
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
    Post,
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
    Post,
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
    Post,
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
    SET_AUDIO_PROFILE,
    set_audio_profile,
    Post,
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
    Post,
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
    Post,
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
    Post,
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
    Post,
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
    OTA_CHECK,
    ota_check,
    Post,
    post,
    "/api/ota/check",
    mutation(202, Ack),
    summary = "Check for a firmware update"
);
endpoint!(
    OTA_UPDATE,
    ota_update,
    Post,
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
    OTA_ROLLBACK,
    ota_rollback,
    Post,
    post,
    "/api/ota/rollback",
    mutation(200, Ack),
    summary = "Roll back firmware",
    description = LOSES_STAGED_SETTINGS
);
endpoint!(
    UNLOCK,
    unlock,
    Post,
    post,
    "/api/unlock",
    authenticated,
    summary = "Verify the admin key",
    responses(
        (status = 200, description = "Success", body = Ack),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        ),
        (
            status = 401,
            description = "Unauthorized",
            body = ErrorResponse
        )
    )
);
endpoint!(
    RESTART,
    restart,
    Post,
    post,
    "/api/restart",
    authenticated,
    summary = "Restart the device",
    description = LOSES_STAGED_SETTINGS,
    responses(
        (status = 200, description = "Success", body = Ack),
        (status = 409, description = "Conflict", body = ErrorResponse),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        ),
        (
            status = 401,
            description = "Unauthorized",
            body = ErrorResponse
        )
    )
);
endpoint!(
    FACTORY_RESET,
    factory_reset,
    Post,
    post,
    "/api/factory-reset",
    authenticated,
    summary = "Factory-reset the device",
    responses(
        (
            status = 200,
            description = "Success",
            body = FactoryResetResponse
        ),
        (status = 409, description = "Conflict", body = ErrorResponse),
        (
            status = 503,
            description = "Service unavailable",
            body = ErrorResponse
        ),
        (
            status = 401,
            description = "Unauthorized",
            body = ErrorResponse
        ),
        (
            status = 500,
            description = "Internal server error",
            body = ErrorResponse
        )
    )
);

pub const ENDPOINTS: &[Endpoint] = &[
    STATUS,
    HEALTH,
    METRICS,
    LOGS,
    COREDUMP,
    COREDUMP_IMAGE,
    COREDUMP_ERASE,
    SETTINGS,
    AUDIO_PROFILES,
    BOARDS,
    BRIDGES,
    OPENAPI,
    SET_WIFI,
    SET_TARGET,
    SET_TRANSPORT,
    TRANSPORT_KEY_STAGE,
    TRANSPORT_KEY_VERIFY,
    TRANSPORT_KEY_ACTIVATE,
    TRANSPORT_KEY_DISCARD,
    TRANSPORT_RECOVER,
    SET_BOARD,
    SET_AUDIO,
    SET_ANALOG_PASSTHROUGH,
    SET_LED,
    SET_BUTTON,
    SET_AUDIO_PROFILES,
    SET_AUDIO_PROFILE,
    SET_NAME,
    SET_ADMIN_KEY,
    SET_FIRMWARE,
    SET_STREAM,
    OTA_CHECK,
    OTA_UPDATE,
    OTA_ROLLBACK,
    UNLOCK,
    RESTART,
    FACTORY_RESET,
];

/// Reads that run without the control lock: they touch no device
/// configuration and can block for seconds, which would hold up buttons and
/// the main loop.
pub const OUTSIDE_CONTROL: &[Endpoint] = &[BRIDGES];

/// Operations that can restart the device or select another boot slot. The
/// route table refuses them with `409` while an update owns the boot slots.
pub const RESTARTING: &[Endpoint] = &[
    SET_WIFI,
    SET_TARGET,
    SET_TRANSPORT,
    TRANSPORT_KEY_ACTIVATE,
    SET_BOARD,
    SET_AUDIO,
    SET_AUDIO_PROFILE,
    OTA_ROLLBACK,
    RESTART,
    FACTORY_RESET,
];

#[cfg(feature = "contract")]
mod spec {
    use super::{
        __path_activate_transport_key, __path_discard_transport_key, __path_factory_reset,
        __path_get_audio_profiles, __path_get_boards, __path_get_bridges, __path_get_coredump,
        __path_get_coredump_image, __path_get_health, __path_get_logs, __path_get_metrics,
        __path_get_openapi, __path_get_settings, __path_get_status, __path_ota_check,
        __path_ota_rollback, __path_ota_update, __path_post_coredump_erase,
        __path_recover_transport, __path_restart, __path_set_admin_key,
        __path_set_analog_passthrough, __path_set_audio, __path_set_audio_profile,
        __path_set_audio_profiles, __path_set_board, __path_set_button, __path_set_firmware,
        __path_set_led, __path_set_name, __path_set_stream, __path_set_target,
        __path_set_transport_mode, __path_set_wifi, __path_stage_transport_key, __path_unlock,
        __path_verify_transport_key, ENDPOINTS, HttpMethod, RESTARTING,
    };
    use utoipa::OpenApi;

    #[derive(OpenApi)]
    #[openapi(
        info(title = "StreamLine device API", version = "2.0.0"),
        paths(get_status, get_health, get_metrics, get_logs, get_coredump, get_coredump_image, post_coredump_erase, get_settings, get_audio_profiles, get_boards, get_bridges, get_openapi, set_wifi, set_target, set_transport_mode, stage_transport_key, verify_transport_key, activate_transport_key, discard_transport_key, recover_transport, set_board, set_audio, set_analog_passthrough, set_led, set_button, set_audio_profiles, set_audio_profile, set_name, set_admin_key, set_firmware, set_stream, ota_check, ota_update, ota_rollback, unlock, restart, factory_reset),
        components(schemas(crate::board::Board, crate::profiles::AudioProfileCatalog)),
        modifiers(&Security, &Restarting)
    )]
    struct ApiDoc;

    struct Security;

    impl utoipa::Modify for Security {
        fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
            use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
            openapi
                .components
                .as_mut()
                .expect("components")
                .add_security_scheme(
                    "digest_auth",
                    SecurityScheme::Http(Http::new(HttpAuthScheme::Digest)),
                );
        }
    }

    /// Marks each [`RESTARTING`] operation `x-restarting: true`, so clients
    /// read the update rule from the contract.
    struct Restarting;

    impl utoipa::Modify for Restarting {
        fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
            for endpoint in RESTARTING {
                openapi
                    .paths
                    .paths
                    .get_mut(endpoint.path)
                    .and_then(|item| item.post.as_mut())
                    .expect("a restarting operation is a declared POST")
                    .extensions
                    .get_or_insert_with(Default::default)
                    .insert("x-restarting".into(), true.into());
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "one entry after another")]
    pub fn openapi() -> utoipa::openapi::OpenApi {
        let document = ApiDoc::openapi();
        let json = serde_json::to_value(&document).expect("serializable OpenAPI");
        let paths = json["paths"].as_object().expect("OpenAPI paths");
        let operation_count: usize = paths
            .values()
            .map(|item| item.as_object().expect("path item").len())
            .sum();
        assert_eq!(operation_count, ENDPOINTS.len(), "OpenAPI operation count");
        for endpoint in ENDPOINTS {
            let verb = match endpoint.method {
                HttpMethod::Get => "get",
                HttpMethod::Post => "post",
            };
            let operation = &json["paths"][endpoint.path][verb];
            assert!(operation.is_object(), "missing {verb} {}", endpoint.path);
            assert_eq!(
                operation.get("security").is_some(),
                endpoint.auth,
                "authentication mismatch for {verb} {}",
                endpoint.path
            );
            for (status, response) in operation["responses"].as_object().expect("responses") {
                assert!(
                    response["description"]
                        .as_str()
                        .is_some_and(|text| !text.is_empty()),
                    "missing response description for {verb} {} {status}",
                    endpoint.path
                );
            }
        }
        let schemas = &json["components"]["schemas"];
        assert_eq!(
            schemas["WifiSettingsRequest"]["properties"]["admin_key"]["pattern"],
            format!("^$|{}", crate::config::ADMIN_KEY_PATTERN)
        );
        assert_eq!(
            schemas["AdminKeySettingsRequest"]["properties"]["admin_key"]["pattern"],
            crate::config::ADMIN_KEY_PATTERN
        );
        assert_eq!(
            schemas["AdminKeySettingsRequest"]["properties"]["admin_key"]["minLength"],
            crate::config::ADMIN_KEY_HEX_CHARS
        );
        assert_eq!(
            schemas["AdminKeySettingsRequest"]["properties"]["admin_key"]["maxLength"],
            crate::config::ADMIN_KEY_HEX_CHARS
        );
        assert_eq!(
            schemas["NameSettingsRequest"]["properties"]["name"]["maxLength"],
            crate::config::MAX_DEVICE_NAME_CHARS
        );
        let wifi = &schemas["WifiSettingsRequest"]["properties"];
        assert_eq!(wifi["ssid"]["maxLength"], crate::config::MAX_SSID_BYTES);
        assert_eq!(wifi["ssid"]["pattern"], crate::config::WIFI_SSID_PATTERN);
        assert_eq!(
            wifi["password"]["pattern"],
            crate::config::WIFI_PASSWORD_PATTERN
        );
        assert_eq!(
            wifi["target_host"]["pattern"],
            crate::config::TARGET_HOST_PATTERN
        );
        assert_eq!(
            schemas["TargetSettingsRequest"]["properties"]["target_host"]["pattern"],
            crate::config::TARGET_HOST_PATTERN
        );
        // Every field a refusal can name is a field some write request carries.
        let request_fields: std::collections::BTreeSet<&str> = schemas
            .as_object()
            .expect("schemas")
            .iter()
            .filter(|(name, _)| name.ends_with("Request"))
            .filter_map(|(_, schema)| schema["properties"].as_object())
            .flat_map(|properties| properties.keys().map(String::as_str))
            .collect();
        for field in crate::mutation::field::ALL {
            assert!(
                request_fields.contains(field),
                "refused field {field} is in no request"
            );
        }
        for request in ["WifiSettingsRequest", "TargetSettingsRequest"] {
            let port = &schemas[request]["properties"]["target_port"];
            assert_eq!(port["minimum"], crate::config::MIN_PORT, "{request}");
            assert_eq!(port["maximum"], u16::MAX, "{request}");
        }
        assert_eq!(
            schemas["BoardSettingsRequest"]["properties"]["descriptor"]["maxLength"],
            crate::board::MAX_DESCRIPTOR_BYTES
        );
        // Profile import limits ride the schema so clients validate against the
        // contract. These bind the emitted keywords to the model's constants.
        let profile = &schemas["AudioProfile"]["properties"];
        assert_eq!(
            profile["id"]["pattern"],
            crate::profiles::AUDIO_PROFILE_ID_PATTERN
        );
        assert_eq!(
            profile["id"]["maxLength"],
            crate::profiles::MAX_AUDIO_PROFILE_ID_CHARS
        );
        assert_eq!(
            profile["name"]["maxLength"],
            crate::profiles::MAX_AUDIO_PROFILE_NAME_CHARS
        );
        assert_eq!(
            schemas["AudioProfileCatalog"]["properties"]["profiles"]["maxItems"],
            crate::profiles::MAX_AUDIO_PROFILES
        );
        // The canonical example device rides the schemas so clients derive
        // fixtures instead of hand-writing coherent state (see examples.rs).
        assert_eq!(
            schemas["StatusResponse"]["example"],
            crate::api::examples::status()
        );
        assert_eq!(
            schemas["SettingsResponse"]["example"],
            crate::api::examples::settings()
        );
        document
    }
}

#[cfg(feature = "contract")]
pub fn openapi_json() -> String {
    spec::openapi().to_json().expect("serializable OpenAPI")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mutation_endpoint_declares_the_complete_runtime_taxonomy() {
        use std::collections::BTreeSet;

        use crate::mutation::MutationError;

        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../../../../docs/openapi.json"))
                .expect("docs/openapi.json parses");
        // The error statuses the runtime mapping can emit, straight from the
        // taxonomy, plus the adapter's auth failure.
        let mut expected_errors: BTreeSet<u16> = [
            MutationError::InvalidInput(String::new()),
            MutationError::Conflict(String::new()),
            MutationError::Unavailable(String::new()),
            MutationError::Persistence(String::new()),
            MutationError::Internal(String::new()),
        ]
        .iter()
        .map(MutationError::status)
        .collect();
        expected_errors.insert(401);

        let mut mutations = 0;
        for endpoint in ENDPOINTS {
            let ResponseContract::Mutation { success } = endpoint.contract else {
                continue;
            };
            mutations += 1;
            let declared: BTreeSet<u16> = spec["paths"][endpoint.path]["post"]["responses"]
                .as_object()
                .unwrap_or_else(|| panic!("responses for {}", endpoint.path))
                .keys()
                .map(|code| code.parse().expect("numeric status"))
                .collect();
            let mut expected = expected_errors.clone();
            expected.insert(success);
            assert_eq!(declared, expected, "response set for {}", endpoint.path);
        }
        assert!(mutations > 0, "no mutation endpoints found");
    }

    #[test]
    fn every_restarting_endpoint_declares_the_update_conflict() {
        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../../../../docs/openapi.json"))
                .expect("docs/openapi.json parses");
        for endpoint in RESTARTING {
            assert!(ENDPOINTS.contains(endpoint), "{}", endpoint.path);
            assert_eq!(endpoint.method, HttpMethod::Post, "{}", endpoint.path);
            assert!(
                spec["paths"][endpoint.path]["post"]["responses"]["409"].is_object(),
                "{} must declare 409",
                endpoint.path
            );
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
