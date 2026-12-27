//! Status-light policy, independent of the GPIO that renders it.

use serde::Serialize;

use crate::{health::Severity, mode::Mode};

/// A visible state of the device, rendered by an optional board status light.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "contract", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum IndicatorState {
    /// The device is waiting for first-time Wi-Fi configuration.
    Setup,
    /// The device is reachable and ready, but no audio is flowing.
    Ready,
    /// The device is sending audio to its bridge.
    Streaming,
    /// A startup failure blocks normal operation.
    Fault,
}

impl IndicatorState {
    /// Whether the light is on at `elapsed_ms` within this state's repeating
    /// pattern. Streaming stays lit; the other states repeat every two seconds.
    pub const fn is_lit_at(self, elapsed_ms: u32) -> bool {
        let phase = elapsed_ms % 2_000;
        match self {
            Self::Setup => phase < 400,
            Self::Ready => phase < 150 || (phase >= 300 && phase < 450),
            Self::Streaming => true,
            Self::Fault => {
                phase < 150 || (phase >= 300 && phase < 450) || (phase >= 600 && phase < 750)
            }
        }
    }
}

/// Select the one state an observer needs to distinguish. Fault wins over the
/// normal operating states so a broken audio path cannot look healthy.
pub fn select(mode: Mode, health: Severity, is_streaming: bool) -> IndicatorState {
    if health == Severity::Blocking {
        IndicatorState::Fault
    } else if mode.setup_network_active() {
        IndicatorState::Setup
    } else if is_streaming {
        IndicatorState::Streaming
    } else {
        IndicatorState::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::{IndicatorState, Mode, Severity, select};

    #[test]
    fn fault_has_priority_over_normal_states() {
        assert_eq!(
            select(Mode::Setup, Severity::Blocking, true),
            IndicatorState::Fault
        );
    }

    #[test]
    fn selects_setup_before_ready_or_streaming() {
        assert_eq!(
            select(Mode::Recovery, Severity::Ok, true),
            IndicatorState::Setup
        );
        assert_eq!(
            select(Mode::Provisioned, Severity::Info, false),
            IndicatorState::Ready
        );
        assert_eq!(
            select(Mode::Provisioned, Severity::Ok, true),
            IndicatorState::Streaming
        );
    }

    #[test]
    fn patterns_are_distinguishable_within_one_cycle() {
        assert!(IndicatorState::Setup.is_lit_at(0));
        assert!(!IndicatorState::Setup.is_lit_at(500));

        assert!(IndicatorState::Ready.is_lit_at(0));
        assert!(!IndicatorState::Ready.is_lit_at(200));
        assert!(IndicatorState::Ready.is_lit_at(300));

        assert!(IndicatorState::Streaming.is_lit_at(1_500));

        assert!(IndicatorState::Fault.is_lit_at(0));
        assert!(!IndicatorState::Fault.is_lit_at(200));
        assert!(IndicatorState::Fault.is_lit_at(300));
        assert!(!IndicatorState::Fault.is_lit_at(500));
        assert!(IndicatorState::Fault.is_lit_at(600));
    }
}
