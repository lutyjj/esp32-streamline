//! Device, network, identity, and update-policy settings handlers.

use anyhow::Result;
use streamline_core::{
    api, boot_health, config::AutoUpdateSchedule, mutation::MutationError, recovery,
};

use super::super::{
    ApiState, Request,
    requests::form,
    responses::{Answer, json_response},
    writes::{persist_configuration, update_configuration, validate_configuration},
};

pub(super) fn get_settings(request: Request<'_, '_>, state: &ApiState) -> Result<()> {
    let config = state.lock_config();
    json_response(
        request,
        200,
        &api::SettingsResponse {
            device_name: &config.device_name,
            ssid: &config.ssid,
            open_network: config.open_network(),
            target_host: &config.target_host,
            target_port: config.target_port,
            transport: api::TransportStatus {
                contract_version: config.transport.contract_version,
                mode: config.transport.mode,
                active_key_id: config
                    .transport
                    .keys
                    .active()
                    .map(streamline_core::transport::TransportKey::id),
                pending_key_id: config
                    .transport
                    .keys
                    .pending()
                    .map(streamline_core::transport::TransportKey::id),
                pending_verified: config.transport.keys.pending_verified(),
            },
            input_line: config.audio.input_line,
            input_gain: config.audio.input_gain,
            adc_attenuation_db: config.audio.adc_attenuation_db,
            analog_passthrough_enabled: config.analog_passthrough_enabled,
            led_roles: state
                .board
                .leds
                .iter()
                .map(|led| api::LedRoleStatus {
                    id: &led.id,
                    role: config.led_role(led),
                })
                .collect(),
            button_actions: state
                .board
                .buttons
                .iter()
                .map(|button| api::ButtonActionStatus {
                    id: &button.id,
                    action: config.button_action(button),
                })
                .collect(),
            auto_update_schedule: config.auto_update_schedule.into(),
            config_source: "nvs",
        },
    )
}

/// Wi-Fi and the stream target are separate nouns: each write validates and
/// applies only its own fields, so a malformed target host cannot fail a Wi-Fi
/// save and a Wi-Fi save cannot smuggle in half-typed target edits.
pub(super) fn set_wifi(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::WifiSettingsRequest = form(request)?;
    let current = state.lock_config().clone();
    // Commissioning may set the initial stream target in the same write,
    // because the device reboots onto the home network right after and the two
    // cannot be posted separately. Absent target fields are preserved, so a
    // steady-state Wi-Fi change leaves the target alone.
    let next = recovery::replace_wifi(
        current,
        form.ssid,
        recovery::WifiPassword::from_form(form.password, form.open_network)?,
        form.admin_key,
        form.target_host,
        form.target_port,
    )?;
    // Validate and confirm before saving, so a rejected write changes nothing.
    validate_configuration(state, &next)?;
    boot_health::confirm_before_commissioning(state.mode, crate::ota::mark_current_valid).map_err(
        |error| MutationError::Persistence(format!("firmware confirmation failed: {error:#}")),
    )?;
    persist_configuration(state, next)?;
    Ok(Answer::Restarting)
}

/// The stream target is a stage-3 change, not commissioning: it sets only host
/// and port and leaves Wi-Fi and the admin key untouched. Blank host clears the
/// target ("no bridge yet"). A boot applies it, because the network task fixes
/// its target when it spawns.
pub(super) fn set_target(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::TargetSettingsRequest = form(request)?;
    update_configuration(state, |next| {
        next.update_target(Some(form.target_host), form.target_port);
        Ok(Answer::AppliesAtBoot)
    })
}

/// The friendly device name only labels the console and browser tab, so it
/// applies immediately; no reboot is needed. Blank clears the name.
pub(super) fn set_name(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::NameSettingsRequest = form(request)?;
    let name = form.name.trim();
    update_configuration(state, |next| {
        name.clone_into(&mut next.device_name);
        Ok(())
    })?;
    refresh_mdns_name(state, name);
    Ok(Answer::Applied)
}

/// Rotation, not enrolment: the first admin key arrives with the commissioning
/// write, which also arms authentication. Staging one here would lock an
/// unprovisioned caller out of the very Wi-Fi write that finishes setup, so an
/// uncommissioned device refuses instead.
pub(super) fn set_admin_key(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::AdminKeySettingsRequest = form(request)?;
    state.mode.require_commissioned("replacing the admin key")?;
    update_configuration(state, |next| {
        next.admin_key = form.admin_key;
        Ok(Answer::Applied)
    })
}

pub(super) fn set_firmware(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::FirmwareSettingsRequest = form(request)?;
    let auto_update_schedule = match form.auto_update_schedule {
        api::AutoUpdateScheduleRequest::Disabled => AutoUpdateSchedule::Disabled,
        api::AutoUpdateScheduleRequest::Daily => AutoUpdateSchedule::Daily,
        api::AutoUpdateScheduleRequest::Weekly => AutoUpdateSchedule::Weekly,
    };
    update_configuration(state, |next| {
        next.auto_update_schedule = auto_update_schedule;
        Ok(Answer::Applied)
    })
}

fn refresh_mdns_name(state: &ApiState, display_name: &str) {
    let Some(mdns) = &state.mdns else {
        return;
    };
    if let Err(error) = mdns
        .lock()
        .expect("mDNS lock poisoned")
        .set_instance_name(display_name)
    {
        log::warn!("could not refresh mDNS instance name: {error:#}");
    }
}
