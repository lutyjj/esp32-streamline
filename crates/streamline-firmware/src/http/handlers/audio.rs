//! Audio settings and profile handlers.

use anyhow::Result;
use streamline_core::{
    api,
    config::{AudioSettings, RuntimeConfig},
    mutation::MutationError,
    profiles::AudioProfileCatalog,
};

use super::super::{
    ApiState, ContractServer,
    requests::form,
    responses::{json_response, mutation_error, restart_to_apply},
    writes::{save_audio_profiles, write_configuration_and_profiles},
};

pub(super) fn register_read(server: &mut ContractServer<'_>) -> Result<()> {
    server.handler(api::AUDIO_PROFILES, move |request, state| {
        let catalog = state.lock_audio_profiles();
        json_response(request, 200, &*catalog)
    })
}

pub(super) fn register_writes(server: &mut ContractServer<'_>) -> Result<()> {
    // While streaming, audio params are written straight to the running codec
    // and play detection follows the change; no reboot is needed. Without a
    // running codec a boot applies them: setup mode stages them for
    // commissioning, and any other mode restarts.
    server.handler(api::SET_AUDIO, move |mut request, state| {
        // Ok(true) means the settings were applied live.
        let result = (|| -> Result<bool, MutationError> {
            let form: api::AudioSettingsRequest = form(&mut request)?;
            set_audio(
                state,
                AudioSettings {
                    input_line: form.input_line,
                    input_gain: form.input_gain,
                    adc_attenuation_db: form.adc_attenuation_db,
                },
            )
        })();
        match result {
            Ok(true) => json_response(request, 200, &api::Ack::ok()),
            Ok(false) => restart_to_apply(request, state),
            Err(error) => mutation_error(request, &error),
        }
    })?;

    // Replacing definitions never activates a profile as a side effect.
    server.handler(api::SET_AUDIO_PROFILES, move |mut request, state| {
        let result =
            (|| -> Result<(), MutationError> {
                let form: api::AudioProfilesSettingsRequest = form(&mut request)?;
                let mut catalog: AudioProfileCatalog = serde_json::from_str(&form.catalog)
                    .map_err(|error| MutationError::InvalidField {
                        field: streamline_core::mutation::field::CATALOG,
                        message: format!("This is not a profile catalog: {error}."),
                    })?;
                catalog.active_profile_id = None;
                catalog.validate(state.board.as_ref()).map_err(|error| {
                    MutationError::InvalidField {
                        field: streamline_core::mutation::field::CATALOG,
                        message: error.to_string(),
                    }
                })?;
                let previous_active = state.lock_audio_profiles().active_profile_id.clone();
                catalog.active_profile_id = previous_active
                    .filter(|id| catalog.profiles.iter().any(|profile| &profile.id == id));
                let current_audio = state.lock_config().audio;
                catalog.reconcile_active_audio(current_audio);
                save_audio_profiles(state, catalog)
            })();
        match result {
            Ok(()) => json_response(request, 200, &api::Ack::ok()),
            Err(error) => mutation_error(request, &error),
        }
    })?;

    // A stable activation contract also serves external source selectors.
    server.handler(api::SET_AUDIO_PROFILE, move |mut request, state| {
        let result = (|| -> Result<bool, MutationError> {
            let form: api::ActiveAudioProfileRequest = form(&mut request)?;
            let mut catalog = state.lock_audio_profiles().clone();
            let audio = catalog.activate(Some(&form.profile_id)).map_err(|error| {
                MutationError::InvalidField {
                    field: streamline_core::mutation::field::PROFILE_ID,
                    message: error.to_string(),
                }
            })?;
            if let Some(audio) = audio {
                let current = state.lock_config().clone();
                return change_audio(state, RuntimeConfig { audio, ..current }, catalog);
            }
            save_audio_profiles(state, catalog)?;
            Ok(true)
        })();
        match result {
            Ok(true) => json_response(request, 200, &api::Ack::ok()),
            Ok(false) => restart_to_apply(request, state),
            Err(error) => mutation_error(request, &error),
        }
    })
}

/// Validate, apply, and commit audio settings, returning to custom settings
/// (no active profile). `Ok(true)` means they were applied live; `Ok(false)`
/// means no codec runs and a boot applies them. Shared by the HTTP handler
/// above and the `cycle_input` button action.
pub(crate) fn set_audio(state: &ApiState, audio: AudioSettings) -> Result<bool, MutationError> {
    let current = state.lock_config().clone();
    let audio = audio
        .validate(state.board.as_ref())
        .map_err(MutationError::from)?;
    let mut catalog = state.lock_audio_profiles().clone();
    catalog.active_profile_id = None;
    change_audio(state, RuntimeConfig { audio, ..current }, catalog)
}

fn change_audio(
    state: &ApiState,
    config: RuntimeConfig,
    catalog: AudioProfileCatalog,
) -> Result<bool, MutationError> {
    let Some(codec) = &state.codec else {
        write_configuration_and_profiles(state, config, catalog)?;
        return Ok(false);
    };
    let mut codec = codec.lock().expect("codec lock poisoned");
    let result = codec.change_audio(config.audio, || {
        write_configuration_and_profiles(state, config, catalog)
    });
    if let Some(stream) = &state.stream {
        stream.set_input(codec.input());
    }
    if let Err(error) = result {
        let mut passthrough = state
            .analog_passthrough
            .lock()
            .expect("analog passthrough lock poisoned");
        if passthrough.active && !codec.passthrough_active() {
            passthrough.record_fault(error.cause.to_string());
        }
        if let Some(rollback) = error.rollback_error {
            if let Some(stream) = &state.stream {
                stream.set_streaming_enabled(false);
            }
            return Err(MutationError::Internal(format!(
                "{}; {rollback}",
                error.cause
            )));
        }
        return Err(error.cause);
    }
    Ok(true)
}
