//! Local analog output setting.

use streamline_core::{api, mutation::MutationError};

use super::super::{Request, requests::json, responses::Answer};
use crate::device::Device;

pub(super) fn set_analog_passthrough(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::AnalogPassthroughSettingsRequest = json(request)?;
    device.set_analog_passthrough(body.enabled)?;
    Ok(Answer::Applied)
}
