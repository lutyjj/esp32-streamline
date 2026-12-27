//! ESP-IDF thread configuration and cancellable task reservation.

use anyhow::{Context, Result};
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use streamline_core::task_start::PendingTask;

/// The least stack, in bytes, that the calling task has had free so far.
pub fn lowest_free_stack() -> u32 {
    // SAFETY: a null handle selects the calling task.
    unsafe { esp_idf_svc::sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) }
}

pub fn prepare(
    config: &ThreadSpawnConfiguration,
    task: impl FnOnce() + Send + 'static,
) -> Result<PendingTask> {
    let previous = ThreadSpawnConfiguration::get();
    config.set().context("cannot configure task")?;
    let pending = PendingTask::spawn(
        std::thread::Builder::new().stack_size(config.stack_size),
        task,
    )
    .context("cannot reserve task");
    previous
        .unwrap_or_default()
        .set()
        .context("cannot restore task configuration")?;
    pending
}
