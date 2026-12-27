//! Local analog output setting and live codec reconciliation.

use anyhow::Result;
use streamline_core::{
    analog_passthrough::{AnalogPassthroughRoute, AnalogPassthroughState},
    api,
    mode::ConfigWrite,
    mutation::MutationError,
};

use super::super::{
    ContractServer,
    requests::form,
    responses::{json_response, mutation_error},
    writes::update_configuration,
};

pub(super) fn register(server: &mut ContractServer<'_>) -> Result<()> {
    server.handler(api::SET_ANALOG_PASSTHROUGH, move |mut request, state| {
        let result = (|| -> Result<(), MutationError> {
            let form: api::AnalogPassthroughSettingsRequest = form(&mut request)?;
            let capability = state.board.analog_passthrough.as_ref();
            if form.enabled && capability.is_none() {
                return Err(MutationError::Unavailable(
                    "local analog output is not supported by this board".to_owned(),
                ));
            }
            let input_line = update_configuration(state, |next| {
                next.analog_passthrough_enabled = form.enabled;
                Ok(next.audio.input_line)
            })?;
            // Setup mode runs no codec; the staged route starts with the
            // first boot after commissioning.
            if state.mode.config_write() == ConfigWrite::Stage {
                return Ok(());
            }

            let Some(codec) = &state.codec else {
                let mut passthrough = state
                    .analog_passthrough
                    .lock()
                    .expect("analog passthrough lock poisoned");
                if form.enabled {
                    passthrough.record_fault("audio codec is unavailable");
                    return Err(MutationError::Unavailable(
                        "audio codec is unavailable".to_owned(),
                    ));
                }
                *passthrough = AnalogPassthroughState::default();
                return Ok(());
            };
            let route = capability.map(|capability| AnalogPassthroughRoute {
                input_line,
                output_line: capability.output_line,
            });
            let mut codec = codec.lock().expect("codec lock poisoned");
            state
                .analog_passthrough
                .lock()
                .expect("analog passthrough lock poisoned")
                .reconcile(form.enabled, route, &mut *codec)
                .map_err(|error| MutationError::Internal(error.to_string()))
        })();
        match result {
            Ok(()) => json_response(request, 200, &api::Ack::ok()),
            Err(error) => mutation_error(request, &error),
        }
    })
}
