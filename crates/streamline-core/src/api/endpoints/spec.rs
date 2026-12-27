//! Generates the OpenAPI document from the declared operations and checks that it
//! states what the device enforces.

#[allow(
    clippy::wildcard_imports,
    reason = "utoipa finds each operation through a type of its own beside it"
)]
use super::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(title = "StreamLine device API", version = "3.0.0"),
    paths(get_status, get_health, get_metrics, get_logs, get_coredump, download_coredump, erase_coredump, get_settings, get_audio_profiles, list_boards, list_bridges, get_openapi, set_wifi, set_target, set_transport_mode, stage_transport_key, verify_transport_key, activate_transport_key, discard_transport_key, recover_transport, set_board, set_audio, set_analog_passthrough, set_led, set_button, set_audio_profiles, activate_audio_profile, set_name, set_admin_key, set_firmware, set_stream, check_for_update, install_update, roll_back_update, unlock_device, restart_device, factory_reset_device),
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
                .and_then(|item| match endpoint.method {
                    HttpMethod::Get => item.get.as_mut(),
                    HttpMethod::Post => item.post.as_mut(),
                    HttpMethod::Put => item.put.as_mut(),
                    HttpMethod::Delete => item.delete.as_mut(),
                })
                .expect("a restarting operation is declared")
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
        let verb = endpoint.method.as_str().to_lowercase();
        let operation = &json["paths"][endpoint.path][&verb];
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
        crate::config::ADMIN_KEY_PATTERN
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
    // Every field a refusal can name is a field some request body carries.
    let request_fields: std::collections::BTreeSet<&str> = paths
        .values()
        .flat_map(|item| item.as_object().expect("path item").values())
        .filter_map(|operation| {
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"].as_str()
        })
        .filter_map(|reference| reference.rsplit('/').next())
        .filter_map(|name| schemas[name]["properties"].as_object())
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
