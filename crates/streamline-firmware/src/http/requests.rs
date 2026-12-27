//! Request bodies and their size limit.

use embedded_svc::{http::Headers, io::Read};
use serde::de::DeserializeOwned;
use streamline_core::mutation::MutationError;

use super::Request;

/// The largest body is a full catalog of profiles, about 5 KB when the client
/// escapes every character of their names.
const MAX_REQUEST_BYTES: usize = 8 * 1024;

/// Parse a JSON body. Every failure is a malformed request the caller must
/// fix, so it surfaces as [`MutationError::InvalidInput`].
pub(super) fn json<T: DeserializeOwned>(request: &mut Request<'_, '_>) -> Result<T, MutationError> {
    // From text, as the stored state is read: a second kind of source would
    // compile every type that both share twice, 26 KB of flash.
    serde_json::from_str(&body(request)?).map_err(|error| invalid(&error))
}

fn body(request: &mut Request<'_, '_>) -> Result<String, MutationError> {
    let length = request.content_len().unwrap_or(0) as usize;
    if length > MAX_REQUEST_BYTES {
        return Err(MutationError::InvalidInput(
            "request is too large".to_owned(),
        ));
    }
    let mut body = vec![0; length];
    request
        .read_exact(&mut body)
        .map_err(|_| MutationError::InvalidInput("could not read request body".to_owned()))?;
    String::from_utf8(body).map_err(|error| invalid(&error))
}

fn invalid(error: &dyn std::error::Error) -> MutationError {
    MutationError::InvalidInput(format!("invalid request: {error}"))
}
