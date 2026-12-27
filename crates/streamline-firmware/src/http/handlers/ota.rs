//! Firmware update, installation, and rollback handlers.

use std::sync::Arc;

use streamline_core::{api, mutation::MutationError, update};

use super::super::{Request, requests::json, responses::Answer};
use crate::{
    device::Device,
    ota::{self, Source},
};

/// Check GitHub for a newer release without installing it. The work runs on a
/// background task; clients poll `/api/status` (the `ota` field) for the
/// outcome (`up-to-date` or `update-available`).
pub(super) fn check_for_update(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    ota::spawn_check(&device.ota, device.stream.clone())?;
    Ok(Answer::Started)
}

/// Flash an image to the inactive OTA slot. Without `url` it pulls the latest
/// GitHub release; `url` installs the image at that address instead
/// (development installs, see docs/ota.md). The work runs on a background task;
/// clients poll `/api/status` (the `ota` field) for progress, and the device
/// reboots into the new image on success.
pub(super) fn install_update(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::InstallUpdateRequest = json(request)?;
    let source = match body.url {
        Some(url) => {
            update::validate_custom_image_url(&url)?;
            Source::Custom(url)
        }
        None => Source::LatestRelease,
    };
    ota::spawn_update(
        &device.ota,
        Arc::clone(&device.store),
        source,
        device.stream.clone(),
    )?;
    Ok(Answer::Started)
}

/// Roll back to the previous firmware by booting the other slot. The boot
/// selection comes first, so an unavailable rollback answers an error instead
/// of a false "rebooting"; the previous image's boot path confirms it again.
pub(super) fn roll_back_update(
    _: &mut Request<'_, '_>,
    _: &Device,
) -> Result<Answer, MutationError> {
    // No stored previous image is a state conflict, not a bad request.
    ota::select_rollback_slot().map_err(|error| MutationError::Conflict(format!("{error:#}")))?;
    Ok(Answer::Restarting)
}
