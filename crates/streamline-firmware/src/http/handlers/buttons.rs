//! Board button action assignment handler.

use streamline_core::{api, config::ConfigError, mutation::MutationError};

use super::super::{Request, requests::form, responses::Answer};
use crate::device::Device;

/// A press reads the live configuration, so a new assignment fires without a
/// reboot whether it persisted or was staged.
pub(super) fn set_button(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::ButtonSettingsRequest = form(request)?;
    if !device.board.has_button(&form.id) {
        return Err(ConfigError::UnknownButton.into());
    }
    device.update_configuration(|next| {
        next.button_actions.insert(form.id, form.action);
        Ok(Answer::Applied)
    })
}
