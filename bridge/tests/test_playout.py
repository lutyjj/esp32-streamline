import struct
import threading
from itertools import pairwise

import pytest

from streamline_bridge.playout import MAX_UINT32, PlayoutBuffer, PlayoutWorker
from streamline_bridge.protocol import DEFAULT_FORMAT


class FakeClock:
    def __init__(self) -> None:
        self.current = 100.0
        self.wall_offset = 0.0
        self.sleeps: list[float] = []

    def time(self) -> float:
        return self.current + self.wall_offset

    def monotonic(self) -> float:
        return self.current

    def sleep(self, seconds: float) -> None:
        self.sleeps.append(seconds)
        self.current += seconds


def payload(sample: int) -> bytes:
    return struct.pack("<h", sample) * (DEFAULT_FORMAT.payload_bytes // 2)


PACKET_SECONDS = DEFAULT_FORMAT.frames_per_packet / DEFAULT_FORMAT.rate


@pytest.fixture
def clock() -> FakeClock:
    return FakeClock()


def make_buffer(clock: FakeClock, buffered_packets: int = 1, outage_packets: int = 2) -> PlayoutBuffer:
    return PlayoutBuffer(
        playout_buffer_seconds=PACKET_SECONDS * buffered_packets,
        max_playout_buffer_seconds=PACKET_SECONDS * buffered_packets,
        max_repeat_conceal_packets=1,
        max_outage_silence_seconds=PACKET_SECONDS * outage_packets,
        clock=clock,
    )


def test_wrap_reorder_duplicate_and_late_packets_have_deterministic_policy(clock: FakeClock) -> None:
    buffer = make_buffer(clock, buffered_packets=3)
    maximum = payload(1000)
    zero = payload(2000)
    reordered = payload(3000)
    buffer.ingest(MAX_UINT32, maximum)
    buffer.ingest(1, reordered)
    buffer.ingest(0, zero)
    buffer.ingest(0, zero)
    assert buffer.next_chunk() == maximum
    assert buffer.next_chunk() == zero
    buffer.ingest(MAX_UINT32, maximum)
    snapshot = buffer.snapshot()
    assert buffer.next_chunk() == reordered
    assert snapshot.reordered == 1
    assert snapshot.duplicate == 1
    assert snapshot.late == 1


def test_short_loss_repeats_then_silences(clock: FakeClock) -> None:
    buffer = make_buffer(clock)
    source = payload(10_000)
    buffer.ingest(4, source)
    assert buffer.next_chunk() == source
    assert buffer.next_chunk() == payload(5000)
    assert buffer.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
    assert buffer.snapshot().missing_packets == 2


def test_uptime_keeps_counting_when_the_wall_clock_steps_back(clock: FakeClock) -> None:
    buffer = make_buffer(clock)

    clock.current += 5.0
    clock.wall_offset = -3600.0

    assert buffer.snapshot().uptime_seconds == 5.0


def test_explicit_silence_keeps_playout_ready_without_loss_or_underruns(clock: FakeClock) -> None:
    buffer = make_buffer(clock)
    buffer.ingest(0, payload(1000))
    buffer.next_chunk()
    for seq in range(1, 501):
        buffer.ingest(seq, b"")
        assert buffer.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
        clock.current += buffer.packet_interval
    snapshot = buffer.snapshot()
    assert snapshot.silence_packets == 500
    assert snapshot.missing_packets == 0
    assert snapshot.underruns == 0
    assert snapshot.quality.silence_packets == 500
    assert snapshot.quality.audio_packets == 1
    assert snapshot.quality.missing_packets == 0
    assert snapshot.buffer_ready_at is not None
    # An absent record remains unknown loss, even if its neighbours are silence.
    buffer.next_chunk()
    assert buffer.snapshot().missing_packets == 1
    buffer.ingest(502, payload(2000))
    assert buffer.next_chunk() == payload(2000)


def test_duplicate_and_late_silence_do_not_inflate_intentional_playout(clock: FakeClock) -> None:
    buffer = make_buffer(clock)
    buffer.ingest(MAX_UINT32, b"")
    buffer.ingest(MAX_UINT32, b"")
    buffer.next_chunk()
    buffer.ingest(MAX_UINT32, b"")
    buffer.ingest(0, payload(3000))
    assert buffer.next_chunk() == payload(3000)
    snapshot = buffer.snapshot()
    assert snapshot.silence_packets == 1
    assert snapshot.duplicate == 1
    assert snapshot.late == 1


def test_long_loss_rebuffers_then_new_packet_starts_a_new_run(clock: FakeClock) -> None:
    buffer = make_buffer(clock, outage_packets=1)
    buffer.ingest(4, payload(10_000))
    assert buffer.next_chunk() is not None
    assert buffer.next_chunk() is not None
    assert buffer.next_chunk() is not None
    for _ in range(100):
        assert buffer.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
    assert buffer.snapshot().underruns == 1
    assert buffer.snapshot().missing_packets == 2, "waiting for resumed audio is not further packet loss"
    buffer.ingest(20, payload(2000))
    assert buffer.next_chunk() == payload(2000)


def test_session_reset_discards_old_sequence_state(clock: FakeClock) -> None:
    buffer = make_buffer(clock)
    buffer.ingest(50, payload(10))
    buffer.reset_source_session()
    buffer.ingest(0, payload(20))
    assert buffer.next_chunk() == payload(20)


def test_sustained_flooding_stops_at_the_admission_ceiling(clock: FakeClock) -> None:
    buffer = make_buffer(clock, buffered_packets=2)
    ceiling = buffer.stats.max_buffered_packets
    for seq in range(ceiling):
        assert buffer.ingest(seq, payload(seq)), f"packet {seq} is within the ceiling"
    assert not buffer.ingest(ceiling, payload(ceiling)), "the packet past the ceiling is refused"
    snapshot = buffer.snapshot()
    assert snapshot.buffered_packets == ceiling
    assert snapshot.overflows == 1
    # Draining one packet reopens exactly one admission slot.
    assert buffer.next_chunk() is not None
    assert buffer.ingest(ceiling, payload(ceiling))
    assert not buffer.ingest(ceiling + 1, payload(ceiling + 1))


def test_rebuffering_clears_stored_packets_with_the_sequence_state(clock: FakeClock) -> None:
    buffer = make_buffer(clock, outage_packets=1)
    buffer.ingest(4, payload(10_000))
    buffer.ingest(90, payload(1))  # far ahead: reachable only by playing the whole gap
    for _ in range(3):
        buffer.next_chunk()
    assert buffer.snapshot().underruns == 1
    assert buffer.snapshot().buffered_packets == 0


def test_silence_continues_until_the_resumed_buffer_reaches_its_target(clock: FakeClock) -> None:
    buffer = make_buffer(clock, buffered_packets=2, outage_packets=1)
    for seq in (0, 1):
        buffer.ingest(seq, payload(1000))
    for _ in range(4):
        buffer.next_chunk()
    buffer.ingest(100, payload(2000))
    assert buffer.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
    assert buffer.snapshot().playout_seq == 100
    buffer.ingest(101, payload(3000))
    assert buffer.next_chunk() == payload(2000)
    assert buffer.next_chunk() == payload(3000)


def test_a_closed_buffer_refuses_packets_and_unblocks_its_worker(clock: FakeClock) -> None:
    buffer = make_buffer(clock)
    buffer.ingest(1, payload(1))
    buffer.close()
    assert buffer.closed
    assert not buffer.ingest(2, payload(2))
    assert buffer.next_chunk() is None
    buffer.wait_until_ready()  # returns instead of blocking forever


def test_adaptation_protects_pcm_after_learning_a_repeated_tcp_stall_during_silence(clock: FakeClock) -> None:
    interval = DEFAULT_FORMAT.frames_per_packet / DEFAULT_FORMAT.rate
    adaptive = PlayoutBuffer(interval * 4, 0, 5.0, clock=clock, max_playout_buffer_seconds=interval * 80)
    fixed = make_buffer(clock, buffered_packets=4, outage_packets=1000)
    played: list[bytes] = []
    pending: list[int] = []
    before: list[int] = []
    for tick in range(700):
        clock.current = 100.0 + tick * interval
        pending.append(tick)
        if not (100 <= tick < 120 or 300 <= tick < 320):
            for seq in pending:
                data = b"" if seq < 200 else payload(seq)
                assert adaptive.ingest(seq, data)
                assert fixed.ingest(seq, data)
            pending.clear()
        if tick == 250:
            before = [adaptive.stats.missing_packets, fixed.stats.missing_packets]
        chunk = adaptive.next_chunk()
        fixed.next_chunk()
        if chunk and any(chunk):
            played.append(chunk)
    assert adaptive.stats.missing_packets - before[0] == 0
    assert fixed.stats.missing_packets - before[1] > 0
    assert adaptive.stats.buffer_expansion_packets > 0
    assert played == [payload(seq) for seq in range(200, 200 + len(played))]
    assert len(played) > 400


def test_lower_target_removes_only_explicit_silence_and_never_pcm(clock: FakeClock) -> None:
    interval = DEFAULT_FORMAT.frames_per_packet / DEFAULT_FORMAT.rate
    buffer = PlayoutBuffer(interval * 4, 0, 5.0, clock=clock, max_playout_buffer_seconds=interval * 40)
    buffer.ingest(0, b"")
    clock.current += 20 * interval
    buffer.ingest(1, b"")
    for seq in range(2, 35):
        clock.current += interval
        buffer.ingest(seq, b"")
    buffer.ingest(35, payload(101))
    buffer.ingest(36, b"")
    buffer.ingest(37, payload(102))
    buffer.next_chunk()
    applied = buffer.stats.applied_buffer_packets
    assert applied > 4
    # Advance capture and arrival together; a clean minute permits one decrease.
    clock.current += 61.0
    buffer.ingest(38 + round(61 / interval), payload(500))
    buffer.next_chunk()
    assert buffer.stats.buffer_reduction_packets == 1
    assert buffer.stats.applied_buffer_packets == applied - 1
    assert buffer.stats.missing_packets == 0
    played = [buffer.next_chunk() for _ in range(38)]
    assert [chunk for chunk in played if chunk and any(chunk)] == [payload(101), payload(102)]


def test_active_pcm_defers_growth_and_reconnect_uses_the_learned_target(clock: FakeClock) -> None:
    interval = DEFAULT_FORMAT.frames_per_packet / DEFAULT_FORMAT.rate
    buffer = PlayoutBuffer(interval, 0, 5.0, clock=clock, max_playout_buffer_seconds=interval * 40)
    buffer.ingest(MAX_UINT32, payload(1))
    assert buffer.next_chunk() == payload(1)
    clock.current += 20 * interval
    buffer.ingest(0, payload(2))
    assert buffer.next_chunk() == payload(2)
    assert buffer.snapshot().playout_buffer_packets > 1
    assert buffer.stats.applied_buffer_packets == 1
    assert buffer.stats.buffer_expansion_packets == 0
    buffer.reset_source_session()
    buffer.ingest(0, payload(3))
    assert buffer.next_chunk() == bytes(DEFAULT_FORMAT.payload_bytes)
    assert buffer.stats.buffer_ready_at is None


@pytest.fixture
def buffer(clock: FakeClock) -> PlayoutBuffer:
    return make_buffer(clock)


@pytest.fixture
def published() -> list[bytes]:
    return []


@pytest.fixture
def worker(clock: FakeClock, buffer: PlayoutBuffer, published: list[bytes]) -> threading.Thread:
    return threading.Thread(target=PlayoutWorker(buffer, published.append, clock).run, daemon=True)


def close_and_join(buffer: PlayoutBuffer, worker: threading.Thread) -> None:
    buffer.close()
    worker.join(timeout=5.0)
    assert not worker.is_alive(), "the worker exits after close"


def test_close_ends_an_idle_worker_waiting_for_its_buffer(worker: threading.Thread, buffer: PlayoutBuffer) -> None:
    worker.start()
    close_and_join(buffer, worker)


def test_close_ends_a_playing_worker_and_no_chunk_follows(
    worker: threading.Thread, buffer: PlayoutBuffer, published: list[bytes]
) -> None:
    worker.start()
    buffer.ingest(0, payload(1))
    close_and_join(buffer, worker)
    seen = len(published)
    assert not buffer.ingest(1, payload(2))
    assert len(published) == seen, "a closed pipeline publishes no later chunks"


def test_rebuffering_keeps_output_paced_and_resumes_at_the_new_sequence(
    buffer: PlayoutBuffer, published: list[bytes], clock: FakeClock
) -> None:
    times: list[float] = []

    def publish(chunk: bytes) -> None:
        published.append(chunk)
        times.append(clock.monotonic())
        if len(published) == 8:
            buffer.ingest(10_000, payload(2000))
        if len(published) == 9:
            buffer.close()

    buffer.ingest(0, payload(1000))
    worker = threading.Thread(target=PlayoutWorker(buffer, publish, clock).run, daemon=True)
    worker.start()
    worker.join(timeout=1.0)
    completed = not worker.is_alive()
    buffer.close()
    worker.join(timeout=1.0)

    assert completed, "output must continue beyond the outage-silence budget"
    assert published[4:8] == [bytes(DEFAULT_FORMAT.payload_bytes)] * 4
    assert published[8] == payload(2000)
    for previous, current in pairwise(times):
        assert current - previous == pytest.approx(buffer.packet_interval)
    assert buffer.snapshot().played_frames == 9 * DEFAULT_FORMAT.frames_per_packet
