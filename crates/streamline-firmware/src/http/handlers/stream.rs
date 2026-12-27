//! Runtime streaming pause/resume handler.

use streamline_core::{api, mutation::MutationError};

use super::super::{ApiState, Request, requests::form, responses::Answer};

pub(super) fn set_stream(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::StreamRequest = form(request)?;
    let Some(stream) = &state.stream else {
        return Err(MutationError::Unavailable(
            "audio capture is not running".to_owned(),
        ));
    };
    stream.set_streaming_enabled(form.enabled);
    Ok(Answer::Applied)
}
