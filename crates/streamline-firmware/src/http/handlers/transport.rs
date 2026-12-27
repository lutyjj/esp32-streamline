//! PCM transport policy, key replacement, and recovery handlers.

use streamline_core::{
    api,
    config::RuntimeConfig,
    mutation::MutationError,
    transport::{self, TransportMode},
};

use super::super::{Request, requests::form, responses::Answer};
use crate::{device::Device, random::EspRandom};

pub(super) fn set_transport_mode(
    request: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let form: api::TransportSettingsRequest = form(request)?;
    device.update_configuration(|next| {
        let previous = next.transport.clone();
        next.transport.contract_version = form.contract_version;
        next.transport.mode = form.mode;
        next.transport.validate()?;
        Ok(if previous.requires_restart_to(&next.transport) {
            Answer::Restarting
        } else {
            Answer::Applied
        })
    })
}

pub(super) fn stage_transport_key(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    update_keys(device, |next| {
        key_answer(&next.transport.keys.stage(&mut EspRandom)?)
    })
}

pub(super) fn verify_transport_key(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    let Some(verifier) = device.key_verifier.as_deref() else {
        return Err(MutationError::Unavailable(
            "secure PCM verification is unavailable in this mode".to_owned(),
        ));
    };
    update_keys(device, |next| {
        transport::verify_pending(
            &mut next.transport,
            &next.target_host,
            next.target_port,
            verifier,
        )?;
        Ok(Answer::Applied)
    })
}

pub(super) fn activate_transport_key(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    update_keys(device, |next| {
        next.transport.keys.activate()?;
        next.transport.mode = TransportMode::TlsPsk;
        Ok(Answer::Restarting)
    })
}

pub(super) fn discard_transport_key(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    update_keys(device, |next| {
        next.transport.keys.discard_pending()?;
        Ok(Answer::Applied)
    })
}

pub(super) fn recover_transport(
    _: &mut Request<'_, '_>,
    device: &Device,
) -> Result<Answer, MutationError> {
    update_keys(device, |next| {
        next.transport.mode = TransportMode::Cleartext;
        key_answer(&next.transport.keys.recover(&mut EspRandom)?)
    })
}

/// Apply one key-lifecycle step and expose its answer only after the change
/// persisted as a complete state generation.
///
/// A transport key is a credential shared with one bridge and it must survive
/// the reboot that activates it, so the lifecycle needs a durable
/// configuration rather than a staged one.
fn update_keys(
    device: &Device,
    change: impl FnOnce(&mut RuntimeConfig) -> Result<Answer, MutationError>,
) -> Result<Answer, MutationError> {
    device
        .mode
        .require_commissioned("the transport key lifecycle")?;
    device.update_configuration(change)
}

fn key_answer(key: &transport::TransportKey) -> Result<Answer, MutationError> {
    Answer::json(&api::TransportKeyResponse {
        contract_version: transport::CONTRACT_VERSION,
        key_id: key.id().to_owned(),
        psk: key.psk().hex(),
    })
}
