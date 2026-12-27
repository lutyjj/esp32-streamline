//! Board catalog and descriptor-selection handlers.

use anyhow::Result;
use streamline_core::{api, board, mutation::MutationError};

use super::super::{
    Request,
    requests::json,
    responses::{Answer, json_response},
};
use crate::device::Device;

pub(super) fn list_boards(request: Request<'_, '_>, device: &Device) -> Result<()> {
    json_response(
        request,
        200,
        &api::BoardCatalogResponse {
            boards: &device.board_catalog,
        },
    )
}

pub(super) fn set_board(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let body: api::BoardSettingsRequest = json(request)?;
    let update = board::resolve_update(
        &device.board_catalog,
        body.board_id.as_deref(),
        body.descriptor,
    )?;
    device.select_board(&update)?;
    Ok(Answer::Restarting)
}
