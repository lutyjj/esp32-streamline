//! Board selection update policy.

use thiserror::Error;

use super::{Board, BoardLoadError, find, validate_descriptor};

#[derive(Debug)]
pub enum BoardUpdate {
    BuiltIn(Board),
    Custom(Board),
}

impl BoardUpdate {
    pub fn board(&self) -> &Board {
        match self {
            Self::BuiltIn(board) | Self::Custom(board) => board,
        }
    }

    pub const fn is_custom(&self) -> bool {
        matches!(self, Self::Custom(_))
    }
}

#[derive(Debug, Error)]
pub enum BoardUpdateError {
    #[error("send either board_id or descriptor, not both")]
    ConflictingSelection,
    #[error("unknown board descriptor '{0}'")]
    UnknownBoard(String),
    #[error("invalid board descriptor: {0}")]
    InvalidDescriptor(BoardLoadError),
    #[error("board descriptor id '{0}' is a built-in; choose a different id for a custom board")]
    BuiltInId(String),
    #[error("board_id or descriptor is required")]
    MissingSelection,
}

pub fn resolve_update(
    catalog: &[Board],
    board_id: Option<&str>,
    descriptor: Option<Board>,
) -> Result<BoardUpdate, BoardUpdateError> {
    match (board_id, descriptor) {
        (Some(_), Some(_)) => Err(BoardUpdateError::ConflictingSelection),
        (Some(id), None) => find(catalog, id)
            .cloned()
            .map(BoardUpdate::BuiltIn)
            .ok_or_else(|| BoardUpdateError::UnknownBoard(id.to_owned())),
        (None, Some(descriptor)) => {
            let board =
                validate_descriptor(descriptor).map_err(BoardUpdateError::InvalidDescriptor)?;
            // One id names one board. A custom descriptor may not reuse a
            // built-in id, or boot-time selection would be ambiguous.
            if find(catalog, &board.id).is_some() {
                return Err(BoardUpdateError::BuiltInId(board.id));
            }
            Ok(BoardUpdate::Custom(board))
        }
        (None, None) => Err(BoardUpdateError::MissingSelection),
    }
}

#[cfg(test)]
mod tests {
    use super::{BoardUpdate, BoardUpdateError, resolve_update};
    use crate::{
        board::{self, BoardLoadError},
        codec::CodecError,
    };

    #[test]
    fn selects_builtin_presets() {
        let catalog = board::builtin_catalog().expect("valid catalog");

        let update = resolve_update(
            &catalog,
            Some("ai-thinker-esp32-audio-kit-v2-2-es8388"),
            None,
        )
        .expect("valid board update");

        assert!(matches!(&update, BoardUpdate::BuiltIn(_)));
        assert_eq!(update.board().id, "ai-thinker-esp32-audio-kit-v2-2-es8388");
    }

    #[test]
    fn accepts_custom_descriptors_with_supported_codecs() {
        let catalog = board::builtin_catalog().expect("valid catalog");
        let mut custom = board::resolve(&catalog, None).expect("default").clone();
        custom.id = "custom-akv22".to_owned();

        let update = resolve_update(&catalog, None, Some(custom)).expect("valid board update");

        assert!(matches!(&update, BoardUpdate::Custom(_)));
        assert_eq!(update.board().id, "custom-akv22");
    }

    #[test]
    fn rejects_custom_descriptors_reusing_a_built_in_id() {
        let catalog = board::builtin_catalog().expect("valid catalog");
        let custom = board::resolve(&catalog, None).expect("default").clone();

        let error =
            resolve_update(&catalog, None, Some(custom)).expect_err("built-in id must be rejected");

        assert!(error.to_string().contains("built-in"));
    }

    #[test]
    fn rejects_custom_descriptors_with_unsupported_codecs() {
        let catalog = board::builtin_catalog().expect("valid catalog");
        let mut custom = board::resolve(&catalog, None).expect("default").clone();
        custom.id = "custom-unsupported".to_owned();
        custom.codec.driver = "wm8960".to_owned();

        let error = resolve_update(&catalog, None, Some(custom))
            .expect_err("unsupported codec must be rejected");

        assert!(matches!(
            error,
            BoardUpdateError::InvalidDescriptor(BoardLoadError::UnsupportedCodec {
                error: CodecError::UnsupportedDriver,
                ..
            })
        ));
    }
}
