//! The board's assignable buttons: reads them, and runs the action of each press.
//!
//! [`streamline_core::button::PressDetector`] debounces every button, and the
//! live configuration names its action, so an assignment through the API applies
//! without a reboot. Every action is the press-driven twin of an API capability
//! and goes through the same flow the HTTP handler uses; a press can never do
//! what a client cannot.

use anyhow::Result;
use esp_idf_svc::hal::{
    delay::FreeRtos,
    gpio::{Input, PinDriver, Pull},
};
use streamline_core::{
    board::{self, Board, Button},
    button::{self, ButtonAction, PressDetector},
    config::AudioSettings,
};

use crate::{
    http::{self, ApiState},
    pins,
};

/// The buttons of a board, each bound to its GPIO for the process lifetime, so
/// no runtime path shares a pin.
#[derive(Default)]
pub struct Buttons(Vec<PolledButton>);

struct PolledButton {
    button: Button,
    input: PinDriver<'static, Input>,
    detector: PressDetector,
}

impl Buttons {
    pub fn new(board: &Board) -> Result<Self> {
        board
            .buttons
            .iter()
            .map(|button| {
                let pull = button_pull(button.gpio, button.active_low);
                Ok(PolledButton {
                    button: button.clone(),
                    input: PinDriver::input(pins::input_pin(button.gpio), pull)?,
                    detector: PressDetector::default(),
                })
            })
            .collect::<Result<_>>()
            .map(Self)
    }

    /// Run the action of every pressed button. While an API request holds the
    /// control lock, the press waits for a later poll.
    pub fn poll(&mut self, state: &ApiState) {
        for polled in &mut self.0 {
            let pressed = polled.input.is_low() == polled.button.active_low;
            if !polled.detector.update(pressed) {
                continue;
            }
            let Some(_control) = state.try_lock_control() else {
                continue;
            };
            polled.detector.handled();
            let action = state.lock_config().button_action(&polled.button);
            log::info!("button '{}' pressed: {}", polled.button.id, action.as_str());
            if !state.restart.is_pending() {
                execute(state, action);
            }
        }
    }
}

/// How long the boot-time probe lets the pull settle before sampling.
const PROBE_SETTLE_MS: u32 = 10;

/// Whether the board's first button is held right now. Sampled once at boot,
/// before the setup AP starts: a held button is the physical-presence signal
/// that opens the AP for one boot when the password is unavailable (a worn
/// label, a lost note). The pin driver is dropped before [`Buttons`]
/// claims it. A board without buttons has no override.
pub fn setup_override_held(board: &Board) -> bool {
    let Some(spec) = board.buttons.first() else {
        return false;
    };
    let pull = button_pull(spec.gpio, spec.active_low);
    match PinDriver::input(pins::input_pin(spec.gpio), pull) {
        Ok(input) => {
            FreeRtos::delay_ms(PROBE_SETTLE_MS);
            input.is_low() == spec.active_low
        }
        Err(error) => {
            log::warn!("setup-override button probe failed: {error:#}");
            false
        }
    }
}

/// The pull a button pin needs: internal pulls live on the output-capable
/// pads; input-only pins (GPIO 34–39) rely on the board's own resistor.
fn button_pull(gpio: u8, active_low: bool) -> Pull {
    if !board::is_output_gpio(gpio) {
        Pull::Floating
    } else if active_low {
        Pull::Up
    } else {
        Pull::Down
    }
}

fn execute(state: &ApiState, action: ButtonAction) {
    if matches!(action, ButtonAction::Restart | ButtonAction::FactoryReset) {
        if let Err(error) = state.ota.require_idle() {
            log::warn!("{} ignored: {error}", action.as_str());
            return;
        }
    }
    match action {
        ButtonAction::None => {}
        ButtonAction::ToggleStream => match &state.stream {
            Some(stream) => {
                let enabled = !stream.streaming_enabled();
                stream.set_streaming_enabled(enabled);
                log::info!("streaming {}", if enabled { "resumed" } else { "paused" });
            }
            None => log::warn!("toggle_stream ignored: audio capture is not running"),
        },
        ButtonAction::CycleInput => change_audio(state, action, |board, audio| AudioSettings {
            input_line: button::next_input_line(board, audio.input_line),
            ..audio
        }),
        ButtonAction::GainUp => change_audio(state, action, |board, audio| AudioSettings {
            input_gain: button::stepped_gain(board, audio.input_gain, true),
            ..audio
        }),
        ButtonAction::GainDown => change_audio(state, action, |board, audio| AudioSettings {
            input_gain: button::stepped_gain(board, audio.input_gain, false),
            ..audio
        }),
        ButtonAction::AttenuationUp => change_audio(state, action, |board, audio| AudioSettings {
            adc_attenuation_db: button::stepped_attenuation(board, audio.adc_attenuation_db, true),
            ..audio
        }),
        ButtonAction::AttenuationDown => {
            change_audio(state, action, |board, audio| AudioSettings {
                adc_attenuation_db: button::stepped_attenuation(
                    board,
                    audio.adc_attenuation_db,
                    false,
                ),
                ..audio
            })
        }
        ButtonAction::Restart => {
            log::info!("restarting on button press");
            state.restart.request();
        }
        ButtonAction::FactoryReset => {
            if let Err(error) = http::factory_reset(state) {
                log::error!("factory reset failed: {}", error.message());
                return;
            }
            log::info!("settings erased on button press; rebooting into setup");
            state.restart.request();
        }
    }
}

/// Apply an audio-mutating action through the same validate-apply-commit
/// flow as `POST /api/settings/audio`. A press that would not change anything
/// — a step already at its limit — writes nothing, so a held button at the
/// end of a range cannot wear flash.
fn change_audio(
    state: &ApiState,
    action: ButtonAction,
    next: impl FnOnce(&Board, AudioSettings) -> AudioSettings,
) {
    let current = state.lock_config().audio;
    let audio = next(state.board.as_ref(), current);
    if audio == current {
        log::info!("{}: already at the limit", action.as_str());
        return;
    }
    match http::set_audio(state, audio) {
        Ok(_) => log::info!(
            "{}: audio now line {} gain {} attenuation {} dB",
            action.as_str(),
            audio.input_line,
            audio.input_gain,
            audio.adc_attenuation_db
        ),
        Err(error) => log::warn!("{} failed: {}", action.as_str(), error.message()),
    }
}
