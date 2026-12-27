//! The function that answers each operation of the API, grouped by resource.
//!
//! Each function has the name of its operation in the contract.

mod analog_passthrough;
pub(crate) mod audio;
mod board;
mod bridges;
mod buttons;
mod coredump;
mod leds;
mod logs;
mod ota;
mod settings;
mod status;
mod stream;
pub(crate) mod system;
mod transport;

use anyhow::Result;
use streamline_core::{
    api::{self, Endpoint, HttpMethod},
    mutation::MutationError,
};

use super::{ApiState, Request, responses::Answer};

#[derive(Clone, Copy)]
pub(super) enum Handler {
    /// Sends its own response.
    Read(fn(Request<'_, '_>, &ApiState) -> Result<()>),
    /// Changes the device. The router sends the answer or the refusal.
    Write(fn(&mut Request<'_, '_>, &ApiState) -> Result<Answer, MutationError>),
}

use Handler::{Read, Write};

/// The length makes a missing operation fail to compile, and ESP-IDF refuses
/// to register one twice.
pub(super) static ROUTES: [(Endpoint, Handler); api::ENDPOINTS.len()] = [
    (api::STATUS, Read(status::get_status)),
    (api::HEALTH, Read(status::get_health)),
    (api::METRICS, Read(status::get_metrics)),
    (api::LOGS, Read(logs::get_logs)),
    (api::COREDUMP, Read(coredump::get_coredump)),
    (api::COREDUMP_IMAGE, Read(coredump::get_coredump_image)),
    (api::COREDUMP_ERASE, Write(coredump::erase_coredump)),
    (api::SETTINGS, Read(settings::get_settings)),
    (api::AUDIO_PROFILES, Read(audio::get_audio_profiles)),
    (api::BOARDS, Read(board::get_boards)),
    (api::BRIDGES, Read(bridges::get_bridges)),
    (api::OPENAPI, Read(system::get_openapi)),
    (api::SET_WIFI, Write(settings::set_wifi)),
    (api::SET_TARGET, Write(settings::set_target)),
    (api::SET_TRANSPORT, Write(transport::set_transport_mode)),
    (
        api::TRANSPORT_KEY_STAGE,
        Write(transport::stage_transport_key),
    ),
    (
        api::TRANSPORT_KEY_VERIFY,
        Write(transport::verify_transport_key),
    ),
    (
        api::TRANSPORT_KEY_ACTIVATE,
        Write(transport::activate_transport_key),
    ),
    (
        api::TRANSPORT_KEY_DISCARD,
        Write(transport::discard_transport_key),
    ),
    (api::TRANSPORT_RECOVER, Write(transport::recover_transport)),
    (api::SET_BOARD, Write(board::set_board)),
    (api::SET_AUDIO, Write(audio::set_audio)),
    (
        api::SET_ANALOG_PASSTHROUGH,
        Write(analog_passthrough::set_analog_passthrough),
    ),
    (api::SET_LED, Write(leds::set_led)),
    (api::SET_BUTTON, Write(buttons::set_button)),
    (api::SET_AUDIO_PROFILES, Write(audio::set_audio_profiles)),
    (api::SET_AUDIO_PROFILE, Write(audio::set_audio_profile)),
    (api::SET_NAME, Write(settings::set_name)),
    (api::SET_ADMIN_KEY, Write(settings::set_admin_key)),
    (api::SET_FIRMWARE, Write(settings::set_firmware)),
    (api::SET_STREAM, Write(stream::set_stream)),
    (api::OTA_CHECK, Write(ota::ota_check)),
    (api::OTA_UPDATE, Write(ota::ota_update)),
    (api::OTA_ROLLBACK, Write(ota::ota_rollback)),
    (api::UNLOCK, Write(system::unlock)),
    (api::RESTART, Write(system::restart)),
    (api::FACTORY_RESET, Write(system::factory_reset)),
];

/// The router refuses writes while the device restarts or updates, so no `POST`
/// may stand in the table as a read.
const _: () = {
    let mut index = 0;
    while index < ROUTES.len() {
        assert!(matches!(
            ROUTES[index],
            (
                Endpoint {
                    method: HttpMethod::Get,
                    ..
                },
                Read(_)
            ) | (
                Endpoint {
                    method: HttpMethod::Post,
                    ..
                },
                Write(_)
            )
        ));
        index += 1;
    }
};
