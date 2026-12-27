//! The function that answers each operation of the API, grouped by resource.
//!
//! Each function has the name of its operation in the contract.

mod analog_passthrough;
mod audio;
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
mod system;
mod transport;

use anyhow::Result;
use streamline_core::{
    api::{self, Endpoint, HttpMethod},
    mutation::MutationError,
};

use super::{Request, responses::Answer};
use crate::device::Device;

#[derive(Clone, Copy)]
pub(super) enum Handler {
    /// Sends its own response.
    Read(fn(Request<'_, '_>, &Device) -> Result<()>),
    /// Changes the device. The router sends the answer or the refusal.
    Write(fn(&mut Request<'_, '_>, &Device) -> Result<Answer, MutationError>),
}

use Handler::{Read, Write};

/// The length makes a missing operation fail to compile, and ESP-IDF refuses
/// to register one twice.
pub(super) static ROUTES: [(Endpoint, Handler); api::ENDPOINTS.len()] = [
    (api::GET_STATUS, Read(status::get_status)),
    (api::GET_HEALTH, Read(status::get_health)),
    (api::GET_METRICS, Read(status::get_metrics)),
    (api::GET_LOGS, Read(logs::get_logs)),
    (api::GET_COREDUMP, Read(coredump::get_coredump)),
    (api::DOWNLOAD_COREDUMP, Read(coredump::download_coredump)),
    (api::ERASE_COREDUMP, Write(coredump::erase_coredump)),
    (api::GET_SETTINGS, Read(settings::get_settings)),
    (api::GET_AUDIO_PROFILES, Read(audio::get_audio_profiles)),
    (api::LIST_BOARDS, Read(board::list_boards)),
    (api::LIST_BRIDGES, Read(bridges::list_bridges)),
    (api::GET_OPENAPI, Read(system::get_openapi)),
    (api::SET_WIFI, Write(settings::set_wifi)),
    (api::SET_TARGET, Write(settings::set_target)),
    (
        api::SET_TRANSPORT_MODE,
        Write(transport::set_transport_mode),
    ),
    (
        api::STAGE_TRANSPORT_KEY,
        Write(transport::stage_transport_key),
    ),
    (
        api::VERIFY_TRANSPORT_KEY,
        Write(transport::verify_transport_key),
    ),
    (
        api::ACTIVATE_TRANSPORT_KEY,
        Write(transport::activate_transport_key),
    ),
    (
        api::DISCARD_TRANSPORT_KEY,
        Write(transport::discard_transport_key),
    ),
    (api::RECOVER_TRANSPORT, Write(transport::recover_transport)),
    (api::SET_BOARD, Write(board::set_board)),
    (api::SET_AUDIO, Write(audio::set_audio)),
    (
        api::SET_ANALOG_PASSTHROUGH,
        Write(analog_passthrough::set_analog_passthrough),
    ),
    (api::SET_LED, Write(leds::set_led)),
    (api::SET_BUTTON, Write(buttons::set_button)),
    (api::SET_AUDIO_PROFILES, Write(audio::set_audio_profiles)),
    (
        api::ACTIVATE_AUDIO_PROFILE,
        Write(audio::activate_audio_profile),
    ),
    (api::SET_NAME, Write(settings::set_name)),
    (api::SET_ADMIN_KEY, Write(settings::set_admin_key)),
    (api::SET_FIRMWARE, Write(settings::set_firmware)),
    (api::SET_STREAM, Write(stream::set_stream)),
    (api::CHECK_FOR_UPDATE, Write(ota::check_for_update)),
    (api::INSTALL_UPDATE, Write(ota::install_update)),
    (api::ROLL_BACK_UPDATE, Write(ota::roll_back_update)),
    (api::UNLOCK_DEVICE, Write(system::unlock_device)),
    (api::RESTART_DEVICE, Write(system::restart_device)),
    (
        api::FACTORY_RESET_DEVICE,
        Write(system::factory_reset_device),
    ),
];

/// The router refuses writes while the device restarts or updates, so only a
/// `GET` may stand in the table as a read.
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
                    method: HttpMethod::Post | HttpMethod::Put | HttpMethod::Delete,
                    ..
                },
                Write(_)
            )
        ));
        index += 1;
    }
};
