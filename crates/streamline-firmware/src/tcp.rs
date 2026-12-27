//! Bounded cleartext or TLS 1.3 PSK transport for the streaming task.

use std::{
    ffi::{CStr, CString},
    io::{self, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    os::fd::BorrowedFd,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use esp_idf_svc::sys;
use socket2::SockRef;
use streamline_core::{
    config::RuntimeConfig,
    stream::{Connector, SendFailed},
    transport::{KeyVerifier, TransportKey, TransportMode},
    transport_diagnostics::TlsFailure,
};

const CLEARTEXT_TIMEOUT: Duration = Duration::from_millis(250);
const TLS_TIMEOUT_MS: i32 = 2_000;
/// The type of service that ESP-IDF sends through the Wi-Fi queue for media.
const MEDIA_PRIORITY: u32 = 4 << 5;
const TLS_CIPHERSUITES: [i32; 2] = [sys::MBEDTLS_TLS1_3_AES_128_GCM_SHA256 as i32, 0];
const TLS_VERSION: &[u8] = b"TLSv1.3";
const TLS_CIPHERSUITE: &[u8] = b"TLS1-3-AES-128-GCM-SHA256";

// TLS 1.3 reserves an inner content type and rounds plaintext up for padding.
const _: () = assert!(
    sys::CONFIG_MBEDTLS_SSL_OUT_CONTENT_LEN as usize
        >= streamline_core::stream::MAX_BATCH_BYTES
            + sys::MBEDTLS_SSL_CID_TLS1_3_PADDING_GRANULARITY as usize
);

#[derive(Clone)]
enum TransportSecurity {
    Cleartext,
    TlsPsk(TransportKey),
}

/// A configured bridge endpoint, resolved again for each connection attempt.
#[derive(Clone)]
pub struct TargetAddress {
    host: String,
    port: u16,
    security: TransportSecurity,
}

impl TargetAddress {
    pub fn from_config(config: &RuntimeConfig) -> Result<Self> {
        let port = config.target_port;
        let security = match config.transport.mode {
            TransportMode::Cleartext => TransportSecurity::Cleartext,
            TransportMode::TlsPsk => TransportSecurity::TlsPsk(
                config
                    .transport
                    .keys
                    .active()
                    .cloned()
                    .ok_or_else(|| anyhow!("secure PCM transport has no active key"))?,
            ),
        };
        Ok(Self {
            host: config.target_host.clone(),
            port,
            security,
        })
    }
}

/// Opens connections to the bridge. Secure mode never retries against the
/// cleartext listener.
pub struct BridgeConnector {
    target: TargetAddress,
    /// The lowest stack high-water mark a handshake has logged.
    lowest_stack_free: u32,
}

impl BridgeConnector {
    pub const fn new(target: TargetAddress) -> Self {
        Self {
            target,
            lowest_stack_free: u32::MAX,
        }
    }
}

impl Connector for BridgeConnector {
    type Connection = Connection;

    fn connect(&mut self) -> Result<Connection, SendFailed> {
        let socket =
            resolve_socket(&self.target.host, self.target.port).map_err(SendFailed::network)?;
        match &self.target.security {
            TransportSecurity::Cleartext => connect_cleartext(&socket)
                .map(Connection::Cleartext)
                .map_err(SendFailed::network),
            TransportSecurity::TlsPsk(key) => {
                let quiet = QuietEspTls::new();
                let stream =
                    TlsConnection::connect(socket, key.clone()).map_err(SendFailed::handshake)?;
                // The mark only falls, so a reconnect loop stops logging once it
                // settles.
                let free = crate::task::lowest_free_stack();
                if free < self.lowest_stack_free {
                    self.lowest_stack_free = free;
                    log::info!("TLS PCM stack minimum free: {free} bytes");
                }
                Ok(Connection::Tls(stream, quiet))
            }
        }
    }
}

pub enum Connection {
    Cleartext(TcpStream),
    // Fields drop in order, so ESP-TLS stays quiet while the connection closes.
    Tls(TlsConnection, QuietEspTls),
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Cleartext(stream) => stream.write(bytes),
            Self::Tls(stream, _) => stream.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn connect_cleartext(target: &SocketAddr) -> Result<TcpStream> {
    let stream = TcpStream::connect_timeout(target, CLEARTEXT_TIMEOUT)
        .with_context(|| format!("TCP connect to {target} failed"))?;
    stream.set_write_timeout(Some(CLEARTEXT_TIMEOUT))?;
    configure_socket(&SockRef::from(&stream))?;
    Ok(stream)
}

/// Send each batch at once, also when capture stops after it, and as media.
fn configure_socket(socket: &SockRef<'_>) -> Result<()> {
    socket
        .set_tcp_nodelay(true)
        .and_then(|()| socket.set_tos_v4(MEDIA_PRIORITY))
        .context("cannot configure the PCM socket")
}

/// ESP-TLS and its mbedTLS port log every failed connect, handshake, read and
/// write under these tags.
const ESP_TLS_LOG_TAGS: [&CStr; 3] = [c"esp-tls", c"esp-tls-mbedtls", c"Dynamic Impl"];

/// Turns ESP-TLS's own logging off while the sender opens or holds a
/// connection. The sender names each failure from the ESP-TLS error record,
/// and its failure run decides which attempts reach the log. Update checks
/// pause the sender before they connect, so their ESP-TLS errors still log.
pub struct QuietEspTls;

impl QuietEspTls {
    fn new() -> Self {
        for tag in ESP_TLS_LOG_TAGS {
            unsafe { sys::esp_log_level_set(tag.as_ptr(), sys::esp_log_level_t_ESP_LOG_NONE) };
        }
        Self
    }
}

impl Drop for QuietEspTls {
    fn drop(&mut self) {
        // A null tag reads the default level, which these tags otherwise use.
        let level = unsafe { sys::esp_log_level_get(std::ptr::null()) };
        for tag in ESP_TLS_LOG_TAGS {
            unsafe { sys::esp_log_level_set(tag.as_ptr(), level) };
        }
    }
}

pub struct TlsConnection {
    handle: *mut sys::esp_tls_t,
    _key: Box<TransportKey>,
    _identity: CString,
    _psk: Box<sys::psk_key_hint>,
}

impl TlsConnection {
    fn connect(target: SocketAddr, key: TransportKey) -> Result<Self> {
        let hostname = CString::new(target.ip().to_string())?;
        let key = Box::new(key);
        let identity = CString::new(key.identity())?;
        let psk = Box::new(sys::psk_key_hint {
            key: key.psk().as_bytes().as_ptr(),
            key_size: key.psk().as_bytes().len(),
            hint: identity.as_ptr(),
        });
        let config = sys::esp_tls_cfg_t {
            timeout_ms: TLS_TIMEOUT_MS,
            psk_hint_key: &raw const *psk,
            ciphersuites_list: TLS_CIPHERSUITES.as_ptr(),
            tls_version: sys::esp_tls_proto_ver_t_ESP_TLS_VER_TLS_1_3,
            addr_family: sys::esp_tls_addr_family_ESP_TLS_AF_INET,
            ..Default::default()
        };
        let handle = unsafe { sys::esp_tls_init() };
        if handle.is_null() {
            return Err(anyhow!("cannot allocate ESP-TLS handle"));
        }
        let result = unsafe {
            sys::esp_tls_conn_new_sync(
                hostname.as_ptr(),
                hostname.as_bytes().len() as i32,
                i32::from(target.port()),
                &raw const config,
                handle,
            )
        };
        if result != 1 {
            let failure = classify_failure(handle);
            unsafe { sys::esp_tls_conn_destroy(handle) };
            return Err(anyhow!("{}", failure.describe(&target)));
        }
        if let Err(error) = validate_tls_profile(handle).and_then(|()| configure_tls_socket(handle))
        {
            unsafe { sys::esp_tls_conn_destroy(handle) };
            return Err(error);
        }
        Ok(Self {
            handle,
            _key: key,
            _identity: identity,
            _psk: psk,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written =
            unsafe { sys::esp_tls_conn_write(self.handle, bytes.as_ptr().cast(), bytes.len()) };
        usize::try_from(written)
            .map_err(|_| io::Error::other(format!("TLS PCM send failed ({written})")))
    }
}

/// The host-testable classifier mirrors the binding constants numerically;
/// any drift between the two fails this build.
const _: () = {
    use streamline_core::transport_diagnostics::tls_codes as codes;
    assert!(
        sys::ESP_ERR_ESP_TLS_CANNOT_RESOLVE_HOSTNAME
            == codes::ESP_ERR_ESP_TLS_CANNOT_RESOLVE_HOSTNAME
    );
    assert!(
        sys::ESP_ERR_ESP_TLS_CANNOT_CREATE_SOCKET == codes::ESP_ERR_ESP_TLS_CANNOT_CREATE_SOCKET
    );
    assert!(
        sys::ESP_ERR_ESP_TLS_FAILED_CONNECT_TO_HOST
            == codes::ESP_ERR_ESP_TLS_FAILED_CONNECT_TO_HOST
    );
    assert!(sys::ESP_ERR_ESP_TLS_CONNECTION_TIMEOUT == codes::ESP_ERR_ESP_TLS_CONNECTION_TIMEOUT);
    assert!(sys::ESP_ERR_ESP_TLS_TCP_CLOSED_FIN == codes::ESP_ERR_ESP_TLS_TCP_CLOSED_FIN);
    assert!(
        sys::ESP_ERR_ESP_TLS_SERVER_HANDSHAKE_TIMEOUT
            == codes::ESP_ERR_ESP_TLS_SERVER_HANDSHAKE_TIMEOUT
    );
    assert!(sys::MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE == codes::MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE);
    assert!(sys::MBEDTLS_ERR_SSL_HANDSHAKE_FAILURE == codes::MBEDTLS_ERR_SSL_HANDSHAKE_FAILURE);
    assert!(sys::MBEDTLS_ERR_SSL_CONN_EOF == codes::MBEDTLS_ERR_SSL_CONN_EOF);
    assert!(sys::MBEDTLS_ERR_SSL_INVALID_RECORD == codes::MBEDTLS_ERR_SSL_INVALID_RECORD);
    assert!(sys::MBEDTLS_ERR_SSL_UNEXPECTED_MESSAGE == codes::MBEDTLS_ERR_SSL_UNEXPECTED_MESSAGE);
    assert!(sys::MBEDTLS_ERR_SSL_TIMEOUT == codes::MBEDTLS_ERR_SSL_TIMEOUT);
    assert!(sys::ECONNRESET as i32 == codes::ECONNRESET);
    assert!(sys::ECONNREFUSED as i32 == codes::ECONNREFUSED);
};

/// Read the captured error of a failed connect through the public esp-tls
/// accessor — never the record struct's layout — and classify it in the
/// host-testable core.
fn classify_failure(handle: *mut sys::esp_tls_t) -> TlsFailure {
    let mut error_handle: sys::esp_tls_error_handle_t = std::ptr::null_mut();
    let mut last_error: i32 = 0;
    let mut captured_stack: i32 = 0;
    let mut certificate_flags: i32 = 0;
    let mut socket_error: i32 = 0;
    if unsafe { sys::esp_tls_get_error_handle(handle, &raw mut error_handle) } == 0
        && !error_handle.is_null()
    {
        last_error = unsafe {
            sys::esp_tls_get_and_clear_last_error(
                error_handle,
                &raw mut captured_stack,
                &raw mut certificate_flags,
            )
        };
        // The errno sits outside the record the call above returns.
        unsafe {
            sys::esp_tls_get_and_clear_error_type(
                error_handle,
                sys::esp_tls_error_type_t_ESP_TLS_ERR_TYPE_SYSTEM,
                &raw mut socket_error,
            )
        };
    }
    streamline_core::transport_diagnostics::classify_tls_failure(
        last_error,
        captured_stack,
        socket_error,
    )
}

/// ESP-TLS has no setting for these options, so they go to the socket it opened.
fn configure_tls_socket(handle: *mut sys::esp_tls_t) -> Result<()> {
    let mut socket = -1;
    if unsafe { sys::esp_tls_get_conn_sockfd(handle, &raw mut socket) } != sys::ESP_OK {
        return Err(anyhow!("TLS connection exposes no socket"));
    }
    // SAFETY: ESP-TLS keeps the socket open until the handle is destroyed.
    let socket = unsafe { BorrowedFd::borrow_raw(socket) };
    configure_socket(&SockRef::from(&socket))
}

fn validate_tls_profile(handle: *mut sys::esp_tls_t) -> Result<()> {
    let context = unsafe { sys::esp_tls_get_ssl_context(handle) };
    if context.is_null() {
        return Err(anyhow!("TLS connection has no Mbed TLS context"));
    }
    let ssl = context.cast::<sys::mbedtls_ssl_context>();
    let version = unsafe { sys::mbedtls_ssl_get_version(ssl) };
    let ciphersuite = unsafe { sys::mbedtls_ssl_get_ciphersuite(ssl) };
    if version.is_null() || ciphersuite.is_null() {
        return Err(anyhow!("TLS connection has no negotiated profile"));
    }
    if unsafe { CStr::from_ptr(version) }.to_bytes() != TLS_VERSION
        || unsafe { CStr::from_ptr(ciphersuite) }.to_bytes() != TLS_CIPHERSUITE
    {
        return Err(anyhow!("bridge negotiated an unsupported TLS profile"));
    }
    if !unsafe { sys::mbedtls_ssl_get_peer_cert(ssl) }.is_null() {
        return Err(anyhow!(
            "bridge did not authenticate with the transport PSK"
        ));
    }
    let payload_capacity = unsafe { sys::mbedtls_ssl_get_max_out_record_payload(ssl) };
    if payload_capacity < streamline_core::stream::MAX_BATCH_BYTES as i32 {
        return Err(anyhow!(
            "TLS outgoing payload capacity {payload_capacity} cannot hold a PCM send batch"
        ));
    }
    Ok(())
}

impl Drop for TlsConnection {
    fn drop(&mut self) {
        unsafe { sys::esp_tls_conn_destroy(self.handle) };
    }
}

pub struct TlsKeyVerifier;

impl KeyVerifier for TlsKeyVerifier {
    fn verify(&self, host: &str, port: u16, key: &TransportKey) -> Result<(), String> {
        let target = resolve_socket(host, port).map_err(|error| error.to_string())?;
        TlsConnection::connect(target, key.clone())
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

fn resolve_socket(host: &str, port: u16) -> Result<SocketAddr> {
    (host, port)
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve PCM target {host}:{port}"))?
        .next()
        .ok_or_else(|| anyhow!("PCM target {host}:{port} resolved to no addresses"))
}
