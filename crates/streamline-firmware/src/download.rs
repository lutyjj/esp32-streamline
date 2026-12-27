//! Downloads over HTTP(S): the images of the updater, and the device's own
//! endpoints in the self-test at boot.
//!
//! Built on `esp_http_client` directly, because the esp-idf-svc client does not
//! expose the TLS receive buffer's strategy and follows redirects without end.

use std::{ffi::CString, io};

use anyhow::{Context, Result, bail};
use esp_idf_svc::sys::{self, esp};

/// GitHub's `releases/latest/download/` addresses resolve through one or two
/// hops; anything past this bound is a broken or hostile server.
const MAX_REDIRECTS: usize = 5;
/// The HTTP client's own buffers. The TLS records have others.
const RESPONSE_BUFFER_BYTES: i32 = 4_096;
/// Holds the request line. GitHub's signed address alone takes about 870 bytes,
/// and a device that cannot ask for it cannot update.
const REQUEST_BUFFER_BYTES: i32 = 2_048;

/// The body of a 200 answer, ready to read. A server that sends nothing for five
/// seconds, the client's default, ends it with an error. Errors never echo the
/// URL, which can carry a signed query.
pub struct Download {
    client: sys::esp_http_client_handle_t,
}

impl Download {
    /// Issue a GET and follow its redirects.
    pub fn open(url: &str) -> Result<Self> {
        let url = CString::new(url).context("URL contains a NUL byte")?;
        let config = sys::esp_http_client_config_t {
            url: url.as_ptr(),
            crt_bundle_attach: Some(sys::esp_crt_bundle_attach),
            buffer_size: RESPONSE_BUFFER_BYTES,
            buffer_size_tx: REQUEST_BUFFER_BYTES,
            // Hold one TLS receive buffer until the end. A buffer per record costs
            // a fresh contiguous 17 KB block each time, which a megabyte download
            // cannot win repeatedly from a fragmenting heap.
            tls_dyn_buf_strategy:
                sys::esp_http_client_tls_dyn_buf_strategy_t_HTTP_TLS_DYN_BUF_RX_STATIC,
            ..Default::default()
        };
        // SAFETY: `config` and the URL it points at outlive the call; the client
        // copies what it keeps.
        let client = unsafe { sys::esp_http_client_init(&raw const config) };
        if client.is_null() {
            bail!("cannot create HTTP client");
        }
        let mut download = Self { client };
        for _ in 0..=MAX_REDIRECTS {
            match download.request()? {
                200 => return Ok(download),
                301 | 302 | 303 | 307 | 308 => {
                    download.redirect().context("cannot follow a redirect")?;
                }
                status => bail!("the server returned HTTP {status}"),
            }
        }
        bail!("too many redirects")
    }

    /// The body's length in bytes; 0 when the server did not declare it.
    pub fn length(&self) -> u32 {
        // SAFETY: `self.client` is a live client handle.
        let length = unsafe { sys::esp_http_client_get_content_length(self.client) };
        length.try_into().unwrap_or(0)
    }

    /// Send the request and receive the status and the headers.
    fn request(&self) -> Result<i32> {
        // SAFETY: `self.client` is a live client handle.
        unsafe {
            esp!(sys::esp_http_client_open(self.client, 0)).context("cannot connect")?;
            if sys::esp_http_client_fetch_headers(self.client) < 0 {
                bail!("the server did not answer");
            }
            Ok(sys::esp_http_client_get_status_code(self.client))
        }
    }

    /// Turn to the address that the answer names. A kept-alive connection stays
    /// open, as in `esp_http_client_perform`: a hop on the same host then skips
    /// a TLS handshake. The client itself closes it when the host changes.
    fn redirect(&mut self) -> Result<()> {
        io::copy(self, &mut io::sink())?;
        // SAFETY: `self.client` is a live client handle.
        unsafe {
            esp!(sys::esp_http_client_set_redirection(self.client))?;
            if !sys::esp_http_client_is_persistent_connection(self.client) {
                esp!(sys::esp_http_client_close(self.client))?;
            }
        }
        Ok(())
    }
}

impl io::Read for Download {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: the pointer and the length describe live writable memory.
        let read = unsafe {
            sys::esp_http_client_read(self.client, buffer.as_mut_ptr().cast(), buffer.len() as _)
        };
        match usize::try_from(read) {
            // SAFETY: `self.client` is a live client handle.
            Ok(0) if !unsafe { sys::esp_http_client_is_complete_data_received(self.client) } => {
                Err(io::Error::other("the server closed the connection early"))
            }
            Ok(read) => Ok(read),
            Err(_) if read == -sys::ESP_ERR_HTTP_EAGAIN => {
                Err(io::Error::other("the server stopped sending"))
            }
            Err(_) => Err(io::Error::other("the connection failed")),
        }
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        // SAFETY: the handle is dropped exactly once. The cleanup also closes the
        // connection.
        unsafe { sys::esp_http_client_cleanup(self.client) };
    }
}
