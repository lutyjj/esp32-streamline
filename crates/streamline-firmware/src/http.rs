//! Local provisioning and runtime HTTP adapter.

mod auth;
mod handlers;
mod requests;
mod responses;

use std::{
    ffi::{CStr, CString},
    io,
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, Result, bail};
use embedded_svc::http::Method;
use esp_idf_svc::{
    handle::RawHandle,
    http::server::{Configuration, EspHttpConnection, EspHttpServer},
    sys::{self, esp, httpd_err_code_t, httpd_req_t},
};
use handlers::Handler;
use streamline_core::{
    api::{self, Endpoint, HttpMethod},
    auth::DigestAuthenticator,
    mutation::MutationError,
};

use crate::{device::Device, download::Download};

// Stored gzipped (build.rs compresses them into OUT_DIR) and served with
// `Content-Encoding: gzip`.
const INDEX_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/index.html.gz"));
const OPENAPI_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/openapi.json.gz"));

/// What every route serves.
#[derive(Default)]
struct Api {
    /// Published once the device has started. Requests that come before wait.
    device: OnceLock<Arc<Device>>,
    /// Digest-authentication nonce state (see [`streamline_core::auth`]).
    authenticator: Mutex<DigestAuthenticator>,
}

/// Read `endpoint` through the HTTP server, as a client does.
pub fn probe(endpoint: Endpoint) -> Result<()> {
    let path = if cfg!(feature = "qemu-fail-management") {
        "/api/missing-management-probe"
    } else {
        endpoint.path
    };
    Download::open(&format!("http://127.0.0.1{path}"))
        .and_then(|mut answer| Ok(io::copy(&mut answer, &mut io::sink())?))
        .with_context(|| format!("management probe {}", endpoint.path))?;
    Ok(())
}

fn method(endpoint: Endpoint) -> Method {
    match endpoint.method {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
        HttpMethod::Put => Method::Put,
        HttpMethod::Delete => Method::Delete,
    }
}

/// A request as the server hands it to a route.
type Request<'request, 'connection> =
    embedded_svc::http::server::Request<&'request mut EspHttpConnection<'connection>>;

/// Answer one request. The authentication, the control lock and the refusals of
/// a busy device follow from the endpoint's declaration, so no handler can
/// forget them.
fn answer(
    mut request: Request<'_, '_>,
    endpoint: Endpoint,
    handler: Handler,
    api: &Api,
) -> Result<()> {
    let device = api.device.wait();
    let _control = (!api::OUTSIDE_CONTROL.contains(&endpoint)).then(|| device.lock_control());
    if endpoint.auth {
        let admin_key = device.lock_config().admin_key.clone();
        if let Err(challenge) = auth::authorize(&request, endpoint, &admin_key, &api.authenticator)
        {
            return responses::unauthorized(request, &challenge);
        }
    }
    match handler {
        Handler::Read(read) => read(request, device),
        Handler::Write(write) => {
            let outcome = admit_write(device, endpoint).and_then(|()| write(&mut request, device));
            responses::write_response(request, device, outcome)
        }
    }
}

/// Refuse a write that a restart or a running update would undo.
fn admit_write(device: &Device, endpoint: Endpoint) -> Result<(), MutationError> {
    if device.restart.is_pending() {
        return Err(MutationError::Unavailable(
            "device is restarting".to_owned(),
        ));
    }
    if api::RESTARTING.contains(&endpoint) {
        device.ota.require_idle()?;
    }
    Ok(())
}

/// A listener with its complete route table. It lives until the device
/// restarts: dropping it would unregister routes while the server task may
/// still be matching requests.
pub struct Listener {
    _server: EspHttpServer<'static>,
    api: Arc<Api>,
}

/// Initialize the listener and register every route before any network
/// interface can accept traffic. ESP-IDF publishes a handler-table slot before
/// it fills that slot in, so a route registered while requests arrive can be
/// matched half-built.
pub fn bind() -> Result<Listener> {
    esp_idf_svc::netif::NetifStack::initialize()?;
    let mut server = EspHttpServer::new(&Configuration {
        // Authenticated transport-key writes serialize a complete atomic state
        // generation before returning the one-time credential. Keep that work
        // on the HTTP task without approaching FreeRTOS's stack guard.
        stack_size: 14_336,
        // One slot per API endpoint and the `/` console handler, so a new route
        // never silently overflows the table.
        max_uri_handlers: api::ENDPOINTS.len() + 1,
        uri_match_wildcard: true,
        ..Default::default()
    })?;
    let api = Arc::new(Api::default());
    server.fn_handler("/", Method::Get, move |request| {
        responses::respond_gzip(request, 200, "text/html; charset=utf-8", INDEX_GZ)
    })?;

    for &(endpoint, handler) in &handlers::ROUTES {
        let api = Arc::clone(&api);
        server.fn_handler(endpoint.path, method(endpoint), move |request| {
            answer(request, endpoint, handler, &api)
        })?;
    }
    esp!(unsafe {
        sys::httpd_register_err_handler(
            server.handle(),
            sys::httpd_err_code_t_HTTPD_404_NOT_FOUND,
            Some(not_found),
        )
    })?;
    Ok(Listener {
        _server: server,
        api,
    })
}

/// Serve `device` from the listener's routes.
pub fn start(listener: &Listener, device: Arc<Device>) -> Result<()> {
    let console_url = device.setup_address.map(|address| {
        CString::new(crate::captive_portal::console_url(address)).expect("a URL has no NUL byte")
    });
    // Each request a client gets wrong, such as an unknown path or an oversized
    // header, warns under these tags, so any client could push the device's own
    // lines out of the log; ESP-IDF's captive-portal example quiets them too.
    // Errors still log. The warnings stay on until the API serves: a startup
    // request that misses a route still shows, and so does a client's mistake
    // in that window.
    for tag in [c"httpd_uri", c"httpd_txrx", c"httpd_parse"] {
        unsafe { sys::esp_log_level_set(tag.as_ptr(), sys::esp_log_level_t_ESP_LOG_ERROR) };
    }
    if CAPTIVE_PORTAL.set(console_url).is_err() || listener.api.device.set(device).is_err() {
        bail!("the API already serves a device");
    }
    Ok(())
}

/// The setup console URL while the setup network serves clients. ESP-IDF error
/// handlers receive no context, and the firmware runs one listener.
static CAPTIVE_PORTAL: OnceLock<Option<CString>> = OnceLock::new();
const REDIRECT_BODY: &CStr = c"Open the StreamLine setup console.";

/// Answer a request no route matched. While the setup network serves clients,
/// a GET redirects to the setup console, as captive-portal probes expect;
/// anything else gets ESP-IDF's own 404.
unsafe extern "C" fn not_found(
    request: *mut httpd_req_t,
    error: httpd_err_code_t,
) -> sys::esp_err_t {
    let is_get = unsafe { (*request).method } == sys::http_method_HTTP_GET as i32;
    match CAPTIVE_PORTAL.wait() {
        Some(console_url) if is_get => {
            // A line per probe would push the setup lines out of the device log.
            log::trace!(
                "redirecting setup HTTP probe to {}",
                console_url.to_string_lossy()
            );
            unsafe {
                sys::httpd_resp_set_status(request, c"303 See Other".as_ptr());
                sys::httpd_resp_set_type(request, c"text/plain; charset=utf-8".as_ptr());
                sys::httpd_resp_set_hdr(request, c"Cache-Control".as_ptr(), c"no-store".as_ptr());
                sys::httpd_resp_set_hdr(request, c"Location".as_ptr(), console_url.as_ptr());
                sys::httpd_resp_send(
                    request,
                    REDIRECT_BODY.as_ptr(),
                    REDIRECT_BODY.to_bytes().len() as isize,
                )
            }
        }
        _ => {
            unsafe { sys::httpd_resp_send_err(request, error, core::ptr::null()) };
            sys::ESP_FAIL
        }
    }
}
