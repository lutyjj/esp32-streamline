import struct

from source_fixtures import make_pipeline

from streamline_bridge.api_models import LevelSnapshot
from streamline_bridge.levels import analyze_pcm16_stereo

NO_LEVEL = LevelSnapshot(peak_left=0, peak_right=0, rms_left=0, rms_right=0)


def frames(*samples: tuple[int, int]) -> bytes:
    return b"".join(struct.pack("<hh", *sample) for sample in samples)


def test_measures_peak_and_rms_per_channel() -> None:
    measured = analyze_pcm16_stereo(frames((100, -200), (-50, 32_767), (0, 32_000)))

    assert measured.peak_left == 100
    assert measured.peak_right == 32_767
    assert measured.rms_left == 64
    assert measured.rms_right == 26_443


def test_handles_silence_full_scale_negative_and_partial_frames() -> None:
    assert analyze_pcm16_stereo(bytes(8)) == NO_LEVEL
    assert analyze_pcm16_stereo(frames((-32_768, -32_768))).peak_left == 32_768
    assert analyze_pcm16_stereo(b"\x01\x02\x03") == NO_LEVEL


def test_status_measures_the_latest_packet() -> None:
    pipeline = make_pipeline()
    pipeline.ingest(1, frames((12_000, 6_000)))
    assert pipeline.snapshot().levels == LevelSnapshot(
        peak_left=12_000, peak_right=6_000, rms_left=12_000, rms_right=6_000
    )

    pipeline.ingest(2, b"")

    assert pipeline.snapshot().levels == NO_LEVEL


def test_new_source_session_clears_stale_levels() -> None:
    pipeline = make_pipeline()
    pipeline.ingest(1, frames((12_000, 6_000)))

    pipeline.reset_source_session()

    assert pipeline.snapshot().levels == NO_LEVEL
