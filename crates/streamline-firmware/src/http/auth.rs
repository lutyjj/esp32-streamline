//! Digest authorization of HTTP requests.

use std::sync::Mutex;

use streamline_core::{
    api::{Endpoint, HttpMethod},
    auth::{DigestAuthenticator, Verdict},
};

use super::Request;
use crate::random::EspRandom;

/// Authorize a request against the configured admin key, RFC 7616 digest.
///
/// An unprovisioned device (empty key) accepts writes so it can be
/// commissioned over its own setup AP. Once a key is set, callers must
/// answer the device's digest challenge; `Err` carries the
/// `WWW-Authenticate` value the 401 response must send. The `Authorization`
/// header is set by script, not by ambient browser credentials, so the API
/// stays CSRF-safe: a cross-origin request triggers a CORS preflight this
/// server never approves.
pub(super) fn authorize(
    request: &Request<'_, '_>,
    endpoint: Endpoint,
    admin_key: &str,
    authenticator: &Mutex<DigestAuthenticator>,
) -> Result<(), String> {
    let method = match endpoint.method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
    };
    let mut authenticator = authenticator.lock().expect("authenticator lock poisoned");
    let verdict = authenticator.authorize(
        admin_key,
        method,
        request.uri(),
        request.header("Authorization"),
        now_ms(),
    );
    match verdict {
        Verdict::Authorized => Ok(()),
        Verdict::Denied { stale } => Err(authenticator.challenge(&mut EspRandom, now_ms(), stale)),
    }
}

/// Monotonic milliseconds since boot, the clock nonce lifetimes run on.
fn now_ms() -> u64 {
    (unsafe { esp_idf_svc::sys::esp_timer_get_time() } / 1_000) as u64
}
