//! Board LED role assignment handler.

use streamline_core::{api, config::ConfigError, mutation::MutationError};

use super::super::{
    ApiState, Request, requests::form, responses::Answer, writes::update_configuration,
};

/// The render task reads the live configuration, so a new role applies without
/// a reboot whether it persisted or was staged.
pub(super) fn set_led(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::LedSettingsRequest = form(request)?;
    if !state.board.has_led(&form.id) {
        return Err(ConfigError::UnknownLed.into());
    }
    update_configuration(state, |next| {
        next.led_roles.insert(form.id, form.role);
        Ok(Answer::Applied)
    })
}
