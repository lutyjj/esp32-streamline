//! The per-device setup network credential.
//!
//! The setup access point runs WPA2 with a password generated on the device
//! and kept in NVS, so joining it proves possession of the board or its
//! label — the trust anchor commissioning needs. This module owns the
//! password's shape; its storage in NVS stays in an adapter.

use rand::{RngExt, rand_core::UnwrapErr, rngs::SysRng};

/// Password characters: lowercase letters and digits minus the confusable
/// `l`, `o`, `0`, and `1`, so a label or serial readout types unambiguously.
const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
const GROUPS: usize = 4;
const GROUP_LEN: usize = 4;

/// The setup network's SSID and WPA2 password, as the API reports them and
/// the access point serves them.
#[derive(Clone)]
pub struct SetupNetwork {
    pub ssid: String,
    pub password: String,
}

/// Mint a password: four dash-separated groups of four symbols, 80 random bits
/// in a shape a phone keyboard and a case label handle.
pub fn generate_password() -> String {
    let mut random = UnwrapErr(SysRng);
    let mut group = || -> String {
        (0..GROUP_LEN)
            .map(|_| char::from(ALPHABET[random.random_range(0..ALPHABET.len())]))
            .collect()
    };
    [(); GROUPS].map(|()| group()).join("-")
}

/// Whether a stored value has the generated shape. A corrupt or foreign
/// value fails, and the boot path mints a fresh password instead of starting
/// an access point with an untrusted secret.
pub fn is_valid_password(candidate: &str) -> bool {
    let groups: Vec<&str> = candidate.split('-').collect();
    groups.len() == GROUPS
        && groups.iter().all(|group| {
            group.len() == GROUP_LEN && group.bytes().all(|byte| ALPHABET.contains(&byte))
        })
}

#[cfg(test)]
mod tests {
    use super::{generate_password, is_valid_password};

    #[test]
    fn a_new_password_is_valid_and_differs_from_the_last() {
        let password = generate_password();
        assert!(is_valid_password(&password), "{password}");
        assert_ne!(password, generate_password());
        // WPA2-Personal passphrases must be 8..=63 characters.
        assert!((8..=63).contains(&password.len()));
    }

    #[test]
    fn foreign_or_corrupt_values_fail_validation() {
        for candidate in [
            "",
            "abcd-efgh-ijkm",         // too few groups
            "abcd-efgh-ijkm-npq",     // short group
            "abcd-efgh-ijkm-npq1",    // confusable digit
            "ABCD-EFGH-IJKM-NPQR",    // uppercase
            "abcd efgh ijkm npqr",    // wrong separator
            "abcd-efgh-ijkm-npqr-st", // too many groups
        ] {
            assert!(!is_valid_password(candidate), "{candidate}");
        }
    }
}
