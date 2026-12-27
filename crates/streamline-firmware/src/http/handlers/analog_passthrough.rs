//! Local analog output setting.

use streamline_core::{api, mutation::MutationError};

use super::super::{Request, requests::form, responses::Answer};
use crate::device::Device;

pub(super) fn set_analog_passthrough(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::AnalogPassthroughSettingsRequest = form(request)?;
    device.set_analog_passthrough(form.enabled)?;
    Ok(Answer::Applied)
}
