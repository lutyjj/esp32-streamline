import json
from pathlib import Path

import pytest

from streamline_tools.pcm_source import Frames

VECTORS = json.loads((Path(__file__).parents[2] / "docs/pcm-frame-vectors.json").read_text(encoding="utf-8"))


@pytest.fixture
def frames() -> Frames:
    return Frames(VECTORS)


def test_renumbered_frames_are_the_firmware_encoder_s_frames(frames: Frames) -> None:
    valid = {vector["name"]: bytes.fromhex(vector["frame_hex"]) for vector in VECTORS["valid"]}

    assert frames.frame(0) == valid["sequence_zero"]
    assert frames.frame(1) == valid["full_frame"]
    assert frames.frame(0xFFFFFFFF) == valid["sequence_wrap_max"]


def test_a_stream_numbers_its_packets_in_order_and_wraps(frames: Frames) -> None:
    stream = frames.stream(0xFFFFFFFF)

    assert [next(stream) for _ in range(2)] == [frames.frame(0xFFFFFFFF), frames.frame(0)]


def test_packets_follow_the_sample_rate(frames: Frames) -> None:
    constants = VECTORS["constants"]

    assert frames.seconds == pytest.approx(constants["frames_per_packet"] / constants["sample_rate"])
