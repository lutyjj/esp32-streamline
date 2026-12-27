//! Bounded, failure-atomic configuration snapshots with committed fallback.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{
    board::{self, Board, BoardLoadError, BoardSelection},
    config::RuntimeConfig,
    profiles::AudioProfileCatalog,
};

/// Two snapshots, the marker and Wi-Fi state fit the 24 KB NVS partition with spare pages.
pub const MAX_STATE_BYTES: usize = 3_840;
/// Room that a snapshot without a configuration keeps free for one with the
/// longest network values and an assignment for each LED and button, so that
/// setup can finish on the board it accepted.
const CONFIG_RESERVE_BYTES: usize = 1_344;
pub const MAX_MARKER_BYTES: usize = 256;
const COMMIT_KEY: &str = "state_commit";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersistentState {
    pub config: Option<RuntimeConfig>,
    pub board_id: Option<String>,
    pub board_descriptor: Option<String>,
    pub profiles: Option<AudioProfileCatalog>,
}

impl PersistentState {
    pub fn empty() -> Self {
        Self {
            config: None,
            board_id: None,
            board_descriptor: None,
            profiles: None,
        }
    }

    /// Checks the state against the board that it selects. What that board
    /// cannot run is left out, and a device without a configuration opens
    /// setup.
    pub fn resolve(self, catalog: &[Board]) -> Result<ResolvedState, BoardLoadError> {
        let selection = board::select(
            catalog,
            self.board_id.as_deref(),
            self.board_descriptor.as_deref(),
        )?;
        let (board, config) = match selection {
            BoardSelection::BuiltIn(board) | BoardSelection::Custom(board) => (board, self.config),
            BoardSelection::Unknown { fallback, reason } => {
                log::warn!("{reason}; opening setup with '{}'", fallback.id);
                (fallback, None)
            }
        };
        let config = config.filter(|config| {
            config
                .validate(&board)
                .inspect_err(|error| {
                    log::warn!(
                        "stored configuration is invalid for board '{}': {error:?}",
                        board.id
                    );
                })
                .is_ok()
        });
        let profiles = self
            .profiles
            .filter(|profiles| {
                profiles
                    .validate(&board)
                    .inspect_err(|error| {
                        log::warn!("ignoring invalid audio profile catalog: {error:?}");
                    })
                    .is_ok()
            })
            .unwrap_or_else(|| AudioProfileCatalog::empty(&board));
        Ok(ResolvedState {
            board,
            config,
            profiles,
        })
    }
}

/// What a boot runs on.
#[derive(Debug)]
pub struct ResolvedState {
    pub board: Board,
    /// `None` opens setup.
    pub config: Option<RuntimeConfig>,
    pub profiles: AudioProfileCatalog,
}

/// Each successful set or remove is durable and atomic, including replacement
/// of a key. Removing an absent key succeeds.
pub trait GenerationStorage {
    type Error;

    fn get(&self, key: &str) -> Result<Option<String>, Self::Error>;
    fn set(&self, key: &str, value: &str) -> Result<(), Self::Error>;
    fn remove(&self, key: &str) -> Result<(), Self::Error>;
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum StateError<E> {
    #[error("configuration storage failed: {0}")]
    Storage(E),
    #[error("invalid configuration snapshot")]
    InvalidRecord,
    #[error("the settings, the board and the audio profiles do not fit the storage together")]
    OversizedState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
enum Slot {
    A,
    B,
}

impl Slot {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::A => "state_a",
            Self::B => "state_b",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    slot: Slot,
    sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Commit {
    active: Snapshot,
    previous: Option<Snapshot>,
}

pub struct StateStore<S> {
    storage: S,
}

impl<S> StateStore<S> {
    pub const fn new(storage: S) -> Self {
        Self { storage }
    }

    pub fn into_inner(self) -> S {
        self.storage
    }
}

impl<S: GenerationStorage> StateStore<S> {
    pub fn load(&self) -> Result<Option<PersistentState>, StateError<S::Error>> {
        Ok(self.committed()?.map(|(_, state)| state))
    }

    pub fn save(&self, state: &PersistentState) -> Result<(), StateError<S::Error>> {
        let encoded = serde_json::to_string(state).map_err(|_| StateError::InvalidRecord)?;
        let reserve = if state.config.is_some() {
            0
        } else {
            CONFIG_RESERVE_BYTES
        };
        if encoded.len() + reserve > MAX_STATE_BYTES {
            return Err(StateError::OversizedState);
        }
        let current = self.committed()?;
        let slot = current
            .as_ref()
            .map_or(Slot::A, |(snapshot, _)| snapshot.slot.other());
        let commit = Commit {
            active: Snapshot {
                slot,
                sha256: checksum(&encoded),
            },
            // Reset must never restore the credentials it deliberately removed.
            previous: current
                .filter(|(_, previous)| state.config.is_some() && previous.config.is_some())
                .map(|(snapshot, _)| snapshot),
        };
        let marker = serde_json::to_string(&commit).map_err(|_| StateError::InvalidRecord)?;
        self.storage
            .set(slot.key(), &encoded)
            .map_err(StateError::Storage)?;
        self.storage
            .set(COMMIT_KEY, &marker)
            .map_err(StateError::Storage)
    }

    /// Commit the empty generation and erase the other snapshot, so a reset
    /// keeps no credential. The erase precedes the marker: an interrupted reset
    /// leaves the previous generation or no configuration, and no uncommitted
    /// snapshot keeps credentials.
    pub fn clear(&self) -> Result<(), StateError<S::Error>> {
        let encoded = serde_json::to_string(&PersistentState::empty())
            .map_err(|_| StateError::InvalidRecord)?;
        let slot = self
            .committed()?
            .map_or(Slot::A, |(snapshot, _)| snapshot.slot.other());
        let marker = serde_json::to_string(&Commit {
            active: Snapshot {
                slot,
                sha256: checksum(&encoded),
            },
            previous: None,
        })
        .map_err(|_| StateError::InvalidRecord)?;
        self.storage
            .set(slot.key(), &encoded)
            .map_err(StateError::Storage)?;
        self.storage
            .remove(slot.other().key())
            .map_err(StateError::Storage)?;
        self.storage
            .set(COMMIT_KEY, &marker)
            .map_err(StateError::Storage)
    }

    fn committed(&self) -> Result<Option<(Snapshot, PersistentState)>, StateError<S::Error>> {
        let Some(marker) = self.storage.get(COMMIT_KEY).map_err(StateError::Storage)? else {
            return Ok(None);
        };
        if marker.len() > MAX_MARKER_BYTES {
            return Ok(None);
        }
        let Ok(commit) = serde_json::from_str::<Commit>(&marker) else {
            return Ok(None);
        };
        for snapshot in std::iter::once(commit.active).chain(commit.previous) {
            let Some(value) = self
                .storage
                .get(snapshot.slot.key())
                .map_err(StateError::Storage)?
            else {
                continue;
            };
            if value.len() > MAX_STATE_BYTES || checksum(&value) != snapshot.sha256 {
                continue;
            }
            if let Ok(state) = serde_json::from_str(&value) {
                return Ok(Some((snapshot, state)));
            }
        }
        Ok(None)
    }
}

fn checksum(value: &str) -> String {
    hex::encode(Sha256::digest(value))
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::BTreeMap};

    use super::*;
    use crate::{
        board,
        config::{AudioSettings, AutoUpdateSchedule},
        profiles::{AUDIO_PROFILE_SCHEMA_VERSION, AudioProfile},
        transport::TransportMode,
        transport::TransportSettings,
    };

    #[derive(Default)]
    struct FakeStorage {
        values: RefCell<BTreeMap<String, String>>,
        fail_after: RefCell<Option<usize>>,
        writes: RefCell<usize>,
    }

    impl FakeStorage {
        fn interrupted_after(writes: usize) -> Self {
            Self {
                fail_after: RefCell::new(Some(writes)),
                ..Self::default()
            }
        }

        fn from_values(values: BTreeMap<String, String>, fail_after: usize) -> Self {
            Self {
                values: RefCell::new(values),
                fail_after: RefCell::new(Some(fail_after)),
                writes: RefCell::new(0),
            }
        }

        fn values(&self) -> BTreeMap<String, String> {
            self.values.borrow().clone()
        }
    }

    impl FakeStorage {
        fn write(&self) -> Result<(), &'static str> {
            let mut writes = self.writes.borrow_mut();
            *writes += 1;
            if self
                .fail_after
                .borrow()
                .is_some_and(|boundary| *writes == boundary)
            {
                return Err("interrupted");
            }
            Ok(())
        }
    }

    impl GenerationStorage for FakeStorage {
        type Error = &'static str;

        fn get(&self, key: &str) -> Result<Option<String>, Self::Error> {
            Ok(self.values.borrow().get(key).cloned())
        }

        fn set(&self, key: &str, value: &str) -> Result<(), Self::Error> {
            self.write()?;
            self.values
                .borrow_mut()
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }

        fn remove(&self, key: &str) -> Result<(), Self::Error> {
            self.write()?;
            self.values.borrow_mut().remove(key);
            Ok(())
        }
    }

    fn state(name: &str) -> PersistentState {
        let board = board::builtin_catalog().expect("catalog").remove(0);
        PersistentState {
            config: Some(RuntimeConfig {
                ssid: name.to_owned(),
                password: format!("{name}-password"),
                target_host: "bridge.local".to_owned(),
                target_port: 39_000,
                transport: TransportSettings::default(),
                admin_key: crate::config::TEST_ADMIN_KEY.to_owned(),
                device_name: name.to_owned(),
                auto_update_schedule: AutoUpdateSchedule::Daily,
                audio: AudioSettings {
                    input_line: 2,
                    input_gain: 10,
                    adc_attenuation_db: 3,
                },
                analog_passthrough_enabled: true,
                led_roles: std::collections::BTreeMap::from([(
                    "status".to_owned(),
                    crate::led::LedRole::On,
                )]),
                button_actions: std::collections::BTreeMap::from([(
                    "key1".to_owned(),
                    crate::button::ButtonAction::FactoryReset,
                )]),
            }),
            board_id: Some(board.id.clone()),
            board_descriptor: None,
            profiles: Some(AudioProfileCatalog {
                schema_version: AUDIO_PROFILE_SCHEMA_VERSION,
                board_id: board.id,
                active_profile_id: Some("turntable".to_owned()),
                profiles: vec![AudioProfile {
                    id: "turntable".to_owned(),
                    name: "Turntable".to_owned(),
                    audio: AudioSettings {
                        input_line: 1,
                        input_gain: 20,
                        adc_attenuation_db: 6,
                    },
                }],
            }),
        }
    }

    #[test]
    fn switches_complete_generations() {
        let storage = FakeStorage::default();
        let store = StateStore::new(storage);
        let first = state("first");
        let second = state("second");

        store.save(&first).expect("first state saves");
        assert_eq!(store.load(), Ok(Some(first)));
        store.save(&second).expect("second state saves");
        assert_eq!(store.load(), Ok(Some(second)));
    }

    #[test]
    fn interruption_at_every_write_boundary_keeps_the_previous_generation() {
        let initial_storage = FakeStorage::default();
        let initial_store = StateStore::new(initial_storage);
        let before = state("before");
        initial_store.save(&before).expect("initial save");
        let values = initial_store.into_inner().values();
        let after = state("after");

        for boundary in 1..=2 {
            let storage = FakeStorage::from_values(values.clone(), boundary);
            let store = StateStore::new(storage);
            assert_eq!(store.save(&after), Err(StateError::Storage("interrupted")));
            assert_eq!(
                store.load(),
                Ok(Some(before.clone())),
                "boundary {boundary}"
            );
        }
    }

    #[test]
    fn every_transport_key_transition_is_failure_atomic_at_every_write_boundary() {
        let cleartext = state("transport-device");
        let mut staged = cleartext.clone();
        staged
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .stage()
            .expect("stage first key");
        let mut verified = staged.clone();
        verified
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .mark_pending_verified()
            .expect("verify first key");
        let mut activated = verified.clone();
        let active_transport = &mut activated.config.as_mut().expect("config").transport;
        active_transport
            .keys
            .activate()
            .expect("activate first key");
        active_transport.mode = TransportMode::TlsPsk;

        let mut rotation_staged = activated.clone();
        rotation_staged
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .stage()
            .expect("stage rotation key");
        let mut rotation_verified = rotation_staged.clone();
        rotation_verified
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .mark_pending_verified()
            .expect("verify rotation key");
        let mut rotated = rotation_verified.clone();
        rotated
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .activate()
            .expect("activate rotation key");
        let mut recovered = rotation_staged.clone();
        recovered.config.as_mut().expect("config").transport.mode = TransportMode::Cleartext;
        recovered
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .recover()
            .expect("recover key");

        let mut discarded = rotation_staged.clone();
        discarded
            .config
            .as_mut()
            .expect("config")
            .transport
            .keys
            .discard_pending()
            .expect("discard pending key");
        assert_eq!(discarded, activated);

        let transitions = [
            ("stage", &cleartext, &staged),
            ("verify", &staged, &verified),
            ("activate", &verified, &activated),
            ("rotation stage", &activated, &rotation_staged),
            ("rotation verify", &rotation_staged, &rotation_verified),
            ("rotation activate", &rotation_verified, &rotated),
            ("discard", &rotation_staged, &discarded),
            ("recovery", &rotation_staged, &recovered),
        ];

        for (transition, before, after) in transitions {
            let initial_store = StateStore::new(FakeStorage::default());
            initial_store.save(before).expect("save starting state");
            let values = initial_store.into_inner().values();

            for boundary in 1..=2 {
                let store = StateStore::new(FakeStorage::from_values(values.clone(), boundary));
                assert_eq!(store.save(after), Err(StateError::Storage("interrupted")));
                assert_eq!(
                    store.load(),
                    Ok(Some(before.clone())),
                    "{transition} at boundary {boundary}"
                );
            }
        }
    }

    #[test]
    fn first_generation_stays_unconfigured_until_its_marker_commits() {
        let next = state("first");
        for boundary in 1..=2 {
            let store = StateStore::new(FakeStorage::interrupted_after(boundary));
            assert_eq!(store.save(&next), Err(StateError::Storage("interrupted")));
            assert_eq!(store.load(), Ok(None), "boundary {boundary}");
        }
    }

    fn holds_credentials(storage: &FakeStorage) -> bool {
        storage
            .values()
            .values()
            .any(|value| value.contains("-password"))
    }

    #[test]
    fn reset_leaves_no_snapshot_holding_credentials() {
        let store = StateStore::new(FakeStorage::default());
        store.save(&state("older")).unwrap();
        store.save(&state("newer")).unwrap();
        store.clear().unwrap();

        assert_eq!(
            store
                .storage
                .values()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["state_a", COMMIT_KEY]
        );
        assert!(!holds_credentials(&store.storage));
        assert_eq!(store.load(), Ok(Some(PersistentState::empty())));
    }

    #[test]
    fn an_interrupted_reset_keeps_the_configuration_or_no_credentials() {
        let store = StateStore::new(FakeStorage::default());
        store.save(&state("older")).unwrap();
        store.save(&state("newer")).unwrap();
        let values = store.into_inner().values();

        for boundary in 1..=3 {
            let store = StateStore::new(FakeStorage::from_values(values.clone(), boundary));
            assert_eq!(store.clear(), Err(StateError::Storage("interrupted")));
            match store.load() {
                Ok(Some(kept)) => assert_eq!(kept, state("newer"), "boundary {boundary}"),
                Ok(None) => assert!(!holds_credentials(&store.storage), "boundary {boundary}"),
                Err(error) => panic!("boundary {boundary}: {error:?}"),
            }
            store.clear().unwrap();
            assert!(
                !holds_credentials(&store.storage),
                "retry after boundary {boundary}"
            );
        }
    }

    #[test]
    fn corrupt_active_falls_back_and_next_save_preserves_that_fallback() {
        let store = StateStore::new(FakeStorage::default());
        let before = state("before");
        store.save(&before).unwrap();
        store.save(&state("after")).unwrap();
        store
            .storage
            .values
            .borrow_mut()
            .insert("state_b".into(), "{}".into());
        assert_eq!(store.load(), Ok(Some(before.clone())));
        let values = store.into_inner().values();
        for boundary in 1..=2 {
            let store = StateStore::new(FakeStorage::from_values(values.clone(), boundary));
            assert!(store.save(&state("retry")).is_err());
            assert_eq!(store.load(), Ok(Some(before.clone())));
        }
    }

    #[test]
    fn an_uncommitted_snapshot_cannot_become_fallback() {
        let store = StateStore::new(FakeStorage::default());
        store.save(&state("first")).unwrap();
        store.save(&state("second")).unwrap();
        let store = StateStore::new(FakeStorage::from_values(store.into_inner().values(), 2));
        assert!(store.save(&state("uncommitted")).is_err());
        store
            .storage
            .values
            .borrow_mut()
            .insert("state_b".into(), "{}".into());
        assert_eq!(store.load(), Ok(None));
    }

    #[test]
    fn commissioning_does_not_retain_an_unauthenticated_fallback() {
        let store = StateStore::new(FakeStorage::default());
        store.save(&PersistentState::empty()).unwrap();
        store.save(&state("configured")).unwrap();
        store
            .storage
            .values
            .borrow_mut()
            .insert("state_b".into(), "{}".into());
        assert_eq!(store.load(), Ok(None));
    }

    #[test]
    fn corrupt_reset_does_not_resurrect_credentials() {
        let store = StateStore::new(FakeStorage::default());
        store.save(&state("configured")).unwrap();
        store.clear().unwrap();
        store
            .storage
            .values
            .borrow_mut()
            .insert("state_b".into(), "{}".into());
        assert_eq!(store.load(), Ok(None));
    }

    #[test]
    fn a_boot_runs_on_what_the_selected_board_can_use() {
        let catalog = board::builtin_catalog().expect("catalog");
        let stored = state("configured");

        let resolved = stored.clone().resolve(&catalog).expect("resolved");

        assert_eq!(Some(resolved.board.id), stored.board_id);
        assert_eq!(resolved.config, stored.config);
        assert_eq!(Some(resolved.profiles), stored.profiles);
    }

    #[test]
    fn a_boot_without_its_board_opens_setup_on_the_default_board() {
        let catalog = board::builtin_catalog().expect("catalog");
        let mut stored = state("configured");
        stored.board_id = Some("retired-board".to_owned());

        let resolved = stored.resolve(&catalog).expect("resolved");

        assert_eq!(resolved.board.id, board::DEFAULT_BOARD_ID);
        assert_eq!(resolved.config, None);
    }

    #[test]
    fn a_boot_leaves_out_what_the_board_cannot_run() {
        let catalog = board::builtin_catalog().expect("catalog");
        let mut stored = state("configured");
        stored.config.as_mut().unwrap().audio.input_line = 99;
        stored.profiles.as_mut().unwrap().profiles[0]
            .audio
            .input_line = 99;

        let resolved = stored.resolve(&catalog).expect("resolved");

        assert_eq!(resolved.config, None);
        assert_eq!(
            resolved.profiles,
            AudioProfileCatalog::empty(&resolved.board)
        );
    }

    #[test]
    fn whole_snapshot_limit_is_checked_before_any_write() {
        let store = StateStore::new(FakeStorage::default());
        let mut candidate = state("boundary");
        candidate.board_descriptor = Some(String::new());
        let overhead = serde_json::to_string(&candidate).unwrap().len();
        candidate.board_descriptor = Some("x".repeat(MAX_STATE_BYTES - overhead));
        store.save(&candidate).unwrap();
        assert_eq!(store.load(), Ok(Some(candidate.clone())));
        let before = store.storage.values();
        candidate.board_descriptor.as_mut().unwrap().push('x');
        assert_eq!(store.save(&candidate), Err(StateError::OversizedState));
        assert_eq!(store.storage.values(), before);
    }

    #[test]
    fn a_board_accepted_before_setup_leaves_room_for_the_configuration() {
        let store = StateStore::new(FakeStorage::default());
        let mut config = state("setup").config.unwrap();
        config.ssid = "s".repeat(crate::config::MAX_SSID_BYTES);
        config.password = "a".repeat(64);
        config.target_host = "h".repeat(253);
        config.device_name = "ü".repeat(crate::config::MAX_DEVICE_NAME_CHARS);
        config.led_roles = (0..board::MAX_LEDS)
            .map(|n| (format!("status-led-{n}"), crate::led::LedRole::Status))
            .collect();
        config.button_actions = (0..board::MAX_BUTTONS)
            .map(|n| {
                (
                    format!("side-button-{n}"),
                    crate::button::ButtonAction::AttenuationDown,
                )
            })
            .collect();
        let mut candidate = state("setup");
        candidate.config = None;
        candidate.board_descriptor = Some(String::new());
        let overhead = serde_json::to_string(&candidate).unwrap().len();
        let room = MAX_STATE_BYTES - CONFIG_RESERVE_BYTES - overhead;

        candidate.board_descriptor = Some("x".repeat(room + 1));
        assert_eq!(store.save(&candidate), Err(StateError::OversizedState));
        candidate.board_descriptor = Some("x".repeat(room));
        assert_eq!(store.save(&candidate), Ok(()));

        candidate.config = Some(config);
        assert_eq!(store.save(&candidate), Ok(()));
    }
}
