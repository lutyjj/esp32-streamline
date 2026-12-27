//! API contract, authentication check, restart, and factory-reset handlers.

use anyhow::Result;
use streamline_core::{api, mutation::MutationError};

use super::super::{
    ApiState, OPENAPI_GZ, Request,
    responses::{Answer, respond_gzip},
};
use crate::coredump::{self, CoredumpState};

pub(super) fn get_openapi(request: Request<'_, '_>, _: &ApiState) -> Result<()> {
    respond_gzip(request, 200, "application/json", OPENAPI_GZ)
}

/// Verify an admin key without changing anything, so the console can reject a
/// wrong key at unlock time instead of on the first settings write. The
/// router's authentication gate does all the work.
#[expect(clippy::unnecessary_wraps, reason = "every write has this signature")]
pub(super) fn unlock(_: &mut Request<'_, '_>, _: &ApiState) -> Result<Answer, MutationError> {
    Ok(Answer::Applied)
}

/// Plain reboot with settings intact; recovers a wedged stream without a trip
/// to the power plug.
#[expect(clippy::unnecessary_wraps, reason = "every write has this signature")]
pub(super) fn restart(_: &mut Request<'_, '_>, _: &ApiState) -> Result<Answer, MutationError> {
    Ok(Answer::Restarting)
}

/// Factory reset erases the configuration but keeps the setup password: it is
/// device identity, and a pre-flashed unit's label must stay true. The response
/// shows the credentials before the device leaves the network, their only
/// appearance in the API.
pub(super) fn factory_reset(
    _: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    erase_settings(state)?;
    state.restart.request();
    Answer::json(&api::FactoryResetResponse {
        rebooting: true,
        setup_network: api::SetupNetworkResponse {
            ssid: &state.setup_network.ssid,
            password: &state.setup_network.password,
        },
    })
}

/// Erase the stored crash dump, then the configuration and diagnostics. A dump
/// copies task memory, which can hold the credentials reset erases, and setup
/// mode serves it without a key.
pub(crate) fn erase_settings(state: &ApiState) -> Result<(), MutationError> {
    if coredump::state() != CoredumpState::Unavailable {
        coredump::erase().map_err(|error| MutationError::Persistence(format!("{error:#}")))?;
    }
    state
        .lock_store()
        .clear()
        .map_err(|error| MutationError::Persistence(format!("{error:#}")))
}
