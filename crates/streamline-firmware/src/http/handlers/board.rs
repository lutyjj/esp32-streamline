//! Board catalog and descriptor-selection handlers.

use anyhow::Result;
use streamline_core::{api, board, mutation::MutationError};

use super::super::{
    Request,
    requests::form,
    responses::{Answer, json_response},
};
use crate::device::Device;

pub(super) fn list_boards(request: Request<'_, '_>, device: &Device) -> Result<()> {
    let boards = device
        .board_catalog
        .iter()
        .map(api::CapabilitiesStatus::from_board)
        .collect();
    json_response(
        request,
        200,
        &api::BoardCatalogResponse {
            selected_board_id: device.board.id.as_str(),
            selected_board: api::CapabilitiesStatus::from_board(&device.board),
            boards,
        },
    )
}

pub(super) fn set_board(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::BoardSettingsRequest = form(request)?;
    let update = board::resolve_update(
        &device.board_catalog,
        form.board_id.as_deref(),
        form.descriptor.as_deref(),
    )?;
    device.select_board(&update)?;
    Ok(Answer::Restarting)
}
