//! I2S RX capture on the safe `esp-idf-hal` driver.

use anyhow::Result;
use esp_idf_svc::hal::{
    delay::TickType,
    i2s::{
        config::{
            ClockSource, Config, DataBitWidth, SlotMode, StdClkConfig, StdConfig, StdGpioConfig,
            StdSlotConfig,
        },
        I2sDriver, I2sRx, I2S0,
    },
};
use streamline_core::{
    protocol::SAMPLE_RATE_HZ,
    stream::{PcmSource, ReadFailed},
};

use crate::pins::I2sBusPins;

/// Owns the RX driver for the application lifetime. The capture task reads whole
/// packets from it; the standard-mode driver handles DMA, clocking, and its own
/// teardown, so no `unsafe` or manual `Drop` is needed.
pub struct Capture {
    driver: I2sDriver<'static, I2sRx>,
}

impl Capture {
    const DMA_BUFFERS: u32 = 6;
    const FRAMES_PER_BUFFER: u32 = 240;
    pub const BUFFERED_FRAMES: u32 = Self::DMA_BUFFERS * Self::FRAMES_PER_BUFFER;

    /// Configure Philips standard format, 48 kHz/16-bit stereo, with the audio
    /// PLL supplying MCLK at 256x the sample rate.
    pub fn new(i2s: I2S0<'static>, pins: I2sBusPins<'static>) -> Result<Self> {
        let config = StdConfig::new(
            Config::default()
                .dma_buffer_count(Self::DMA_BUFFERS)
                .frames_per_buffer(Self::FRAMES_PER_BUFFER),
            StdClkConfig::from_sample_rate_hz(SAMPLE_RATE_HZ).clk_src(ClockSource::Apll),
            StdSlotConfig::philips_slot_default(DataBitWidth::Bits16, SlotMode::Stereo),
            StdGpioConfig::default(),
        );
        let mut driver =
            I2sDriver::new_std_rx(i2s, &config, pins.bclk, pins.din, Some(pins.mclk), pins.ws)?;
        driver.rx_enable()?;
        Ok(Self { driver })
    }
}

impl PcmSource for Capture {
    /// Fill the requested tail, blocking on the DMA driver.
    fn read(
        &mut self,
        samples: &mut [u8],
        timeout_ms: u32,
    ) -> std::result::Result<usize, ReadFailed> {
        self.driver
            .read(samples, TickType::new_millis(u64::from(timeout_ms)).ticks())
            .map_err(|error| ReadFailed {
                cause: error.to_string(),
            })
    }
}
