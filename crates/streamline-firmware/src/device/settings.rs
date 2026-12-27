//! Where a configuration write lands: a durable generation, or memory until
//! commissioning.
//!
//! One owner decides, so every write behaves the same on an unprovisioned
//! device. See [`streamline_core::mode::ConfigWrite`] for the policy and
//! [`streamline_core::mode::Mode::require_commissioned`] for the operations that opt out
//! of staging.

use streamline_core::{
    board::BoardUpdate, config::RuntimeConfig, mode::ConfigWrite, mutation::MutationError,
    profiles::AudioProfileCatalog, recovery, state::StateError,
};

use super::Device;
use crate::coredump::{self, CoredumpState};

impl Device {
    /// Apply one change to a copy of the configuration and expose the result only
    /// after the change landed where this mode puts it.
    pub fn update_configuration<T>(
        &self,
        change: impl FnOnce(&mut RuntimeConfig) -> Result<T, MutationError>,
    ) -> Result<T, MutationError> {
        let mut next = self.lock_config().clone();
        let value = change(&mut next)?;
        match self.mode.config_write() {
            ConfigWrite::Persist => self.persist_configuration(next)?,
            ConfigWrite::Stage => {
                next.validate_staged(&self.board)?;
                *self.lock_config() = next;
            }
        }
        Ok(value)
    }

    /// Commit a configuration as a durable generation whatever the mode.
    ///
    /// Commissioning is the one write that must persist from setup mode: it
    /// supplies the SSID and admin key that every staged write is waiting for.
    pub fn persist_configuration(&self, config: RuntimeConfig) -> Result<(), MutationError> {
        self.validate_configuration(&config)?;
        let mut committed = self.lock_config().clone();
        recovery::commit_after_persist(&mut committed, config, |next| {
            self.lock_store()
                .save(next, &self.board)
                .map_err(|error| persistence(&error))
        })?;
        *self.lock_config() = committed;
        Ok(())
    }

    /// Check a configuration against the board before any side effect.
    pub fn validate_configuration(&self, config: &RuntimeConfig) -> Result<(), MutationError> {
        Ok(config.validate(&self.board)?)
    }

    /// Name the device in the consoles and on the home network at once.
    pub fn set_name(&self, name: &str) -> Result<(), MutationError> {
        self.update_configuration(|next| {
            name.clone_into(&mut next.device_name);
            Ok(())
        })?;
        if let Some(mdns) = &self.mdns
            && let Err(error) = mdns
                .lock()
                .expect("mDNS lock poisoned")
                .set_instance_name(name)
        {
            log::warn!("could not refresh mDNS instance name: {error:#}");
        }
        Ok(())
    }

    /// Select the board of the next boot. Its record commits in every mode,
    /// because the next boot resolves its descriptor from it. The configuration
    /// rides along only where one is already durable.
    pub fn select_board(&self, update: &BoardUpdate) -> Result<(), MutationError> {
        let board = update.board();
        let next = self.lock_config().clone().with_board_compatible_with(board);
        let persisted = match self.mode.config_write() {
            ConfigWrite::Persist => {
                next.validate(board)?;
                Some(&next)
            }
            ConfigWrite::Stage => None,
        };
        self.lock_store()
            .save_board_state(board, update.is_custom(), persisted)
            .map_err(|error| persistence(&error))?;
        *self.lock_config() = next;
        *self.lock_audio_profiles() = AudioProfileCatalog::empty(board);
        Ok(())
    }

    /// The profile catalog is its own durable record, bound to the board rather
    /// than to commissioning, so it persists in every mode.
    pub fn save_audio_profiles(&self, catalog: AudioProfileCatalog) -> Result<(), MutationError> {
        self.validate_audio_profiles(&catalog)?;
        self.lock_store()
            .save_audio_profiles(&catalog, &self.board)
            .map_err(|error| persistence(&error))?;
        *self.lock_audio_profiles() = catalog;
        Ok(())
    }

    /// Write a cross-record profile activation before exposing either its audio
    /// values or its active profile id in memory. A staged configuration has no
    /// durable record to share a generation with, so only the catalog commits.
    pub(super) fn save_configuration_and_profiles(
        &self,
        config: RuntimeConfig,
        catalog: AudioProfileCatalog,
    ) -> Result<(), MutationError> {
        self.validate_audio_profiles(&catalog)?;
        match self.mode.config_write() {
            ConfigWrite::Persist => {
                self.validate_configuration(&config)?;
                self.lock_store()
                    .save_configuration_and_profiles(&config, &catalog, &self.board)
                    .map_err(|error| persistence(&error))?;
            }
            ConfigWrite::Stage => {
                config.validate_staged(&self.board)?;
                self.lock_store()
                    .save_audio_profiles(&catalog, &self.board)
                    .map_err(|error| persistence(&error))?;
            }
        }
        *self.lock_config() = config;
        *self.lock_audio_profiles() = catalog;
        Ok(())
    }

    /// A catalog from a request is checked, and its refusal named, before it gets
    /// here. This check guards the stored one, which no request field holds.
    fn validate_audio_profiles(&self, catalog: &AudioProfileCatalog) -> Result<(), MutationError> {
        catalog
            .validate(&self.board)
            .map_err(|error| MutationError::InvalidInput(error.to_string()))
    }

    /// Erase the stored crash dump, then the configuration and diagnostics. A dump
    /// copies task memory, which can hold the credentials reset erases, and setup
    /// mode serves it without a key.
    pub fn erase_settings(&self) -> Result<(), MutationError> {
        if coredump::state() != CoredumpState::Unavailable {
            coredump::erase().map_err(|error| persistence(&error))?;
        }
        self.lock_store()
            .clear()
            .map_err(|error| persistence(&error))
    }
}

fn persistence(error: &anyhow::Error) -> MutationError {
    if matches!(
        error.downcast_ref::<StateError<anyhow::Error>>(),
        Some(StateError::OversizedState)
    ) {
        return MutationError::InvalidInput(error.to_string());
    }
    MutationError::Persistence(format!("{error:#}"))
}
