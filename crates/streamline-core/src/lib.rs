#![deny(unsafe_op_in_unsafe_fn)]

//! Hardware-independent StreamLine application model.
//!
//! `streamline-firmware` binds these modules to ESP-IDF. Nothing here depends on
//! it, so every rule the device follows runs in a test on the host.

pub mod analog_passthrough;
pub mod api;
pub mod auth;
pub mod board;
pub mod boot_health;
pub mod bridge_discovery;
pub mod buffered_writer;
pub mod button;
pub mod captive_portal;
pub mod codec;
pub mod config;
#[cfg(any(test, feature = "pcm-frame-vectors"))]
pub mod conformance;
#[cfg(test)]
mod fragmented_heap;
pub mod health;
pub mod hex;
pub mod identity;
pub mod indicator;
pub mod join_failure;
pub mod led;
pub mod levels;
pub mod logs;
pub mod metrics;
pub mod mode;
pub mod mutation;
pub mod packet;
pub mod play;
pub mod profiles;
pub mod protocol;
pub mod random;
pub mod reconnect;
pub mod recovery;
pub mod restart;
pub mod setup_network;
pub mod state;
pub mod stream;
pub mod task_start;
pub mod telemetry;
#[cfg(test)]
mod test_log;
pub mod transport;
pub mod transport_diagnostics;
pub mod update;
pub mod wall_clock;
