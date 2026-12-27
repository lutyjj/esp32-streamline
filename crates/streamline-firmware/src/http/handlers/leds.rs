//! Board LED role assignment handler.

use streamline_core::{api, config::ConfigError, mutation::MutationError};

use super::super::{Request, requests::json, responses::Answer};
use crate::device::Device;

/// The render task reads the live configuration, so a new role applies without
/// a reboot whether it persisted or was staged.
pub(super) fn set_led(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::LedSettingsRequest = json(request)?;
    if !device.board.has_led(&body.id) {
        return Err(ConfigError::UnknownLed.into());
    }
    device.update_configuration(|next| {
        next.led_roles.insert(body.id, body.role);
        Ok(Answer::Applied)
    })
}
