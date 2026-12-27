//! API contract, authentication check, restart, and factory-reset handlers.

use anyhow::Result;
use streamline_core::{api, mutation::MutationError};

use super::super::{
    OPENAPI_GZ, Request,
    responses::{Answer, respond_gzip},
};
use crate::device::Device;

pub(super) fn get_openapi(request: Request<'_, '_>, _: &Device) -> Result<()> {
    respond_gzip(request, 200, "application/json", OPENAPI_GZ)
}

/// Verify an admin key without changing anything, so the console can reject a
/// wrong key at unlock time instead of on the first settings write. The
/// router's authentication gate does all the work.
#[expect(clippy::unnecessary_wraps, reason = "every write has this signature")]
pub(super) fn unlock_device(_: &mut Request<'_, '_>, _: &Device) -> Result<Answer, MutationError> {
    Ok(Answer::Applied)
}

/// Plain reboot with settings intact; recovers a wedged stream without a trip
/// to the power plug.
#[expect(clippy::unnecessary_wraps, reason = "every write has this signature")]
pub(super) fn restart_device(_: &mut Request<'_, '_>, _: &Device) -> Result<Answer, MutationError> {
    Ok(Answer::Restarting)
}

/// Factory reset erases the configuration but keeps the setup password: it is
/// device identity, and a pre-flashed unit's label must stay true. The response
/// shows the credentials before the device leaves the network, their only
/// appearance in the API.
pub(super) fn factory_reset_device(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    device.erase_settings()?;
    device.restart.request();
    Answer::json(&api::FactoryResetResponse {
        rebooting: true,
        setup_network: api::SetupNetworkResponse {
            ssid: &device.setup_network.ssid,
            password: &device.setup_network.password,
        },
    })
}
