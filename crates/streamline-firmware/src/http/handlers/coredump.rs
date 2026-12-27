//! Crash-dump handlers: status, image download, and erase.

use std::io::Write;

use anyhow::Result;
use streamline_core::{api, mutation::MutationError};

use super::super::{
    Request,
    responses::{Answer, body_writer, json_response, not_found, unavailable},
};
use crate::{
    coredump::{self, CoredumpState},
    device::Device,
};

const NO_PARTITION: &str = "this flash layout has no coredump partition; a USB reflash adds it";

/// Behind the admin key, like `/api/logs`: a dump is a copy of device memory at
/// the moment of the panic and can hold anything the firmware held.
pub(super) fn get_coredump(request: Request<'_, '_>, _: &Device) -> Result<()> {
    let (present, size_bytes) = match coredump::state() {
        CoredumpState::Unavailable => return unavailable(request, NO_PARTITION),
        CoredumpState::Empty => (false, 0),
        CoredumpState::Present { size_bytes } => (true, size_bytes),
    };
    json_response(
        request,
        200,
        &api::CoredumpResponse {
            present,
            size_bytes,
        },
    )
}

pub(super) fn get_coredump_image(request: Request<'_, '_>, _: &Device) -> Result<()> {
    match coredump::state() {
        CoredumpState::Unavailable => unavailable(request, NO_PARTITION),
        CoredumpState::Empty => not_found(request, "no crash dump is stored"),
        CoredumpState::Present { .. } => {
            let mut writer = body_writer(request, 200, "application/octet-stream")?;
            coredump::read_image(|chunk| Ok(writer.write_all(chunk)?))?;
            Ok(writer.flush()?)
        }
    }
}

pub(super) fn erase_coredump(_: &mut Request<'_, '_>, _: &Device) -> Result<Answer, MutationError> {
    if coredump::state() == CoredumpState::Unavailable {
        return Err(MutationError::Unavailable(NO_PARTITION.to_owned()));
    }
    coredump::erase().map_err(|error| MutationError::Persistence(format!("{error:#}")))?;
    Ok(Answer::Applied)
}
