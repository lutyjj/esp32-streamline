//! Board button action assignment handler.

use streamline_core::{api, config::ConfigError, mutation::MutationError};

use super::super::{
    ApiState, Request, requests::form, responses::Answer, writes::update_configuration,
};

/// A press reads the live configuration, so a new assignment fires without a
/// reboot whether it persisted or was staged.
pub(super) fn set_button(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::ButtonSettingsRequest = form(request)?;
    if !state.board.has_button(&form.id) {
        return Err(ConfigError::UnknownButton.into());
    }
    update_configuration(state, |next| {
        next.button_actions.insert(form.id, form.action);
        Ok(Answer::Applied)
    })
}
