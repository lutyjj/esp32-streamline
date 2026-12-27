import json
from operator import itemgetter
from pathlib import Path
from typing import Any

import pytest

from streamline_bridge.protocol import (
    DEFAULT_BITS,
    DEFAULT_CHANNELS,
    DEFAULT_FORMAT,
    DEFAULT_FRAMES,
    DEFAULT_RATE,
    HEADER,
    MAGIC,
    VERSION,
    parse_header,
    parse_packet,
)


def make_header(**overrides: int | bytes) -> bytes:
    values: dict[str, int | bytes] = {
        "magic": MAGIC,
        "version": VERSION,
        "header_size": HEADER.size,
        "channels": DEFAULT_FORMAT.channels,
        "bits": DEFAULT_FORMAT.bits,
        "sequence": 42,
        "rate": DEFAULT_FORMAT.rate,
        "frames": DEFAULT_FORMAT.frames_per_packet,
        "payload_bytes": DEFAULT_FORMAT.payload_bytes,
    }
    values.update(overrides)
    return HEADER.pack(
        values["magic"],
        values["version"],
        values["header_size"],
        values["channels"],
        values["bits"],
        values["sequence"],
        values["rate"],
        values["frames"],
        values["payload_bytes"],
    )


def test_silence_is_a_complete_header_only_capture_interval() -> None:
    assert parse_packet(make_header(payload_bytes=0)) == (42, 48_000, 256, b"")
    with pytest.raises(ValueError, match="payload length mismatch"):
        parse_packet(make_header(payload_bytes=0) + b"unexpected")
    with pytest.raises(ValueError, match="unsupported version"):
        parse_header(make_header(version=1))


def test_accepts_the_declared_stream_format() -> None:
    header = make_header()
    payload = bytes(DEFAULT_FORMAT.payload_bytes)

    assert parse_header(header) == (42, 48_000, 256, 1024)
    assert parse_packet(header + payload) == (42, 48_000, 256, payload)


@pytest.mark.parametrize(
    "changed",
    [{"rate": 44_100}, {"channels": 1}, {"bits": 24}, {"frames": 512, "payload_bytes": 2048}, {"payload_bytes": 1}],
    ids=str,
)
def test_rejects_any_format_that_the_wav_bridge_cannot_serve(changed: dict[str, int]) -> None:
    with pytest.raises(ValueError, match=r"unsupported format|payload size does not match format"):
        parse_header(make_header(**changed))


def test_rejects_truncated_or_length_mismatched_packets() -> None:
    header = make_header()
    with pytest.raises(ValueError, match="bad header length"):
        parse_header(header[:-1])
    with pytest.raises(ValueError, match="payload length mismatch"):
        parse_packet(header + bytes(DEFAULT_FORMAT.payload_bytes - 1))


# The Rust encoder generates these vectors, with `nix run .#generate`. They hold the
# parser to the same bytes.
VECTORS = json.loads((Path(__file__).parents[2] / "docs/pcm-frame-vectors.json").read_text(encoding="utf-8"))


def test_constants_match_the_parser() -> None:
    constants = VECTORS["constants"]
    assert constants["magic"] == MAGIC.decode("ascii")
    assert constants["version"] == VERSION
    assert constants["header_len"] == HEADER.size
    assert constants["sample_rate"] == DEFAULT_RATE
    assert constants["channels"] == DEFAULT_CHANNELS
    assert constants["bits_per_sample"] == DEFAULT_BITS
    assert constants["bytes_per_frame"] == DEFAULT_CHANNELS * (DEFAULT_BITS // 8)
    assert constants["frames_per_packet"] == DEFAULT_FRAMES
    assert constants["payload_bytes"] == DEFAULT_FORMAT.payload_bytes


@pytest.mark.parametrize("vector", VECTORS["valid"], ids=itemgetter("name"))
def test_encoder_frames_parse_with_the_deployed_format(vector: dict[str, Any]) -> None:
    frame = bytes.fromhex(vector["frame_hex"])
    seq, rate, frames, payload = parse_packet(frame)
    assert seq == vector["sequence"]
    assert rate == DEFAULT_RATE
    assert frames == vector["frames"]
    assert len(payload) == vector["payload_bytes"]
    assert payload == frame[HEADER.size :]


# What the bridge says for each reason that a vector can have.
REFUSALS = {
    "magic": "bad magic",
    "version": "unsupported version",
    "header_len": "bad header size|short packet",
    "format": "unsupported format",
    "frame": "unsupported format",
    "payload": "payload size does not match format|payload length mismatch",
}


@pytest.mark.parametrize("vector", VECTORS["invalid"], ids=itemgetter("name"))
def test_a_malformed_frame_is_refused_for_its_reason(vector: dict[str, Any]) -> None:
    with pytest.raises(ValueError, match=REFUSALS[vector["reason"]]):
        parse_packet(bytes.fromhex(vector["frame_hex"]))
