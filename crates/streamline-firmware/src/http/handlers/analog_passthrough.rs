//! Local analog output setting and live codec reconciliation.

use streamline_core::{
    analog_passthrough::{AnalogPassthroughRoute, AnalogPassthroughState},
    api,
    mode::ConfigWrite,
    mutation::MutationError,
};

use super::super::{
    ApiState, Request, requests::form, responses::Answer, writes::update_configuration,
};

pub(super) fn set_analog_passthrough(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::AnalogPassthroughSettingsRequest = form(request)?;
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
    // Setup mode runs no codec; the staged route starts with the first boot
    // after commissioning.
    if state.mode.config_write() == ConfigWrite::Stage {
        return Ok(Answer::Applied);
    }

    let mut codec = state
        .codec
        .as_ref()
        .map(|codec| codec.lock().expect("codec lock poisoned"));
    let mut passthrough = state
        .analog_passthrough
        .lock()
        .expect("analog passthrough lock poisoned");
    let Some(codec) = &mut codec else {
        if form.enabled {
            passthrough.record_fault("audio codec is unavailable");
            return Err(MutationError::Unavailable(
                "audio codec is unavailable".to_owned(),
            ));
        }
        *passthrough = AnalogPassthroughState::default();
        return Ok(Answer::Applied);
    };
    let route = capability.map(|capability| AnalogPassthroughRoute {
        input_line,
        output_line: capability.output_line,
    });
    passthrough
        .reconcile(form.enabled, route, &mut **codec)
        .map_err(|error| MutationError::Internal(error.to_string()))?;
    Ok(Answer::Applied)
}
