//! The wall clock, which only the certificates of an HTTPS download need.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use esp_idf_svc::{
    sntp::{EspSntp, SntpConf},
    sys::{self, EspError},
};

/// The NTP pool does not allow its own names as the default of a product, and some of
/// its servers do not answer. This is one service with many servers.
const TIME_SERVER: &str = "time.cloudflare.com";
const SYNC_TIMEOUT: Duration = Duration::from_secs(45);

static SYNCHRONIZED: AtomicBool = AtomicBool::new(false);

/// Keep the clock at the network's time for as long as the client lives.
pub fn start() -> Result<EspSntp<'static>, EspError> {
    let configuration = SntpConf {
        servers: [TIME_SERVER],
        ..Default::default()
    };
    EspSntp::new_with_callback(&configuration, |_| {
        SYNCHRONIZED.store(true, Ordering::Release);
    })
}

/// Wait for the first time that the network gives after a boot.
pub fn wait_until_synchronized() -> Result<()> {
    if SYNCHRONIZED.load(Ordering::Acquire) {
        return Ok(());
    }
    // After failures lwIP pauses for up to 150 seconds. A restart asks again now.
    ensure!(
        unsafe { sys::sntp_restart() },
        "the SNTP client is not running"
    );
    let started = Instant::now();
    while !SYNCHRONIZED.load(Ordering::Acquire) {
        ensure!(
            started.elapsed() < SYNC_TIMEOUT,
            "no answer from the time server"
        );
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
