import pytest

from streamline_bridge.sendspin.capture_clock import CaptureClock


def nominal_us(packets: int) -> int:
    return packets * 256 * 1_000_000 // 48_000


def test_burst_after_a_stall_keeps_its_capture_spacing() -> None:
    clock = CaptureClock()
    start = 1_000_000
    for seq in range(10):
        clock.timestamp(seq, start + nominal_us(seq) + 3_000)
    stall_end = start + nominal_us(60) + 3_000
    for seq in range(10, 60):
        capture = start + nominal_us(seq) + 3_000
        # The drift allowance may lift the estimate by 200 ppm of the stall.
        assert clock.timestamp(seq, stall_end + seq) == pytest.approx(capture, abs=60)


def test_follows_the_earliest_arrival_through_jitter() -> None:
    clock = CaptureClock()
    jitter = [9_000, 2_000, 15_000, 4_000, 2_500, 30_000]
    stamps = [clock.timestamp(seq, nominal_us(seq) + delay) for seq, delay in enumerate(jitter)]

    assert stamps[-1] == pytest.approx(nominal_us(5) + 2_000, abs=10)


def test_sequence_wrap_continues_the_timeline() -> None:
    clock = CaptureClock()
    last = 0xFFFF_FFFF
    clock.timestamp(last - 1, 0)
    clock.timestamp(last, nominal_us(1))

    assert clock.timestamp(0, nominal_us(2)) == nominal_us(2)
    assert clock.timestamp(5, nominal_us(7)) == nominal_us(7)


def test_dropped_packets_advance_the_timeline() -> None:
    clock = CaptureClock()
    clock.timestamp(100, 0)

    # The drift allowance may lift the estimate by 200 ppm of the skipped audio.
    assert clock.timestamp(140, nominal_us(40) + 50_000) == pytest.approx(nominal_us(40), abs=50)


def test_tracks_a_slower_device_clock_within_the_drift_allowance() -> None:
    clock = CaptureClock()
    drift_ppm = 100
    for seq in range(18_750):  # 100 seconds of packets
        capture = nominal_us(seq) * (1_000_000 + drift_ppm) // 1_000_000
        stamped = clock.timestamp(seq, capture)

    assert abs(capture - stamped) <= 2


def test_a_large_sequence_jump_anchors_a_new_timeline() -> None:
    clock = CaptureClock()
    clock.timestamp(5_000, 0)
    clock.timestamp(5_001, nominal_us(1))

    assert clock.timestamp(3, 90_000_000) == 90_000_000
    assert clock.timestamp(4, 90_000_000 + nominal_us(1)) == 90_000_000 + nominal_us(1)
