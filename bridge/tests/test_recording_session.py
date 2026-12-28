import wave
from typing import TYPE_CHECKING

import pytest
from recording_fixtures import payload, wait_for_saved
from waiting import wait_until

from streamline_bridge.protocol import DEFAULT_FORMAT
from streamline_bridge.recording.model import DEFAULT_RECORDING_LIMITS
from streamline_bridge.recording.session import SILENCE_BATCH_PACKETS, RecordingSession
from streamline_bridge.recording.wav import WavRecordingFile

if TYPE_CHECKING:
    from pathlib import Path

    from streamline_bridge.recording import RecordingService, RecordingStore
    from streamline_bridge.sources import Source, SourceRegistry


def test_explicit_silence_waits_for_audio_then_preserves_time_without_counting_loss(
    recordings: RecordingService, source: Source, recording_store: RecordingStore
) -> None:
    started = recordings.start("192.0.2.10", "Quiet intervals")
    source.pipeline.ingest(8, b"")
    source.pipeline.ingest(9, payload(100))
    source.pipeline.ingest(10, b"")
    source.pipeline.ingest(11, payload(200))
    stopped = recordings.stop(started.id)
    assert stopped.frames == 3 * DEFAULT_FORMAT.frames_per_packet
    assert stopped.gap_packets == 0
    opened = recording_store.open_file(started.id)
    with opened.source, wave.open(opened.source, "rb") as recording:
        assert recording.readframes(3 * DEFAULT_FORMAT.frames_per_packet) == payload(100) + bytes(
            DEFAULT_FORMAT.payload_bytes
        ) + payload(200)


def test_sequence_gaps_become_silence_and_duplicates_do_not_repeat_audio(
    recordings: RecordingService, source: Source, recording_store: RecordingStore
) -> None:
    started = recordings.start("192.0.2.10", "Rare album")
    source.pipeline.ingest(10, payload(100))
    source.pipeline.ingest(12, payload(200))
    source.pipeline.ingest(12, payload(200))

    stopped = recordings.stop(started.id)

    assert stopped.state == "complete"
    assert stopped.frames == DEFAULT_FORMAT.frames_per_packet * 3
    assert stopped.gap_packets == 1
    assert stopped.duplicate_packets == 1
    opened = recording_store.open_file(started.id)
    with opened.source, wave.open(opened.source, "rb") as recording:
        assert recording.getframerate() == DEFAULT_FORMAT.rate
        assert recording.getnchannels() == DEFAULT_FORMAT.channels
        assert recording.getsampwidth() == DEFAULT_FORMAT.bits // 8
        assert recording.readframes(DEFAULT_FORMAT.frames_per_packet) == payload(100)
        assert recording.readframes(DEFAULT_FORMAT.frames_per_packet) == bytes(DEFAULT_FORMAT.payload_bytes)
        assert recording.readframes(DEFAULT_FORMAT.frames_per_packet) == payload(200)


def test_backwards_timeline_keeps_an_interrupted_partial_recording(
    recordings: RecordingService, source: Source, recording_store: RecordingStore, sources: SourceRegistry
) -> None:
    started = recordings.start("192.0.2.10", "Restarted source")
    source.pipeline.ingest(10, payload(100))
    source.pipeline.ingest(9, payload(200))

    saved = wait_for_saved(recordings)

    assert saved.state == "interrupted"
    assert "timeline moved backwards" in str(saved.error)
    recording_store.ensure_file(started.id)
    wait_until(
        lambda: sources.snapshot()["192.0.2.10"].lifecycle.recording_sessions == 0, "the recording releases its source"
    )


@pytest.mark.parametrize(("sequence", "reason"), [(9, "timeline moved backwards"), (100_000, "paused")])
def test_stop_preserves_an_interruption_found_while_draining(
    recording_store: RecordingStore, monkeypatch: pytest.MonkeyPatch, sequence: int, reason: str
) -> None:
    session = RecordingSession(
        recording_store.allocate("Live"),
        "Live",
        "192.0.2.10",
        recording_store,
        DEFAULT_RECORDING_LIMITS,
        lambda _: None,
    )
    append = WavRecordingFile.append

    def append_after_stop(output: WavRecordingFile, data: bytes) -> None:
        wait_until(lambda: session.snapshot().state == "finalizing", "Stop closes the input")
        append(output, data)

    monkeypatch.setattr(WavRecordingFile, "append", append_after_stop)
    session.start()
    session.offer(10, payload(100))
    session.offer(sequence, payload(200))
    stopped = session.stop()

    assert stopped.state == "interrupted"
    assert reason in str(stopped.error)
    assert stopped.frames == DEFAULT_FORMAT.frames_per_packet
    assert recording_store.list_saved() == [stopped]


def test_full_queue_preserves_the_first_interruption_while_draining(recording_store: RecordingStore) -> None:
    limits = DEFAULT_RECORDING_LIMITS.model_copy(update={"queue_chunks": 2})
    session = RecordingSession(
        recording_store.allocate("Live"), "Live", "192.0.2.10", recording_store, limits, lambda _: None
    )
    # The tap accepts packets before the writer starts. Fill it without racing the writer.
    session.offer(10, payload(100))
    session.offer(9, payload(200))
    session.offer(11, payload(300))
    session.start()
    stopped = session.stop()

    assert stopped.state == "interrupted"
    assert "could not keep up" in str(stopped.error)
    assert stopped.frames == DEFAULT_FORMAT.frames_per_packet


def test_gap_larger_than_one_write_batch_preserves_the_full_timeline(
    recordings: RecordingService, source: Source, recording_store: RecordingStore
) -> None:
    started = recordings.start("192.0.2.10", "Long gap")
    source.pipeline.ingest(10, payload(100))
    second_sequence = 10 + SILENCE_BATCH_PACKETS + 2
    source.pipeline.ingest(second_sequence, payload(200))

    stopped = recordings.stop(started.id)

    expected_gap = SILENCE_BATCH_PACKETS + 1
    assert stopped.gap_packets == expected_gap
    assert stopped.frames == (expected_gap + 2) * DEFAULT_FORMAT.frames_per_packet
    opened = recording_store.open_file(started.id)
    with opened.source, wave.open(opened.source, "rb") as recording:
        assert recording.getnframes() == stopped.frames


def test_stop_before_audio_discards_the_empty_part(
    recordings: RecordingService, source: Source, tmp_path: Path
) -> None:
    started = recordings.start("192.0.2.10", "Nothing played")
    source.pipeline.ingest(1, b"")

    stopped = recordings.stop(started.id)

    assert stopped.state == "empty"
    assert recordings.list().saved == []
    assert list(tmp_path.iterdir()) == []
