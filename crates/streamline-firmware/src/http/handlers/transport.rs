//! PCM transport policy, key replacement, and recovery handlers.

use streamline_core::{
    api,
    config::RuntimeConfig,
    mutation::MutationError,
    transport::{self, TransportMode},
};

use super::super::{
    ApiState, Request, requests::form, responses::Answer, writes::update_configuration,
};
use crate::random::EspRandom;

pub(super) fn set_transport_mode(
    request: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let form: api::TransportSettingsRequest = form(request)?;
    update_configuration(state, |next| {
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
    state: &ApiState,
) -> Result<Answer, MutationError> {
    update_keys(state, |next| {
        key_answer(&next.transport.keys.stage(&mut EspRandom)?)
    })
}

pub(super) fn verify_transport_key(
    _: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    let Some(verifier) = state.key_verifier.as_deref() else {
        return Err(MutationError::Unavailable(
            "secure PCM verification is unavailable in this mode".to_owned(),
        ));
    };
    update_keys(state, |next| {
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
    state: &ApiState,
) -> Result<Answer, MutationError> {
    update_keys(state, |next| {
        next.transport.keys.activate()?;
        next.transport.mode = TransportMode::TlsPsk;
        Ok(Answer::Restarting)
    })
}

pub(super) fn discard_transport_key(
    _: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    update_keys(state, |next| {
        next.transport.keys.discard_pending()?;
        Ok(Answer::Applied)
    })
}

pub(super) fn recover_transport(
    _: &mut Request<'_, '_>,
    state: &ApiState,
) -> Result<Answer, MutationError> {
    update_keys(state, |next| {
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
    state: &ApiState,
    change: impl FnOnce(&mut RuntimeConfig) -> Result<Answer, MutationError>,
) -> Result<Answer, MutationError> {
    state
        .mode
        .require_commissioned("the transport key lifecycle")?;
    update_configuration(state, change)
}

fn key_answer(key: &transport::TransportKey) -> Result<Answer, MutationError> {
    Answer::json(&api::TransportKeyResponse {
        contract_version: transport::CONTRACT_VERSION,
        key_id: key.id().to_owned(),
        psk: key.psk().hex(),
    })
}
