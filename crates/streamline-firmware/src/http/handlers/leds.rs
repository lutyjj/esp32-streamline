//! Board LED role assignment handler.

use anyhow::Result;
use streamline_core::{api, config::ConfigError, mutation::MutationError};

use super::super::{
    ContractServer,
    requests::form,
    responses::{json_response, mutation_error},
    writes::update_configuration,
};

pub(super) fn register(server: &mut ContractServer<'_>) -> Result<()> {
    server.handler(api::SET_LED, move |mut request, state| {
        // The render task reads the live configuration, so a new role applies
        // without a reboot whether it persisted or was staged.
        let result = (|| -> Result<(), MutationError> {
            let form: api::LedSettingsRequest = form(&mut request)?;
            if !state.board.has_led(&form.id) {
                return Err(ConfigError::UnknownLed.into());
            }
            update_configuration(state, |next| {
                next.led_roles.insert(form.id, form.role);
                Ok(())
            })
        })();
        match result {
            Ok(()) => json_response(request, 200, &api::Ack::ok()),
            Err(error) => mutation_error(request, &error),
        }
    })
}
