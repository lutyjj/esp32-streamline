//! Shows the state of the device on the board's assignable LEDs.

use std::time::Duration;

use anyhow::Result;
use esp_idf_svc::hal::gpio::{Output, PinDriver};
use streamline_core::{
    board::{Board, Led},
    health::Severity,
    indicator,
};

use crate::{http::ApiState, pins};

/// The LEDs of a board, each bound to its GPIO for the process lifetime, so no
/// runtime path shares a pin.
#[derive(Default)]
pub struct StatusLight(Vec<(Led, PinDriver<'static, Output>)>);

impl StatusLight {
    pub fn new(board: &Board) -> Result<Self> {
        board
            .leds
            .iter()
            .map(|led| Ok((led.clone(), PinDriver::output(pins::output_pin(led.gpio))?)))
            .collect::<Result<_>>()
            .map(Self)
    }

    /// Set every LED to what its role shows at `now`. The role comes from the live
    /// configuration, so a change through the API applies without a reboot.
    pub fn render(&mut self, state: &ApiState, now: Duration) {
        let status = indicator::select(
            state.mode.setup_network_active(),
            state.health.status == Severity::Blocking,
            state.stream.as_ref().is_some_and(|stream| stream.playing()),
        );
        let config = state.lock_config();
        for (led, output) in &mut self.0 {
            let lit = config
                .led_role(led)
                .is_lit_at(status, now.as_millis() as u32);
            if let Err(error) = output.set_level((lit != led.active_low).into()) {
                log::error!("LED '{}' GPIO write failed: {error}", led.id);
            }
        }
    }
}
