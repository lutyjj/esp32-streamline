//! Audio settings and profile handlers.

use anyhow::Result;
use streamline_core::{
    api,
    config::{AudioSettings, RuntimeConfig},
    mutation::{MutationError, field},
    profiles::AudioProfileCatalog,
};

use super::super::{
    ApiState, Request,
    requests::form,
    responses::{Answer, json_response},
    writes::{save_audio_profiles, write_configuration_and_profiles},
};

pub(super) fn get_audio_profiles(request: Request<'_, '_>, state: &ApiState) -> Result<()> {
    json_response(request, 200, &*state.lock_audio_profiles())
}

pub(super) fn set_audio(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::AudioSettingsRequest = form(request)?;
    apply_audio(
        state,
        AudioSettings {
            input_line: form.input_line,
            input_gain: form.input_gain,
            adc_attenuation_db: form.adc_attenuation_db,
        },
    )
}

/// Replacing definitions never activates a profile as a side effect.
pub(super) fn set_audio_profiles(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let refused = |message| MutationError::InvalidField {
        field: field::CATALOG,
        message,
    };
    let form: api::AudioProfilesSettingsRequest = form(request)?;
    let mut catalog: AudioProfileCatalog = serde_json::from_str(&form.catalog)
        .map_err(|error| refused(format!("This is not a profile catalog: {error}.")))?;
    catalog.active_profile_id = None;
    catalog
        .validate(state.board.as_ref())
        .map_err(|error| refused(error.to_string()))?;
    let previous_active = state.lock_audio_profiles().active_profile_id.clone();
    catalog.active_profile_id =
        previous_active.filter(|id| catalog.profiles.iter().any(|profile| &profile.id == id));
    let current_audio = state.lock_config().audio;
    catalog.reconcile_active_audio(current_audio);
    save_audio_profiles(state, catalog)?;
    Ok(Answer::Applied)
}

/// A stable activation contract also serves external source selectors.
pub(super) fn set_audio_profile(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::ActiveAudioProfileRequest = form(request)?;
    let mut catalog = state.lock_audio_profiles().clone();
    let audio =
        catalog
            .activate(Some(&form.profile_id))
            .map_err(|error| MutationError::InvalidField {
                field: field::PROFILE_ID,
                message: error.to_string(),
            })?;
    if let Some(audio) = audio {
        let current = state.lock_config().clone();
        return change_audio(state, RuntimeConfig { audio, ..current }, catalog);
    }
    save_audio_profiles(state, catalog)?;
    Ok(Answer::Applied)
}

/// Validate, apply, and commit audio settings, returning to custom settings
/// (no active profile). Shared with the audio actions of the buttons.
pub(crate) fn apply_audio(state: &ApiState, audio: AudioSettings) -> Result<Answer, MutationError> {
    let current = state.lock_config().clone();
    let audio = audio.validate(state.board.as_ref())?;
    let mut catalog = state.lock_audio_profiles().clone();
    catalog.active_profile_id = None;
    change_audio(state, RuntimeConfig { audio, ..current }, catalog)
}

/// While a codec runs, it takes the settings at once and play detection follows
/// the change. Without one, a boot applies them.
fn change_audio(
    state: &ApiState,
    config: RuntimeConfig,
    catalog: AudioProfileCatalog,
) -> Result<Answer, MutationError> {
    let Some(codec) = &state.codec else {
        write_configuration_and_profiles(state, config, catalog)?;
        return Ok(Answer::AppliesAtBoot);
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
    Ok(Answer::Applied)
}
