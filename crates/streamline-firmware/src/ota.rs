//! Over-the-air firmware updates from GitHub releases.
//!
//! The device finds and pulls updates itself: the image of the newest release
//! is always at one address, and its header states its version. An installed
//! image boots in pending-verify until [`mark_current_valid`] confirms it, so a
//! bad image rolls back instead of bricking the device.

use std::{
    ffi::CStr,
    io::{BufRead, BufReader},
    sync::{Arc, Mutex},
};

use anyhow::{anyhow, bail, Context, Result};
use esp_idf_svc::{
    hal::task::thread::ThreadSpawnConfiguration,
    ota::{EspFirmwareInfoLoad, EspOta},
    sys,
};
use streamline_core::{
    mutation::MutationError,
    stream::{StreamStatus, pause_transport},
    update::{
        self,
        outcome::{InstallRecord, InstallResult},
        progress::{OtaProgress, Phase},
    },
};

use crate::{download::Download, nvs::ConfigStore, task, time};

/// The image of the newest release. GitHub redirects the address to it. An
/// emulated device asks the server of the firmware tests.
const LATEST_IMAGE: &str = if cfg!(feature = "qemu") {
    "http://10.0.2.2:8463/streamline-ota.bin"
} else {
    "https://github.com/lutyjj/esp32-streamline/releases/latest/download/streamline-ota.bin"
};
/// One flash sector, the unit that a slot is erased and written in.
const SECTOR_BYTES: usize = 4_096;
/// Keeps about 3 KB free through a download over HTTPS and the signature check.
/// The worker logs its low-water mark.
const STACK_BYTES: usize = 8_192;

/// Whether this firmware enforces vendor RSA-3072 signatures on over-the-air
/// images (`CONFIG_SECURE_SIGNED_ON_UPDATE_NO_SECURE_BOOT`). `esp_ota` verifies
/// the signature against the running app's embedded public key before it commits
/// a slot, so an image the vendor did not sign is never committed by OTA. This
/// guards the network path, not boot-time or physical-flash tampering (that
/// needs Secure Boot). Read from the sdkconfig option esp-idf-sys propagates as
/// a cfg, so status stays honest on an unsigned self-build (which reports
/// `false`).
pub const SIGNED_UPDATES: bool = cfg!(esp_idf_secure_signed_on_update_no_secure_boot);

/// Confirm the running slot so the rollback watchdog accepts this image as good.
///
/// Called once the device has booted far enough to be manageable (Wi-Fi and the
/// console are up). On a slot that is not pending verification this is a
/// no-op, so the normal boot path can call it unconditionally.
pub fn mark_current_valid() -> Result<()> {
    EspOta::new()?.mark_running_slot_valid()?;
    log::info!("running firmware slot confirmed valid");
    Ok(())
}

pub fn signing_key_sha256() -> &'static str {
    static DIGEST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut digests: sys::esp_image_sig_public_key_digests_t = unsafe { core::mem::zeroed() };
        let result = unsafe {
            sys::esp_secure_boot_get_signature_blocks_for_running_app(true, &raw mut digests)
        };
        if result == sys::ESP_OK && digests.num_digests > 0 {
            streamline_core::hex::encode(&digests.key_digests[0])
        } else {
            String::new()
        }
    })
}

/// The inactive OTA slot when it holds a valid, bootable image; `None` when
/// there is nothing to roll back to (a freshly serial-flashed device has only
/// one slot written).
fn valid_rollback_slot() -> Option<*const sys::esp_partition_t> {
    // SAFETY: the OTA partition APIs only read the partition table and otadata.
    let other = unsafe { sys::esp_ota_get_next_update_partition(core::ptr::null()) };
    if other.is_null() {
        return None;
    }
    let mut state = sys::esp_ota_img_states_t_ESP_OTA_IMG_UNDEFINED;
    let read = unsafe { sys::esp_ota_get_state_partition(other, &raw mut state) };
    (read == sys::ESP_OK && state == sys::esp_ota_img_states_t_ESP_OTA_IMG_VALID).then_some(other)
}

/// The firmware version the device would roll back into, when a valid previous
/// slot exists. `Some("")` when the slot is valid but its version cannot be
/// read; `None` when there is nothing to roll back to.
///
/// Read fresh on every call: an install erases the inactive slot as soon as it
/// begins writing, so a value cached at boot is wrong from that moment until
/// the next reboot, which a failed install never reaches. The read costs less
/// than the status response's own jitter, so caching it buys nothing.
pub fn rollback_target() -> Option<String> {
    let slot = valid_rollback_slot()?;
    let mut desc: sys::esp_app_desc_t = unsafe { core::mem::zeroed() };
    // SAFETY: `slot` is a live partition pointer; the call fills `desc`.
    if unsafe { sys::esp_ota_get_partition_description(slot, &raw mut desc) } == sys::ESP_OK {
        // SAFETY: ESP-IDF stores the version as a NUL-terminated array.
        let version = unsafe { std::ffi::CStr::from_ptr(desc.version.as_ptr()) };
        Some(version.to_string_lossy().into_owned())
    } else {
        Some(String::new())
    }
}

/// How the install before this boot ended, from the record it left and the
/// slot this boot runs from.
pub fn last_install_result(store: &Mutex<ConfigStore>) -> InstallResult {
    let record = match store.lock() {
        Ok(store) => store.install_record(),
        Err(_) => None,
    };
    record.map_or(InstallResult::None, |record| record.result(running_slot()))
}

/// The label of the slot this boot runs from, such as `ota_0`.
pub fn running_slot() -> &'static str {
    static LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    // SAFETY: the running partition is static for the life of the image.
    LABEL.get_or_init(|| partition_label(unsafe { sys::esp_ota_get_running_partition() }))
}

/// The label of `partition`, such as `ota_1`; empty for a null pointer.
fn partition_label(partition: *const sys::esp_partition_t) -> String {
    if partition.is_null() {
        return String::new();
    }
    // SAFETY: a partition table entry's label is a NUL-terminated array.
    unsafe { std::ffi::CStr::from_ptr((*partition).label.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// Point the next boot at the inactive slot, returning to the previous firmware.
/// Instant and offline — no re-download. The slot boots in pending-verify, so
/// the normal boot path confirms it (or the bootloader bounces back), which
/// keeps the manual rollback as safe as an automatic one. Refuses when there is
/// no valid image to return to; the caller reboots on success.
pub fn select_rollback_slot() -> Result<()> {
    let slot = valid_rollback_slot()
        .ok_or_else(|| anyhow!("no valid previous firmware to roll back to"))?;
    // SAFETY: `slot` is a valid partition verified just above.
    let err = unsafe { sys::esp_ota_set_boot_partition(slot) };
    if err != sys::ESP_OK {
        bail!("could not select the previous firmware slot (error {err})");
    }
    log::info!("selected the previous firmware slot for the next boot");
    Ok(())
}

/// Where an install pulls its image from.
pub enum Source {
    /// The newest published GitHub release; refused unless strictly newer than
    /// the running firmware.
    LatestRelease,
    /// The image at this address, whatever its version, so a development build
    /// can replace any release. The address can hold a credential: never show it.
    Custom(String),
}

/// Whether a worker should stop after checking or go on to install.
enum Action {
    /// Report whether a newer release exists, then stop.
    Check,
    /// Download the image from `Source`, verify, and reboot into it.
    Install(Source),
}

/// Check GitHub for a newer release without installing anything. The HTTP
/// handler returns immediately; callers poll [`OtaProgress::snapshot`] for the
/// result (`up-to-date` or `update-available`).
pub fn spawn_check(
    progress: &Arc<OtaProgress>,
    stream: Option<Arc<StreamStatus>>,
) -> Result<(), MutationError> {
    spawn(progress, Action::Check, None, stream)
}

/// Kick off an install on a worker thread. The HTTP handler returns
/// immediately; callers poll [`OtaProgress::snapshot`] for status. A successful
/// install reboots the device into the new slot; the outcome is persisted in
/// `store` so it survives the reboot (and a possible rollback). The install
/// pauses `stream` while it runs and resumes it
/// on failure.
pub fn spawn_update(
    progress: &Arc<OtaProgress>,
    store: Arc<Mutex<ConfigStore>>,
    source: Source,
    stream: Option<Arc<StreamStatus>>,
) -> Result<(), MutationError> {
    spawn(progress, Action::Install(source), Some(store), stream)
}

fn spawn(
    progress: &Arc<OtaProgress>,
    action: Action,
    store: Option<Arc<Mutex<ConfigStore>>>,
    stream: Option<Arc<StreamStatus>>,
) -> Result<(), MutationError> {
    progress.start(|| {
        let worker_progress = Arc::clone(progress);
        let pending = task::prepare(
            &ThreadSpawnConfiguration {
                name: Some(c"ota-update"),
                stack_size: STACK_BYTES,
                ..Default::default()
            },
            move || {
                run(
                    &worker_progress,
                    &action,
                    store.as_deref(),
                    stream.as_deref(),
                );
                // SAFETY: a null handle selects this running task.
                log::info!("OTA worker stack minimum free: {} bytes", unsafe {
                    sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut())
                });
            },
        );
        match pending {
            Ok(worker) => {
                worker.commit();
                Ok(())
            }
            Err(error) => {
                let message = format!("cannot start OTA worker: {error:#}");
                Err(MutationError::Unavailable(message))
            }
        }
    })
}

fn run(
    progress: &OtaProgress,
    action: &Action,
    store: Option<&Mutex<ConfigStore>>,
    stream: Option<&StreamStatus>,
) {
    progress.set_message("pausing audio for firmware maintenance");
    let pause = match stream
        .map(|stream| pause_transport(stream, esp_idf_svc::hal::delay::FreeRtos::delay_ms))
        .transpose()
    {
        Ok(pause) => pause,
        Err(error) => {
            note_outcome(store, error);
            return progress.fail(error);
        }
    };
    let outcome = run_paused(progress, action, store);
    drop(pause);
    match outcome {
        Ok(phase) => progress.set_phase(phase),
        Err(error) => progress.fail(&error),
    }
}

fn run_paused(
    progress: &OtaProgress,
    action: &Action,
    store: Option<&Mutex<ConfigStore>>,
) -> Result<Phase, String> {
    let custom = match &action {
        Action::Install(Source::Custom(url)) => Some(url.as_str()),
        _ => None,
    };
    // The clock is for TLS certificates. An offline bench can still install over
    // plain HTTP.
    if custom.unwrap_or(LATEST_IMAGE).starts_with("https://") {
        progress.set_message("synchronizing clock");
        time::wait_for_sync().map_err(|error| format!("time synchronization failed: {error:#}"))?;
    }
    if let Some(url) = custom {
        return install_and_reboot("custom image", || Image::open(url), progress, store);
    }

    let current = env!("CARGO_PKG_VERSION");
    progress.set_message("checking latest release");
    let image = Image::open(LATEST_IMAGE)
        .or_else(|error| {
            log::warn!("release check failed: {error:#}");
            progress.set_message("retrying release check; audio paused");
            esp_idf_svc::hal::delay::FreeRtos::delay_ms(1_000);
            Image::open(LATEST_IMAGE)
        })
        .map_err(|error| format!("update check failed: {error:#}"))?;
    let version = image.version.clone();
    progress.set_latest(&version);

    if !update::is_newer(current, &version) {
        progress.set_message(&format!("already on the latest release ({current})"));
        return Ok(Phase::UpToDate);
    }

    if let Action::Check = action {
        progress.set_message(&format!("update {version} available"));
        return Ok(Phase::UpdateAvailable);
    }

    install_and_reboot(&version, || Ok(image), progress, store)
}

/// A firmware image whose download has reached the end of its header.
struct Image {
    version: String,
    /// Every byte of the image: reading the header does not consume it.
    bytes: BufReader<Download>,
}

impl Image {
    fn open(url: &str) -> Result<Self> {
        let mut bytes = BufReader::with_capacity(SECTOR_BYTES, Download::open(url)?);
        let header = EspFirmwareInfoLoad
            .fetch_native(bytes.fill_buf()?)
            .filter(|header| header.app_desc.magic_word == sys::ESP_APP_DESC_MAGIC_WORD)
            .context("the file is not a firmware image")?;
        let version = CStr::from_bytes_until_nul(&header.app_desc.version)
            .context("the image states no version")?
            .to_string_lossy()
            .into_owned();
        Ok(Self { version, bytes })
    }

    /// Write the image to the inactive slot, check its signature and make the
    /// slot the next to boot.
    fn install(mut self, progress: &OtaProgress) -> Result<()> {
        let total = self.bytes.get_ref().length();
        let mut written = 0;
        progress.set_progress(written, total);
        let mut ota = EspOta::new().context("cannot open OTA partition set")?;
        // Erases each sector as the image reaches it, so the server never waits
        // for the whole slot.
        let mut slot = ota
            .initiate_update_with_known_size(sys::OTA_WITH_SEQUENTIAL_WRITES as usize)
            .context("cannot begin OTA write")?;
        loop {
            let chunk = self.bytes.fill_buf().context("the download failed")?;
            let length = chunk.len();
            if length == 0 {
                break;
            }
            slot.write(chunk).context("cannot write the image")?;
            self.bytes.consume(length);
            written += length as u32;
            progress.set_progress(written, total);
        }
        progress.set_phase(Phase::Verifying);
        slot.complete().map_err(|error| {
            if error.code() == sys::ESP_ERR_OTA_VALIDATE_FAILED {
                anyhow!("the image has no valid signature of this device's key")
            } else {
                anyhow!("cannot finish the image: {error}")
            }
        })
    }
}

/// Write, verify, and boot into the image that `open` returns; `what` is a
/// non-sensitive name for progress messages and persisted notes ("0.3.3",
/// "custom image").
///
/// Streaming pauses for the duration and resumes if the install fails; a
/// successful install reboots, which resumes it in the new image.
fn install_and_reboot(
    what: &str,
    open: impl FnOnce() -> Result<Image>,
    progress: &OtaProgress,
    store: Option<&Mutex<ConfigStore>>,
) -> Result<Phase, String> {
    progress.set_phase(Phase::Downloading);
    progress.set_message(&format!("installing {what}"));
    // Written before the download so a crash mid-install still leaves evidence;
    // overwritten by the final outcome below. The slot is the one that
    // `EspOta` writes.
    // SAFETY: a null start selects the slot after the running one.
    let slot =
        partition_label(unsafe { sys::esp_ota_get_next_update_partition(core::ptr::null()) });
    record_install(store, &InstallRecord::Started(slot.clone()));
    note_outcome(store, &format!("installing {what} (did not finish)"));
    if let Err(error) = open().and_then(|image| image.install(progress)) {
        let message = format!("install {what} failed: {error:#}");
        record_install(store, &InstallRecord::Failed);
        note_outcome(store, &message);
        progress.set_last_result(InstallResult::Failed);
        return Err(message);
    }

    let message = format!("installed {what}; rebooting");
    record_install(store, &InstallRecord::Written(slot));
    note_outcome(store, &message);
    progress.set_phase(Phase::Installed);
    progress.set_message(&message);
    log::info!("OTA {message}");
    // SAFETY: a null handle selects this running task.
    log::info!("OTA install stack minimum free: {} bytes", unsafe {
        sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut())
    });
    // Let the console's status poll (1.5 s interval) observe the final state
    // before the reboot; a shorter window can fall between two polls.
    esp_idf_svc::hal::delay::FreeRtos::delay_ms(3_000);
    esp_idf_svc::hal::reset::restart()
}

/// Persist where an install stands, so the boot after it reads its outcome.
/// Best-effort: diagnostics must never fail an update.
fn record_install(store: Option<&Mutex<ConfigStore>>, record: &InstallRecord) {
    let Some(store) = store else { return };
    match store.lock() {
        Ok(guard) => {
            if let Err(error) = guard.save_install_record(record) {
                log::warn!("could not persist the install record: {error:#}");
            }
        }
        Err(_) => log::warn!("could not persist the install record: store lock poisoned"),
    }
}

/// Persist the install outcome in words, tagged with the version that ran
/// the install, so `/api/status` can still explain it after the reboot.
/// Best-effort: diagnostics must never fail an update. A check carries no
/// store and notes nothing.
fn note_outcome(store: Option<&Mutex<ConfigStore>>, outcome: &str) {
    let Some(store) = store else { return };
    let note = format!("v{}: {outcome}", env!("CARGO_PKG_VERSION"));
    match store.lock() {
        Ok(guard) => {
            if let Err(error) = guard.save_last_ota(&note) {
                log::warn!("could not persist OTA outcome: {error:#}");
            }
        }
        Err(_) => log::warn!("could not persist OTA outcome: store lock poisoned"),
    }
}
