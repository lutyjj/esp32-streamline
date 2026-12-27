//! When a device updates its firmware, and to what: the schedule of automatic
//! updates, the comparison of versions, and the address of a custom image.

use std::time::Duration;

pub mod outcome;
pub mod progress;

use crate::{config::AutoUpdateSchedule, mutation::MutationError};

/// Let boot, Wi-Fi, SNTP, and the console settle before background maintenance.
pub const AUTO_UPDATE_INITIAL_DELAY: Duration = Duration::from_secs(10 * 60);
/// Monotonic schedule for automatic release installs.
///
/// The clock stays outside this unit so host tests use plain durations and the
/// ESP-IDF main loop supplies its own monotonic elapsed time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AutoUpdateTimer {
    last_attempt: Option<Duration>,
    retry_at: Option<Duration>,
}

impl AutoUpdateTimer {
    /// Reserve a due attempt. A due update waits for the audio source to become
    /// idle, keeping automatic maintenance out of active listening sessions.
    pub fn take_due(
        &mut self,
        now: Duration,
        schedule: AutoUpdateSchedule,
        audio_idle: bool,
    ) -> bool {
        let Some(interval) = schedule.interval() else {
            return false;
        };
        let scheduled = self
            .last_attempt
            .map(|last| last.saturating_add(interval))
            .unwrap_or(AUTO_UPDATE_INITIAL_DELAY);
        let due_at = self.retry_at.unwrap_or(scheduled);
        if !audio_idle || now < due_at {
            return false;
        }
        self.last_attempt = Some(now);
        self.retry_at = None;
        true
    }

    pub fn start_failed(&mut self, now: Duration) {
        self.retry_at = Some(now.saturating_add(Duration::from_secs(60)));
    }
}

/// Whether `candidate` is a strictly newer semantic version than `current`.
///
/// Non-numeric versions (e.g. a local `dev` build) never compare as older, so a
/// developer build always treats any published release as an available update.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(current), Some(candidate)) => candidate > current,
        // An unparseable current version means an unversioned build: offer the update.
        (None, Some(_)) => true,
        _ => false,
    }
}

fn parse_semver(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// The address of the custom image that an update request asks for, or `None`
/// for the newest release. Browsers submit empty inputs, so blank means absent.
pub fn custom_image_url(url: Option<&str>) -> Result<Option<&str>, MutationError> {
    let Some(url) = url.map(str::trim).filter(|url| !url.is_empty()) else {
        return Ok(None);
    };
    validate_custom_image_url(url).map_err(|message| MutationError::InvalidField {
        field: crate::mutation::field::URL,
        message,
    })?;
    Ok(Some(url))
}

/// Validate the URL shape without normalizing or dropping its signed query.
fn validate_custom_image_url(url: &str) -> Result<(), String> {
    let authority_and_path = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or_else(|| "url must start with http:// or https://".to_owned())?;
    if url
        .bytes()
        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return Err("url must not contain whitespace or control characters".to_owned());
    }
    if url.contains('#') {
        return Err("url fragments are not supported".to_owned());
    }
    let authority = authority_and_path
        .split_once(['/', '?'])
        .map_or(authority_and_path, |(authority, _)| authority);
    if authority.is_empty() {
        return Err("url must include a host".to_owned());
    }
    if authority.contains('@') {
        return Err("url userinfo is not supported".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{custom_image_url, is_newer, AutoUpdateTimer, AUTO_UPDATE_INITIAL_DELAY};
    use crate::config::AutoUpdateSchedule;
    use std::time::Duration;

    #[test]
    fn compares_released_versions() {
        assert!(is_newer("0.2.1", "0.2.2"));
        assert!(is_newer("0.2.1", "0.3.0"));
        assert!(is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("0.2.2", "0.2.2"));
        assert!(!is_newer("0.2.2", "0.2.1"));
    }

    #[test]
    fn an_unversioned_build_always_sees_an_update() {
        assert!(is_newer("dev", "0.2.2"));
    }

    #[test]
    fn an_absent_or_blank_url_selects_the_newest_release() {
        assert_eq!(custom_image_url(None), Ok(None));
        assert_eq!(custom_image_url(Some("  ")), Ok(None));
    }

    #[test]
    fn a_custom_url_keeps_its_signed_query() {
        let url = "https://bench.local/a.bin?token=signed&part=1";
        assert_eq!(custom_image_url(Some(&format!(" {url} "))), Ok(Some(url)));
    }

    #[test]
    fn custom_urls_reject_other_schemes_and_ambiguous_or_disclosive_components() {
        for url in [
            "ftp://bench.local/a.bin",
            "file:///a.bin",
            "bench.local/a.bin",
            "http:///a.bin",
            "http://user:secret@bench.local/a.bin",
            "https://bench.local/a.bin#private-fragment",
            "https://bench.local/a bin",
        ] {
            let error = custom_image_url(Some(url)).expect_err("unsafe URL shape is rejected");
            assert_eq!(error.field(), Some("url"));
            assert!(!error.message().contains("secret"));
            assert!(!error.message().contains("private-fragment"));
        }
    }

    #[test]
    fn automatic_updates_wait_for_boot_and_repeat_daily() {
        let mut timer = AutoUpdateTimer::default();

        assert!(!timer.take_due(
            AUTO_UPDATE_INITIAL_DELAY - Duration::from_secs(1),
            AutoUpdateSchedule::Daily,
            true
        ));
        assert!(timer.take_due(AUTO_UPDATE_INITIAL_DELAY, AutoUpdateSchedule::Daily, true));
        assert!(!timer.take_due(
            AUTO_UPDATE_INITIAL_DELAY + Duration::from_secs(24 * 60 * 60 - 1),
            AutoUpdateSchedule::Daily,
            true
        ));
        assert!(timer.take_due(
            AUTO_UPDATE_INITIAL_DELAY + Duration::from_secs(24 * 60 * 60),
            AutoUpdateSchedule::Daily,
            true
        ));
    }

    #[test]
    fn failed_automatic_start_retries_after_one_minute_when_enabled_and_idle() {
        let mut timer = AutoUpdateTimer::default();
        let now = AUTO_UPDATE_INITIAL_DELAY;
        assert!(timer.take_due(now, AutoUpdateSchedule::Daily, true));
        timer.start_failed(now);
        assert!(!timer.take_due(
            now + Duration::from_secs(59),
            AutoUpdateSchedule::Daily,
            true
        ));
        let retry = now + Duration::from_secs(60);
        assert!(!timer.take_due(retry, AutoUpdateSchedule::Disabled, true));
        assert!(!timer.take_due(retry, AutoUpdateSchedule::Daily, false));
        assert!(timer.take_due(retry, AutoUpdateSchedule::Daily, true));
        assert!(!timer.take_due(
            retry + Duration::from_secs(60),
            AutoUpdateSchedule::Daily,
            true
        ));
    }

    #[test]
    fn due_maintenance_waits_for_idle_audio() {
        let mut timer = AutoUpdateTimer::default();
        let overdue = AUTO_UPDATE_INITIAL_DELAY + Duration::from_secs(30);

        assert!(!timer.take_due(overdue, AutoUpdateSchedule::Daily, false));
        assert!(timer.take_due(overdue, AutoUpdateSchedule::Daily, true));
    }

    #[test]
    fn disabled_maintenance_does_not_consume_an_overdue_attempt() {
        let mut timer = AutoUpdateTimer::default();
        let overdue = AUTO_UPDATE_INITIAL_DELAY + Duration::from_secs(30);

        assert!(!timer.take_due(overdue, AutoUpdateSchedule::Disabled, true));
        assert!(timer.take_due(overdue, AutoUpdateSchedule::Weekly, true));
    }
}
