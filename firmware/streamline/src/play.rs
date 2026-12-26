//! Play-state detection from per-packet level measurements.
//!
//! Decides whether the line input is carrying a signal worth streaming. The
//! detector calibrates itself to whatever is plugged in — it tracks the
//! input's idle level and derives both decision thresholds from it, so no
//! constant has to fit every source, cable, and attenuation setting. Six
//! defenses keep the state stable on real inputs:
//!
//! - **Idle-level tracking**: a median-seeking estimate of packet RMS moves a
//!   fixed small step toward every packet, so it settles on the noise's
//!   typical level and neither spikes nor dips can drag it around. It learns
//!   only while nothing plays, so music cannot lift it.
//! - **Level scaling**: a gain or attenuation change moves noise and music by
//!   the same ratio, so the estimate moves with them and stays valid.
//!   Attenuation lowers the fixed minimums and learning steps too, so quiet
//!   music is judged as it is at 0 dB.
//! - **Boot warm-up**: for the first two seconds the detector only learns.
//!   The codec's power-up transient is loud enough to pass any threshold and
//!   must never start a stream.
//! - **Amplitude hysteresis**: starting requires a level several times the
//!   idle level; stopping requires falling back toward it. Levels between the
//!   two thresholds hold the current state.
//! - **Steady-noise detection**: playback ends once the input spends ten
//!   minutes as quiet and as steady as idle noise, so noise that outgrew the
//!   estimate cannot hold a stream open. Quiet, steady music usually has a gap
//!   between tracks by then.
//! - **Time hysteresis with outlier tolerance**: the start level must hold
//!   for a debounce window so clicks and pops do not start a stream. Stopping
//!   charges a counter across seconds of quiet packets, and an occasional
//!   noise burst discharges it a little instead of resetting it — an idle
//!   input whose noise sometimes spikes over the stop threshold still stops.
//!
//! Hardware-independent and unit-tested on the host; the capture task feeds it
//! one [`LevelStats`] per packet.

use crate::levels::LevelStats;

/// Starting requires this multiple of the idle level. Idle noise peaks at
/// roughly twice its median on real inputs; program material sits far above.
const START_IDLE_FACTOR: u32 = 3;

/// Attenuation lowers the minimums and steps that are given at 0 dB, but only
/// this far: past it they would reach the size of a single sample step.
const ATTENUATION_MAX_DB: i32 = 24;

/// Start threshold never drops below this RMS at 0 dB, keeping clicks on a
/// near-silent input (idle level ≈ 0) from starting a stream.
const START_RMS_MIN: u32 = 150;

/// Stopping requires falling below this multiple of the idle level.
const STOP_IDLE_FACTOR: u32 = 2;

/// Stop threshold never drops below this RMS at 0 dB, so the silence gate works
/// while the idle estimate is still converging.
const STOP_RMS_MIN: u32 = 60;

/// One packet is 256 frames at 48 kHz ≈ 5.3 ms.
/// Signal must persist this long to start streaming (≈ 130 ms): longer than a
/// click or a needle drop, short enough to feel immediate.
pub const START_AFTER_PACKETS: u32 = 24;

/// Quiet packets must accumulate this charge to stop streaming (≈ 2 s of
/// silence): longer than the quiet gap between record tracks.
pub const STOP_AFTER_PACKETS: u32 = 375;

/// A packet at or above the stop threshold removes this much silence charge.
/// Stopping therefore needs quiet packets to outnumber loud ones better than
/// eight to one — rare noise bursts only delay the stop, while real audio,
/// which is loud far more often, pins the charge at zero.
const SILENCE_DISCHARGE: u32 = 8;

/// The loudest average RMS taken for idle noise at 0 dB: about twice the
/// noisiest idle input measured, and far below music.
const IDLE_RMS_MAX: u32 = 100;

/// Packets per average when judging how steady the input is (≈ 1 s): long
/// enough to level out bursty noise, short enough to follow music.
const STEADY_AVERAGE_PACKETS: u32 = 188;

/// Consecutive averages that must stay within a factor of two of each other
/// to pass for idle noise (≈ 10 min): longer than most tracks.
const STEADY_AVERAGES: u32 = 600;

/// Learn-only packets after boot (≈ 2 s): long enough for the codec's
/// power-up transient to pass and the idle estimate to converge.
const WARMUP_PACKETS: u32 = 375;

/// Idle-estimate step per warm-up packet in 1/256 RMS units (0.25 RMS,
/// ≈ 47 RMS/s) at 0 dB: converges from cold inside the window.
const WARMUP_STEP_X256: u32 = 64;

/// Idle-estimate step per later packet (≈ 12 RMS/s) at 0 dB: slow enough that
/// music fading in outruns the start threshold instead of raising it.
const IDLE_STEP_X256: u32 = 16;

/// An idle level below two sample steps is mostly rounding, which does not grow
/// with the capture level.
const ROUNDING_X256: u32 = 2 << 8;

/// The loudest idle level [`PlayDetector::noise_floor`] can report.
const IDLE_MAX_X256: u32 = (u16::MAX as u32) << 8;

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayDetector {
    playing: bool,
    warmup: u32,
    relearn_hold: u32,
    signal_run: u32,
    silence_charge: u32,
    steady: SteadyRun,
    /// Capture level relative to the codec's 0 dB setting.
    level_db: i32,
    /// Idle-level RMS estimate in 1/256 units for sub-integer steps.
    idle_x256: u32,
    /// The idle level from before a relearn, until the new input falls silent
    /// and proves its own.
    known_idle_x256: Option<u32>,
}

impl PlayDetector {
    pub fn new() -> Self {
        Self {
            warmup: WARMUP_PACKETS,
            ..Self::default()
        }
    }

    pub const fn playing(&self) -> bool {
        self.playing || self.relearn_hold > 0
    }

    /// Measure the idle level of a newly selected input, holding playback
    /// meanwhile. An input that turns out to be playing measured its music, so
    /// the idle level known before stays in force if it is lower.
    pub fn relearn(&mut self) {
        let relearn_hold = if self.playing() {
            WARMUP_PACKETS + START_AFTER_PACKETS
        } else {
            0
        };
        let measured = (self.warmup == 0).then_some(self.idle_x256);
        *self = Self {
            relearn_hold,
            level_db: self.level_db,
            known_idle_x256: self.known_idle_x256.or(measured),
            ..Self::new()
        };
    }

    /// Follow the capture level to `db` decibels relative to the codec's 0 dB
    /// setting.
    pub fn set_level(&mut self, db: i32) {
        let shift = db - self.level_db;
        self.level_db = db;
        self.idle_x256 = shifted_idle(self.idle_x256, shift);
        self.known_idle_x256 = self.known_idle_x256.map(|known| shifted_idle(known, shift));
    }

    /// End playback after a capture outage. The input is the same, so its idle
    /// level stays known.
    pub fn interrupt(&mut self) {
        self.playing = false;
        self.relearn_hold = 0;
        self.signal_run = 0;
        self.silence_charge = 0;
    }

    /// Current idle-level RMS estimate, exposed as the noise floor in
    /// telemetry.
    pub const fn noise_floor(&self) -> u16 {
        (self.idle_x256 >> 8) as u16
    }

    /// Fold one packet's levels into the state and return whether the input is
    /// playing. The louder channel decides, so a mono source on either channel
    /// is detected.
    pub fn update(&mut self, levels: LevelStats) -> bool {
        self.relearn_hold = self.relearn_hold.saturating_sub(1);
        let rms = u32::from(levels.rms_left.max(levels.rms_right));
        let stop = self.threshold(STOP_IDLE_FACTOR, STOP_RMS_MIN);
        let start = self.threshold(START_IDLE_FACTOR, START_RMS_MIN);
        if !self.playing {
            self.learn_idle(rms);
        }

        if self.warmup > 0 {
            self.warmup -= 1;
            return self.playing();
        }

        self.signal_run = if rms >= start {
            self.signal_run.saturating_add(1)
        } else {
            0
        };
        self.silence_charge = if rms < stop {
            (self.silence_charge + 1).min(STOP_AFTER_PACKETS)
        } else {
            self.silence_charge.saturating_sub(SILENCE_DISCHARGE)
        };

        let silent = self.silence_charge >= STOP_AFTER_PACKETS;
        if silent {
            self.known_idle_x256 = None;
        }

        if self.playing {
            let idle_max_x256 = scaled(IDLE_RMS_MAX << 8, self.level_db);
            let noise_x256 = self.steady.update(rms, idle_max_x256);
            if let Some(noise_x256) = noise_x256 {
                self.idle_x256 = noise_x256;
            }
            self.playing = !silent && noise_x256.is_none();
        } else if self.signal_run >= START_AFTER_PACKETS {
            self.playing = true;
            self.steady = SteadyRun::default();
            // Pre-start silence must not count toward the next stop.
            self.silence_charge = 0;
            if let Some(known) = self.known_idle_x256.take() {
                self.idle_x256 = self.idle_x256.min(known);
            }
        }
        self.playing()
    }

    /// A multiple of the idle level, bounded by a minimum given at 0 dB.
    fn threshold(&self, idle_factor: u32, minimum: u32) -> u32 {
        (u32::from(self.noise_floor()) * idle_factor).max(self.attenuated(minimum))
    }

    /// What a constant given at 0 dB amounts to at the current attenuation.
    fn attenuated(&self, constant: u32) -> u32 {
        scaled(constant, self.level_db.clamp(-ATTENUATION_MAX_DB, 0))
    }

    /// Step the idle estimate toward this packet's RMS.
    fn learn_idle(&mut self, rms: u32) {
        let step = self.attenuated(if self.warmup > 0 {
            WARMUP_STEP_X256
        } else {
            IDLE_STEP_X256
        });
        let target = rms << 8;
        if target > self.idle_x256 {
            self.idle_x256 += step;
        } else {
            self.idle_x256 = self.idle_x256.saturating_sub(step);
        }
    }
}

/// A run of averages that are as quiet and as steady as idle noise.
#[derive(Clone, Copy, Debug, Default)]
struct SteadyRun {
    packets: u32,
    rms_sum: u32,
    averages: u32,
    /// Quietest and loudest average of the run, in 1/256 RMS units.
    quietest_x256: u32,
    loudest_x256: u32,
}

impl SteadyRun {
    /// Fold one packet into the run and return its loudest average once the
    /// run is long enough.
    fn update(&mut self, rms: u32, max_x256: u32) -> Option<u32> {
        self.packets += 1;
        self.rms_sum += rms;
        if self.packets < STEADY_AVERAGE_PACKETS {
            return None;
        }
        let average_x256 = (self.rms_sum << 8) / STEADY_AVERAGE_PACKETS;
        self.packets = 0;
        self.rms_sum = 0;

        let quietest_x256 = self.quietest_x256.min(average_x256);
        let loudest_x256 = self.loudest_x256.max(average_x256);
        if average_x256 > max_x256 {
            self.averages = 0;
        } else if self.averages == 0 || loudest_x256 > quietest_x256 * 2 {
            self.averages = 1;
            self.quietest_x256 = average_x256;
            self.loudest_x256 = average_x256;
        } else {
            self.averages += 1;
            self.quietest_x256 = quietest_x256;
            self.loudest_x256 = loudest_x256;
        }
        (self.averages >= STEADY_AVERAGES).then_some(self.loudest_x256)
    }
}

/// What an idle estimate becomes when the capture level moves by `db` decibels.
fn shifted_idle(idle_x256: u32, db: i32) -> u32 {
    if db > 0 && idle_x256 < ROUNDING_X256 {
        return 0;
    }
    scaled(idle_x256, db)
}

/// What an RMS level becomes when the capture level moves by `db` decibels.
fn scaled(rms: u32, db: i32) -> u32 {
    if db == 0 {
        return rms;
    }
    ((rms as f32 * 10_f32.powf(db as f32 / 20.0)) as u32).min(IDLE_MAX_X256)
}

#[cfg(test)]
mod tests {
    use super::{
        PlayDetector, START_AFTER_PACKETS, STEADY_AVERAGES, STEADY_AVERAGE_PACKETS,
        STOP_AFTER_PACKETS, WARMUP_PACKETS,
    };
    use crate::levels::LevelStats;

    /// Idle-input RMS (max of both channels) from a powered-on, non-playing CD
    /// player: median 23 with excursions to 89.
    const IDLE_CD_PLAYER_RMS: [u16; 120] = [
        13, 17, 26, 20, 69, 13, 27, 23, 17, 20, 20, 14, 24, 20, 59, 28, 31, 41, 89, 20, 24, 24, 13,
        12, 28, 25, 20, 26, 24, 16, 15, 24, 32, 11, 14, 21, 43, 20, 45, 27, 41, 28, 25, 30, 27, 22,
        15, 33, 39, 18, 27, 31, 34, 10, 24, 21, 19, 22, 15, 20, 20, 13, 39, 50, 13, 45, 15, 25, 15,
        29, 21, 27, 22, 28, 25, 18, 19, 25, 22, 66, 24, 21, 78, 21, 23, 14, 50, 15, 20, 37, 28, 18,
        36, 16, 33, 18, 21, 12, 23, 27, 40, 17, 26, 25, 48, 26, 26, 39, 18, 12, 26, 16, 17, 19, 20,
        19, 15, 35, 15, 26,
    ];

    /// The same input sampled right after a reboot, when the noise runs
    /// hotter and burstier: median 51 with excursions to 120 — a wider shape
    /// that a threshold anchored to the noise minimum cannot separate.
    const IDLE_CD_PLAYER_RMS_HOT: [u16; 240] = [
        40, 30, 55, 48, 89, 55, 39, 85, 28, 31, 62, 57, 60, 56, 38, 61, 40, 69, 46, 23, 68, 48, 57,
        51, 32, 76, 14, 91, 73, 76, 44, 15, 43, 48, 40, 65, 85, 10, 74, 79, 82, 66, 66, 46, 47, 80,
        76, 55, 63, 89, 59, 42, 79, 69, 75, 24, 39, 22, 48, 39, 59, 69, 61, 16, 80, 46, 69, 25, 17,
        26, 64, 22, 15, 39, 26, 80, 61, 20, 66, 54, 40, 88, 32, 94, 72, 68, 45, 27, 71, 16, 16, 53,
        61, 38, 45, 20, 22, 20, 59, 72, 53, 67, 45, 68, 46, 19, 32, 75, 71, 51, 22, 20, 53, 52, 31,
        70, 13, 41, 27, 57, 116, 35, 36, 8, 66, 87, 63, 33, 34, 30, 24, 52, 88, 45, 78, 86, 58, 19,
        88, 42, 67, 58, 47, 75, 21, 96, 55, 74, 55, 65, 74, 46, 22, 51, 95, 24, 35, 80, 44, 56, 9,
        27, 57, 64, 85, 24, 98, 82, 84, 28, 17, 49, 40, 84, 45, 58, 40, 60, 76, 20, 28, 70, 8, 42,
        16, 72, 91, 45, 69, 22, 24, 29, 30, 18, 16, 120, 61, 13, 15, 15, 37, 86, 19, 79, 59, 53,
        12, 16, 57, 47, 50, 20, 28, 73, 65, 93, 14, 46, 31, 34, 59, 79, 61, 29, 64, 49, 68, 57, 54,
        32, 24, 33, 21, 45, 61, 69, 16, 53, 52, 47,
    ];

    fn rms(value: u16) -> LevelStats {
        LevelStats {
            rms_left: value,
            rms_right: value,
            ..LevelStats::default()
        }
    }

    fn feed(detector: &mut PlayDetector, level: u16, packets: u32) -> bool {
        let mut playing = detector.playing();
        for _ in 0..packets {
            playing = detector.update(rms(level));
        }
        playing
    }

    fn feed_noise(detector: &mut PlayDetector, fixture: &[u16], packets: u32) -> bool {
        let mut playing = detector.playing();
        for index in 0..packets {
            playing = detector.update(rms(fixture[index as usize % fixture.len()]));
        }
        playing
    }

    /// Noise in an order that never repeats, from a fixed xorshift sequence.
    fn feed_shuffled(detector: &mut PlayDetector, noise: &[u16], packets: u32) {
        let mut state = 0x9E37_79B9_u32;
        for _ in 0..packets {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            detector.update(rms(noise[state as usize % noise.len()]));
        }
    }

    /// A detector past its boot warm-up, with the idle estimate converged on
    /// the given fixture.
    fn settled(fixture: &[u16]) -> PlayDetector {
        settled_at(0, fixture)
    }

    fn settled_at(db: i32, fixture: &[u16]) -> PlayDetector {
        let mut detector = PlayDetector::new();
        detector.set_level(db);
        feed_noise(&mut detector, fixture, WARMUP_PACKETS + 2_000);
        assert!(!detector.playing());
        detector
    }

    /// A detector whose idle estimate followed a hum up, each level below the
    /// start threshold of the one before.
    fn settled_on_hum(levels: &[u16]) -> PlayDetector {
        let mut detector = PlayDetector::new();
        for level in levels {
            assert!(!feed(&mut detector, *level, 60_000));
        }
        detector
    }

    /// The shortest steady stretch that ends playback.
    const STEADY_RUN_PACKETS: u32 = STEADY_AVERAGES * STEADY_AVERAGE_PACKETS;

    /// Ten minutes of packets.
    const LONG_PLAY_PACKETS: usize = 112_500;

    /// Music that swells from `low` to `high` and back every four seconds.
    fn music(low: u16, high: u16) -> impl Iterator<Item = u16> {
        let (low, high) = (u32::from(low), u32::from(high));
        (0..750_u32)
            .cycle()
            .map(move |step| (low + (high - low) * step.min(750 - step) / 375) as u16)
    }

    /// What a packet of this RMS measures once the capture level moved by `db`.
    fn at_level(value: u16, db: i32) -> u16 {
        (f32::from(value) * 10_f32.powf(db as f32 / 20.0)) as u16
    }

    #[test]
    fn music_never_raises_the_idle_level() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        let noise_floor = detector.noise_floor();
        // The quiet parts fall below the stop threshold, but never for long.
        for level in music(40, 700).take(LONG_PLAY_PACKETS) {
            assert!(detector.update(rms(level)));
        }
        assert_eq!(detector.noise_floor(), noise_floor);
    }

    #[test]
    fn a_level_change_during_music_never_mutes_it() {
        for db in [-20, -9, 9, 24] {
            let mut detector = settled(&IDLE_CD_PLAYER_RMS);
            feed(&mut detector, 5_000, START_AFTER_PACKETS);
            detector.set_level(db);
            for level in music(150, 1_500).take(LONG_PLAY_PACKETS) {
                assert!(detector.update(rms(at_level(level, db))), "{db} dB");
            }
        }
    }

    #[test]
    fn a_noise_floor_lost_to_rounding_is_not_scaled_up() {
        for db in [0, 24] {
            // Heavy attenuation leaves a single sample step of noise.
            let mut detector = settled_at(-48, &[1]);
            feed(&mut detector, 50, START_AFTER_PACKETS);
            detector.set_level(db);
            for level in music(150, 1_500).take(LONG_PLAY_PACKETS) {
                assert!(detector.update(rms(level)), "{db} dB");
            }
        }
    }

    #[test]
    fn quiet_music_plays_at_any_attenuation() {
        for db in [-24, -9, 0] {
            let mut detector = settled_at(db, &IDLE_CD_PLAYER_RMS.map(|rms| at_level(rms, db)));
            for level in music(100, 600).take(1_000) {
                detector.update(rms(at_level(level, db)));
            }
            for level in music(100, 600).take(LONG_PLAY_PACKETS) {
                assert!(detector.update(rms(at_level(level, db))), "{db} dB");
            }
        }
    }

    #[test]
    fn idle_noise_stops_a_stream_after_any_level_change() {
        for noise in [&IDLE_CD_PLAYER_RMS[..], &IDLE_CD_PLAYER_RMS_HOT[..]] {
            let at = |db| -> Vec<u16> { noise.iter().map(|rms| at_level(*rms, db)).collect() };
            for from in [-9, 0] {
                for to in [-48, -9, 0, 24] {
                    let mut detector = settled_at(from, &at(from));
                    feed(&mut detector, 5_000, START_AFTER_PACKETS);
                    detector.set_level(to);
                    let playing = feed_noise(&mut detector, &at(to), 8_000);
                    assert!(!playing, "{from} dB to {to} dB");
                }
            }
        }
    }

    #[test]
    fn amplified_idle_noise_never_holds_a_stream_open() {
        for noise in [&IDLE_CD_PLAYER_RMS[..], &IDLE_CD_PLAYER_RMS_HOT[..]] {
            let at = |db| -> Vec<u16> { noise.iter().map(|rms| at_level(*rms, db)).collect() };
            // Each level is reached from silence at the lowest one, by a boot,
            // and by switching to another input.
            for db in [12, 21, 24] {
                let mut raised = settled_at(-48, &at(-48));
                raised.set_level(db);
                let mut booted = PlayDetector::new();
                booted.set_level(db);
                let mut switched = settled(&IDLE_CD_PLAYER_RMS);
                switched.set_level(db);
                switched.relearn();
                for mut detector in [raised, booted, switched] {
                    feed_shuffled(&mut detector, &at(db), 2 * STEADY_RUN_PACKETS);
                    assert!(!detector.playing(), "{db} dB");
                    let settled = detector.noise_floor();
                    feed_shuffled(&mut detector, &at(db), STEADY_RUN_PACKETS / 2);
                    assert!(!detector.playing(), "{db} dB from a floor of {settled}");
                }
            }
        }
    }

    #[test]
    fn a_large_level_change_keeps_the_noise_floor_in_range() {
        let mut detector = settled_on_hum(&[90, 250, 700, 2_000, 5_000]);
        detector.set_level(24);
        assert_eq!(detector.noise_floor(), u16::MAX);
    }

    #[test]
    fn steady_noise_ends_a_stream_after_ten_minutes() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        // Too loud for the silence gate of an idle level near 23.
        assert!(feed(&mut detector, 90, STEADY_RUN_PACKETS - 1));
        assert!(!detector.update(rms(90)));
        assert_eq!(detector.noise_floor(), 90);
    }

    #[test]
    fn a_new_stream_gets_the_whole_ten_minutes() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 150, START_AFTER_PACKETS);
        assert!(feed(&mut detector, 90, STEADY_RUN_PACKETS - 1));
        detector.interrupt();
        feed(&mut detector, 150, START_AFTER_PACKETS);
        assert!(feed(&mut detector, 90, STEADY_RUN_PACKETS - 1));
    }

    #[test]
    fn steady_tracks_as_quiet_as_noise_play_on() {
        // A quiet source at full gain, in four-minute tracks.
        let mut detector = settled_at(24, &[100]);
        feed(&mut detector, 900, START_AFTER_PACKETS);
        for _ in 0..5 {
            assert!(feed(&mut detector, 900, 45_000));
            assert!(feed(&mut detector, 100, STOP_AFTER_PACKETS - 1));
        }
    }

    #[test]
    fn music_as_quiet_as_noise_plays_on_while_its_level_moves() {
        let mut detector = PlayDetector::new();
        detector.set_level(24);
        for level in music(150, 1_500).take(LONG_PLAY_PACKETS) {
            detector.update(rms(level));
        }
        // At this gain idle noise can average up to 1,580.
        assert!(detector.playing());
        for level in music(150, 1_500).take(LONG_PLAY_PACKETS) {
            assert!(detector.update(rms(level)));
        }
    }

    #[test]
    fn music_that_fades_in_slowly_starts_playback() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        // Twenty seconds from silence to a steady level.
        for packet in 0..3_750_u32 {
            detector.update(rms((packet * 1_500 / 3_750) as u16));
        }
        assert!(detector.playing());
    }

    #[test]
    fn relearning_an_input_that_is_playing_keeps_the_known_idle_level() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        let noise_floor = detector.noise_floor();
        detector.relearn();
        // The level may still move before the new input proves its own.
        detector.set_level(6);
        for level in music(150, 1_500).take(LONG_PLAY_PACKETS) {
            assert!(detector.update(rms(at_level(level, 6))));
        }
        assert!(detector.noise_floor().abs_diff(noise_floor * 2) <= 1);
    }

    #[test]
    fn relearning_a_quieter_input_drops_the_known_idle_level() {
        let mut detector = settled_on_hum(&[90, 250, 350]);
        detector.relearn();
        // The new input shows its own level, then plays before it falls silent.
        feed(&mut detector, 3, WARMUP_PACKETS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        for level in music(100, 900).take(LONG_PLAY_PACKETS) {
            assert!(detector.update(rms(level)));
        }
    }

    #[test]
    fn relearning_an_idle_input_adopts_its_level() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        detector.relearn();
        feed_noise(&mut detector, &IDLE_CD_PLAYER_RMS_HOT, 4_000);
        let noise_floor = detector.noise_floor();
        assert!(noise_floor >= 40);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        assert!(detector.playing());
        assert!(detector.noise_floor() >= noise_floor);
    }

    #[test]
    fn relearning_keeps_existing_music_continuous() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        assert!(feed(&mut detector, 5_000, START_AFTER_PACKETS));
        detector.relearn();
        for _ in 0..WARMUP_PACKETS + START_AFTER_PACKETS + 1 {
            assert!(detector.update(rms(1_000)));
        }
    }

    #[test]
    fn relearning_releases_playback_when_the_new_input_is_idle() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        assert!(feed(&mut detector, 5_000, START_AFTER_PACKETS));
        detector.relearn();
        assert!(feed(
            &mut detector,
            200,
            WARMUP_PACKETS + START_AFTER_PACKETS - 1
        ));
        assert!(!detector.update(rms(200)));
        assert!(!feed(&mut detector, 200, 2_000));
        assert!(detector.noise_floor() >= 199);
    }

    #[test]
    fn relearning_an_idle_input_does_not_start_playback() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        detector.relearn();
        assert!(!feed(&mut detector, 5_000, WARMUP_PACKETS));
        assert!(!feed(&mut detector, 0, STOP_AFTER_PACKETS));
    }

    #[test]
    fn sustained_signal_starts_playback_after_the_debounce_window() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        assert!(!feed(&mut detector, 5_000, START_AFTER_PACKETS - 1));
        assert!(detector.update(rms(5_000)));
    }

    #[test]
    fn the_boot_transient_never_starts_playback() {
        let mut detector = PlayDetector::new();
        // Codec power-up: a loud transient spanning the whole warm-up window,
        // then idle noise.
        assert!(!feed(&mut detector, 5_000, WARMUP_PACKETS));
        assert!(!feed_noise(&mut detector, &IDLE_CD_PLAYER_RMS, 4_000));
    }

    #[test]
    fn noise_spikes_never_start_playback() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        // Brief loud transients that always die before the debounce window.
        for _ in 0..1_000 {
            assert!(!feed(&mut detector, 5_000, START_AFTER_PACKETS - 1));
            assert!(!detector.update(rms(10)));
        }
    }

    #[test]
    fn a_hum_below_the_start_threshold_never_starts_a_stream() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        assert!(!feed(&mut detector, 100, STOP_AFTER_PACKETS * 4));
    }

    #[test]
    fn a_steady_passage_louder_than_noise_never_stops_a_stream() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        assert!(feed(&mut detector, 200, 2 * STEADY_RUN_PACKETS));
    }

    #[test]
    fn a_gap_between_tracks_does_not_stop_playback() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        assert!(feed(&mut detector, 0, STOP_AFTER_PACKETS - 1));
        assert!(detector.update(rms(5_000)));
    }

    #[test]
    fn sustained_silence_stops_playback() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        feed(&mut detector, 5_000, START_AFTER_PACKETS);
        assert!(feed(&mut detector, 0, STOP_AFTER_PACKETS - 1));
        assert!(!detector.update(rms(0)));
    }

    #[test]
    fn recorded_idle_noise_never_starts_playback() {
        settled(&IDLE_CD_PLAYER_RMS);
        settled(&IDLE_CD_PLAYER_RMS_HOT);
    }

    #[test]
    fn recorded_idle_noise_stops_a_running_stream() {
        // Bursts above the stop threshold discharge the silence counter
        // instead of resetting it, so both measured noise regimes stop within
        // tens of seconds instead of streaming forever.
        for fixture in [&IDLE_CD_PLAYER_RMS[..], &IDLE_CD_PLAYER_RMS_HOT[..]] {
            let mut detector = settled(fixture);
            feed(&mut detector, 5_000, START_AFTER_PACKETS);
            assert!(!feed_noise(&mut detector, fixture, 8_000));
        }
    }

    #[test]
    fn the_idle_estimate_settles_on_the_typical_noise_level() {
        let quiet = settled(&IDLE_CD_PLAYER_RMS).noise_floor();
        assert!((15..=35).contains(&quiet), "estimate {quiet} off median 23");

        let hot = settled(&IDLE_CD_PLAYER_RMS_HOT).noise_floor();
        assert!((40..=65).contains(&hot), "estimate {hot} off median 51");
    }

    #[test]
    fn one_loud_channel_is_enough() {
        let mut detector = settled(&IDLE_CD_PLAYER_RMS);
        let left_only = LevelStats {
            rms_left: 5_000,
            rms_right: 0,
            ..LevelStats::default()
        };
        for _ in 0..START_AFTER_PACKETS {
            detector.update(left_only);
        }
        assert!(detector.playing());
    }
}
