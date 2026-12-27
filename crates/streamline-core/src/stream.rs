//! Host-testable capture-to-transport pipeline policy.
//!
//! `streamline-firmware` wires I2S capture, FreeRTOS tasks, and the TCP sender to
//! these engines through the [`effects`] seams. Queue pressure, signal gating,
//! retry accounting, and the status counters live here, so the latency and loss
//! behavior is proven on the host rather than only on a board.

mod capture;
mod connection;
mod effects;
mod failure_run;
mod network;
mod pause;
mod queue;
mod retry;
mod status;

pub use capture::CaptureEngine;
pub use connection::{Connector, ReconnectingSink};
pub use effects::{Clock, Delay, PacketSink, PcmSource, ReadFailed, SendFailed};
pub use network::{MAX_BATCH_BYTES, run as run_network};
pub use pause::{TransportPause, pause_transport};
pub use queue::{PacketQueue, QUEUE_DEPTH};
pub use status::{StreamMetrics, StreamStatus};
#[cfg(any(test, feature = "test-source"))]
pub mod test_source;
