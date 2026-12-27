//! Runtime streaming pause/resume handler.

use streamline_core::{api, mutation::MutationError};

use super::super::{Request, requests::form, responses::Answer};
use crate::device::Device;

pub(super) fn set_stream(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::StreamRequest = form(request)?;
    let Some(stream) = &device.stream else {
        return Err(MutationError::Unavailable(
            "audio capture is not running".to_owned(),
        ));
    };
    stream.set_streaming_enabled(form.enabled);
    Ok(Answer::Applied)
}
