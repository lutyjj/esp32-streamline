//! Local provisioning and runtime HTTP adapter.

mod auth;
mod handlers;
mod requests;
mod responses;
mod writes;

use std::{
    ffi::{CStr, CString},
    io,
    net::Ipv4Addr,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};

use anyhow::{Context, Result, bail};
use embedded_svc::http::Method;
use esp_idf_svc::{
    handle::RawHandle,
    http::server::{Configuration, EspHttpConnection, EspHttpServer},
    sys::{self, esp, httpd_err_code_t, httpd_req_t},
};
use handlers::Handler;
/// The flows that the buttons share with the API.
pub(crate) use handlers::{audio::apply_audio, system::erase_settings};
use streamline_core::{
    analog_passthrough::AnalogPassthroughState,
    api::{self, Endpoint, HttpMethod},
    board,
    config::RuntimeConfig,
    health::HealthReport,
    indicator::{self, IndicatorState},
    mode::Mode,
    mutation::MutationError,
    profiles::AudioProfileCatalog,
    setup_network::SetupNetwork,
    stream::StreamStatus,
    transport::KeyVerifier,
    update::progress::OtaProgress,
};

use crate::{codec::DeviceCodec, download::Download, mdns::Mdns, nvs::ConfigStore};

// Stored gzipped (build.rs compresses them into OUT_DIR) and served with
// `Content-Encoding: gzip`.
const INDEX_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/index.html.gz"));
const OPENAPI_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/openapi.json.gz"));

pub struct ApiState {
    /// Serializes complete control operations across HTTP and physical buttons.
    pub control: Mutex<()>,
    pub restart: streamline_core::restart::Restart,
    pub mode: Mode,
    pub hostname: String,
    pub board_catalog: Arc<Vec<board::Board>>,
    pub board: Arc<board::Board>,
    pub config: Arc<Mutex<RuntimeConfig>>,
    pub audio_profiles: Arc<Mutex<AudioProfileCatalog>>,
    pub store: Arc<Mutex<ConfigStore>>,
    pub stream: Option<Arc<StreamStatus>>,
    pub key_verifier: Option<Arc<dyn KeyVerifier>>,
    /// Live codec control for immediate audio and local-output changes. It also
    /// stays available in network recovery when persisted local output is on.
    pub codec: Option<Arc<Mutex<DeviceCodec<'static>>>>,
    pub analog_passthrough: Arc<Mutex<AnalogPassthroughState>>,
    pub mdns: Option<Arc<Mutex<Mdns>>>,
    pub ota: Arc<OtaProgress>,
    /// The startup health verdict, assembled once at boot (see [`streamline_core::health`]).
    pub health: Arc<HealthReport>,
    /// The setup network's credentials, loaded at boot (see
    /// [`streamline_core::setup_network`]). Stable for the device's life; the API shows
    /// them only in the factory-reset response.
    pub setup_network: SetupNetwork,
    /// The device's address on its own setup network, while that runs.
    pub setup_address: Option<Ipv4Addr>,
    /// Digest-authentication nonce state (see [`streamline_core::auth`]).
    pub auth: Mutex<streamline_core::auth::DigestAuthenticator>,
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

/// Shared-state access for every handler, read and write alike.
///
/// The espidf target's panic strategy is `abort`, so a panic resets the device
/// instead of unwinding and no lock is ever observed poisoned. These accessors
/// therefore unwrap, and no path answers a 500 that only unwinding could
/// produce.
impl ApiState {
    fn lock_control(&self) -> MutexGuard<'_, ()> {
        self.control.lock().expect("control lock poisoned")
    }

    /// The control lock when no request holds it. The main loop never waits for
    /// a request, which can take seconds to answer a slow client.
    pub fn try_lock_control(&self) -> Option<MutexGuard<'_, ()>> {
        self.control.try_lock().ok()
    }

    pub fn lock_config(&self) -> MutexGuard<'_, RuntimeConfig> {
        self.config.lock().expect("configuration lock poisoned")
    }

    pub fn lock_store(&self) -> MutexGuard<'_, ConfigStore> {
        self.store
            .lock()
            .expect("configuration store lock poisoned")
    }

    /// What the status light shows, and the status answer names.
    pub fn indicator(&self) -> IndicatorState {
        indicator::select(
            self.mode,
            self.health.status,
            self.stream.as_ref().is_some_and(|stream| stream.playing()),
        )
    }

    /// Refuse a write that a restart or a running update would undo.
    fn admit_write(&self, endpoint: Endpoint) -> Result<(), MutationError> {
        if self.restart.is_pending() {
            return Err(MutationError::Unavailable(
                "device is restarting".to_owned(),
            ));
        }
        if api::RESTARTING.contains(&endpoint) {
            self.ota.require_idle()?;
        }
        Ok(())
    }

    fn lock_audio_profiles(&self) -> MutexGuard<'_, AudioProfileCatalog> {
        self.audio_profiles
            .lock()
            .expect("audio profile lock poisoned")
    }
}

fn method(endpoint: Endpoint) -> Method {
    match endpoint.method {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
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
    state: &ApiState,
) -> Result<()> {
    let _control = (!api::OUTSIDE_CONTROL.contains(&endpoint)).then(|| state.lock_control());
    if let Err(challenge) = auth::authorized_for(&request, state, endpoint) {
        return responses::unauthorized(request, &challenge);
    }
    match handler {
        Handler::Read(read) => read(request, state),
        Handler::Write(write) => {
            let outcome = state
                .admit_write(endpoint)
                .and_then(|()| write(&mut request, state));
            responses::write_response(request, state, outcome)
        }
    }
}

/// A listener with its complete route table. Requests that reach it before
/// [`start`] publishes the API state wait for that state. The listener lives
/// until the device restarts: dropping it would unregister routes while the
/// server task may still be matching requests.
pub struct Listener {
    _server: EspHttpServer<'static>,
    state: Arc<OnceLock<Arc<ApiState>>>,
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
    let state = Arc::new(OnceLock::<Arc<ApiState>>::new());
    server.fn_handler("/", Method::Get, move |request| {
        responses::respond_gzip(request, 200, "text/html; charset=utf-8", INDEX_GZ)
    })?;

    for &(endpoint, handler) in &handlers::ROUTES {
        let state = Arc::clone(&state);
        server.fn_handler(endpoint.path, method(endpoint), move |request| {
            answer(request, endpoint, handler, state.wait())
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
        state,
    })
}

/// Serve `state` from the listener's routes.
pub fn start(listener: &Listener, state: Arc<ApiState>) -> Result<()> {
    let console_url = state.setup_address.map(|address| {
        CString::new(streamline_core::captive_portal::console_url(address))
            .expect("a URL has no NUL byte")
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
    if CAPTIVE_PORTAL.set(console_url).is_err() || listener.state.set(state).is_err() {
        bail!("API state is already published");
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
