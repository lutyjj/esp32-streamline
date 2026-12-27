//! Brings up the codec and the capture, and keeps what works when a part fails.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use esp_idf_svc::hal::{i2c::I2C0, i2s::I2S0};
use streamline_core::{
    analog_passthrough::{AnalogPassthroughRoute, AnalogPassthroughState},
    board::Board,
    config::RuntimeConfig,
    stream::StreamStatus,
};

use crate::{
    codec::{self, DeviceCodec},
    i2s::Capture,
    pins::{AudioPins, I2cBusPins},
    runtime,
    tcp::TargetAddress,
};

/// The parts that came up.
#[derive(Default)]
pub struct Audio {
    pub stream: Option<Arc<StreamStatus>>,
    pub codec: Option<Arc<Mutex<DeviceCodec<'static>>>>,
    pub analog_passthrough: AnalogPassthroughState,
}

impl Audio {
    /// A device without a codec: an analog output that should run reports why
    /// it does not.
    pub fn without_codec(config: &RuntimeConfig, reason: &str) -> Self {
        let mut audio = Self::default();
        if config.analog_passthrough_enabled {
            audio.analog_passthrough.record_fault(reason);
        }
        audio
    }
}

/// Start the codec and the capture, and send to `target` when there is one. A
/// capture fault keeps the codec, so an enabled analog output stays available
/// while the device remains reachable for diagnosis. The error is phrased for a
/// person who reads the health check.
pub fn start(
    i2c0: I2C0<'static>,
    i2s0: I2S0<'static>,
    board: &Board,
    config: &RuntimeConfig,
    target: Option<TargetAddress>,
) -> (Audio, Result<(), String>) {
    let pins = AudioPins::new(board.pins);
    let capture = Capture::new(i2s0, pins.i2s)
        .map_err(|error| format!("I2S capture setup failed: {error:#}"));
    let (codec, analog_passthrough) = match start_codec(i2c0, pins.i2c, board, config) {
        Ok(started) => started,
        Err(error) => {
            let codec_fault = format!("codec setup failed: {error:#}");
            let reason = match capture {
                Ok(_) => codec_fault,
                Err(capture_fault) => format!("{capture_fault}; {codec_fault}"),
            };
            return (Audio::without_codec(config, &reason), Err(reason));
        }
    };
    let stream = capture.and_then(|capture| {
        runtime::start(capture, codec.input(), target)
            .map_err(|error| format!("capture task setup failed: {error:#}"))
    });
    let (stream, result) = match stream {
        Ok(stream) => (Some(stream), Ok(())),
        Err(reason) => (None, Err(reason)),
    };
    let audio = Audio {
        stream,
        codec: Some(Arc::new(Mutex::new(codec))),
        analog_passthrough,
    };
    (audio, result)
}

/// Start only the codec, for an analog output that works without the home
/// network.
pub fn start_local_output(i2c0: I2C0<'static>, board: &Board, config: &RuntimeConfig) -> Audio {
    if !config.analog_passthrough_enabled {
        return Audio::default();
    }
    match start_codec(i2c0, AudioPins::new(board.pins).i2c, board, config) {
        Ok((codec, analog_passthrough)) => Audio {
            stream: None,
            codec: Some(Arc::new(Mutex::new(codec))),
            analog_passthrough,
        },
        Err(error) => {
            let reason = format!("codec setup failed: {error:#}");
            log::warn!("local analog output unavailable during network recovery: {reason}");
            Audio::without_codec(config, &reason)
        }
    }
}

fn start_codec(
    i2c0: I2C0<'static>,
    i2c_pins: I2cBusPins<'static>,
    board: &Board,
    config: &RuntimeConfig,
) -> Result<(DeviceCodec<'static>, AnalogPassthroughState)> {
    let mut codec = codec::configure(i2c0, i2c_pins, &board.codec, config.audio)?;
    let route = board
        .analog_passthrough
        .as_ref()
        .map(|capability| AnalogPassthroughRoute {
            input_line: config.audio.input_line,
            output_line: capability.output_line,
        });
    let mut analog_passthrough = AnalogPassthroughState::default();
    if config.analog_passthrough_enabled
        && let Err(error) = analog_passthrough.reconcile(true, route, &mut codec)
    {
        log::warn!("local analog output unavailable: {error}");
    }
    Ok((codec, analog_passthrough))
}
