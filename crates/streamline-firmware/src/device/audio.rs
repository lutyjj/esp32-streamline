//! Changes to the audio path of the running device: the codec takes them while it
//! runs, and their record follows.

use streamline_core::{
    analog_passthrough::{AnalogPassthroughRoute, AnalogPassthroughState},
    config::{AudioSettings, RuntimeConfig},
    mode::ConfigWrite,
    mutation::MutationError,
    profiles::AudioProfileCatalog,
};

use super::Device;

impl Device {
    /// Apply settings of no profile.
    pub fn apply_custom_audio(&self, audio: AudioSettings) -> Result<(), MutationError> {
        let audio = audio.validate(&self.board)?;
        let mut catalog = self.lock_audio_profiles().clone();
        catalog.active_profile_id = None;
        self.apply_audio(audio, catalog)
    }

    /// Apply `audio` and save it with the catalog that names its profile. While a
    /// codec runs, it takes the settings at once and play detection follows the
    /// change. Without one, a boot applies them.
    pub fn apply_audio(
        &self,
        audio: AudioSettings,
        catalog: AudioProfileCatalog,
    ) -> Result<(), MutationError> {
        let config = RuntimeConfig {
            audio,
            ..self.lock_config().clone()
        };
        let Some(codec) = &self.codec else {
            return self.save_configuration_and_profiles(config, catalog);
        };
        let mut codec = codec.lock().expect("codec lock poisoned");
        let result = codec.change_audio(audio, || {
            self.save_configuration_and_profiles(config, catalog)
        });
        if let Some(stream) = &self.stream {
            stream.set_input(codec.input());
        }
        let Err(error) = result else {
            return Ok(());
        };
        let mut passthrough = self.lock_analog_passthrough();
        if passthrough.active && !codec.passthrough_active() {
            passthrough.record_fault(error.cause.to_string());
        }
        let Some(rollback) = error.rollback_error else {
            return Err(error.cause);
        };
        if let Some(stream) = &self.stream {
            stream.set_streaming_enabled(false);
        }
        Err(MutationError::Internal(format!(
            "{}; {rollback}",
            error.cause
        )))
    }

    /// Turn the board's local analog output on or off.
    pub fn set_analog_passthrough(&self, enabled: bool) -> Result<(), MutationError> {
        let capability = self.board.analog_passthrough.as_ref();
        if enabled && capability.is_none() {
            return Err(MutationError::Unavailable(
                "local analog output is not supported by this board".to_owned(),
            ));
        }
        let input_line = self.update_configuration(|next| {
            next.analog_passthrough_enabled = enabled;
            Ok(next.audio.input_line)
        })?;
        // Setup mode runs no codec; the staged route starts with the first boot
        // after commissioning.
        if self.mode.config_write() == ConfigWrite::Stage {
            return Ok(());
        }

        let mut codec = self
            .codec
            .as_ref()
            .map(|codec| codec.lock().expect("codec lock poisoned"));
        let mut passthrough = self.lock_analog_passthrough();
        let Some(codec) = &mut codec else {
            if enabled {
                passthrough.record_fault("audio codec is unavailable");
                return Err(MutationError::Unavailable(
                    "audio codec is unavailable".to_owned(),
                ));
            }
            *passthrough = AnalogPassthroughState::default();
            return Ok(());
        };
        let route = capability.map(|capability| AnalogPassthroughRoute {
            input_line,
            output_line: capability.output_line,
        });
        passthrough
            .reconcile(enabled, route, &mut **codec)
            .map_err(|error| MutationError::Internal(error.to_string()))
    }
}
