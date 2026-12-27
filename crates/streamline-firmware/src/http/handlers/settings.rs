//! Device, network, identity, and update-policy settings handlers.

use anyhow::Result;
use streamline_core::{
    api, boot_health, config::AutoUpdateSchedule, mutation::MutationError, recovery,
};

use super::super::{
    Request,
    requests::json,
    responses::{Answer, json_response},
};
use crate::device::Device;

pub(super) fn get_settings(request: Request<'_, '_>, device: &Device) -> Result<()> {
    let config = device.lock_config().clone();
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
            led_roles: device
                .board
                .leds
                .iter()
                .map(|led| api::LedRoleStatus {
                    id: &led.id,
                    role: config.led_role(led),
                })
                .collect(),
            button_actions: device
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
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::WifiSettingsRequest = json(request)?;
    let current = device.lock_config().clone();
    // Commissioning may set the initial stream target in the same write,
    // because the device reboots onto the home network right after and the two
    // cannot be posted separately. Absent target fields are preserved, so a
    // steady-state Wi-Fi change leaves the target alone.
    let next = recovery::replace_wifi(
        current,
        body.ssid,
        recovery::WifiPassword::from_request(body.password, body.open_network)?,
        body.admin_key,
        body.target_host,
        body.target_port,
    )?;
    // Validate and confirm before saving, so a rejected write changes nothing.
    device.validate_configuration(&next)?;
    boot_health::confirm_before_commissioning(device.mode, crate::ota::mark_current_valid)
        .map_err(|error| {
            MutationError::Persistence(format!("firmware confirmation failed: {error:#}"))
        })?;
    device.persist_configuration(next)?;
    Ok(Answer::Restarting)
}

/// The stream target is a stage-3 change, not commissioning: it sets only host
/// and port and leaves Wi-Fi and the admin key untouched. Blank host clears the
/// target ("no bridge yet"). A boot applies it, because the network task fixes
/// its target when it spawns.
pub(super) fn set_target(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::TargetSettingsRequest = json(request)?;
    device.update_configuration(|next| {
        next.update_target(Some(body.target_host), body.target_port);
        Ok(Answer::AppliesAtBoot)
    })
}

/// The friendly device name only labels the console and browser tab, so it
/// applies immediately; no reboot is needed. Blank clears the name.
pub(super) fn set_name(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::NameSettingsRequest = json(request)?;
    device.set_name(body.name.trim())?;
    Ok(Answer::Applied)
}

/// Rotation, not enrolment: the first admin key arrives with the commissioning
/// write, which also arms authentication. Staging one here would lock an
/// unprovisioned caller out of the very Wi-Fi write that finishes setup, so an
/// uncommissioned device refuses instead.
pub(super) fn set_admin_key(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::AdminKeySettingsRequest = json(request)?;
    device
        .mode
        .require_commissioned("replacing the admin key")?;
    device.update_configuration(|next| {
        next.admin_key = body.admin_key;
        Ok(Answer::Applied)
    })
}

pub(super) fn set_firmware(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::FirmwareSettingsRequest = json(request)?;
    let auto_update_schedule = match body.auto_update_schedule {
        api::AutoUpdateScheduleRequest::Disabled => AutoUpdateSchedule::Disabled,
        api::AutoUpdateScheduleRequest::Daily => AutoUpdateSchedule::Daily,
        api::AutoUpdateScheduleRequest::Weekly => AutoUpdateSchedule::Weekly,
    };
    device.update_configuration(|next| {
        next.auto_update_schedule = auto_update_schedule;
        Ok(Answer::Applied)
    })
}
