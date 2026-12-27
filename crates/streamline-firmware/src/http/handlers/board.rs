//! Board catalog and descriptor-selection handlers.

use anyhow::Result;
use streamline_core::{
    api, board, mode::ConfigWrite, mutation::MutationError, profiles::AudioProfileCatalog,
};

use super::super::{
    ApiState, Request,
    requests::form,
    responses::{Answer, json_response},
};

pub(super) fn get_boards(request: Request<'_, '_>, state: &ApiState) -> Result<()> {
    let boards = state
        .board_catalog
        .iter()
        .map(api::CapabilitiesStatus::from_board)
        .collect();
    json_response(
        request,
        200,
        &api::BoardCatalogResponse {
            selected_board_id: state.board.id.as_str(),
            selected_board: api::CapabilitiesStatus::from_board(state.board.as_ref()),
            boards,
        },
    )
}

pub(super) fn set_board(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::BoardSettingsRequest = form(request)?;
    let update = board::resolve_update(
        &state.board_catalog,
        form.board_id.as_deref(),
        form.descriptor.as_deref(),
    )?;
    let selected = update.board();
    let next = state
        .lock_config()
        .clone()
        .with_board_compatible_with(selected);

    // The board record commits in every mode, because the selection is what the
    // next boot resolves its descriptor from. The configuration rides along
    // only where one is already durable.
    let persisted = match state.mode.config_write() {
        ConfigWrite::Persist => {
            next.validate(selected)?;
            Some(&next)
        }
        ConfigWrite::Stage => None,
    };
    state
        .lock_store()
        .save_board_state(selected, update.is_custom(), persisted)
        .map_err(|error| MutationError::Persistence(format!("{error:#}")))?;
    *state.lock_config() = next;
    *state.lock_audio_profiles() = AudioProfileCatalog::empty(selected);
    Ok(Answer::Restarting)
}
