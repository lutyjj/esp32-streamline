//! HTTP response encoding and reboot handoff.

use anyhow::Result;
use embedded_io_adapters::std::ToStd;
use embedded_svc::{http::server::Response, io::Write};
use esp_idf_svc::http::server::EspHttpConnection;
use serde::Serialize;
use streamline_core::{api, buffered_writer::BufferedWriter, mutation::MutationError};

use super::Request;
use crate::device::Device;

/// What a write that succeeded answers.
pub(crate) enum Answer {
    /// The change is in effect.
    Applied,
    /// The change is saved, and only a boot applies it.
    AppliesAtBoot,
    /// The device restarts now.
    Restarting,
    /// A background task started, and `/api/status` shows its progress.
    Started,
    /// A JSON body of the operation's own.
    Json(Vec<u8>),
}

impl Answer {
    pub(super) fn json(body: &impl Serialize) -> Result<Self, MutationError> {
        serde_json::to_vec(body)
            .map(Self::Json)
            .map_err(|error| MutationError::Internal(error.to_string()))
    }
}

/// Send the outcome of a write. Its buffer stays off the stack that the write
/// itself needs, so the router does not inline this. A failure earns the status of its category:
/// invalid input `400`, a state conflict `409`, an absent capability `503`, and
/// a persistence or internal fault `500`.
#[inline(never)]
pub(super) fn write_response(
    request: Request<'_, '_>,
    device: &Device,
    outcome: Result<Answer, MutationError>,
) -> Result<()> {
    let restarts = match &outcome {
        Ok(Answer::Restarting) => true,
        // A staged value waits for commissioning.
        Ok(Answer::AppliesAtBoot) => device.mode.config_write().restart_applies(),
        _ => false,
    };
    if restarts {
        // Before the response, so a disconnected client cannot cancel a
        // committed configuration change.
        device.restart.request();
        return json_response(request, 200, &api::Rebooting::RESPONSE);
    }
    match outcome {
        Ok(Answer::Json(body)) => {
            let mut writer = body_writer(request, 200, "application/json")?;
            std::io::Write::write_all(&mut writer, &body)?;
            std::io::Write::flush(&mut writer)?;
            Ok(())
        }
        Ok(Answer::Started) => json_response(request, 202, &api::Started::RESPONSE),
        Ok(_) => json_response(request, 200, &api::Applied::RESPONSE),
        Err(error) => json_response(
            request,
            error.status(),
            &api::ErrorResponse {
                error: error.message(),
                field: error.field(),
            },
        ),
    }
}

/// Serve a body that build.rs stored gzipped (the embedded console and the
/// OpenAPI artifact), declared with `Content-Encoding: gzip`. Browsers and
/// HTTP client libraries decompress transparently; raw `curl` needs
/// `--compressed`. The encoding is unconditional because no identity copy
/// exists in flash — storing one would return the 144 KB the compression
/// reclaims.
pub(super) fn respond_gzip(
    request: Request<'_, '_>,
    code: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    request
        .into_response(
            code,
            None,
            &[
                ("Content-Type", content_type),
                ("Content-Encoding", "gzip"),
                ("Cache-Control", "no-store"),
            ],
        )?
        .write_all(body)?;
    Ok(())
}

/// Answer a request that failed the admin-key check: `401` carrying the
/// digest challenge a client answers on its retry.
#[inline(never)]
pub(super) fn unauthorized(request: Request<'_, '_>, challenge: &str) -> Result<()> {
    let body = body(
        request,
        401,
        &[
            ("Content-Type", "application/json"),
            ("Cache-Control", "no-store"),
            ("WWW-Authenticate", challenge),
        ],
    )?;
    send_json(body, &error_body("unauthorized"))
}

pub(super) fn not_found(request: Request<'_, '_>, message: &str) -> Result<()> {
    json_response(request, 404, &error_body(message))
}

pub(super) fn unavailable(request: Request<'_, '_>, message: &str) -> Result<()> {
    json_response(request, 503, &error_body(message))
}

fn error_body(error: &str) -> api::ErrorResponse<'_> {
    api::ErrorResponse { error, field: None }
}

// Inline storage keeps response buffering available under heap pressure.
type Body<'request, 'connection> = BufferedWriter<
    ToStd<Response<&'request mut EspHttpConnection<'connection>>>,
    BODY_BUFFER_BYTES,
>;
const BODY_BUFFER_BYTES: usize = 1_024;

fn body<'request, 'connection>(
    request: Request<'request, 'connection>,
    code: u16,
    headers: &[(&str, &str)],
) -> Result<Body<'request, 'connection>> {
    let response = request.into_response(code, None, headers)?;
    Ok(BufferedWriter::new(ToStd::new(response)))
}

/// Open a streaming response body with the standard headers.
pub(super) fn body_writer<'request, 'connection>(
    request: Request<'request, 'connection>,
    code: u16,
    content_type: &str,
) -> Result<Body<'request, 'connection>> {
    body(
        request,
        code,
        &[
            ("Content-Type", content_type),
            ("Cache-Control", "no-store"),
        ],
    )
}

pub(super) fn json_response(
    request: Request<'_, '_>,
    code: u16,
    value: &impl Serialize,
) -> Result<()> {
    send_json(body_writer(request, code, "application/json")?, value)
}

fn send_json(mut body: Body<'_, '_>, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut body, value)?;
    std::io::Write::flush(&mut body)?;
    Ok(())
}
