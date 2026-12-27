//! Audio settings and profile handlers.

use anyhow::Result;
use streamline_core::{
    api,
    config::AudioSettings,
    mutation::{MutationError, field},
    profiles::AudioProfileCatalog,
};

use super::super::{
    Request,
    requests::form,
    responses::{Answer, json_response},
};
use crate::device::Device;

pub(super) fn get_audio_profiles(request: Request<'_, '_>, device: &Device) -> Result<()> {
    let catalog = device.lock_audio_profiles().clone();
    json_response(request, 200, &catalog)
}

pub(super) fn set_audio(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::AudioSettingsRequest = form(request)?;
    device.apply_custom_audio(AudioSettings {
        input_line: form.input_line,
        input_gain: form.input_gain,
        adc_attenuation_db: form.adc_attenuation_db,
    })?;
    Ok(audio_answer(device))
}

/// Replacing definitions never activates a profile as a side effect.
pub(super) fn set_audio_profiles(
    request: &mut Request<'_, '_>,
    device: &Device,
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
        .validate(&device.board)
        .map_err(|error| refused(error.to_string()))?;
    let previous_active = device.lock_audio_profiles().active_profile_id.clone();
    catalog.active_profile_id =
        previous_active.filter(|id| catalog.profiles.iter().any(|profile| &profile.id == id));
    let current_audio = device.lock_config().audio;
    catalog.reconcile_active_audio(current_audio);
    device.save_audio_profiles(catalog)?;
    Ok(Answer::Applied)
}

/// A stable activation contract also serves external source selectors.
pub(super) fn activate_audio_profile(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::ActiveAudioProfileRequest = form(request)?;
    let mut catalog = device.lock_audio_profiles().clone();
    let audio =
        catalog
            .activate(Some(&form.profile_id))
            .map_err(|error| MutationError::InvalidField {
                field: field::PROFILE_ID,
                message: error.to_string(),
            })?;
    if let Some(audio) = audio {
        device.apply_audio(audio, catalog)?;
        return Ok(audio_answer(device));
    }
    device.save_audio_profiles(catalog)?;
    Ok(Answer::Applied)
}

/// A codec that runs has the settings now. Without one, a boot applies them.
fn audio_answer(device: &Device) -> Answer {
    if device.codec.is_some() {
        Answer::Applied
    } else {
        Answer::AppliesAtBoot
    }
}
